//! Nota de cada slot por sus mods y por lo que PoB2 dice que aporta (spec 006 FR-004, FR-005).
//! Port de `item_ratings.py` de Path of Assistant (MIT), basado en el Item Analyzer de homiz400-tech.

use std::collections::BTreeMap;

use crate::engine::{self, Engine};
use crate::{Audit, AuditSlot, GemGroup, PossibleMod, Stats};

/// Mods buenos que dan la nota máxima: 4 al subir de nivel, hasta 6 en endgame.
const LEVELING_MODS: f64 = 4.0;
const DEFAULT_MAX_MODS: f64 = 6.0;
const LEVELING_UNTIL: f64 = 40.0;
const ENDGAME_FROM: f64 = 80.0;
/// Frascos y charms son mágicos como mucho.
const FLASK_MAX_MODS: f64 = 2.0;
/// Mods cuyo efecto PoB2 no ve (vida por muerte, radio de luz…) cuentan poco.
const UNMEASURED_WEIGHT: f64 = 0.25;
/// Mod de tier desconocido (crafteado o dos mods sumados): cuenta como medio.
const UNKNOWN_QUALITY: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    Empty,
    VeryWeak,
    Weak,
    Ok,
    /// Únicos: sin tiers que valorar, se juzgan por lo que cuesta quitarlos.
    Unique,
    Good,
    Excellent,
}

impl Grade {
    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Empty => "vacío",
            Self::VeryWeak => "muy flojo",
            Self::Weak => "flojo",
            Self::Ok => "aceptable",
            Self::Unique => "único",
            Self::Good => "bueno",
            Self::Excellent => "excelente",
        }
    }

    /// Agrupación de la spec: buena, mejorable o débil.
    #[must_use]
    pub fn group_es(self) -> &'static str {
        match self {
            Self::Empty | Self::VeryWeak | Self::Weak => "débil",
            Self::Ok => "mejorable",
            Self::Unique | Self::Good | Self::Excellent => "buena",
        }
    }

    fn from_score(score: f64) -> Self {
        if score >= 0.7 {
            Self::Excellent
        } else if score >= 0.5 {
            Self::Good
        } else if score >= 0.33 {
            Self::Ok
        } else if score >= 0.17 {
            Self::Weak
        } else {
            Self::VeryWeak
        }
    }
}

/// Un mod del item con su tier sobre esta base.
#[derive(Debug, Clone, PartialEq)]
pub struct RatedMod {
    pub prefix: Option<bool>,
    pub lines: Vec<String>,
    /// 1 = el mejor tier de ese mod en esta base.
    pub tier: Option<usize>,
    pub tiers: Option<usize>,
    /// El mejor tier que el personaje puede llevar a su nivel.
    pub best_tier: Option<usize>,
    /// 1 = el mejor llevable; baja con cada tier por debajo.
    pub quality: Option<f64>,
    /// False si quitarlo no cambia nada que PoB2 calcule.
    pub used: bool,
}

/// Lo que cambia sin el item (signo: después − antes).
#[derive(Debug, Clone, PartialEq)]
pub struct Impact {
    pub label: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotRating {
    pub slot: String,
    pub name: String,
    pub rarity: String,
    pub kind: String,
    pub grade: Grade,
    pub score: f64,
    pub reasons: Vec<String>,
    pub mods: Vec<RatedMod>,
    /// `None` si PoB2 no lo pudo calcular; vacío si no cambia nada.
    pub impact: Option<Vec<Impact>>,
    /// % de DPS que se pierde sin el item (positivo = se pierde).
    pub dps_loss_pct: f64,
    /// EHP que se pierde sin el item.
    pub ehp_loss: f64,
}

// --- Texto de los mods ------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Num(f64),
    Range(f64, f64),
}

