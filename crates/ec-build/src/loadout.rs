//! Loadout mejorado: por slot, nodo y gema, lo mejor entre lo tuyo, la guía y la propuesta, con los
//! números del motor de PoB2 (spec 007 FR-002–FR-006, FR-015; research R2, R4–R6).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::engine::{self, Engine, EngineError, LoadoutChanges, TreeVariant};
use crate::guide_pob::{GroupDump, TreeSpec};
use crate::tree::TreeData;
use crate::upgrades::{CompareRow, Proposal, compare, score};
use crate::{Audit, Stats};

/// Por debajo de esta puntuación, el cambio no merece la pena: se queda lo tuyo.
const MIN_GAIN: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Yours,
    Guide { text: String, name: String },
    Proposal(Box<Proposal>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotPick {
    pub slot: String,
    pub current: Option<String>,
    pub pick: Pick,
    pub score: f64,
    pub compare: Vec<CompareRow>,
    /// Item de la guía que aún no puedes llevar (no entra en los totales).
    pub guide_waits: Option<(String, u32)>,
}

/// Nombre («Dragon Salvation, Jungle Tiara») y nivel requerido del texto de un item.
#[must_use]
pub fn item_name_level(text: &str) -> (String, u32) {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let rare_like = lines
        .first()
        .is_some_and(|l| l.starts_with("Rarity:") && !l.contains("NORMAL") && !l.contains("MAGIC"));
    let name = match (rare_like, lines.get(1), lines.get(2)) {
        (true, Some(a), Some(b)) if !b.contains(':') => format!("{a}, {b}"),
        (_, Some(a), _) => (*a).to_owned(),
        _ => String::new(),
    };
    let level = lines
        .iter()
        .find_map(|l| {
            l.strip_prefix("LevelReq: ")
                .or_else(|| l.strip_prefix("Requires Level "))
        })
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    (name, level)
}

/// Lo mejor para cada slot entre tu item, el de la guía y la mejor propuesta ya calculada.
pub fn best_items<S: std::hash::BuildHasher>(
    audit: &Audit,
    guide_items: Option<&BTreeMap<String, String>>,
    proposals: &HashMap<String, Vec<Proposal>, S>,
    e: &mut dyn Engine,
) -> Result<Vec<SlotPick>, EngineError> {
    let base = &audit.base;
    let dps = audit.dps_stat.as_str();
    let mut slots: BTreeSet<String> = audit.slots.iter().map(|s| s.slot.clone()).collect();
    if let Some(g) = guide_items {
        slots.extend(
            g.keys()
                .filter(|k| !k.contains("Swap") && !k.starts_with("Arm") && !k.starts_with("Leg"))
                .cloned(),
        );
    }
    let mut out = Vec::new();
    for slot in slots {
        let current = audit.slot(&slot).map(|s| s.name.clone());
        let mut best = SlotPick {
            slot: slot.clone(),
            current: current.clone(),
            pick: Pick::Yours,
            score: 0.0,
            compare: Vec::new(),
            guide_waits: None,
        };
        if let Some(text) = guide_items.and_then(|g| g.get(&slot)) {
            let (name, req) = item_name_level(text);
            let same = current.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&name));
            if !same {
                if req > audit.level {
                    best.guide_waits = Some((name.clone(), req));
                } else if let Some(stats) = engine::try_item(e, &slot, text)? {
                    let s = score(base, &stats, dps);
                    if s > best.score + MIN_GAIN {
                        best.pick = Pick::Guide {
                            text: text.clone(),
                            name,
                        };
                        best.score = s;
                        best.compare = compare(base, &stats, dps);
                    }
                }
            }
        }
        if let Some(p) = proposals.get(&slot).and_then(|l| l.first())
            && p.score > best.score + MIN_GAIN
        {
            best.score = p.score;
            best.compare.clone_from(&p.compare);
            best.pick = Pick::Proposal(Box::new(p.clone()));
        }
        out.push(best);
    }
    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.slot.cmp(&b.slot))
    });
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeChange {
    pub id: u32,
    pub gain: f64,
    pub dps_pct: f64,
    pub ehp: f64,
    /// PoB2 no calcula este cambio suelto (keystones, ascendencia…).
    pub calculated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreePlan {
    pub comparable: bool,
    pub own: BTreeSet<u32>,
    /// Árbol del loadout mejorado (el de la guía recortado a tus puntos).
    pub improved: Option<TreeSpec>,
    pub add: Vec<NodeChange>,
    pub remove: Vec<NodeChange>,
    pub pending: Vec<NodeChange>,
    pub respec_points: u32,
    pub points_available: u32,
}

fn change(id: u32, base: &Stats, stats: Option<&Stats>, dps: &str) -> NodeChange {
    match stats {
        Some(s) => {
            let before = base.get(dps);
            NodeChange {
                id,
                gain: score(base, s, dps),
                dps_pct: if before > 0.0 {
                    (s.get(dps) / before - 1.0) * 100.0
                } else {
                    0.0
                },
                ehp: s.get("TotalEHP") - base.get("TotalEHP"),
                calculated: true,
            }
        }
        None => NodeChange {
            id,
            gain: 0.0,
            dps_pct: 0.0,
            ehp: 0.0,
            calculated: false,
        },
    }
}

fn by_gain(v: &mut [NodeChange]) {
    v.sort_by(|a, b| {
        b.gain
            .partial_cmp(&a.gain)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.id.cmp(&b.id))
    });
}

