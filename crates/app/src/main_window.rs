//! Ventana principal: cabecera de estado, pestañas y pie con el aviso de no afiliación (FR-002, FR-015).

use eframe::egui::{self, Color32, RichText};

use ec_core::config::{Config, CopyChord, PanelPos};
use ec_core::events::{ActionId, WarningKind};
use ec_core::hotkeys::{ActionRegistry, Chord, HotkeyConflict, Key};
use ec_core::{DISCLAIMER, time};
use ec_prices::cache::Cache;

use crate::icons::IconTextures;
use crate::prices_view::PricesView;
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Estado,
    Precios,
    Alijo,
    Build,
    Atajos,
    Ajustes,
    AcercaDe,
}

impl Tab {
    const ALL: [Tab; 7] = [
        Tab::Estado,
        Tab::Precios,
        Tab::Alijo,
        Tab::Build,
        Tab::Atajos,
        Tab::Ajustes,
        Tab::AcercaDe,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Estado => "Estado",
            Tab::Precios => "Precios",
            Tab::Alijo => "Alijo",
            Tab::Build => "Build",
            Tab::Atajos => "Atajos",
            Tab::Ajustes => "Ajustes",
            Tab::AcercaDe => "Acerca de",
        }
    }
}

/// Órdenes que la ventana pide a la app (la ventana no toca el sistema directamente).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    SetAutostart(bool),
    /// Asignar (`Some`) o quitar (`None`) el atajo de `action`; `clear_other` quita el de otra acción
    /// que lo tuviera (conflicto confirmado por el usuario).
    SetHotkey {
        action: &'static str,
        chord: Option<String>,
        clear_other: Option<&'static str>,
    },
    SetLeague(String),
    /// Combinación que envía el price check para copiar el objeto (spec 003 FR-002).
    SetCopyChord(CopyChord),
    /// Órdenes de la vista del alijo (spec 004).
    Stash(crate::stash_view::StashCommand),
    /// Órdenes de la vista de la build (spec 006).
    Build(crate::build_view::BuildCommand),
    RefreshNow,
    ArchiveLeague(String),
    DeleteLeague(String),
    /// Nueva posición del panel de estado; `save` = persistir ya (al soltar o con una posición rápida).
    SetStatusPanel {
        pos: PanelPosEq,
        save: bool,
    },
}

/// `PanelPos` con igualdad exacta (para poder derivar `Eq` en `UiCommand`).
#[derive(Debug, Clone, Copy)]
pub struct PanelPosEq(pub PanelPos);

impl PartialEq for PanelPosEq {
    fn eq(&self, o: &Self) -> bool {
        self.0.x.to_bits() == o.0.x.to_bits()
            && self.0.y.to_bits() == o.0.y.to_bits()
            && self.0.visible == o.0.visible
    }
}

impl Eq for PanelPosEq {}

pub struct MainWindow {
    pub tab: Tab,
    /// Acción cuyo atajo se está capturando.
    capturing: Option<ActionId>,
    capture_error: Option<String>,
    /// Conflicto pendiente de confirmación.
    conflict: Option<(ActionId, Chord, HotkeyConflict)>,
    /// Pestaña Precios (spec 002).
    prices: PricesView,
    /// Texturas de los iconos de la pestaña Precios.
    pub icons: IconTextures,
}

pub struct View<'a> {
    pub state: &'a AppState,
    pub config: &'a Config,
    pub config_warnings: &'a [String],
    pub overlay_enabled: bool,
    pub last_error: Option<&'a str>,
    pub registry: &'a ActionRegistry,
    pub hotkey_failed: &'a [String],
    pub cache: Option<&'a Cache>,
    /// Último refresco de la liga actual (memorizado por la app).
    pub last_fetch: Option<time::Timestamp>,
}

