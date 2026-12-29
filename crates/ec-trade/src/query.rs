//! Construcción de la búsqueda del trade a partir del objeto copiado (FR-006, FR-006a, FR-006b).

use ec_items::{Item, ModKind, Rarity};
use serde_json::{Value, json};

use crate::data::StatIndex;
use crate::{SITE, url_segment};

/// Pseudo-stat de la suma de resistencias elementales (FR-006a).
pub const PSEUDO_TOTAL_ELE_RES: &str = "pseudo.pseudo_total_elemental_resistance";
/// Pseudo-stat de la vida total (suma de todos los «+# to maximum Life», incluidos fracturados y runas).
pub const PSEUDO_TOTAL_LIFE: &str = "pseudo.pseudo_total_life";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Mode {
    /// Mods de valor con mínimo −10 %.
    #[default]
    Quick,
    /// Todos los mods reconocidos con mínimo igual a su valor.
    Exact,
    /// Mods de valor con mínimo −20 %.
    Wide,
    /// La base con su nivel de objeto y solo sus mods fracturados («Base de crafteo»): precio de referencia
    /// como material de crafteo.
    Base,
}

impl Mode {
    #[must_use]
    pub fn factor(self) -> f64 {
        match self {
            Self::Quick => 0.9,
            Self::Exact | Self::Base => 1.0,
            Self::Wide => 0.8,
        }
    }

    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Quick => "Rápido (−10 %)",
            Self::Exact => "Exacto",
            Self::Wide => "Amplio (−20 %)",
            Self::Base => "Base de crafteo",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    /// `None` = mod no reconocido (no entra en la búsqueda).
    pub stat_id: Option<String>,
    pub label: String,
    /// Valor del objeto (media si el mod tiene dos números).
    pub value: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub enabled: bool,
    pub tier: Option<String>,
    /// Activado por defecto en Rápido/Amplio.
    pub valuable: bool,
    /// Mod del objeto al que corresponde (`None` en los pseudo, como la resistencia total).
    pub mod_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub league: String,
    /// Nombre del único.
    pub name: Option<String>,
    pub base: String,
    pub ilvl_min: Option<u32>,
    /// Nivel del objeto copiado (para el modo Base de crafteo).
    pub item_level: Option<u32>,
    pub corrupted: bool,
    pub filters: Vec<Filter>,
    pub mode: Mode,
}

/// Clases cuyos stats son locales (armas y armaduras).
fn is_local_class(class: &str) -> bool {
    const LOCAL: &[&str] = &[
        "Bows",
        "Crossbows",
        "Wands",
        "Staves",
        "Quarterstaves",
        "Sceptres",
        "Spears",
        "Flails",
        "Talismans",
        "One Hand Maces",
        "Two Hand Maces",
        "One Hand Swords",
        "Two Hand Swords",
        "One Hand Axes",
        "Two Hand Axes",
        "Daggers",
        "Claws",
        "Body Armours",
        "Helmets",
        "Gloves",
        "Boots",
        "Shields",
        "Bucklers",
        "Foci",
    ];
    LOCAL.contains(&class)
}

/// Mods «de valor» (FR-006a): vida, ES, resistencias, movimiento, daño, velocidad, crítico, niveles de gemas.
fn is_valuable(template_lc: &str) -> bool {
    const KEYS: &[&str] = &[
        "maximum life",
        "maximum energy shield",
        "resistance",
        "movement speed",
        "physical damage",
        "fire damage",
        "cold damage",
        "lightning damage",
        "elemental damage",
        "attack speed",
        "cast speed",
        "critical hit chance",
        "critical damage bonus",
        "level of all",
    ];
    KEYS.iter().any(|k| template_lc.contains(k))
}

