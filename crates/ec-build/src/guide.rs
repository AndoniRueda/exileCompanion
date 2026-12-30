//! Guías del planificador del juego (`.build`, JSON documentado por GGG) y desviaciones de la
//! build respecto a ellas (spec 006 FR-011, research R8). Port de `build_guide.py` de Path of
//! Assistant (MIT; lectura de guías aportada por homiz400-tech). No lee ninguna web.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{AuditSlot, GemGroup};

const MAX_FILE_BYTES: u64 = 2_000_000;
const MAX_NOTES: usize = 6;
const MAX_SKILLS: usize = 30;

/// Lo que pide la guía para un slot en un tramo de niveles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideEntry {
    pub unique: String,
    pub base: String,
    pub wants: Vec<String>,
    pub notes: Vec<String>,
    pub levels: (u32, u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideSkill {
    pub name: String,
    pub supports: Vec<String>,
    pub levels: (u32, u32),
}

/// Una etapa (un archivo `.build`: «Act 1», «Endgame»…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideStage {
    pub name: String,
    pub path: Option<PathBuf>,
    /// Slot de PoB2 («Helmet», «Ring 1»…) → entradas por nivel.
    pub slots: BTreeMap<String, Vec<GuideEntry>>,
    pub skills: Vec<GuideSkill>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    pub name: String,
    pub author: Option<String>,
    pub link: Option<String>,
    pub stages: Vec<GuideStage>,
}

/// Inventario del `.build` → slots de PoB2 que puede ocupar, en orden.
fn slots_of(inventory: &str) -> &'static [&'static str] {
    let id: String = inventory
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    match id.as_str() {
        "weapon1" => &["Weapon 1"],
        "offhand1" => &["Weapon 2"],
        "weapon2" => &["Weapon 1 Swap"],
        "offhand2" => &["Weapon 2 Swap"],
        "helm1" => &["Helmet"],
        "bodyarmour1" => &["Body Armour"],
        "gloves1" => &["Gloves"],
        "boots1" => &["Boots"],
        "belt1" => &["Belt"],
        "amulet1" => &["Amulet"],
        "ring1" => &["Ring 1", "Ring 2"],
        "ring2" => &["Ring 2", "Ring 1"],
        "flask1" => &["Flask 1", "Flask 2"],
        "flask2" => &["Flask 2"],
        "charm1" => &["Charm 1", "Charm 2", "Charm 3"],
        "charm2" => &["Charm 2"],
        "charm3" => &["Charm 3"],
        _ => &[],
    }
}