/// Firma del texto (números → `#`, en minúsculas) y sus valores, como `_signature` y `_VALUE`.
fn tokenize(line: &str) -> (String, Vec<Tok>) {
    let s: Vec<char> = line.replace(',', "").chars().collect();
    let mut sig = String::new();
    let mut toks = Vec::new();
    let mut i = 0;
    let number = |i: &mut usize| -> Option<f64> {
        let start = *i;
        if *i < s.len() && s[*i] == '-' {
            *i += 1;
        }
        let digits = *i;
        while *i < s.len() && (s[*i].is_ascii_digit() || (s[*i] == '.' && *i > digits)) {
            *i += 1;
        }
        if *i == digits {
            *i = start;
            return None;
        }
        s[start..*i].iter().collect::<String>().parse().ok()
    };
    while i < s.len() {
        let c = s[i];
        let neg = c == '-' && s.get(i + 1).is_some_and(|n| *n == '(' || n.is_ascii_digit());
        let open = if neg { i + 1 } else { i };
        if s.get(open) == Some(&'(') {
            // -?(a-b), con a y b quizá negativos
            let mut j = open + 1;
            if let Some(a) = number(&mut j)
                && s.get(j) == Some(&'-')
            {
                j += 1;
                if let Some(b) = number(&mut j)
                    && s.get(j) == Some(&')')
                {
                    let sign = if neg { -1.0 } else { 1.0 };
                    let (lo, hi) = if sign * a <= sign * b {
                        (sign * a, sign * b)
                    } else {
                        (sign * b, sign * a)
                    };
                    toks.push(Tok::Range(lo, hi));
                    sig.push('#');
                    i = j + 1;
                    continue;
                }
            }
        }
        if c.is_ascii_digit() || neg {
            let mut j = i;
            if let Some(n) = number(&mut j) {
                toks.push(Tok::Num(n));
                sig.push('#');
                i = j;
                continue;
            }
        }
        if c.is_whitespace() {
            if !sig.ends_with(' ') {
                sig.push(' ');
            }
        } else {
            sig.extend(c.to_lowercase());
        }
        i += 1;
    }
    (sig.trim().to_owned(), toks)
}

/// Firma de una línea: `"+(10-12)% to Fire Resistance"` → `"+#% to fire resistance"`.
#[must_use]
pub fn signature(line: &str) -> String {
    tokenize(line).0
}

/// True si `line` es `template` con cada tirada dentro de su rango.
#[must_use]
pub fn fits(line: &str, template: &str) -> bool {
    let (ls, lt) = tokenize(line);
    let (ts, tt) = tokenize(template);
    if ls != ts || lt.len() != tt.len() {
        return false;
    }
    lt.iter().zip(&tt).all(|(v, t)| {
        let v = match v {
            Tok::Num(n) => *n,
            Tok::Range(a, b) => f64::midpoint(*a, *b),
        };
        let (lo, hi) = match t {
            Tok::Num(n) => (*n, *n),
            Tok::Range(a, b) => (*a, *b),
        };
        (lo - 1e-9..=hi + 1e-9).contains(&v)
    })
}

/// Clave de familia: tipo, grupo y texto (los tiers de un mismo mod).
#[must_use]
pub fn family_key(m: &PossibleMod) -> (bool, String, Vec<String>) {
    (
        m.prefix,
        m.group.clone(),
        m.lines.iter().map(|l| signature(l)).collect(),
    )
}

/// Tiers de cada mod.
#[must_use]
pub fn families(mods: &[PossibleMod]) -> BTreeMap<(bool, String, Vec<String>), Vec<&PossibleMod>> {
    let mut out: BTreeMap<_, Vec<&PossibleMod>> = BTreeMap::new();
    for m in mods {
        out.entry(family_key(m)).or_default().push(m);
    }
    out
}