/// Aporte del mod a la resistencia elemental total (`None` si no es una resistencia elemental).
fn elemental_res(template_lc: &str, value: f64) -> Option<f64> {
    if !template_lc.contains("resistance")
        || template_lc.contains("maximum")
        || template_lc.contains("penetrat")
    {
        return None;
    }
    if template_lc.contains("all elemental resistances") {
        return Some(3.0 * value);
    }
    let n = ["fire", "cold", "lightning"]
        .iter()
        .filter(|e| template_lc.contains(*e))
        .count();
    #[allow(clippy::cast_precision_loss)]
    (n > 0 && template_lc.starts_with("#% to")).then_some(n as f64 * value)
}

/// Importancia de un filtro para decidir cuál quitar al ampliar (más alto = se conserva más).
fn importance(f: &Filter) -> u32 {
    const ORDER: &[&str] = &[
        "level of all",
        "movement speed",
        "physical damage",
        "critical",
        "attack speed",
        "cast speed",
        "maximum energy shield",
        "fire damage",
        "cold damage",
        "lightning damage",
        "elemental damage",
    ];
    let lc = f.label.to_ascii_lowercase();
    // Los niveles de gemas son lo que más vale de un objeto: se conservan hasta el final (como POE
    // Overlay II, que busca solo «+2 to Level of all Melee Skills» en unos guantes).
    if lc.contains("level of all") {
        return 120;
    }
    if matches!(
        f.stat_id.as_deref(),
        Some(PSEUDO_TOTAL_ELE_RES | PSEUDO_TOTAL_LIFE)
    ) {
        return 100;
    }
    ORDER
        .iter()
        .position(|k| lc.contains(k))
        .map_or(10, |p| 90 - u32::try_from(p).unwrap_or(0) * 5)
}

fn round_min(v: f64) -> f64 {
    if (v - v.round()).abs() < 1e-9 || v.abs() >= 10.0 {
        v.floor()
    } else {
        (v * 10.0).floor() / 10.0
    }
}

