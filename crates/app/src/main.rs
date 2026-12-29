//! exileCompanion — herramienta local para Path of Exile 2.
//! No afiliado ni respaldado por Grinding Gear Games.
#![windows_subsystem = "windows"]

mod actions;
mod fonts;
mod hotkeys;
mod icons;
mod main_window;
mod overlay;
mod panel;
mod pricecheck;
mod pricecheck_panel;
mod prices_view;
mod stash;
mod stash_view;
mod stash_window;
mod state;
mod tray;
mod units;

use std::collections::HashMap;
use std::sync::mpsc::Receiver;

use ec_core::config::Config;
use ec_core::events::WarningKind;
use ec_core::events::{self, AppEvent, EventSender};
use ec_core::hotkeys::ActionRegistry;
use ec_core::paths::AppPaths;
use ec_core::time;
use ec_prices::cache::Cache;
use ec_prices::refresh::{self, Command, Refresher};
use eframe::egui::{self, ViewportBuilder, ViewportCommand};

use main_window::{MainWindow, UiCommand, View};
use panel::{Panel, PanelOutcome};
use pricecheck::{CopyError, Reply, TradeRequest, Worker};
use pricecheck_panel::{Currencies, Currency, PanelAction, PriceCheckPanel, View as PcView};
use state::AppState;

/// Títulos de las ventanas que se dibujan sobre el juego.
const OVERLAY_TITLES: [&str; 5] = [
    "exileCompanion overlay",
    "exileCompanion panel",
    "exileCompanion price check",
    "exileCompanion objeto",
    "exileCompanion alijo",
];

struct Args {
    minimized: bool,
    verbose: bool,
}

impl Args {
    fn parse() -> Self {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self {
            minimized: args.iter().any(|a| a == "--minimized"),
            verbose: args.iter().any(|a| a == "--verbose"),
        }
    }
}

// Los indicadores son estados independientes de la UI (ventana oculta, salida, overlay…); agruparlos en
// un enum complicaría el flujo sin ganar nada.
#[allow(clippy::struct_excessive_bools)]
struct App {
    paths: AppPaths,
    config: Config,
    config_warnings: Vec<String>,
    rx: Receiver<AppEvent>,
    #[allow(dead_code)] // lo usarán los hilos de precios (US3–US4)
    tx: EventSender,
    state: AppState,
    window: MainWindow,
    main_hidden: bool,
    /// `--minimized`: eframe muestra la ventana tras el primer frame; hay que volver a ocultarla una vez.
    hide_on_start: bool,
    quitting: bool,
    overlay_enabled: bool,
    /// Visibilidad aplicada al overlay en el último frame.
    overlay_shown: bool,
    /// La ventana del overlay existe (ver ciclo de vida en overlay.rs).
    overlay_created: bool,
    /// Con la ventana principal oculta hay que pedir explícitamente un pase de ui (sin bucles).
    paint_while_hidden: bool,
    last_error: Option<String>,
    registry: ActionRegistry,
    hotkeys: Option<hotkeys::Hotkeys>,
    panel: Panel,
    /// Price check (spec 003): hilo de trabajo y panel junto al cursor.
    pricecheck: Option<Worker>,
    pc_panel: PriceCheckPanel,
    /// Tasas de cambio memorizadas para el panel: (momento, moneda → Exalted).
    rates: (f64, Currencies),
    /// Número de la última petición al trade (para ignorar respuestas atrasadas).
    pc_seq: u64,
    /// Alijo (spec 004): estado compartido por la pestaña y la ventana sobre el juego.
    stash: stash::StashState,
    stash_win: stash_window::StashWindow,
    stash_icons: icons::IconTextures,
    /// Número de la última petición del alijo.
    stash_seq: u64,
    /// Solo en depuración (`EXILE_FAKE_STASH`): datos de prueba que no deben guardarse en la configuración.
    no_save: bool,
    /// Reposo: desde cuándo (s, reloj de egui) no hay ventana principal ni panel; `None` = recortado o activo.
    idle_since: Option<f64>,
    refresher: Option<Refresher>,
    /// Conexión de solo lectura de la UI a la caché (la escritura es del hilo de refresco).
    cache: Option<Cache>,
    /// Último refresco de la liga actual (memorizado; ver `update_last_fetch`).
    last_fetch: Option<time::Timestamp>,
    _tray: Option<tray_icon::TrayIcon>,
    _watcher: ec_win::game_window::GameWatcher,
}

