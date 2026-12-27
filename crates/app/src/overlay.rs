//! Overlay transparente sobre `PoE2` (T020, FR-003/FR-004, research.md R1).
//!
//! Viewport inmediato sin bordes, transparente, siempre encima, fuera de la barra de tareas y con
//! `mouse_passthrough`: los clics pasan al juego.
//!
//! Ciclo de vida: se crea la primera vez que debe verse (**ya visible**: una ventana transparente creada
//! oculta y mostrada después no llega a componerse sobre `PoE2` en ventana sin bordes, verificado con el
//! spike), después solo se oculta/muestra, y se destruye cuando el juego se cierra.

use eframe::egui::{self, Align2, Color32, RichText, ViewportBuilder, ViewportId};

use ec_core::DISCLAIMER_SHORT;
use ec_core::config::PanelPos;

use crate::state::GameState;

/// Ancla del panel según su posición, para que en los bordes derecho/inferior no se salga de la pantalla.
pub fn pivot_for(p: PanelPos) -> Align2 {
    let pick = |v: f32| {
        if v < 0.34 {
            0
        } else if v > 0.66 {
            2
        } else {
            1
        }
    };
    let h = [egui::Align::Min, egui::Align::Center, egui::Align::Max][pick(p.x)];
    let v = [egui::Align::Min, egui::Align::Center, egui::Align::Max][pick(p.y)];
    Align2([h, v])
}

pub struct StatusInfo<'a> {
    pub league: &'a str,
    pub prices: String,
}

/// Muestra/actualiza el overlay. `created` recuerda si la ventana ya existe; devuelve si se ha dibujado.
pub fn show(
    ctx: &egui::Context,
    game: &GameState,
    visible: bool,
    created: &mut bool,
    status_panel: Option<PanelPos>,
    info: &StatusInfo<'_>,
) {
    let Some(rect) = game.rect.filter(|_| game.running()) else {
        *created = false; // sin llamar a show_viewport_immediate, egui destruye la ventana
        return;
    };
    if !*created && !visible {
        return; // aún no existe y no hace falta: no la creamos oculta
    }
    *created = true;
    // Píxeles físicos del juego → puntos lógicos del monitor donde está.
    let s = if game.scale > 0.0 { game.scale } else { 1.0 };
    #[allow(clippy::cast_precision_loss)]
    let (pos, size) = (
        egui::pos2(rect.x as f32 / s, rect.y as f32 / s),
        egui::vec2(rect.w as f32 / s, rect.h as f32 / s),
    );

    ctx.show_viewport_immediate(
        ViewportId::from_hash_of("exile-overlay"),
        ViewportBuilder::default()
            .with_title("exileCompanion overlay")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_mouse_passthrough(true)
            .with_active(false)
            .with_visible(visible)
            .with_position(pos)
            .with_inner_size(size),
        |ui, class| {
            let _ = class;
            let Some(panel) = status_panel.filter(|p| p.visible) else {
                return;
            };
            let at = egui::pos2(panel.x * size.x, panel.y * size.y);
            egui::Area::new(egui::Id::unique("overlay-status"))
                .fixed_pos(at)
                .pivot(pivot_for(panel))
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style())
                        .fill(Color32::from_black_alpha(170))
                        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(120, 95, 45)))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(info.league)
                                    .color(Color32::from_rgb(214, 170, 80))
                                    .strong(),
                            );
                            ui.label(RichText::new(&info.prices).small().color(Color32::LIGHT_GRAY));
                            ui.label(RichText::new(DISCLAIMER_SHORT).small().color(Color32::GRAY));
                        });
                });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_keeps_panel_on_screen() {
        let p = |x, y| PanelPos { x, y, visible: true };
        assert_eq!(pivot_for(p(0.01, 0.02)), Align2::LEFT_TOP);
        assert_eq!(pivot_for(p(0.99, 0.98)), Align2::RIGHT_BOTTOM);
        assert_eq!(pivot_for(p(0.5, 0.02)), Align2::CENTER_TOP);
        assert_eq!(pivot_for(p(0.01, 0.98)), Align2::LEFT_BOTTOM);
    }
}
