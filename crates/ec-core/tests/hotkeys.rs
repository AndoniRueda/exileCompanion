use std::collections::BTreeMap;

use ec_core::events::ActionId;
use ec_core::hotkeys::{ActionRegistry, ActionSpec, Chord, ChordError, HotkeyConflict, Key};

fn registry() -> ActionRegistry {
    let mut r = ActionRegistry::default();
    r.register(ActionSpec {
        id: ActionId("overlay.toggle"),
        label_es: "Mostrar/ocultar overlay",
        default_chord: Some("Alt+Shift+O"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: ActionId("window.show"),
        label_es: "Abrir ventana",
        default_chord: Some("Alt+Shift+W"),
        opens_panel: false,
    });
    r.register(ActionSpec {
        id: ActionId("overlay.demo_panel"),
        label_es: "Panel de prueba",
        default_chord: None,
        opens_panel: true,
    });
    r
}

#[test]
fn parse_and_normalize() {
    let c: Chord = "shift + alt + o".parse().unwrap();
    assert_eq!(c, Chord::new(false, true, true, Key::Letter('O')));
    assert_eq!(c.to_string(), "Alt+Shift+O");
    assert_eq!(
        "Ctrl+Shift+F5".parse::<Chord>().unwrap().to_string(),
        "Ctrl+Shift+F5"
    );
    assert_eq!("alt+7".parse::<Chord>().unwrap().key, Key::Digit(7));
    assert_eq!("F13".parse::<Chord>().unwrap().to_string(), "F13");
}

#[test]
fn parse_errors() {
    assert_eq!("".parse::<Chord>(), Err(ChordError::Empty));
    assert_eq!("O".parse::<Chord>(), Err(ChordError::NeedsModifier));
    assert_eq!("F5".parse::<Chord>(), Err(ChordError::NeedsModifier));
    assert_eq!("Alt+Shift".parse::<Chord>(), Err(ChordError::MissingKey));
    assert!(matches!(
        "Alt+Banana".parse::<Chord>(),
        Err(ChordError::UnknownPart(_))
    ));
    assert!(matches!(
        "Alt+O+P".parse::<Chord>(),
        Err(ChordError::UnknownPart(_))
    ));
    assert!(matches!(
        "Alt+F25".parse::<Chord>(),
        Err(ChordError::UnknownPart(_))
    ));
}

#[test]
fn reserved_and_duplicates() {
    let r = registry();
    let mut a = BTreeMap::new();
    a.insert("overlay.toggle".to_owned(), "Alt+Shift+O".to_owned());
    a.insert("window.show".to_owned(), String::new());
    let ctrl_c: Chord = "Ctrl+C".parse().unwrap();
    assert!(matches!(
        r.validate("window.show", &ctrl_c, &a),
        Err(HotkeyConflict::Reserved(_))
    ));
    let dup: Chord = "Alt+Shift+O".parse().unwrap();
    assert_eq!(
        r.validate("window.show", &dup, &a),
        Err(HotkeyConflict::Duplicate(ActionId("overlay.toggle")))
    );
    // reasignar a la misma acción no es conflicto
    assert_eq!(r.validate("overlay.toggle", &dup, &a), Ok(()));
    assert_eq!(
        r.validate("window.show", &"Alt+Shift+W".parse().unwrap(), &a),
        Ok(())
    );
}

#[test]
fn resolve_uses_defaults_and_reports_invalid() {
    let r = registry();
    let mut a = BTreeMap::new();
    a.insert("window.show".to_owned(), String::new()); // sin asignar a propósito
    a.insert("overlay.demo_panel".to_owned(), "Alt+Nada".to_owned());
    let (binds, warn) = r.resolve(&a);
    assert_eq!(
        binds,
        vec![(ActionId("overlay.toggle"), "Alt+Shift+O".parse().unwrap())]
    );
    assert_eq!(warn.len(), 1);
}
