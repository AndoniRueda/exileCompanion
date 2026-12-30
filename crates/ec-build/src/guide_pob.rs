//! Guía como build de PoB2 (código de Mobalytics o XML): sus etapas con items, árbol y gemas,
//! volcadas por el motor (spec 007 FR-007, FR-005a; research R3).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::engine::{self, Engine, EngineError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSpec {
    pub id: i64,
    pub title: String,
    pub class: String,
    pub ascendancy: Option<String>,
    pub version: String,
    /// (nodo, modo de weapon set; 0 = normal).
    pub nodes: Vec<(u32, u8)>,
    /// Nodo de atributo → opción elegida (`dn`).
    pub overrides: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GemDump {
    pub name: String,
    pub id: String,
    pub support: bool,
    pub level: u32,
    pub enabled: bool,
    /// Atributo dominante: "str", "dex", "int" o "" (círculo de color).
    pub attr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDump {
    pub index: u32,
    pub enabled: bool,
    pub from_item: bool,
    pub gems: Vec<GemDump>,
}

impl GroupDump {
    /// La gema activa del grupo (la primera que no es soporte).
    #[must_use]
    pub fn skill(&self) -> Option<&GemDump> {
        self.gems.iter().find(|g| !g.support)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideDump {
    pub item_sets: Vec<(String, BTreeMap<String, String>)>,
    pub trees: Vec<TreeSpec>,
    pub skill_sets: Vec<(String, Vec<GroupDump>)>,
    /// Skill principal de la guía (PoB2), si la marca.
    pub main_skill: Option<String>,
}

/// Una etapa: un conjunto de equipo, un árbol y un conjunto de habilidades.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage<'a> {
    pub title: String,
    pub items: Option<&'a BTreeMap<String, String>>,
    pub tree: Option<&'a TreeSpec>,
    pub groups: Option<&'a [GroupDump]>,
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()
}

#[must_use]
pub fn tree_from_json(t: &Value) -> TreeSpec {
    TreeSpec {
        id: t.get("id").and_then(Value::as_i64).unwrap_or(0),
        title: text(t, "title"),
        class: text(t, "class"),
        ascendancy: t.get("ascendancy").and_then(Value::as_str).map(str::to_owned),
        version: text(t, "version"),
        nodes: t.get("nodes").and_then(Value::as_array).map_or_default(|a| {
            a.iter()
                .filter_map(|n| {
                    let id = u32::try_from(n.get("id")?.as_u64()?).ok()?;
                    let mode = n
                        .get("mode")
                        .and_then(Value::as_u64)
                        .and_then(|m| u8::try_from(m).ok())
                        .unwrap_or(0);
                    Some((id, mode))
                })
                .collect()
        }),
        overrides: t.get("overrides").and_then(Value::as_object).map_or_default(|o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        }),
    }
}

#[must_use]
pub fn groups_from_json(v: &Value) -> Vec<GroupDump> {
    v.as_array().map_or_default(|a| {
        a.iter()
            .map(|g| GroupDump {
                index: g
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
                enabled: g.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                from_item: g.get("from_item").and_then(Value::as_bool).unwrap_or(false),
                gems: g.get("gems").and_then(Value::as_array).map_or_default(|l| {
                    l.iter()
                        .map(|x| GemDump {
                            name: text(x, "name"),
                            id: text(x, "id"),
                            support: x.get("support").and_then(Value::as_bool).unwrap_or(false),
                            level: x
                                .get("level")
                                .and_then(Value::as_u64)
                                .and_then(|n| u32::try_from(n).ok())
                                .unwrap_or(0),
                            enabled: x.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                            attr: text(x, "attr"),
                        })
                        .collect()
                }),
            })
            .collect()
    })
}

impl GuideDump {
    #[must_use]
    pub fn from_json(v: &Value) -> Self {
        let arr = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        Self {
            item_sets: arr("item_sets")
                .iter()
                .map(|s| {
                    let slots = s.get("slots").and_then(Value::as_object).map_or_default(|o| {
                        o.iter()
                            .filter_map(|(k, t)| Some((k.clone(), t.as_str()?.to_owned())))
                            .collect()
                    });
                    (text(s, "title"), slots)
                })
                .collect(),
            trees: arr("trees").iter().map(tree_from_json).collect(),
            skill_sets: arr("skill_sets")
                .iter()
                .map(|s| {
                    (
                        text(s, "title"),
                        groups_from_json(s.get("groups").unwrap_or(&Value::Null)),
                    )
                })
                .collect(),
            main_skill: v.get("main_skill").and_then(Value::as_str).map(str::to_owned),
        }
    }

    /// Etapas emparejando por título (o por posición si no coincide) a partir de la lista más larga.
    #[must_use]
    pub fn stages(&self) -> Vec<Stage<'_>> {
        let item_titles: Vec<&str> = self.item_sets.iter().map(|s| s.0.as_str()).collect();
        let tree_titles: Vec<&str> = self.trees.iter().map(|t| t.title.as_str()).collect();
        let skill_titles: Vec<&str> = self.skill_sets.iter().map(|s| s.0.as_str()).collect();
        let primary = [&item_titles, &tree_titles, &skill_titles]
            .into_iter()
            .max_by_key(|l| l.len())
            .cloned()
            .unwrap_or_default();
        let pick = |titles: &[&str], i: usize, title: &str| -> Option<usize> {
            titles
                .iter()
                .position(|t| t.eq_ignore_ascii_case(title))
                .or_else(|| (!titles.is_empty()).then(|| i.min(titles.len() - 1)))
        };
        primary
            .iter()
            .enumerate()
            .map(|(i, title)| Stage {
                title: (*title).to_owned(),
                items: pick(&item_titles, i, title).map(|j| &self.item_sets[j].1),
                tree: pick(&tree_titles, i, title).map(|j| &self.trees[j]),
                groups: pick(&skill_titles, i, title).map(|j| self.skill_sets[j].1.as_slice()),
            })
            .collect()
    }

    /// Etapa sugerida por el nivel.
    /// Skill principal de la guía en la etapa `i`: la que marca PoB2 si está en esa etapa; si no, la
    /// del grupo con más supports (las guías enlazan más la skill con la que se juega).
    #[must_use]
    pub fn main_skill_for(&self, i: usize) -> Option<String> {
        let stages = self.stages();
        let groups = stages.get(i)?.groups?;
        let skills = || {
            groups
                .iter()
                .filter(|g| g.enabled && !g.from_item)
                .filter_map(|g| Some((g, g.skill()?)))
        };
        if let Some(m) = &self.main_skill
            && skills().any(|(_, s)| s.name.eq_ignore_ascii_case(m))
        {
            return Some(m.clone());
        }
        skills()
            .max_by_key(|(g, _)| {
                (
                    g.gems.iter().filter(|x| x.support && x.enabled).count(),
                    std::cmp::Reverse(g.index),
                )
            })
            .map(|(_, s)| s.name.clone())
    }

    #[must_use]
    pub fn suggest(&self, level: u32) -> usize {
        let stages = self.stages();
        let names: Vec<&str> = stages.iter().map(|s| s.title.as_str()).collect();
        crate::guide::suggest_by_names(&names, level)
    }
}

