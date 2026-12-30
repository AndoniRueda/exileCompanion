//! Panel del price check junto al cursor (spec 003 FR-009/FR-009a, research R7).
//!
//! Ventana propia del overlay, creada **visible** al abrirse (como el panel de la fase 0) y sin activar,
//! para no quitar el foco al juego. Tamaño proporcional al alto del juego. Los únicos y raros se dibujan
//! como el tooltip del juego (cabecera con el color de la rareza, propiedades y mods centrados, tiers a la
//! izquierda y recuadros MÍN/MÁX a la derecha) y debajo van el valor estimado y los anuncios.

// Geometría de ventanas y dibujo: x, y, w, h, s son los nombres naturales.
#![allow(clippy::many_single_char_names)]

use std::collections::HashMap;

use eframe::egui::{
    self, Align, Color32, Layout, RichText, Sense, Shape, Stroke, ViewportBuilder, ViewportId,
};

use ec_core::config::RefCurrency;
use ec_core::time;
use ec_items::{Item, Line, ModKind, Rarity};
use ec_prices::cache::{CachedPrice, CheckRecord};
use ec_trade::client::{LineKind, ListedItem};
use ec_trade::{Estimate, Mode, Query, SearchResult, TradeError, estimate};

use crate::icons::IconTextures;
use crate::prices_view::fmt_num;
use crate::state::GameState;

const PANEL: Color32 = Color32::from_rgb(22, 19, 16);
pub(crate) const BORDER: Color32 = Color32::from_rgb(90, 74, 42);
pub(crate) const GOLD: Color32 = Color32::from_rgb(200, 160, 80);
pub(crate) const TEXT: Color32 = Color32::from_rgb(220, 212, 196);
const WHITE: Color32 = Color32::from_rgb(240, 240, 240);
pub(crate) const MUTED: Color32 = Color32::from_rgb(127, 127, 127);
const STALE: Color32 = Color32::from_rgb(230, 180, 60);
pub(crate) const UP: Color32 = Color32::from_rgb(120, 200, 120);
pub(crate) const DOWN: Color32 = Color32::from_rgb(220, 110, 110);
// Colores del juego.
pub(crate) const UNIQUE: Color32 = Color32::from_rgb(175, 96, 37);
pub(crate) const RARE: Color32 = Color32::from_rgb(255, 255, 119);
pub(crate) const MAGIC: Color32 = Color32::from_rgb(136, 136, 255);
pub(crate) const NORMAL: Color32 = Color32::from_rgb(200, 200, 200);
const CRAFTED: Color32 = Color32::from_rgb(180, 180, 255);
const FRACTURED: Color32 = Color32::from_rgb(162, 145, 98);
const DESECRATED: Color32 = Color32::from_rgb(160, 210, 160);
const CORRUPTED: Color32 = Color32::from_rgb(210, 0, 0);
const PREFIX: Color32 = Color32::from_rgb(210, 110, 110);
const SUFFIX: Color32 = Color32::from_rgb(110, 150, 220);
const HIGHLIGHT: Color32 = Color32::from_rgb(52, 52, 58);

/// Moneda del trade: Exalted por unidad e icono (de la caché de precios).
#[derive(Debug, Clone, PartialEq)]
pub struct Currency {
    pub ex: f64,
    pub icon: Option<String>,
}

pub type Currencies = HashMap<String, Currency>;

/// Lo que muestra el panel.
pub enum View {
    Message {
        text: String,
        link: Option<String>,
    },
    Exchange {
        price: Box<CachedPrice>,
        stack: Option<(u32, u32)>,
    },
    Trade {
        item: Box<Item>,
        query: Option<Box<Query>>,
        result: Option<Result<SearchResult, TradeError>>,
        searching: bool,
        /// Tus price checks anteriores de esta base (historial local), del más reciente al más antiguo.
        history: Vec<CheckRecord>,
    },
    /// Solo la comparación con la build (atajo propio, sin price check).
    Compare { item: Box<Item> },
}

/// Órdenes del panel a la app.
pub enum PanelAction {
    Close,
    Search(Box<Query>),
    Open(String),
    /// Guardar el objeto con este valor (Exalted) en la pestaña privada local del alijo (spec 004 US4).
    AddToStash(f64),
}

pub struct PriceCheckPanel {
    pub view: Option<View>,
    /// Cursor (píxeles físicos) al pulsar el atajo.
    anchor: (i32, i32),
    /// Momento (s, reloj de egui) en que debe cerrarse solo (mensajes breves).
    auto_close: Option<f64>,
    /// El panel recibió el foco (el usuario hizo clic): al cerrar hay que devolverlo al juego.
    pub had_focus: bool,
    icons: IconTextures,
    /// Textos de los recuadros MÍN/MÁX, uno por filtro.
    edits: Vec<(String, String)>,
    /// Anuncio cuyo objeto se muestra completo al lado.
    preview: Option<usize>,
    /// Ventanas ya creadas y su último sitio (escala incluida). Se crean una vez y después solo se
    /// muestran u ocultan: destruirlas y crearlas en cada uso dejaba ~5 MB por vez (la copia del atlas
    /// de fuentes que sube cada ventana nueva).
    main_win: Option<(Px, f32)>,
    preview_win: Option<(Px, f32)>,
    /// Comparación con la build cargada (spec 008 US4); la pone la app en cada frame.
    pub build_cmp: Option<BuildCmp>,
}

/// El objeto del price check frente a lo equipado.
#[derive(Debug, Clone)]
pub enum BuildCmp {
    Waiting,
    /// Veredicto por slot y el detalle de PoB2 (lo que se gana en verde y lo que se pierde en rojo).
    Ready(Vec<CmpSlot>, Vec<ec_build::tooltip::TipLine>),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct CmpSlot {
    pub slot: String,
    pub equipped: Option<String>,
    pub score: f64,
}

/// Una fila de stat de PoB2 con sus colores (`^x…`).
fn colored_row(ui: &mut egui::Ui, row: &str, s: f32) {
    use ec_build::tooltip::spans;
    let mut job = egui::text::LayoutJob::default();
    for (c, t) in spans(row, [200, 200, 200]) {
        let [r, g, b] = c;
        job.append(
            &t,
            0.0,
            egui::TextFormat::simple(egui::FontId::proportional(11.0 * s), Color32::from_rgb(r, g, b)),
        );
    }
    ui.label(job);
}

/// Agrupa el detalle de PoB2 por slot: cada «Equipping this item in X will give you:» abre un grupo con
/// sus filas de cambio (sin la cabecera ni el «(replacing …)», que ya salen en el veredicto).
fn group_by_slot(lines: &[ec_build::tooltip::TipLine]) -> Vec<(String, Vec<String>)> {
    use ec_build::tooltip::{TipLine, plain};
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for l in lines {
        let TipLine::Text { text, .. } = l else { continue };
        for row in text.split('\n') {
            let p = plain(row);
            let pt = p.trim();
            if pt.contains("will give you") {
                let slot = p
                    .split(" in ")
                    .nth(1)
                    .and_then(|x| x.split(" will give you").next())
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                out.push((slot, Vec::new()));
            } else if pt.is_empty() || pt.starts_with("(replacing") {
                // cabecera o relleno: no es un cambio de stat.
            } else if let Some(g) = out.last_mut() {
                g.1.push(row.to_owned());
            }
        }
    }
    out
}

/// Veredicto de un slot (nombre, «en vez de X» y mejora/peor con la puntuación).
fn slot_verdict(ui: &mut egui::Ui, c: &CmpSlot) {
    let (verdict, col) = if c.score > 2.0 {
        ("mejora", UP)
    } else if c.score < -2.0 {
        ("peor", DOWN)
    } else {
        ("igual", TEXT)
    };
    ui.label(
        RichText::new(format!("{} · {verdict} ({:+.0})", crate::build_view::slot_es(&c.slot), c.score))
            .color(col)
            .strong(),
    );
    if let Some(e) = &c.equipped {
        ui.label(RichText::new(format!("en vez de {}", e.split(',').next().unwrap_or(e))).color(MUTED).small());
    }
}

/// «Con tu build»: por cada slot donde encaja el objeto, su veredicto y el detalle de PoB2 (verde lo que
/// gana, rojo lo que pierde). Si encaja en varios slots, se muestran en columnas, uno al lado de otro.
fn build_cmp(ui: &mut egui::Ui, item_name: &str, cmp: &BuildCmp, s: f32) {
    card(ui, s, |ui| {
        // Muchas líneas por slot: se aprietan para que el panel no crezca de más.
        ui.spacing_mut().item_spacing.y = 1.5 * s;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Con tu build").color(GOLD).strong());
            if !item_name.is_empty() {
                ui.label(RichText::new(item_name).color(MUTED));
            }
        });
        match cmp {
            BuildCmp::Waiting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Calculando con PoB2…").color(MUTED));
                });
            }
            BuildCmp::Error(e) => {
                ui.label(RichText::new(e).color(MUTED));
            }
            BuildCmp::Ready(slots, lines) => {
                let groups = group_by_slot(lines);
                if groups.is_empty() {
                    for c in slots {
                        slot_verdict(ui, c);
                    }
                    return;
                }
                let col = |ui: &mut egui::Ui, (slot, rows): &(String, Vec<String>)| {
                    match slots.iter().find(|c| c.slot == *slot) {
                        Some(c) => slot_verdict(ui, c),
                        None => {
                            ui.label(RichText::new(crate::build_view::slot_es(slot)).color(TEXT).strong());
                        }
                    }
                    ui.add_space(2.0 * s);
                    for row in rows {
                        colored_row(ui, row, s);
                    }
                };
                if groups.len() == 1 {
                    col(ui, &groups[0]);
                } else {
                    ui.columns(groups.len(), |cs| {
                        for (i, g) in groups.iter().enumerate() {
                            col(&mut cs[i], g);
                        }
                    });
                }
            }
        }
    });
}

