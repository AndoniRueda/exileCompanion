//! Estado del alijo en la app (spec 004): lo que llega del hilo de trade, su valoración con la caché y
//! los snapshots. El dibujo está en `stash_view`.

use std::collections::HashMap;

use ec_core::time::Timestamp;
use ec_prices::cache::{AppraisalRec, Cache, SnapshotRec, StashItemRec};
use ec_stash::{Diff, Prices, Source, StashItem, Tab, Totals, Valued};

/// Pestaña de los objetos de pestañas privadas añadidos desde el price check (US4).
pub const LOCAL_TAB: &str = "Privada (local)";
const LOCAL_PREFIX: &str = "local:";

pub fn is_local(i: &StashItem) -> bool {
    i.listing_id.starts_with(LOCAL_PREFIX)
}

/// Id local de un objeto de `LOCAL_TAB`.
pub fn local_id(i: &StashItem) -> Option<i64> {
    i.listing_id.strip_prefix(LOCAL_PREFIX)?.parse().ok()
}

/// Tamaño aproximado en casillas según la clase del objeto copiado.
pub fn size_for_class(class: &str) -> (u32, u32) {
    match class {
        "Body Armours" | "Two Hand Swords" | "Two Hand Axes" | "Two Hand Maces" | "Bows" | "Crossbows"
        | "Staves" | "Quarterstaves" | "Spears" => (2, 3),
        "Gloves" | "Boots" | "Helmets" | "Shields" | "Foci" | "Bucklers" => (2, 2),
        "Belts" => (2, 1),
        "One Hand Swords" | "One Hand Axes" | "One Hand Maces" | "Sceptres" | "Wands" | "Daggers"
        | "Claws" | "Flails" => (1, 3),
        "Flasks" | "Life Flasks" | "Mana Flasks" | "Charms" => (1, 2),
        _ => (1, 1),
    }
}

/// Una tasación se reutiliza durante este tiempo (FR-005).
const APPRAISAL_TTL: i64 = 24 * 3600;
/// Segundos medios por raro con el límite del trade (para el tiempo estimado).
pub const SECS_PER_APPRAISAL: f64 = 2.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Grid,
    List,
}

/// Cola de tasación en marcha.
#[derive(Debug, Clone, Default)]
pub struct Appraising {
    pub total: usize,
    pub done: usize,
    /// Hasta cuándo (s desde la época) espera por el límite del trade.
    pub waiting_until: Option<f64>,
}

/// Sesión del trade para leer tus anuncios.
#[derive(Debug, Default)]
pub struct SessionState {
    /// Hay una guardada (cifrada con DPAPI).
    pub saved: bool,
    /// Lo que se escribe en el campo (no se guarda en claro en ningún sitio).
    pub edit: String,
}

/// Login de GGG en curso para obtener la sesión (ventana `WebView2` en un proceso hijo).
#[derive(Default)]
pub struct Login {
    pub busy: bool,
    pub child: Option<std::process::Child>,
}

#[derive(Default)]
pub struct StashState {
    pub login: Login,
    /// Sesión del trade: sin ella el trade ya no deja leer tus anuncios.
    pub session: SessionState,
    pub items: Vec<StashItem>,
    pub tabs: Vec<Tab>,
    /// Pestaña elegida (índice en `tabs`).
    pub tab: usize,
    pub layout: Layout,
    /// Petición en curso (respuestas con otro número se ignoran).
    pub seq: u64,
    /// Leyendo: (leídos, total).
    pub loading: Option<(usize, usize)>,
    /// La lectura espera al límite del trade hasta este momento (s desde la época).
    pub load_wait: Option<f64>,
    pub errors: Vec<String>,
    pub appraising: Option<Appraising>,
    /// Snapshot de la última actualización (se completa al tasar).
    pub snapshot: Option<SnapshotRec>,
    /// Snapshots guardados, del más reciente al más antiguo.
    pub history: Vec<SnapshotRec>,
    pub diff: Option<Diff>,
    /// Los objetos salen de un snapshot guardado (sin mods ni posibilidad de tasar hasta Actualizar).
    pub from_snapshot: bool,
    /// Texto del recuadro de la cuenta en la vista.
    pub account_edit: String,
    /// Ya se cargó el último snapshot de disco.
    pub loaded_once: bool,
    /// El trade pidió esperar: momento (s desde la época) en que la app vuelve a actualizar sola.
    pub retry_at: Option<f64>,
    /// Lectura nueva en marcha: lo que se ve es lo anterior y se sustituye al llegar el primer lote.
    replace_on_data: bool,
    /// Objetos de pestañas privadas (se guardan aparte: el trade no los ve).
    local: Vec<StashItem>,
}