/// Árbol mejorado: el de la guía, recortado a los puntos de tu nivel; lo tuyo que no está, a quitar.
pub fn tree_plan(
    own: &TreeSpec,
    guide: &TreeSpec,
    tree: &TreeData,
    level: u32,
    dps: &str,
    e: &mut dyn Engine,
) -> Result<TreePlan, EngineError> {
    let own_set: BTreeSet<u32> = own.nodes.iter().map(|n| n.0).collect();
    // Misma clase; la ascendencia solo cuenta si ya tienes una (a nivel bajo aún no la hay).
    let comparable = own.class.eq_ignore_ascii_case(&guide.class)
        && (own.ascendancy.is_none() || guide.ascendancy.is_none() || guide.ascendancy == own.ascendancy);
    let (available, _) = engine::points(e, level)?;
    let mut plan = TreePlan {
        comparable,
        own: own_set.clone(),
        improved: None,
        add: Vec::new(),
        remove: Vec::new(),
        pending: Vec::new(),
        respec_points: 0,
        points_available: available,
    };
    if !comparable {
        return Ok(plan);
    }
    // Nodos de una ascendencia que no es la tuya (o si aún no tienes): fuera de la comparación.
    let foreign_asc = |id: &u32| {
        tree.nodes
            .get(id)
            .and_then(|n| n.ascendancy.as_deref())
            .is_some_and(|a| own.ascendancy.as_deref() != Some(a))
    };
    let guide_set: BTreeSet<u32> = guide
        .nodes
        .iter()
        .map(|n| n.0)
        .filter(|id| !foreign_asc(id))
        .collect();
    let mode: HashMap<u32, u8> = guide.nodes.iter().copied().collect();
    let to_add: Vec<u32> = guide_set.difference(&own_set).copied().collect();
    let to_remove: Vec<u32> = own_set.difference(&guide_set).copied().collect();
    let mut variants: Vec<TreeVariant> = to_add
        .iter()
        .map(|id| TreeVariant {
            add: vec![(*id, mode.get(id).copied().unwrap_or(0))],
            remove: Vec::new(),
        })
        .collect();
    variants.extend(to_remove.iter().map(|id| TreeVariant {
        add: Vec::new(),
        remove: vec![*id],
    }));
    let (base, results) = engine::try_tree(e, &variants)?;
    let gains: HashMap<u32, NodeChange> = to_add
        .iter()
        .chain(&to_remove)
        .zip(&results)
        .map(|(id, r)| (*id, change(*id, &base, r.as_ref(), dps)))
        .collect();
    let gain_of: HashMap<u32, f64> = gains
        .iter()
        .map(|(k, v)| (*k, if v.calculated { v.gain } else { f64::MAX / 4.0 }))
        .collect();
    let (keep, trimmed) = tree.trim_to(&guide_set, &gain_of, available);
    let mut improved = guide.clone();
    improved.nodes.retain(|(id, _)| keep.contains(id));
    // Sin la ascendencia de la guía, el loadout mejorado mantiene la tuya.
    if improved.ascendancy != own.ascendancy {
        improved.ascendancy.clone_from(&own.ascendancy);
        improved.nodes.extend(
            own.nodes
                .iter()
                .filter(|(id, _)| tree.nodes.get(id).is_some_and(|n| n.ascendancy.is_some())),
        );
    }
    plan.add = keep
        .difference(&own_set)
        .filter_map(|id| gains.get(id).copied())
        .collect();
    plan.remove = own_set
        .difference(&keep)
        .filter_map(|id| gains.get(id).copied())
        .collect();
    plan.pending = trimmed
        .iter()
        .filter(|id| !own_set.contains(id))
        .filter_map(|id| gains.get(id).copied())
        .collect();
    by_gain(&mut plan.add);
    by_gain(&mut plan.remove);
    plan.remove.reverse();
    plan.respec_points =
        u32::try_from(plan.remove.iter().filter(|c| tree.costs_point(c.id)).count()).unwrap_or(0);
    plan.improved = Some(improved);
    Ok(plan)
}