/// Rectángulo en píxeles físicos.
#[derive(Clone, Copy)]
pub(crate) struct Px {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Px {
    fn distance(&self, px: f32, py: f32) -> f32 {
        let dx = (self.x - px).max(px - (self.x + self.w)).max(0.0);
        let dy = (self.y - py).max(py - (self.y + self.h)).max(0.0);
        dx.max(dy)
    }
}

impl PriceCheckPanel {
    pub fn new(icons: IconTextures) -> Self {
        Self {
            view: None,
            anchor: (0, 0),
            auto_close: None,
            had_focus: false,
            icons,
            edits: Vec::new(),
            preview: None,
            main_win: None,
            build_cmp: None,
            preview_win: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.view.is_some()
    }

    pub fn open(&mut self, view: View, anchor: (i32, i32), auto_close_at: Option<f64>) {
        self.view = Some(view);
        self.anchor = anchor;
        self.auto_close = auto_close_at;
        self.edits.clear();
        self.preview = None;
    }

    pub fn close(&mut self) {
        self.view = None;
        self.auto_close = None;
        self.preview = None;
        self.edits.clear();
        self.icons.clear();
    }

    pub fn shutdown(&self) {
        self.icons.shutdown();
    }

    /// Rehace los recuadros MÍN/MÁX desde la búsqueda (tras cambiarla fuera del dibujo).
    pub fn reset_edits(&mut self) {
        self.edits.clear();
    }

    /// Dibuja el panel (y el objeto de un anuncio, si se pidió). Devuelve las órdenes del usuario.
    #[allow(clippy::too_many_lines)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        game: &GameState,
        currency: RefCurrency,
        currencies: &Currencies,
    ) -> Vec<PanelAction> {
        let mut actions = Vec::new();
        let cmp = self.build_cmp.as_ref();
        let Some(view) = &mut self.view else {
            // Cerrado: las ventanas que ya existen siguen vivas pero ocultas.
            keep_hidden(
                ctx,
                "exile-pricecheck",
                "exileCompanion price check",
                self.main_win,
            );
            keep_hidden(
                ctx,
                "exile-pricecheck-item",
                "exileCompanion objeto",
                self.preview_win,
            );
            return actions;
        };
        let Some(game_rect) = game.rect else {
            actions.push(PanelAction::Close);
            return actions;
        };
        let now = ctx.input(|i| i.time);
        if self.auto_close.is_some_and(|t| now >= t) {
            actions.push(PanelAction::Close);
            return actions;
        }
        // Escala por el alto del juego (FR-009a), en píxeles físicos.
        #[allow(clippy::cast_precision_loss)]
        let (gx, gy, gw, gh) = (
            game_rect.x as f32,
            game_rect.y as f32,
            game_rect.w as f32,
            game_rect.h as f32,
        );
        let s = (gh / 1440.0).clamp(0.6, 1.6);
        let wide = matches!(view, View::Trade { .. } | View::Compare { .. });
        let (w, h) = if matches!(view, View::Compare { .. }) {
            // A medida de la comparación: una columna por slot y el alto medido (las líneas pueden partirse
            // en dos), para que el panel acabe justo debajo de la última estadística.
            match &self.build_cmp {
                Some(BuildCmp::Ready(_, lines)) => {
                    let g = group_by_slot(lines);
                    #[allow(clippy::cast_precision_loss)]
                    let n = g.len().max(1) as f32;
                    let w = ((220.0 * n + 24.0) * s).clamp(300.0 * s, gw * 0.55);
                    let col_wrap = (w / n) - 22.0 * s;
                    let font = egui::FontId::proportional(11.0 * s);
                    let gap = 1.5 * s;
                    let col_h = g
                        .iter()
                        .map(|(_, rows)| {
                            rows.iter()
                                .map(|row| {
                                    let t = ec_build::tooltip::plain(row);
                                    ctx.fonts_mut(|f| f.layout(t, font.clone(), Color32::WHITE, col_wrap))
                                        .size()
                                        .y
                                        + gap
                                })
                                .sum::<f32>()
                        })
                        .fold(0.0_f32, f32::max);
                    // Cabecera, veredicto («en vez de»), espaciados y márgenes de la tarjeta y la ventana
                    // (con holgura para que no salga la barra de scroll).
                    let h = (col_h + 100.0 * s).clamp(120.0 * s, gh * 0.92);
                    (w, h)
                }
                _ => (320.0 * s, 160.0 * s),
            }
        } else {
            let w = (if wide { 470.0 } else { 340.0 } * s).min(gw * 0.35);
            let h = if wide {
                (1300.0 * s).min(gh * 0.94)
            } else {
                (190.0 * s).min(gh * 0.6)
            };
            (w, h)
        };
        #[allow(clippy::cast_precision_loss)]
        let (cx, cy) = (self.anchor.0 as f32, self.anchor.1 as f32);
        let right = cx + 24.0 * s + w <= gx + gw;
        let x = if right {
            cx + 24.0 * s
        } else {
            (cx - 24.0 * s - w).max(gx)
        };
        let y = (cy - h / 2.0).clamp(gy, (gy + gh - h).max(gy));
        let main = Px { x, y, w, h };
        // Objeto del anuncio: al lado del panel, en el lado contrario al cursor.
        let pw = (420.0 * s).min(gw * 0.3);
        // Alto según el contenido del objeto anunciado.
        #[allow(clippy::cast_precision_loss)]
        let rows = match (&*view, self.preview) {
            (
                View::Trade {
                    result: Some(Ok(r)), ..
                },
                Some(i),
            ) => r
                .listings
                .get(i)
                .map_or(0, |l| l.item.sections.iter().map(|s| s.len() + 1).sum::<usize>()),
            _ => 0,
        } as f32;
        let ph = ((110.0 + rows * 24.0) * s).min(gh * 0.8);
        let preview_rect = Px {
            // A la derecha del panel si cabe; si no, a su izquierda (nunca encima del panel).
            x: if x + w + 8.0 * s + pw <= gx + gw {
                x + w + 8.0 * s
            } else {
                (x - pw - 8.0 * s).max(gx)
            },
            y: (y + 60.0 * s).min(gy + gh - ph),
            w: pw,
            h: ph,
        };

        // Cerrar al alejar el ratón: solo con el panel abierto y el juego delante. Con otra ventana en
        // primer plano (recortes de Windows, navegador…) el panel se queda como está.
        if game.hotkeys_active()
            && let Some((px, py)) = ec_win::input::cursor_pos()
        {
            #[allow(clippy::cast_precision_loss)]
            let (px, py) = (px as f32, py as f32);
            let margin = 150.0 * s;
            let mut d = main.distance(px, py);
            if self.preview.is_some() {
                d = d.min(preview_rect.distance(px, py));
            }
            let near_anchor = (px - cx).abs() < margin && (py - cy).abs() < margin;
            if d > margin && !near_anchor {
                actions.push(PanelAction::Close);
                return actions;
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));

        let ppp = if game.scale > 0.0 { game.scale } else { 1.0 };
        // Iconos de las monedas y del objeto: convierte en texturas los que han llegado.
        self.icons.poll(ctx, now);
        let icons = &mut self.icons;
        let edits = &mut self.edits;
        let preview = &mut self.preview;
        let mut focused = false;
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("exile-pricecheck"),
            builder("exileCompanion price check", main, ppp, true),
            |ui, _| {
                focused |= ui.input(|i| i.viewport().focused.unwrap_or(false));
                scale_style(ui, s);
                egui::CentralPanel::default()
                    .frame(window_frame(s))
                    .show(ui, |ui| {
                        ornament(ui, s);
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            actions.push(PanelAction::Close);
                        }
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| match view {
                                View::Message { text, link } => card(ui, s, |ui| {
                                    ui.label(RichText::new(text.as_str()).color(TEXT));
                                    if let Some(l) = link
                                        && gold_button(ui, "Abrir en el trade", true, s)
                                    {
                                        actions.push(PanelAction::Open(l.clone()));
                                    }
                                }),
                                View::Exchange { price, stack } => {
                                    card(ui, s, |ui| exchange(ui, price, *stack, currency, icons, now, s));
                                }
                                View::Trade {
                                    item,
                                    query,
                                    result,
                                    searching,
                                    history,
                                } => {
                                    let c = TradeCtx {
                                        currencies,
                                        icons,
                                        now,
                                        s,
                                    };
                                    let st = TradeState {
                                        query,
                                        result: result.as_ref(),
                                        searching: *searching,
                                        edits,
                                        preview,
                                        history,
                                    };
                                    trade(ui, item, st, &mut actions, c);
                                }
                                View::Compare { item } => {
                                    let name = item
                                        .name
                                        .as_deref()
                                        .filter(|n| !n.is_empty())
                                        .unwrap_or(item.base.as_str());
                                    match cmp {
                                        Some(cmp) => build_cmp(ui, name, cmp, s),
                                        None => card(ui, s, |ui| {
                                            ui.label(RichText::new("Con tu build").color(GOLD).strong());
                                            ui.label(
                                                RichText::new("Este objeto no encaja en ningún slot de tu build.")
                                                    .color(MUTED),
                                            );
                                        }),
                                    }
                                }
                            });
                    });
            },
        );
        // Objeto completo de un anuncio (icono del ojo).
        let listed = match (&self.view, *preview) {
            (
                Some(View::Trade {
                    result: Some(Ok(r)), ..
                }),
                Some(i),
            ) => r.listings.get(i).map(|l| l.item.clone()),
            _ => None,
        };
        self.main_win = Some((main, ppp));
        if listed.is_none() {
            keep_hidden(
                ctx,
                "exile-pricecheck-item",
                "exileCompanion objeto",
                self.preview_win,
            );
        }
        if let Some(item) = listed {
            self.preview_win = Some((preview_rect, ppp));
            ctx.show_viewport_immediate(
                ViewportId::from_hash_of("exile-pricecheck-item"),
                builder("exileCompanion objeto", preview_rect, ppp, true),
                |ui, _| {
                    focused |= ui.input(|i| i.viewport().focused.unwrap_or(false));
                    scale_style(ui, s);
                    egui::CentralPanel::default()
                        .frame(window_frame(s))
                        .show(ui, |ui| {
                            ornament(ui, s);
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                *preview = None;
                            }
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .show(ui, |ui| card(ui, s, |ui| listed_item(ui, &item, s)));
                        });
                },
            );
        }
        if focused {
            self.had_focus = true;
        }
        actions
    }
}

