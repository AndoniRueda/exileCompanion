//! `config.toml` (contracts/config.md, data-model.md § Configuración).
//!
//! Carga tolerante: un campo ausente o inválido toma su valor por defecto y genera un aviso;
//! nunca se aborta. Guardado atómico (fichero temporal + rename).

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::Serialize;

pub const SCHEMA: i64 = 1;
pub const REFRESH_MIN: u16 = 10;
pub const REFRESH_MAX: u16 = 240;
pub const REFRESH_DEFAULT: u16 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RefCurrency {
    #[default]
    Exalted,
    Divine,
    Chaos,
}

impl RefCurrency {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "exalted" => Some(Self::Exalted),
            "divine" => Some(Self::Divine),
            "chaos" => Some(Self::Chaos),
            _ => None,
        }
    }

    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Exalted => "Exalted Orb",
            Self::Divine => "Divine Orb",
            Self::Chaos => "Chaos Orb",
        }
    }
}

/// Combinación que el price check envía al juego para copiar el objeto (spec 003 FR-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum CopyChord {
    /// Copia avanzada: incluye tiers y rangos de los mods.
    #[default]
    #[serde(rename = "Ctrl+Alt+C")]
    Advanced,
    #[serde(rename = "Ctrl+C")]
    Plain,
}

impl CopyChord {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.replace(' ', "").to_ascii_lowercase().as_str() {
            "ctrl+alt+c" => Some(Self::Advanced),
            "ctrl+c" => Some(Self::Plain),
            _ => None,
        }
    }

    #[must_use]
    pub fn chord(self) -> crate::hotkeys::Chord {
        use crate::hotkeys::{Chord, Key};
        Chord::new(true, self == Self::Advanced, false, Key::Letter('C'))
    }

    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Advanced => "Ctrl+Alt+C (avanzada: con tiers y rangos)",
            Self::Plain => "Ctrl+C (normal)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct PriceCheckConfig {
    pub copy_chord: CopyChord,
}

