//! Tooltips de objetos y gemas tal como los compone PoB2 (spec 009): líneas con sus códigos de color
//! (`^xRRGGBB`, `^0`–`^9`), tamaño y fuente, y separadores. La app los dibuja al estilo del juego.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::engine::{CALL_TIMEOUT, Engine, EngineError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TipLine {
    /// Texto con códigos de color; `size` en px de PoB2 (16–24); `italic` para la ambientación.
    Text {
        size: u8,
        text: String,
        italic: bool,
    },
    Sep,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tooltip {
    /// Rareza (`RARE`, `UNIQUE`…) o `GEM`.
    pub header: Option<String>,
    pub lines: Vec<TipLine>,
    /// Ruta del icono en las hojas de PoB2 (gemas).
    pub icon: Option<String>,
}

impl Tooltip {
    #[must_use]
    pub fn from_json(v: &Value) -> Option<Self> {
        let lines = v.get("lines")?.as_array()?;
        Some(Self {
            header: v.get("header").and_then(Value::as_str).map(str::to_owned),
            icon: v.get("icon").and_then(Value::as_str).map(str::to_owned),
            lines: lines
                .iter()
                .map(|l| {
                    if l.get("sep").is_some() {
                        TipLine::Sep
                    } else {
                        TipLine::Text {
                            size: l
                                .get("size")
                                .and_then(Value::as_u64)
                                .and_then(|n| u8::try_from(n).ok())
                                .unwrap_or(16),
                            text: l.get("text").and_then(Value::as_str).unwrap_or("").to_owned(),
                            italic: l
                                .get("font")
                                .and_then(Value::as_str)
                                .is_some_and(|f| f.contains("ITALIC")),
                        }
                    }
                })
                .collect(),
        })
    }

    /// Líneas del título: las de antes del primer separador.
    #[must_use]
    pub fn title_len(&self) -> usize {
        self.lines.iter().position(|l| *l == TipLine::Sep).unwrap_or(0)
    }
}

/// Colores de los códigos `^0`–`^9` de PoB2.
const DIGITS: [[u8; 3]; 10] = [
    [0, 0, 0],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
    [178, 178, 178],
    [102, 102, 102],
];

/// Trozos de texto con su color. `default` es el color hasta el primer código.
#[must_use]
pub fn spans(text: &str, default: [u8; 3]) -> Vec<([u8; 3], String)> {
    let mut out: Vec<([u8; 3], String)> = Vec::new();
    let mut color = default;
    let mut cur = String::new();
    let b: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '^' && i + 1 < b.len() {
            let next = b[i + 1];
            let code = if next == 'x' && i + 8 <= b.len() {
                let hex: String = b[i + 2..i + 8].iter().collect();
                u32::from_str_radix(&hex, 16).ok().map(|v| {
                    let [_, r, g, bl] = v.to_be_bytes();
                    ([r, g, bl], 8)
                })
            } else {
                next.to_digit(10).map(|d| (DIGITS[d as usize], 2))
            };
            if let Some((c, len)) = code {
                if !cur.is_empty() {
                    out.push((color, std::mem::take(&mut cur)));
                }
                color = c;
                i += len;
                continue;
            }
        }
        cur.push(b[i]);
        i += 1;
    }
    if !cur.is_empty() {
        out.push((color, cur));
    }
    out
}

/// Texto sin códigos de color.
#[must_use]
pub fn plain(text: &str) -> String {
    spans(text, [0, 0, 0]).into_iter().map(|s| s.1).collect()
}

/// Tooltips de lo equipado (por slot) o, con `items`, de esos textos de objeto (por su clave).
pub fn item_tooltips(
    e: &mut dyn Engine,
    items: Option<&BTreeMap<String, String>>,
) -> Result<HashMap<String, Tooltip>, EngineError> {
    let req = match items {
        Some(m) => json!({"op": "item_tooltips", "items": m}),
        None => json!({"op": "item_tooltips"}),
    };
    let v = e.request(&req, CALL_TIMEOUT)?;
    Ok(v.get("items").and_then(Value::as_object).map_or_default(|m| {
        m.iter()
            .filter_map(|(k, t)| Some((k.clone(), Tooltip::from_json(t)?)))
            .collect()
    }))
}