/// Fondo de la ventana: translúcido (se ve el juego detrás), como el panel de POE Overlay II.
pub(crate) fn window_frame(s: f32) -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(6, 5, 4, 175))
        .inner_margin(10.0 * s)
}

/// Recuadro opaco para el contenido (el objeto, mensajes…).
pub(crate) fn card<R>(ui: &mut egui::Ui, s: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(16, 13, 10, 245))
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(3.0)
        .inner_margin(8.0 * s)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Marco de la ventana al estilo del juego: doble filete dorado, esquinas reforzadas y rombos en el
/// centro de los lados superior e inferior.
pub(crate) fn ornament(ui: &egui::Ui, s: f32) {
    let rect = ui.max_rect().expand(10.0 * s);
    let p = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("pc-ornament").with(rect.min.x.to_bits()),
    ));
    let outer = rect.shrink(1.0);
    p.rect_stroke(
        outer,
        2.0,
        Stroke::new(1.5 * s, Color32::from_rgb(120, 94, 48)),
        egui::StrokeKind::Inside,
    );
    p.rect_stroke(
        outer.shrink(4.0 * s),
        1.0,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 94, 48, 110)),
        egui::StrokeKind::Inside,
    );
    // Esquinas en L más brillantes.
    let len = 18.0 * s;
    let st = Stroke::new(2.0 * s, GOLD);
    for (c, dx, dy) in [
        (outer.left_top(), 1.0, 1.0),
        (outer.right_top(), -1.0, 1.0),
        (outer.left_bottom(), 1.0, -1.0),
        (outer.right_bottom(), -1.0, -1.0),
    ] {
        p.line_segment([c, c + egui::vec2(dx * len, 0.0)], st);
        p.line_segment([c, c + egui::vec2(0.0, dy * len)], st);
        p.circle_filled(c + egui::vec2(dx * 4.0 * s, dy * 4.0 * s), 1.8 * s, GOLD);
    }
    // Rombos centrales.
    for y in [outer.top(), outer.bottom()] {
        let c = egui::pos2(outer.center().x, y);
        let d = 5.0 * s;
        let pts = vec![
            egui::pos2(c.x, c.y - d),
            egui::pos2(c.x + d, c.y),
            egui::pos2(c.x, c.y + d),
            egui::pos2(c.x - d, c.y),
        ];
        p.add(Shape::convex_polygon(
            pts.clone(),
            Color32::from_rgb(20, 16, 12),
            Stroke::NONE,
        ));
        p.add(Shape::closed_line(pts, Stroke::new(1.2 * s, GOLD)));
    }
}

