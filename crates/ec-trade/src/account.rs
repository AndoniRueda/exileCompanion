//! Anuncios de **tu** cuenta, para reconstruir el alijo (spec 004, research R1).
//!
//! Solo se usa con la cuenta que el usuario configura; nada de terceros. Cada petición pasa por los
//! mismos limitadores que el price check (`Client`).

use serde_json::{Value, json};

use crate::client::Client;
use crate::http::Http;
use crate::{SITE, TradeError, url_segment};

/// Máximo de ids que devuelve una búsqueda.
pub const SEARCH_MAX: usize = 100;

/// Categorías en que se reparte una búsqueda que pasa de 100 (`type_filters.category`).
pub const CATEGORIES: &[&str] = &[
    "accessory",
    "armour",
    "weapon",
    "jewel",
    "flask",
    "gem",
    "currency",
    "map",
    "card",
    "sanctum",
];

/// Rarezas en que se reparte una búsqueda de objetos sin precio que pasa de 100.
pub const RARITIES: &[&str] = &["normal", "magic", "rare", "unique"];

/// Con precio o sin él. Por defecto el trade solo devuelve los que tienen precio: el alijo pide todos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sale {
    Any,
    Priced,
    Unpriced,
}

/// Búsqueda de los anuncios de una cuenta, opcionalmente por categoría, venta, rareza y tramo de precio
/// (Exalted; solo con precio).
#[derive(Debug, Clone, PartialEq)]
pub struct AccountQuery {
    pub league: String,
    pub account: String,
    pub category: Option<String>,
    pub sale: Sale,
    pub rarity: Option<String>,
    pub price: Option<(f64, f64)>,
}

impl AccountQuery {
    #[must_use]
    pub fn new(league: &str, account: &str) -> Self {
        Self {
            league: league.to_owned(),
            account: account.to_owned(),
            category: None,
            sale: Sale::Any,
            rarity: None,
            price: None,
        }
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        let mut filters = serde_json::Map::new();
        let mut trade = serde_json::Map::new();
        trade.insert("account".into(), json!({"input": self.account}));
        let sale = match self.sale {
            Sale::Any => "any",
            Sale::Priced => "priced",
            Sale::Unpriced => "unpriced",
        };
        trade.insert("sale_type".into(), json!({"option": sale}));
        if let Some((min, max)) = self.price {
            trade.insert(
                "price".into(),
                json!({"min": min, "max": max, "option": "exalted_divine"}),
            );
        }
        filters.insert("trade_filters".into(), json!({"filters": trade}));
        let mut types = serde_json::Map::new();
        if let Some(c) = &self.category {
            types.insert("category".into(), json!({"option": c}));
        }
        if let Some(r) = &self.rarity {
            types.insert("rarity".into(), json!({"option": r}));
        }
        if !types.is_empty() {
            filters.insert("type_filters".into(), json!({"filters": types}));
        }
        json!({
            "query": {"status": {"option": "any"}, "filters": filters},
            "sort": {"price": "asc"},
        })
        .to_string()
    }

    #[must_use]
    pub fn search_url(&self) -> String {
        format!("{SITE}/api/trade2/search/poe2/{}", url_segment(&self.league))
    }
}

/// Resultado de una búsqueda sin lectura: id, total y hasta 100 ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ids {
    pub query_id: String,
    pub total: u32,
    pub ids: Vec<String>,
}

impl<H: Http> Client<H> {
    /// Una búsqueda que solo devuelve ids (no lee). No envía nada si el límite lo impide.
    pub fn search_ids(&mut self, q: &AccountQuery, now: u64) -> Result<Ids, TradeError> {
        // Tus anuncios: con tu sesión si la hay (sin ella el trade ya no deja buscar por cuenta).
        let (id, total, ids) = self.search_inner(&q.search_url(), &q.to_json(), now, true)?;
        Ok(Ids {
            query_id: id,
            total,
            ids,
        })
    }
}

/// Anuncio de la pestaña de mercader (compra instantánea con comisión en oro): no es del alijo.
#[must_use]
pub fn is_merchant(r: &Value) -> bool {
    !r["listing"]["fee"].is_null()
}

/// Precio pedido de un anuncio: (cantidad, moneda).
#[must_use]
pub fn asked_price(r: &Value) -> Option<(f64, String)> {
    let p = &r["listing"]["price"];
    Some((p["amount"].as_f64()?, p["currency"].as_str()?.to_owned()))
}

/// Convierte el singular de `properties[0].name` («Ring», «Body Armour») en la clase de la copia
/// («Rings», «Body Armours»), que es lo que usa `build_query`.
fn class_plural(s: &str) -> String {
    if let Some(p) = s.strip_suffix("staff") {
        format!("{p}staves")
    } else if let Some(p) = s.strip_suffix("Staff") {
        format!("{p}Staves")
    } else if s.ends_with('s') {
        s.to_owned()
    } else {
        format!("{s}s")
    }
}

fn mod_kind(key: &str) -> Option<ec_items::ModKind> {
    use ec_items::ModKind as K;
    Some(match key {
        "implicitMods" => K::Implicit,
        "explicitMods" => K::Explicit,
        "runeMods" => K::Rune,
        "enchantMods" => K::Enchant,
        "craftedMods" => K::Crafted,
        "fracturedMods" => K::Fractured,
        "desecratedMods" => K::Desecrated,
        _ => return None,
    })
}

