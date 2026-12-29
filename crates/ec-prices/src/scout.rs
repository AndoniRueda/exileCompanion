//! Precios de poe2scout, fuente de reserva (T042, research.md R7).
//!
//! `GET /poe2/Leagues/<liga>/Currencies/ByCategory?category=<c>&page=<n>&perPage=<m>` →
//! `{CurrentPage, Pages, Items: [{ApiId, Text, CurrentPrice, CurrentQuantity, IconUrl, PriceLogs}]}`.
//! `CurrentPrice` está en la moneda base de la liga (Exalted); se convierte a Divine con su `DivinePrice`.

use ec_core::events::SourceId;
use serde::Deserialize;

use crate::http::{Http, encode};
use crate::league::{SCOUT_LEAGUES, scout_divine_price};
use crate::model::{Category, PriceLine, SourceError};
use crate::ninja::PriceSource;

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "Pages", default)]
    pages: u32,
    #[serde(rename = "Items")]
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "ApiId")]
    api_id: String,
    #[serde(rename = "Text")]
    text: String,
    #[serde(rename = "CurrentPrice")]
    current_price: Option<f64>,
    #[serde(rename = "CurrentQuantity", default)]
    current_quantity: Option<f64>,
    #[serde(rename = "IconUrl", default)]
    icon_url: Option<String>,
    #[serde(rename = "PriceLogs", default)]
    price_logs: Vec<Option<PriceLog>>,
}

#[derive(Deserialize)]
struct PriceLog {
    #[serde(rename = "Price")]
    price: f64,
}

/// Interpreta una página. Devuelve las líneas y el número total de páginas.
pub fn parse_page(
    json: &str,
    category: Category,
    exalted_per_divine: f64,
) -> Result<(Vec<PriceLine>, u32), SourceError> {
    if exalted_per_divine <= 0.0 {
        return Err(SourceError::Schema("DivinePrice no válido".into()));
    }
    let p: Page = serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    let lines = p
        .items
        .into_iter()
        .filter_map(|i| {
            let price = i.current_price.filter(|v| v.is_finite() && *v > 0.0)?;
            // PriceLogs va del más reciente al más antiguo (hasta 7 días).
            let logs: Vec<f64> = i
                .price_logs
                .iter()
                .flatten()
                .map(|l| l.price)
                .filter(|v| *v > 0.0)
                .collect();
            let trend = match (logs.first(), logs.last()) {
                (Some(new), Some(old)) if logs.len() > 1 => Some((new / old - 1.0) * 100.0),
                _ => None,
            };
            Some(PriceLine {
                item_id: i.api_id,
                name: i.text,
                category: category.ninja_type().to_owned(),
                value_divine: price / exalted_per_divine,
                exalted_per_divine,
                chaos_per_divine: 0.0,
                trend_7d: trend,
                volume: i.current_quantity,
                icon_url: i.icon_url,
                // Misma forma que la serie de poe.ninja: % acumulado respecto al día más antiguo.
                sparkline: match logs.last() {
                    Some(old) if logs.len() > 1 => {
                        crate::model::clean_series(logs.iter().rev().map(|v| (v / old - 1.0) * 100.0))
                    }
                    _ => Vec::new(),
                },
            })
        })
        .collect();
    Ok((lines, p.pages.max(1)))
}

/// Fuente poe2scout. Consulta `DivinePrice` de la liga una vez por instancia.
pub struct ScoutPrices<'a> {
    http: &'a Http,
    divine_price: std::cell::OnceCell<Result<f64, SourceError>>,
}

impl<'a> ScoutPrices<'a> {
    #[must_use]
    pub fn new(http: &'a Http) -> Self {
        Self {
            http,
            divine_price: std::cell::OnceCell::new(),
        }
    }

    fn divine_price(&self, league: &str) -> Result<f64, SourceError> {
        self.divine_price
            .get_or_init(|| scout_divine_price(&self.http.get_text(SCOUT_LEAGUES)?, league))
            .clone()
    }
}

