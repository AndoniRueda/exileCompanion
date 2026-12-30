//! Caché local de precios en SQLite (T038/T039/T047, data-model.md, research.md R10).
//!
//! Una conexión por hilo (el hilo de refresco escribe; la UI lee). WAL permite leer mientras se escribe.

use std::path::{Path, PathBuf};

use ec_core::events::{SourceId, SourceStatus};
use ec_core::time::{Timestamp, age_secs};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use crate::guard::SourceGuard;
use crate::model::{League, LeagueKind, PriceLine};

const SCHEMA: &str = r"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
-- Presupuesto de memoria (constitución): ~1 MB de caché de páginas por conexión en vez de ~8 MB.
PRAGMA cache_size = -1024;
PRAGMA temp_store = FILE;
CREATE TABLE IF NOT EXISTS league (
    name TEXT PRIMARY KEY,
    hardcore INTEGER NOT NULL,
    kind TEXT NOT NULL,
    is_current INTEGER NOT NULL,
    source TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS price (
    league TEXT NOT NULL,
    item_id TEXT NOT NULL,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    value_divine REAL NOT NULL,
    exalted_per_divine REAL NOT NULL,
    chaos_per_divine REAL NOT NULL,
    trend_7d REAL,
    volume REAL,
    icon_url TEXT,
    sparkline TEXT,
    source TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (league, item_id)
);
CREATE INDEX IF NOT EXISTS price_name ON price (league, name COLLATE NOCASE);
CREATE TABLE IF NOT EXISTS price_daily (
    league TEXT NOT NULL,
    item_id TEXT NOT NULL,
    day TEXT NOT NULL,
    avg_value_divine REAL NOT NULL,
    samples INTEGER NOT NULL,
    source TEXT NOT NULL,
    PRIMARY KEY (league, item_id, day)
);
CREATE TABLE IF NOT EXISTS check_history (
    league TEXT NOT NULL,
    base TEXT NOT NULL,
    rarity TEXT NOT NULL,
    mode TEXT NOT NULL,
    value_ex REAL,
    min_ex REAL,
    max_ex REAL,
    reliability TEXT,
    total INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS check_history_base ON check_history (league, base, at);
CREATE TABLE IF NOT EXISTS unique_price (
    league TEXT NOT NULL,
    name TEXT NOT NULL,
    base TEXT NOT NULL,
    value_ex REAL NOT NULL,
    sparkline TEXT,
    icon_url TEXT,
    fetched_at INTEGER NOT NULL,
    PRIMARY KEY (league, name, base)
);
CREATE TABLE IF NOT EXISTS stash_snapshot (
    id INTEGER PRIMARY KEY,
    league TEXT NOT NULL,
    account TEXT NOT NULL,
    at INTEGER NOT NULL,
    total_ex REAL NOT NULL,
    appraised_pct REAL NOT NULL,
    tabs_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS stash_item (
    snapshot_id INTEGER NOT NULL,
    listing_id TEXT NOT NULL,
    tab TEXT NOT NULL,
    x INTEGER NOT NULL,
    y INTEGER NOT NULL,
    w INTEGER NOT NULL,
    h INTEGER NOT NULL,
    name TEXT NOT NULL,
    base TEXT NOT NULL,
    rarity TEXT NOT NULL,
    stack INTEGER,
    icon_url TEXT,
    asked_amount REAL,
    asked_currency TEXT,
    value_ex REAL,
    source TEXT NOT NULL,
    item_json TEXT,
    PRIMARY KEY (snapshot_id, listing_id)
);
CREATE TABLE IF NOT EXISTS appraisal (
    league TEXT NOT NULL,
    listing_id TEXT NOT NULL,
    value_ex REAL,
    min_ex REAL,
    max_ex REAL,
    reliability TEXT,
    total INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (league, listing_id)
);
CREATE TABLE IF NOT EXISTS stash_local (
    id INTEGER PRIMARY KEY,
    league TEXT NOT NULL,
    name TEXT NOT NULL,
    base TEXT NOT NULL,
    frame INTEGER NOT NULL,
    w INTEGER NOT NULL,
    h INTEGER NOT NULL,
    icon_url TEXT,
    value_ex REAL NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS base_icon (
    base TEXT PRIMARY KEY,
    icon_url TEXT NOT NULL,
    seen_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS source_state (
    source TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    last_ok_at INTEGER,
    next_allowed_at INTEGER,
    last_error TEXT
);
";

/// Precio servido a la UI (contracts/core-interfaces.md `CachedPrice`).
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPrice {
    pub item_id: String,
    pub name: String,
    pub category: String,
    pub value_divine: f64,
    pub exalted_per_divine: f64,
    pub chaos_per_divine: f64,
    pub trend_7d: Option<f64>,
    pub volume: Option<f64>,
    pub icon_url: Option<String>,
    /// Serie de 7 días en % acumulado (vacía si la fuente no la dio).
    pub sparkline: Vec<f64>,
    pub source: SourceId,
    pub fetched_at: Timestamp,
    /// `now > price.expires_at`
    pub stale: bool,
}

impl CachedPrice {
    #[must_use]
    pub fn age_secs(&self, now: Timestamp) -> u64 {
        age_secs(now, self.fetched_at)
    }

    #[must_use]
    pub fn value_exalted(&self) -> f64 {
        self.value_divine * self.exalted_per_divine
    }

    /// `None` si la fuente no dio la tasa a Chaos.
    #[must_use]
    pub fn value_chaos(&self) -> Option<f64> {
        (self.chaos_per_divine > 0.0).then_some(self.value_divine * self.chaos_per_divine)
    }
}

/// Un price check de trade guardado en local (spec 003: historial de tus tasaciones). Sin datos de
/// otros jugadores: solo el resultado.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckRecord {
    pub league: String,
    pub base: String,
    pub rarity: String,
    pub mode: String,
    pub value_ex: Option<f64>,
    pub min_ex: Option<f64>,
    pub max_ex: Option<f64>,
    pub reliability: Option<String>,
    pub total: u32,
    pub at: Timestamp,
}

/// Snapshot del alijo (spec 004 FR-006).
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotRec {
    pub id: i64,
    pub league: String,
    pub account: String,
    pub at: Timestamp,
    pub total_ex: f64,
    pub appraised_pct: f64,
    /// `[{"name","total_ex","items"}]`.
    pub tabs_json: String,
}

/// Objeto de un snapshot del alijo (solo tus anuncios: nada de terceros).
#[derive(Debug, Clone, PartialEq)]
pub struct StashItemRec {
    pub listing_id: String,
    pub tab: String,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub name: String,
    pub base: String,
    pub rarity: String,
    pub stack: Option<i64>,
    pub icon_url: Option<String>,
    pub asked_amount: Option<f64>,
    pub asked_currency: Option<String>,
    pub value_ex: Option<f64>,
    /// `exchange` | `unique` | `appraisal` | `asked`.
    pub source: String,
    /// JSON del objeto tal como llega del trade (mods, propiedades…), para enseñarlo como en el juego al
    /// volver a abrir la app. Solo se guarda en el snapshot más reciente.
    pub item_json: Option<String>,
}

/// Tasación de un objeto del alijo (se reutiliza 24 h, spec 004 FR-005).
#[derive(Debug, Clone, PartialEq)]
pub struct AppraisalRec {
    pub value_ex: Option<f64>,
    pub min_ex: Option<f64>,
    pub max_ex: Option<f64>,
    pub reliability: Option<String>,
    pub total: u32,
    pub at: Timestamp,
}

/// Objeto de una pestaña privada añadido a mano desde el price check (spec 004 US4).
#[derive(Debug, Clone, PartialEq)]
pub struct LocalItemRec {
    pub id: i64,
    pub name: String,
    pub base: String,
    /// `frameType` del trade (2 raro, 3 único…).
    pub frame: i64,
    pub w: i64,
    pub h: i64,
    pub icon_url: Option<String>,
    pub value_ex: f64,
    pub at: Timestamp,
}

/// Días que se conservan los snapshots del alijo.
const SNAPSHOT_DAYS: i64 = 90;

/// Días que se conserva el historial de price checks.
const CHECK_HISTORY_DAYS: i64 = 90;

pub struct Cache {
    conn: Connection,
    path: PathBuf,
}

/// Resultado de abrir la caché.
pub struct Opened {
    pub cache: Cache,
    /// La base de datos estaba dañada y se ha recreado (se renombró la original).
    pub recreated: bool,
}

enum OpenError {
    /// El fichero no es una base de datos válida o está dañado: se puede recrear.
    Corrupt(String),
    /// Bloqueo, permisos, E/S…: no se toca el fichero.
    Other(rusqlite::Error),
}

fn is_corruption(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _)
        if matches!(f.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

/// Versión del esquema (`PRAGMA user_version`). 1: columna `price.sparkline` (spec 002).
/// 2: columna `stash_item.item_json`.
const SCHEMA_VERSION: i64 = 2;

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if v >= SCHEMA_VERSION {
        return Ok(());
    }
    let has_sparkline: bool = conn.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('price') WHERE name = 'sparkline'",
        [],
        |r| r.get::<_, i64>(0).map(|n| n > 0),
    )?;
    if !has_sparkline {
        // La UI y el hilo de refresco abren la caché a la vez: si el otro ya añadió la columna, no es un error.
        match conn.execute_batch("ALTER TABLE price ADD COLUMN sparkline TEXT") {
            Err(e) if e.to_string().contains("duplicate column") => {}
            r => r?,
        }
    }
    let has_item_json: bool = conn.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('stash_item') WHERE name = 'item_json'",
        [],
        |r| r.get::<_, i64>(0).map(|n| n > 0),
    )?;
    if !has_item_json {
        match conn.execute_batch("ALTER TABLE stash_item ADD COLUMN item_json TEXT") {
            Err(e) if e.to_string().contains("duplicate column") => {}
            r => r?,
        }
    }
    conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))
}