/// Botón ancho al estilo del juego (franja completa, marco dorado, versalitas). Devuelve si se pulsó.
pub(crate) fn gold_button(ui: &mut egui::Ui, text: &str, enabled: bool, s: f32) -> bool {
    let w = ui.available_width();
    let h = 30.0 * s;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), sense);
    let hot = enabled && resp.hovered();
    let p = ui.painter();
    let base = if hot {
        Color32::from_rgb(58, 44, 24)
    } else {
        Color32::from_rgb(38, 30, 18)
    };
    p.rect_filled(rect, 3.0, base);
    // Brillo superior, como los botones del juego.
    p.rect_filled(
        egui::Rect::from_min_size(rect.min, egui::vec2(w, h * 0.45)),
        3.0,
        Color32::from_white_alpha(if hot { 14 } else { 8 }),
    );
    let frame = if !enabled {
        MUTED
    } else if hot {
        Color32::from_rgb(230, 190, 110)
    } else {
        Color32::from_rgb(150, 118, 60)
    };
    p.rect_stroke(rect, 3.0, Stroke::new(1.5 * s, frame), egui::StrokeKind::Inside);
    p.rect_stroke(
        rect.shrink(3.0 * s),
        2.0,
        Stroke::new(1.0, frame.gamma_multiply(0.4)),
        egui::StrokeKind::Inside,
    );
    let mut job = egui::text::LayoutJob::default();
    let color = if enabled { GOLD } else { MUTED };
    crate::fonts::small_caps(&mut job, text, BODY_SIZE * s, color);
    let galley = p.layout_job(job);
    p.galley(rect.center() - galley.size() / 2.0, galley, color);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.clicked()
}

/// Mantiene viva (y oculta) una ventana ya creada.
pub(crate) fn keep_hidden(ctx: &egui::Context, id: &str, title: &str, win: Option<(Px, f32)>) {
    if let Some((r, ppp)) = win {
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of(id),
            builder(title, r, ppp, false),
            |_, _| {},
        );
    }
}

pub(crate) fn builder(title: &str, r: Px, ppp: f32, visible: bool) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_visible(visible)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(false)
        .with_transparent(true)
        .with_position(egui::pos2(r.x / ppp, r.y / ppp))
        .with_inner_size(egui::vec2(r.w / ppp, r.h / ppp))
}

/// Escala texto y espaciados del panel (FR-009a).
pub(crate) fn scale_style(ui: &mut egui::Ui, s: f32) {
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.size *= s;
        // Todo el panel con la tipografía del juego (si está; si no, la proporcional por defecto).
        if font.family == egui::FontFamily::Proportional {
            font.family = crate::fonts::family();
        }
    }
    style.spacing.item_spacing *= s;
    style.spacing.button_padding *= s;
    style.spacing.interact_size *= s;
    style.spacing.icon_width *= s;
    style.spacing.icon_spacing *= s;
}

fn value_text(ex: f64, ex_per_div: f64, currency: RefCurrency) -> String {
    match currency {
        RefCurrency::Divine if ex_per_div > 0.0 => format!("{} div", fmt_num(ex / ex_per_div)),
        _ => format!("{} ex", fmt_num(ex)),
    }
}

fn exchange(
    ui: &mut egui::Ui,
    p: &CachedPrice,
    stack: Option<(u32, u32)>,
    currency: RefCurrency,
    icons: &mut IconTextures,
    t: f64,
    s: f32,
) {
    let now = time::Timestamp::now();
    ui.horizontal(|ui| {
        let size = egui::Vec2::splat(40.0 * s);
        if let Some(tex) = icons.get(p.icon_url.as_deref(), t) {
            ui.add(egui::Image::new((tex, size)));
        } else {
            ui.allocate_exact_size(size, Sense::hover());
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(&p.name).strong().color(GOLD));
            ui.label(
                RichText::new(format!(
                    "{} ex  ·  {} div",
                    fmt_num(p.value_exalted()),
                    fmt_num(p.value_divine)
                ))
                .color(TEXT),
            );
        });
    });
    if let Some((n, _)) = stack.filter(|(n, _)| *n > 1) {
        let total = p.value_exalted() * f64::from(n);
        ui.label(
            RichText::new(format!(
                "Montón ({n}): {}",
                value_text(total, p.exalted_per_divine, currency)
            ))
            .color(TEXT),
        );
    }
    if let Some(trend) = p.trend_7d {
        let c = if trend >= 0.0 { UP } else { DOWN };
        ui.label(
            RichText::new(format!(
                "7 días: {}{trend:.1} %",
                if trend >= 0.0 { "+" } else { "" }
            ))
            .color(c),
        );
    }
    let age = time::format_age_es(p.age_secs(now));
    let src = p.source.as_str();
    if p.stale {
        ui.label(
            RichText::new(format!("{src} · {age} · antiguo"))
                .small()
                .color(STALE),
        );
    } else {
        ui.label(RichText::new(format!("{src} · {age}")).small().color(MUTED));
    }
}

fn rarity_color(r: Rarity) -> Color32 {
    match r {
        Rarity::Unique => UNIQUE,
        Rarity::Rare => RARE,
        Rarity::Magic => MAGIC,
        _ => NORMAL,
    }
}

fn frame_color(frame: u8) -> Color32 {
    match frame {
        1 => MAGIC,
        2 => RARE,
        3 => UNIQUE,
        _ => NORMAL,
    }
}

fn rarity_label(r: Rarity) -> &'static str {
    match r {
        Rarity::Unique => "Unique",
        Rarity::Rare => "Rare",
        Rarity::Magic => "Magic",
        Rarity::Normal => "Normal",
        Rarity::Currency => "Currency",
        Rarity::Gem => "Gem",
        Rarity::Other => "",
    }
}

/// Tamaños de letra a 1440 p (se multiplican por la escala del panel).
pub(crate) const HEAD_SIZE: f32 = 20.0;
pub(crate) const BODY_SIZE: f32 = 15.0;
pub(crate) const SMALL_SIZE: f32 = 12.0;

/// Tono de la cabecera según la rareza, como en el juego (fondo, marco).
fn banner_colors(text: Color32) -> (Color32, Color32) {
    match text {
        UNIQUE => (Color32::from_rgb(38, 22, 12), Color32::from_rgb(150, 92, 42)),
        RARE => (Color32::from_rgb(30, 26, 14), Color32::from_rgb(150, 120, 60)),
        MAGIC => (Color32::from_rgb(16, 18, 34), Color32::from_rgb(80, 90, 160)),
        _ => (Color32::from_rgb(26, 26, 26), Color32::from_rgb(120, 120, 120)),
    }
}

/// Cabecera como la del juego: banda oscura con marco doble, medallones en los extremos y el nombre (y
/// la base) en versalitas con el color de la rareza.
pub(crate) fn header(ui: &mut egui::Ui, name: Option<&str>, base: &str, color: Color32, s: f32) {
    let (bg, frame) = banner_colors(color);
    let size = HEAD_SIZE * s;
    let lines = if name.is_some() { 2.0 } else { 1.0 };
    let h = lines * size * 1.2 + 12.0 * s;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, bg);
    // Brillo suave en la mitad superior.
    p.rect_filled(
        egui::Rect::from_min_size(rect.min, egui::vec2(w, h / 2.0)),
        2.0,
        Color32::from_white_alpha(6),
    );
    p.rect_stroke(rect, 2.0, Stroke::new(1.5 * s, frame), egui::StrokeKind::Inside);
    p.rect_stroke(
        rect.shrink(3.0 * s),
        1.0,
        Stroke::new(1.0, frame.gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    // Medallones.
    let r = (h * 0.3).min(14.0 * s);
    for cx in [rect.left() + r + 6.0 * s, rect.right() - r - 6.0 * s] {
        let c = egui::pos2(cx, rect.center().y);
        p.circle_filled(c, r, bg);
        p.circle_stroke(c, r, Stroke::new(1.5 * s, frame));
        p.circle_stroke(c, r * 0.55, Stroke::new(1.0, frame.gamma_multiply(0.7)));
        p.circle_filled(c, r * 0.22, frame);
    }
    let mut job = egui::text::LayoutJob {
        halign: Align::Center,
        ..Default::default()
    };
    if let Some(n) = name {
        crate::fonts::small_caps(&mut job, n, size, color);
        crate::fonts::small_caps(&mut job, "\n", size, color);
    }
    crate::fonts::small_caps(&mut job, base, size, color);
    job.wrap.max_width = w - 4.0 * r;
    let galley = ui.painter().layout_job(job);
    let pos = egui::pos2(rect.center().x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, color);
}

/// Separador dorado entre secciones (más brillante en el centro, como en el juego).
fn separator(ui: &mut egui::Ui, s: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 10.0 * s), Sense::hover());
    let y = rect.center().y;
    let c = rect.center().x;
    let half = w * 0.32;
    let p = ui.painter();
    p.line_segment(
        [egui::pos2(c - half, y), egui::pos2(c + half, y)],
        Stroke::new(1.0, GOLD.gamma_multiply(0.35)),
    );
    p.line_segment(
        [egui::pos2(c - half * 0.6, y), egui::pos2(c + half * 0.6, y)],
        Stroke::new(1.0, GOLD.gamma_multiply(0.7)),
    );
}