impl Query {
    /// Aplica un modo: recalcula mínimos y qué filtros van activados.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        if self.name.is_none() {
            self.ilvl_min = match mode {
                // La base vale por su nivel de objeto: el mismo o mayor.
                Mode::Base => self.item_level,
                _ => self.item_level.map(|l| l.saturating_sub(5)),
            };
        }
        for f in &mut self.filters {
            let Some(v) = f.value else { continue };
            f.enabled = f.stat_id.is_some() && (mode == Mode::Exact || f.valuable);
            if matches!(
                f.stat_id.as_deref(),
                Some(PSEUDO_TOTAL_ELE_RES | PSEUDO_TOTAL_LIFE)
            ) {
                f.enabled = true;
            }
            if mode == Mode::Base {
                // La base vale por lo que no se puede cambiar: sus mods fracturados (como POE Overlay II).
                f.enabled = f
                    .stat_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("fractured."));
            }
            if v >= 0.0 {
                f.min = Some(round_min(v * mode.factor()));
                f.max = None;
            } else {
                // Valores negativos: sin rango por defecto y desactivados.
                f.min = None;
                f.max = None;
                f.enabled = false;
            }
        }
    }

    /// Amplía la búsqueda un paso cuando hay pocos resultados: primero el modo Amplio, después quita el
    /// mod activo menos valioso y, al final (no únicos), pasa a Base de crafteo. Devuelve lo que ha
    /// cambiado, o `None` si ya no se puede ampliar más.
    pub fn widen(&mut self) -> Option<String> {
        match self.mode {
            Mode::Quick | Mode::Exact => {
                self.set_mode(Mode::Wide);
                return Some("modo Amplio".into());
            }
            Mode::Base => return None,
            Mode::Wide => {}
        }
        let weakest = self
            .filters
            .iter()
            .enumerate()
            .filter(|(_, f)| f.enabled && f.stat_id.is_some())
            .min_by_key(|(i, f)| (importance(f), std::cmp::Reverse(*i)))
            .map(|(i, _)| i);
        let active = self
            .filters
            .iter()
            .filter(|f| f.enabled && f.stat_id.is_some())
            .count();
        match weakest {
            // Nunca se quita el último filtro de un único: sin él solo quedaría el nombre (y para eso
            // ya está el enlace del trade).
            Some(i) if active > 1 || self.name.is_none() => {
                self.filters[i].enabled = false;
                Some(format!("sin «{}»", self.filters[i].label))
            }
            _ if self.name.is_none() => {
                self.set_mode(Mode::Base);
                Some("Base de crafteo".into())
            }
            _ => None,
        }
    }

    /// Cuerpo JSON de la búsqueda: anuncios disponibles (compra instantánea o vendedor en línea), más
    /// barato primero (FR-007a).
    #[must_use]
    pub fn to_json(&self) -> String {
        let stats: Vec<Value> = self
            .filters
            .iter()
            .filter(|f| f.enabled)
            .filter_map(|f| {
                let mut value = serde_json::Map::new();
                if let Some(m) = f.min {
                    value.insert("min".into(), json!(m));
                }
                if let Some(m) = f.max {
                    value.insert("max".into(), json!(m));
                }
                Some(json!({"id": f.stat_id.as_ref()?, "value": value, "disabled": false}))
            })
            .collect();
        let mut query = json!({
            // Compra instantánea + vendedores en línea (PoE2: los de compra instantánea no necesitan estar
            // conectados; «online» los dejaría fuera).
            "status": {"option": "available"},
            "type": self.base,
            "stats": [{"type": "and", "filters": stats, "disabled": false}],
        });
        if let Some(n) = &self.name {
            query["name"] = json!(n);
        }
        let mut filters = serde_json::Map::new();
        if let Some(ilvl) = self.ilvl_min {
            filters.insert(
                "type_filters".into(),
                json!({"filters": {"ilvl": {"min": ilvl}}, "disabled": false}),
            );
        }
        // Corrupto o no, como el objeto: un no corrupto no se compara con copias corruptas más baratas.
        let corrupted = if self.corrupted { "true" } else { "false" };
        filters.insert(
            "misc_filters".into(),
            json!({"filters": {"corrupted": {"option": corrupted}}, "disabled": false}),
        );
        if !filters.is_empty() {
            query["filters"] = Value::Object(filters);
        }
        json!({"query": query, "sort": {"price": "asc"}}).to_string()
    }

    #[must_use]
    pub fn search_url(&self) -> String {
        format!("{SITE}/api/trade2/search/poe2/{}", url_segment(&self.league))
    }

    /// Enlace con la búsqueda incluida en la URL (sin petición previa): para objetos sin precio en caché.
    #[must_use]
    pub fn inline_link(&self) -> String {
        format!(
            "{SITE}/trade2/search/poe2/{}?q={}",
            url_segment(&self.league),
            url_segment(&self.to_json())
        )
    }

    /// Búsqueda solo por nombre/base, sin filtros (objetos intercambiables sin precio).
    #[must_use]
    pub fn by_type(league: &str, base: &str) -> Self {
        Self {
            league: league.to_owned(),
            name: None,
            base: base.to_owned(),
            ilvl_min: None,
            item_level: None,
            corrupted: false,
            filters: Vec::new(),
            mode: Mode::Quick,
        }
    }

    /// Enlace de la búsqueda para el navegador (FR-008).
    #[must_use]
    pub fn link(&self, search_id: &str) -> String {
        format!(
            "{SITE}/trade2/search/poe2/{}/{}",
            url_segment(&self.league),
            url_segment(search_id)
        )
    }
}