/// Quita el marcado `<tag>{texto}` del texto de la guía.
fn plain(text: &str) -> String {
    let t = text.replace("\r\n", "\n").replace('\u{a0}', " ");
    let mut out = String::with_capacity(t.len());
    let mut rest = t.as_str();
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        match after.find('>') {
            Some(gt)
                if !after[1..gt].contains(['<', '{', '}'])
                    && after[gt + 1..].trim_start().starts_with('{') =>
            {
                rest = after[gt + 1..].trim_start().strip_prefix('{').unwrap_or("");
            }
            _ => {
                out.push('<');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out.replace(['{', '}'], "")
}

fn is_rule(line: &str) -> bool {
    line.chars().count() >= 3 && line.chars().all(|c| "-_=–— ".contains(c))
}

fn numbered(line: &str) -> Option<&str> {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let rest = line[digits..].trim_start();
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    let rest = rest.trim_start();
    (!rest.is_empty()).then_some(rest)
}

/// Línea con forma de mod: «+30% …», «12 …», «Adds …», «Gain …».
fn is_mod_line(line: &str) -> bool {
    let l = line.trim_start_matches(['+', '-']);
    let digits = l.len()
        - l.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
            .len();
    if digits > 0 {
        let r = l[digits..].strip_prefix('%').unwrap_or(&l[digits..]);
        return r.starts_with(' ');
    }
    let lower = line.to_ascii_lowercase();
    ["adds ", "gain ", "regenerate ", "leech "]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn note_start(line: &str) -> bool {
    let first: String = line.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    [
        "note", "tip", "if", "when", "it", "the", "socket", "this", "you", "use", "make", "keep",
    ]
    .iter()
    .any(|w| first.trim_end_matches([':', ',']) == *w)
}

/// Base, mods deseados en orden y notas del texto libre de un slot.
fn parse_text(text: &str) -> (String, Vec<String>, Vec<String>) {
    let mut base = String::new();
    let mut wants: Vec<String> = Vec::new();
    let mut mods: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut in_list = false;
    for raw in plain(text).split('\n') {
        let mut line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        let lower = line.to_ascii_lowercase();
        for p in [
            "note: stat priority:",
            "note: stat priority",
            "stat priority:",
            "stat priority",
        ] {
            if lower.starts_with(p) {
                line = line[p.len()..].trim().to_string();
                break;
            }
        }
        if line.is_empty() || is_rule(&line) {
            in_list = false;
            continue;
        }
        if let Some(w) = numbered(&line) {
            wants.push(w.to_owned());
            in_list = true;
        } else if in_list && line.len() < 40 && !line.ends_with('.') && !note_start(&line) {
            if let Some(last) = wants.last_mut() {
                last.push(' ');
                last.push_str(&line);
            }
        } else if is_mod_line(&line) {
            mods.push(line);
        } else if base.is_empty()
            && wants.is_empty()
            && mods.is_empty()
            && notes.is_empty()
            && line.len() < 80
            && !note_start(&line)
        {
            line.trim_matches([' ', ',', ':']).clone_into(&mut base);
        } else {
            in_list = false;
            notes.push(line);
        }
    }
    notes.truncate(MAX_NOTES);
    (base, if wants.is_empty() { mods } else { wants }, notes)
}

fn interval(v: Option<&Value>) -> (u32, u32) {
    let n = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    match v {
        Some(x) if n(x).is_some() => (n(x).unwrap_or(0), 100),
        Some(Value::Array(a)) if !a.is_empty() => (
            a.first().and_then(n).unwrap_or(0),
            a.get(1).and_then(n).unwrap_or(100),
        ),
        _ => (0, 100),
    }
}

/// Nombres de gema del PoB2 instalado: `SupportGemMartialTempoTwo` → «Rapid Attacks II».
#[must_use]
pub fn gem_names(pob_dir: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(pob_dir.join("Data/Gems.lua")) else {
        return out;
    };
    let mut name: Option<String> = None;
    for line in text.lines() {
        let l = line.trim();
        if let Some(v) = l.strip_prefix("name = \"") {
            name = v.split('"').next().map(str::to_owned);
        } else if let Some(v) = l.strip_prefix("gameId = \"")
            && let (Some(id), Some(n)) = (v.split('"').next(), name.take())
        {
            out.entry(id.rsplit('/').next().unwrap_or(id).to_owned())
                .or_insert(n);
        }
    }
    out
}

/// Nombre legible a partir del id si PoB2 no lo conoce: `SkillGemSpark` → «Spark».
fn gem_name<S: std::hash::BuildHasher>(id: &str, names: &HashMap<String, String, S>) -> String {
    let key = id.rsplit('/').next().unwrap_or(id);
    if let Some(n) = names.get(key) {
        return n.clone();
    }
    let k = key
        .trim_start_matches("Skill")
        .trim_start_matches("Support")
        .trim_start_matches("Gem");
    let mut words = String::new();
    for (i, c) in k.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            words.push(' ');
        }
        words.push(c);
    }
    words
        .replace(" Two", " II")
        .replace(" Three", " III")
        .chars()
        .take(80)
        .collect()
}

/// Lee un `.build` (una etapa).
pub fn parse_planner<S: std::hash::BuildHasher>(
    json: &str,
    path: Option<&Path>,
    gems: &HashMap<String, String, S>,
) -> Result<(GuideStage, Option<String>, Option<String>), String> {
    let data: Value = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|_| "no es un archivo .build legible".to_owned())?;
    let Some(inv) = data.get("inventory_slots").and_then(Value::as_array) else {
        return Err("el archivo no tiene inventory_slots".to_owned());
    };
    let mut slots: BTreeMap<String, Vec<GuideEntry>> = BTreeMap::new();
    for raw in inv {
        let options = slots_of(raw.get("inventory_id").and_then(Value::as_str).unwrap_or(""));
        if options.is_empty() {
            continue;
        }
        let levels = interval(raw.get("level_interval"));
        let (base, wants, notes) =
            parse_text(raw.get("additional_text").and_then(Value::as_str).unwrap_or(""));
        let entry = GuideEntry {
            unique: raw
                .get("unique_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned(),
            base,
            wants,
            notes,
            levels,
        };
        let mut options = options;
        if let Some(col) = raw
            .get("slot_x")
            .and_then(Value::as_u64)
            .and_then(|c| usize::try_from(c).ok())
            && col > 0
            && col < options.len()
        {
            options = &options[col..];
        }
        // Otra entrada para los mismos niveles es el otro anillo, frasco o charm.
        let free = options.iter().find(|s| {
            !slots.get(**s).is_some_and(|es| {
                es.iter()
                    .any(|e| e.levels.0 <= levels.1 && levels.0 <= e.levels.1)
            })
        });
        slots
            .entry((*free.unwrap_or(&options[0])).to_owned())
            .or_default()
            .push(entry);
    }
    let skills = data.get("skills").and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .take(MAX_SKILLS)
            .filter_map(|s| {
                let name = gem_name(s.get("id").and_then(Value::as_str)?, gems);
                let supports = s
                    .get("support_skills")
                    .and_then(Value::as_array)
                    .map_or_default(|l| {
                        l.iter()
                            .take(10)
                            .filter_map(|x| x.get("id").and_then(Value::as_str))
                            .map(|id| gem_name(id, gems))
                            .collect()
                    });
                Some(GuideSkill {
                    name,
                    supports,
                    levels: interval(s.get("level_interval")),
                })
            })
            .collect()
    });
    let name = data
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            path.and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let author = data.get("author").and_then(Value::as_str).map(str::to_owned);
    let link = data.get("link").and_then(Value::as_str).map(str::to_owned);
    Ok((
        GuideStage {
            name,
            path: path.map(Path::to_path_buf),
            slots,
            skills,
        },
        author,
        link,
    ))
}