/// «Label: valor (augmented)» en versalitas: el nombre en gris y el valor en blanco (azul si está
/// aumentado).
fn prop_line(ui: &mut egui::Ui, text: &str, s: f32) {
    let (label, value) = match text.split_once(": ") {
        Some((l, v)) => (l, Some(v)),
        None => (text, None),
    };
    let size = BODY_SIZE * s;
    let mut job = egui::text::LayoutJob {
        halign: Align::Center,
        ..Default::default()
    };
    match value {
        Some(v) => {
            let augmented = v.contains("(augmented)");
            let v = v.replace("(augmented)", "");
            crate::fonts::small_caps(&mut job, &format!("{label}: "), size, MUTED);
            crate::fonts::small_caps(&mut job, v.trim(), size, if augmented { MAGIC } else { WHITE });
        }
        None => crate::fonts::small_caps(&mut job, label, size, MUTED),
    }
    job.wrap.max_width = ui.available_width();
    ui.vertical_centered(|ui| ui.label(job));
}

/// Opción con rombo (relleno si está elegida), como los modos del panel de POE Overlay. Devuelve si se pulsó.
fn diamond_option(ui: &mut egui::Ui, on: bool, label: &str, s: f32) -> bool {
    let mut job = egui::text::LayoutJob::default();
    crate::fonts::small_caps(&mut job, label, BODY_SIZE * s, TEXT);
    let galley = ui.painter().layout_job(job);
    let d = 11.0 * s;
    let size = egui::vec2(d + 6.0 * s + galley.size().x, galley.size().y.max(d));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let c = egui::pos2(rect.left() + d / 2.0, rect.center().y);
    let pts = vec![
        egui::pos2(c.x, c.y - d / 2.0),
        egui::pos2(c.x + d / 2.0, c.y),
        egui::pos2(c.x, c.y + d / 2.0),
        egui::pos2(c.x - d / 2.0, c.y),
    ];
    let color = if resp.hovered() { WHITE } else { TEXT };
    let p = ui.painter();
    if on {
        p.add(Shape::convex_polygon(pts.clone(), color, Stroke::NONE));
    }
    p.add(Shape::closed_line(pts, Stroke::new(1.2 * s, color)));
    p.galley(
        egui::pos2(rect.left() + d + 6.0 * s, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Propiedad tal como la escribe el panel de POE Overlay: los huecos de runa como número.
fn game_prop(p: &str) -> String {
    match p.strip_prefix("Sockets:") {
        Some(rest) => format!("Rune Sockets: {}", rest.split_whitespace().count()),
        None => p.to_owned(),
    }
}

fn mod_color(kind: ModKind) -> Color32 {
    match kind {
        ModKind::Crafted => CRAFTED,
        ModKind::Fractured => FRACTURED,
        _ => MAGIC,
    }
}

fn tier_color(tier: &str) -> Color32 {
    if tier.starts_with('P') { PREFIX } else { SUFFIX }
}

/// Filtro editable de una fila: activado, textos MÍN/MÁX y si el trade reconoce el mod.
struct RowFilter<'a> {
    enabled: &'a mut bool,
    texts: &'a mut (String, String),
    known: bool,
}

/// Fila de un mod: tier a la izquierda, texto centrado en versalitas (resaltado si entra en la búsqueda;
/// clic para activarlo) y recuadros MÍN/MÁX a la derecha. Altura justa del texto, como en el juego.
/// Devuelve si el usuario cambió algo.
fn mod_row(
    ui: &mut egui::Ui,
    tier: Option<&str>,
    text: &str,
    color: Color32,
    filter: Option<RowFilter<'_>>,
    s: f32,
) -> bool {
    let total = ui.available_width();
    let tier_w = 34.0 * s;
    let box_w = 40.0 * s;
    let boxes = if filter.is_some() {
        2.0 * box_w + 10.0 * s
    } else {
        0.0
    };
    let mid = (total - tier_w - boxes - 8.0 * s).max(60.0);
    let (known, enabled) = filter.as_ref().map_or((true, false), |f| (f.known, *f.enabled));
    let unknown = filter.is_some() && !known;
    let c = if unknown {
        color.gamma_multiply(0.45)
    } else {
        color
    };
    let mut job = egui::text::LayoutJob {
        halign: Align::Center,
        ..Default::default()
    };
    crate::fonts::small_caps(&mut job, text, BODY_SIZE * s, c);
    job.wrap.max_width = mid;
    let galley = ui.painter().layout_job(job);
    let row_h = (galley.size().y + 3.0 * s).max(20.0 * s);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, row_h), Sense::hover());
    let mid_center = rect.left() + tier_w + mid / 2.0;
    let text_rect = egui::Rect::from_center_size(
        egui::pos2(mid_center, rect.center().y),
        egui::vec2(galley.size().x, galley.size().y),
    );
    if enabled {
        ui.painter()
            .rect_filled(text_rect.expand2(egui::vec2(3.0 * s, 1.0 * s)), 1.0, HIGHLIGHT);
    }
    ui.painter()
        .galley(egui::pos2(mid_center, text_rect.top()), galley, c);
    if let Some(t) = tier {
        ui.painter().text(
            egui::pos2(rect.left() + 2.0 * s, rect.center().y),
            egui::Align2::LEFT_CENTER,
            t,
            egui::FontId::new(SMALL_SIZE * s, crate::fonts::family()),
            tier_color(t),
        );
    }
    let mut changed = false;
    let mut filter = filter;
    let clickable = filter.is_some() && known;
    let resp = ui.interact(
        text_rect,
        ui.scope_id().with(("mod", text, rect.top().to_bits())),
        Sense::click(),
    );
    let resp = if unknown {
        resp.on_hover_text("El trade no reconoce este mod: no entra en la búsqueda")
    } else {
        resp
    };
    if clickable
        && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        && let Some(f) = filter.as_mut()
    {
        *f.enabled = !*f.enabled;
        changed = true;
    }
    if let Some(f) = filter.as_mut() {
        let boxes_rect = egui::Rect::from_min_max(
            egui::pos2(rect.right() - boxes, rect.top()),
            egui::pos2(rect.right(), rect.bottom()),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(boxes_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let known = f.known;
        child.add_enabled_ui(known, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0 * s;
            ui.spacing_mut().interact_size.y = 16.0 * s;
            for (txt, hint) in [(&mut f.texts.0, "min"), (&mut f.texts.1, "max")] {
                let r = ui.add(
                    egui::TextEdit::singleline(txt)
                        .font(egui::FontId::proportional(SMALL_SIZE * s))
                        .margin(egui::Margin::symmetric(3, 0))
                        .background_color(Color32::from_rgb(44, 42, 40))
                        .text_color(WHITE)
                        .desired_width(box_w)
                        .hint_text(hint),
                );
                changed |= r.changed();
            }
        });
    }
    changed
}

fn parse_box(t: &str) -> Option<f64> {
    let t = t.trim().replace(',', ".");
    if t.is_empty() { None } else { t.parse().ok() }
}

fn fmt_box(v: Option<f64>) -> String {
    v.map_or_else(String::new, |v| {
        if (v - v.round()).abs() < 1e-9 {
            format!("{v:.0}")
        } else {
            format!("{v:.1}")
        }
    })
}

/// Contexto de dibujo común del panel de trade.
struct TradeCtx<'a> {
    currencies: &'a Currencies,
    icons: &'a mut IconTextures,
    now: f64,
    s: f32,
}

