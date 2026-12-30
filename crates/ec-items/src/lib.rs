//! Interpretación del texto que copia `PoE2` con Ctrl+C / Ctrl+Alt+C (spec 003 FR-004, contracts/items.md).
//!
//! Parte de la lógica (secciones, limpieza de la copia avanzada, líneas de metadatos) está portada de
//! Path of Assistant v1.11.1 (MIT, `backend/app/item_parser.py`); ver `third_party/path_of_assistant/`.
//! Sin red ni E/S; nunca entra en pánico con texto arbitrario.

const SECTION_SEP: &str = "--------";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Currency,
    Gem,
    Other,
}

impl Rarity {
    fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "normal" => Self::Normal,
            "magic" => Self::Magic,
            "rare" => Self::Rare,
            "unique" => Self::Unique,
            "currency" => Self::Currency,
            "gem" => Self::Gem,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Implicit,
    Explicit,
    Rune,
    Enchant,
    Crafted,
    Fractured,
    Desecrated,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mod {
    /// Línea sin rangos de la copia avanzada ni sufijo `(implicit)`/`(rune)`…
    pub text: String,
    pub kind: ModKind,
    /// Números del mod en orden («Adds 9 to 17 Cold Damage» → [9, 17]).
    pub values: Vec<f64>,
    /// Rangos de tirada (solo copia avanzada), uno por valor con rango.
    pub ranges: Vec<(f64, f64)>,
    /// `P3` / `S6` desde la cabecera de la copia avanzada.
    pub tier: Option<String>,
    /// Clave para buscar el stat: números → `#`.
    pub template: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub class: String,
    pub rarity: Rarity,
    /// Nombre propio (raros y únicos).
    pub name: Option<String>,
    /// Base, o el nombre del objeto si no tiene nombre propio.
    pub base: String,
    pub item_level: Option<u32>,
    /// (cantidad, máximo) del montón.
    pub stack: Option<(u32, u32)>,
    pub quality: Option<i32>,
    pub corrupted: bool,
    pub unidentified: bool,
    pub mods: Vec<Mod>,
    /// Era una copia avanzada (Ctrl+Alt+C).
    pub advanced: bool,
    /// Secciones tal como las muestra el juego (sin la cabecera), para dibujar el objeto.
    pub display: Vec<Vec<Line>>,
    /// Texto copiado tal cual (PoB2 lo lee directamente: comparación con la build, spec 008).
    pub raw: String,
}

/// Línea del objeto para dibujarlo como en el juego.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// Propiedad o requisito («Quality: +20% (augmented)», «Item Level: 43»).
    Prop(String),
    /// Mod: índice en `Item::mods`.
    Mod(usize),
    /// Marca (`Corrupted`, `Unidentified`…).
    Flag(String),
    /// Texto descriptivo o de ambientación.
    Text(String),
}

/// Quita el marcado `[a|b]` de los textos del trade (deja `b`).
#[must_use]
pub fn strip_markup(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        clean.push_str(&rest[..open]);
        if let Some(close) = rest[open..].find(']') {
            let inner = &rest[open + 1..open + close];
            clean.push_str(inner.rsplit('|').next().unwrap_or(inner));
            rest = &rest[open + close + 1..];
        } else {
            clean.push_str(&rest[open..]);
            rest = "";
        }
    }
    clean.push_str(rest);
    clean
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    NotAnItem,
}

/// ¿Parece un objeto copiado del juego?
#[must_use]
pub fn is_item_text(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("Item Class:") && t.contains(SECTION_SEP)
}

/// Prefijos de líneas que no son mods (propiedades, requisitos, notas).
const META_PREFIXES: &[&str] = &[
    "Quality",
    "Physical Damage:",
    "Elemental Damage:",
    "Fire Damage:",
    "Cold Damage:",
    "Lightning Damage:",
    "Chaos Damage:",
    "Critical Hit Chance:",
    "Critical Strike Chance:",
    "Attacks per Second:",
    "Reload Time:",
    "Armour:",
    "Evasion Rating:",
    "Energy Shield:",
    "Block chance:",
    "Spirit:",
    "Runic Ward:",
    "Rune Sockets:",
    "Requirements:",
    "Requires:",
    "Level:",
    "Str:",
    "Dex:",
    "Int:",
    "Sockets:",
    "Item Level:",
    "Stack Size:",
    "Note:",
    "Charm Slots:",
    "Waystone Tier:",
    "Area Level:",
    "Limited to:",
    "Radius:",
    "Experience:",
    "Lasts ",
    "Consumes ",
    "Currently has ",
    "Recovers ",
];