/// Lo que PoB2 dice que cambia al equipar el objeto (`Equipping this item in X will give you:` y una
/// línea por stat, en verde lo que se gana y en rojo lo que se pierde), para cada slot donde cabe.
pub fn compare_lines(e: &mut dyn Engine, item: &str) -> Result<Vec<TipLine>, EngineError> {
    let v = e.request(&json!({"op": "compare_tooltip", "item": item}), CALL_TIMEOUT)?;
    Ok(Tooltip::from_json(&v).map_or_default(|t| t.lines))
}

/// Clave de una gema en [`gem_tooltips`].
#[must_use]
pub fn gem_key(id: &str, level: u32) -> String {
    format!("{id}@{level}")
}

/// Tooltips de gemas `(id, nivel, calidad)`, por [`gem_key`].
pub fn gem_tooltips(
    e: &mut dyn Engine,
    gems: &[(String, u32, u32)],
) -> Result<HashMap<String, Tooltip>, EngineError> {
    if gems.is_empty() {
        return Ok(HashMap::new());
    }
    let list: Vec<Value> = gems
        .iter()
        .map(|(id, level, quality)| json!({"id": id, "level": level, "quality": quality}))
        .collect();
    let v = e.request(&json!({"op": "gem_tooltips", "gems": list}), CALL_TIMEOUT)?;
    Ok(v.get("gems").and_then(Value::as_object).map_or_default(|m| {
        m.iter()
            .filter_map(|(k, t)| {
                let mut tip = Tooltip::from_json(t).unwrap_or_default();
                tip.icon = t.get("icon").and_then(Value::as_str).map(str::to_owned);
                tip.header = Some("GEM".to_owned());
                (!tip.lines.is_empty() || tip.icon.is_some()).then(|| (k.clone(), tip))
            })
            .collect()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FakeEngine;

    #[test]
    fn color_codes() {
        let s = spans(
            "^x7F7F7FRequires ^x7F7F7FLevel ^710^x7F7F7F, ^717 ^x7F7F7FDex",
            [1, 1, 1],
        );
        assert_eq!(s[0], ([0x7f, 0x7f, 0x7f], "Requires ".to_owned()));
        assert_eq!(s[2], ([255, 255, 255], "10".to_owned()));
        assert_eq!(plain("^xAF6025Goldrim"), "Goldrim");
        assert_eq!(
            spans("sin código", [9, 9, 9]),
            [([9, 9, 9], "sin código".to_owned())]
        );
        // Un «^» que no es código se queda.
        assert_eq!(plain("2^x"), "2^x");
    }

    #[test]
    fn reads_engine_tooltips() {
        let mut e = FakeEngine::new();
        e.replies.insert(
            "item_tooltips".into(),
            json!({"ok": true, "items": {"Helmet": {"header": "UNIQUE", "lines": [
                {"size": 22, "text": "^xAF6025Goldrim", "font": "FONTIN SC"},
                {"sep": 10},
                {"size": 18, "text": "^x8888FF+43 to Evasion Rating", "font": "FONTIN SC"},
                {"size": 18, "text": "^xAF6025No metal slips", "font": "FONTIN SC ITALIC"}
            ]}}}),
        );
        let t = item_tooltips(&mut e, None).unwrap();
        let h = &t["Helmet"];
        assert_eq!(h.header.as_deref(), Some("UNIQUE"));
        assert_eq!(h.title_len(), 1);
        assert!(matches!(&h.lines[3], TipLine::Text { italic: true, .. }));
    }
}
