//! Etiquetas de precio sobre las recompensas de Ritual y Expedition (spec 005 FR-004): una ventana
//! transparente del tamaño del juego que deja pasar el ratón, creada una vez y después solo oculta.

use eframe::egui::{self, Align2, Color32, FontId, Stroke, ViewportBuilder, ViewportId};

use crate::mechanics::{LabelKind, Scan};
use crate::pricecheck_panel::{GOLD, MUTED};
use crate::state::GameState;
use crate::units::Units;

const ID: &str = "exile-mechanics";
const TITLE: &str = "exileCompanion recompensas";

#[derive(Default)]
pub struct MechanicsOverlay {
    pub scan: Option<Scan>,
    /// Mensaje breve (progreso o «no hay ventana de recompensas») y hasta cuándo (reloj de egui).
    pub message: Option<(String, f64)>,
    created: bool,
}

impl MechanicsOverlay {
    pub fn is_open(&self) -> bool {
        self.scan.is_some() || self.message.is_some()
    }

    pub fn close(&mut self) {
        self.scan = None;
        self.message = None;
    }

    fn builder(game: &GameState, visible: bool) -> Option<ViewportBuilder> {
        let r = game.rect?;
        let ppp = if game.scale > 0.0 { game.scale } else { 1.0 };
        #[allow(clippy::cast_precision_loss)]
        Some(
            ViewportBuilder::default()
                .with_title(TITLE)
                .with_visible(visible)
                .with_decorations(false)
                .with_always_on_top()
                .with_taskbar(false)
                .with_resizable(false)
                .with_active(false)
                .with_transparent(true)
                .with_mouse_passthrough(true)
                .with_position(egui::pos2(r.x as f32 / ppp, r.y as f32 / ppp))
                .with_inner_size(egui::vec2(r.w as f32 / ppp, r.h as f32 / ppp)),
        )
    }

    pub fn show(&mut self, ctx: &egui::Context, game: &GameState, units: Units) {
        let now = ctx.input(|i| i.time);
        if self.message.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.message = None;
        }
        let open = self.is_open();
        if !open {
            if self.created
                && let Some(b) = Self::builder(game, false)
            {
                ctx.show_viewport_immediate(ViewportId::from_hash_of(ID), b, |_, _| {});
            }
            return;
        }
        let Some(b) = Self::builder(game, true) else {
            self.close();
            return;
        };
        self.created = true;
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let ppp = if game.scale > 0.0 { game.scale } else { 1.0 };
        let s = game.rect.map_or(1.0, |r| {
            #[allow(clippy::cast_precision_loss)]
            let h = r.h as f32;
            (h / 1440.0).clamp(0.6, 1.6)
        });
        let scan = self.scan.as_ref();
        let message = self.message.as_ref().map(|m| m.0.clone());
        ctx.show_viewport_immediate(ViewportId::from_hash_of(ID), b, |ui, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let p = ui.painter();
                    let font = FontId::new(15.0 * s, crate::fonts::family());
                    if let Some(scan) = scan {
                        for (i, l) in scan.labels.iter().enumerate() {
                            #[allow(clippy::cast_precision_loss)]
                            let cell = egui::Rect::from_min_size(
                                egui::pos2(l.rect.x as f32 / ppp, l.rect.y as f32 / ppp),
                                egui::vec2(l.rect.w as f32 / ppp, l.rect.h as f32 / ppp),
                            );
                            let best = scan.best == Some(i);
                            let (text, color) = match l.kind {
                                LabelKind::Priced => {
                                    let total = l.value_ex.unwrap_or(0.0) * f64::from(l.qty.max(1));
                                    let mut t = units.text(total);
                                    if let Some(trib) = l.tribute.filter(|t| *t > 0) {
                                        t.push_str(" · ");
                                        t.push_str(&units.text(total / f64::from(trib) * 1000.0));
                                        t.push_str(" /1k Tribute");
                                    }
                                    (t, if best { GOLD } else { Color32::WHITE })
                                }
                                LabelKind::NoPrice => ("sin precio".to_owned(), MUTED),
                                LabelKind::PriceCheck => ("price check".to_owned(), MUTED),
                            };
                            let galley = p.layout_no_wrap(text, font.clone(), color);
                            let size = galley.size() + egui::vec2(10.0 * s, 4.0 * s);
                            let at =
                                egui::pos2(cell.center().x - size.x / 2.0, cell.bottom() - size.y - 2.0 * s);
                            let bg = egui::Rect::from_min_size(at, size);
                            p.rect_filled(bg, 3.0, Color32::from_black_alpha(215));
                            if best {
                                p.rect_stroke(
                                    cell,
                                    3.0,
                                    Stroke::new(2.0 * s, GOLD),
                                    egui::StrokeKind::Inside,
                                );
                                p.rect_stroke(bg, 3.0, Stroke::new(1.5 * s, GOLD), egui::StrokeKind::Inside);
                            }
                            p.galley(at + egui::vec2(5.0 * s, 2.0 * s), galley, color);
                        }
                    }
                    if let Some(m) = &message {
                        let r = ui.max_rect();
                        let at = egui::pos2(r.center().x, r.top() + 90.0 * s);
                        let galley = p.layout_no_wrap(m.clone(), font.clone(), Color32::WHITE);
                        let bg =
                            egui::Rect::from_center_size(at, galley.size() + egui::vec2(20.0 * s, 10.0 * s));
                        p.rect_filled(bg, 4.0, Color32::from_black_alpha(220));
                        p.rect_stroke(bg, 4.0, Stroke::new(1.0, GOLD), egui::StrokeKind::Inside);
                        p.text(at, Align2::CENTER_CENTER, m, font, Color32::WHITE);
                    }
                });
        });
    }
}