impl MainWindow {
    pub fn new(icons: IconTextures) -> Self {
        Self {
            tab: Tab::default(),
            capturing: None,
            capture_error: None,
            conflict: None,
            prices: PricesView::default(),
            icons,
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        view: &View<'_>,
        (stash, stash_icons): (&mut crate::stash::StashState, &mut IconTextures),
        sargs: &crate::stash_window::Args<'_>,
        (build, bctx): (&mut crate::build::BuildState, &crate::build_view::BuildCtx),
        commands: &mut Vec<UiCommand>,
    ) {
        scale_main_style(ui, crate::prices_view::scale());
        let state = view.state;
        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("exileCompanion");
                ui.separator();
                ui.label(view.config.league.as_deref().unwrap_or("liga: detectando…"));
                if state.leagues_offline {
                    ui.colored_label(Color32::from_rgb(230, 180, 60), "sin conexión");
                }
                ui.separator();
                ui.label(state.game.status.label_es());
                ui.separator();
                if state.sources.is_empty() {
                    ui.weak("fuentes: sin consultar");
                } else {
                    for (id, st) in &state.sources {
                        ui.label(format!("{}: {}", id.as_str(), st.label_es()));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button("Actualizar")
                        .on_hover_text("Descargar ligas y precios ahora")
                        .clicked()
                    {
                        commands.push(UiCommand::RefreshNow);
                    }
                });
            });
            ui.horizontal(|ui| {
                for tab in Tab::ALL {
                    ui.selectable_value(&mut self.tab, tab, tab.label());
                }
            });
            ui.add_space(2.0);
        });

        egui::Panel::bottom("footer").show(ui, |ui| {
            ui.add_space(2.0);
            ui.label(RichText::new(DISCLAIMER).small().color(Color32::GRAY));
            ui.add_space(2.0);
        });

        // FR-013: fuera de las pestañas con iconos no se guarda ninguna textura.
        if !matches!(self.tab, Tab::Precios | Tab::Alijo) {
            self.icons.clear();
        }
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Estado => estado(ui, view, commands),
            Tab::Precios => self.prices.ui(ui, view, &mut self.icons),
            Tab::Alijo => {
                let mut out = Vec::new();
                // Iconos a tamaño real (los del visor de precios van reducidos).
                let mut c = crate::stash_view::StashCtx {
                    icons: stash_icons,
                    now: ui.input(|i| i.time),
                    epoch: sargs.epoch,
                    units: sargs.units,
                    account: sargs.account,
                    league: sargs.league,
                    s: 1.0,
                };
                crate::stash_view::ui(ui, stash, &mut c, &mut out);
                commands.extend(out.into_iter().map(UiCommand::Stash));
            }
            Tab::Build => {
                let mut out = Vec::new();
                crate::build_view::ui(ui, build, bctx, &mut out);
                commands.extend(out.into_iter().map(UiCommand::Build));
            }
            Tab::Atajos => self.atajos(ui, view, commands),
            Tab::Ajustes => ajustes(ui, view, commands),
            Tab::AcercaDe => acerca_de(ui),
        });
    }
}

/// Textos y espaciados de la ventana principal a la escala de la resolución (720p/1080p = 1, 1440p ≈ 1,33).
fn scale_main_style(ui: &mut egui::Ui, s: f32) {
    if (s - 1.0).abs() < 0.01 {
        return;
    }
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.size *= s;
    }
    let sp = &mut style.spacing;
    sp.item_spacing *= s;
    sp.button_padding *= s;
    sp.interact_size *= s;
    sp.icon_width *= s;
    sp.icon_width_inner *= s;
    sp.icon_spacing *= s;
    sp.indent *= s;
}