/// Precios desde la caché local y las tasas de cambio.
pub struct CachePrices<'a> {
    pub cache: Option<&'a Cache>,
    pub league: &'a str,
    pub rates: &'a HashMap<String, f64>,
    pub now: Timestamp,
}

impl Prices for CachePrices<'_> {
    fn exchange(&self, name: &str) -> Option<f64> {
        let p = self.cache?.lookup(self.league, name, self.now).ok().flatten()?;
        Some(p.value_exalted()).filter(|v| *v > 0.0)
    }

    fn unique(&self, name: &str, base: &str) -> Option<f64> {
        self.cache?
            .unique_price(self.league, name, base)
            .ok()
            .flatten()
            .map(|u| u.0)
    }

    fn appraisal(&self, listing_id: &str) -> Option<f64> {
        let a = self.cache?.appraisal(self.league, listing_id).ok().flatten()?;
        (self.now.0 - a.at.0 < APPRAISAL_TTL)
            .then_some(a.value_ex)
            .flatten()
    }

    fn rate(&self, currency: &str) -> Option<f64> {
        self.rates.get(currency).copied()
    }
}

impl StashState {
    pub fn totals(&self) -> Totals {
        ec_stash::totals(&self.items)
    }

    pub fn tab_totals(&self, t: &Tab) -> Totals {
        ec_stash::totals(t.items.iter().map(|&i| &self.items[i]))
    }

    pub fn busy(&self) -> bool {
        self.loading.is_some()
    }

    /// Empieza una lectura nueva: borra lo anterior.
    pub fn start(&mut self, seq: u64) {
        // Con una lectura en marcha ya no se carga el snapshot guardado encima.
        self.loaded_once = true;
        self.seq = seq;
        // Lo anterior se sigue viendo hasta que llegan datos nuevos (p. ej. durante una espera del trade).
        self.replace_on_data = true;
        self.errors.clear();
        self.loading = Some((0, 0));
        self.load_wait = None;
        self.appraising = None;
        self.diff = None;
        self.retry_at = None;
    }

    pub fn add_listings(&mut self, results: &[serde_json::Value]) {
        if std::mem::take(&mut self.replace_on_data) {
            self.items.retain(is_local);
            self.from_snapshot = false;
        }
        self.items
            .extend(results.iter().filter_map(StashItem::from_listing));
    }

    /// Objetos de pestañas privadas desde la caché, colocados en orden en una rejilla de 12 de ancho.
    pub fn set_local(&mut self, recs: Vec<ec_prices::cache::LocalItemRec>) {
        let mut taken = std::collections::HashSet::new();
        self.local = recs
            .into_iter()
            .map(|r| {
                let w = u32::try_from(r.w).unwrap_or(1).clamp(1, 2);
                let h = u32::try_from(r.h).unwrap_or(1).clamp(1, 4);
                let (x, y) = ec_stash::free_spot(&mut taken, ec_stash::GRID_NORMAL, w, h);
                StashItem {
                    listing_id: format!("{LOCAL_PREFIX}{}", r.id),
                    tab: LOCAL_TAB.to_owned(),
                    x,
                    y,
                    w,
                    h,
                    item: ec_trade::client::ListedItem {
                        name: r.name,
                        base: r.base,
                        frame: u8::try_from(r.frame).unwrap_or(0),
                        icon: r.icon_url,
                        ..Default::default()
                    },
                    raw: serde_json::Value::Null,
                    stack: None,
                    asked: None,
                    value: Some(Valued {
                        ex: r.value_ex,
                        source: Source::Appraisal,
                    }),
                    packed: false,
                }
            })
            .collect();
        self.items.retain(|i| !is_local(i));
        self.items.extend(self.local.iter().cloned());
        self.rebuild_tabs();
    }

    fn rebuild_tabs(&mut self) {
        let current = self.tabs.get(self.tab).map(|t| t.name.clone());
        self.tabs = ec_stash::build_tabs(&mut self.items);
        self.tab = current
            .and_then(|n| self.tabs.iter().position(|t| t.name == n))
            .unwrap_or(0);
    }

    /// Valora todo y reconstruye las pestañas (también tras cada tasación). Los objetos locales
    /// conservan el valor con que se añadieron.
    pub fn revalue(&mut self, p: &dyn Prices) {
        self.items.retain(|i| !is_local(i));
        ec_stash::value_all(&mut self.items, p);
        self.items.extend(self.local.iter().cloned());
        self.rebuild_tabs();
    }