fn encode_series(v: &[f64]) -> Option<String> {
    let v = crate::model::clean_series(v.iter().copied());
    (!v.is_empty()).then(|| v.iter().map(|x| format!("{x:.2}")).collect::<Vec<_>>().join(","))
}

fn decode_series(s: Option<String>) -> Vec<f64> {
    s.map_or_else(Vec::new, |s| {
        crate::model::clean_series(s.split(',').filter_map(|x| x.trim().parse().ok()))
    })
}

fn try_open(path: &Path) -> Result<Connection, OpenError> {
    let classify = |e: rusqlite::Error| {
        if is_corruption(&e) {
            OpenError::Corrupt(e.to_string())
        } else {
            OpenError::Other(e)
        }
    };
    let conn = Connection::open(path).map_err(classify)?;
    // El hilo de refresco y la UI comparten el fichero: esperar a que se libere en vez de fallar al momento.
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(OpenError::Other)?;
    let ok: String = conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(classify)?;
    if ok != "ok" {
        return Err(OpenError::Corrupt(ok));
    }
    conn.execute_batch(SCHEMA).map_err(classify)?;
    migrate(&conn).map_err(classify)?;
    Ok(conn)
}

impl Cache {
    /// Abre (o crea) la caché. Solo si está **dañada** (no si está bloqueada o sin permisos) la renombra a
    /// `.corrupt-<fecha>` y crea una nueva (FR-020: la configuración vive en otro fichero y no se toca).
    pub fn open(path: &Path) -> rusqlite::Result<Opened> {
        let cache = |conn| Cache {
            conn,
            path: path.to_owned(),
        };
        match try_open(path) {
            Ok(conn) => Ok(Opened {
                cache: cache(conn),
                recreated: false,
            }),
            Err(OpenError::Other(e)) => Err(e),
            Err(OpenError::Corrupt(e)) => {
                tracing::warn!(%e, "caché dañada: se recrea");
                let backup = path.with_extension(format!("sqlite.corrupt-{}", Timestamp::now().utc_day()));
                for suffix in ["", "-wal", "-shm"] {
                    let from = PathBuf::from(format!("{}{suffix}", path.display()));
                    if from.exists() {
                        let to = PathBuf::from(format!("{}{suffix}", backup.display()));
                        let _ = std::fs::rename(&from, &to).or_else(|_| std::fs::remove_file(&from));
                    }
                }
                let conn = try_open(path).map_err(|e| match e {
                    OpenError::Other(e) => e,
                    OpenError::Corrupt(_) => rusqlite::Error::InvalidQuery,
                })?;
                Ok(Opened {
                    cache: cache(conn),
                    recreated: true,
                })
            }
        }
    }