/// Prefijo/sufijo y tier de cada línea explícita (`match_mods`). Los mods híbridos necesitan
/// todas sus líneas y se prueban antes que los de una línea.
#[must_use]
pub fn match_mods(lines: &[String], mods: &[PossibleMod], level: u32) -> Vec<RatedMod> {
    let fams = families(mods);
    let mut left: Vec<String> = lines.to_vec();
    let mut found: Vec<(usize, RatedMod)> = Vec::new();
    let mut used_groups: Vec<&str> = Vec::new();
    let mut ordered: Vec<&PossibleMod> = mods.iter().collect();
    ordered.sort_by(|a, b| {
        b.lines
            .len()
            .cmp(&a.lines.len())
            .then(b.level.cmp(&a.level))
            .then(a.id.cmp(&b.id))
    });
    for m in ordered {
        if m.lines.is_empty() || used_groups.contains(&m.group.as_str()) {
            continue;
        }
        let mut taken: Vec<String> = Vec::new();
        let mut all = true;
        for template in &m.lines {
            let Some(hit) = left.iter().find(|ln| !taken.contains(ln) && fits(ln, template)) else {
                all = false;
                break;
            };
            taken.push(hit.clone());
        }
        if !all {
            continue;
        }
        let family = &fams[&family_key(m)];
        let mut levels: Vec<u32> = family.iter().map(|f| f.level).collect();
        levels.sort_unstable_by(|a, b| b.cmp(a));
        levels.dedup();
        let wearable: Vec<u32> = family
            .iter()
            .filter(|f| f.required_level() <= level)
            .map(|f| f.level)
            .collect();
        let reachable: Vec<u32> = levels
            .iter()
            .copied()
            .filter(|lv| wearable.contains(lv) || *lv <= m.level)
            .collect();
        let tier = levels.iter().position(|l| *l == m.level).unwrap_or(0) + 1;
        let best = reachable
            .first()
            .and_then(|r| levels.iter().position(|l| l == r))
            .unwrap_or(0)
            + 1;
        let pos = reachable.iter().position(|l| *l == m.level).unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        let quality = 1.0 - pos as f64 / reachable.len().max(1) as f64;
        let first = lines.iter().position(|l| *l == taken[0]).unwrap_or(0);
        found.push((
            first,
            RatedMod {
                prefix: Some(m.prefix),
                lines: taken.clone(),
                tier: Some(tier),
                tiers: Some(levels.len()),
                best_tier: Some(best),
                quality: Some((quality * 1000.0).round() / 1000.0),
                used: true,
            },
        ));
        used_groups.push(&m.group);
        for t in &taken {
            if let Some(i) = left.iter().position(|l| l == t) {
                left.remove(i);
            }
        }
    }
    for line in left {
        let first = lines.iter().position(|l| *l == line).unwrap_or(0);
        found.push((
            first,
            RatedMod {
                prefix: None,
                lines: vec![line],
                tier: None,
                tiers: None,
                best_tier: None,
                quality: None,
                used: true,
            },
        ));
    }
    found.sort_by_key(|(i, _)| *i);
    found.into_iter().map(|(_, m)| m).collect()
}

const IMPACT_STATS: [(&str, &str, u8, &str); 14] = [
    ("TotalEHP", "EHP", 0, ""),
    ("Life", "Vida", 0, ""),
    ("EnergyShield", "Escudo de energía", 0, ""),
    ("Ward", "Runic Ward", 0, ""),
    ("Mana", "Maná", 0, ""),
    ("Spirit", "Espíritu", 0, ""),
    ("Armour", "Armadura", 0, ""),
    ("Evasion", "Evasión", 0, ""),
    ("FireResist", "Res. fuego", 0, "%"),
    ("ColdResist", "Res. frío", 0, "%"),
    ("LightningResist", "Res. rayo", 0, "%"),
    ("ChaosResist", "Res. caos", 0, "%"),
    ("LifeRegen", "Regeneración de vida/s", 1, ""),
    ("ManaRegen", "Regeneración de maná/s", 1, ""),
];

fn round_to(v: f64, decimals: u8) -> f64 {
    let f = 10f64.powi(i32::from(decimals));
    (v * f).round() / f
}

/// Lo que pierde (o gana) el personaje sin el item; `None` si PoB2 no lo calculó.
#[must_use]
pub fn removal_impact(base: &Stats, without: Option<&Stats>, dps_stat: &str) -> Option<Vec<Impact>> {
    let without = without?;
    let change = |k: &str| without.get(k) - base.get(k);
    let mut out = Vec::new();
    let before = base.get(dps_stat);
    if before > 0.0 && (change(dps_stat) / before).abs() >= 0.0005 {
        out.push(Impact {
            label: "DPS",
            text: format!("{:+.1}%", change(dps_stat) / before * 100.0),
        });
    }
    for (key, label, decimals, suffix) in IMPACT_STATS {
        let diff = round_to(change(key), decimals);
        if diff != 0.0 {
            let text = if decimals == 0 {
                format!("{diff:+.0}{suffix}")
            } else {
                format!("{diff:+.1}{suffix}")
            };
            out.push(Impact { label, text });
        }
    }
    let speed = (change("MovementSpeedMod") * 100.0).round();
    if speed != 0.0 {
        out.push(Impact {
            label: "Velocidad de movimiento",
            text: format!("{speed:+.0}%"),
        });
    }
    Some(out)
}