impl PriceSource for ScoutPrices<'_> {
    fn id(&self) -> SourceId {
        SourceId::Poe2Scout
    }

    fn fetch(&self, league: &str, category: Category) -> Result<Vec<PriceLine>, SourceError> {
        let Some(cat) = category.scout_category() else {
            return Ok(Vec::new());
        };
        let rate = self.divine_price(league)?;
        let mut out = Vec::new();
        let mut page = 1;
        loop {
            let url = format!(
                "https://api.poe2scout.com/poe2/Leagues/{}/Currencies/ByCategory?category={cat}&page={page}&perPage=200",
                encode(league)
            );
            let (lines, pages) = parse_page(&self.http.get_text(&url)?, category, rate)?;
            out.extend(lines);
            if page >= pages || page >= 10 {
                break;
            }
            page += 1;
        }
        Ok(out)
    }
}

/// Precio de un único en poe2scout (spec 004 FR-005a). `value_ex` en Exalted.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct UniquePrice {
    pub name: String,
    pub base: String,
    pub value_ex: f64,
    /// Hasta 7 días, % acumulado respecto al más antiguo (como `PriceLine::sparkline`).
    pub sparkline: Vec<f64>,
    pub icon_url: Option<String>,
}

#[derive(Deserialize)]
struct UniquePage {
    #[serde(rename = "Pages", default)]
    pages: u32,
    #[serde(rename = "Items")]
    items: Vec<UniqueItem>,
}

#[derive(Deserialize)]
struct UniqueItem {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Type")]
    base: String,
    #[serde(rename = "CurrentPrice")]
    current_price: Option<f64>,
    #[serde(rename = "IconUrl", default)]
    icon_url: Option<String>,
    #[serde(rename = "PriceLogs", default)]
    price_logs: Vec<Option<PriceLog>>,
}

/// Página de `Uniques/ByCategory`: precios en Exalted y nº de páginas.
pub fn parse_uniques(json: &str) -> Result<(Vec<UniquePrice>, u32), SourceError> {
    let p: UniquePage = serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    let out = p
        .items
        .into_iter()
        .filter_map(|i| {
            let value_ex = i.current_price.filter(|v| v.is_finite() && *v > 0.0)?;
            let logs: Vec<f64> = i
                .price_logs
                .iter()
                .flatten()
                .map(|l| l.price)
                .filter(|v| *v > 0.0)
                .collect();
            let sparkline = match logs.last() {
                Some(old) if logs.len() > 1 => {
                    crate::model::clean_series(logs.iter().rev().map(|v| (v / old - 1.0) * 100.0))
                }
                _ => Vec::new(),
            };
            Some(UniquePrice {
                name: i.name,
                base: i.base,
                value_ex,
                sparkline,
                icon_url: i.icon_url,
            })
        })
        .collect();
    Ok((out, p.pages.max(1)))
}

/// Categorías de únicos (`Items/Categories` → `UniqueCategories[].ApiId`).
pub fn parse_unique_categories(json: &str) -> Result<Vec<String>, SourceError> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    let cats: Vec<String> = v["UniqueCategories"]
        .as_array()
        .ok_or_else(|| SourceError::Schema("sin UniqueCategories".into()))?
        .iter()
        .filter_map(|c| c["ApiId"].as_str().map(str::to_owned))
        .collect();
    Ok(cats)
}

/// Todos los únicos de la liga con precio (una petición por categoría y página de 200).
pub fn fetch_uniques(http: &Http, league: &str) -> Result<Vec<UniquePrice>, SourceError> {
    let base = format!("https://api.poe2scout.com/poe2/Leagues/{}", encode(league));
    let cats = parse_unique_categories(&http.get_text(&format!("{base}/Items/Categories"))?)?;
    let mut out = Vec::new();
    for cat in cats {
        let mut page = 1;
        loop {
            let url = format!(
                "{base}/Uniques/ByCategory?category={}&page={page}&perPage=200",
                encode(&cat)
            );
            let (items, pages) = parse_uniques(&http.get_text(&url)?)?;
            out.extend(items);
            if page >= pages || page >= 10 {
                break;
            }
            page += 1;
        }
    }
    Ok(out)
}