impl MainWindow {
    /// T029: atajos configurables con captura y confirmación de conflictos (FR-005, FR-007).
    fn atajos(&mut self, ui: &mut egui::Ui, view: &View<'_>, commands: &mut Vec<UiCommand>) {
        ui.label("Los atajos solo actúan con PoE2 en primer plano; fuera del juego las teclas llegan a la aplicación activa.");
        ui.add_space(6.0);
        egui::Grid::new("hotkeys")
            .num_columns(3)
            .spacing([16.0, 8.0])
            .striped(true)
            .show(ui, |ui| {
                for spec in view.registry.specs() {
                    ui.label(spec.label_es);
                    let current = view
                        .config
                        .hotkeys
                        .get(spec.id.0)
                        .cloned()
                        .unwrap_or_else(|| spec.default_chord.unwrap_or("").to_owned());
                    if self.capturing == Some(spec.id) {
                        ui.colored_label(
                            Color32::from_rgb(214, 170, 80),
                            "Pulsa la combinación… (Esc cancela)",
                        );
                    } else {
                        ui.monospace(if current.is_empty() {
                            "sin asignar"
                        } else {
                            current.as_str()
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Cambiar").clicked() {
                            self.capturing = Some(spec.id);
                            self.capture_error = None;
                        }
                        if ui
                            .add_enabled(!current.is_empty(), egui::Button::new("Quitar"))
                            .clicked()
                        {
                            commands.push(UiCommand::SetHotkey {
                                action: spec.id.0,
                                chord: None,
                                clear_other: None,
                            });
                        }
                        if let Some(def) = spec.default_chord
                            && current != def
                            && ui.button("Por defecto").clicked()
                        {
                            self.try_assign(
                                spec.id,
                                def.parse().expect("atajo por defecto válido"),
                                view,
                                commands,
                            );
                        }
                    });
                    ui.end_row();
                }
            });
        if let Some(e) = &self.capture_error {
            warn_label(ui, e.clone());
        }
        for f in view.hotkey_failed {
            warn_label(
                ui,
                format!("Windows rechazó el atajo {f} (puede estar en uso por otra aplicación)."),
            );
        }

        if let Some(action) = self.capturing {
            self.capture(ui, action, view, commands);
        }
        self.conflict_dialog(ui, commands);
    }

    fn capture(
        &mut self,
        ui: &mut egui::Ui,
        action: ActionId,
        view: &View<'_>,
        commands: &mut Vec<UiCommand>,
    ) {
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = pressed else { return };
        if key == egui::Key::Escape {
            self.capturing = None;
            return;
        }
        let Some(k) = Key::from_name(key.name()) else {
            self.capture_error = Some(format!("La tecla «{}» no se puede usar en un atajo.", key.name()));
            return;
        };
        let text = Chord::new(mods.ctrl, mods.alt, mods.shift, k).to_string();
        match text.parse::<Chord>() {
            Ok(chord) => {
                self.capturing = None;
                self.try_assign(action, chord, view, commands);
            }
            Err(e) => self.capture_error = Some(format!("{text}: {e}")),
        }
    }

    fn try_assign(&mut self, action: ActionId, chord: Chord, view: &View<'_>, commands: &mut Vec<UiCommand>) {
        match view.registry.validate(action.0, &chord, &view.config.hotkeys) {
            Ok(()) => {
                self.capture_error = None;
                commands.push(UiCommand::SetHotkey {
                    action: action.0,
                    chord: Some(chord.to_string()),
                    clear_other: None,
                });
            }
            Err(c) => self.conflict = Some((action, chord, c)),
        }
    }

    fn conflict_dialog(&mut self, ui: &mut egui::Ui, commands: &mut Vec<UiCommand>) {
        let Some((action, chord, conflict)) = self.conflict.clone() else {
            return;
        };
        let mut decided = None;
        egui::Window::new("Conflicto de atajo")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.label(format!("{chord} {conflict}."));
                match &conflict {
                    HotkeyConflict::Duplicate(other) => {
                        ui.label(format!("Si lo guardas, se quitará de «{}».", other.0));
                    }
                    HotkeyConflict::Reserved(_) => {
                        ui.colored_label(
                            Color32::from_rgb(230, 180, 60),
                            "Mientras PoE2 esté en primer plano, el juego dejará de recibir esa combinación.",
                        );
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Guardar igualmente").clicked() {
                        decided = Some(true);
                    }
                    if ui.button("Cancelar").clicked() {
                        decided = Some(false);
                    }
                });
            });
        match decided {
            Some(true) => {
                let clear_other = match conflict {
                    HotkeyConflict::Duplicate(other) => Some(other.0),
                    HotkeyConflict::Reserved(_) => None,
                };
                commands.push(UiCommand::SetHotkey {
                    action: action.0,
                    chord: Some(chord.to_string()),
                    clear_other,
                });
                self.conflict = None;
            }
            Some(false) => self.conflict = None,
            None => {}
        }
    }
}