    /// Objetos que la cola tiene que tasar: `(id del anuncio, JSON del objeto)`, lo más prometedor
    /// primero (precio que pides y, después, número de mods buenos). Con `low`, los raros de mods bajos.
    pub fn to_appraise(&self, low: bool) -> Vec<(String, serde_json::Value)> {
        let mut v: Vec<&StashItem> = self
            .items
            .iter()
            .filter(|i| !i.raw.is_null())
            .filter(|i| {
                if low {
                    i.value.is_some_and(|v| v.source == Source::Junk)
                } else {
                    ec_stash::needs_appraisal(i)
                }
            })
            .collect();
        let key = |i: &StashItem| {
            let asked = i
                .value
                .filter(|v| v.source == Source::Asked)
                .map_or(0.0, |v| v.ex);
            (asked, ec_stash::good_mods(&i.raw))
        };
        v.sort_by(|a, b| {
            let (ka, kb) = (key(a), key(b));
            kb.0.total_cmp(&ka.0).then(kb.1.cmp(&ka.1))
        });
        v.into_iter()
            .map(|i| (i.listing_id.clone(), i.raw.clone()))
            .collect()
    }

    /// Lectura terminada: snapshot nuevo, historial y diferencias con el anterior (FR-006).
    pub fn finish(&mut self, cache: Option<&Cache>, league: &str, account: &str) {
        self.loading = None;
        self.load_wait = None;
        if std::mem::take(&mut self.replace_on_data) {
            if !self.errors.is_empty() {
                return; // falló sin traer nada: se queda lo anterior
            }
            // Lectura completa sin ningún anuncio: el alijo está vacío de verdad (salvo lo local).
            self.items.retain(is_local);
            self.rebuild_tabs();
            self.from_snapshot = false;
        }
        let Some(cache) = cache else { return };
        if self.items.is_empty() && !self.errors.is_empty() {
            return; // nada leído: no se guarda un snapshot vacío por un error
        }
        let prev = cache
            .snapshots(league, account, 1)
            .ok()
            .and_then(|s| s.into_iter().next());
        let prev_items = prev
            .as_ref()
            .and_then(|s| cache.snapshot_items(s.id).ok())
            .unwrap_or_default();
        let mut snap = self.snapshot_rec(league, account);
        match cache.save_snapshot(&snap, &self.item_recs()) {
            Ok(id) => snap.id = id,
            Err(e) => tracing::warn!(%e, "alijo: no se pudo guardar el snapshot"),
        }
        self.snapshot = Some(snap);
        if prev.is_some() {
            self.diff = Some(self.diff_with(&prev_items));
        }
        self.history = cache.snapshots(league, account, 60).unwrap_or_default();
    }

    fn diff_with(&self, prev: &[StashItemRec]) -> Diff {
        let a: Vec<ec_stash::DiffRow<'_>> = prev
            .iter()
            .map(|r| (r.listing_id.as_str(), r.name.as_str(), r.value_ex.unwrap_or(0.0)))
            .collect();
        let b: Vec<ec_stash::DiffRow<'_>> = self
            .items
            .iter()
            .map(|i| {
                (
                    i.listing_id.as_str(),
                    display_name(i),
                    i.value.map_or(0.0, |v| v.ex),
                )
            })
            .collect();
        ec_stash::diff(&a, &b)
    }

    fn snapshot_rec(&self, league: &str, account: &str) -> SnapshotRec {
        let t = self.totals();
        let tabs: Vec<serde_json::Value> = self
            .tabs
            .iter()
            .map(|tab| {
                let tt = self.tab_totals(tab);
                serde_json::json!({"name": tab.name, "total_ex": tt.total_ex, "items": tt.items})
            })
            .collect();
        SnapshotRec {
            id: self.snapshot.as_ref().map_or(0, |s| s.id),
            league: league.to_owned(),
            account: account.to_owned(),
            at: self.snapshot.as_ref().map_or_else(Timestamp::now, |s| s.at),
            total_ex: t.total_ex,
            appraised_pct: t.appraised_pct(),
            tabs_json: serde_json::Value::Array(tabs).to_string(),
        }
    }