/// Estado del panel de trade que el dibujo puede cambiar.
struct TradeState<'a> {
    query: &'a mut Option<Box<Query>>,
    result: Option<&'a Result<SearchResult, TradeError>>,
    searching: bool,
    edits: &'a mut Vec<(String, String)>,
    preview: &'a mut Option<usize>,
    history: &'a [CheckRecord],
}

fn edits_for(q: &Query) -> Vec<(String, String)> {
    q.filters
        .iter()
        .map(|f| (fmt_box(f.min), fmt_box(f.max)))
        .collect()
}

/// El objeto (como en el juego) con sus filtros y los modos de búsqueda.
#[allow(clippy::too_many_lines)]
fn item_with_filters(
    ui: &mut egui::Ui,
    item: &Item,
    st: &mut TradeState<'_>,
    actions: &mut Vec<PanelAction>,
    s: f32,
) {
    header(ui, item.name.as_deref(), &item.base, rarity_color(item.rarity), s);
    ui.add_space(4.0 * s);
    {
        // «Item Rarity: Rare» con el valor en el color de la rareza.
        let size = BODY_SIZE * s;
        let mut job = egui::text::LayoutJob {
            halign: Align::Center,
            ..Default::default()
        };
        crate::fonts::small_caps(&mut job, "Item Rarity: ", size, MUTED);
        crate::fonts::small_caps(
            &mut job,
            rarity_label(item.rarity),
            size,
            rarity_color(item.rarity),
        );
        ui.vertical_centered(|ui| ui.label(job));
    }
    if let Some(l) = item.item_level {
        prop_line(ui, &format!("Item Level: {l}"), s);
    }
    if let Some(q) = st.query.as_deref()
        && st.edits.len() != q.filters.len()
    {
        *st.edits = edits_for(q);
    }
    let mut changed = false;
    for section in &item.display {
        let lines: Vec<&Line> = section
            .iter()
            .filter(|l| !matches!(l, Line::Prop(p) if p.starts_with("Item Level:")))
            .collect();
        if lines.is_empty() {
            continue;
        }
        separator(ui, s);
        for line in lines {
            match line {
                Line::Prop(p) => prop_line(ui, &game_prop(p), s),
                Line::Text(t) => {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(t).italics().color(UNIQUE.gamma_multiply(0.8)))
                    });
                }
                Line::Flag(f) => {
                    let col = if f == "Corrupted" { CORRUPTED } else { MAGIC };
                    ui.vertical_centered(|ui| ui.label(RichText::new(f).color(col)));
                }
                Line::Mod(i) => {
                    let m = &item.mods[*i];
                    let ready = st
                        .query
                        .as_ref()
                        .is_some_and(|q| q.filters.len() == st.edits.len());
                    let filter = match st.query.as_deref_mut() {
                        Some(q) if ready => {
                            q.filters.iter().position(|f| f.mod_index == Some(*i)).map(|fi| {
                                let f = &mut q.filters[fi];
                                RowFilter {
                                    known: f.stat_id.is_some(),
                                    enabled: &mut f.enabled,
                                    texts: &mut st.edits[fi],
                                }
                            })
                        }
                        _ => None,
                    };
                    changed |= mod_row(ui, m.tier.as_deref(), &m.text, mod_color(m.kind), filter, s);
                }
            }
        }
    }
    let Some(q) = st.query.as_deref_mut() else { return };
    if st.edits.len() != q.filters.len() {
        return;
    }
    // Pseudo (resistencia total) al final, como los «total» del panel de POE Overlay.
    let pseudo: Vec<usize> = (0..q.filters.len())
        .filter(|&i| q.filters[i].mod_index.is_none())
        .collect();
    if !pseudo.is_empty() {
        separator(ui, s);
        for fi in pseudo {
            let label = q.filters[fi].label.clone();
            let f = &mut q.filters[fi];
            let row = RowFilter {
                enabled: &mut f.enabled,
                texts: &mut st.edits[fi],
                known: true,
            };
            changed |= mod_row(ui, None, &label, TEXT, Some(row), s);
        }
    }
    if changed {
        for (f, (a, b)) in q.filters.iter_mut().zip(st.edits.iter()) {
            f.min = parse_box(a);
            f.max = parse_box(b);
        }
    }
    separator(ui, s);
    // Modos (Base de crafteo solo para no únicos), como en el panel de POE Overlay.
    let modes: &[Mode] = if q.name.is_some() {
        &[Mode::Quick, Mode::Exact, Mode::Wide]
    } else {
        &[Mode::Base, Mode::Quick, Mode::Exact, Mode::Wide]
    };
    // Rejilla de 2 columnas, cada opción centrada en su celda.
    let mut picked = None;
    for row in modes.chunks(2) {
        ui.columns(2, |cols| {
            for (col, &m) in cols.iter_mut().zip(row) {
                let label = match m {
                    Mode::Quick => "Rápido (−10 %)",
                    Mode::Exact => "Exacto",
                    Mode::Wide => "Amplio (−20 %)",
                    Mode::Base => "Base de crafteo",
                };
                col.vertical_centered(|ui| {
                    if diamond_option(ui, q.mode == m, label, s) && q.mode != m {
                        picked = Some(m);
                    }
                });
            }
        });
        ui.add_space(2.0 * s);
    }
    // Mientras busca no se cambia de modo (evita búsquedas en cola).
    if let Some(m) = picked.filter(|_| !st.searching) {
        q.set_mode(m);
        *st.edits = edits_for(q);
        actions.push(PanelAction::Search(Box::new(q.clone())));
    }
    ui.add_space(4.0 * s);
    let label = if st.searching { "Buscando…" } else { "Buscar" };
    if gold_button(ui, label, !st.searching, s) {
        actions.push(PanelAction::Search(Box::new(q.clone())));
    }
}

