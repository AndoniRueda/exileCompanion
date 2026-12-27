//! Spike R2 / riesgos 2–4 (research.md): ventana principal, overlay transparente con passthrough
//! y panel interactivo opcional. Sirve para medir RAM con glow frente a wgpu y para probar el
//! overlay sobre `PoE2`.
//!
//! - glow: `cargo run --release -p app --example spike_render`
//! - wgpu: `cargo run --release -p app --example spike_render --features wgpu`
#![windows_subsystem = "windows"]

use eframe::egui::{self, Color32, ViewportBuilder, ViewportCommand, ViewportId};

static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

struct Spike {
    overlay: bool,
    panel: bool,
    main_hidden: bool,
    frames: u64,
}

impl eframe::App for Spike {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Con la ventana principal oculta, eframe no llama a ui(); lo pedimos explícitamente
        // para que el overlay (viewport hijo) siga existiendo.
        if self.main_hidden {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frames += 1;
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.main_hidden {
            // X → ocultar en vez de cerrar (FR-021)
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.main_hidden = true;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Spike exileCompanion");
            ui.label(format!(
                "renderer: {}",
                if cfg!(feature = "wgpu") { "wgpu" } else { "glow" }
            ));
            ui.label(format!("frames pintados (root): {}", self.frames));
            ui.checkbox(&mut self.overlay, "Overlay (transparente, passthrough)");
            ui.checkbox(&mut self.panel, "Panel interactivo");
            if ui.button("Ocultar ventana (X hace lo mismo)").clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.main_hidden = true;
            }
            if ui.button("Salir").clicked() {
                std::process::exit(0);
            }
            ui.small("No afiliado ni respaldado por Grinding Gear Games");
        });

        if self.overlay {
            let monitor = ctx
                .input(|i| i.viewport().monitor_size)
                .unwrap_or(egui::vec2(1920.0, 1080.0));
            let flag = |f: &str| std::env::args().any(|a| a == f);
            // --start-hidden: overlay creado oculto y mostrado a los 2 s (como la app)
            let elapsed = START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32();
            let visible = if flag("--toggle") {
                !(1.0..2.5).contains(&elapsed)
            } else {
                !flag("--start-hidden") || elapsed > 2.0
            };
            if flag("--toggle") && elapsed < 3.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
            if !visible {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
            let mut b = ViewportBuilder::default()
                .with_title("exileCompanion overlay")
                .with_decorations(false)
                .with_transparent(true)
                .with_always_on_top()
                .with_taskbar(false)
                .with_mouse_passthrough(true)
                .with_position([0.0, 0.0])
                .with_inner_size(monitor)
                .with_visible(visible);
            if flag("--inactive") {
                b = b.with_active(false);
            }
            if flag("--noresize") {
                b = b.with_resizable(false);
            }
            ctx.show_viewport_immediate(ViewportId::from_hash_of("overlay"), b, |ui, _| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        egui::Frame::popup(ui.style())
                            .fill(Color32::from_black_alpha(180))
                            .show(ui, |ui| {
                                ui.colored_label(
                                    Color32::GOLD,
                                    "exileCompanion overlay — clics pasan al juego",
                                );
                                ui.small("No afiliado a GGG");
                            });
                    });
            });
        }

        if self.panel {
            let mut open = true;
            ctx.show_viewport_immediate(
                ViewportId::from_hash_of("panel"),
                ViewportBuilder::default()
                    .with_title("exileCompanion panel")
                    .with_decorations(false)
                    .with_always_on_top()
                    .with_taskbar(false)
                    .with_position([200.0, 200.0])
                    .with_inner_size([320.0, 140.0]),
                |ui, _| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("Panel interactivo: acepta clics. Esc lo cierra.");
                        if ui.button("Cerrar").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            open = false;
                        }
                    });
                },
            );
            self.panel = open;
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([380.0, 240.0])
            .with_title("exileCompanion spike"),
        #[cfg(feature = "wgpu")]
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "exileCompanion-spike",
        options,
        Box::new(|_| {
            Ok(Box::new(Spike {
                overlay: !std::env::args().any(|a| a == "--no-overlay"),
                panel: std::env::args().any(|a| a == "--panel"),
                main_hidden: false,
                frames: 0,
            }))
        }),
    )
}