impl App {
    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            self.paint_while_hidden = true;
            tracing::debug!(?ev, "evento");
            match &ev {
                AppEvent::ShowMainWindow => self.show_main(ctx),
                AppEvent::Action(a) if *a == actions::WINDOW_SHOW => self.show_main(ctx),
                AppEvent::Action(a) if *a == actions::DEMO_PANEL => self.toggle_panel(),
                AppEvent::Action(a) if *a == actions::OVERLAY_TOGGLE => {
                    self.overlay_enabled = !self.overlay_enabled;
                    tracing::info!(
                        overlay_enabled = self.overlay_enabled,
                        "overlay activado/ocultado por el usuario"
                    );
                }
                AppEvent::Action(a) if *a == actions::QUIT => self.quit(ctx),
                AppEvent::Action(a) if *a == actions::PRICE_CHECK => self.on_price_check(),
                AppEvent::Action(a) if *a == actions::PRICE_CHECK_CLOSE => self.close_price_check(),
                AppEvent::Action(a) if *a == actions::STASH_TOGGLE => self.toggle_stash_window(),
                AppEvent::Action(a) if *a == actions::STASH_CLOSE => self.close_stash_window(),
                _ => {}
            }
            let before = (
                self.state.game.status,
                self.state.game.overlay_visible(self.overlay_enabled),
            );
            let t = self.state.apply(&ev);
            let after = (
                self.state.game.status,
                self.state.game.overlay_visible(self.overlay_enabled),
            );
            if before != after {
                tracing::info!(estado = ?after.0, overlay_visible = after.1, "juego");
            }
            // Alt+Tab a otra aplicación cierra el panel del price check (como POE Overlay II); con una
            // herramienta de captura delante se queda, para poder hacer la captura.
            if matches!(ev, AppEvent::Game(events::GameEvent::Background)) && self.pc_panel.is_open() {
                self.pc_panel.had_focus = false;
                self.close_price_check();
            }
            if t.close_panel {
                self.close_panel(false);
                // El panel del price check NO se cierra al perder el juego el foco (p. ej. al abrir los
                // recortes de Windows): sigue igual hasta Esc, el atajo o alejar el ratón dentro del juego.
            }
            if let Some(h) = &mut self.hotkeys {
                h.set_active(self.state.game.hotkeys_active());
            }
            self.update_escape();
            if t.game_started {
                tracing::info!("juego en marcha");
                self.send_refresh(Command::GameStarted);
            }
            if t.game_stopped {
                tracing::info!("juego cerrado");
                self.send_refresh(Command::GameStopped);
            }
            if let AppEvent::Leagues {
                selected,
                saved_missing,
                ..
            } = &ev
            {
                self.on_leagues(selected.as_deref(), saved_missing.as_deref());
            }
            if matches!(ev, AppEvent::PricesUpdated { .. } | AppEvent::Leagues { .. }) {
                self.update_last_fetch();
            }
        }
    }

    fn send_refresh(&self, cmd: Command) {
        if let Some(r) = &self.refresher {
            r.send(cmd);
        }
    }

    /// Aplica la liga elegida por el hilo de refresco (US3).
    fn on_leagues(&mut self, selected: Option<&str>, saved_missing: Option<&str>) {
        if let Some(missing) = saved_missing {
            tracing::info!(liga = missing, "la liga guardada ya no existe");
            let w = WarningKind::LeagueEnded(missing.to_owned());
            if !self.state.warnings.contains(&w) {
                self.state.warnings.push(w);
            }
        }
        if let Some(sel) = selected
            && self.config.league.as_deref() != Some(sel)
        {
            self.config.league = Some(sel.to_owned());
            self.save_config();
        }
    }

    fn toggle_panel(&mut self) {
        if self.panel.is_open() {
            self.close_panel(true);
        } else if self.state.game.hotkeys_active() {
            self.panel.open();
            self.state.game.panel_open = true;
        }
    }

    /// Cierra el panel; `refocus_game` devuelve el foco al juego (FR-003a).
    fn close_panel(&mut self, refocus_game: bool) {
        if !self.panel.is_open() {
            return;
        }
        self.panel.close();
        self.state.game.panel_open = false;
        if refocus_game && let Some(hwnd) = ec_win::game_window::find_poe2() {
            ec_win::game_window::focus(hwnd);
        }
    }

    /// Atajo de price check: cierra el panel si está abierto; si no, pide la copia del objeto (FR-001/FR-002).
    fn on_price_check(&mut self) {
        if self.pc_panel.is_open() {
            self.close_price_check();
            return;
        }
        if !self.state.game.hotkeys_active() {
            return;
        }
        if let Some(w) = &self.pricecheck {
            w.copy(self.config.price_check.copy_chord.chord());
        }
    }

    fn close_price_check(&mut self) {
        if !self.pc_panel.is_open() {
            return;
        }
        let refocus = self.pc_panel.had_focus;
        self.pc_panel.close();
        // Hace falta un pase de ui() para que la ventana del panel desaparezca (también con la principal oculta).
        self.paint_while_hidden = true;
        self.pc_panel.had_focus = false;
        self.state.game.panel_open = self.panel.is_open() || self.stash_win.open;
        self.update_escape();
        if refocus && let Some(hwnd) = ec_win::game_window::find_poe2() {
            ec_win::game_window::focus(hwnd);
        }
    }

    fn open_price_check(&mut self, view: PcView, now: f64, auto_close: bool) {
        let anchor = ec_win::input::cursor_pos().unwrap_or((0, 0));
        self.pc_panel.open(view, anchor, auto_close.then_some(now + 2.0));
        self.state.game.panel_open = true;
        self.update_escape();
    }

    /// Esc solo se captura con el juego delante (fuera de él es de la otra aplicación) y va a la ventana
    /// de encima: el price check antes que el alijo.
    fn update_escape(&mut self) {
        let active = self.state.game.hotkeys_active();
        let target = if self.pc_panel.is_open() {
            Some(actions::PRICE_CHECK_CLOSE)
        } else if self.stash_win.open {
            Some(actions::STASH_CLOSE)
        } else {
            None
        };
        if let Some(h) = &mut self.hotkeys {
            match target {
                Some(a) if active => h.set_escape(true, a),
                _ => h.set_escape(false, actions::PRICE_CHECK_CLOSE),
            }
        }
    }

    fn toggle_stash_window(&mut self) {
        if self.stash_win.open {
            self.close_stash_window();
        } else if self.state.game.hotkeys_active() {
            self.stash_win.open = true;
            self.stash_win.had_focus = false;
            self.state.game.panel_open = true;
            self.ensure_stash_loaded();
            self.paint_while_hidden = true;
            self.update_escape();
        }
    }

    fn close_stash_window(&mut self) {
        if !self.stash_win.open {
            return;
        }
        self.stash_win.open = false;
        self.stash_icons.clear();
        self.paint_while_hidden = true;
        self.state.game.panel_open = self.panel.is_open() || self.pc_panel.is_open();
        self.update_escape();
        if std::mem::take(&mut self.stash_win.had_focus)
            && let Some(hwnd) = ec_win::game_window::find_poe2()
        {
            ec_win::game_window::focus(hwnd);
        }
    }

    /// La primera vez que se ve el alijo, el último snapshot guardado (sin red).
    fn reload_local(&mut self) {
        let league = self.config.league.clone().unwrap_or_default();
        let recs = self
            .cache
            .as_ref()
            .and_then(|c| c.local_items(&league).ok())
            .unwrap_or_default();
        self.stash.set_local(recs);
    }

    fn ensure_stash_loaded(&mut self) {
        if self.stash.loaded_once {
            return;
        }
        self.reload_local();
        if let (Some(league), Some(account)) = (self.config.league.as_deref(), self.config.account.as_deref())
        {
            self.stash.load_last(self.cache.as_ref(), league, account);
        }
    }

    fn stash_prices_revalue(&mut self) {
        let rates = self.currency_rates();
        let league = self.config.league.clone().unwrap_or_default();
        let p = stash::CachePrices {
            cache: self.cache.as_ref(),
            league: &league,
            rates: &rates,
            now: time::Timestamp::now(),
        };
        self.stash.revalue(&p);
    }

    fn run_stash(&mut self, cmd: stash_view::StashCommand) {
        use stash_view::StashCommand as C;
        let league = self.config.league.clone();
        match cmd {
            C::SetAccount(a) => {
                tracing::info!("alijo: cuenta configurada");
                self.config.account = Some(a);
                self.save_config();
                self.stash = stash::StashState::default();
                self.ensure_stash_loaded();
            }
            C::Refresh => {
                let (Some(league), Some(account)) = (league, self.config.account.clone()) else {
                    return;
                };
                self.stash_seq += 1;
                self.stash.start(self.stash_seq);
                if let Some(w) = &self.pricecheck {
                    w.trade(TradeRequest::Stash {
                        seq: self.stash_seq,
                        league,
                        account,
                    });
                }
            }
            C::Appraise | C::AppraiseLow => {
                let Some(league) = league else { return };
                let items = self.stash.to_appraise(matches!(cmd, C::AppraiseLow));
                if items.is_empty() {
                    return;
                }
                self.stash.appraising = Some(stash::Appraising {
                    total: items.len(),
                    ..Default::default()
                });
                let rates = self.currency_rates();
                if let Some(w) = &self.pricecheck {
                    w.trade(TradeRequest::Appraise {
                        seq: self.stash.seq,
                        league,
                        items,
                        rates,
                    });
                }
            }
            C::RemoveLocal(id) => {
                if let Some(c) = &self.cache
                    && let Err(e) = c.remove_local_item(id)
                {
                    tracing::warn!(%e, "alijo: no se pudo quitar el objeto");
                }
                self.reload_local();
            }
            C::StopAppraise => {
                self.stash.appraising = None;
                if let Some(w) = &self.pricecheck {
                    w.trade(TradeRequest::StopAppraise);
                }
            }
        }
    }

    /// «Añadir al alijo» del price check: el objeto del panel, con su valor estimado, a la pestaña local.
    fn add_to_stash(&mut self, value_ex: f64) {
        let Some(PcView::Trade { item, result, .. }) = &self.pc_panel.view else {
            return;
        };
        let (w, h) = stash::size_for_class(&item.class);
        let frame = match item.rarity {
            ec_items::Rarity::Magic => 1,
            ec_items::Rarity::Rare => 2,
            ec_items::Rarity::Unique => 3,
            _ => 0,
        };
        // El icono de un anuncio de la misma base (el texto copiado no lo trae).
        let icon = result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r.listings.iter().find_map(|l| l.item.icon.clone()));
        let rec = ec_prices::cache::LocalItemRec {
            id: 0,
            name: item.name.clone().unwrap_or_default(),
            base: item.base.clone(),
            frame,
            w: i64::from(w),
            h: i64::from(h),
            icon_url: icon,
            value_ex,
            at: time::Timestamp::now(),
        };
        let league = self.config.league.clone().unwrap_or_default();
        match self.cache.as_ref().map(|c| c.add_local_item(&league, &rec)) {
            Some(Ok(_)) => {
                tracing::info!("alijo: objeto añadido a la pestaña local");
                // Si el alijo aún no se había cargado, se carga (ya con lo local); si no, solo lo local.
                if self.stash.loaded_once {
                    self.reload_local();
                } else {
                    self.ensure_stash_loaded();
                }
                self.close_price_check();
            }
            Some(Err(e)) => tracing::warn!(%e, "alijo: no se pudo añadir el objeto"),
            None => {}
        }
    }

    fn on_stash_reply(&mut self, r: Reply) {
        let league = self.config.league.clone().unwrap_or_default();
        let account = self.config.account.clone().unwrap_or_default();
        match r {
            Reply::StashProgress { seq, read, total } if seq == self.stash.seq => {
                self.stash.loading = Some((read, total));
                self.stash.load_wait = None;
            }
            Reply::StashListings(seq, results) if seq == self.stash.seq => {
                self.stash.add_listings(&results);
                self.stash_prices_revalue();
            }
            Reply::StashError(seq, e) if seq == self.stash.seq => {
                tracing::warn!(%e, "alijo: error del trade");
                self.stash.errors.push(e);
            }
            Reply::StashWait(seq, w) if seq == self.stash.seq => {
                self.stash.loading = None;
                // Mientras tanto se sigue viendo lo último guardado.
                if self.stash.items.is_empty() {
                    let league = self.config.league.clone().unwrap_or_default();
                    let account = self.config.account.clone().unwrap_or_default();
                    self.stash.load_last(self.cache.as_ref(), &league, &account);
                }
                #[allow(clippy::cast_precision_loss)]
                let at = Self::rates_clock() + w as f64 + 1.0;
                self.stash.retry_at = Some(at);
            }
            Reply::StashDone(seq) if seq == self.stash.seq => {
                self.stash_prices_revalue();
                self.stash.finish(self.cache.as_ref(), &league, &account);
                tracing::info!(objetos = self.stash.items.len(), "alijo: actualizado");
            }
            Reply::Appraised {
                seq,
                id,
                result,
                total,
            } if seq == self.stash.seq => {
                let est = match result {
                    Ok(e) => e,
                    Err(e) => {
                        tracing::info!(%e, "alijo: tasación no completada");
                        None
                    }
                };
                self.stash
                    .on_appraised(self.cache.as_ref(), &league, &id, est, total);
                self.stash_prices_revalue();
                self.stash.update_snapshot(self.cache.as_ref(), &league, &account);
            }
            Reply::Waiting(seq, w) if seq == self.stash.seq => {
                #[allow(clippy::cast_precision_loss)]
                let until = Self::rates_clock() + w as f64;
                if self.stash.loading.is_some() {
                    self.stash.load_wait = Some(until);
                } else if let Some(a) = &mut self.stash.appraising {
                    a.waiting_until = Some(until);
                }
            }
            _ => {}
        }
    }

    /// Monedas del trade (ids de poe.ninja Currency): Exalted por unidad e icono. Se recalculan como mucho
    /// cada 30 s (no en cada frame).
    fn currencies(&mut self) -> Currencies {
        let now = Self::rates_clock();
        if self.rates.1.is_empty() || now - self.rates.0 > 30.0 {
            let list = match (self.cache.as_ref(), self.config.league.as_deref()) {
                (Some(cache), Some(league)) => cache
                    .all_prices(league, time::Timestamp::now())
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let map = list
                .into_iter()
                .filter(|p| p.category == "Currency")
                .map(|p| {
                    let c = Currency {
                        ex: p.value_exalted(),
                        icon: p.icon_url.clone(),
                    };
                    (p.item_id, c)
                })
                .collect();
            self.rates = (now, map);
        }
        self.rates.1.clone()
    }

    /// Monedas en que se muestran los valores (Exalted, Chaos, Divine, Mirror).
    fn units(&mut self) -> units::Units {
        let c = self.currencies();
        units::Units::from_rates(|id| c.get(id).map(|x| x.ex))
    }

    /// Exalted por unidad de cada moneda (lo que necesita el hilo del trade).
    fn currency_rates(&mut self) -> HashMap<String, f64> {
        let mut r: HashMap<String, f64> = self.currencies().into_iter().map(|(k, c)| (k, c.ex)).collect();
        // Aunque la caché esté vacía, un precio en Exalted se puede convertir siempre.
        r.insert("exalted".into(), 1.0);
        r
    }

    fn rates_clock() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64())
    }

    /// Tras 60 s sin ventana principal ni panel del price check, devuelve a Windows la memoria que no se
    /// usa (una vez por periodo de reposo). Con la app en uso no se toca.
    fn maybe_trim_memory(&mut self, ctx: &egui::Context, now: f64) {
        const IDLE: f64 = 60.0;
        let busy = !self.main_hidden
            || self.pc_panel.is_open()
            || self.panel.is_open()
            || self.stash_win.open
            || self.stash.busy()
            || self.stash.appraising.is_some();
        if busy {
            self.idle_since = Some(now);
            return;
        }
        match self.idle_since {
            Some(t) if now - t >= IDLE => {
                ec_win::memory::trim_working_set();
                tracing::debug!("memoria recortada (reposo)");
                self.idle_since = None;
            }
            Some(t) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(IDLE - (now - t) + 0.5)),
            None => {}
        }
    }

    fn handle_pricecheck_replies(&mut self, now: f64) {
        let mut replies = Vec::new();
        if let Some(w) = &self.pricecheck {
            while let Some(r) = w.try_recv() {
                replies.push(r);
            }
        }
        for r in replies {
            match r {
                r @ (Reply::StashProgress { .. }
                | Reply::StashListings(..)
                | Reply::StashError(..)
                | Reply::StashDone(_)
                | Reply::StashWait(..)
                | Reply::Appraised { .. }
                | Reply::Waiting(..)) => {
                    self.paint_while_hidden = true;
                    self.on_stash_reply(r);
                }
                Reply::Copied(Ok(item)) => self.on_item(*item, now),
                Reply::Copied(Err(CopyError::NoItem)) => {
                    self.open_price_check(
                        PcView::Message {
                            text: "No hay ningún objeto bajo el cursor.".into(),
                            link: None,
                        },
                        now,
                        true,
                    );
                }
                Reply::Copied(Err(CopyError::NotAnItem)) => {
                    self.open_price_check(
                        PcView::Message {
                            text: "Objeto no reconocido.".into(),
                            link: None,
                        },
                        now,
                        true,
                    );
                }
                Reply::Copied(Err(CopyError::NotForeground)) => {}
                Reply::Copied(Err(CopyError::Send(e))) => {
                    tracing::warn!(%e, "price check: no se pudo copiar");
                }
                Reply::Query(seq, q) => {
                    if seq == self.pc_seq
                        && let Some(PcView::Trade { query, .. }) = &mut self.pc_panel.view
                    {
                        *query = Some(q);
                    }
                }
                Reply::Failed(seq, e) => {
                    if seq == self.pc_seq
                        && let Some(PcView::Trade {
                            result, searching, ..
                        }) = &mut self.pc_panel.view
                    {
                        *result = Some(Err(e));
                        *searching = false;
                    }
                }
                // Resultados atrasados (de una búsqueda ya sustituida por otra): se ignoran.
                Reply::Result(seq, _, _) if seq != self.pc_seq => {}
                Reply::Result(_, sent, res) => {
                    let league = self.config.league.clone().unwrap_or_default();
                    if let Some(PcView::Trade {
                        item,
                        result,
                        searching,
                        history,
                        ..
                    }) = &mut self.pc_panel.view
                    {
                        // Historial local de tus tasaciones (solo el resultado, sin datos de otros jugadores).
                        if let (Ok(r), Some(cache)) = (&res, self.cache.as_ref()) {
                            let prices: Vec<Option<f64>> = r.listings.iter().map(|l| l.value_ex).collect();
                            let est = ec_trade::estimate(&prices);
                            let rec = ec_prices::cache::CheckRecord {
                                league: league.clone(),
                                // La búsqueda que produjo el resultado (base ya resuelta en los mágicos).
                                base: sent.base.clone(),
                                rarity: format!("{:?}", item.rarity),
                                mode: format!("{:?}", sent.mode),
                                value_ex: est.map(|e| e.value_ex),
                                min_ex: est.map(|e| e.min_ex),
                                max_ex: est.map(|e| e.max_ex),
                                reliability: est.map(|e| e.reliability.label_es().to_owned()),
                                total: r.total,
                                at: time::Timestamp::now(),
                            };
                            // Solo las tasaciones con precio: las búsquedas sin anuncios no dicen nada del valor.
                            if rec.value_ex.is_some()
                                && let Err(e) = cache.record_check(&rec)
                            {
                                tracing::warn!(%e, "no se pudo guardar el historial del price check");
                            }
                            *history = cache.check_history(&league, &sent.base, 5).unwrap_or_default();
                        }
                        *result = Some(res);
                        *searching = false;
                    }
                }
            }
        }
    }

    /// Objeto copiado: caché si es intercambiable (FR-005); trade si es único o raro (FR-006).
    fn on_item(&mut self, item: ec_items::Item, now: f64) {
        let Some(league) = self.config.league.clone() else {
            self.open_price_check(
                PcView::Message {
                    text: "Aún no hay liga: abre el juego o elige la liga en Ajustes.".into(),
                    link: None,
                },
                now,
                true,
            );
            return;
        };
        let cached = self
            .cache
            .as_ref()
            .and_then(|c| {
                c.lookup(&league, &item.base, time::Timestamp::now())
                    .ok()
                    .flatten()
            })
            .filter(|_| item.rarity != ec_items::Rarity::Unique && item.rarity != ec_items::Rarity::Rare);
        if let Some(price) = cached {
            tracing::info!(objeto = %price.name, "price check: precio de la caché");
            self.open_price_check(
                PcView::Exchange {
                    price: Box::new(price),
                    stack: item.stack,
                },
                now,
                false,
            );
            return;
        }
        if matches!(
            item.rarity,
            ec_items::Rarity::Unique
                | ec_items::Rarity::Rare
                | ec_items::Rarity::Magic
                | ec_items::Rarity::Normal
        ) && !item.unidentified
        {
            let history = self
                .cache
                .as_ref()
                .and_then(|c| c.check_history(&league, &item.base, 5).ok())
                .unwrap_or_default();
            let rates = self.currency_rates();
            self.pc_seq += 1;
            if let Some(w) = &self.pricecheck {
                w.trade(TradeRequest::Price {
                    seq: self.pc_seq,
                    item: Box::new(item.clone()),
                    league,
                    rates,
                });
            }
            self.open_price_check(
                PcView::Trade {
                    item: Box::new(item),
                    query: None,
                    result: None,
                    searching: true,
                    history,
                },
                now,
                false,
            );
        } else {
            let link = ec_trade::Query::by_type(&league, &item.base).inline_link();
            self.open_price_check(
                PcView::Message {
                    text: format!("{}: sin precio en poe.ninja ni poe2scout.", item.base),
                    link: Some(link),
                },
                now,
                false,
            );
        }
    }

    fn rebind_hotkeys(&mut self) {
        let (binds, warnings) = self.registry.resolve(&self.config.hotkeys);
        for w in warnings {
            tracing::warn!("{w}");
        }
        if let Some(h) = &mut self.hotkeys {
            h.set_bindings(&binds);
        }
    }

    fn show_main(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        self.main_hidden = false;
    }

    fn hide_main(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.main_hidden = true;
        // FR-013: con la ventana oculta no se guarda ninguna textura de icono.
        self.window.icons.clear();
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn run_command(&mut self, cmd: UiCommand) {
        match cmd {
            UiCommand::SetHotkey {
                action,
                chord,
                clear_other,
            } => {
                self.config
                    .hotkeys
                    .insert(action.to_owned(), chord.unwrap_or_default());
                if let Some(other) = clear_other {
                    self.config.hotkeys.insert(other.to_owned(), String::new());
                }
                self.save_config();
                self.rebind_hotkeys();
                tracing::info!(action, "atajo cambiado");
            }
            UiCommand::SetLeague(league) => {
                tracing::info!(%league, "liga elegida por el usuario");
                self.config.league = Some(league.clone());
                self.save_config();
                self.send_refresh(Command::LeagueChanged(league));
                self.update_last_fetch();
            }
            UiCommand::RefreshNow => self.send_refresh(Command::RefreshNow),
            UiCommand::ArchiveLeague(league) | UiCommand::DeleteLeague(league) if self.cache.is_none() => {
                tracing::warn!(%league, "caché no disponible");
            }
            UiCommand::ArchiveLeague(league) => {
                let result = self.cache.as_ref().map(|c| c.archive_league(&league));
                match result {
                    Some(Ok(p)) => {
                        tracing::info!(
                            %league,
                            fichero = %p.file_name().unwrap_or_default().to_string_lossy(),
                            "historial archivado"
                        );
                        // El aviso solo se quita si funcionó; si no, sigue para poder reintentar.
                        self.state
                            .warnings
                            .retain(|w| *w != WarningKind::LeagueEnded(league.clone()));
                    }
                    Some(Err(e)) => self.last_error = Some(format!("No se pudo archivar {league}: {e}")),
                    None => {}
                }
            }
            UiCommand::DeleteLeague(league) => {
                match self.cache.as_ref().map(|c| c.delete_league_history(&league)) {
                    Some(Ok(())) => {
                        self.state
                            .warnings
                            .retain(|w| *w != WarningKind::LeagueEnded(league.clone()));
                    }
                    Some(Err(e)) => self.last_error = Some(format!("No se pudo borrar {league}: {e}")),
                    None => {}
                }
            }
            UiCommand::SetStatusPanel { pos, save } => {
                self.config.overlay.panels.insert("status".to_owned(), pos.0);
                self.paint_while_hidden = true;
                if save {
                    self.save_config();
                }
            }
            UiCommand::Stash(c) => self.run_stash(c),
            UiCommand::SetCopyChord(c) => {
                self.config.price_check.copy_chord = c;
                self.save_config();
            }
            UiCommand::SetAutostart(on) => {
                let result = std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| ec_win::autostart::set(on, &exe));
                match result {
                    Ok(()) => {
                        self.config.autostart = on;
                        self.last_error = None;
                        self.save_config();
                    }
                    Err(e) => {
                        tracing::warn!(%e, "autoarranque");
                        self.last_error = Some(format!("No se pudo cambiar el autoarranque: {e}"));
                    }
                }
            }
        }
    }

    fn save_config(&self) {
        if self.no_save {
            return;
        }
        if let Err(e) = self.config.save(&self.paths.config_file()) {
            tracing::warn!(%e, "no se pudo guardar la configuración");
        }
    }

    /// Recalcula la hora del último refresco de la liga actual (solo cuando cambia algo, no en cada frame).
    fn update_last_fetch(&mut self) {
        self.last_fetch = self
            .config
            .league
            .as_deref()
            .and_then(|l| self.cache.as_ref()?.last_fetch(l).ok().flatten());
    }

    fn status_text(&self) -> String {
        match self.last_fetch {
            Some(at) => format!(
                "precios {}",
                time::format_age_es(time::age_secs(time::Timestamp::now(), at))
            ),
            None => "precios sin descargar".to_owned(),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.hide_on_start) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.drain_events(ctx);
        // Las respuestas del price check llegan aunque la ventana principal esté oculta.
        let now = ctx.input(|i| i.time);
        self.handle_pricecheck_replies(now);
        // Alijo: reintento automático cuando termina la espera que pidió el trade.
        if let Some(at) = self.stash.retry_at {
            let left = at - Self::rates_clock();
            if left <= 0.0 {
                self.stash.retry_at = None;
                self.run_stash(stash_view::StashCommand::Refresh);
            } else {
                // Cuenta atrás visible y despertar a tiempo (también con la ventana oculta).
                self.paint_while_hidden = true;
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.min(1.0)));
            }
        }
        // Con la ventana oculta eframe no llama a ui(); lo pedimos solo cuando hay algo nuevo que pintar
        // (pedirlo siempre provoca un bucle de repintado a ~9 fps). Con el panel del price check abierto
        // sí hace falta en cada frame (se redibuja cada 100 ms solo mientras está abierto).
        let pc_open = self.pc_panel.is_open() || self.stash_win.open;
        self.maybe_trim_memory(ctx, now);
        if self.main_hidden && (std::mem::take(&mut self.paint_while_hidden) || pc_open) {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
    }

    // Un frame: ventana principal y las ventanas sobre el juego, en orden de dibujo.
    #[allow(clippy::too_many_lines)]
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_events(&ctx);

        // FR-021: la X oculta la ventana; la app sigue junto al reloj. Solo "Salir" cierra.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_main(&ctx);
        }

        if !self.main_hidden {
            let mut commands = Vec::new();
            if self.window.tab == main_window::Tab::Alijo {
                self.ensure_stash_loaded();
            }
            let units = self.units();
            let sargs = stash_window::Args {
                account: self.config.account.as_deref(),
                league: self.config.league.as_deref(),
                units,
                epoch: Self::rates_clock(),
            };
            let view = View {
                state: &self.state,
                config: &self.config,
                config_warnings: &self.config_warnings,
                overlay_enabled: self.overlay_enabled,
                last_error: self.last_error.as_deref(),
                registry: &self.registry,
                hotkey_failed: self.hotkeys.as_ref().map_or(&[][..], |h| h.failed.as_slice()),
                cache: self.cache.as_ref(),
                last_fetch: self.last_fetch,
            };
            self.window.ui(
                ui,
                &view,
                (&mut self.stash, &mut self.stash_icons),
                &sargs,
                &mut commands,
            );
            for c in commands {
                self.run_command(c);
            }
        }

        let league = self
            .config
            .league
            .clone()
            .unwrap_or_else(|| "Liga: detectando…".to_owned());
        let info = overlay::StatusInfo {
            league: &league,
            prices: self.status_text(),
        };
        // Vista previa (FR-023): con la pestaña Ajustes abierta, el overlay se ve aunque el juego no esté delante.
        let preview =
            !self.main_hidden && self.window.tab == main_window::Tab::Ajustes && self.state.game.running();
        let visible = self.state.game.overlay_visible(self.overlay_enabled) || preview;
        if visible != self.overlay_shown {
            // El frame en que cambia la visibilidad se pinta antes de que la ventana se muestre y se pierde:
            // hace falta otro frame para que el overlay tenga contenido (si no, queda transparente).
            self.overlay_shown = visible;
            self.paint_while_hidden = true;
            ctx.request_repaint();
        }
        overlay::show(
            &ctx,
            &self.state.game,
            visible,
            &mut self.overlay_created,
            self.config.overlay.panels.get("status").copied(),
            &info,
        );

        // Siempre: con el panel cerrado mantiene sus ventanas ocultas (no se destruyen).
        {
            let rates = if self.pc_panel.is_open() {
                self.currencies()
            } else {
                Currencies::new()
            };
            let acts = self
                .pc_panel
                .show(&ctx, &self.state.game, self.config.reference_currency, &rates);
            for a in acts {
                match a {
                    PanelAction::Close => self.close_price_check(),
                    PanelAction::AddToStash(value_ex) => self.add_to_stash(value_ex),
                    PanelAction::Open(url) => {
                        if let Err(e) = ec_win::shell::open_trade_url(&url) {
                            tracing::warn!(%e, "no se pudo abrir el navegador");
                        }
                    }
                    PanelAction::Search(q) => {
                        if let Some(PcView::Trade { searching, query, .. }) = &mut self.pc_panel.view {
                            *searching = true;
                            // El panel muestra la búsqueda que se lanza (p. ej. la ampliada).
                            *query = Some(q.clone());
                        }
                        self.pc_panel.reset_edits();
                        let rates = self.currency_rates();
                        self.pc_seq += 1;
                        if let Some(w) = &self.pricecheck {
                            w.trade(TradeRequest::Search {
                                seq: self.pc_seq,
                                query: q,
                                rates,
                            });
                        }
                    }
                }
            }
        }

        // Alijo sobre el juego (siempre: cerrado mantiene su ventana oculta).
        {
            let units = if self.stash_win.open {
                self.units()
            } else {
                units::Units::default()
            };
            let args = stash_window::Args {
                account: self.config.account.as_deref(),
                league: self.config.league.as_deref(),
                units,
                epoch: Self::rates_clock(),
            };
            let acts = self.stash_win.show(
                &ctx,
                &self.state.game,
                &mut self.stash,
                &mut self.stash_icons,
                &args,
            );
            for a in acts {
                match a {
                    stash_window::WindowAction::Close => self.close_stash_window(),
                    stash_window::WindowAction::Stash(c) => self.run_stash(c),
                }
            }
        }

        // Las ventanas sobre el juego no salen en Alt+Tab (solo la ventana principal).
        for title in OVERLAY_TITLES {
            let _ = ec_win::window_style::hide_from_alt_tab(title);
        }

        if self.panel.show(&ctx, &self.state.game) == PanelOutcome::ClosedByUser {
            self.state.game.panel_open = false;
            if let Some(hwnd) = ec_win::game_window::find_poe2() {
                ec_win::game_window::focus(hwnd);
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.window.icons.shutdown();
        self.pc_panel.shutdown();
        self.stash_icons.shutdown();
        self.save_config();
        tracing::info!("salida");
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // Transparente para que el overlay (que comparte esta función) no tape el juego.
        let _ = visuals;
        [0.0, 0.0, 0.0, 0.0]
    }
}