    /// Guarda las ligas (data-model.md `league.*`).
    pub fn upsert_leagues(&self, leagues: &[League]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if !leagues.is_empty() {
            // Las ligas que ya no publica ninguna fuente han terminado: fuera de la lista (T047 las detecta por su historial).
            let names: Vec<&str> = leagues.iter().map(|l| l.name.as_str()).collect();
            let existing: Vec<String> = {
                let mut st = tx.prepare("SELECT name FROM league")?;
                st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            for old in existing.iter().filter(|n| !names.contains(&n.as_str())) {
                tx.execute("DELETE FROM league WHERE name = ?1", params![old])?;
            }
        }
        tx.execute("UPDATE league SET is_current = 0", [])?;
        for l in leagues {
            tx.execute(
                "INSERT INTO league (name, hardcore, kind, is_current, source, fetched_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(name) DO UPDATE SET hardcore = excluded.hardcore, kind = excluded.kind,
                     is_current = excluded.is_current, source = excluded.source, fetched_at = excluded.fetched_at",
                params![l.name, l.hardcore, l.kind.as_str(), l.is_current, l.source.as_str(), l.fetched_at.0],
            )?;
        }
        tx.commit()
    }

    /// Ligas guardadas (para trabajar sin conexión).
    pub fn leagues(&self) -> rusqlite::Result<Vec<League>> {
        let mut st = self.conn.prepare("SELECT name, hardcore, kind, is_current, source, fetched_at FROM league ORDER BY is_current DESC, name")?;
        st.query_map([], |r| {
            Ok(League {
                name: r.get(0)?,
                hardcore: r.get(1)?,
                kind: LeagueKind::parse(&r.get::<_, String>(2)?),
                is_current: r.get(3)?,
                source: SourceId::parse(&r.get::<_, String>(4)?).unwrap_or(SourceId::PoeNinja),
                fetched_at: Timestamp(r.get(5)?),
            })
        })?
        .collect()
    }

    /// Inserta/actualiza el último valor de cada item y su resumen diario (FR-011, FR-012a).
    ///
    /// data-model.md: `price.*` y `price_daily.league` + `price_daily.item_id` + `price_daily.day` (fecha UTC de
    /// `price.fetched_at`), con media incremental de `price_daily.avg_value_divine` y `price_daily.samples`.
    pub fn upsert_prices(
        &self,
        league: &str,
        lines: &[PriceLine],
        source: SourceId,
        at: Timestamp,
        ttl_secs: i64,
    ) -> rusqlite::Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let day = at.utc_day();
        let expires = at.plus_secs(ttl_secs).0;
        {
            let mut up = tx.prepare_cached(
                "INSERT INTO price (league, item_id, name, category, value_divine, exalted_per_divine, chaos_per_divine,
                                    trend_7d, volume, icon_url, sparkline, source, fetched_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(league, item_id) DO UPDATE SET name = excluded.name, category = excluded.category,
                     value_divine = excluded.value_divine, exalted_per_divine = excluded.exalted_per_divine,
                     chaos_per_divine = CASE WHEN excluded.chaos_per_divine > 0 THEN excluded.chaos_per_divine ELSE price.chaos_per_divine END,
                     trend_7d = excluded.trend_7d, volume = excluded.volume,
                     icon_url = COALESCE(excluded.icon_url, price.icon_url), sparkline = excluded.sparkline, source = excluded.source,
                     fetched_at = excluded.fetched_at, expires_at = excluded.expires_at",
            )?;
            let mut daily = tx.prepare_cached(
                "INSERT INTO price_daily (league, item_id, day, avg_value_divine, samples, source) VALUES (?1, ?2, ?3, ?4, 1, ?5)
                 ON CONFLICT(league, item_id, day) DO UPDATE SET
                     avg_value_divine = avg_value_divine + (excluded.avg_value_divine - avg_value_divine) / (samples + 1),
                     samples = samples + 1, source = excluded.source",
            )?;
            // Las filas de esta categoría que no vienen en la respuesta (items retirados, o ids de la otra fuente)
            // se borran: si no, su caducidad vencida haría refrescar sin parar y duplicaría nombres.
            if let Some(cat) = lines.first().map(|l| l.category.as_str()) {
                tx.execute(
                    "DELETE FROM price WHERE league = ?1 AND category = ?2 AND fetched_at < ?3",
                    params![league, cat, at.0],
                )?;
            }
            for l in lines {
                up.execute(params![
                    league,
                    l.item_id,
                    l.name,
                    l.category,
                    l.value_divine,
                    l.exalted_per_divine,
                    l.chaos_per_divine,
                    l.trend_7d,
                    l.volume,
                    l.icon_url,
                    encode_series(&l.sparkline),
                    source.as_str(),
                    at.0,
                    expires
                ])?;
                daily.execute(params![league, l.item_id, day, l.value_divine, source.as_str()])?;
            }
        }
        tx.commit()?;
        Ok(lines.len())
    }