/// Una skill de la guía frente a la tuya, con sus supports como fichas de color (spec 009).
#[derive(Debug, Clone, PartialEq)]
pub struct GemPlan {
    pub skill: String,
    pub skill_attr: String,
    pub skill_id: String,
    /// Grupo de tu build (`None` si no tienes la skill).
    pub own_group: Option<u32>,
    pub chips: Vec<crate::gem_view::Chip>,
    /// Supports del Mejorado para tu grupo (`None` si no cambia nada).
    pub improved: Option<Vec<String>>,
}

fn active(groups: &[GroupDump]) -> impl Iterator<Item = &GroupDump> {
    groups
        .iter()
        .filter(|g| g.enabled && !g.from_item && g.skill().is_some())
}

/// Skills y supports de la guía frente a los tuyos, con el DPS de cada cambio (solo grupos activados
/// que no vienen de un objeto).
pub fn gem_plan(
    own: &[GroupDump],
    guide: &[GroupDump],
    e: &mut dyn Engine,
) -> Result<Vec<GemPlan>, EngineError> {
    use crate::gem_view::{self, Chip, SupportState};
    let mut out = Vec::new();
    for g in active(guide) {
        let Some(skill) = g.skill() else { continue };
        let guide_supports: Vec<&crate::guide_pob::GemDump> =
            g.gems.iter().filter(|x| x.support && x.enabled).collect();
        let mine = active(own).find(|o| {
            o.skill()
                .is_some_and(|s| s.name.eq_ignore_ascii_case(&skill.name))
        });
        let Some(mine) = mine else {
            out.push(GemPlan {
                skill: skill.name.clone(),
                skill_attr: skill.attr.clone(),
                skill_id: skill.id.clone(),
                own_group: None,
                chips: guide_supports
                    .iter()
                    .map(|x| Chip {
                        name: x.name.clone(),
                        gem_id: x.id.clone(),
                        attr: x.attr.clone(),
                        state: SupportState::Missing,
                        guide: None,
                        dps_pct: None,
                    })
                    .collect(),
                improved: None,
            });
            continue;
        };
        let own_supports: Vec<(usize, &crate::guide_pob::GemDump)> = mine
            .gems
            .iter()
            .enumerate()
            .filter(|(_, x)| x.support)
            .map(|(i, x)| (i + 1, x))
            .collect();
        let p = gem_view::plan(own_supports, guide_supports, mine.gems.len());
        let mut dps = Vec::new();
        if !p.variants.is_empty() {
            let (base, results) = engine::try_supports(e, mine.index, &p.variants)?;
            let before = base.get("CombinedDPS");
            dps = results
                .into_iter()
                .map(|r| {
                    r.filter(|_| before > 0.0)
                        .map(|s| (s.get("CombinedDPS") / before - 1.0) * 100.0)
                })
                .collect();
        }
        let chips = p.chips(&dps);
        out.push(GemPlan {
            skill: skill.name.clone(),
            skill_attr: skill.attr.clone(),
            skill_id: skill.id.clone(),
            own_group: Some(mine.index),
            improved: gem_view::improved(&chips),
            chips,
        });
    }
    Ok(out)
}

