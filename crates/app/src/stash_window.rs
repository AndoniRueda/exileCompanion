//! Alijo en una ventana sobre el juego (spec 004 FR-003a), con el estilo del panel del price check.
//! Se crea la primera vez y después solo se muestra u oculta (crear ventanas cuesta memoria).

use eframe::egui::{self, ViewportId};

use crate::pricecheck_panel::{Px, builder, keep_hidden, ornament, scale_style, window_frame};
use crate::stash::StashState;
use crate::stash_view::{self, StashCommand, StashCtx};
use crate::state::GameState;

const ID: &str = "exile-stash";
const TITLE: &str = "exileCompanion alijo";

#[derive(Default)]
pub struct StashWindow {
    pub open: bool,
    /// El usuario hizo clic en ella: al cerrar se devuelve el foco al juego.
    pub had_focus: bool,
    win: Option<(Px, f32)>,
}

pub enum WindowAction {
    Close,
    Stash(StashCommand),
}

pub struct Args<'a> {
    pub account: Option<&'a str>,
    pub league: Option<&'a str>,
    pub units: crate::units::Units,
    pub epoch: f64,
}

impl StashWindow {
    #[allow(clippy::many_single_char_names)] // geometría: x, y, w, h, s como en el panel del price check
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        game: &GameState,
        st: &mut StashState,
        icons: &mut crate::icons::IconTextures,
        a: &Args<'_>,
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
        let w = (1200.0 * s).min(gw * 0.9);
        let h = (900.0 * s).min(gh * 0.9);
        let r = Px {
            x: gx + (gw - w) / 2.0,
            y: gy + (gh - h) / 2.0,
            w,
            h,
        };
        let ppp = if game.scale > 0.0 { game.scale } else { 1.0 };
        let now = ctx.input(|i| i.time);
        // Con la ventana principal oculta, eframe solo pinta si se le pide (como el panel del price check).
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
                        let mut c = StashCtx {
                            icons: &mut *icons,
                            now,
                            epoch: a.epoch,
                            units: a.units,
                            account: a.account,
                            league: a.league,
                            s,
                        };
                        stash_view::ui(ui, st, &mut c, &mut cmds);
                    });
            },
        );
        self.win = Some((r, ppp));
        if focused {
            self.had_focus = true;
        }
        out.extend(cmds.into_iter().map(WindowAction::Stash));
        out
    }
}