    fn row_to_price(r: &rusqlite::Row<'_>, now: Timestamp) -> rusqlite::Result<CachedPrice> {
        let expires: i64 = r.get(10)?;
        Ok(CachedPrice {
            item_id: r.get(0)?,
            name: r.get(1)?,
            category: r.get(2)?,
            value_divine: r.get(3)?,
            exalted_per_divine: r.get(4)?,
            chaos_per_divine: r.get(5)?,
            trend_7d: r.get(6)?,
            icon_url: r.get(7)?,
            source: SourceId::parse(&r.get::<_, String>(8)?).unwrap_or(SourceId::PoeNinja),
            fetched_at: Timestamp(r.get(9)?),
            stale: now.0 > expires,
            volume: r.get(11)?,
            sparkline: decode_series(r.get(12)?),
        })
    }

    const COLS: &'static str = "item_id, name, category, value_divine, exalted_per_divine, chaos_per_divine, trend_7d, icon_url, source, fetched_at, expires_at, volume, sparkline";

    /// Todos los precios de la liga (spec 002: el visor filtra en memoria). Sin orden garantizado.
    pub fn all_prices(&self, league: &str, now: Timestamp) -> rusqlite::Result<Vec<CachedPrice>> {
        let sql = format!("SELECT {} FROM price WHERE league = ?1", Self::COLS);
        let mut st = self.conn.prepare_cached(&sql)?;
        st.query_map(params![league], |r| Self::row_to_price(r, now))?
            .collect()
    }