/// Niveles en el nombre de una etapa: «lvl 28-40», «Level 53+».
pub(crate) fn stage_levels(name: &str) -> Option<(u32, u32)> {
    let lower = name.to_ascii_lowercase();
    for key in ["levels", "level", "lvl", "lv"] {
        if let Some(at) = lower.find(key) {
            let rest = lower[at + key.len()..].trim_start_matches(['.', ' ']);
            let a: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let Ok(a) = a.parse() else { continue };
            let rest = rest[rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())..].trim_start();
            let b = rest
                .strip_prefix(['-', '–'])
                .map(|r| {
                    r.trim_start()
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect::<String>()
                })
                .and_then(|b| b.parse().ok())
                .unwrap_or(100);
            return Some((a, b));
        }
    }
    None
}

pub(crate) fn stage_order(name: &str) -> u32 {
    let l = name.to_ascii_lowercase();
    if let Some(at) = l.find("act") {
        let n: String = l[at + 3..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(n) = n.parse() {
            return n;
        }
    }
    if l.contains("early") && l.contains("endgame") {
        return 20;
    }
    if l.contains("endgame") || l.contains("maps") {
        30
    } else {
        10
    }
}

fn sort_stages(stages: &mut [GuideStage]) {
    if stages.iter().all(|s| stage_levels(&s.name).is_some()) {
        stages.sort_by_key(|s| stage_levels(&s.name));
    } else {
        stages.sort_by(|a, b| {
            stage_order(&a.name)
                .cmp(&stage_order(&b.name))
                .then(a.name.cmp(&b.name))
        });
    }
}

/// Guías de la carpeta `BuildPlanner` del juego: un `.build` por etapa, agrupados por enlace o autor.
#[must_use]
pub fn guides_in<S: std::hash::BuildHasher>(dir: &Path, gems: &HashMap<String, String, S>) -> Vec<Guide> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut groups: BTreeMap<String, Guide> = BTreeMap::new();
    for e in entries.flatten() {
        let path = e.path();
        if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("build"))
            || e.metadata().map_or(true, |m| m.len() > MAX_FILE_BYTES)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok((stage, author, link)) = parse_planner(&text, Some(&path), gems) else {
            continue;
        };
        if stage.slots.is_empty() && stage.skills.is_empty() {
            continue;
        }
        let key = link
            .clone()
            .or_else(|| author.clone())
            .unwrap_or_else(|| stage.name.clone());
        let g = groups.entry(key).or_insert_with(|| Guide {
            name: String::new(),
            author,
            link,
            stages: Vec::new(),
        });
        g.stages.push(stage);
    }
    let mut out: Vec<Guide> = groups.into_values().collect();
    for g in &mut out {
        sort_stages(&mut g.stages);
        g.name = common_name(&g.stages);
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Nombre común a todas las etapas («[1.0] SPARK COMET»), o el de la última.
fn common_name(stages: &[GuideStage]) -> String {
    let Some(last) = stages.last() else {
        return String::new();
    };
    if stages.len() == 1 {
        return last.name.clone();
    }
    let parts = |n: &str| n.split(" - ").map(|p| p.trim().to_owned()).collect::<Vec<_>>();
    let first = parts(&stages[0].name);
    let common: Vec<String> = first
        .into_iter()
        .filter(|p| stages.iter().all(|s| s.name.split(" - ").any(|q| q.trim() == p)))
        .collect();
    if common.is_empty() {
        last.name.clone()
    } else {
        common.join(" - ")
    }
}

/// Etapa que corresponde al nivel del personaje.
#[must_use]
pub fn suggest_stage(guide: &Guide, level: u32) -> usize {
    let names: Vec<&str> = guide.stages.iter().map(|s| s.name.as_str()).collect();
    suggest_by_names(&names, level)
}

/// Igual que [`suggest_stage`], con solo los nombres de las etapas («Act 3», «Lvl 28-40», «Endgame»…).
#[must_use]
pub fn suggest_by_names(names: &[&str], level: u32) -> usize {
    let ranges: Vec<Option<(u32, u32)>> = names.iter().map(|n| stage_levels(n)).collect();
    if !ranges.is_empty() && ranges.iter().all(Option::is_some) {
        return ranges
            .iter()
            .rposition(|r| r.is_some_and(|r| r.0 <= level))
            .unwrap_or(0);
    }
    if let Some(i) = ranges
        .iter()
        .rposition(|r| r.is_some_and(|r| r.0 <= level && level <= r.1 && r.1 < 100))
    {
        return i;
    }
    let want = [(15, 1), (32, 2), (44, 3), (59, 4), (80, 20)]
        .iter()
        .find(|(top, _)| level <= *top)
        .map_or(30, |x| x.1);
    (0..names.len())
        .min_by_key(|&i| {
            let begun = ranges[i].is_some_and(|r| r.0 <= level);
            (
                stage_order(names[i]).abs_diff(want),
                if begun { usize::MAX - i } else { usize::MAX },
            )
        })
        .unwrap_or(0)
}

// --- Comparación de mods deseados ---------------------------------------------------------------

const ELEMENTS: [&str; 3] = ["fire", "cold", "lightning"];
const ATTRIBUTES: [&str; 3] = ["strength", "dexterity", "intelligence"];
/// Una línea con una de estas es otro stat: «life regeneration» no es «life».
const QUALIFIERS: [&str; 18] = [
    "regeneration",
    "leech",
    "kill",
    "recovery",
    "recoup",
    "flask",
    "charm",
    "minion",
    "ally",
    "thorn",
    "taken",
    "reduced",
    "cost",
    "efficiency",
    "threshold",
    "penetration",
    "magnitude",
    "duration",
];
const IGNORED: &str = "a an and as at by for from in is it of on or per the to with your you increased flat maximum max high highest \
    higher more much many possible prioritize prioritise priority best good any all some optional lot lots \
    enemy adds added add gain second roll rolls rating stat also reservation";
const KNOWN: &str = "life mana spirit energy shield runic ward armour evasion resistance chaos elemental physical damage attack \
    spell speed cast movement critical hit chance bonus attribute level skill projectile melee rarity item accuracy block \
    stun charge slot amount rate extra area effect bleed poison ignite shock chill freeze";

fn alias(w: &str) -> &str {
    match w {
        "health" | "hp" => "life",
        "es" => "energy shield",
        "ms" => "movement speed",
        "regen" => "regeneration",
        "res" | "resist" | "resists" => "resistance",
        "crit" => "critical",
        "armor" => "armour",
        "str" => "strength",
        "dex" => "dexterity",
        "int" => "intelligence",
        "dps" | "dmg" => "damage",
        "ele" => "elemental",
        "phys" => "physical",
        "stats" => "attribute",
        "strike" => "hit",
        "killed" => "kill",
        "recovered" => "recovery",
        other => other,
    }
}

fn words(text: &str) -> BTreeSet<String> {
    let lower = text.to_ascii_lowercase();
    let mut out = BTreeSet::new();
    for word in lower
        .split(|c: char| !c.is_ascii_lowercase())
        .filter(|w| !w.is_empty())
    {
        for part in alias(word).split(' ') {
            let part = if part.ends_with("ss") {
                part
            } else {
                part.strip_suffix('s').unwrap_or(part)
            };
            if part.len() > 1 && !IGNORED.split_whitespace().any(|i| i == part) {
                out.insert(alias(part).to_owned());
            }
        }
    }
    out
}

fn clauses(want: &str) -> Vec<BTreeSet<String>> {
    // Sin paréntesis; partido por / , & and or.
    let mut text = String::new();
    let mut depth = 0;
    for c in want.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => text.push(c),
            _ => {}
        }
    }
    let t = text
        .replace(['/', ',', '&'], "|")
        .replace(" and ", "|")
        .replace(" or ", "|");
    let mut parts: Vec<BTreeSet<String>> = t.split('|').map(words).filter(|w| !w.is_empty()).collect();
    for i in (0..parts.len().saturating_sub(1)).rev() {
        let only_elements = parts[i]
            .iter()
            .all(|w| ELEMENTS.contains(&w.as_str()) || w == "chaos" || w == "physical");
        if only_elements {
            let extra: Vec<String> = parts[i + 1]
                .iter()
                .filter(|w| *w == "resistance" || *w == "damage")
                .cloned()
                .collect();
            parts[i].extend(extra);
        }
    }
    parts
}