fn trade(
    ui: &mut egui::Ui,
    item: &Item,
    mut st: TradeState<'_>,
    actions: &mut Vec<PanelAction>,
    mut c: TradeCtx<'_>,
) {
    let s = c.s;
    card(ui, s, |ui| item_with_filters(ui, item, &mut st, actions, s));
    ui.add_space(6.0 * s);
    let units = crate::units::Units::from_rates(|id| c.currencies.get(id).map(|x| x.ex));
    let ok = st.result.and_then(|r| r.as_ref().ok());
    // 1. Valor estimado: siempre, entre las estadísticas y la tabla.
    let est = ok.and_then(|r| {
        let prices: Vec<Option<f64>> = r.listings.iter().map(|l| l.value_ex).collect();
        estimate(&prices)
    });
    let status = if st.searching { Some("Buscando…") } else { None };
    estimate_box(ui, est.as_ref(), status, units, &mut c);
    history_line(ui, st.history, est.is_some(), units, &c);
    if let Some(e) = est.as_ref().filter(|_| !st.searching)
        && ui
            .small_button(RichText::new("Añadir al alijo").size(SMALL_SIZE * s))
            .on_hover_text("Para objetos de pestañas privadas: se suma al alijo con este valor")
            .clicked()
    {
        actions.push(PanelAction::AddToStash(e.value_ex));
    }
    ui.add_space(4.0 * s);
    // 2. Resultados de la búsqueda y enlace.
    ui.horizontal(|ui| {
        let (shown, total) = ok.map_or((0, 0), |r| (r.listings.len().min(10), r.total));
        ui.label(
            RichText::new(format!("{shown}/{total}"))
                .size(SMALL_SIZE * s)
                .color(MUTED),
        );
        // Pocos resultados: ampliar un paso y repetir (una búsqueda por clic).
        let few = ok.is_some_and(|r| r.listings.len() < 3) && !st.searching;
        if few && let Some(q) = st.query.as_deref() {
            let mut wider = q.clone();
            if let Some(step) = wider.widen()
                && ui
                    .button(RichText::new("Ampliar y reintentar").size(SMALL_SIZE * s))
                    .on_hover_text(format!("Siguiente búsqueda: {step}"))
                    .clicked()
            {
                actions.push(PanelAction::Search(Box::new(wider)));
            }
        }
        if let Some(r) = ok {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .link(RichText::new("pathofexile.com/trade2").size(SMALL_SIZE * s))
                    .clicked()
                {
                    actions.push(PanelAction::Open(r.link.clone()));
                }
                ui.label(RichText::new("Resultados de").size(SMALL_SIZE * s).color(MUTED));
            });
        }
    });
    // 3. Tabla: siempre con cabecera; mensaje dentro si no hay filas.
    let message = match (st.searching, st.result) {
        (true, _) => Some(("Buscando…".to_owned(), MUTED)),
        (false, None) => Some(("Sin resultados".to_owned(), MUTED)),
        (false, Some(Err(TradeError::Wait(w)))) => {
            Some((format!("Límite de peticiones: espera {w} s"), STALE))
        }
        (false, Some(Err(e))) => Some((e.to_string(), DOWN)),
        (false, Some(Ok(r))) if r.listings.is_empty() => Some(("Sin resultados".to_owned(), MUTED)),
        (false, Some(Ok(_))) => None,
    };
    listings(
        ui,
        ok.filter(|_| message.is_none()),
        message.as_ref(),
        st.preview,
        &mut c,
    );
}

/// Tus tasaciones anteriores de esta base (historial local): «antes: hace 2 h ~4 ex · hace 3 d ~5 ex».
fn history_line(
    ui: &mut egui::Ui,
    history: &[CheckRecord],
    has_current: bool,
    units: crate::units::Units,
    c: &TradeCtx<'_>,
) {
    let s = c.s;
    let now = time::Timestamp::now();
    // Con un resultado en pantalla, el primero del historial es esta misma búsqueda.
    let past: Vec<&CheckRecord> = history
        .iter()
        .filter(|r| r.value_ex.is_some())
        .skip(usize::from(has_current))
        .take(3)
        .collect();
    if past.is_empty() {
        return;
    }
    let text = past
        .iter()
        .map(|r| {
            let age = time::format_age_es(time::age_secs(now, r.at));
            let v = r
                .value_ex
                .map_or_else(|| "sin precio".to_owned(), |v| units.text(v));
            format!("{age} {v}")
        })
        .collect::<Vec<_>>()
        .join("  ·  ");
    ui.add_space(2.0 * s);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(format!("Tus tasaciones anteriores: {text}"))
                .size(SMALL_SIZE * s * 0.95)
                .color(MUTED),
        )
        .on_hover_text("Historial local de tus price checks de esta base (últimos 90 días)");
    });
}

fn currency_icon(ui: &mut egui::Ui, id: &str, c: &mut TradeCtx<'_>, size: f32) {
    let url = c.currencies.get(id).and_then(|x| x.icon.clone());
    if let Some(tex) = c.icons.get(url.as_deref(), c.now) {
        ui.add(egui::Image::new((tex, egui::Vec2::splat(size))));
    } else {
        ui.label(RichText::new(id).small().color(GOLD));
    }
}

fn estimate_box(
    ui: &mut egui::Ui,
    e: Option<&Estimate>,
    status: Option<&str>,
    units: crate::units::Units,
    c: &mut TradeCtx<'_>,
) {
    let s = c.s;
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(4.0)
        .inner_margin(6.0 * s)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Valor estimado").size(SMALL_SIZE * s).color(TEXT));
                let Some(e) = e else {
                    let text = status.unwrap_or("~ —");
                    ui.label(RichText::new(text).size(20.0 * s).strong().color(MUTED));
                    ui.label(
                        RichText::new("Sin anuncios con precio conocido")
                            .size(SMALL_SIZE * s)
                            .color(MUTED),
                    );
                    return;
                };
                // Exalted < 3 Chaos ≤ Chaos < 1 Divine ≤ Divine < 1 Mirror ≤ Mirror.
                let (amount, id) = units.pick(e.value_ex);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() / 2.0 - 50.0 * s).max(0.0));
                    // «≈» con la tipografía normal: Fontin no lo trae y su «~» parece un guion.
                    ui.label(
                        RichText::new("≈")
                            .size(20.0 * s)
                            .family(egui::FontFamily::Proportional)
                            .color(WHITE),
                    );
                    ui.label(
                        RichText::new(fmt_num(amount))
                            .size(20.0 * s)
                            .strong()
                            .color(WHITE),
                    );
                    currency_icon(ui, id, c, 22.0 * s);
                });
                let rel = match e.reliability {
                    ec_trade::Reliability::High => UP,
                    ec_trade::Reliability::Medium => STALE,
                    ec_trade::Reliability::Low => DOWN,
                };
                let mut job = egui::text::LayoutJob {
                    halign: Align::Center,
                    ..Default::default()
                };
                let f = |col: Color32| egui::TextFormat {
                    font_id: egui::FontId::new(SMALL_SIZE * s * 0.9, crate::fonts::family()),
                    color: col,
                    ..Default::default()
                };
                // El rango, en la moneda que toca a cada extremo.
                job.append("Rango: ", 0.0, f(MUTED));
                job.append(
                    &format!("{}–{}", units.text(e.min_ex), units.text(e.max_ex)),
                    0.0,
                    f(WHITE),
                );
                job.append("   Fiabilidad: ", 0.0, f(MUTED));
                job.append(e.reliability.label_es(), 0.0, f(rel));
                ui.label(job);
            });
        });
}

/// Cantidad del anuncio: entera sin decimales («7 ×»), como en el trade.
fn amount_text(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        fmt_num(v)
    }
}

/// Botón con un ojo dibujado (las fuentes no traen el emoji).
fn eye_button(ui: &mut egui::Ui, on: bool, s: f32) -> egui::Response {
    let size = egui::vec2(24.0 * s, 18.0 * s);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let bg = if on {
        HIGHLIGHT
    } else if resp.hovered() {
        Color32::from_rgb(44, 42, 40)
    } else {
        Color32::from_rgb(34, 32, 30)
    };
    p.rect_filled(rect, 3.0, bg);
    let c = rect.center();
    let col = if on || resp.hovered() { WHITE } else { TEXT };
    let w = 8.0 * s;
    let h = 4.5 * s;
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for i in 0..=12 {
        #[allow(clippy::cast_precision_loss)]
        let t = i as f32 / 12.0;
        let x = c.x - w + 2.0 * w * t;
        let y = h * (std::f32::consts::PI * t).sin();
        top.push(egui::pos2(x, c.y - y));
        bottom.push(egui::pos2(x, c.y + y));
    }
    p.add(Shape::line(top, Stroke::new(1.2 * s, col)));
    p.add(Shape::line(bottom, Stroke::new(1.2 * s, col)));
    p.circle_filled(c, 2.4 * s, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// Anchos relativos de las columnas de la tabla de anuncios.
const COLS: [f32; 6] = [0.08, 0.22, 0.11, 0.11, 0.28, 0.20];

/// Fila de la tabla con celdas de ancho fijo.
fn table_row(ui: &mut egui::Ui, h: f32, fill: Option<Color32>, mut cell: impl FnMut(usize, &mut egui::Ui)) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    if let Some(f) = fill {
        ui.painter().rect_filled(rect, 0.0, f);
    }
    let mut x = rect.left();
    for (i, frac) in COLS.iter().enumerate() {
        let cw = w * frac;
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cw, h));
        let layout = if i == 5 {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::centered_and_justified(egui::Direction::LeftToRight)
        };
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(egui::vec2(3.0, 0.0)))
                .layout(layout),
        );
        cell(i, &mut child);
        x += cw;
    }
}