const FLAG_LINES: &[&str] = &[
    "Corrupted",
    "Unidentified",
    "Mirrored",
    "Split",
    "Unmodifiable",
    "Fractured Item",
    "Desecrated Item",
    "Sanctified",
];

/// Línea de la copia avanzada: cabecera `{ Prefix Modifier "Hale" (Tier: 3) — Life }` o no.
enum Header {
    No,
    /// Cabecera, con el tier si es prefijo o sufijo (`P3`, `S6`) y el tipo si la cabecera lo dice
    /// (`Fractured …`, `Desecrated …`). Aplica a todas las líneas hasta la siguiente cabecera (un mod
    /// híbrido ocupa varias líneas).
    Yes(Option<String>, Option<ModKind>),
}

fn header_tier(line: &str) -> Header {
    let l = line.trim();
    if !(l.starts_with('{') && l.ends_with('}')) {
        return Header::No;
    }
    let kind = if l.contains("Fractured") {
        Some(ModKind::Fractured)
    } else if l.contains("Desecrated") {
        Some(ModKind::Desecrated)
    } else if l.contains("Crafted") {
        Some(ModKind::Crafted)
    } else {
        None
    };
    let side = if l.contains("Prefix Modifier") {
        "P"
    } else if l.contains("Suffix Modifier") {
        "S"
    } else {
        return Header::Yes(None, kind);
    };
    let tier = l
        .split("(Tier:")
        .nth(1)
        .and_then(|r| r.split(')').next())
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()));
    Header::Yes(tier.map(|t| format!("{side}{t}")), kind)
}

/// Quita los rangos de la copia avanzada (`+78(70-84)` → `+78`) y los devuelve.
fn strip_ranges(line: &str) -> (String, Vec<(f64, f64)>) {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '('
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && let Some(end) = chars[i..].iter().position(|&c| c == ')')
            && let Some(r) = parse_range(&chars[i + 1..i + end].iter().collect::<String>())
        {
            ranges.push(r);
            i += end + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, ranges)
}

/// `70-84`, `-20--10`, `1.5-2`.
fn parse_range(s: &str) -> Option<(f64, f64)> {
    let s = s.trim();
    let split = s
        .char_indices()
        .skip(1)
        .find(|&(i, c)| c == '-' && s[..i].chars().last().is_some_and(|p| p.is_ascii_digit()))?
        .0;
    let a: f64 = s[..split].trim().parse().ok()?;
    let b: f64 = s[split + 1..].trim().parse().ok()?;
    Some((a, b))
}

