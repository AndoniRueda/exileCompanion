//! Hilo de refresco de ligas y precios (T044, FR-008a, FR-012, FR-014).
//!
//! - Sin `PoE2` en marcha está bloqueado en `recv()`: 0 peticiones y 0 CPU (SC-010).
//! - `GameStarted`: refresca ligas y los precios caducados de inmediato.
//! - Con el juego en marcha, espera hasta la próxima caducidad y refresca.
//! - `RefreshNow`/`LeagueChanged`: acciones del usuario, se atienden siempre.
//! - poe.ninja es la fuente primaria; si falla una categoría, se prueba poe2scout.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use ec_core::events::{AppEvent, EventSender, SourceId, WarningKind};
use ec_core::time::Timestamp;

use crate::cache::Cache;
use crate::guard::SourceGuard;
use crate::http::Http;
use crate::league::{LeagueSelection, LeagueSource, NinjaLeagues, ScoutLeagues, select_current_league};
use crate::model::{Category, League, SourceError};
use crate::ninja::{NinjaPrices, PriceSource};
use crate::scout::ScoutPrices;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    GameStarted,
    GameStopped,
    RefreshNow,
    LeagueChanged(String),
    SetRefreshMinutes(u16),
    Shutdown,
}

pub struct Settings {
    pub cache_path: PathBuf,
    pub saved_league: Option<String>,
    pub refresh_minutes: u16,
}

/// Manejador del hilo. Al soltarlo se pide el cierre.
pub struct Refresher {
    tx: Sender<Command>,
}

impl Refresher {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for Refresher {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    GameStarted,
    Expired,
    Manual,
    LeagueChanged,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Reason::GameStarted => "game_started",
            Reason::Expired => "expired",
            Reason::Manual => "manual",
            Reason::LeagueChanged => "league_changed",
        }
    }
}

struct Worker {
    http: Http,
    cache: Cache,
    events: EventSender,
    league: Option<String>,
    game_running: bool,
    refresh_minutes: u16,
    guards: HashMap<SourceId, SourceGuard>,
    leagues_fetched_at: Option<Timestamp>,
}

