//! Propuestas de mejora por slot con el antes→después que calcula PoB2 (spec 006 FR-006, FR-007).
//! Port de `item_upgrades.py` de Path of Assistant (MIT): todos los números salen de
//! `poa_try_mods`; lo único propio es la puntuación, que pesa daño, supervivencia, resistencias
//! que faltan y velocidad.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::engine::{self, Engine, EngineError};
use crate::rating::families;
use crate::trade_spec::{TradeSpec, trade_spec};
use crate::{Audit, AuditSlot, PossibleMod, RESIST_CAP, Stats};

const RESISTS: [(&str, f64); 4] = [
    ("FireResist", 0.3),
    ("ColdResist", 0.3),
    ("LightningResist", 0.3),
    ("ChaosResist", 0.15),
];
const MOVE_SPEED_WEIGHT: f64 = 1.0;
/// Un objetivo que se puede encontrar: cuatro mods buenos.
const TARGET_MODS: usize = 4;
const MAX_PER_TYPE: usize = 3;
const CANDIDATES_KEPT: usize = 15;
const MIN_GAIN: f64 = 3.0;
const LOOKAHEAD_LEVELS: u32 = 5;
/// Esperar solo merece la pena si mejora claramente lo de ahora.
const WAIT_FACTOR: f64 = 1.25;
const WAIT_MIN_EXTRA: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalKind {
    /// Un tier por debajo del mejor llevable (lo que propone Path of Assistant).
    Affordable,
    /// El mejor tier que puede llevar ahora.
    TopNow,
    /// El mejor dentro de unos niveles, si mejora claramente: «espera al nivel N».
    Later,
}

impl ProposalKind {
    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Affordable => "Asequible",
            Self::TopNow => "Lo mejor ahora",
            Self::Later => "Dentro de unos niveles",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetMod {
    pub prefix: bool,
    pub lines: Vec<String>,
    pub level: u32,
    /// Lo que suma a la puntuación al añadirlo.
    pub gain: f64,
}

/// Fila del antes→después.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareRow {
    pub label: &'static str,
    pub now: f64,
    pub target: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub slot: String,
    pub kind: ProposalKind,
    pub mods: Vec<TargetMod>,
    /// Nivel de personaje que pide el mod más exigente.
    pub required_level: u32,
    /// «Espera al nivel N» (solo en `Later`).
    pub wait_until: Option<u32>,
    pub score: f64,
    pub after: Stats,
    pub compare: Vec<CompareRow>,
    pub trade: TradeSpec,
}

fn res(s: &Stats, key: &str) -> f64 {
    // Una resistencia que no importa cuenta como en el tope.
    if s.ignores(key) {
        RESIST_CAP
    } else {
        s.get(key).min(RESIST_CAP)
    }
}

/// Cuánto mejor es `stats` que `base`: % DPS + % EHP + resistencias que faltan + velocidad.
#[must_use]
pub fn score(base: &Stats, stats: &Stats, dps_stat: &str) -> f64 {
    let mut total = 0.0;
    for key in [dps_stat, "TotalEHP"] {
        if base.get(key) > 0.0 {
            total += (stats.get(key) / base.get(key) - 1.0) * 100.0;
        }
    }
    for (key, w) in RESISTS {
        total += (res(stats, key) - res(base, key)) * w;
    }
    total + (stats.get("MovementSpeedMod") - base.get("MovementSpeedMod")) * 100.0 * MOVE_SPEED_WEIGHT
}

/// Un tier de cada mod: `below_best` tiers por debajo del mejor que puede llevar a `level`.
#[must_use]
pub fn wearable_mods(mods: &[PossibleMod], level: u32, below_best: usize) -> Vec<PossibleMod> {
    let mut out = Vec::new();
    for family in families(mods).values() {
        let mut wearable: Vec<&&PossibleMod> =
            family.iter().filter(|m| m.required_level() <= level).collect();
        wearable.sort_by(|a, b| b.level.cmp(&a.level).then(a.id.cmp(&b.id)));
        if !wearable.is_empty() {
            out.push((*wearable[below_best.min(wearable.len() - 1)]).clone());
        }
    }
    out
}