/// Mods buenos que dan la nota máxima a un personaje de `level`.
#[must_use]
pub fn expected_mods(kind: &str, level: u32) -> f64 {
    if matches!(kind, "Flask" | "Charm") {
        return FLASK_MAX_MODS;
    }
    let progress = (f64::from(level) - LEVELING_UNTIL) / (ENDGAME_FROM - LEVELING_UNTIL);
    LEVELING_MODS + (DEFAULT_MAX_MODS - LEVELING_MODS) * progress.clamp(0.0, 1.0)
}

fn mod_score(m: &RatedMod) -> f64 {
    let q = m.quality.unwrap_or(UNKNOWN_QUALITY);
    if m.used { q } else { q * UNMEASURED_WEIGHT }
}

/// Marca `used = false` en los mods cuya ausencia no cambia nada que PoB2 calcule.
fn mark_unused(mods: &mut [RatedMod], s: &AuditSlot, base: &Stats, dps_stat: &str, engine: &mut dyn Engine) {
    if mods.is_empty() {
        return;
    }
    let mut variants = vec![s.explicits.clone()];
    for m in mods.iter() {
        variants.push(
            s.explicits
                .iter()
                .filter(|l| !m.lines.contains(l))
                .cloned()
                .collect(),
        );
    }
    let Ok(results) = engine::try_mods(engine, &s.slot, &variants) else {
        return;
    };
    // Solo vale si el item rehecho da el mismo personaje que el real.
    match results.first() {
        Some(Some(same)) if removal_impact(base, Some(same), dps_stat).is_some_and(|v| v.is_empty()) => {}
        _ => return,
    }
    for (m, without) in mods.iter_mut().zip(results.iter().skip(1)) {
        if let Some(w) = without {
            m.used = removal_impact(base, Some(w), dps_stat).is_some_and(|v| !v.is_empty());
        }
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Nota de un slot. Con motor, además marca los mods que PoB2 no ve.
#[must_use]
pub fn rate_slot(s: &AuditSlot, audit: &Audit, engine: Option<&mut dyn Engine>) -> SlotRating {
    let impact = removal_impact(&audit.base, s.without.as_ref(), &audit.dps_stat);
    let (dps_loss_pct, ehp_loss) = s.without.as_ref().map_or((0.0, 0.0), |w| {
        let before = audit.base.get(&audit.dps_stat);
        let dps = if before > 0.0 {
            (before - w.get(&audit.dps_stat)) / before * 100.0
        } else {
            0.0
        };
        (dps, audit.base.get("TotalEHP") - w.get("TotalEHP"))
    });
    let mut r = SlotRating {
        slot: s.slot.clone(),
        name: s.name.clone(),
        rarity: s.rarity.to_ascii_uppercase(),
        kind: s.kind.clone(),
        grade: Grade::Unique,
        score: 0.0,
        reasons: Vec::new(),
        mods: Vec::new(),
        impact: impact.clone(),
        dps_loss_pct,
        ehp_loss,
    };
    if s.is_unique() {
        r.reasons
            .push("Único: sus mods son fijos, así que se juzga por lo que cuesta quitarlo".to_owned());
        r.score = 0.5;
        return r;
    }
    let mut mods = match_mods(&s.explicits, &s.mods, audit.level);
    if !s.is_flask_or_charm()
        && let Some(e) = engine
    {
        mark_unused(&mut mods, s, &audit.base, &audit.dps_stat, e);
    }
    let limit = if s.is_flask_or_charm() { 2 } else { 6 };
    let score = (mods.iter().map(mod_score).sum::<f64>() / expected_mods(&s.kind, audit.level)).min(1.0);
    let mut grade = Grade::from_score(score);
    r.reasons.push(format!(
        "{} de {limit} posibles",
        plural(mods.len().min(limit), "mod", "mods")
    ));
    let unused = mods.iter().filter(|m| !m.used).count();
    if unused > 0 {
        r.reasons.push(format!(
            "{} no cambia{} DPS, defensas ni resistencias en PoB2: cuenta{} poco",
            plural(unused, "mod", "mods"),
            if unused == 1 { "" } else { "n" },
            if unused == 1 { "" } else { "n" }
        ));
    }
    let known: Vec<&RatedMod> = mods.iter().filter(|m| m.used && m.quality.is_some()).collect();
    if let Some(weakest) = known.iter().min_by(|a, b| {
        a.quality
            .partial_cmp(&b.quality)
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        if weakest.tier > weakest.best_tier {
            r.reasons.push(format!(
                "Tirada más floja: {} (T{}; a tu nivel puedes llevar T{})",
                weakest.lines[0],
                weakest.tier.unwrap_or(0),
                weakest.best_tier.unwrap_or(0)
            ));
        } else {
            r.reasons
                .push("Cada mod con tier conocido es el mejor que puedes llevar a tu nivel".to_owned());
        }
    }
    if impact.as_ref().is_some_and(Vec::is_empty) && !s.is_flask_or_charm() {
        r.reasons
            .push("PoB2 no ve ningún cambio de DPS, defensas ni resistencias sin él".to_owned());
        if matches!(grade, Grade::Excellent | Grade::Good) {
            grade = Grade::Ok;
        }
    }
    let missing: Vec<&str> = [
        ("FireResist", "fuego"),
        ("ColdResist", "frío"),
        ("LightningResist", "rayo"),
    ]
    .into_iter()
    .filter(|(k, _)| audit.base.get(k) < crate::RESIST_CAP && !audit.base.ignores(k))
    .map(|(_, n)| n)
    .collect();
    if !missing.is_empty() && !s.is_flask_or_charm() && !s.explicits.iter().any(|l| l.contains("Resistance"))
    {
        r.reasons
            .push(format!("No cubre resistencias y te falta {}", missing.join(", ")));
    }
    r.grade = grade;
    r.score = score;
    r.mods = mods;
    r
}

/// Slots de equipo que deberían estar ocupados (las armas cuentan con cualquier conjunto).
const EXPECTED: [&str; 9] = [
    "Helmet",
    "Body Armour",
    "Gloves",
    "Boots",
    "Amulet",
    "Ring 1",
    "Ring 2",
    "Belt",
    "Weapon 1",
];

/// Nota de todos los slots, de peor a mejor; los vacíos primero.
#[must_use]
pub fn rate_slots(audit: &Audit, mut engine: Option<&mut dyn Engine>) -> Vec<SlotRating> {
    let mut out: Vec<SlotRating> = Vec::with_capacity(audit.slots.len() + EXPECTED.len());
    for s in &audit.slots {
        let e: Option<&mut dyn Engine> = match engine {
            Some(ref mut e) => Some(&mut **e),
            None => None,
        };
        out.push(rate_slot(s, audit, e));
    }
    for slot in EXPECTED {
        if !audit.slots.iter().any(|s| s.slot.starts_with(slot)) {
            out.push(SlotRating {
                slot: slot.to_owned(),
                name: String::new(),
                rarity: String::new(),
                kind: String::new(),
                grade: Grade::Empty,
                score: 0.0,
                reasons: vec!["Slot vacío".to_owned()],
                mods: Vec::new(),
                impact: None,
                dps_loss_pct: 0.0,
                ehp_loss: 0.0,
            });
        }
    }
    // Primero el equipo; frascos y charms al final (PoB2 apenas los calcula).
    let flask = |r: &SlotRating| matches!(r.kind.as_str(), "Flask" | "Charm");
    out.sort_by(|a, b| {
        flask(a)
            .cmp(&flask(b))
            .then(a.grade.cmp(&b.grade))
            .then(a.score.partial_cmp(&b.score).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.slot.cmp(&b.slot))
    });
    out
}

/// Problemas de un grupo de gemas: nivel por debajo del máximo (en PoE2 casi ninguna lleva calidad).
#[must_use]
pub fn gem_issues(g: &GemGroup) -> Vec<String> {
    let mut out = Vec::new();
    for gem in g.gems.iter().filter(|x| x.enabled) {
        if gem.level < gem.max_level && gem.max_level > 1 {
            out.push(format!("{}: nivel {} de {}", gem.name, gem.level, gem.max_level));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn signatures_and_fits() {
        assert_eq!(
            signature("+(16-20)% to Lightning Resistance"),
            "+#% to lightning resistance"
        );
        assert_eq!(
            signature("Adds 1,000 to 40 Fire  Damage"),
            "adds # to # fire damage"
        );
        assert!(fits(
            "+18% to Lightning Resistance",
            "+(16-20)% to Lightning Resistance"
        ));
        assert!(!fits(
            "+21% to Lightning Resistance",
            "+(16-20)% to Lightning Resistance"
        ));
        assert!(fits(
            "Adds 20 to 40 Lightning Damage",
            "Adds (17-23) to (35-41) Lightning Damage"
        ));
        assert!(fits("-7% to Chaos Resistance", "-(10-5)% to Chaos Resistance"));
        assert!(!fits("+18 to maximum Life", "+(16-20)% to Lightning Resistance"));
        assert!(fits(
            "Non-Channelling Skills cost 5 less",
            "Non-Channelling Skills cost (3-6) less"
        ));
    }

    #[test]
    fn amulet_mods_get_tiers() {
        let audit = Audit::from_json(&fixtures::load("audit"));
        let amulet = audit.slot("Amulet").unwrap();
        let mods = match_mods(&amulet.explicits, &amulet.mods, audit.level);
        assert_eq!(mods.len(), 2);
        assert!(mods.iter().all(|m| m.tier.is_some()), "{mods:?}");
        assert!(
            mods.iter()
                .all(|m| m.quality.is_some_and(|q| q > 0.0 && q <= 1.0))
        );
    }

    #[test]
    fn slots_are_sorted_worst_first_with_empty_slots() {
        let audit = Audit::from_json(&fixtures::load("audit"));
        let rated = rate_slots(&audit, None);
        // Build sintética: arco, amuleto y anillo; faltan casco, guantes…
        assert_eq!(rated.first().unwrap().grade, Grade::Empty);
        assert!(
            rated
                .iter()
                .any(|r| r.slot == "Helmet" && r.grade == Grade::Empty)
        );
        assert!(
            !rated
                .iter()
                .any(|r| r.slot == "Weapon 1" && r.grade == Grade::Empty)
        );
        let filled: Vec<&SlotRating> = rated.iter().filter(|r| r.grade != Grade::Empty).collect();
        assert_eq!(filled.len(), 3);
        assert!(filled.windows(2).all(|w| w[0].grade <= w[1].grade));
        // El anillo mágico con un mod es el peor.
        assert_eq!(filled[0].slot, "Ring 1");
        let bow = rated.iter().find(|r| r.slot == "Weapon 1").unwrap();
        assert!(
            bow.dps_loss_pct > 50.0,
            "sin el arco se pierde casi todo el DPS: {}",
            bow.dps_loss_pct
        );
        assert!(rated.iter().all(|r| !r.reasons.is_empty()));
    }

    #[test]
    fn unused_mods_count_less_with_the_engine() {
        let audit = Audit::from_json(&fixtures::load("audit"));
        let ring = audit.slot("Ring 1").unwrap().clone();
        let base = fixtures::load("audit")["base"].clone();
        let mut e = crate::engine::FakeEngine::new();
        // Igual que el real con todos los mods; y sin el mod de vida tampoco cambia nada.
        e.try_mods = Box::new(move |_, _| Some(base.clone()));
        let r = rate_slot(&ring, &audit, Some(&mut e));
        assert!(r.mods.iter().all(|m| !m.used));
        assert!(
            r.reasons.iter().any(|x| x.contains("cuenta poco")),
            "{:?}",
            r.reasons
        );
    }

    #[test]
    fn gems_below_max_are_flagged() {
        let groups = GemGroup::list_from_json(&fixtures::load("gems"));
        let issues = gem_issues(&groups[0]);
        assert!(issues.iter().any(|i| i.contains("nivel 18 de 20")), "{issues:?}");
        assert!(!issues.iter().any(|i| i.contains("calidad")));
    }
}
