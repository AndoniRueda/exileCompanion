//! Atajos de teclado: gramática de chords, registro de acciones y validación de conflictos
//! (T025, contracts/config.md § Gramática, contracts/core-interfaces.md, research.md R3).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::events::ActionId;

/// Tecla principal de un chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// 'A'..='Z'
    Letter(char),
    /// 0..=9
    Digit(u8),
    /// 1..=24
    F(u8),
    Space,
    Tab,
    Backquote,
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Letter(c) => write!(f, "{c}"),
            Key::Digit(d) => write!(f, "{d}"),
            Key::F(n) => write!(f, "F{n}"),
            Key::Space => f.write_str("Space"),
            Key::Tab => f.write_str("Tab"),
            Key::Backquote => f.write_str("Backquote"),
        }
    }
}

impl Key {
    /// Interpreta el nombre de una tecla ("O", "7", "F5", "Space", "Backtick"…).
    #[must_use]
    pub fn from_name(s: &str) -> Option<Key> {
        let up = s.to_ascii_uppercase();
        let mut chars = up.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_uppercase() => return Some(Key::Letter(c)),
            (Some(c), None) if c.is_ascii_digit() => {
                return c.to_digit(10).and_then(|d| u8::try_from(d).ok()).map(Key::Digit);
            }
            _ => {}
        }
        match up.as_str() {
            "SPACE" => Some(Key::Space),
            "TAB" => Some(Key::Tab),
            "BACKQUOTE" | "BACKTICK" | "`" => Some(Key::Backquote),
            _ => up
                .strip_prefix('F')
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (1..=24).contains(n))
                .map(Key::F),
        }
    }
}

/// Combinación de teclas normalizada: `Ctrl+Alt+Shift+Key`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

impl Chord {
    #[must_use]
    pub const fn new(ctrl: bool, alt: bool, shift: bool, key: Key) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            key,
        }
    }

    #[must_use]
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        write!(f, "{}", self.key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChordError {
    Empty,
    UnknownPart(String),
    MissingKey,
    /// Una tecla sin modificador solo se admite en F13–F24 (no las usa el juego).
    NeedsModifier,
}

impl fmt::Display for ChordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChordError::Empty => f.write_str("atajo vacío"),
            ChordError::UnknownPart(p) => write!(f, "tecla desconocida: «{p}»"),
            ChordError::MissingKey => f.write_str("falta la tecla principal"),
            ChordError::NeedsModifier => f.write_str("hace falta al menos Ctrl, Alt o Shift (salvo F13–F24)"),
        }
    }
}

impl FromStr for Chord {
    type Err = ChordError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Err(ChordError::Empty);
        }
        let (mut ctrl, mut alt, mut shift, mut key) = (false, false, false, None);
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                _ => {
                    if key.is_some() {
                        return Err(ChordError::UnknownPart(part.to_owned()));
                    }
                    key = Some(Key::from_name(part).ok_or_else(|| ChordError::UnknownPart(part.to_owned()))?);
                }
            }
        }
        let chord = Chord {
            ctrl,
            alt,
            shift,
            key: key.ok_or(ChordError::MissingKey)?,
        };
        if !chord.has_modifier() && !matches!(chord.key, Key::F(13..=24)) {
            return Err(ChordError::NeedsModifier);
        }
        Ok(chord)
    }
}

/// Combinaciones reservadas por el juego o el sistema (research.md R3). Registrarlas globalmente
/// rompería funciones del juego (p. ej. Ctrl+C copia el texto del item).
pub const RESERVED: &[(Chord, &str)] = &[
    (
        Chord::new(true, false, false, Key::Letter('C')),
        "Ctrl+C (copiar item en el juego)",
    ),
    (Chord::new(true, false, false, Key::Letter('V')), "Ctrl+V (pegar)"),
    (
        Chord::new(true, true, false, Key::Letter('C')),
        "Ctrl+Alt+C (copia avanzada del item)",
    ),
    (
        Chord::new(false, true, false, Key::F(4)),
        "Alt+F4 (cerrar ventana)",
    ),
    (
        Chord::new(false, true, false, Key::Tab),
        "Alt+Tab (cambiar de ventana)",
    ),
];

#[must_use]
pub fn reserved_reason(chord: &Chord) -> Option<&'static str> {
    RESERVED.iter().find(|(c, _)| c == chord).map(|(_, why)| *why)
}

/// Acción que se puede asociar a un atajo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionSpec {
    pub id: ActionId,
    pub label_es: &'static str,
    pub default_chord: Option<&'static str>,
    /// Abre un panel interactivo (acepta clics/teclado mientras está abierto).
    pub opens_panel: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyConflict {
    Duplicate(ActionId),
    Reserved(&'static str),
}

impl fmt::Display for HotkeyConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HotkeyConflict::Duplicate(a) => write!(f, "ya está asignado a «{}»", a.0),
            HotkeyConflict::Reserved(why) => write!(f, "es una combinación reservada: {why}"),
        }
    }
}

/// Registro de acciones. Cada funcionalidad registra las suyas al arrancar.
#[derive(Debug, Default, Clone)]
pub struct ActionRegistry {
    specs: Vec<ActionSpec>,
}

impl ActionRegistry {
    pub fn register(&mut self, spec: ActionSpec) {
        if !self.specs.iter().any(|s| s.id == spec.id) {
            self.specs.push(spec);
        }
    }

    #[must_use]
    pub fn specs(&self) -> &[ActionSpec] {
        &self.specs
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ActionSpec> {
        self.specs.iter().find(|s| s.id.0 == id)
    }

    /// Valida asignar `chord` a `id` dadas las asignaciones actuales (`ActionId → chord`, "" = sin asignar).
    pub fn validate(
        &self,
        id: &str,
        chord: &Chord,
        assignments: &BTreeMap<String, String>,
    ) -> Result<(), HotkeyConflict> {
        if let Some(why) = reserved_reason(chord) {
            return Err(HotkeyConflict::Reserved(why));
        }
        for (other, text) in assignments {
            if other == id {
                continue;
            }
            if text.parse::<Chord>().is_ok_and(|c| c == *chord)
                && let Some(spec) = self.get(other)
            {
                return Err(HotkeyConflict::Duplicate(spec.id));
            }
        }
        Ok(())
    }

    /// Atajos efectivos: los del usuario si son válidos; si una acción no aparece en la configuración, su
    /// valor por defecto. Devuelve también los avisos de los atajos que no se pudieron interpretar.
    #[must_use]
    pub fn resolve(&self, assignments: &BTreeMap<String, String>) -> (Vec<(ActionId, Chord)>, Vec<String>) {
        let mut out = Vec::new();
        let mut warnings = Vec::new();
        for spec in &self.specs {
            let text = match assignments.get(spec.id.0) {
                Some(t) => t.as_str(),
                None => spec.default_chord.unwrap_or(""),
            };
            if text.trim().is_empty() {
                continue;
            }
            match text.parse::<Chord>() {
                Ok(c) => out.push((spec.id, c)),
                Err(e) => warnings.push(format!("atajo de «{}» inválido ({text}): {e}", spec.label_es)),
            }
        }
        (out, warnings)
    }
}