fn offers(line: &str) -> BTreeSet<String> {
    let mut w = words(line);
    if w.contains("elemental") && w.contains("resistance") {
        w.extend(ELEMENTS.iter().map(|s| (*s).to_owned()));
    } else if ELEMENTS.iter().any(|e| w.contains(*e)) {
        w.insert("elemental".to_owned());
    }
    if w.contains("attribute") && !w.contains("requirement") {
        w.extend(ATTRIBUTES.iter().map(|s| (*s).to_owned()));
    } else if ATTRIBUTES.iter().any(|a| w.contains(*a)) {
        w.insert("attribute".to_owned());
    }
    w
}

fn sum_numbers(s: &str) -> f64 {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|n| n.parse::<f64>().ok())
        .sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Have {
    Yes,
    Partly,
    No,
    /// El texto es un consejo, no un stat que sepamos comprobar.
    Unknown,
}

/// ¿Tiene el item el stat deseado?
#[must_use]
pub fn check_want(want: &str, lines: &[String]) -> Have {
    let cl = clauses(want);
    if cl.is_empty() {
        return Have::Unknown;
    }
    let target = sum_numbers(want);
    let exact = is_mod_line(want);
    let lines: Vec<&String> = if exact {
        lines
            .iter()
            .filter(|l| l.contains('%') == want.contains('%'))
            .collect()
    } else {
        lines.iter().collect()
    };
    let mut results = Vec::new();
    for clause in &cl {
        let hits: Vec<&&String> = lines
            .iter()
            .filter(|l| {
                let o = offers(l);
                clause.is_subset(&o)
                    && !o
                        .iter()
                        .any(|w| QUALIFIERS.contains(&w.as_str()) && !clause.contains(w))
                    && (!want.contains('%') || l.contains('%'))
            })
            .collect();
        if hits.is_empty() {
            let known = clause.iter().all(|w| {
                KNOWN.split_whitespace().any(|k| k == w)
                    || ELEMENTS.contains(&w.as_str())
                    || ATTRIBUTES.contains(&w.as_str())
                    || QUALIFIERS.contains(&w.as_str())
            });
            results.push(if exact || known { Have::No } else { Have::Unknown });
        } else if cl.len() == 1
            && target > 0.0
            && target > hits.iter().map(|h| sum_numbers(h)).fold(0.0, f64::max)
        {
            results.push(Have::Partly);
        } else {
            results.push(Have::Yes);
        }
    }
    if results.iter().all(|r| *r == results[0]) {
        return results[0];
    }
    let alternatives = (want.contains('/') || want.contains(" or "))
        && !(want.contains(',') || want.contains('&') || want.contains(" and "));
    if results.contains(&Have::Yes) {
        if alternatives { Have::Yes } else { Have::Partly }
    } else {
        Have::Unknown
    }
}