    /// Guarda un price check (y borra los de hace más de 90 días).
    pub fn record_check(&self, r: &CheckRecord) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO check_history (league, base, rarity, mode, value_ex, min_ex, max_ex, reliability, total, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![r.league, r.base, r.rarity, r.mode, r.value_ex, r.min_ex, r.max_ex, r.reliability, r.total, r.at.0],
        )?;
        self.conn.execute(
            "DELETE FROM check_history WHERE at < ?1",
            params![r.at.0 - CHECK_HISTORY_DAYS * 86_400],
        )?;
        Ok(())
    }

    /// Últimos price checks de una base en la liga, del más reciente al más antiguo.
    pub fn check_history(
        &self,
        league: &str,
        base: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<CheckRecord>> {
        let mut st = self.conn.prepare_cached(
            "SELECT league, base, rarity, mode, value_ex, min_ex, max_ex, reliability, total, at FROM check_history
             WHERE league = ?1 AND base = ?2 ORDER BY at DESC LIMIT ?3",
        )?;
        st.query_map(params![league, base, i64::try_from(limit).unwrap_or(10)], |r| {
            Ok(CheckRecord {
                league: r.get(0)?,
                base: r.get(1)?,
                rarity: r.get(2)?,
                mode: r.get(3)?,
                value_ex: r.get(4)?,
                min_ex: r.get(5)?,
                max_ex: r.get(6)?,
                reliability: r.get(7)?,
                total: r.get(8)?,
                at: Timestamp(r.get(9)?),
            })
        })?
        .collect()
    }

    /// Sustituye los precios de únicos de la liga (spec 004 FR-005a). Una lista vacía no borra nada.
    pub fn upsert_uniques(
        &self,
        league: &str,
        items: &[crate::scout::UniquePrice],
        at: Timestamp,
    ) -> rusqlite::Result<usize> {
        if items.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM unique_price WHERE league = ?1", params![league])?;
        {
            let mut st = tx.prepare_cached(
                "INSERT OR REPLACE INTO unique_price (league, name, base, value_ex, sparkline, icon_url, fetched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for u in items {
                st.execute(params![
                    league,
                    u.name,
                    u.base,
                    u.value_ex,
                    encode_series(&u.sparkline),
                    u.icon_url,
                    at.0
                ])?;
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    /// Precio de un único: `(Exalted, icono, fecha)`.
    pub fn unique_price(
        &self,
        league: &str,
        name: &str,
        base: &str,
    ) -> rusqlite::Result<Option<(f64, Option<String>, Timestamp)>> {
        self.conn
            .query_row(
                "SELECT value_ex, icon_url, fetched_at FROM unique_price WHERE league = ?1 AND name = ?2 AND base = ?3",
                params![league, name, base],
                |r| Ok((r.get(0)?, r.get(1)?, Timestamp(r.get(2)?))),
            )
            .optional()
    }

    /// Iconos por base (raros, mágicos, normales) y por gema, tal como llegan en los anuncios del trade
    /// que la app ya lee (spec 009 US3): sin peticiones propias.
    pub fn save_base_icons(&self, icons: &[(String, String)], at: Timestamp) -> rusqlite::Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO base_icon (base, icon_url, seen_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(base) DO UPDATE SET icon_url = excluded.icon_url, seen_at = excluded.seen_at",
            )?;
            for (base, icon) in icons {
                n += st.execute(params![base, icon, at.0])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Todos los iconos por base guardados: base → URL.
    pub fn base_icons(&self) -> rusqlite::Result<std::collections::HashMap<String, String>> {
        let mut st = self.conn.prepare_cached("SELECT base, icon_url FROM base_icon")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    /// Únicos de la liga con icono: `(nombre, base, Exalted, icono)`.
    pub fn uniques_with_icons(&self, league: &str) -> rusqlite::Result<Vec<(String, String, f64, String)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT name, base, value_ex, icon_url FROM unique_price WHERE league = ?1 AND icon_url IS NOT NULL",
        )?;
        st.query_map(params![league], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect()
    }

    /// Último refresco de los únicos de la liga.
    pub fn uniques_fetched_at(&self, league: &str) -> rusqlite::Result<Option<Timestamp>> {
        let v: Option<i64> = self.conn.query_row(
            "SELECT MAX(fetched_at) FROM unique_price WHERE league = ?1",
            params![league],
            |r| r.get(0),
        )?;
        Ok(v.map(Timestamp))
    }

    /// Guarda un snapshot con sus objetos; devuelve su id. Borra los de hace más de 90 días.
    pub fn save_snapshot(&self, s: &SnapshotRec, items: &[StashItemRec]) -> rusqlite::Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO stash_snapshot (league, account, at, total_ex, appraised_pct, tabs_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![s.league, s.account, s.at.0, s.total_ex, s.appraised_pct, s.tabs_json],
        )?;
        let id = tx.last_insert_rowid();
        Self::insert_items(&tx, id, items)?;
        // El objeto completo solo hace falta en el último snapshot: el resto, sin él (la caché no crece).
        tx.execute(
            "UPDATE stash_item SET item_json = NULL WHERE snapshot_id <> ?1 AND item_json IS NOT NULL",
            params![id],
        )?;
        let old = s.at.0 - SNAPSHOT_DAYS * 86_400;
        tx.execute(
            "DELETE FROM stash_item WHERE snapshot_id IN (SELECT id FROM stash_snapshot WHERE at < ?1)",
            params![old],
        )?;
        tx.execute("DELETE FROM stash_snapshot WHERE at < ?1", params![old])?;
        tx.commit()?;
        Ok(id)
    }

    fn insert_items(tx: &rusqlite::Transaction<'_>, id: i64, items: &[StashItemRec]) -> rusqlite::Result<()> {
        let mut st = tx.prepare_cached(
            "INSERT OR REPLACE INTO stash_item (snapshot_id, listing_id, tab, x, y, w, h, name, base, rarity, stack, icon_url,
                 asked_amount, asked_currency, value_ex, source, item_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        )?;
        for i in items {
            st.execute(params![
                id,
                i.listing_id,
                i.tab,
                i.x,
                i.y,
                i.w,
                i.h,
                i.name,
                i.base,
                i.rarity,
                i.stack,
                i.icon_url,
                i.asked_amount,
                i.asked_currency,
                i.value_ex,
                i.source,
                i.item_json
            ])?;
        }
        Ok(())
    }

    /// Completa un snapshot tras tasar (totales y valores de sus objetos).
    pub fn update_snapshot(&self, s: &SnapshotRec, items: &[StashItemRec]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE stash_snapshot SET total_ex = ?2, appraised_pct = ?3, tabs_json = ?4 WHERE id = ?1",
            params![s.id, s.total_ex, s.appraised_pct, s.tabs_json],
        )?;
        Self::insert_items(&tx, s.id, items)?;
        tx.commit()
    }

    /// Snapshots de la cuenta en la liga, del más reciente al más antiguo.
    pub fn snapshots(&self, league: &str, account: &str, limit: usize) -> rusqlite::Result<Vec<SnapshotRec>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, league, account, at, total_ex, appraised_pct, tabs_json FROM stash_snapshot
             WHERE league = ?1 AND account = ?2 ORDER BY at DESC, id DESC LIMIT ?3",
        )?;
        st.query_map(
            params![league, account, i64::try_from(limit).unwrap_or(100)],
            |r| {
                Ok(SnapshotRec {
                    id: r.get(0)?,
                    league: r.get(1)?,
                    account: r.get(2)?,
                    at: Timestamp(r.get(3)?),
                    total_ex: r.get(4)?,
                    appraised_pct: r.get(5)?,
                    tabs_json: r.get(6)?,
                })
            },
        )?
        .collect()
    }

    pub fn snapshot_items(&self, id: i64) -> rusqlite::Result<Vec<StashItemRec>> {
        let mut st = self.conn.prepare_cached(
            "SELECT listing_id, tab, x, y, w, h, name, base, rarity, stack, icon_url, asked_amount, asked_currency, value_ex, source,
                 item_json
             FROM stash_item WHERE snapshot_id = ?1",
        )?;
        st.query_map(params![id], |r| {
            Ok(StashItemRec {
                listing_id: r.get(0)?,
                tab: r.get(1)?,
                x: r.get(2)?,
                y: r.get(3)?,
                w: r.get(4)?,
                h: r.get(5)?,
                name: r.get(6)?,
                base: r.get(7)?,
                rarity: r.get(8)?,
                stack: r.get(9)?,
                icon_url: r.get(10)?,
                asked_amount: r.get(11)?,
                asked_currency: r.get(12)?,
                value_ex: r.get(13)?,
                source: r.get(14)?,
                item_json: r.get(15)?,
            })
        })?
        .collect()
    }

    /// Añade un objeto de pestaña privada; devuelve su id.
    pub fn add_local_item(&self, league: &str, i: &LocalItemRec) -> rusqlite::Result<i64> {
        self.conn.execute(
            "INSERT INTO stash_local (league, name, base, frame, w, h, icon_url, value_ex, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                league, i.name, i.base, i.frame, i.w, i.h, i.icon_url, i.value_ex, i.at.0
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn local_items(&self, league: &str) -> rusqlite::Result<Vec<LocalItemRec>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, name, base, frame, w, h, icon_url, value_ex, at FROM stash_local WHERE league = ?1 ORDER BY id",
        )?;
        st.query_map(params![league], |r| {
            Ok(LocalItemRec {
                id: r.get(0)?,
                name: r.get(1)?,
                base: r.get(2)?,
                frame: r.get(3)?,
                w: r.get(4)?,
                h: r.get(5)?,
                icon_url: r.get(6)?,
                value_ex: r.get(7)?,
                at: Timestamp(r.get(8)?),
            })
        })?
        .collect()
    }

    pub fn remove_local_item(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM stash_local WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Tasación guardada de un anuncio (la usa quien decide si sigue vigente).
    pub fn appraisal(&self, league: &str, listing_id: &str) -> rusqlite::Result<Option<AppraisalRec>> {
        self.conn
            .query_row(
                "SELECT value_ex, min_ex, max_ex, reliability, total, at FROM appraisal WHERE league = ?1 AND listing_id = ?2",
                params![league, listing_id],
                |r| {
                    Ok(AppraisalRec {
                        value_ex: r.get(0)?,
                        min_ex: r.get(1)?,
                        max_ex: r.get(2)?,
                        reliability: r.get(3)?,
                        total: r.get(4)?,
                        at: Timestamp(r.get(5)?),
                    })
                },
            )
            .optional()
    }

    pub fn put_appraisal(&self, league: &str, listing_id: &str, a: &AppraisalRec) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO appraisal (league, listing_id, value_ex, min_ex, max_ex, reliability, total, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![league, listing_id, a.value_ex, a.min_ex, a.max_ex, a.reliability, a.total, a.at.0],
        )?;
        self.conn.execute(
            "DELETE FROM appraisal WHERE at < ?1",
            params![a.at.0 - SNAPSHOT_DAYS * 86_400],
        )?;
        Ok(())
    }

    /// Hasta `days` medias diarias en Divine, de la más antigua a la más reciente.
    pub fn daily_series(&self, league: &str, item_id: &str, days: usize) -> rusqlite::Result<Vec<f64>> {
        let mut st = self.conn.prepare_cached(
            "SELECT avg_value_divine FROM price_daily WHERE league = ?1 AND item_id = ?2 ORDER BY day DESC LIMIT ?3",
        )?;
        let mut v: Vec<f64> = st
            .query_map(params![league, item_id, i64::try_from(days).unwrap_or(7)], |r| {
                r.get(0)
            })?
            .collect::<rusqlite::Result<_>>()?;
        v.reverse();
        Ok(v)
    }

    /// Precio exacto por nombre (sin distinguir mayúsculas), siempre filtrado por liga.
    pub fn lookup(&self, league: &str, name: &str, now: Timestamp) -> rusqlite::Result<Option<CachedPrice>> {
        let sql = format!(
            "SELECT {} FROM price WHERE league = ?1 AND name = ?2 COLLATE NOCASE ORDER BY fetched_at DESC LIMIT 1",
            Self::COLS
        );
        self.conn
            .query_row(&sql, params![league, name], |r| Self::row_to_price(r, now))
            .optional()
    }

    /// Búsqueda por texto: primero los que empiezan por `q`, luego los que lo contienen; por volumen.
    pub fn search(
        &self,
        league: &str,
        q: &str,
        limit: usize,
        now: Timestamp,
    ) -> rusqlite::Result<Vec<CachedPrice>> {
        let esc = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        let sql = format!(
            "SELECT {} FROM price WHERE league = ?1 AND name LIKE ?2 ESCAPE '\\'
             ORDER BY (name LIKE ?3 ESCAPE '\\') DESC, COALESCE(volume, 0) DESC, name LIMIT ?4",
            Self::COLS
        );
        let mut st = self.conn.prepare_cached(&sql)?;
        st.query_map(
            params![
                league,
                format!("%{esc}%"),
                format!("{esc}%"),
                i64::try_from(limit).unwrap_or(50)
            ],
            |r| Self::row_to_price(r, now),
        )?
        .collect()
    }

    /// Caducidad más próxima de los precios de la liga (`None` si no hay precios).
    pub fn next_expiry(&self, league: &str) -> rusqlite::Result<Option<Timestamp>> {
        let v: Option<i64> = self.conn.query_row(
            "SELECT MIN(expires_at) FROM price WHERE league = ?1",
            params![league],
            |r| r.get(0),
        )?;
        Ok(v.map(Timestamp))
    }

    /// Momento del último refresco de la liga (`None` si no hay precios).
    pub fn last_fetch(&self, league: &str) -> rusqlite::Result<Option<Timestamp>> {
        let v: Option<i64> = self.conn.query_row(
            "SELECT MAX(fetched_at) FROM price WHERE league = ?1",
            params![league],
            |r| r.get(0),
        )?;
        Ok(v.map(Timestamp))
    }

    pub fn save_source_state(&self, source: SourceId, g: &SourceGuard) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO source_state (source, status, last_ok_at, next_allowed_at, last_error) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source) DO UPDATE SET status = excluded.status, last_ok_at = excluded.last_ok_at,
                 next_allowed_at = excluded.next_allowed_at, last_error = excluded.last_error",
            params![source.as_str(), g.status.as_str(), g.last_ok_at.map(|t| t.0), g.next_allowed_at.map(|t| t.0), g.last_error],
        )?;
        Ok(())
    }

    pub fn source_status(&self, source: SourceId) -> rusqlite::Result<Option<SourceStatus>> {
        let s: Option<String> = self
            .conn
            .query_row(
                "SELECT status FROM source_state WHERE source = ?1",
                params![source.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(s.map(|s| match s.as_str() {
            "error" => SourceStatus::Error,
            "limited" => SourceStatus::Limited,
            "offline" => SourceStatus::Offline,
            _ => SourceStatus::Ok,
        }))
    }

    /// Ligas con historial diario que ya no figuran entre las vigentes (T047).
    pub fn ended_leagues_with_history(&self, active: &[String]) -> rusqlite::Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare("SELECT DISTINCT league FROM price_daily ORDER BY league")?;
        let all: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(all.into_iter().filter(|l| !active.contains(l)).collect())
    }

    /// Archiva el historial de `league` en `archive-<liga>.sqlite` junto a la caché y lo borra de ella.
    pub fn archive_league(&self, league: &str) -> rusqlite::Result<PathBuf> {
        let safe: String = league
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let dest = self.path.with_file_name(format!("archive-{safe}.sqlite"));
        self.conn
            .execute("ATTACH DATABASE ?1 AS arch", params![dest.to_string_lossy()])?;
        let r = (|| -> rusqlite::Result<()> {
            self.conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS arch.price_daily (league TEXT NOT NULL, item_id TEXT NOT NULL, day TEXT NOT NULL,
                     avg_value_divine REAL NOT NULL, samples INTEGER NOT NULL, source TEXT NOT NULL, PRIMARY KEY (league, item_id, day));",
            )?;
            self.conn.execute(
                "INSERT OR REPLACE INTO arch.price_daily SELECT * FROM price_daily WHERE league = ?1",
                params![league],
            )?;
            Ok(())
        })();
        self.conn.execute("DETACH DATABASE arch", [])?;
        r?;
        self.delete_league_history(league)?;
        Ok(dest)
    }

    /// Borra el historial y los precios de `league`.
    pub fn delete_league_history(&self, league: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM price_daily WHERE league = ?1", params![league])?;
        self.conn
            .execute("DELETE FROM price WHERE league = ?1", params![league])?;
        Ok(())
    }

    /// Filas del resumen diario (para tests y diagnóstico).
    pub fn daily_rows(&self, league: &str) -> rusqlite::Result<Vec<(String, String, f64, i64)>> {
        let mut st = self.conn.prepare("SELECT item_id, day, avg_value_divine, samples FROM price_daily WHERE league = ?1 ORDER BY item_id, day")?;
        st.query_map(params![league], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect()
    }
}
