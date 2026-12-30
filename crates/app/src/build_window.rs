//! Build y mejoras en una ventana sobre el juego (spec 006 FR-016), con el estilo del alijo.
//! Se crea la primera vez y después solo se muestra u oculta.

use eframe::egui::{self, ViewportId};

use crate::build::BuildState;
use crate::build_view::{self, BuildCommand, BuildCtx};
use crate::pricecheck_panel::{Px, builder, keep_hidden, ornament, scale_style, window_frame};
use crate::state::GameState;

const ID: &str = "exile-build";
pub const TITLE: &str = "exileCompanion build";

#[derive(Default)]
pub struct BuildWindow {
    pub open: bool,
    pub had_focus: bool,
    win: Option<(Px, f32)>,
}

pub enum WindowAction {
    Close,
    Build(BuildCommand),
}

impl BuildWindow {
    #[allow(clippy::many_single_char_names)] // geometría: x, y, w, h, s como en el alijo
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        game: &GameState,
        st: &mut BuildState,
        units: crate::units::Units,
        epoch: f64,
    ) -> Vec<WindowAction> {
        let mut out = Vec::new();
        if !self.open {
            keep_hidden(ctx, ID, TITLE, self.win);
            return out;
        }
        let Some(g) = game.rect else {
            out.push(WindowAction::Close);
            return out;
        };
        #[allow(clippy::cast_precision_loss)]
        let (gx, gy, gw, gh) = (g.x as f32, g.y as f32, g.w as f32, g.h as f32);
        let s = (gh / 1440.0).clamp(0.6, 1.6);
        let w = (1250.0 * s).min(gw * 0.9);
        let h = (900.0 * s).min(gh * 0.9);
        let r = Px {
            x: gx + (gw - w) / 2.0,
            y: gy + (gh - h) / 2.0,
            w,
            h,
        };
        let ppp = if game.scale > 0.0 { game.scale } else { 1.0 };
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let mut cmds = Vec::new();
        let mut focused = false;
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of(ID),
            builder(TITLE, r, ppp, true),
            |ui, _| {
                focused |= ui.input(|i| i.viewport().focused.unwrap_or(false));
                scale_style(ui, s);
                egui::CentralPanel::default()
                    .frame(window_frame(s))
                    .show(ui, |ui| {
                        ornament(ui, s);
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            out.push(WindowAction::Close);
                        }
                        let c = BuildCtx {
                            units,
                            epoch,
                            compact: true,
                            budget: crate::build_view_items::BudgetView::default(),
                        };
                        build_view::ui(ui, st, &c, &mut cmds);
                    });
            },
        );
        self.win = Some((r, ppp));
        if focused {
            self.had_focus = true;
        }
        out.extend(cmds.into_iter().map(WindowAction::Build));
        out
    }
}