    fn item_recs(&self) -> Vec<StashItemRec> {
        self.items
            .iter()
            .map(|i| StashItemRec {
                listing_id: i.listing_id.clone(),
                tab: i.tab.clone(),
                x: i64::from(i.x),
                y: i64::from(i.y),
                w: i64::from(i.w),
                h: i64::from(i.h),
                name: i.item.name.clone(),
                base: i.item.base.clone(),
                rarity: i.item.frame.to_string(),
                stack: i.stack.map(i64::from),
                icon_url: i.item.icon.clone(),
                asked_amount: i.asked.as_ref().map(|a| a.0),
                asked_currency: i.asked.as_ref().map(|a| a.1.clone()),
                value_ex: i.value.map(|v| v.ex),
                source: i.value.map_or(Source::Asked, |v| v.source).as_str().to_owned(),
                item_json: (!i.raw.is_null()).then(|| i.raw.to_string()),
            })
            .collect()
    }

    /// Tasación recibida: se guarda, se revalora y se completa el snapshot de esta actualización.
    pub fn on_appraised(
        &mut self,
        cache: Option<&Cache>,
        league: &str,
        id: &str,
        est: Option<ec_trade::Estimate>,
        total: u32,
    ) {
        if let Some(a) = &mut self.appraising {
            a.done += 1;
            a.waiting_until = None;
            if a.done >= a.total {
                self.appraising = None;
            }
        }
        let Some(cache) = cache else { return };
        let rec = AppraisalRec {
            value_ex: est.map(|e| e.value_ex),
            min_ex: est.map(|e| e.min_ex),
            max_ex: est.map(|e| e.max_ex),
            reliability: est.map(|e| e.reliability.label_es().to_owned()),
            total,
            at: Timestamp::now(),
        };
        if let Err(e) = cache.put_appraisal(league, id, &rec) {
            tracing::warn!(%e, "alijo: no se pudo guardar la tasación");
        }
    }

    /// Guarda en el snapshot actual los valores tras tasar.
    pub fn update_snapshot(&mut self, cache: Option<&Cache>, league: &str, account: &str) {
        let (Some(cache), Some(_)) = (cache, &self.snapshot) else {
            return;
        };
        let snap = self.snapshot_rec(league, account);
        if let Err(e) = cache.update_snapshot(&snap, &self.item_recs()) {
            tracing::warn!(%e, "alijo: no se pudo actualizar el snapshot");
        }
        self.snapshot = Some(snap);
        self.history = cache.snapshots(league, account, 60).unwrap_or_default();
    }

    /// Al abrir la vista por primera vez: el último snapshot guardado (sin red).
    pub fn load_last(&mut self, cache: Option<&Cache>, league: &str, account: &str) {
        self.loaded_once = true;
        let Some(cache) = cache else { return };
        self.history = cache.snapshots(league, account, 60).unwrap_or_default();
        let Some(last) = self.history.first().cloned() else {
            return;
        };
        let recs = cache.snapshot_items(last.id).unwrap_or_default();
        self.items = recs
            .into_iter()
            .filter(|r| !r.listing_id.starts_with(LOCAL_PREFIX))
            .map(|r| {
                // Con el objeto completo guardado, se ve con sus mods como en el juego (y se puede tasar).
                let raw: serde_json::Value = r
                    .item_json
                    .as_deref()
                    .and_then(|j| serde_json::from_str(j).ok())
                    .unwrap_or(serde_json::Value::Null);
                let mut item = if raw.is_null() {
                    ec_trade::client::ListedItem::default()
                } else {
                    ec_trade::client::listed_item(&raw)
                };
                if item.name.is_empty() && item.base.is_empty() {
                    item.name = r.name;
                    item.base = r.base;
                }
                item.frame = r.rarity.parse().unwrap_or(item.frame);
                if item.icon.is_none() {
                    item.icon = r.icon_url;
                }
                StashItem {
                    listing_id: r.listing_id,
                    tab: r.tab,
                    x: u32::try_from(r.x).unwrap_or(0),
                    y: u32::try_from(r.y).unwrap_or(0),
                    w: u32::try_from(r.w).unwrap_or(1).max(1),
                    h: u32::try_from(r.h).unwrap_or(1).max(1),
                    item,
                    raw,
                    stack: r.stack.and_then(|s| u32::try_from(s).ok()),
                    asked: r.asked_amount.zip(r.asked_currency),
                    value: r.value_ex.map(|ex| Valued {
                        ex,
                        source: Source::parse(&r.source),
                    }),
                    packed: false,
                }
            })
            .collect();
        self.items.extend(self.local.iter().cloned());
        self.tabs = ec_stash::build_tabs(&mut self.items);
        self.snapshot = Some(last);
        self.from_snapshot = true;
    }
}

/// Nombre que se muestra: el propio (raros y únicos) o la base.
pub fn display_name(i: &StashItem) -> &str {
    if i.item.name.is_empty() {
        &i.item.base
    } else {
        &i.item.name
    }
}
