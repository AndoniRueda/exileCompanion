//! Búsqueda del trade para una propuesta (spec 006 FR-008, FR-012; research R7). Port de
//! `trade_spec` (`item_upgrades.py`) y de `_stat_groups` (`tools/trade.py`) de Path of Assistant.
//! Aquí solo se construye el JSON y la URL: ninguna función hace peticiones.

use ec_items::ModKind;
use ec_trade::StatIndex;
use serde_json::{Value, json};

use crate::upgrades::TargetMod;

/// Un objeto con todos los mods del objetivo es raro: se pide «al menos 3» y una tirada algo menor.
const MIN_MATCHES: usize = 3;
const ROLL_SHARE: f64 = 0.8;
/// El mod principal: 1,5 veces el siguiente o el 40 % de toda la mejora.
const ANCHOR_LEAD: f64 = 1.5;
const ANCHOR_SHARE: f64 = 0.4;

#[derive(Debug, Clone, PartialEq)]
pub struct SpecStat {
    /// Línea con la tirada más baja del tier («+16% to Fire Resistance»).
    pub text: String,
    pub min: Option<f64>,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TradeSpec {
    /// Tipo de item de PoB2 («Amulet», «Staff»…).
    pub kind: String,
    pub max_level: u32,
    pub stats: Vec<SpecStat>,
    pub min_matches: usize,
    /// Precio máximo (cantidad, moneda del trade: `exalted`, `chaos`, `divine`); `None` = sin límite.
    pub max_price: Option<(f64, String)>,
}

/// Categoría del trade para un tipo de item de PoB2 (`type` de `Data/Bases`: «Two Hand Sword», no
/// «Two Handed Sword»; se aceptan las dos formas).
#[must_use]
pub fn category(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "Amulet" => "accessory.amulet",
        "Ring" => "accessory.ring",
        "Belt" => "accessory.belt",
        "Helmet" => "armour.helmet",
        "Body Armour" => "armour.chest",
        "Gloves" => "armour.gloves",
        "Boots" => "armour.boots",
        "Shield" | "Tower Shield" | "Targe" | "Crest Shield" => "armour.shield",
        "Buckler" => "armour.buckler",
        "Focus" => "armour.focus",
        "Quiver" => "armour.quiver",
        "Bow" => "weapon.bow",
        "Crossbow" => "weapon.crossbow",
        "Staff" => "weapon.staff",
        "Warstaff" | "Quarterstaff" => "weapon.warstaff",
        "Wand" => "weapon.wand",
        "Sceptre" => "weapon.sceptre",
        "Spear" => "weapon.spear",
        "Flail" => "weapon.flail",
        "Claw" => "weapon.claw",
        "Dagger" => "weapon.dagger",
        "Talisman" => "weapon.talisman",
        "One Handed Mace" | "One Hand Mace" => "weapon.onemace",
        "Two Handed Mace" | "Two Hand Mace" => "weapon.twomace",
        "One Handed Sword" | "One Hand Sword" => "weapon.onesword",
        "Two Handed Sword" | "Two Hand Sword" => "weapon.twosword",
        "One Handed Axe" | "One Hand Axe" => "weapon.oneaxe",
        "Two Handed Axe" | "Two Hand Axe" => "weapon.twoaxe",
        _ => return None,
    })
}

/// La línea con la tirada de cada rango más cercana a 0: «+(16-20)%» → «+16%».
fn lowest_roll(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let inner = &rest[open + 1..open + close];
        // «a-b» con a o b negativos: el guion separador es uno que no va al principio
        let split = inner
            .char_indices()
            .skip(1)
            .find(|(i, c)| *c == '-' && inner[..*i].ends_with(|d: char| d.is_ascii_digit()));
        let picked = split.and_then(|(i, _)| {
            let (a, b) = (&inner[..i], &inner[i + 1..]);
            let (x, y) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
            Some(if x.abs() <= y.abs() { a } else { b })
        });
        out.push_str(picked.unwrap_or(&rest[open..=open + close]));
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

fn numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || (c == '.' && !cur.is_empty()) {
            cur.push(c);
        } else if !cur.is_empty() {
            if let Ok(n) = cur.parse() {
                out.push(n);
            }
            cur.clear();
        }
    }
    out
}