// Arranque lineal y comentado paso a paso; partirlo solo movería el orden de inicialización a otro sitio.
#[allow(clippy::too_many_lines)]
fn main() -> eframe::Result {
    let args = Args::parse();

    // FR-018: una sola instancia. La segunda avisa a la primera y termina.
    let instance = match ec_win::single_instance::acquire() {
        Ok(ec_win::single_instance::Instance::Secondary) => return Ok(()),
        Ok(ec_win::single_instance::Instance::Primary(p)) => Some(p),
        Err(_) => None, // si falla el mutex, la app funciona igualmente
    };

    let paths = AppPaths::standard().expect("no se encontró el perfil del usuario");
    let _ = paths.ensure();
    let _log_guard = ec_core::logging::init(&paths.logs_dir, args.verbose).ok();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        minimized = args.minimized,
        "arranque"
    );

    let (mut config, config_warnings) = Config::load(&paths.config_file());
    for w in &config_warnings {
        tracing::warn!("configuración: {w}");
    }
    // El registro manda: si el usuario quitó el autoarranque desde Windows, lo reflejamos (FR-022).
    config.autostart = ec_win::autostart::is_enabled();

    let (tx, rx) = events::channel();
    let _instance_guard = instance.map(|p| {
        let tx = tx.clone();
        p.listen(move || tx.send(AppEvent::ShowMainWindow))
    });

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok();
    let mut viewport = ViewportBuilder::default()
        .with_title("exileCompanion")
        .with_app_id("exileCompanion")
        .with_inner_size([1300.0, 640.0])
        .with_min_inner_size([520.0, 320.0])
        .with_visible(!args.minimized);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    if args.minimized {
        // eframe muestra la ventana tras el primer frame aunque pidamos que nazca oculta; al menos que no
        // robe el foco al juego (eso generaría un falso «juego en segundo plano»).
        viewport = viewport.with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "exileCompanion",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            tx.set_waker(move || ctx.request_repaint());
            let tray = match tray::create(&tx) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::error!(%e, "no se pudo crear el icono junto al reloj");
                    None
                }
            };
            let watcher = ec_win::game_window::spawn(tx.clone());
            let registry = actions::registry();
            let mut config_warnings = config_warnings;
            let mut hotkeys = match hotkeys::Hotkeys::new(tx.clone()) {
                Ok(h) => Some(h),
                Err(e) => {
                    tracing::error!(%e, "no se pudo iniciar el gestor de atajos");
                    config_warnings.push(format!("los atajos no están disponibles: {e}"));
                    None
                }
            };
            let (binds, warnings) = registry.resolve(&config.hotkeys);
            config_warnings.extend(warnings);
            if let Some(h) = &mut hotkeys {
                h.set_bindings(&binds);
            }
            let refresher = match refresh::spawn(
                tx.clone(),
                refresh::Settings {
                    cache_path: paths.cache_db(),
                    saved_league: config.league.clone(),
                    refresh_minutes: config.refresh_minutes,
                },
            ) {
                Ok(r) => Some(r),
                Err(e) => {
                    tracing::error!(%e, "no se pudo iniciar el refresco de precios");
                    config_warnings.push(format!("la caché de precios no está disponible: {e}"));
                    None
                }
            };
            let cache = Cache::open(&paths.cache_db()).ok().map(|o| o.cache);
            // Iconos oficiales (spec 002): sin hilos ni red hasta que la pestaña Precios los pida.
            let icon_ctx = cc.egui_ctx.clone();
            let icon_service =
                ec_icons::IconService::new(paths.icons_dir(), move || icon_ctx.request_repaint());
            // Versalitas del juego en el panel del price check (si el usuario tiene la fuente).
            fonts::install(&cc.egui_ctx, &paths.config_dir.join("fonts"));
            let pc_ctx = cc.egui_ctx.clone();
            let samples = cfg!(debug_assertions).then(|| paths.data_dir.join("samples"));
            let pricecheck = Worker::spawn(paths.data_dir.join("trade"), samples, move || {
                pc_ctx.request_repaint();
            });
            let pc_icon_ctx = cc.egui_ctx.clone();
            let pc_icons =
                ec_icons::IconService::new(paths.icons_dir(), move || pc_icon_ctx.request_repaint());
            let st_icon_ctx = cc.egui_ctx.clone();
            let st_icons =
                ec_icons::IconService::new_large(paths.icons_dir(), move || st_icon_ctx.request_repaint());
            let mut app = App {
                paths,
                config,
                config_warnings,
                rx,
                tx,
                state: AppState::default(),
                window: MainWindow::new(icons::IconTextures::new(Some(icon_service))),
                main_hidden: args.minimized,
                hide_on_start: args.minimized,
                quitting: false,
                overlay_enabled: true,
                overlay_shown: false,
                overlay_created: false,
                paint_while_hidden: true,
                last_error: None,
                registry,
                hotkeys,
                panel: Panel::default(),
                pricecheck,
                pc_panel: PriceCheckPanel::new(icons::IconTextures::new(Some(pc_icons))),
                rates: (0.0, HashMap::new()),
                pc_seq: 0,
                stash: stash::StashState::default(),
                stash_win: stash_window::StashWindow::default(),
                stash_icons: icons::IconTextures::new(Some(st_icons)),
                stash_seq: 0,
                no_save: false,
                // Recién arrancada y oculta también cuenta como reposo.
                idle_since: Some(0.0),
                refresher,
                cache,
                last_fetch: None,
                _tray: tray,
                _watcher: watcher,
            };
            app.update_last_fetch();
            // Solo en builds de depuración: `EXILE_START_TAB=precios` abre esa pestaña (pruebas visuales).
            #[cfg(debug_assertions)]
            // `EXILE_FAKE_STASH=<fetch.json>`: alijo de prueba sin red (y sin guardar la configuración).
            #[cfg(debug_assertions)]
            if let Ok(path) = std::env::var("EXILE_FAKE_STASH")
                && let Ok(text) = std::fs::read_to_string(path)
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            {
                app.no_save = true;
                app.config.account = Some("Prueba#0000".into());
                app.stash.loaded_once = true;
                app.stash
                    .add_listings(v["result"].as_array().map_or(&[][..], Vec::as_slice));
                app.stash_prices_revalue();
            }
            // `EXILE_STASH_REFRESH=1`: pulsa Actualizar en el alijo al arrancar (pruebas sin clics).
            #[cfg(debug_assertions)]
            if std::env::var("EXILE_STASH_REFRESH").is_ok_and(|v| v == "1") {
                app.run_stash(stash_view::StashCommand::Refresh);
            }
            match std::env::var("EXILE_START_TAB").as_deref() {
                Ok("precios") => app.window.tab = main_window::Tab::Precios,
                Ok("alijo") => app.window.tab = main_window::Tab::Alijo,
                _ => {}
            }
            Ok(Box::new(app))
        }),
    )
}