fn rolled(m: &PossibleMod) -> Vec<String> {
    m.lines.iter().map(|l| format!("{{range:0.5}}{l}")).collect()
}

/// Añade una y otra vez el mod que más ayuda, para contar los que se refuerzan entre sí.
fn build_target(
    slot: &str,
    mods: &[PossibleMod],
    base: &Stats,
    dps_stat: &str,
    engine: &mut dyn Engine,
    cancel: &AtomicBool,
) -> Result<Option<(Vec<TargetMod>, Stats)>, EngineError> {
    let mut picked: Vec<(PossibleMod, f64)> = Vec::new();
    let mut stats: Option<Stats> = None;
    let mut current: Option<f64> = None;
    let mut left: Vec<PossibleMod> = mods.to_vec();
    while !left.is_empty() && picked.len() < TARGET_MODS {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let chosen: Vec<String> = picked.iter().flat_map(|(m, _)| rolled(m)).collect();
        let mut variants: Vec<Vec<String>> = left
            .iter()
            .map(|m| chosen.iter().cloned().chain(rolled(m)).collect())
            .collect();
        if current.is_none() {
            variants.push(Vec::new());
        }
        let results = engine::try_mods(engine, slot, &variants)?;
        if current.is_none() {
            let Some(Some(empty)) = results.last() else {
                return Ok(None);
            };
            current = Some(score(base, empty, dps_stat));
            stats = Some(empty.clone());
        }
        let cur = current.unwrap_or(0.0);
        let mut ranked: Vec<(f64, usize)> = results[..left.len()]
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.as_ref().map(|r| (score(base, r, dps_stat) - cur, i)))
            .filter(|(g, _)| *g > 0.05)
            .collect();
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });
        let Some(&(gain, best)) = ranked.first() else {
            break;
        };
        let chosen_mod = left[best].clone();
        current = Some(cur + gain);
        stats.clone_from(&results[best]);
        let full: Vec<bool> = [true, false]
            .into_iter()
            .filter(|p| {
                picked.iter().filter(|(m, _)| m.prefix == *p).count() + usize::from(chosen_mod.prefix == *p)
                    >= MAX_PER_TYPE
            })
            .collect();
        let group = chosen_mod.group.clone();
        picked.push((chosen_mod, (gain * 10.0).round() / 10.0));
        left = ranked
            .iter()
            .take(CANDIDATES_KEPT + 1)
            .map(|(_, i)| left[*i].clone())
            .filter(|m| m.group != group && !full.contains(&m.prefix))
            .collect();
    }
    Ok(match (picked.is_empty(), stats) {
        (false, Some(s)) => Some((
            picked
                .into_iter()
                .map(|(m, gain)| TargetMod {
                    prefix: m.prefix,
                    lines: m.lines,
                    level: m.level,
                    gain,
                })
                .collect(),
            s,
        )),
        _ => None,
    })
}

const COMPARE: [(&str, &str); 8] = [
    ("TotalEHP", "EHP"),
    ("Life", "Vida"),
    ("EnergyShield", "Escudo de energía"),
    ("Ward", "Runic Ward"),
    ("FireResist", "Res. fuego"),
    ("ColdResist", "Res. frío"),
    ("LightningResist", "Res. rayo"),
    ("ChaosResist", "Res. caos"),
];

#[must_use]
pub fn compare(base: &Stats, stats: &Stats, dps_stat: &str) -> Vec<CompareRow> {
    let mut rows = Vec::new();
    for (key, label) in std::iter::once((dps_stat, "DPS")).chain(COMPARE) {
        let (now, then) = (base.get(key).round(), stats.get(key).round());
        if (now - then).abs() > f64::EPSILON && !(base.ignores(key) && stats.ignores(key)) {
            rows.push(CompareRow {
                label,
                now,
                target: then,
            });
        }
    }
    let (now, then) = (
        (base.get("MovementSpeedMod") * 100.0).round(),
        (stats.get("MovementSpeedMod") * 100.0).round(),
    );
    if (now - then).abs() > f64::EPSILON {
        rows.push(CompareRow {
            label: "Velocidad %",
            now,
            target: then,
        });
    }
    rows
}