/// El mod que sostiene la mejora (para que un objeto barato sin él no salga). Nunca una
/// resistencia: una runa, otro slot o un mod de todas las resistencias la dan igual.
fn anchor(mods: &[TargetMod]) -> Option<usize> {
    if mods.len() < 3 {
        return None;
    }
    let mut order: Vec<usize> = (0..mods.len()).collect();
    order.sort_by(|a, b| {
        mods[*b]
            .gain
            .partial_cmp(&mods[*a].gain)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let (first, second) = (order[0], order[1]);
    let gain = mods[first].gain;
    let total: f64 = mods.iter().map(|m| m.gain).sum();
    let ahead = gain >= ANCHOR_LEAD * mods[second].gain || gain >= ANCHOR_SHARE * total;
    (gain > 0.0 && ahead && !mods[first].lines.join(" ").contains("Resistance")).then_some(first)
}

/// Búsqueda de objetos con la mayoría de los mods del objetivo, cerca de la tirada más baja de su tier.
#[must_use]
pub fn trade_spec(kind: &str, mods: &[TargetMod], max_level: u32) -> TradeSpec {
    let anchor = anchor(mods);
    let mut stats = Vec::new();
    for (i, m) in mods.iter().enumerate() {
        for line in &m.lines {
            let text = lowest_roll(line);
            let n = numbers(&text);
            let min = if text.starts_with("Adds ") && n.len() >= 2 {
                // El trade compara «Adds # to #» por la media de los dos.
                Some(f64::midpoint(n[0], n[1]))
            } else {
                n.first().copied()
            };
            stats.push(SpecStat {
                text,
                min,
                required: Some(i) == anchor,
            });
        }
    }
    let required = stats.iter().filter(|s| s.required).count();
    TradeSpec {
        kind: kind.to_owned(),
        max_level,
        min_matches: MIN_MATCHES.saturating_sub(required).max(1),
        max_price: None,
        stats,
    }
}

/// Consulta lista para el trade.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeQuery {
    pub json: String,
    /// `…/trade2/search/poe2/{liga}?q=…`: se abre en el navegador sin ninguna petición.
    pub url: String,
    /// Líneas sin stat en el trade (se avisan).
    pub skipped: Vec<String>,
}

/// JSON y URL de la búsqueda con los IDs de stat del trade.
#[must_use]
pub fn to_query(spec: &TradeSpec, index: &StatIndex, league: &str) -> TradeQuery {
    let cat = category(&spec.kind);
    let local =
        cat.is_some_and(|c| c.starts_with("weapon.") || (c.starts_with("armour.") && c != "armour.quiver"));
    // El trade suma en un solo valor los stats iguales de mods distintos (un híbrido «+ES / %ES» y el
    // mod de %ES suelto se ven como un solo «% increased Energy Shield»): se juntan por id.
    let mut merged: Vec<(String, f64, bool)> = Vec::new();
    let mut skipped = Vec::new();
    for s in &spec.stats {
        let Some(id) = index.lookup(ModKind::Explicit, &s.text, local) else {
            skipped.push(s.text.clone());
            continue;
        };
        let min = s.min.filter(|m| *m > 0.0).unwrap_or(0.0);
        match merged.iter_mut().find(|(i, ..)| i == id) {
            Some(m) => {
                m.1 += min;
                m.2 |= s.required;
            }
            None => merged.push((id.to_owned(), min, s.required)),
        }
    }
    let mut must = Vec::new();
    let mut optional = Vec::new();
    for (id, min, required) in merged {
        let mut value = serde_json::Map::new();
        if min > 0.0 {
            let v = if required {
                min
            } else {
                (min * ROLL_SHARE * 10.0).round() / 10.0
            };
            value.insert("min".into(), json!(v));
        }
        let f = json!({"id": id, "value": value, "disabled": false});
        if required {
            must.push(f);
        } else {
            optional.push(f);
        }
    }
    let mut groups: Vec<Value> = Vec::new();
    if optional.len() <= spec.min_matches {
        must.append(&mut optional);
    }
    if !must.is_empty() {
        groups.push(json!({"type": "and", "filters": must, "disabled": false}));
    }
    if !optional.is_empty() {
        groups.push(json!({"type": "count", "value": {"min": spec.min_matches}, "filters": optional, "disabled": false}));
    }
    let mut type_filters = serde_json::Map::new();
    if let Some(c) = cat {
        type_filters.insert("category".into(), json!({"option": c}));
    }
    type_filters.insert("rarity".into(), json!({"option": "nonunique"}));
    let query = json!({
        "query": {
            "status": {"option": "available"},
            "stats": groups,
            "filters": {
                "type_filters": {"filters": type_filters, "disabled": false},
                "req_filters": {"filters": {"lvl": {"max": spec.max_level}}, "disabled": false},
            },
        },
        "sort": {"price": "asc"},
    });
    let mut query = query;
    if let Some((max, cur)) = &spec.max_price {
        query["query"]["filters"]["trade_filters"] =
            json!({"filters": {"price": {"max": max, "option": cur}}, "disabled": false});
    }
    let text = query.to_string();
    let url = format!(
        "{}/trade2/search/poe2/{}?q={}",
        ec_trade::SITE,
        ec_trade::url_segment(league),
        ec_trade::url_segment(&text)
    );
    TradeQuery {
        json: text,
        url,
        skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(lines: &[&str], gain: f64) -> TargetMod {
        TargetMod {
            prefix: true,
            lines: lines.iter().map(|s| (*s).to_owned()).collect(),
            level: 40,
            gain,
        }
    }

    #[test]
    fn pob2_weapon_types_have_a_category() {
        for (kind, cat) in [
            ("Two Hand Sword", "weapon.twosword"),
            ("One Hand Mace", "weapon.onemace"),
            ("Two Hand Axe", "weapon.twoaxe"),
            ("Tower Shield", "armour.shield"),
            ("Quarterstaff", "weapon.warstaff"),
        ] {
            assert_eq!(category(kind), Some(cat), "{kind}");
        }
    }

    #[test]
    fn lowest_roll_takes_the_value_closest_to_zero() {
        assert_eq!(
            lowest_roll("+(16-20)% to Fire Resistance"),
            "+16% to Fire Resistance"
        );
        assert_eq!(
            lowest_roll("Adds (3-5) to (7-9) Cold Damage"),
            "Adds 3 to 7 Cold Damage"
        );
        assert_eq!(
            lowest_roll("-(10-5)% to Chaos Resistance"),
            "-5% to Chaos Resistance"
        );
        assert_eq!(lowest_roll("+60 to maximum Life"), "+60 to maximum Life");
    }

    #[test]
    fn spec_has_anchor_but_never_a_resistance() {
        let mods = [
            m(&["(80-89)% increased Spell Damage"], 30.0),
            m(&["+(30-35) to maximum Mana"], 4.0),
            m(&["+(16-20)% to Fire Resistance"], 5.0),
        ];
        let s = trade_spec("Amulet", &mods, 69);
        assert!(s.stats[0].required);
        assert_eq!(s.min_matches, 2);
        assert_eq!(s.stats[0].min, Some(80.0));
        let res = [
            m(&["+(16-20)% to Fire Resistance"], 30.0),
            m(&["+(30-35) to maximum Mana"], 4.0),
            m(&["+10 to Dexterity"], 3.0),
        ];
        assert!(trade_spec("Amulet", &res, 69).stats.iter().all(|s| !s.required));
        let adds = trade_spec("Bow", &[m(&["Adds (3-5) to (7-9) Cold Damage"], 1.0)], 10);
        assert_eq!(adds.stats[0].min, Some(5.0));
    }

    #[test]
    fn same_stat_from_two_mods_is_one_filter() {
        let index = StatIndex::from_json(
            r##"{"result":[{"entries":[
                {"id":"explicit.es_pct","text":"#% increased Energy Shield (Local)","type":"explicit"},
                {"id":"explicit.es","text":"+# to maximum Energy Shield (Local)","type":"explicit"},
                {"id":"explicit.cold","text":"+#% to Cold Resistance","type":"explicit"}]}]}"##,
        )
        .unwrap();
        let mods = [
            m(&["(101-110)% increased Energy Shield"], 30.0),
            m(&["+(91-96) to maximum Energy Shield"], 50.0),
            m(
                &[
                    "+(26-30) to maximum Energy Shield",
                    "(39-42)% increased Energy Shield",
                ],
                40.0,
            ),
            m(&["+(41-45)% to Cold Resistance"], 45.0),
        ];
        let q = to_query(&trade_spec("Body Armour", &mods, 69), &index, "Standard");
        let v: Value = serde_json::from_str(&q.json).unwrap();
        let all: Vec<&Value> = v["query"]["stats"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["filters"].as_array().unwrap())
            .collect();
        assert_eq!(all.len(), 3, "{all:?}");
        let es_pct = all.iter().find(|f| f["id"] == "explicit.es_pct").unwrap();
        assert_eq!(
            es_pct["value"]["min"],
            json!(((101.0 + 39.0) * ROLL_SHARE * 10.0_f64).round() / 10.0)
        );
    }

    #[test]
    fn query_uses_stat_ids_and_counts() {
        let index = StatIndex::from_json(
            r##"{"result":[{"entries":[
                {"id":"explicit.stat_fire","text":"+#% to Fire Resistance","type":"explicit"},
                {"id":"explicit.stat_mana","text":"+# to maximum Mana","type":"explicit"},
                {"id":"explicit.stat_spell","text":"#% increased Spell Damage","type":"explicit"}]}]}"##,
        )
        .unwrap();
        let mods = [
            m(&["(80-89)% increased Spell Damage"], 30.0),
            m(&["+(30-35) to maximum Mana"], 4.0),
            m(&["+(16-20)% to Fire Resistance"], 5.0),
            m(&["Gain 5 Life per enemy killed"], 1.0),
        ];
        let q = to_query(
            &trade_spec("Amulet", &mods, 69),
            &index,
            "Conquerors of Wraeclast",
        );
        assert_eq!(q.skipped, ["Gain 5 Life per enemy killed"]);
        let v: Value = serde_json::from_str(&q.json).unwrap();
        let stats = &v["query"]["stats"];
        assert_eq!(stats[0]["type"], "and");
        assert_eq!(stats[0]["filters"][0]["id"], "explicit.stat_spell");
        // Los opcionales caben en «al menos 2»: van todos como obligatorios.
        assert_eq!(stats[0]["filters"].as_array().unwrap().len(), 3);
        assert_eq!(
            v["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
            "accessory.amulet"
        );
        assert_eq!(v["query"]["filters"]["req_filters"]["filters"]["lvl"]["max"], 69);
        assert!(
            v["query"]["filters"]["trade_filters"].is_null(),
            "sin presupuesto, sin precio máximo"
        );
        let mut spec = trade_spec("Amulet", &mods, 69);
        spec.max_price = Some((2.0, "divine".to_owned()));
        let v: Value = serde_json::from_str(&to_query(&spec, &index, "Standard").json).unwrap();
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["price"]["option"],
            "divine"
        );
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["price"]["max"],
            2.0
        );
        assert!(
            q.url
                .starts_with("https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast?q=")
        );
    }
}