// --- Desviaciones -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Same,
    Different,
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WantCheck {
    pub text: String,
    pub have: Have,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotDeviation {
    pub slot: String,
    pub state: State,
    pub unique: String,
    pub base: String,
    pub from_level: Option<u32>,
    pub wants: Vec<WantCheck>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillDeviation {
    pub name: String,
    pub have: bool,
    pub from_level: Option<u32>,
    /// Soporte → «sí», «otra versión» (I en vez de II) o «no».
    pub supports: Vec<(String, Have)>,
}

fn entry_for_level(entries: &[GuideEntry], level: u32) -> Option<&GuideEntry> {
    let fits: Vec<&GuideEntry> = entries
        .iter()
        .filter(|e| e.levels.0 <= level && level <= e.levels.1)
        .collect();
    if let Some(e) = fits.last() {
        return Some(e);
    }
    entries
        .iter()
        .filter(|e| e.levels.0 > level)
        .min_by_key(|e| e.levels.0)
        .or_else(|| entries.last())
}

fn same_name(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && words(&a.replace('\'', "")) == words(&b.replace('\'', ""))
}

/// Desviaciones de cada slot respecto a la etapa.
#[must_use]
pub fn slot_deviations(stage: &GuideStage, slots: &[AuditSlot], level: u32) -> Vec<SlotDeviation> {
    let mut out = Vec::new();
    for (slot, entries) in &stage.slots {
        let Some(entry) = entry_for_level(entries, level) else {
            continue;
        };
        let item = slots
            .iter()
            .find(|s| s.slot == *slot || s.slot == format!("{slot} Swap"));
        let lines: Vec<String> = item.map_or_default(|i| i.explicits.clone());
        let wants: Vec<WantCheck> = entry
            .wants
            .iter()
            .map(|w| WantCheck {
                text: w.clone(),
                have: if item.is_some() {
                    check_want(w, &lines)
                } else {
                    Have::No
                },
            })
            .collect();
        let wearing_unique = !entry.unique.is_empty()
            && item.is_some_and(|i| same_name(&entry.unique, i.name.split(',').next().unwrap_or("")));
        let result = match item {
            None => State::Missing,
            Some(_) if !entry.unique.is_empty() => {
                if wearing_unique {
                    State::Same
                } else {
                    State::Different
                }
            }
            Some(_) if wants.iter().all(|w| matches!(w.have, Have::Yes | Have::Unknown)) => State::Same,
            Some(_) => State::Different,
        };
        out.push(SlotDeviation {
            slot: slot.clone(),
            state: result,
            unique: entry.unique.clone(),
            base: entry.base.clone(),
            from_level: (entry.levels.0 > level).then_some(entry.levels.0),
            wants,
            notes: entry.notes.clone(),
        });
    }
    out
}

fn tier_base(name: &str) -> &str {
    for s in [" I", " II", " III", " IV", " V"].iter().rev() {
        if let Some(b) = name.strip_suffix(s) {
            return b;
        }
    }
    name
}

/// Habilidades y soportes de la guía que faltan en la build.
#[must_use]
pub fn skill_deviations(stage: &GuideStage, groups: &[GemGroup], level: u32) -> Vec<SkillDeviation> {
    stage
        .skills
        .iter()
        .filter(|s| s.levels.1 >= level)
        .map(|s| {
            let same: Vec<&GemGroup> = groups
                .iter()
                .filter(|g| g.gems.iter().any(|x| !x.support && x.name == s.name))
                .collect();
            let used: Vec<&str> = same
                .iter()
                .flat_map(|g| g.gems.iter().filter(|x| x.support).map(|x| x.name.as_str()))
                .collect();
            let supports = s
                .supports
                .iter()
                .map(|want| {
                    let have = if used.contains(&want.as_str()) {
                        Have::Yes
                    } else if used.iter().any(|u| tier_base(u) == tier_base(want)) {
                        Have::Partly
                    } else {
                        Have::No
                    };
                    (want.clone(), have)
                })
                .collect();
            SkillDeviation {
                name: s.name.clone(),
                have: !same.is_empty(),
                from_level: (s.levels.0 > level).then_some(s.levels.0),
                supports,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: &str = r#"{
        "author": "alguien", "link": "https://example.invalid/guia", "name": "Act 2 - Guía de prueba",
        "ascendancy": "Sorceress1",
        "inventory_slots": [
            {"inventory_id": "Helm1", "additional_text": "Jungle Tiara\n1. Energy Shield\n2. Fire, Cold and Lightning Resistance\nNote: use runes", "level_interval": [10, 40]},
            {"inventory_id": "Ring1", "unique_name": "Glowswarm", "additional_text": ""},
            {"inventory_id": "Ring1", "additional_text": "+30% to Cold Resistance\n+50 to maximum Mana", "slot_x": 1},
            {"inventory_id": "Boots1", "additional_text": "1. Movement Speed", "level_interval": [50, 100]}
        ],
        "passives": [{"id": "spells18"}],
        "skills": [{"id": "Metadata/Items/Gems/SkillGemSpark", "support_skills": [{"id": "Metadata/Items/Gems/SupportGemLightningMasteryTwo"}, {"id": "Metadata/Items/Gems/SupportGemControlledDestruction"}]}]
    }"#;

    fn slot(name: &str, item: &str, explicits: &[&str]) -> AuditSlot {
        AuditSlot {
            slot: name.to_owned(),
            name: item.to_owned(),
            rarity: "RARE".to_owned(),
            kind: String::new(),
            item_level: 80,
            explicits: explicits.iter().map(|s| (*s).to_owned()).collect(),
            mods: Vec::new(),
            without: None,
        }
    }

    #[test]
    fn parses_a_planner_stage() {
        let (stage, author, link) = parse_planner(STAGE, None, &HashMap::new()).unwrap();
        assert_eq!(author.as_deref(), Some("alguien"));
        assert_eq!(link.as_deref(), Some("https://example.invalid/guia"));
        let helm = &stage.slots["Helmet"][0];
        assert_eq!(helm.base, "Jungle Tiara");
        assert_eq!(
            helm.wants,
            ["Energy Shield", "Fire, Cold and Lightning Resistance"]
        );
        assert_eq!(helm.notes, ["Note: use runes"]);
        assert_eq!(helm.levels, (10, 40));
        assert_eq!(stage.slots["Ring 1"][0].unique, "Glowswarm");
        assert_eq!(
            stage.slots["Ring 2"][0].wants,
            ["+30% to Cold Resistance", "+50 to maximum Mana"]
        );
        assert_eq!(stage.skills[0].name, "Spark");
        assert_eq!(
            stage.skills[0].supports,
            ["Lightning Mastery II", "Controlled Destruction"]
        );
    }

    #[test]
    fn wants_are_checked_against_mods() {
        let lines: Vec<String> = [
            "+80 to maximum Energy Shield",
            "+20% to Fire Resistance",
            "+15% to Cold Resistance",
            "+10 to maximum Life",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        assert_eq!(check_want("Energy Shield", &lines), Have::Yes);
        assert_eq!(
            check_want("Fire, Cold and Lightning Resistance", &lines),
            Have::Partly
        );
        assert_eq!(check_want("+30% to Cold Resistance", &lines), Have::Partly);
        assert_eq!(check_want("Movement Speed", &lines), Have::No);
        assert_eq!(check_want("Life Regeneration", &lines), Have::No);
        assert_eq!(check_want("Whatever you find early", &lines), Have::Unknown);
    }

    #[test]
    fn deviations_by_slot_and_skill() {
        let (stage, ..) = parse_planner(STAGE, None, &HashMap::new()).unwrap();
        let slots = [
            slot(
                "Helmet",
                "Dragon Salvation, Jungle Tiara",
                &["+80 to maximum Energy Shield", "+40% to Fire Resistance"],
            ),
            slot("Ring 1", "Glowswarm, Lazuli Ring", &[]),
        ];
        let d = slot_deviations(&stage, &slots, 30);
        let get = |s: &str| d.iter().find(|x| x.slot == s).unwrap();
        assert_eq!(get("Helmet").state, State::Different);
        assert_eq!(get("Ring 1").state, State::Same);
        assert_eq!(get("Ring 2").state, State::Missing);
        assert_eq!(get("Boots").from_level, Some(50));
        let groups = GemGroup::list_from_json(
            &serde_json::json!({"groups": [{"index": 1, "enabled": true, "gems": [
            {"name": "Spark", "level": 20, "quality": 0, "max_level": 20, "support": false, "enabled": true},
            {"name": "Lightning Mastery", "level": 1, "quality": 0, "max_level": 1, "support": true, "enabled": true}]}]}),
        );
        let s = skill_deviations(&stage, &groups, 30);
        assert!(s[0].have);
        assert_eq!(
            s[0].supports,
            [
                ("Lightning Mastery II".to_owned(), Have::Partly),
                ("Controlled Destruction".to_owned(), Have::No)
            ]
        );
    }

    #[test]
    fn stages_are_grouped_and_suggested_by_level() {
        let dir = std::env::temp_dir().join(format!("ec-build-guides-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "Act 1 - Guía de prueba",
            "Act 3 - Guía de prueba",
            "Endgame - Guía de prueba",
        ] {
            std::fs::write(
                dir.join(format!("{name}.build")),
                STAGE.replace("Act 2 - Guía de prueba", name),
            )
            .unwrap();
        }
        std::fs::write(
            dir.join("otra.build"),
            STAGE.replace("https://example.invalid/guia", "https://example.invalid/otra"),
        )
        .unwrap();
        let guides = guides_in(&dir, &HashMap::new());
        assert_eq!(guides.len(), 2);
        let g = guides.iter().find(|g| g.stages.len() == 3).unwrap();
        assert_eq!(g.name, "Guía de prueba");
        assert_eq!(g.stages[0].name, "Act 1 - Guía de prueba");
        assert_eq!(suggest_stage(g, 5), 0);
        assert_eq!(suggest_stage(g, 40), 1);
        assert_eq!(suggest_stage(g, 85), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn markup_is_removed() {
        assert_eq!(plain("<bold>{Energy Shield} y <x"), "Energy Shield y <x");
        assert_eq!(stage_levels("Leveling lvl 28-40"), Some((28, 40)));
        assert_eq!(stage_levels("Level 53+"), Some((53, 100)));
    }
}
