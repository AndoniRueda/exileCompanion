//! Mejoras de build con el motor de Path of Building 2 del usuario (spec 006).
//!
//! - [`engine`]: cliente del proceso del motor (`--pob-worker`) y un motor falso para los tests.
//! - [`worker`] y `lua`: el propio proceso del motor (PoB2 sin interfaz).
//! - [`pob`]: instalación de PoB2, builds guardadas y códigos de PoB.
//! - [`rating`], [`upgrades`] y [`trade_spec`]: valoración, propuestas y búsqueda de trade,
//!   portadas de Path of Assistant (MIT).
//! - [`guide`]: guías `.build` del planificador del juego y desviaciones.
//!
//! Nada de este crate hace peticiones de red.

pub mod budget;
pub mod character;
pub mod engine;
pub mod gem_view;
pub mod guide;
pub mod guide_pob;
pub mod listing;
pub mod loadout;
#[cfg(windows)]
mod lua;
pub mod pob;
pub mod rating;
pub mod tooltip;
pub mod trade_spec;
pub mod tree;
pub mod tree_art;
pub mod upgrades;
#[cfg(windows)]
pub mod worker;

use std::collections::BTreeMap;

use serde_json::Value;

/// Argumento que arranca el exe como proceso del motor de PoB2.
#[must_use]
pub const fn worker_flag() -> &'static str {
    "--pob-worker"
}

/// Tope normal de resistencias elementales.
pub const RESIST_CAP: f64 = 75.0;

/// Números de PoB2 para una build o una variante (`pickStats` de `headless.lua`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub values: BTreeMap<String, f64>,
    /// Resistencias que PoB2 dice que no importan (Chaos Inoculation…): `"ChaosResist"`.
    pub ignored: Vec<String>,
}

impl Stats {
    #[must_use]
    pub fn from_json(v: &Value) -> Self {
        let mut values = BTreeMap::new();
        let mut ignored = Vec::new();
        if let Some(map) = v.as_object() {
            for (k, val) in map {
                if let Some(n) = val.as_f64().filter(|n| n.is_finite()) {
                    values.insert(k.clone(), n);
                } else if k == "IgnoredResists" {
                    ignored = strings(val);
                }
            }
        }
        Self { values, ignored }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> f64 {
        self.values.get(key).copied().unwrap_or(0.0)
    }

    #[must_use]
    pub fn ignores(&self, key: &str) -> bool {
        self.ignored.iter().any(|k| k == key)
    }
}

/// Lista de textos de un valor JSON (PoB2 entrega las tablas vacías como `[]` o `{}`).
#[must_use]
pub fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map_or_default(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// Un conjunto de PoB2 (equipo, habilidades o árbol).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetRef {
    pub id: i64,
    pub title: String,
    pub active: bool,
}

fn sets(v: &Value, k: &str) -> Vec<SetRef> {
    v.get(k).and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .map(|s| SetRef {
                id: s.get("id").and_then(Value::as_i64).unwrap_or(0),
                title: text(s, "title"),
                active: s.get("active").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect()
    })
}

/// Personaje de la build cargada.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Character {
    pub class: String,
    pub ascendancy: Option<String>,
    pub level: u8,
    pub main_skill: Option<String>,
    pub item_sets: Vec<SetRef>,
    pub skill_sets: Vec<SetRef>,
    pub tree_specs: Vec<SetRef>,
}

impl Character {
    #[must_use]
    pub fn from_json(v: &Value) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let level = num(v, "level").clamp(1.0, 100.0) as u8;
        Self {
            class: text(v, "class"),
            ascendancy: v.get("ascendancy").and_then(Value::as_str).map(str::to_owned),
            level,
            main_skill: v.get("main_skill").and_then(Value::as_str).map(str::to_owned),
            item_sets: sets(v, "item_sets"),
            skill_sets: sets(v, "skill_sets"),
            tree_specs: sets(v, "tree_specs"),
        }
    }
}

/// Prefijo o sufijo que puede salir en la base de un item (`rollableMods`).
#[derive(Debug, Clone, PartialEq)]
pub struct PossibleMod {
    pub id: String,
    pub prefix: bool,
    pub group: String,
    pub affix: String,
    pub level: u32,
    pub lines: Vec<String>,
}

impl PossibleMod {
    /// Nivel de personaje para llevar un item con este mod: 80 % del nivel del mod, como en PoB2.
    #[must_use]
    pub fn required_level(&self) -> u32 {
        self.level * 4 / 5
    }

    #[must_use]
    pub fn kind(&self) -> &'static str {
        if self.prefix { "Prefix" } else { "Suffix" }
    }
}

/// Un slot equipado según `poa_audit`.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditSlot {
    pub slot: String,
    pub name: String,
    pub rarity: String,
    /// Tipo de item de PoB2: "Amulet", "Ring", "Flask", "Charm", "Staff"…
    pub kind: String,
    pub item_level: u32,
    pub explicits: Vec<String>,
    /// Ordenados por id para que el resultado no dependa del orden de `pairs` en Lua.
    pub mods: Vec<PossibleMod>,
    pub without: Option<Stats>,
}

