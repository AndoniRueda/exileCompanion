//! Acciones de la fase 0 y su registro (contracts/core-interfaces.md § registro de acciones).

use ec_core::events::ActionId;
use ec_core::hotkeys::{ActionRegistry, ActionSpec};

pub const OVERLAY_TOGGLE: ActionId = ActionId("overlay.toggle");
pub const WINDOW_SHOW: ActionId = ActionId("window.show");
pub const DEMO_PANEL: ActionId = ActionId("overlay.demo_panel");
/// Solo desde el menú del icono junto al reloj; no admite atajo.
pub const QUIT: ActionId = ActionId("app.quit");

pub fn registry() -> ActionRegistry {
    let mut r = ActionRegistry::default();
    r.register(ActionSpec {
        id: OVERLAY_TOGGLE,
        label_es: "Mostrar/ocultar overlay",
        default_chord: Some("Alt+Shift+O"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: WINDOW_SHOW,
        label_es: "Abrir la ventana principal",
        default_chord: Some("Alt+Shift+W"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: DEMO_PANEL,
        label_es: "Panel interactivo de prueba",
        default_chord: Some("Alt+Shift+P"),
        opens_panel: true,
    });
    r
}