/// Carga la guía en el motor, vuelca sus etapas y vuelve a cargar la build propia (`own_xml`).
pub fn guide_dump(e: &mut dyn Engine, guide_xml: &str, own_xml: &str) -> Result<GuideDump, EngineError> {
    engine::load(e, guide_xml)?;
    let dump = engine::guide_dump(e);
    // Pase lo que pase, el motor vuelve a tener la build del jugador.
    let back = engine::load(e, own_xml);
    let dump = dump?;
    back?;
    Ok(dump)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dump() -> GuideDump {
        GuideDump::from_json(&json!({
            "item_sets": [{"title": "Act 1", "slots": {"Helmet": "Rarity: RARE\nA\nB"}}, {"title": "Endgame - Spark", "slots": {}}],
            "trees": [
                {"id": 1, "title": "Act 1", "class": "Sorceress", "version": "1_0", "nodes": [{"id": 10, "mode": 0}], "overrides": {}},
                {"id": 2, "title": "Act 3", "class": "Sorceress", "version": "1_0", "nodes": [{"id": 10, "mode": 0}, {"id": 11, "mode": 1}], "overrides": {"11": "+5 Int"}},
                {"id": 3, "title": "Endgame - Spark", "class": "Sorceress", "ascendancy": "Stormweaver", "version": "1_0", "nodes": [], "overrides": {}}
            ],
            "skill_sets": [{"title": "Act 1", "groups": [{"index": 1, "enabled": true, "gems": [{"name": "Spark", "id": "Spark", "support": false, "level": 1, "enabled": true}]}]}]
        }))
    }

    #[test]
    fn stages_pair_by_title_then_position() {
        let d = dump();
        let st = d.stages();
        assert_eq!(st.len(), 3, "manda la lista más larga (árboles)");
        assert_eq!(st[1].title, "Act 3");
        assert!(
            st[1].items.is_some_and(BTreeMap::is_empty),
            "sin título igual: la posición 1"
        );
        assert_eq!(st[2].items.map(BTreeMap::len), Some(0));
        assert_eq!(
            st[0].items.and_then(|i| i.get("Helmet")).map(String::as_str),
            Some("Rarity: RARE\nA\nB")
        );
        assert_eq!(st[1].tree.unwrap().nodes, [(10, 0), (11, 1)]);
        assert_eq!(
            st[1].tree.unwrap().overrides.get("11").map(String::as_str),
            Some("+5 Int")
        );
        assert_eq!(st[2].groups.unwrap()[0].skill().unwrap().name, "Spark");
        assert_eq!(d.suggest(85), 2);
        assert_eq!(d.suggest(5), 0);
    }
}