/// Objeto de un anuncio en el formato del parser, para tasarlo con `build_query` (research R4).
#[must_use]
pub fn listed_to_item(item: &Value) -> ec_items::Item {
    use ec_items::{Line, Mod, Rarity};
    let rarity = match Some(u64::from(crate::client::frame_of(item))) {
        Some(0) => Rarity::Normal,
        Some(1) => Rarity::Magic,
        Some(2) => Rarity::Rare,
        Some(3) => Rarity::Unique,
        Some(4) => Rarity::Gem,
        Some(5) => Rarity::Currency,
        _ => Rarity::Other,
    };
    let class = item["properties"][0]["name"]
        .as_str()
        .filter(|n| !n.contains(':') && !n.contains('{'))
        .map_or_else(String::new, |n| class_plural(&ec_items::strip_markup(n)));
    let mut mods = Vec::new();
    let mut display = Vec::new();
    for key in [
        "enchantMods",
        "runeMods",
        "implicitMods",
        "fracturedMods",
        "explicitMods",
        "desecratedMods",
        "craftedMods",
    ] {
        let Some(kind) = mod_kind(key) else { continue };
        let mut section = Vec::new();
        for m in item[key].as_array().into_iter().flatten() {
            let (raw, tier, ranges) = if let Value::String(s) = m {
                (s.clone(), None, Vec::new())
            } else {
                let Some(d) = m["description"].as_str() else {
                    continue;
                };
                let tier = m["mods"][0]["tier"].as_str().map(str::to_owned);
                let ranges = m["mods"][0]["magnitudes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|g| {
                        Some((g["min"].as_str()?.parse().ok()?, g["max"].as_str()?.parse().ok()?))
                    })
                    .collect();
                (d.to_owned(), tier, ranges)
            };
            for line in ec_items::strip_markup(&raw).lines() {
                section.push(Line::Mod(mods.len()));
                mods.push(Mod {
                    values: ec_items::numbers(line),
                    template: ec_items::template(line),
                    text: line.to_owned(),
                    kind,
                    ranges: ranges.clone(),
                    tier: tier.clone(),
                });
            }
        }
        if !section.is_empty() {
            display.push(section);
        }
    }
    let name = item["name"]
        .as_str()
        .filter(|n| !n.is_empty())
        .map(ec_items::strip_markup);
    let base = item["baseType"]
        .as_str()
        .or_else(|| item["typeLine"].as_str())
        .map_or_else(String::new, ec_items::strip_markup);
    ec_items::Item {
        raw: String::new(),
        class,
        rarity,
        name,
        base,
        item_level: item["ilvl"].as_u64().and_then(|n| u32::try_from(n).ok()),
        stack: item["stackSize"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(|n| {
                (
                    n,
                    item["maxStackSize"]
                        .as_u64()
                        .and_then(|m| u32::try_from(m).ok())
                        .unwrap_or(n),
                )
            }),
        quality: None,
        corrupted: item["corrupted"].as_bool().unwrap_or(false),
        unidentified: item["identified"].as_bool() == Some(false),
        mods,
        advanced: true,
        display,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FETCH: &str = include_str!("../tests/fixtures/fetch_anon.json");

    #[test]
    fn account_query_json() {
        let mut q = AccountQuery::new("Conquerors of Wraeclast", "Me#1234");
        let v: Value = serde_json::from_str(&q.to_json()).unwrap();
        assert_eq!(v["query"]["status"]["option"], "any");
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["account"]["input"],
            "Me#1234"
        );
        assert!(v["query"]["filters"]["type_filters"].is_null());
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["sale_type"]["option"], "any",
            "también los objetos sin precio"
        );
        q.category = Some("armour".into());
        q.rarity = Some("rare".into());
        q.price = Some((1.0, 50.0));
        let v: Value = serde_json::from_str(&q.to_json()).unwrap();
        assert_eq!(
            v["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
            "armour"
        );
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["price"]["max"],
            50.0
        );
        assert_eq!(
            v["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "rare"
        );
        let merchant: Value = serde_json::from_str(r#"{"listing":{"fee":5202}}"#).unwrap();
        assert!(is_merchant(&merchant));
        assert!(!is_merchant(&serde_json::json!({"listing": {}})));
        assert!(
            q.search_url()
                .ends_with("/search/poe2/Conquerors%20of%20Wraeclast")
        );
    }

    #[test]
    fn runeforged_rares_keep_their_rarity() {
        let v = serde_json::json!({"frameType": 13, "rarity": "Rare", "name": "Plague Hide"});
        assert_eq!(crate::client::frame_of(&v), 2);
        assert_eq!(listed_to_item(&v).rarity, ec_items::Rarity::Rare);
        assert_eq!(crate::client::frame_of(&serde_json::json!({"frameType": 3})), 3);
    }

    #[test]
    fn listing_to_parser_item() {
        let v: Value = serde_json::from_str(FETCH).unwrap();
        let r = &v["result"][0];
        let item = listed_to_item(&r["item"]);
        assert_eq!(item.class, "Rings");
        assert_eq!(item.rarity, ec_items::Rarity::Rare);
        assert!(item.mods.iter().any(|m| m.kind == ec_items::ModKind::Implicit));
        let cold = item
            .mods
            .iter()
            .find(|m| m.text.starts_with("Adds 9 to 17 Cold"))
            .unwrap();
        assert_eq!(cold.values, vec![9.0, 17.0]);
        assert_eq!(cold.tier.as_deref(), Some("P5"));
        assert_eq!(cold.ranges.len(), 2);
        assert_eq!(asked_price(r), Some((2.0, "aug".into())));
        assert_eq!(class_plural("Body Armour"), "Body Armours");
        assert_eq!(class_plural("Gloves"), "Gloves");
        assert_eq!(class_plural("Quarterstaff"), "Quarterstaves");
    }
}