/// Números de una línea, con signo, en orden.
/// Números de una línea de mod, en orden.
#[must_use]
pub fn numbers(line: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let neg = b[i] == b'-'
            && i + 1 < b.len()
            && b[i + 1].is_ascii_digit()
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric());
        if b[i].is_ascii_digit() || neg {
            let start = i;
            i += 1;
            while i < b.len()
                && (b[i].is_ascii_digit() || (b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            if let Ok(v) = line[start..i].parse::<f64>() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Plantilla del mod para buscar su stat: quita `[a|b]` (deja `b`), cambia números por `#`, normaliza espacios.
#[must_use]
pub fn template(text: &str) -> String {
    // [Resistances|Lightning Resistance] → Lightning Resistance; [Cold] → Cold
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        clean.push_str(&rest[..open]);
        if let Some(close) = rest[open..].find(']') {
            let inner = &rest[open + 1..open + close];
            clean.push_str(inner.rsplit('|').next().unwrap_or(inner));
            rest = &rest[open + close + 1..];
        } else {
            clean.push_str(&rest[open..]);
            rest = "";
        }
    }
    clean.push_str(rest);
    let mut out = String::with_capacity(clean.len());
    let b = clean.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            // `+12`, `-5`, `1.5` → `#` (el signo se conserva como en las plantillas del trade: `+#%`)
            while i < b.len()
                && (b[i].is_ascii_digit() || (b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            out.push('#');
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn mod_kind(line: &str) -> (String, ModKind) {
    for (suffix, kind) in [
        ("(implicit)", ModKind::Implicit),
        ("(rune)", ModKind::Rune),
        ("(enchant)", ModKind::Enchant),
        ("(crafted)", ModKind::Crafted),
        ("(fractured)", ModKind::Fractured),
        ("(desecrated)", ModKind::Desecrated),
    ] {
        if let Some(t) = line.trim_end().strip_suffix(suffix) {
            return (t.trim_end().to_owned(), kind);
        }
    }
    (line.trim().to_owned(), ModKind::Explicit)
}

fn is_meta(line: &str) -> bool {
    // Propiedades conocidas, o cualquier «Nombre: valor (augmented)» (propiedad mejorada por calidad o runas).
    META_PREFIXES.iter().any(|p| line.starts_with(p))
        || (line.contains(": ") && line.ends_with("(augmented)"))
}

// Recorrido lineal de las secciones; partirlo solo repartiría el estado del objeto entre funciones.
#[allow(clippy::too_many_lines)]
pub fn parse(text: &str) -> Result<Item, ParseError> {
    if !is_item_text(text) {
        return Err(ParseError::NotAnItem);
    }
    let cleaned = text.replace("\r\n", "\n");
    let sections: Vec<Vec<&str>> = cleaned
        .split(SECTION_SEP)
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|s| !s.is_empty())
        .collect();
    let header = sections.first().ok_or(ParseError::NotAnItem)?;
    let mut class = None;
    let mut rarity = Rarity::Other;
    let mut names = Vec::new();
    for line in header {
        if let Some(v) = line.strip_prefix("Item Class:") {
            class = Some(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("Rarity:") {
            rarity = Rarity::parse(v);
        } else {
            names.push((*line).to_owned());
        }
    }
    let class = class.ok_or(ParseError::NotAnItem)?;
    let (name, base) = match names.len() {
        0 => return Err(ParseError::NotAnItem),
        1 => (None, names.remove(0)),
        _ => (Some(names[0].clone()), names[1].clone()),
    };

    let mut item = Item {
        raw: text.to_owned(),
        class,
        rarity,
        name,
        base,
        item_level: None,
        stack: None,
        quality: None,
        corrupted: false,
        unidentified: false,
        mods: Vec::new(),
        advanced: false,
        display: Vec::new(),
    };

    let mut raw: Vec<Raw> = Vec::new();
    for section in &sections[1..] {
        let mut meta = Vec::new();
        let mut mods = Vec::new();
        let mut header: (Option<String>, Option<ModKind>) = (None, None);
        for line in section {
            if let Header::Yes(tier, kind) = header_tier(line) {
                item.advanced = true;
                header = (tier, kind);
                continue;
            }
            if FLAG_LINES.contains(line) {
                match *line {
                    "Corrupted" => item.corrupted = true,
                    "Unidentified" => item.unidentified = true,
                    _ => {}
                }
                meta.push(Line::Flag((*line).to_owned()));
                continue;
            }
            if is_meta(line) {
                apply_meta(&mut item, line);
                meta.push(Line::Prop(strip_ranges(line).0));
                continue;
            }
            let (no_ranges, ranges) = strip_ranges(line);
            let (text, suffix_kind) = mod_kind(&no_ranges);
            // El sufijo de la línea manda; si no lo hay, el tipo de la cabecera avanzada.
            let kind = match header.1 {
                Some(k) if suffix_kind == ModKind::Explicit => k,
                _ => suffix_kind,
            };
            mods.push(Mod {
                values: numbers(&text),
                template: template(&text),
                text,
                kind,
                ranges,
                tier: header.0.clone(),
            });
        }
        if meta.is_empty() {
            if !mods.is_empty() {
                raw.push(Raw::Mods(mods));
            }
        } else {
            // Sección mixta: sus líneas sueltas se muestran como texto, no como mods.
            meta.extend(mods.into_iter().map(|m| Line::Text(m.text)));
            raw.push(Raw::Meta(meta));
        }
    }
    let mod_sections = raw.iter().filter(|r| matches!(r, Raw::Mods(_))).count();
    // Únicos: la última sección de mods sin números es el texto de ambientación.
    let flavour = item.rarity == Rarity::Unique
        && mod_sections > 1
        && raw.iter().rev().find_map(|r| match r {
            Raw::Mods(m) => Some(m.iter().all(|m| m.values.is_empty() && m.tier.is_none())),
            Raw::Meta(_) => None,
        }) == Some(true);
    let last_mods = raw.iter().rposition(|r| matches!(r, Raw::Mods(_)));
    // Intercambiables, gemas y similares: sus secciones son descripciones, no mods.
    let has_mods = matches!(
        item.rarity,
        Rarity::Normal | Rarity::Magic | Rarity::Rare | Rarity::Unique
    );
    for (i, r) in raw.into_iter().enumerate() {
        match r {
            Raw::Meta(lines) => item.display.push(lines),
            Raw::Mods(mods) if !has_mods || (flavour && Some(i) == last_mods) => {
                item.display
                    .push(mods.into_iter().map(|m| Line::Text(m.text)).collect());
            }
            Raw::Mods(mods) => {
                let mut lines = Vec::new();
                for m in mods {
                    lines.push(Line::Mod(item.mods.len()));
                    item.mods.push(m);
                }
                item.display.push(lines);
            }
        }
    }
    Ok(item)
}

/// Sección del texto copiado: o metadatos (propiedades, marcas) o mods.
enum Raw {
    Meta(Vec<Line>),
    Mods(Vec<Mod>),
}

/// Datos de las líneas de metadatos que interesan (nivel, montón, calidad).
fn apply_meta(item: &mut Item, line: &str) {
    if let Some(v) = line.strip_prefix("Item Level:") {
        item.item_level = numbers(v).first().and_then(|n| to_u32(*n));
    } else if let Some(v) = line.strip_prefix("Stack Size:") {
        let clean = v.replace([',', '.', '\u{a0}'], "");
        let n = numbers(&clean);
        if let (Some(a), Some(b)) = (
            n.first().and_then(|x| to_u32(*x)),
            n.get(1).and_then(|x| to_u32(*x)),
        ) {
            item.stack = Some((a.max(1), b));
        }
    } else if line.starts_with("Quality") {
        #[allow(clippy::cast_possible_truncation)]
        let q = numbers(line).first().map(|v| *v as i32);
        item.quality = q;
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_u32(v: f64) -> Option<u32> {
    (v.is_finite() && v >= 0.0 && v <= f64::from(u32::MAX)).then_some(v as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tests_fixture() -> &'static str {
        include_str!("../tests/fixtures/rare_ring_advanced.txt")
    }

    #[test]
    fn templates() {
        assert_eq!(
            template("+36% to [Resistances|Lightning Resistance]"),
            "+#% to Lightning Resistance"
        );
        assert_eq!(
            template("Adds 9 to 17 [Cold] damage to [Attack|Attacks]"),
            "Adds # to # Cold damage to Attacks"
        );
        assert_eq!(template("+78 to maximum Life"), "+# to maximum Life");
        assert_eq!(
            template("10.5%  increased  Attack Speed"),
            "#% increased Attack Speed"
        );
    }

    #[test]
    fn ranges_are_stripped() {
        assert_eq!(
            strip_ranges("+78(70-84) to maximum Life"),
            ("+78 to maximum Life".into(), vec![(70.0, 84.0)])
        );
        assert_eq!(
            strip_ranges("Adds 10(8-12) to 20(15-22) Fire Damage"),
            (
                "Adds 10 to 20 Fire Damage".into(),
                vec![(8.0, 12.0), (15.0, 22.0)]
            )
        );
        assert_eq!(
            strip_ranges("-15(-20--10)% to Fire"),
            ("-15% to Fire".into(), vec![(-20.0, -10.0)])
        );
        assert_eq!(
            strip_ranges("Grants (implicit)"),
            ("Grants (implicit)".into(), vec![])
        );
    }

    #[test]
    fn numbers_with_signs() {
        assert_eq!(numbers("Adds 9 to 17 Cold"), vec![9.0, 17.0]);
        assert_eq!(numbers("-15% to Fire, +1.5 x"), vec![-15.0, 1.5]);
        assert_eq!(numbers("Level 3-5"), vec![3.0, 5.0]);
    }

    #[test]
    fn garbage_never_panics() {
        for t in [
            "",
            "Item Class:",
            "Item Class: X\n--------",
            "Item Class: X\nRarity: Rare\n--------\n{ Prefix Modifier (Tier: ) }\n+(-)",
            "Item Class: \u{0}\n--------\n((((((",
            "Item Class: A\nRarity: Unique\nN\nB\n--------\n9(9-\n--------\nStack Size: 99999999999999/1",
        ] {
            let _ = parse(t);
        }
        for cut in 0..tests_fixture().len() {
            if tests_fixture().is_char_boundary(cut) {
                let _ = parse(&tests_fixture()[..cut]);
            }
        }
    }
}