/// Arranca el hilo. `cache_recreated` se notifica como aviso si la caché estaba dañada.
pub fn spawn(events: EventSender, settings: Settings) -> Result<Refresher, String> {
    let opened = Cache::open(&settings.cache_path).map_err(|e| e.to_string())?;
    if opened.recreated {
        events.send(AppEvent::Warning(WarningKind::CacheRecreated));
    }
    let (tx, rx) = mpsc::channel();
    let mut w = Worker {
        http: Http::new(),
        cache: opened.cache,
        events,
        league: settings.saved_league.clone(),
        game_running: false,
        refresh_minutes: settings.refresh_minutes,
        guards: HashMap::new(),
        leagues_fetched_at: None,
    };
    std::thread::Builder::new()
        .name("refresh".into())
        .spawn(move || {
            w.announce_cached_leagues();
            // FR-008a: en el primer arranque (sin liga guardada) se consultan las ligas una vez.
            if settings.saved_league.is_none() {
                w.refresh_leagues();
                w.check_ended_leagues();
            }
            loop {
                let cmd = match w.next_wait() {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(d) => rx.recv_timeout(d),
                };
                match cmd {
                    Ok(Command::GameStarted) => {
                        w.game_running = true;
                        w.refresh(Reason::GameStarted, false);
                    }
                    Ok(Command::GameStopped) => w.game_running = false,
                    Ok(Command::RefreshNow) => w.refresh(Reason::Manual, true),
                    Ok(Command::LeagueChanged(l)) => {
                        w.league = Some(l);
                        w.refresh(Reason::LeagueChanged, false);
                    }
                    Ok(Command::SetRefreshMinutes(m)) => w.refresh_minutes = m,
                    Err(RecvTimeoutError::Timeout) => w.refresh(Reason::Expired, false),
                    Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            tracing::debug!("hilo de refresco terminado");
        })
        .map_err(|e| e.to_string())?;
    Ok(Refresher { tx })
}

impl Worker {
    fn ttl_secs(&self) -> i64 {
        i64::from(self.refresh_minutes) * 60
    }

    /// Tiempo hasta el próximo refresco automático (`None` = esperar órdenes indefinidamente).
    fn next_wait(&self) -> Option<Duration> {
        if !self.game_running {
            return None;
        }
        let now = Timestamp::now();
        let due = self
            .league
            .as_deref()
            // Próximo refresco = último refresco + TTL (no MIN(expires_at): una fila huérfana no debe provocar bucles).
            .and_then(|l| self.cache.last_fetch(l).ok().flatten())
            .map_or_else(|| now.plus_secs(60), |t| t.plus_secs(self.ttl_secs()));
        let guard_wait = self
            .guards
            .get(&SourceId::PoeNinja)
            .map_or(0, |g| g.wait_secs(now));
        let secs = (due.0 - now.0).max(5).max(i64::try_from(guard_wait).unwrap_or(0));
        Some(Duration::from_secs(u64::try_from(secs).unwrap_or(60)))
    }

    /// Envía a la UI las ligas guardadas (para poder elegir sin conexión).
    fn announce_cached_leagues(&self) {
        if let Ok(leagues) = self.cache.leagues()
            && !leagues.is_empty()
        {
            let sel = select_current_league(Ok(leagues), || Ok(Vec::new()), self.league.as_deref());
            self.send_selection(&sel, false);
        }
    }

    fn guard(&mut self, id: SourceId) -> &mut SourceGuard {
        self.guards.entry(id).or_default()
    }

    /// Ejecuta una petición respetando el guard de la fuente.
    fn guarded<T>(
        &mut self,
        id: SourceId,
        f: impl FnOnce(&Http) -> Result<T, SourceError>,
    ) -> Option<Result<T, SourceError>> {
        let now = Timestamp::now();
        let wait = self.guard(id).wait_secs(now);
        if wait > 2 {
            return None; // limitada o en backoff: no se insiste
        }
        if wait > 0 {
            std::thread::sleep(Duration::from_secs(wait));
        }
        self.guard(id).on_request(Timestamp::now());
        let r = f(&self.http);
        let now = Timestamp::now();
        match &r {
            Ok(_) => self.guard(id).on_success(now),
            Err(e) => {
                tracing::warn!(source = id.as_str(), error = %crate::model::short_error(e), "fuente");
                self.guard(id).on_error(now, e);
            }
        }
        let g = self.guard(id).clone();
        let _ = self.cache.save_source_state(id, &g);
        self.events.send(AppEvent::SourceStatus(id, g.status));
        Some(r)
    }

    fn refresh_leagues(&mut self) {
        let primary = self
            .guarded(SourceId::PoeNinja, |h| NinjaLeagues(h).leagues())
            .unwrap_or(Err(SourceError::Network("en espera".into())));
        let mut secondary: Option<Result<Vec<League>, SourceError>> = None;
        if !matches!(&primary, Ok(l) if !l.is_empty()) {
            secondary = self.guarded(SourceId::Poe2Scout, |h| ScoutLeagues(h).leagues());
        }
        let cached = self.cache.leagues().unwrap_or_default();
        let sel = select_current_league(
            primary,
            || secondary.unwrap_or(Err(SourceError::Network("en espera".into()))),
            self.league.as_deref(),
        );
        let sel = if sel.offline && !cached.is_empty() {
            // Sin conexión: se ofrecen las ligas guardadas, manteniendo la marca de "sin conexión".
            let mut s = select_current_league(Ok(cached), || Ok(Vec::new()), self.league.as_deref());
            s.offline = true;
            s
        } else {
            // Solo cuenta como consultado si alguna fuente respondió (si no, al arrancar el juego se reintenta).
            if !sel.offline {
                if let Err(e) = self.cache.upsert_leagues(&sel.leagues) {
                    tracing::warn!(%e, "no se pudieron guardar las ligas");
                }
                self.leagues_fetched_at = Some(Timestamp::now());
            }
            sel
        };
        if let Some(s) = &sel.selected {
            self.league = Some(s.clone());
        }
        self.send_selection(&sel, true);
    }

    fn send_selection(&self, sel: &LeagueSelection, log: bool) {
        if log {
            tracing::info!(selected = ?sel.selected, offline = sel.offline, "ligas");
        }
        self.events.send(AppEvent::Leagues {
            available: sel.leagues.iter().map(|l| l.name.clone()).collect(),
            selected: sel.selected.clone(),
            current: sel.current.clone(),
            offline: sel.offline,
            saved_missing: sel.saved_missing.clone(),
        });
    }

    /// T047: ligas con historial que ya no están vigentes → aviso a la UI (una por aviso).
    fn check_ended_leagues(&self) {
        let Ok(leagues) = self.cache.leagues() else { return };
        let active: Vec<String> = leagues.into_iter().map(|l| l.name).collect();
        if active.is_empty() {
            return;
        }
        for ended in self.cache.ended_leagues_with_history(&active).unwrap_or_default() {
            self.events
                .send(AppEvent::Warning(WarningKind::LeagueEnded(ended)));
        }
    }

    fn refresh(&mut self, reason: Reason, force: bool) {
        let now = Timestamp::now();
        let leagues_old = self.leagues_fetched_at.is_none_or(|t| now.0 - t.0 > 30 * 60);
        if matches!(reason, Reason::GameStarted | Reason::Manual) && (leagues_old || force) {
            self.refresh_leagues();
            self.check_ended_leagues();
        }
        let Some(league) = self.league.clone() else {
            tracing::info!(reason = reason.as_str(), "refresh sin liga: se omite");
            return;
        };
        let ttl_secs = self.ttl_secs();
        let fresh = self
            .cache
            .last_fetch(&league)
            .ok()
            .flatten()
            .is_some_and(|t| t.plus_secs(ttl_secs).0 > now.0);
        if fresh && !force {
            tracing::debug!(reason = reason.as_str(), "precios vigentes: no se refresca");
            // Los únicos llevan su propia fecha (p. ej. la primera vez tras actualizar la app).
            self.refresh_uniques(&league, ttl_secs);
            return;
        }

        let ttl = self.ttl_secs();
        let mut ok_categories = 0;
        let mut scout_needed = false;
        let mut failed = Vec::new();
        for cat in Category::ALL {
            let res = self.guarded(SourceId::PoeNinja, |h| NinjaPrices(h).fetch(&league, cat));
            match res {
                Some(Ok(lines)) if !lines.is_empty() => {
                    if self.store(&league, &lines, SourceId::PoeNinja, ttl) {
                        ok_categories += 1;
                    }
                }
                _ => {
                    scout_needed = true;
                    failed.push(cat);
                }
            }
        }
        if scout_needed {
            // Fallback por categoría (FR-008 / research.md R7).
            let http = self.http.clone();
            let scout = ScoutPrices::new(&http);
            for cat in failed {
                if let Some(Ok(lines)) = self.guarded(SourceId::Poe2Scout, |_| scout.fetch(&league, cat))
                    && !lines.is_empty()
                    && self.store(&league, &lines, SourceId::Poe2Scout, ttl)
                {
                    ok_categories += 1;
                }
            }
        }
        self.refresh_uniques(&league, ttl);
        tracing::info!(reason = reason.as_str(), league = %league, categorias = ok_categories, "refresh");
        if ok_categories > 0 {
            self.events.send(AppEvent::PricesUpdated {
                league,
                at: Timestamp::now(),
            });
        }
    }

    /// Precios de únicos de poe2scout (spec 004 FR-005a), con el mismo TTL que el resto.
    fn refresh_uniques(&mut self, league: &str, ttl: i64) {
        let now = Timestamp::now();
        let fresh = self
            .cache
            .uniques_fetched_at(league)
            .ok()
            .flatten()
            .is_some_and(|t| t.plus_secs(ttl).0 > now.0);
        if fresh {
            return;
        }
        if let Some(Ok(items)) = self.guarded(SourceId::Poe2Scout, |h| crate::scout::fetch_uniques(h, league))
        {
            match self.cache.upsert_uniques(league, &items, Timestamp::now()) {
                Ok(n) => tracing::info!(unicos = n, "precios de únicos"),
                Err(e) => tracing::error!(%e, "no se pudieron guardar los únicos"),
            }
        }
    }

    fn store(&self, league: &str, lines: &[crate::model::PriceLine], source: SourceId, ttl: i64) -> bool {
        match self
            .cache
            .upsert_prices(league, lines, source, Timestamp::now(), ttl)
        {
            Ok(_) => true,
            Err(e) => {
                tracing::error!(%e, "no se pudieron guardar los precios");
                false
            }
        }
    }
}
