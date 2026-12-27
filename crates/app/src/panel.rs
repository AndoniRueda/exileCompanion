//! Panel interactivo de prueba (T028, FR-003a, research.md R1).
//!
//! Ventana propia, sin passthrough, que se crea **visible** al abrirse con su atajo (una ventana
//! transparente creada oculta no se compone sobre `PoE2`) y se destruye al cerrarse. Al abrirse pide el
//! foco: Windows lo permite porque la pulsación del atajo cuenta como la última entrada del usuario.
//! Esc o el mismo atajo la cierran y devuelven el foco al juego.

use eframe::egui::{self, ViewportBuilder, ViewportCommand, ViewportId};

use crate::state::GameState;

const SIZE: egui::Vec2 = egui::vec2(380.0, 170.0);

#[derive(Default)]
pub struct Panel {
    open: bool,
    just_opened: bool,
}

/// Resultado de un frame del panel.
#[derive(Debug, PartialEq, Eq)]
pub enum PanelOutcome {
    Nothing,
    /// El usuario lo cerró (Esc o botón): hay que devolver el foco al juego.
    ClosedByUser,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        if !self.open {
            self.open = true;
            self.just_opened = true;
            tracing::info!("panel interactivo abierto");
        }
    }

    /// Cierra sin devolver el foco (p. ej. el usuario cambió a otra aplicación).
    pub fn close(&mut self) {
        if self.open {
            self.open = false;
            tracing::info!("panel interactivo cerrado");
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, game: &GameState) -> PanelOutcome {
        if !self.open {
            return PanelOutcome::Nothing;
        }
        let Some(rect) = game.rect else {
            self.close();
            return PanelOutcome::Nothing;
        };
        let s = if game.scale > 0.0 { game.scale } else { 1.0 };
        #[allow(clippy::cast_precision_loss)]
        let center = egui::pos2(
            (rect.x as f32 + rect.w as f32 / 2.0) / s,
            (rect.y as f32 + rect.h as f32 / 3.0) / s,
        );
        let id = ViewportId::from_hash_of("exile-panel");
        let mut close = false;
        ctx.show_viewport_immediate(
            id,
            ViewportBuilder::default()
                .with_title("exileCompanion panel")
                .with_decorations(false)
                .with_always_on_top()
                .with_taskbar(false)
                .with_resizable(false)
                .with_position(center - SIZE / 2.0)
                .with_inner_size(SIZE),
            |ui, _| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.heading("Panel de prueba");
                    ui.label(
                        "Este panel acepta clics y teclado. El overlay no se oculta mientras está abierto.",
                    );
                    ui.weak("Esc o el mismo atajo lo cierran y devuelven el foco al juego.");
                    ui.add_space(6.0);
                    let mut n =
                        ui.data_mut(|d| *d.get_temp_mut_or_default::<u32>(egui::Id::unique("demo-clicks")));
                    ui.horizontal(|ui| {
                        if ui.button("Haz clic aquí").clicked() {
                            n += 1;
                        }
                        ui.label(format!("clics: {n}"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Cerrar").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique("demo-clicks"), n));
                    if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                        close = true;
                    }
                });
            },
        );
        if std::mem::take(&mut self.just_opened) {
            ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        }
        if close {
            self.close();
            PanelOutcome::ClosedByUser
        } else {
            PanelOutcome::Nothing
        }
    }
}
