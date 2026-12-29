//! exileCompanion — herramienta local para Path of Exile 2.
//! No afiliado ni respaldado por Grinding Gear Games.
#![windows_subsystem = "windows"]

mod actions;
mod hotkeys;
mod icons;
mod main_window;
mod overlay;
mod panel;
mod prices_view;
mod state;
mod tray;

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
use state::AppState;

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
            if t.close_panel {
                self.close_panel(false);
            }
            if let Some(h) = &mut self.hotkeys {
                h.set_active(self.state.game.hotkeys_active());
            }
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
        // Con la ventana oculta eframe no llama a ui(); lo pedimos solo cuando hay algo nuevo que pintar
        // (pedirlo siempre provoca un bucle de repintado a ~9 fps).
        if self.main_hidden && std::mem::take(&mut self.paint_while_hidden) {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
    }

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
            self.window.ui(ui, &view, &mut commands);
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

        if self.panel.show(&ctx, &self.state.game) == PanelOutcome::ClosedByUser {
            self.state.game.panel_open = false;
            if let Some(hwnd) = ec_win::game_window::find_poe2() {
                ec_win::game_window::focus(hwnd);
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.window.icons.shutdown();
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
                refresher,
                cache,
                last_fetch: None,
                _tray: tray,
                _watcher: watcher,
            };
            app.update_last_fetch();
            // Solo en builds de depuración: `EXILE_START_TAB=precios` abre esa pestaña (pruebas visuales).
            #[cfg(debug_assertions)]
            if std::env::var("EXILE_START_TAB").is_ok_and(|v| v == "precios") {
                app.window.tab = main_window::Tab::Precios;
            }
            Ok(Box::new(app))
        }),
    )
}