/// Cambios del loadout mejorado para calcular sus totales.
#[must_use]
pub fn improved_changes(items: &[SlotPick], tree: Option<&TreePlan>, gems: &[GemPlan]) -> LoadoutChanges {
    let mut c = LoadoutChanges::default();
    for p in items {
        if let Pick::Guide { text, .. } = &p.pick {
            c.items.insert(p.slot.clone(), text.clone());
        }
    }
    c.tree = tree.and_then(|t| t.improved.clone());
    for g in gems {
        if let (Some(group), Some(list)) = (g.own_group, &g.improved) {
            c.supports.insert(group, list.clone());
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FakeEngine;
    use crate::fixtures;
    use crate::gem_view::SupportState;
    use serde_json::json;

    #[test]
    fn item_text_name_and_level() {
        let (n, l) =
            item_name_level("Rarity: RARE\nDragon Salvation\nJungle Tiara\nLevelReq: 59\nItem Level: 64");
        assert_eq!((n.as_str(), l), ("Dragon Salvation, Jungle Tiara", 59));
        let (n, l) = item_name_level("Rarity: UNIQUE\nGlowswarm\nLazuli Ring\nRequires Level 40");
        assert_eq!((n.as_str(), l), ("Glowswarm, Lazuli Ring", 40));
        assert_eq!(
            item_name_level("Rarity: MAGIC\nHale Ring of Fire\nLevelReq: 3").0,
            "Hale Ring of Fire"
        );
    }

    #[test]
    fn best_of_three_per_slot() {
        // try_item: el amuleto de la guía da +500 EHP; el anillo, nada.
        struct E(serde_json::Value);
        impl Engine for E {
            fn request(
                &mut self,
                req: &serde_json::Value,
                _: std::time::Duration,
            ) -> Result<serde_json::Value, EngineError> {
                let mut s = self.0.clone();
                if req["slot"] == "Amulet" {
                    s["TotalEHP"] = json!(s["TotalEHP"].as_f64().unwrap() + 500.0);
                }
                Ok(json!({"ok": true, "stats": s}))
            }
        }
        let raw = fixtures::load("audit");
        let audit = Audit::from_json(&raw);
        let mut guide = BTreeMap::new();
        guide.insert(
            "Amulet".to_owned(),
            "Rarity: RARE\nGuide Amulet\nAzure Amulet\nLevelReq: 40".to_owned(),
        );
        guide.insert(
            "Ring 1".to_owned(),
            "Rarity: RARE\nGuide Ring\nLazuli Ring\nLevelReq: 99".to_owned(),
        );
        let mut real = E(raw["base"].clone());
        let picks = best_items(&audit, Some(&guide), &HashMap::new(), &mut real).unwrap();
        let amulet = picks.iter().find(|p| p.slot == "Amulet").unwrap();
        assert!(matches!(&amulet.pick, Pick::Guide { name, .. } if name == "Guide Amulet, Azure Amulet"));
        assert!(amulet.score > 50.0);
        let ring = picks.iter().find(|p| p.slot == "Ring 1").unwrap();
        assert_eq!(ring.pick, Pick::Yours);
        assert_eq!(ring.guide_waits, Some(("Guide Ring, Lazuli Ring".to_owned(), 99)));
        assert_eq!(picks[0].slot, "Amulet", "primero lo que más gana");
    }

    #[test]
    fn gem_plan_finds_missing_extra_and_tiers() {
        let g = |skill: &str, sup: &[&str]| {
            let mut gems =
                vec![json!({"name": skill, "id": skill, "support": false, "level": 20, "enabled": true})];
            gems.extend(sup.iter().map(
                |s| json!({"name": s, "id": format!("id:{s}"), "support": true, "level": 1, "enabled": true}),
            ));
            json!({"index": 1, "enabled": true, "from_item": false, "gems": gems})
        };
        let own = crate::guide_pob::groups_from_json(&json!([g(
            "Spark",
            &["Lightning Mastery", "Overabundance I"]
        )]));
        let guide = crate::guide_pob::groups_from_json(&json!([
            g("Spark", &["Overabundance II", "Controlled Destruction"]),
            g("Comet", &[])
        ]));
        // Variantes: Overabundance I→II (+10 %); Lightning Mastery→Controlled Destruction (+20 %);
        // añadir Controlled Destruction (+5 %); quitar Lightning Mastery (−10 %).
        let mut e = FakeEngine::new();
        e.replies.insert("try_supports".into(), json!({"ok": true, "base": {"CombinedDPS": 100.0}, "results": [{"CombinedDPS": 110.0}, {"CombinedDPS": 120.0}, {"CombinedDPS": 105.0}, {"CombinedDPS": 90.0}]}));
        let plan = gem_plan(&own, &guide, &mut e).unwrap();
        assert_eq!(plan.len(), 2);
        let s = &plan[0];
        let st: Vec<(SupportState, &str)> = s.chips.iter().map(|c| (c.state, c.name.as_str())).collect();
        assert_eq!(
            st,
            [
                (SupportState::Swap, "Lightning Mastery"),
                (SupportState::LowerTier, "Overabundance I"),
            ]
        );
        assert!((s.chips[0].dps_pct.unwrap() - 20.0).abs() < 1e-9);
        assert_eq!(plan[1].own_group, None);
        let changes = improved_changes(&[], None, &plan);
        assert_eq!(
            changes.supports.get(&1).unwrap(),
            &[
                "id:Controlled Destruction".to_owned(),
                "id:Overabundance II".to_owned()
            ]
        );
    }
}
