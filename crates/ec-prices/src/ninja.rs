//! Precios de poe.ninja, fuente primaria (T041, research.md R7).
//!
//! `GET /poe2/api/economy/exchange/current/overview?league=<liga>&type=<Categoría>` →
//! `{core: {rates: {exalted, chaos}, primary: "divine"}, lines: [{id, primaryValue, volumePrimaryValue, sparkline}], items: [{id, name, image}]}`.
//! `primaryValue` está en Divine.

use std::collections::HashMap;

use ec_core::events::SourceId;
use serde::Deserialize;

use crate::http::{Http, encode};
use crate::model::{Category, PriceLine, SourceError};

pub trait PriceSource {
    fn id(&self) -> SourceId;
    fn fetch(&self, league: &str, category: Category) -> Result<Vec<PriceLine>, SourceError>;
}

#[derive(Deserialize)]
struct Overview {
    core: Core,
    lines: Vec<Line>,
    #[serde(default)]
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Core {
    rates: Rates,
}

#[derive(Deserialize)]
struct Rates {
    exalted: f64,
    #[serde(default)]
    chaos: Option<f64>,
}

#[derive(Deserialize)]
struct Line {
    id: String,
    #[serde(rename = "primaryValue")]
    primary_value: f64,
    #[serde(rename = "volumePrimaryValue", default)]
    volume: Option<f64>,
    #[serde(default)]
    sparkline: Option<Sparkline>,
}

#[derive(Deserialize)]
struct Sparkline {
    #[serde(rename = "totalChange", default)]
    total_change: Option<f64>,
    #[serde(default)]
    data: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    name: String,
    #[serde(default)]
    image: Option<String>,
}

/// Interpreta la respuesta de `overview`. Campos obligatorios: `core.rates.exalted`, `lines[].id`,
/// `lines[].primaryValue`; si faltan, `SourceError::Schema` (nunca panic).
pub fn parse_overview(json: &str, category: Category) -> Result<Vec<PriceLine>, SourceError> {
    let o: Overview = serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    if o.core.rates.exalted <= 0.0 {
        return Err(SourceError::Schema("core.rates.exalted no válido".into()));
    }
    let items: HashMap<&str, &Item> = o.items.iter().map(|i| (i.id.as_str(), i)).collect();
    Ok(o.lines
        .iter()
        .filter(|l| l.primary_value.is_finite() && l.primary_value > 0.0)
        .map(|l| {
            let item = items.get(l.id.as_str());
            PriceLine {
                item_id: l.id.clone(),
                name: item.map_or_else(|| l.id.clone(), |i| i.name.clone()),
                category: category.ninja_type().to_owned(),
                value_divine: l.primary_value,
                exalted_per_divine: o.core.rates.exalted,
                chaos_per_divine: o.core.rates.chaos.unwrap_or(0.0),
                trend_7d: l.sparkline.as_ref().and_then(|s| s.total_change),
                volume: l.volume,
                icon_url: item.and_then(|i| i.image.clone()),
                sparkline: l.sparkline.as_ref().map_or_else(Vec::new, |s| {
                    crate::model::clean_series(s.data.iter().flatten().copied())
                }),
            }
        })
        .collect())
}

pub struct NinjaPrices<'a>(pub &'a Http);

impl PriceSource for NinjaPrices<'_> {
    fn id(&self) -> SourceId {
        SourceId::PoeNinja
    }

    fn fetch(&self, league: &str, category: Category) -> Result<Vec<PriceLine>, SourceError> {
        let url = format!(
            "https://poe.ninja/poe2/api/economy/exchange/current/overview?league={}&type={}",
            encode(league),
            category.ninja_type()
        );
        parse_overview(&self.0.get_text(&url)?, category)
    }
}