/// Búsqueda por defecto para un objeto (únicos: nombre + mods variables; raros: base, ilvl y mods de valor).
#[must_use]
pub fn build_query(item: &Item, index: &StatIndex, league: &str, mode: Mode) -> Query {
    let unique = item.rarity == Rarity::Unique;
    let local = is_local_class(&item.class);
    let mut filters = Vec::new();
    let mut ele_total = 0.0;
    let mut life_total = 0.0;
    for (mod_index, m) in item.mods.iter().enumerate() {
        if m.kind == ModKind::Enchant {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let value = (!m.values.is_empty()).then(|| m.values.iter().sum::<f64>() / m.values.len() as f64);
        let lc = m.template.to_ascii_lowercase().replace("+#", "#");
        // «reduced»/«less» se buscan con la forma positiva del stat y valor negativo.
        let value = if lc.contains(" reduced ") || lc.contains(" less ") {
            value.map(|v| -v)
        } else {
            value
        };
        let res = if unique {
            None
        } else {
            value.and_then(|v| elemental_res(&lc, v))
        };
        if let Some(r) = res {
            ele_total += r;
        }
        let life = !unique && lc == "# to maximum life";
        if life {
            life_total += value.unwrap_or(0.0);
        }
        let variable = if item.advanced {
            !m.ranges.is_empty()
        } else {
            value.is_some()
        };
        filters.push(Filter {
            stat_id: index.lookup(m.kind, &m.text, local).map(str::to_owned),
            label: m.text.clone(),
            value,
            min: None,
            max: None,
            enabled: false,
            tier: m.tier.clone(),
            // En únicos, todos los mods con tirada variable; en raros, los de valor salvo las resistencias
            // elementales sueltas (van sumadas en el pseudo).
            valuable: if unique {
                variable
            } else {
                is_valuable(&lc) && res.is_none() && !life
            },
            mod_index: Some(mod_index),
        });
    }
    if life_total > 0.0 {
        filters.insert(
            0,
            Filter {
                stat_id: Some(PSEUDO_TOTAL_LIFE.to_owned()),
                label: format!("+{life_total:.0} vida máxima total"),
                value: Some(life_total),
                min: None,
                max: None,
                enabled: true,
                tier: None,
                valuable: true,
                mod_index: None,
            },
        );
    }
    if ele_total > 0.0 {
        filters.insert(
            0,
            Filter {
                stat_id: Some(PSEUDO_TOTAL_ELE_RES.to_owned()),
                label: format!("+{ele_total:.0}% resistencia elemental total"),
                value: Some(ele_total),
                min: None,
                max: None,
                enabled: true,
                tier: None,
                valuable: true,
                mod_index: None,
            },
        );
    }
    let mut q = Query {
        league: league.to_owned(),
        name: if unique { item.name.clone() } else { None },
        base: item.base.clone(),
        ilvl_min: if unique {
            None
        } else {
            item.item_level.map(|l| l.saturating_sub(5))
        },
        item_level: item.item_level,
        corrupted: item.corrupted,
        filters,
        mode,
    };
    q.set_mode(mode);
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATS: &str = r##"{"result":[
      {"id":"pseudo","entries":[{"id":"pseudo.pseudo_total_elemental_resistance","text":"+#% total Elemental Resistance","type":"pseudo"}]},
      {"id":"explicit","entries":[
        {"id":"explicit.life","text":"# to maximum Life","type":"explicit"},
        {"id":"explicit.cold","text":"#% to Cold Resistance","type":"explicit"},
        {"id":"explicit.light","text":"#% to Lightning Resistance","type":"explicit"},
        {"id":"explicit.allele","text":"#% to all Elemental Resistances","type":"explicit"},
        {"id":"explicit.ev","text":"# to Evasion Rating","type":"explicit"},
        {"id":"explicit.rarity","text":"#% increased Rarity of Items found","type":"explicit"}]},
      {"id":"implicit","entries":[{"id":"implicit.fire","text":"#% to Fire Resistance","type":"implicit"}]}
    ]}"##;

    fn fx(name: &str) -> Item {
        let t = std::fs::read_to_string(format!(
            "{}/../ec-items/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        ec_items::parse(&t).unwrap()
    }

    #[test]
    fn rare_ring_uses_total_resistance_and_valuable_mods() {
        let index = StatIndex::from_json(STATS).unwrap();
        let q = build_query(
            &fx("rare_ring_advanced.txt"),
            &index,
            "Conquerors of Wraeclast",
            Mode::Quick,
        );
        let enabled: Vec<(&str, Option<f64>)> = q
            .filters
            .iter()
            .filter(|f| f.enabled)
            .map(|f| (f.stat_id.as_deref().unwrap(), f.min))
            .collect();
        // 28 + 12 + 34 + 3·9 = 101 → mínimo 90; vida total 78 → 70.
        assert_eq!(
            enabled,
            vec![
                (PSEUDO_TOTAL_ELE_RES, Some(90.0)),
                (PSEUDO_TOTAL_LIFE, Some(70.0))
            ]
        );
        assert_eq!(q.ilvl_min, Some(74));
        assert_eq!(q.name, None);
        assert_eq!(
            q.filters
                .iter()
                .find(|f| f.label.contains("Cold"))
                .unwrap()
                .tier
                .as_deref(),
            Some("S6")
        );
        let body: Value = serde_json::from_str(&q.to_json()).unwrap();
        assert_eq!(body["query"]["status"]["option"], "available");
        assert_eq!(body["query"]["type"], "Ruby Ring");
        assert_eq!(
            body["query"]["filters"]["type_filters"]["filters"]["ilvl"]["min"],
            74
        );
        assert_eq!(body["sort"]["price"], "asc");
        assert_eq!(body["query"]["stats"][0]["filters"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn modes_change_minimums_and_coverage() {
        let index = StatIndex::from_json(STATS).unwrap();
        let mut q = build_query(&fx("rare_ring.txt"), &index, "L", Mode::Quick);
        q.set_mode(Mode::Wide);
        assert_eq!(
            q.filters
                .iter()
                .find(|f| f.stat_id.as_deref() == Some("explicit.life"))
                .unwrap()
                .min,
            Some(62.0)
        );
        q.set_mode(Mode::Exact);
        let n = q.filters.iter().filter(|f| f.enabled).count();
        assert_eq!(n, 7, "exacto: todos los reconocidos (5 mods + 2 totales)");
        assert_eq!(
            q.filters
                .iter()
                .find(|f| f.stat_id.as_deref() == Some("explicit.cold"))
                .unwrap()
                .min,
            Some(12.0)
        );
    }

    #[test]
    fn unique_searches_by_name_with_variable_mods() {
        let index = StatIndex::from_json(STATS).unwrap();
        let q = build_query(&fx("unique_helmet_advanced.txt"), &index, "L", Mode::Quick);
        assert_eq!(q.name.as_deref(), Some("Goldrim"));
        assert_eq!(q.base, "Felt Cap");
        assert_eq!(q.ilvl_min, None);
        assert!(
            q.filters
                .iter()
                .all(|f| f.stat_id.as_deref() != Some(PSEUDO_TOTAL_ELE_RES))
        );
        let enabled: Vec<&str> = q
            .filters
            .iter()
            .filter(|f| f.enabled)
            .map(|f| f.stat_id.as_deref().unwrap())
            .collect();
        assert_eq!(
            enabled,
            vec!["explicit.ev", "explicit.allele"],
            "solo los de tirada variable"
        );
        let rarity = q.filters.iter().find(|f| f.label.contains("Rarity")).unwrap();
        assert!(
            !rarity.enabled && rarity.max.is_none() && rarity.min.is_none(),
            "negativo: desactivado"
        );
    }

    #[test]
    fn unknown_mods_are_kept_but_never_sent() {
        let index = StatIndex::from_json(STATS).unwrap();
        let mut q = build_query(&fx("rare_bow.txt"), &index, "L", Mode::Exact);
        assert!(q.filters.iter().any(|f| f.stat_id.is_none()));
        for f in &mut q.filters {
            f.enabled = true;
        }
        let body: Value = serde_json::from_str(&q.to_json()).unwrap();
        let sent = body["query"]["stats"][0]["filters"].as_array().unwrap();
        assert!(sent.iter().all(|f| f["id"].is_string()));
        assert_eq!(
            body["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"],
            "true"
        );
    }

    #[test]
    fn widening_steps_from_wide_to_fewer_mods_to_base() {
        let index = StatIndex::from_json(STATS).unwrap();
        let mut q = build_query(&fx("rare_ring.txt"), &index, "L", Mode::Exact);
        assert_eq!(q.widen().as_deref(), Some("modo Amplio"));
        assert_eq!(q.mode, Mode::Wide);
        // Quedan los dos totales (vida y resistencia): se quita primero la resistencia (empate → el último).
        let mut steps = Vec::new();
        while let Some(step) = q.widen() {
            steps.push(step);
            assert!(steps.len() < 10, "termina");
        }
        assert_eq!(steps.last().map(String::as_str), Some("Base de crafteo"));
        assert_eq!(q.mode, Mode::Base);
        assert!(q.filters.iter().all(|f| !f.enabled));
        assert_eq!(q.ilvl_min, Some(79), "la base se busca con su nivel de objeto");
        let body: Value = serde_json::from_str(&q.to_json()).unwrap();
        assert_eq!(body["query"]["stats"][0]["filters"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn craft_base_keeps_only_fractured_mods() {
        let t = std::fs::read_to_string(format!(
            "{}/../ec-items/tests/fixtures/rare_gloves_fractured_advanced.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let item = ec_items::parse(&t).unwrap();
        let index = StatIndex::from_json(
            r##"{"result":[
              {"id":"explicit","entries":[{"id":"explicit.armour","text":"# to Armour","type":"explicit"}]},
              {"id":"fractured","entries":[
                {"id":"fractured.inc_armour","text":"#% increased Armour","type":"fractured"},
                {"id":"fractured.life","text":"# to maximum Life","type":"fractured"},
                {"id":"fractured.str","text":"# to Strength","type":"fractured"}]}
            ]}"##,
        )
        .unwrap();
        let mut q = build_query(&item, &index, "L", Mode::Quick);
        q.set_mode(Mode::Base);
        let on: Vec<&str> = q
            .filters
            .iter()
            .filter(|f| f.enabled)
            .filter_map(|f| f.stat_id.as_deref())
            .collect();
        assert_eq!(on, ["fractured.inc_armour", "fractured.life", "fractured.str"]);
        assert_eq!(q.ilvl_min, Some(43));
    }

    #[test]
    fn widening_keeps_gem_levels_until_the_end() {
        let t = std::fs::read_to_string(format!(
            "{}/../ec-items/tests/fixtures/rare_gloves_fractured_advanced.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let item = ec_items::parse(&t).unwrap();
        let index = StatIndex::from_json(
            r##"{"result":[
              {"id":"explicit","entries":[{"id":"explicit.melee","text":"# to Level of all Melee Skills","type":"explicit"}]},
              {"id":"rune","entries":[{"id":"rune.fire","text":"#% to Fire Resistance","type":"augment"}]}
            ]}"##,
        )
        .unwrap();
        let mut q = build_query(&item, &index, "L", Mode::Quick);
        let active = |q: &Query| -> Vec<String> {
            q.filters
                .iter()
                .filter(|f| f.enabled)
                .filter_map(|f| f.stat_id.clone())
                .collect()
        };
        assert_eq!(
            active(&q).len(),
            3,
            "resistencia total, vida total y niveles de melee"
        );
        q.widen(); // Amplio
        q.widen(); // quita un total
        q.widen(); // quita el otro total
        assert_eq!(
            active(&q),
            ["explicit.melee"],
            "como POE Overlay II: solo +2 to Level of all Melee Skills"
        );
    }

    #[test]
    fn uniques_never_lose_their_last_filter() {
        let index = StatIndex::from_json(STATS).unwrap();
        let mut q = build_query(&fx("unique_helmet_advanced.txt"), &index, "L", Mode::Quick);
        while q.widen().is_some() {}
        assert_eq!(q.filters.iter().filter(|f| f.enabled).count(), 1);
        assert_ne!(q.mode, Mode::Base);
    }

    #[test]
    fn link_encodes_the_league() {
        let index = StatIndex::from_json(STATS).unwrap();
        let q = build_query(
            &fx("rare_ring.txt"),
            &index,
            "Conquerors of Wraeclast",
            Mode::Quick,
        );
        assert_eq!(
            q.link("abc123"),
            "https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast/abc123"
        );
        assert_eq!(
            q.search_url(),
            "https://www.pathofexile.com/api/trade2/search/poe2/Conquerors%20of%20Wraeclast"
        );
    }
}