/// Tabla de anuncios: siempre con cabecera; `message` sustituye a las filas (sin resultados, buscando…).
fn listings(
    ui: &mut egui::Ui,
    r: Option<&SearchResult>,
    message: Option<&(String, Color32)>,
    preview: &mut Option<usize>,
    c: &mut TradeCtx<'_>,
) {
    let s = c.s;
    let now = time::Timestamp::now().0;
    let row_h = 26.0 * s;
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(3.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let heads = ["", "Precio", "iLvl", "Q%", "Cuenta", "Listado"];
            table_row(ui, row_h, Some(Color32::from_rgb(40, 36, 30)), |i, ui| {
                ui.label(RichText::new(heads[i]).size(SMALL_SIZE * s).strong().color(TEXT));
            });
            if let Some((text, color)) = message {
                ui.add_space(8.0 * s);
                ui.vertical_centered(|ui| ui.label(RichText::new(text).size(SMALL_SIZE * s).color(*color)));
                ui.add_space(8.0 * s);
                return;
            }
            let Some(r) = r else { return };
            for (i, l) in r.listings.iter().take(10).enumerate() {
                let fill = (i % 2 == 1).then_some(Color32::from_rgb(28, 25, 21));
                table_row(ui, row_h, fill, |col, ui| match col {
                    0 => {
                        let on = *preview == Some(i);
                        if eye_button(ui, on, s)
                            .on_hover_text("Ver el objeto completo")
                            .clicked()
                        {
                            *preview = if on { None } else { Some(i) };
                        }
                    }
                    1 => {
                        let cell = ui
                            .horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{} ×", amount_text(l.amount)))
                                        .size(BODY_SIZE * s)
                                        .color(WHITE),
                                );
                                currency_icon(ui, &l.currency, c, 20.0 * s);
                            })
                            .response;
                        // Conversión a las otras monedas al pasar el ratón.
                        if let Some(ex) = l.value_ex {
                            let conv: Vec<(&str, f64)> = ["divine", "exalted", "chaos"]
                                .into_iter()
                                .filter(|id| *id != l.currency)
                                .filter_map(|id| {
                                    c.currencies
                                        .get(id)
                                        .filter(|x| x.ex > 0.0)
                                        .map(|x| (id, ex / x.ex))
                                })
                                .collect();
                            if !conv.is_empty() {
                                cell.on_hover_ui(|ui| {
                                    for (id, n) in conv {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(format!("{}×", fmt_num(n))).color(WHITE));
                                            currency_icon(ui, id, c, 20.0 * s);
                                        });
                                    }
                                });
                            }
                        }
                    }
                    2 => {
                        ui.label(
                            RichText::new(l.ilvl.map_or_else(|| "—".into(), |v| v.to_string())).color(TEXT),
                        );
                    }
                    3 => {
                        ui.label(
                            RichText::new(l.quality.map_or_else(|| "—".into(), |q| format!("{q}%")))
                                .color(TEXT),
                        );
                    }
                    4 => {
                        let account = l.account.as_deref().map_or_else(String::new, |a| truncate(a, 12));
                        ui.label(RichText::new(account).color(TEXT));
                    }
                    _ => {
                        let age = l
                            .indexed
                            .as_deref()
                            .and_then(|t| iso_age(t, now))
                            .map(time::format_age_es);
                        ui.label(RichText::new(age.unwrap_or_default()).color(TEXT));
                    }
                });
            }
        });
}

/// Objeto de un anuncio dibujado como en el juego.
pub(crate) fn listed_item(ui: &mut egui::Ui, it: &ListedItem, s: f32) {
    let name = (!it.name.is_empty()).then_some(it.name.as_str());
    header(ui, name, &it.base, frame_color(it.frame), s);
    if let Some(l) = it.ilvl {
        prop_line(ui, &format!("Item Level: {l}"), s);
    }
    for section in &it.sections {
        separator(ui, s);
        for l in section {
            match l.kind {
                LineKind::Property | LineKind::Requirement => prop_line(ui, &l.text, s),
                LineKind::Flag => {
                    ui.vertical_centered(|ui| ui.label(RichText::new(&l.text).color(CORRUPTED)));
                }
                k => {
                    let col = match k {
                        LineKind::Crafted => CRAFTED,
                        LineKind::Fractured => FRACTURED,
                        LineKind::Desecrated => DESECRATED,
                        _ => MAGIC,
                    };
                    mod_row(ui, l.tier.as_deref(), &l.text, col, None, s);
                }
            }
        }
    }
}

/// Segundos desde una fecha ISO `2026-12-28T19:55:34Z` (`None` si no se entiende).
fn iso_age(iso: &str, now: i64) -> Option<u64> {
    if iso.len() < 19 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| iso.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (hh, mm, ss) = (n(11..13)?, n(14..16)?, n(17..19)?);
    // Días desde 1970 (algoritmo civil de Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let t = days * 86_400 + hh * 3600 + mm * 60 + ss;
    u64::try_from(now - t).ok()
}

#[cfg(test)]
mod tests {
    use super::{fmt_box, group_by_slot, iso_age, parse_box};
    use ec_build::tooltip::TipLine;

    fn txt(t: &str) -> TipLine {
        TipLine::Text {
            size: 14,
            text: t.to_owned(),
            italic: false,
        }
    }

    #[test]
    fn compare_detail_groups_by_slot() {
        // Un anillo que encaja en los dos slots: dos cabeceras «… in Ring N will give you:».
        let lines = vec![
            txt("^7Equipping this item in Ring 2 will give you:\n(replacing ^xFFFF77Beast Knuckle^7)"),
            txt("^xDD0022-251.8 Average Damage (-6.4%)"),
            txt("^x33FF33+40 to maximum Life"),
            txt("^7Equipping this item in Ring 1 will give you:\n(replacing ^xFFFF77Gold Ring^7)"),
            txt("^x33FF33+12% to Fire Resistance"),
        ];
        let g = group_by_slot(&lines);
        assert_eq!(g.len(), 2, "un grupo por slot");
        assert_eq!(g[0].0, "Ring 2");
        assert_eq!(g[0].1.len(), 2, "sus dos cambios, sin cabecera ni «(replacing …)»");
        assert_eq!(g[1].0, "Ring 1");
        assert_eq!(g[1].1.len(), 1);
    }

    #[test]
    fn iso_dates() {
        let t = 1_798_487_734; // 2026-12-28T19:55:34Z
        assert_eq!(iso_age("2026-12-28T19:55:34Z", t), Some(0));
        assert_eq!(iso_age("2026-12-28T18:55:34Z", t), Some(3600));
        assert_eq!(iso_age("1970-01-01T00:00:00Z", 10), Some(10));
        assert_eq!(iso_age("basura", t), None);
    }

    #[test]
    fn min_max_boxes() {
        assert_eq!(parse_box(" 12,5 "), Some(12.5));
        assert_eq!(parse_box(""), None);
        assert_eq!(parse_box("abc"), None);
        assert_eq!(fmt_box(Some(70.0)), "70");
        assert_eq!(fmt_box(Some(8.1)), "8.1");
        assert_eq!(fmt_box(None), "");
    }
}
