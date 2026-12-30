//! exileCompanion — herramienta local para Path of Exile 2.
//! No afiliado ni respaldado por Grinding Gear Games.
#![windows_subsystem = "windows"]

mod actions;
mod build;
mod build_items;
mod build_view;
mod build_view_equip;
mod build_view_gems;
mod build_view_items;
mod build_window;
mod fonts;
mod game_tooltip;
mod hotkeys;
mod icons;
mod main_window;
mod mechanics;
mod mechanics_overlay;
mod overlay;
mod panel;
mod paperdoll;
mod pob_art;
mod pricecheck;
mod pricecheck_panel;
mod prices_view;
mod stash;
mod stash_view;
mod stash_window;
mod state;
mod tray;
mod tree_view;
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
const OVERLAY_TITLES: [&str; 7] = [
    build_window::TITLE,
    "exileCompanion recompensas",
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
    /// El próximo objeto copiado va a la comparación con la build, no al price check (atajo Alt+C).
    compare_next: bool,
    /// Alijo (spec 004): estado compartido por la pestaña y la ventana sobre el juego.
    stash: stash::StashState,
    stash_win: stash_window::StashWindow,
    stash_icons: icons::IconTextures,
    /// Número de la última petición del alijo.
    stash_seq: u64,
    /// Mecánicas (spec 005): hilo de escaneo, etiquetas y número de la última petición.
    mech: Option<mechanics::Worker>,
    mech_overlay: mechanics_overlay::MechanicsOverlay,
    mech_seq: u64,
    /// Build y mejoras (spec 006): estado, hilo del motor de PoB2 y ventana sobre el juego.
    build: build::BuildState,
    build_worker: Option<build::Worker>,
    build_win: build_window::BuildWindow,
    /// Lo último que se dijo al hilo de la build: pestaña o ventana abiertas.
    build_in_use: bool,
    build_waker: std::sync::Arc<dyn Fn() + Send + Sync>,
    /// La ventana principal ya se maximizó una vez.
    maximized_once: bool,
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
                AppEvent::Action(a) if *a == actions::BUILD_COMPARE => self.on_build_compare(),
                AppEvent::Action(a) if *a == actions::PRICE_CHECK_CLOSE => self.close_price_check(),
                AppEvent::Action(a) if *a == actions::STASH_TOGGLE => self.toggle_stash_window(),
                AppEvent::Action(a) if *a == actions::MECH_SCAN => self.on_mech_scan(ctx),
                AppEvent::Action(a) if *a == actions::MECH_CLOSE => self.close_mech(),
                AppEvent::Action(a) if *a == actions::STASH_CLOSE => self.close_stash_window(),
                AppEvent::Action(a) if *a == actions::BUILD_TOGGLE => self.toggle_build_window(),
                AppEvent::Action(a) if *a == actions::BUILD_CLOSE => self.close_build_window(),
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
            if matches!(ev, AppEvent::Game(events::GameEvent::Background)) && self.mech_overlay.is_open() {
                self.close_mech();
            }
            if matches!(ev, AppEvent::Game(events::GameEvent::Background)) && self.build_win.open {
                self.build_win.had_focus = false;
                self.close_build_window();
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

    /// Atajo de comparación con la build: copia el objeto; su resultado va a la comparación, no al price check.
    fn on_build_compare(&mut self) {
        if self.pc_panel.is_open() {
            self.close_price_check();
            return;
        }
        if !self.state.game.hotkeys_active() {
            return;
        }
        self.compare_next = true;
        if let Some(w) = &self.pricecheck {
            w.copy(self.config.price_check.copy_chord.chord());
        }
    }

    /// Objeto copiado con el atajo de comparación: solo «Con tu build», sin price check.
    fn on_item_compare(&mut self, item: ec_items::Item, now: f64) {
        self.ensure_build();
        if self.build.loaded.is_none() && self.build.source.is_none() {
            self.open_price_check(
                PcView::Message {
                    text: "Carga una build (pestaña Build) para comparar objetos con ella.".into(),
                    link: None,
                },
                now,
                true,
            );
            return;
        }
        self.compare_with_build(&item.raw);
        self.open_price_check(PcView::Compare { item: Box::new(item) }, now, false);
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
        } else if self.mech_overlay.is_open() {
            Some(actions::MECH_CLOSE)
        } else if self.build_win.open {
            Some(actions::BUILD_CLOSE)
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

    /// Atajo de mecánicas: cierra las etiquetas si están a la vista; si no, pide **una** captura (FR-001).
    fn on_mech_scan(&mut self, ctx: &egui::Context) {
        if self.mech_overlay.is_open() {
            self.close_mech();
            return;
        }
        if !self.state.game.hotkeys_active() {
            return;
        }
        let (Some(r), Some(league), Some(w)) = (self.state.game.rect, self.config.league.clone(), &self.mech)
        else {
            return;
        };
        self.mech_seq += 1;
        w.scan(mechanics::ScanRequest {
            seq: self.mech_seq,
            game: (
                r.x,
                r.y,
                u32::try_from(r.w).unwrap_or(0),
                u32::try_from(r.h).unwrap_or(0),
            ),
            cursor: ec_win::input::cursor_pos(),
            league,
        });
        let now = ctx.input(|i| i.time);
        self.mech_overlay.message = Some(("Leyendo recompensas…".to_owned(), now + 10.0));
        self.paint_while_hidden = true;
        self.update_escape();
    }

    fn close_mech(&mut self) {
        if !self.mech_overlay.is_open() {
            return;
        }
        self.mech_overlay.close();
        self.paint_while_hidden = true;
        self.update_escape();
    }

    fn handle_mech_replies(&mut self, now: f64) {
        let mut replies = Vec::new();
        if let Some(w) = &self.mech {
            while let Some(r) = w.try_recv() {
                replies.push(r);
            }
        }
        // Prueba con `EXILE_MECH_IMAGE` (depuración): solo al log, sin dibujar sobre el juego.
        if cfg!(debug_assertions) && std::env::var("EXILE_MECH_IMAGE").is_ok() {
            for r in replies {
                match r {
                    mechanics::Reply::Progress(_, t) => tracing::info!(%t, "mecánicas (prueba)"),
                    mechanics::Reply::Done(_, s) => {
                        tracing::info!(etiquetas = s.labels.len(), mejor = ?s.best, "mecánicas (prueba)");
                    }
                    mechanics::Reply::Failed(_, e) => tracing::info!(%e, "mecánicas (prueba)"),
                }
            }
            return;
        }
        for r in replies {
            self.paint_while_hidden = true;
            match r {
                mechanics::Reply::Progress(seq, t) if seq == self.mech_seq => {
                    self.mech_overlay.message = Some((t, now + 120.0));
                }
                mechanics::Reply::Done(seq, scan) if seq == self.mech_seq => {
                    self.mech_overlay.message = if scan.labels.is_empty() {
                        Some(("No se ha reconocido ninguna recompensa.".to_owned(), now + 3.0))
                    } else {
                        None
                    };
                    self.mech_overlay.scan = Some(scan);
                }
                mechanics::Reply::Failed(seq, e) if seq == self.mech_seq => {
                    tracing::info!(%e, "mecánicas: sin resultado");
                    self.mech_overlay.scan = None;
                    self.mech_overlay.message = Some((e, now + 3.0));
                }
                _ => {}
            }
        }
        self.update_escape();
    }

    fn toggle_build_window(&mut self) {
        if self.build_win.open {
            self.close_build_window();
        } else if self.state.game.hotkeys_active() {
            self.build_win.open = true;
            self.build_win.had_focus = false;
            self.state.game.panel_open = true;
            self.ensure_build();
            self.build.check_changed();
            self.paint_while_hidden = true;
            self.update_escape();
        }
    }

    fn close_build_window(&mut self) {
        if !self.build_win.open {
            return;
        }
        self.build_win.open = false;
        self.paint_while_hidden = true;
        self.state.game.panel_open = self.panel.is_open() || self.pc_panel.is_open() || self.stash_win.open;
        self.update_escape();
        if std::mem::take(&mut self.build_win.had_focus)
            && let Some(hwnd) = ec_win::game_window::find_poe2()
        {
            ec_win::game_window::focus(hwnd);
        }
    }

    /// La primera vez: busca PoB2, sus builds y las guías, y recarga la última build (solo disco).
    fn ensure_build(&mut self) {
        if self.build.scanned {
            return;
        }
        self.build.scan(self.config.build.pob2_dir.as_deref());
        self.ensure_build_worker();
        if let Some(g) = &self.config.build.guide {
            self.build.guide = self.build.guides.iter().position(|x| &x.name == g);
        }
        // Guía de PoB2 guardada (fase 4b): se lee después de cargar la build propia.
        let guide = match self.config.build.guide_source.as_deref() {
            Some("code") => ec_build::pob::read_build(&self.guide_code_path()).ok(),
            Some(path) => ec_build::pob::read_build(std::path::Path::new(path)).ok(),
            None => None,
        };
        self.build.guide_xml = guide;
        // «Actual»: la elegida a mano o, si no, la build del personaje importada más reciente.
        if let Some(path) = self.config.build.character_build.clone() {
            self.run_build(build_view::BuildCommand::LoadFile(path.into()));
            return;
        }
        if let Some(c) = self.build.builds_dir.clone().and_then(|dir| {
            use ec_build::character::CharacterSource;
            ec_build::character::PobFolder { dir }.latest()
        }) {
            tracing::info!(build = %c.file.name, "build: personaje importado más reciente");
            let path = c.file.path.clone();
            self.build.character = Some(c);
            self.run_build(build_view::BuildCommand::LoadFile(path));
            return;
        }
        match self.config.build.last_build.clone().as_deref() {
            Some("code") => {
                let path = self.last_code_path();
                if let Ok(xml) = ec_build::pob::read_build(&path) {
                    self.build.source = Some(build::Source::Code);
                    self.send_build_load(xml);
                }
            }
            Some(path) => self.run_build(build_view::BuildCommand::LoadFile(path.into())),
            None => {}
        }
    }

    fn guide_code_path(&self) -> std::path::PathBuf {
        self.paths.data_dir.join("build").join("guide.xml")
    }

    fn last_code_path(&self) -> std::path::PathBuf {
        self.paths.data_dir.join("build").join("last.xml")
    }

    /// Hilo del motor para la instalación de PoB2 encontrada (se rehace si cambia la carpeta).
    fn ensure_build_worker(&mut self) {
        let Some(dir) = self.build.install.as_ref().map(|i| i.dir.clone()) else {
            self.build_worker = None;
            return;
        };
        if self.build_worker.as_ref().is_some_and(|w| w.dir == dir) {
            return;
        }
        let ctx = self.build_waker.clone();
        self.build_worker = build::Worker::spawn(dir, move || ctx());
        self.build_in_use = false;
    }

    fn send_build_load(&mut self, xml: String) {
        self.build.seq += 1;
        self.build.busy = Some("Cargando la build…".to_owned());
        self.build.error = None;
        self.build.changed_on_disk = false;
        self.build.main_chosen = self
            .build
            .main_key()
            .and_then(|k| self.config.build.main_skill.get(&k).cloned());
        let opts = ec_build::engine::LoadOptions {
            main: self.wanted_main(),
            config: self
                .build
                .main_key()
                .and_then(|k| self.config.build.combat.get(&k).cloned())
                .unwrap_or_default(),
        };
        if let Some(w) = &self.build_worker {
            w.send(build::Job::Load {
                seq: self.build.seq,
                xml,
                opts,
            });
        } else {
            self.build.busy = None;
            self.build.error = Some("Hace falta Path of Building 2 para calcular la build.".to_owned());
        }
    }

    /// Guía `.build` elegida (o ninguna).
    fn select_guide(&mut self, g: Option<usize>) {
        self.build.guide_main = None;
        self.build.guide = g;
        if let (Some(g), Some(l)) = (g.and_then(|i| self.build.guides.get(i)), &self.build.loaded) {
            self.build.stage = ec_build::guide::suggest_stage(g, u32::from(l.character.level));
        }
        self.config.build.guide = g.and_then(|i| self.build.guides.get(i)).map(|x| x.name.clone());
        // Una guía .build sustituye a la de código de PoB (fase 4b): sus árboles y gemas van a Mejorado.
        self.build.guide_dump = None;
        self.build.guide_stage = None;
        if g.is_some() {
            self.config.build.guide_source = None;
            self.build.guide_xml = None;
        }
        self.save_config();
        if g.is_some() {
            self.send_load_guide();
        } else {
            self.send_loadouts();
        }
    }

    /// Skill principal elegida (o automática): se recuerda para la build y se recarga, porque con otra
    /// skill cambian DPS, valoraciones y propuestas.
    fn set_main_skill(&mut self, m: Option<String>) {
        let Some(k) = self.build.main_key() else { return };
        match m {
            Some(m) => self.config.build.main_skill.insert(k, m),
            None => self.config.build.main_skill.remove(&k),
        };
        self.save_config();
        self.run_build(build_view::BuildCommand::Reload);
    }

    /// Skill principal que se pide al cargar: la elegida para esta build o, si no, la de la guía.
    fn wanted_main(&self) -> Option<String> {
        self.build
            .main_key()
            .and_then(|k| self.config.build.main_skill.get(&k).cloned())
            .or_else(|| self.build.guide_main.clone())
    }

    fn run_build(&mut self, cmd: build_view::BuildCommand) {
        use build_view::BuildCommand as C;
        let appraise = matches!(cmd, C::Appraise(_));
        match cmd {
            C::Rescan => {
                self.build.scan(self.config.build.pob2_dir.as_deref());
                self.ensure_build_worker();
            }
            C::SetPobDir(dir) => {
                if ec_build::pob::is_pob2_dir(std::path::Path::new(&dir)) {
                    self.config.build.pob2_dir = Some(dir);
                    self.save_config();
                    self.build.error = None;
                    self.run_build(C::Rescan);
                } else {
                    self.build.error = Some("Esa carpeta no es una instalación de Path of Building 2 (falta lua51.dll o sus scripts).".to_owned());
                }
            }
            C::LoadFile(path) => match ec_build::pob::read_build(&path) {
                Ok(xml) => {
                    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                    self.config.build.last_build = Some(path.display().to_string());
                    self.save_config();
                    self.build.source = Some(build::Source::File { path, modified });
                    self.send_build_load(xml);
                }
                Err(e) => self.build.error = Some(e),
            },
            C::LoadCode => self.load_code(),
            C::Reload => match self.build.source.clone() {
                Some(build::Source::File { path, .. }) => self.run_build(C::LoadFile(path)),
                Some(build::Source::Code) => {
                    if let Ok(xml) = ec_build::pob::read_build(&self.last_code_path()) {
                        self.send_build_load(xml);
                    }
                }
                None => {}
            },
            C::SetActive { items, skills, tree } => {
                self.build.seq += 1;
                if let Some(w) = &self.build_worker {
                    w.send(build::Job::SetActive {
                        seq: self.build.seq,
                        items,
                        skills,
                        tree,
                    });
                }
            }
            C::Proposals(slot) => {
                self.build.seq += 1;
                self.build.proposals.insert(slot.clone(), None);
                if let Some(w) = &self.build_worker {
                    w.send(build::Job::Proposals {
                        seq: self.build.seq,
                        slot,
                    });
                }
            }
            C::Cancel => {
                if let Some(w) = &self.build_worker {
                    w.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            C::OpenTrade(id) | C::Appraise(id) => self.build_trade(id, appraise),
            other @ (C::LoadGuideCode
            | C::ClearGuide
            | C::SetStage(_)
            | C::ProposalsAll
            | C::SetMainSkill(_)
            | C::SetCombat(_)
            | C::ChooseCharacter(_)
            | C::UpdateInPob) => self.run_build_loadouts(other),
            other @ (C::SetBudget { .. }
            | C::ClearSlotBudget(_)
            | C::RealItems(_)
            | C::StartPlan
            | C::StopPlan
            | C::TogglePlanSlot(_)
            | C::UseStashCurrency
            | C::CopyText(_)
            | C::OpenUrl(_)) => self.run_build_items(other),
            C::SelectGuide(g) => self.select_guide(g),
        }
    }

    fn load_code(&mut self) {
        match ec_build::pob::decode_code(&self.build.code_input) {
            Ok(xml) => {
                let path = self.last_code_path();
                if let Some(d) = path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Err(e) = std::fs::write(&path, &xml) {
                    tracing::warn!(%e, "build: no se pudo guardar el código");
                }
                self.config.build.last_build = Some("code".to_owned());
                self.save_config();
                self.build.code_input.clear();
                self.build.source = Some(build::Source::Code);
                self.send_build_load(xml);
            }
            Err(e) => self.build.error = Some(e.to_string()),
        }
    }

    /// «Buscar en trade» (solo la URL; abre el navegador) o «Tasar» (una búsqueda) de una propuesta.
    fn build_trade(&mut self, id: String, appraise: bool) {
        let Some(p) = self.build.find_proposal(&id) else {
            return;
        };
        // La URL ya está: abrir el navegador no necesita al hilo del trade.
        if !appraise && let Some(url) = self.build.trade.get(&id).and_then(|t| t.url.clone()) {
            if let Err(e) = ec_win::shell::open_trade_url(&url) {
                tracing::warn!(%e, "no se pudo abrir el navegador");
            }
            return;
        }
        let spec = Box::new(self.with_budget(p.trade.clone(), &p.slot.clone()));
        let Some(league) = self.config.league.clone() else {
            self.build.error = Some("Aún no hay liga: abre el juego o elige la liga en Ajustes.".to_owned());
            return;
        };
        let rates = self.currency_rates();
        let st = self.build.trade.entry(id.clone()).or_default();
        if appraise {
            st.busy = true;
            st.error = None;
        } else {
            st.open_when_ready = true;
        }
        if let Some(w) = &self.pricecheck {
            w.trade(TradeRequest::Proposal {
                seq: self.build.seq_trade(),
                league,
                id,
                spec,
                appraise,
                rates,
            });
        }
    }

    /// Respuesta del trade a una propuesta de mejora (spec 006).
    fn on_build_trade(&mut self, r: Reply) {
        match r {
            r @ Reply::RealItems { .. } => self.on_real_items(r),
            Reply::Proposal(seq, t) if seq == self.build.seq_trade() => {
                self.paint_while_hidden = true;
                if let Some(url) = self.build.on_trade(*t, Self::rates_clock())
                    && let Err(e) = ec_win::shell::open_trade_url(&url)
                {
                    tracing::warn!(%e, "no se pudo abrir el navegador");
                }
            }
            Reply::ProposalFailed(seq, id, e) if seq == self.build.seq_trade() => {
                let st = self.build.trade.entry(id).or_default();
                st.busy = false;
                st.open_when_ready = false;
                st.error = Some(e.to_string());
            }
            _ => {}
        }
    }

    /// Respuestas del hilo de la build, y aviso al hilo de si la build está en uso.
    fn handle_build(&mut self) {
        let in_use = self.build_win.open || (!self.main_hidden && self.window.tab == main_window::Tab::Build);
        // Imágenes de PoB2 e iconos solo mientras se ve la build (spec 009 FR-011).
        if in_use {
            // Una vez por sesión: es una consulta a la caché, no se repite en cada frame.
            if !self.build.unique_icons_read && self.build.loaded.is_some() {
                self.build.unique_icons_read = true;
                self.build.unique_icons = self.unique_icon_urls();
                let (base, lineage) = self.base_icon_urls();
                self.build.base_icons.extend(base);
                self.build.lineage = lineage;
            }
        } else if self.build.art.is_some() || self.build.tree_art.is_some() {
            self.build.art = None;
            self.build.tree_art = None;
            self.build.gem_art = None;
            if let Some(i) = self.build.icons.as_mut() {
                i.clear();
            }
        }
        if let Some(w) = &self.build_worker {
            if in_use != self.build_in_use {
                self.build_in_use = in_use;
                w.send(build::Job::KeepAlive(if in_use {
                    build::KEEP_ALIVE_OPEN
                } else {
                    build::KEEP_ALIVE_CLOSED
                }));
            }
            let mut got = false;
            let mut follow = None;
            while let Some(r) = w.try_recv() {
                follow = self.build.on_reply(r).or(follow);
                got = true;
            }
            if got {
                self.paint_while_hidden = true;
            }
            match follow {
                Some(build::FollowUp::LoadGuide) => self.send_load_guide(),
                Some(build::FollowUp::PickStage) => self.pick_stage(),
                Some(build::FollowUp::Loadouts) => {
                    self.send_loadouts();
                    // El plan esperaba propuestas: ya están.
                    if self.build.plan.running
                        && self.build.plan.proposals_asked
                        && self.build.plan.pending.is_empty()
                        && self.build.plan.done.is_empty()
                    {
                        self.continue_plan();
                    }
                }
                Some(build::FollowUp::PlanReady) => self.plan_ready(),
                Some(build::FollowUp::ProposalsAll) => {
                    self.run_build_loadouts(build_view::BuildCommand::ProposalsAll);
                }
                None => {}
            }
        }
    }

    fn send_load_guide(&mut self) {
        // Guía .build: árbol y gemas importados por PoB2 desde cada etapa.
        if self.build.guide_xml.is_none()
            && let (Some(g), Some(w)) = (
                self.build.guide.and_then(|i| self.build.guides.get(i)),
                &self.build_worker,
            )
        {
            let files: Vec<(String, String)> = g
                .stages
                .iter()
                .filter_map(|st| Some((st.name.clone(), std::fs::read_to_string(st.path.as_ref()?).ok()?)))
                .collect();
            self.build.seq += 1;
            self.build.busy = Some("Leyendo la guía .build…".to_owned());
            w.send(build::Job::LoadPlanner {
                seq: self.build.seq,
                files,
            });
            return;
        }
        let (Some(xml), Some(w)) = (self.build.guide_xml.clone(), &self.build_worker) else {
            return;
        };
        self.build.seq += 1;
        self.build.busy = Some("Leyendo la guía…".to_owned());
        w.send(build::Job::LoadGuide {
            seq: self.build.seq,
            xml,
        });
    }

    /// Guía leída: la etapa recordada para esta guía o la sugerida por el nivel.
    fn pick_stage(&mut self) {
        let Some(d) = &self.build.guide_dump else { return };
        let key = build::guide_key(d);
        let level = self.build.loaded.as_ref().map_or(1, |l| l.audit.level);
        let n = d.stages().len();
        let stage = self
            .config
            .build
            .guide_stage
            .get(&key)
            .copied()
            .filter(|i| *i < n)
            .unwrap_or_else(|| d.suggest(level));
        self.build.guide_stage = Some(stage);
        self.build.stage = stage;
        // La skill principal de la guía en esa etapa, si la llevas y no elegiste otra: la build se
        // recalcula con ella (su DPS es el que cuenta para las mejoras).
        let guide_main = d.main_skill_for(stage);
        let chosen = self
            .build
            .main_key()
            .is_some_and(|k| self.config.build.main_skill.contains_key(&k));
        let current = self
            .build
            .loaded
            .as_ref()
            .and_then(|l| l.character.main_skill.clone());
        let has = guide_main.as_ref().is_some_and(|g| {
            self.build
                .main_options()
                .iter()
                .any(|o| o.eq_ignore_ascii_case(g))
        });
        if !chosen
            && has
            && guide_main != self.build.guide_main
            && !guide_main
                .as_deref()
                .zip(current.as_deref())
                .is_some_and(|(g, c)| g.eq_ignore_ascii_case(c))
        {
            self.build.guide_main = guide_main;
            self.run_build(build_view::BuildCommand::Reload);
            return;
        }
        self.send_loadouts();
    }

    fn send_loadouts(&mut self) {
        let Some(w) = &self.build_worker else { return };
        if self.build.loaded.is_none() {
            return;
        }
        self.build.seq += 1;
        let stage = self.build.guide_dump.as_ref().and(self.build.guide_stage);
        w.send(build::Job::Loadouts {
            seq: self.build.seq,
            stage,
            proposals: self.build.proposals_done(),
        });
    }

    /// Órdenes de la fase 4b (guía de PoB2, etapas, PoB2).
    fn run_build_loadouts(&mut self, cmd: build_view::BuildCommand) {
        use build_view::BuildCommand as C;
        match cmd {
            C::LoadGuideCode => match ec_build::pob::decode_code(&self.build.guide_input) {
                Ok(xml) => {
                    let path = self.guide_code_path();
                    if let Some(d) = path.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    if let Err(e) = std::fs::write(&path, &xml) {
                        tracing::warn!(%e, "build: no se pudo guardar la guía");
                    }
                    self.config.build.guide_source = Some("code".to_owned());
                    self.save_config();
                    self.build.guide_input.clear();
                    self.build.guide_xml = Some(xml);
                    self.build.guide_dump = None;
                    self.build.error = None;
                    self.send_load_guide();
                }
                Err(e) => self.build.error = Some(e.to_string()),
            },
            C::ClearGuide => {
                self.build.guide_main = None;
                self.config.build.guide_source = None;
                self.save_config();
                self.build.guide_xml = None;
                self.build.guide_dump = None;
                self.build.guide_stage = None;
                self.send_loadouts();
            }
            C::SetStage(i) => {
                if let Some(d) = &self.build.guide_dump {
                    self.config.build.guide_stage.insert(build::guide_key(d), i);
                    self.save_config();
                }
                self.build.guide_stage = Some(i);
                // Con una guía .build, las etapas del volcado van en el mismo orden que sus archivos.
                self.build.stage = i;
                self.send_loadouts();
            }
            C::SetMainSkill(m) => self.set_main_skill(m),
            C::SetCombat(c) => {
                if let Some(k) = self.build.main_key() {
                    let c: std::collections::BTreeMap<String, f64> = c
                        .into_iter()
                        .filter(|(_, v)| *v != 0)
                        .map(|(k, v)| (k, f64::from(v)))
                        .collect();
                    if c.is_empty() {
                        self.config.build.combat.remove(&k);
                    } else {
                        self.config.build.combat.insert(k, c);
                    }
                    self.save_config();
                    self.run_build(build_view::BuildCommand::Reload);
                }
            }
            C::ProposalsAll => {
                self.build.seq += 1;
                if let Some(w) = &self.build_worker {
                    w.send(build::Job::ProposalsAll { seq: self.build.seq });
                }
            }
            C::ChooseCharacter(path) => {
                self.config.build.character_build = path.as_ref().map(|p| p.display().to_string());
                self.save_config();
                self.build.scanned = false;
                self.build.character = None;
                self.ensure_build();
            }
            C::UpdateInPob => {
                let Some(dir) = self.build.install.as_ref().map(|i| i.dir.clone()) else {
                    return;
                };
                let exe = dir.join("Path of Building-PoE2.exe");
                let name = match &self.build.source {
                    Some(build::Source::File { path, .. }) => path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    _ => "tu personaje".to_owned(),
                };
                self.build.pob_note = Some(match ec_win::apps::focus_or_launch(&exe) {
                    Ok(_) => format!(
                        "En PoB2: abre «{name}», pulsa Importar (Import/Export) y guarda con Ctrl+S. Aquí se actualiza solo."
                    ),
                    Err(e) => {
                        format!("No se pudo abrir PoB2 ({e}). Ábrelo a mano, importa tu personaje y guarda.")
                    }
                });
            }
            other => self.run_build(other),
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

    /// Comprueba si el proceso de login ya terminó (sin bloquear): 0 guardó la sesión, 2 cancelaste, 1 falló.
    fn poll_login(&mut self) {
        let Some(child) = self.stash.login.child.as_mut() else {
            return;
        };
        let Ok(Some(status)) = child.try_wait() else {
            return;
        };
        self.stash.login.child = None;
        self.stash.login.busy = false;
        match status.code() {
            Some(0) => {
                tracing::info!("alijo: sesión del trade obtenida con el login");
                self.stash.session.saved = true;
                self.stash.errors.clear();
                if let Some(w) = &self.pricecheck {
                    w.trade(TradeRequest::ReloadSession);
                }
            }
            Some(2) => {} // cancelado: sin mensaje
            _ => self
                .stash
                .errors
                .push("No se pudo obtener la sesión en la ventana de login.".to_owned()),
        }
        self.paint_while_hidden = true;
    }

    fn ensure_stash_loaded(&mut self) {
        if self.stash.loaded_once {
            return;
        }
        self.stash.session.saved = pricecheck::session_path(&self.paths.data_dir.join("trade")).exists();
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

    #[allow(clippy::too_many_lines)] // una rama por orden del alijo; partirlo solo esparciría el estado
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
            C::StartSessionLogin => {
                if self.stash.login.child.is_some() {
                    return;
                }
                let path = pricecheck::session_path(&self.paths.data_dir.join("trade"));
                match std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| {
                        std::process::Command::new(exe)
                            .arg("--login")
                            .arg(&path)
                            .spawn()
                            .map_err(|e| e.to_string())
                    }) {
                    Ok(child) => {
                        self.stash.login.busy = true;
                        self.stash.login.child = Some(child);
                        self.stash.errors.clear();
                    }
                    Err(e) => self
                        .stash
                        .errors
                        .push(format!("No se pudo abrir la ventana de login: {e}")),
                }
            }
            C::SetSession(v) => {
                let path = pricecheck::session_path(&self.paths.data_dir.join("trade"));
                match ec_win::secret::save(&path, &v) {
                    Ok(()) => {
                        tracing::info!("alijo: sesión del trade guardada (cifrada)");
                        self.stash.session.saved = true;
                        self.stash.errors.clear();
                        if let Some(w) = &self.pricecheck {
                            w.trade(TradeRequest::ReloadSession);
                        }
                    }
                    Err(e) => self.stash.errors.push(e.to_string()),
                }
            }
            C::ClearSession => {
                let path = pricecheck::session_path(&self.paths.data_dir.join("trade"));
                let _ = std::fs::remove_file(path);
                self.stash.session.saved = false;
                if let Some(w) = &self.pricecheck {
                    w.trade(TradeRequest::ReloadSession);
                }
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
                let items: Vec<ec_trade::client::ListedItem> = results
                    .iter()
                    .map(|r| ec_trade::listed_item(&r["item"]))
                    .collect();
                self.on_base_icons(&ec_trade::base_icons(&items.iter().collect::<Vec<_>>()));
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
            // El plan de compras espera al límite del trade (spec 008).
            Reply::Waiting(seq, w) if seq == self.build.seq_trade() => {
                #[allow(clippy::cast_precision_loss)]
                let until = Self::rates_clock() + w as f64;
                self.build.plan.wait_until = Some(until);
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
    /// Iconos por base vistos en los anuncios: a la caché y al muñeco (spec 009).
    fn on_base_icons(&mut self, icons: &[(String, String)]) {
        if icons.is_empty() {
            return;
        }
        if let Some(c) = &self.cache
            && let Err(e) = c.save_base_icons(icons, time::Timestamp::now())
        {
            tracing::warn!(%e, "no se pudieron guardar los iconos por base");
        }
        self.build.base_icons.extend(icons.iter().cloned());
    }

    /// Iconos por base guardados y los de las gemas con precio (supports de linaje), por nombre.
    /// Base o gema → icono (caché del trade y gemas con precio) y los nombres de los supports de linaje.
    fn base_icon_urls(&self) -> (HashMap<String, String>, std::collections::HashSet<String>) {
        let mut lineage = std::collections::HashSet::new();
        let Some(cache) = self.cache.as_ref() else {
            return (HashMap::new(), lineage);
        };
        let mut m = cache.base_icons().unwrap_or_default();
        if let Some(league) = self.config.league.as_deref() {
            for p in cache
                .all_prices(league, time::Timestamp::now())
                .unwrap_or_default()
            {
                // Las gemas sin tallar no: su icono genérico no es el de ninguna gema concreta.
                if p.category.contains("Gem")
                    && !p.category.contains("Uncut")
                    && let Some(i) = p.icon_url
                {
                    if p.category.contains("Lineage") {
                        lineage.insert(p.name.clone());
                    }
                    m.entry(p.name).or_insert(i);
                }
            }
        }
        (m, lineage)
    }

    /// Nombre → URL del icono de cada único con precio (para el muñeco, spec 009).
    fn unique_icon_urls(&self) -> HashMap<String, String> {
        let (Some(cache), Some(league)) = (self.cache.as_ref(), self.config.league.as_deref()) else {
            return HashMap::new();
        };
        cache
            .uniques_with_icons(league)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, _, _, icon)| (name, icon))
            .collect()
    }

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
            || self.build_win.open
            || self.build.busy.is_some()
            || self.mech_overlay.is_open()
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

    // Reparto de respuestas: un brazo corto por tipo; partirlo solo esparciría el `match`.
    #[allow(clippy::too_many_lines)]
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
                Reply::BaseIcons(v) => self.on_base_icons(&v),
                r @ (Reply::Proposal(..) | Reply::ProposalFailed(..) | Reply::RealItems { .. }) => {
                    self.on_build_trade(r);
                }
                Reply::Copied(Ok(item)) => {
                    if std::mem::take(&mut self.compare_next) {
                        self.on_item_compare(*item, now);
                    } else {
                        self.on_item(*item, now);
                    }
                }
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
            // La comparación con la build va en su propio atajo (Alt+C), no en el price check.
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
        // La primera vez, a pantalla completa (maximizada); después respeta lo que haga el usuario.
        if !std::mem::replace(&mut self.maximized_once, true) {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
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
            UiCommand::Build(c) => self.run_build_loadouts(c),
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
        self.handle_mech_replies(now);
        self.handle_build();
        self.poll_login();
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
        let pc_open = self.pc_panel.is_open()
            || self.stash_win.open
            || self.build_win.open
            || self.mech_overlay.is_open();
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
            // Escala por la resolución del monitor: 1 en 720p y 1080p, proporcional por encima (1440p ≈ 1,33).
            if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
                prices_view::set_scale((m.y / 1080.0).clamp(1.0, 1.6));
            }
            if self.window.tab == main_window::Tab::Alijo {
                self.ensure_stash_loaded();
            }
            if self.window.tab == main_window::Tab::Build {
                self.ensure_build();
                if self.build.busy.is_none() {
                    self.build.check_changed();
                    // PoB2 guardó la build: se recarga y recalcula sola.
                    if self.build.changed_on_disk {
                        tracing::info!("build: cambiada en PoB2, se recarga");
                        self.run_build(build_view::BuildCommand::Reload);
                    }
                }
            }
            let units = self.units();
            let budget = self.budget_view();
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
            let bctx = build_view::BuildCtx {
                units,
                epoch: Self::rates_clock(),
                compact: false,
                budget,
            };
            self.window.ui(
                ui,
                &view,
                (&mut self.stash, &mut self.stash_icons),
                &sargs,
                (&mut self.build, &bctx),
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
            self.pc_panel.build_cmp = if self.pc_panel.is_open() {
                self.build_cmp_view()
            } else {
                None
            };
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

        // Build sobre el juego (siempre: cerrada mantiene su ventana oculta).
        {
            let units = if self.build_win.open {
                self.units()
            } else {
                units::Units::default()
            };
            let acts = self.build_win.show(
                &ctx,
                &self.state.game,
                &mut self.build,
                units,
                Self::rates_clock(),
            );
            for a in acts {
                match a {
                    build_window::WindowAction::Close => self.close_build_window(),
                    build_window::WindowAction::Build(c) => self.run_build_loadouts(c),
                }
            }
        }

        // Etiquetas de las recompensas de mecánicas (siempre: cerradas mantienen su ventana oculta).
        {
            let units = if self.mech_overlay.is_open() {
                self.units()
            } else {
                units::Units::default()
            };
            self.mech_overlay.show(&ctx, &self.state.game, units);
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
        if let Some(i) = self.build.icons.as_mut() {
            i.shutdown();
        }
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
/// Subproceso `--login`: abre la ventana de GGG, cifra el `POESESSID` en `path` y devuelve el código de
/// salida (0 guardada, 2 cancelada, 1 error). El texto en claro nunca sale de este proceso.
fn run_login(path: &std::path::Path) -> i32 {
    match ec_win::login::capture_session() {
        Some(session) => match ec_win::secret::save(path, &session) {
            Ok(()) => 0,
            Err(_) => 1,
        },
        None => 2,
    }
}

#[allow(clippy::too_many_lines)] // arranque: subprocesos, instancia única, configuración y ventana
fn main() -> eframe::Result {
    // Proceso del motor de PoB2 (spec 006): el mismo exe, sin ventana ni instancia única.
    let raw: Vec<String> = std::env::args().collect();
    if raw.iter().any(|a| a == ec_build::worker_flag()) {
        std::process::exit(ec_build::worker::run(&raw));
    }
    // Login de GGG (spec: sesión del alijo): el mismo exe abre una ventana WebView2, obtiene el
    // POESESSID, lo cifra con DPAPI en la ruta dada y sale. Sin ventana de la app ni instancia única.
    if let Some(i) = raw.iter().position(|a| a == "--login") {
        let code = match raw.get(i + 1) {
            Some(path) => run_login(std::path::Path::new(path)),
            None => 1,
        };
        std::process::exit(code);
    }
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
        .with_maximized(!args.minimized)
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
            let mech_ctx = cc.egui_ctx.clone();
            let mech = mechanics::Worker::spawn(paths.cache_db(), paths.icons_dir(), move || {
                mech_ctx.request_repaint();
            });
            let build_ctx = cc.egui_ctx.clone();
            let build_waker: std::sync::Arc<dyn Fn() + Send + Sync> =
                std::sync::Arc::new(move || build_ctx.request_repaint());
            let st_icon_ctx = cc.egui_ctx.clone();
            let st_icons =
                ec_icons::IconService::new_large(paths.icons_dir(), move || st_icon_ctx.request_repaint());
            let bi_ctx = cc.egui_ctx.clone();
            let build_icons =
                ec_icons::IconService::new_large(paths.icons_dir(), move || bi_ctx.request_repaint());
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
                compare_next: false,
                stash: stash::StashState::default(),
                stash_win: stash_window::StashWindow::default(),
                stash_icons: icons::IconTextures::new(Some(st_icons)),
                stash_seq: 0,
                no_save: false,
                maximized_once: !args.minimized,
                mech,
                mech_overlay: mechanics_overlay::MechanicsOverlay::default(),
                mech_seq: 0,
                build: build::BuildState {
                    icons: Some(icons::IconTextures::mipmapped(Some(build_icons))),
                    ..Default::default()
                },
                build_worker: None,
                build_win: build_window::BuildWindow::default(),
                build_in_use: false,
                build_waker,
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
            // `EXILE_MECH_IMAGE=<png>`: escanea esa imagen al arrancar (pruebas sin el juego delante).
            #[cfg(debug_assertions)]
            if std::env::var("EXILE_MECH_IMAGE").is_ok()
                && let (Some(league), Some(w)) = (app.config.league.clone(), &app.mech)
            {
                app.mech_seq += 1;
                w.scan(mechanics::ScanRequest {
                    seq: app.mech_seq,
                    game: (0, 0, 1, 1),
                    cursor: None,
                    league,
                });
            }
            match std::env::var("EXILE_START_TAB").as_deref() {
                Ok("precios") => app.window.tab = main_window::Tab::Precios,
                Ok("alijo") => app.window.tab = main_window::Tab::Alijo,
                Ok("build") => app.window.tab = main_window::Tab::Build,
                Ok("pasivas") => {
                    app.window.tab = main_window::Tab::Build;
                    app.build.view = build::View::Pasivas;
                }
                Ok("gemas") => {
                    app.window.tab = main_window::Tab::Build;
                    app.build.view = build::View::Gemas;
                }
                _ => {}
            }
            Ok(Box::new(app))
        }),
    )
}
