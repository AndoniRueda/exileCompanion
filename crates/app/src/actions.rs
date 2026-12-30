//! Acciones de la fase 0 y su registro (contracts/core-interfaces.md § registro de acciones).

use ec_core::events::ActionId;
use ec_core::hotkeys::{ActionRegistry, ActionSpec};

pub const OVERLAY_TOGGLE: ActionId = ActionId("overlay.toggle");
pub const WINDOW_SHOW: ActionId = ActionId("window.show");
pub const DEMO_PANEL: ActionId = ActionId("overlay.demo_panel");
/// Price check del objeto bajo el cursor (spec 003).
pub const PRICE_CHECK: ActionId = ActionId("pricecheck.run");
/// Comparar el objeto bajo el cursor con lo que llevas en la build (spec 008 US4).
pub const BUILD_COMPARE: ActionId = ActionId("pricecheck.compare");
/// Esc mientras el panel del price check está abierto (atajo temporal, sin configuración).
pub const PRICE_CHECK_CLOSE: ActionId = ActionId("pricecheck.close");
/// Ventana del alijo sobre el juego (spec 004 FR-003a).
pub const STASH_TOGGLE: ActionId = ActionId("stash.toggle");
/// Esc con la ventana del alijo abierta (atajo temporal, sin configuración).
pub const STASH_CLOSE: ActionId = ActionId("stash.close");
/// Precios de las recompensas de Ritual y Expedition (spec 005).
pub const MECH_SCAN: ActionId = ActionId("mechanics.scan");
/// Esc con las etiquetas de recompensas a la vista (atajo temporal, sin configuración).
pub const MECH_CLOSE: ActionId = ActionId("mechanics.close");
/// Build y mejoras sobre el juego (spec 006 FR-016).
pub const BUILD_TOGGLE: ActionId = ActionId("build.toggle");
/// Esc con el overlay de build abierto (atajo temporal, sin configuración).
pub const BUILD_CLOSE: ActionId = ActionId("build.close");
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
    r.register(ActionSpec {
        id: PRICE_CHECK,
        label_es: "Price check del objeto bajo el cursor",
        default_chord: Some("Alt+D"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: BUILD_COMPARE,
        label_es: "Comparar el objeto con tu build",
        default_chord: Some("Alt+C"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: MECH_SCAN,
        label_es: "Precios de recompensas (Ritual, Expedition)",
        default_chord: Some("Alt+Shift+R"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: STASH_TOGGLE,
        label_es: "Alijo sobre el juego",
        default_chord: Some("Alt+Shift+S"),
        opens_panel: true,
    });
    r.register(ActionSpec {
        id: BUILD_TOGGLE,
        label_es: "Build y mejoras sobre el juego",
        default_chord: Some("Alt+Shift+B"),
        opens_panel: true,
    });
    r
}