impl AuditSlot {
    #[must_use]
    pub fn is_unique(&self) -> bool {
        matches!(self.rarity.to_ascii_uppercase().as_str(), "UNIQUE" | "RELIC")
    }

    /// Frascos y charms: PoB2 no los cuenta siempre activos, así que no se calculan mejoras.
    #[must_use]
    pub fn is_flask_or_charm(&self) -> bool {
        matches!(self.kind.as_str(), "Flask" | "Charm")
    }
}

/// Resultado de `poa_audit`.
#[derive(Debug, Clone, PartialEq)]
pub struct Audit {
    pub level: u32,
    pub dps_stat: String,
    pub base: Stats,
    pub slots: Vec<AuditSlot>,
}

impl Audit {
    #[must_use]
    pub fn from_json(v: &Value) -> Self {
        let slots = v
            .get("slots")
            .and_then(Value::as_array)
            .map_or_default(|a| a.iter().map(slot_from_json).collect());
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let level = num(v, "level").clamp(1.0, 100.0) as u32;
        let dps_stat = match text(v, "dps_stat") {
            s if s.is_empty() => "CombinedDPS".to_owned(),
            s => s,
        };
        Self {
            level,
            dps_stat,
            base: Stats::from_json(v.get("base").unwrap_or(&Value::Null)),
            slots,
        }
    }

    #[must_use]
    pub fn slot(&self, name: &str) -> Option<&AuditSlot> {
        self.slots.iter().find(|s| s.slot == name)
    }
}

fn slot_from_json(s: &Value) -> AuditSlot {
    let mut mods: Vec<PossibleMod> = s.get("mods").and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .map(|m| PossibleMod {
                id: text(m, "id"),
                prefix: text(m, "type") == "Prefix",
                group: text(m, "group"),
                affix: text(m, "affix"),
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                level: num(m, "level").max(0.0) as u32,
                lines: strings(m.get("lines").unwrap_or(&Value::Null)),
            })
            .filter(|m| !m.lines.is_empty())
            .collect()
    });
    mods.sort_by(|a, b| a.id.cmp(&b.id));
    AuditSlot {
        slot: text(s, "slot"),
        name: text(s, "name"),
        rarity: text(s, "rarity"),
        kind: text(s, "type"),
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        item_level: num(s, "item_level").max(0.0) as u32,
        explicits: strings(s.get("explicits").unwrap_or(&Value::Null)),
        mods,
        without: s.get("without").filter(|w| w.is_object()).map(Stats::from_json),
    }
}

/// Una gema de un grupo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gem {
    pub name: String,
    pub level: u32,
    pub quality: u32,
    pub max_level: u32,
    pub support: bool,
    pub enabled: bool,
    /// Atributo dominante: "str", "dex", "int" o "".
    pub attr: String,
    /// Id de la gema en PoB2 (`Metadata/Items/Gems/…`).
    pub id: String,
}

/// Grupo de habilidad con sus soportes (`ec_gems`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GemGroup {
    pub index: u32,
    pub label: String,
    pub main: bool,
    pub enabled: bool,
    pub from_item: bool,
    pub gems: Vec<Gem>,
}

impl GemGroup {
    #[must_use]
    pub fn list_from_json(v: &Value) -> Vec<Self> {
        let uint = |g: &Value, k: &str| -> u32 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let n = num(g, k).max(0.0) as u32;
            n
        };
        let flag = |g: &Value, k: &str| g.get(k).and_then(Value::as_bool).unwrap_or(false);
        v.get("groups").and_then(Value::as_array).map_or_default(|a| {
            a.iter()
                .map(|g| {
                    let gems: Vec<Gem> = g.get("gems").and_then(Value::as_array).map_or_default(|l| {
                        l.iter()
                            .map(|x| Gem {
                                name: text(x, "name"),
                                level: uint(x, "level"),
                                quality: uint(x, "quality"),
                                max_level: uint(x, "max_level").max(1),
                                support: flag(x, "support"),
                                enabled: flag(x, "enabled"),
                                attr: text(x, "attr"),
                                id: text(x, "id"),
                            })
                            .collect()
                    });
                    let label = match text(g, "label") {
                        s if s.is_empty() => gems
                            .iter()
                            .find(|x| !x.support)
                            .map_or_default(|x| x.name.clone()),
                        s => s,
                    };
                    Self {
                        index: uint(g, "index"),
                        label,
                        main: flag(g, "main"),
                        enabled: flag(g, "enabled"),
                        from_item: flag(g, "from_item"),
                        gems,
                    }
                })
                .filter(|g| !g.gems.is_empty())
                .collect()
        })
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use serde_json::Value;

    pub fn load(name: &str) -> Value {
        let path = format!("{}/tests/fixtures/engine/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")))
            .unwrap()
    }
}