fn warn_label(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.colored_label(Color32::from_rgb(230, 180, 60), text.into());
}

fn estado(ui: &mut egui::Ui, view: &View<'_>, commands: &mut Vec<UiCommand>) {
    let state = view.state;
    ui.heading(state.game.status.label_es());
    if state.game.running() {
        let overlay = if view.overlay_enabled {
            "activado"
        } else {
            "ocultado por el usuario"
        };
        ui.label(format!("Overlay: {overlay}"));
        if let Some(r) = state.game.rect {
            ui.weak(format!(
                "Ventana del juego: {}×{} en ({}, {}), escala {:.2}",
                r.w, r.h, r.x, r.y, state.game.scale
            ));
        }
    }
    match &state.prices_updated {
        Some((league, at)) => {
            let age = time::age_secs(time::Timestamp::now(), *at);
            ui.label(format!(
                "Precios de {league} actualizados {}",
                time::format_age_es(age)
            ));
        }
        None => {
            ui.weak("Precios aún no descargados.");
        }
    }
    for w in &state.warnings {
        match w {
            WarningKind::ExclusiveFullscreen if state.game.exclusive_fullscreen => warn_label(
                ui,
                "PoE2 está en pantalla completa exclusiva: el overlay no puede dibujarse encima. Usa «ventana sin bordes».",
            ),
            WarningKind::ExclusiveFullscreen => {}
            WarningKind::Hdr => warn_label(
                ui,
                "HDR activo en el monitor del juego: puede afectar a funciones basadas en capturas.",
            ),
            WarningKind::CacheRecreated => {
                warn_label(ui, "La caché de precios estaba dañada y se ha recreado.");
            }
            WarningKind::LeagueEnded(l) => {
                ui.group(|ui| {
                    let now = view.config.league.as_deref().unwrap_or("la liga vigente");
                    warn_label(ui, format!("La liga «{l}» ya no está vigente (ahora se usa «{now}»). ¿Qué hago con su historial de precios?"));
                    ui.horizontal(|ui| {
                        if ui.button("Archivar").on_hover_text("Se guarda en un fichero aparte y se quita de la caché").clicked() {
                            commands.push(UiCommand::ArchiveLeague(l.clone()));
                        }
                        if ui.button("Borrar").clicked() {
                            commands.push(UiCommand::DeleteLeague(l.clone()));
                        }
                    });
                });
            }
        }
    }
    for w in view.config_warnings {
        warn_label(ui, format!("Configuración: {w}"));
    }
    if let Some(e) = view.last_error {
        warn_label(ui, e);
    }
}

fn ajustes(ui: &mut egui::Ui, view: &View<'_>, commands: &mut Vec<UiCommand>) {
    let config = view.config;
    liga(ui, view, commands);
    ui.add_space(8.0);
    let mut autostart = config.autostart;
    if ui
        .checkbox(&mut autostart, "Arrancar con Windows (minimizado junto al reloj)")
        .changed()
    {
        commands.push(UiCommand::SetAutostart(autostart));
    }
    ui.add_space(8.0);
    ui.group(|ui| {
        ui.strong("Price check");
        ui.label("Al pulsar su atajo, la app envía al juego una sola combinación de copia:");
        let mut chord = config.price_check.copy_chord;
        for c in [CopyChord::Advanced, CopyChord::Plain] {
            ui.radio_value(&mut chord, c, c.label_es());
        }
        if chord != config.price_check.copy_chord {
            commands.push(UiCommand::SetCopyChord(chord));
        }
    });
    ui.add_space(8.0);
    posicion_overlay(ui, config, commands);
    ui.add_space(8.0);
    ui.label(format!(
        "Moneda de referencia: {}",
        config.reference_currency.label_es()
    ));
    ui.label(format!(
        "Refresco de precios: cada {} min (solo con PoE2 en marcha)",
        config.refresh_minutes
    ));
}