/// Posición de un panel del overlay, relativa (0–1) a la ventana del juego.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PanelPos {
    pub x: f32,
    pub y: f32,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct OverlayConfig {
    pub panels: BTreeMap<String, PanelPos>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Config {
    pub schema: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub league: Option<String>,
    /// Cuenta del trade (`Nombre#1234`) para leer tus pestañas públicas (spec 004).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub reference_currency: RefCurrency,
    pub refresh_minutes: u16,
    pub autostart: bool,
    /// `ActionId → chord` ("" = sin asignar). La validación de chords vive en `hotkeys` (T025).
    pub hotkeys: BTreeMap<String, String>,
    pub overlay: OverlayConfig,
    pub price_check: PriceCheckConfig,
}

impl Default for Config {
    fn default() -> Self {
        let hotkeys = [
            ("overlay.toggle", "Alt+Shift+O"),
            ("window.show", "Alt+Shift+W"),
            ("overlay.demo_panel", "Alt+Shift+P"),
            ("pricecheck.run", "Alt+D"),
            ("stash.toggle", "Alt+Shift+S"),
        ]
        .into_iter()
        .map(|(a, c)| (a.to_owned(), c.to_owned()))
        .collect();
        let mut panels = BTreeMap::new();
        panels.insert(
            "status".to_owned(),
            PanelPos {
                x: 0.01,
                y: 0.02,
                visible: true,
            },
        );
        Self {
            schema: SCHEMA,
            league: None,
            account: None,
            reference_currency: RefCurrency::Exalted,
            refresh_minutes: REFRESH_DEFAULT,
            autostart: false,
            hotkeys,
            overlay: OverlayConfig { panels },
            price_check: PriceCheckConfig::default(),
        }
    }
}

impl Config {
    /// Carga desde `path`. Si no existe, devuelve los valores por defecto sin avisos.
    #[must_use]
    pub fn load(path: &Path) -> (Self, Vec<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Self::default(), Vec::new()),
            Err(e) => (
                Self::default(),
                vec![format!("no se pudo leer la configuración: {e}")],
            ),
        }
    }

    /// Interpreta el texto TOML de forma tolerante.
    #[must_use]
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut cfg = Self::default();
        let mut warn = Vec::new();
        let table: toml::Table = match text.parse() {
            Ok(t) => t,
            Err(e) => {
                warn.push(format!(
                    "config.toml no es TOML válido, se usan valores por defecto: {e}"
                ));
                return (cfg, warn);
            }
        };

        match table.get("league") {
            None => {}
            Some(toml::Value::String(s)) if !s.trim().is_empty() => cfg.league = Some(s.trim().to_owned()),
            Some(_) => warn.push("`league` inválida: se usará la liga vigente".to_owned()),
        }
        match table.get("account") {
            None => {}
            Some(toml::Value::String(s)) if valid_account(s.trim()) => {
                cfg.account = Some(s.trim().to_owned());
            }
            Some(_) => warn.push("`account` debe tener el formato Nombre#1234: se ignora".to_owned()),
        }
        if let Some(v) = table.get("reference_currency") {
            match v.as_str().and_then(RefCurrency::parse) {
                Some(c) => cfg.reference_currency = c,
                None => warn.push("`reference_currency` inválida: se usa exalted".to_owned()),
            }
        }
        if let Some(v) = table.get("refresh_minutes") {
            match v.as_integer().and_then(|n| u16::try_from(n).ok()) {
                Some(n) if (REFRESH_MIN..=REFRESH_MAX).contains(&n) => cfg.refresh_minutes = n,
                _ => warn.push(format!(
                    "`refresh_minutes` debe estar entre {REFRESH_MIN} y {REFRESH_MAX}: se usa {REFRESH_DEFAULT}"
                )),
            }
        }
        if let Some(v) = table.get("autostart") {
            match v.as_bool() {
                Some(b) => cfg.autostart = b,
                None => warn.push("`autostart` debe ser true/false: se usa false".to_owned()),
            }
        }
        if let Some(v) = table.get("hotkeys") {
            match v.as_table() {
                Some(t) => {
                    for (action, chord) in t {
                        match chord.as_str() {
                            Some(c) => {
                                cfg.hotkeys.insert(action.clone(), c.trim().to_owned());
                            }
                            None => warn.push(format!("atajo de `{action}` inválido: se ignora")),
                        }
                    }
                }
                None => warn.push("`hotkeys` debe ser una tabla: se usan los atajos por defecto".to_owned()),
            }
        }
        if let Some(panels) = table
            .get("overlay")
            .and_then(|o| o.get("panels"))
            .and_then(toml::Value::as_table)
        {
            for (id, v) in panels {
                match parse_panel(v) {
                    Some(p) => {
                        cfg.overlay.panels.insert(id.clone(), p);
                    }
                    None => warn.push(format!(
                        "posición del panel `{id}` inválida: se usa la por defecto"
                    )),
                }
            }
        }
        if let Some(v) = table.get("price_check").and_then(|p| p.get("copy_chord")) {
            match v.as_str().and_then(CopyChord::parse) {
                Some(c) => cfg.price_check.copy_chord = c,
                None => warn.push(
                    "`price_check.copy_chord` debe ser \"Ctrl+Alt+C\" o \"Ctrl+C\": se usa Ctrl+Alt+C"
                        .to_owned(),
                ),
            }
        }
        (cfg, warn)
    }

    /// Guarda de forma atómica: escribe `config.toml.tmp` y lo renombra sobre `config.toml`.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }
}

/// Cuenta del trade: `Nombre#1234` (nombre sin espacios ni `#`, y 4 dígitos).
#[must_use]
pub fn valid_account(s: &str) -> bool {
    let Some((name, tag)) = s.split_once('#') else {
        return false;
    };
    !name.is_empty()
        && name.len() <= 40
        && !name.contains(char::is_whitespace)
        && tag.len() == 4
        && tag.bytes().all(|b| b.is_ascii_digit())
}

fn parse_panel(v: &toml::Value) -> Option<PanelPos> {
    let num = |k: &str| -> Option<f32> {
        let n = v.get(k)?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let f = n
            .as_float()
            .map(|f| f as f32)
            .or_else(|| n.as_integer().map(|i| i as f32))?;
        (0.0..=1.0).contains(&f).then_some(f)
    };
    Some(PanelPos {
        x: num("x")?,
        y: num("y")?,
        visible: v.get("visible").and_then(toml::Value::as_bool).unwrap_or(true),
    })
}