fn required_level(mods: &[TargetMod]) -> u32 {
    mods.iter().map(|m| m.level * 4 / 5).max().unwrap_or(1).max(1)
}

/// Hasta 3 propuestas para `slot`, la mejor primero. Vacío si el slot no admite mejoras
/// (único, frasco o charm, o sin mods posibles) o si ninguna mejora de verdad.
pub fn proposals(
    audit: &Audit,
    slot: &str,
    engine: &mut dyn Engine,
    cancel: &AtomicBool,
) -> Result<Vec<Proposal>, EngineError> {
    let Some(entry) = audit.slot(slot) else {
        return Ok(Vec::new());
    };
    if !upgradable(entry) {
        return Ok(Vec::new());
    }
    let base = &audit.base;
    let dps = audit.dps_stat.as_str();
    let level = audit.level;
    let mut out: Vec<Proposal> = Vec::new();
    let make = |kind: ProposalKind,
                mods: Vec<PossibleMod>,
                engine: &mut dyn Engine|
     -> Result<Option<Proposal>, EngineError> {
        let Some((picked, after)) = build_target(slot, &mods, base, dps, engine, cancel)? else {
            return Ok(None);
        };
        let s = score(base, &after, dps);
        let req = required_level(&picked);
        Ok(Some(Proposal {
            slot: slot.to_owned(),
            kind,
            trade: trade_spec(&entry.kind, &picked, req.max(level)),
            wait_until: (kind == ProposalKind::Later && req > level).then_some(req),
            required_level: req,
            score: (s * 10.0).round() / 10.0,
            compare: compare(base, &after, dps),
            after,
            mods: picked,
        }))
    };
    if let Some(p) = make(
        ProposalKind::Affordable,
        wearable_mods(&entry.mods, level, 1),
        engine,
    )? && p.score >= MIN_GAIN
    {
        out.push(p);
    }
    let now_mods = wearable_mods(&entry.mods, level, 0);
    let later_mods = wearable_mods(&entry.mods, level + LOOKAHEAD_LEVELS, 0);
    let top = make(ProposalKind::TopNow, now_mods.clone(), engine)?;
    let top_score = top.as_ref().map_or(0.0, |p| p.score);
    if let Some(p) = top
        && p.score >= MIN_GAIN
        && !out.iter().any(|o| o.mods == p.mods)
    {
        out.push(p);
    }
    if later_mods != now_mods
        && let Some(p) = make(ProposalKind::Later, later_mods, engine)?
        && p.wait_until.is_some()
        && p.score >= top_score * WAIT_FACTOR
        && p.score - top_score >= WAIT_MIN_EXTRA
    {
        out.push(p);
    }
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

/// Si tiene sentido buscarle mejoras con mods sueltos.
#[must_use]
pub fn upgradable(s: &AuditSlot) -> bool {
    !s.is_flask_or_charm() && !s.is_unique() && !s.mods.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FakeEngine;
    use crate::fixtures;
    use serde_json::{Value, json};

    /// Motor falso: parte de la build base y suma lo que dicen las líneas (vida y resistencias).
    fn fake() -> (Audit, FakeEngine) {
        let raw = fixtures::load("audit");
        let audit = Audit::from_json(&raw);
        let base = raw["base"].clone();
        let mut e = FakeEngine::new();
        e.try_mods = Box::new(move |_slot, lines| {
            let mut s = base.clone();
            // El amuleto de la build da +60 vida y +30 % fuego: el «bare» los quita.
            s["Life"] = json!(s["Life"].as_f64().unwrap() - 60.0);
            s["FireResist"] = json!(s["FireResist"].as_f64().unwrap() - 30.0);
            for l in lines {
                let l = l.trim_start_matches("{range:0.5}");
                let n = first_number(l);
                let add = |s: &mut Value, k: &str, v: f64| s[k] = json!(s[k].as_f64().unwrap_or(0.0) + v);
                if l.contains("to maximum Life") && !l.contains('%') {
                    add(&mut s, "Life", n);
                    add(&mut s, "TotalEHP", n * 0.7);
                } else if l.contains("to Fire Resistance") {
                    add(&mut s, "FireResist", n);
                } else if l.contains("to Cold Resistance") {
                    add(&mut s, "ColdResist", n);
                } else if l.contains("to Lightning Resistance") {
                    add(&mut s, "LightningResist", n);
                }
            }
            Some(s)
        });
        (audit, e)
    }

    fn first_number(l: &str) -> f64 {
        // «+(16-20)%» → 18
        let nums: Vec<f64> = l
            .split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect();
        if l.contains('(') && nums.len() >= 2 {
            f64::midpoint(nums[0], nums[1])
        } else {
            nums.first().copied().unwrap_or(0.0)
        }
    }

    #[test]
    fn score_counts_missing_resistance() {
        let base = Stats::from_json(&json!({"CombinedDPS": 100.0, "TotalEHP": 1000.0, "FireResist": 40.0}));
        let better = Stats::from_json(&json!({"CombinedDPS": 110.0, "TotalEHP": 1000.0, "FireResist": 80.0}));
        // +10 % DPS + 35 puntos hasta el tope × 0,3
        assert!((score(&base, &better, "CombinedDPS") - (10.0 + 35.0 * 0.3)).abs() < 1e-9);
        let ci = Stats::from_json(
            &json!({"CombinedDPS": 100.0, "TotalEHP": 1000.0, "ChaosResist": 0.0, "IgnoredResists": ["ChaosResist"]}),
        );
        assert!(score(&ci, &ci, "CombinedDPS").abs() < 1e-9);
    }

    #[test]
    fn amulet_proposals_fill_resistances_and_are_deterministic() {
        let (audit, mut e) = fake();
        let cancel = AtomicBool::new(false);
        let a = proposals(&audit, "Amulet", &mut e, &cancel).unwrap();
        assert!(!a.is_empty() && a.len() <= 3);
        let best = &a[0];
        assert!(best.mods.len() <= TARGET_MODS);
        assert!(best.mods.iter().filter(|m| m.prefix).count() <= MAX_PER_TYPE);
        // A esta build le faltan las tres resistencias: la propuesta las sube.
        let res_mods = best
            .mods
            .iter()
            .filter(|m| m.lines.iter().any(|l| l.contains("Resistance")))
            .count();
        assert!(res_mods >= 2, "{:?}", best.mods);
        assert!(
            best.compare
                .iter()
                .any(|r| r.label.starts_with("Res.") && r.target > r.now)
        );
        assert!(a.windows(2).all(|w| w[0].score >= w[1].score));
        let (audit2, mut e2) = fake();
        let b = proposals(&audit2, "Amulet", &mut e2, &cancel).unwrap();
        assert_eq!(a, b, "misma build, mismas propuestas");
    }

    #[test]
    fn cancel_stops_the_search() {
        let (audit, mut e) = fake();
        let cancel = AtomicBool::new(true);
        assert_eq!(proposals(&audit, "Amulet", &mut e, &cancel).unwrap().len(), 0);
        assert_eq!(e.calls.len(), 0);
    }

    #[test]
    fn later_proposal_waits_for_level() {
        let (mut audit, mut e) = fake();
        audit.level = 20;
        let cancel = AtomicBool::new(false);
        let a = proposals(&audit, "Amulet", &mut e, &cancel).unwrap();
        for p in &a {
            match p.kind {
                ProposalKind::Later => assert!(p.wait_until.is_some_and(|l| l > 20 && l <= 25)),
                _ => assert!(p.required_level <= 20, "{p:?}"),
            }
        }
    }

    #[test]
    fn flasks_and_uniques_get_none() {
        let (mut audit, mut e) = fake();
        audit.slots[0].kind = "Flask".to_owned();
        let slot = audit.slots[0].slot.clone();
        assert_eq!(
            proposals(&audit, &slot, &mut e, &AtomicBool::new(false))
                .unwrap()
                .len(),
            0
        );
    }
}