/// US3: selector de liga (FR-009).
fn liga(ui: &mut egui::Ui, view: &View<'_>, commands: &mut Vec<UiCommand>) {
    let selected = view.config.league.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label("Liga:");
        egui::ComboBox::from_id_salt("league")
            .selected_text(if selected.is_empty() { "—" } else { &selected })
            .show_ui(ui, |ui| {
                for l in &view.state.leagues {
                    let label = if view.state.current_league.as_deref() == Some(l.as_str()) {
                        format!("{l} (vigente)")
                    } else {
                        l.clone()
                    };
                    if ui.selectable_label(*l == selected, label).clicked() && *l != selected {
                        commands.push(UiCommand::SetLeague(l.clone()));
                    }
                }
            });
        if view.state.leagues.is_empty() {
            ui.weak("(pulsa «Actualizar» para cargar la lista)");
        }
    });
}

/// FR-023: dónde aparece el panel de estado del overlay.
fn posicion_overlay(ui: &mut egui::Ui, config: &Config, commands: &mut Vec<UiCommand>) {
    let current = config.overlay.panels.get("status").copied().unwrap_or(PanelPos {
        x: 0.01,
        y: 0.02,
        visible: true,
    });
    let mut p = current;
    ui.group(|ui| {
        ui.strong("Panel del overlay");
        ui.weak("Mientras esta pestaña está abierta, el panel se muestra sobre el juego para que veas dónde queda.");
        ui.checkbox(&mut p.visible, "Mostrar panel de estado");
        ui.horizontal_wrapped(|ui| {
            ui.label("Posición rápida:");
            for (label, x, y) in [
                ("↖ Arriba izq.", 0.01, 0.02),
                ("⬆ Arriba centro", 0.5, 0.02),
                ("↗ Arriba der.", 0.99, 0.02),
                ("↙ Abajo izq.", 0.01, 0.98),
                ("↘ Abajo der.", 0.99, 0.98),
            ] {
                if ui.button(label).clicked() {
                    p.x = x;
                    p.y = y;
                }
            }
        });
        let mut x = p.x * 100.0;
        let mut y = p.y * 100.0;
        let rx = ui.add(egui::Slider::new(&mut x, 0.0..=100.0).text("horizontal (%)").fixed_decimals(1));
        let ry = ui.add(egui::Slider::new(&mut y, 0.0..=100.0).text("vertical (%)").fixed_decimals(1));
        if rx.changed() || ry.changed() {
            p.x = x / 100.0;
            p.y = y / 100.0;
        }
        let dragging = rx.dragged() || ry.dragged();
        let released = rx.drag_stopped() || ry.drag_stopped();
        if PanelPosEq(p) != PanelPosEq(current) || released {
            commands.push(UiCommand::SetStatusPanel { pos: PanelPosEq(p), save: !dragging });
        }
    });
}

fn acerca_de(ui: &mut egui::Ui) {
    ui.heading("exileCompanion");
    ui.label(format!("Versión {}", env!("CARGO_PKG_VERSION")));
    ui.label("Herramienta local para Path of Exile 2: price check, alijo, mecánicas y mejoras de build.");
    ui.add_space(8.0);
    ui.strong(DISCLAIMER);
    ui.label("Path of Exile es una marca de Grinding Gear Games. Esta aplicación no lee la memoria del juego, no modifica sus archivos y no automatiza acciones.");
    ui.label(
        "Datos de precios: poe.ninja y poe2scout. Iconos: arte oficial del juego (poe.ninja y CDN de GGG).",
    );
}
