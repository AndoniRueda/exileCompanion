//! Ligas de `PoE2` (T034, FR-008/FR-009, research.md R7, contracts/core-interfaces.md).
//!
//! - poe.ninja `index-state`: `economyLeagues[]` (`name`, `hardcore`, `indexed`).
//! - poe2scout `/poe2/Leagues`: `[{Value, IsCurrent, DivinePrice}]`.
//!
//! La selección es una función pura con fallback: primaria → secundaria → liga guardada (sin conexión).

use ec_core::events::SourceId;
use ec_core::time::Timestamp;
use serde::Deserialize;

use crate::http::Http;
use crate::model::{League, LeagueKind, SourceError};

pub const NINJA_INDEX_STATE: &str = "https://poe.ninja/poe2/api/data/index-state";
pub const SCOUT_LEAGUES: &str = "https://api.poe2scout.com/poe2/Leagues";

pub trait LeagueSource {
    fn id(&self) -> SourceId;
    fn leagues(&self) -> Result<Vec<League>, SourceError>;
}

#[derive(Deserialize)]
struct NinjaIndex {
    #[serde(rename = "economyLeagues")]
    economy_leagues: Vec<NinjaLeague>,
}

#[derive(Deserialize)]
struct NinjaLeague {
    name: String,
    #[serde(default)]
    hardcore: bool,
    #[serde(default)]
    indexed: bool,
}

/// Interpreta `index-state` de poe.ninja.
pub fn parse_ninja_index(json: &str, at: Timestamp) -> Result<Vec<League>, SourceError> {
    let idx: NinjaIndex = serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    Ok(idx
        .economy_leagues
        .into_iter()
        .map(|l| {
            let kind = LeagueKind::classify(&l.name);
            // poe.ninja solo lista en economyLeagues las ligas activas; la de desafío indexada es la vigente.
            let is_current = kind == LeagueKind::Challenge && (l.indexed || l.hardcore);
            League {
                hardcore: l.hardcore || l.name.starts_with("HC "),
                kind,
                is_current,
                name: l.name,
                source: SourceId::PoeNinja,
                fetched_at: at,
            }
        })
        .collect())
}

#[derive(Deserialize)]
struct ScoutLeague {
    #[serde(rename = "Value")]
    value: String,
    #[serde(rename = "IsCurrent", default)]
    is_current: bool,
}

/// Interpreta `/poe2/Leagues` de poe2scout.
pub fn parse_scout_leagues(json: &str, at: Timestamp) -> Result<Vec<League>, SourceError> {
    let list: Vec<ScoutLeague> =
        serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    Ok(list
        .into_iter()
        .map(|l| {
            let kind = LeagueKind::classify(&l.value);
            let hardcore = l.value.starts_with("HC ") || l.value == "Hardcore";
            League {
                is_current: l.is_current && kind == LeagueKind::Challenge,
                hardcore,
                kind,
                name: l.value,
                source: SourceId::Poe2Scout,
                fetched_at: at,
            }
        })
        .collect())
}

/// `DivinePrice` (Exalted por Divine) de una liga en poe2scout, necesario para convertir sus precios.
pub fn scout_divine_price(json: &str, league: &str) -> Result<f64, SourceError> {
    #[derive(Deserialize)]
    struct L {
        #[serde(rename = "Value")]
        value: String,
        #[serde(rename = "DivinePrice")]
        divine_price: f64,
    }
    let list: Vec<L> = serde_json::from_str(json).map_err(|e| SourceError::Schema(e.to_string()))?;
    list.into_iter()
        .find(|l| l.value == league)
        .map(|l| l.divine_price)
        .filter(|p| *p > 0.0)
        .ok_or_else(|| SourceError::Schema(format!("liga sin DivinePrice: {league}")))
}

pub struct NinjaLeagues<'a>(pub &'a Http);
pub struct ScoutLeagues<'a>(pub &'a Http);

impl LeagueSource for NinjaLeagues<'_> {
    fn id(&self) -> SourceId {
        SourceId::PoeNinja
    }
    fn leagues(&self) -> Result<Vec<League>, SourceError> {
        parse_ninja_index(&self.0.get_text(NINJA_INDEX_STATE)?, Timestamp::now())
    }
}

impl LeagueSource for ScoutLeagues<'_> {
    fn id(&self) -> SourceId {
        SourceId::Poe2Scout
    }
    fn leagues(&self) -> Result<Vec<League>, SourceError> {
        parse_scout_leagues(&self.0.get_text(SCOUT_LEAGUES)?, Timestamp::now())
    }
}

/// Resultado de la selección de liga (US3).
#[derive(Debug, Clone, PartialEq)]
pub struct LeagueSelection {
    /// Ligas disponibles (vacío si ninguna fuente respondió).
    pub leagues: Vec<League>,
    /// Liga que se usará.
    pub selected: Option<String>,
    /// La liga de desafío softcore vigente, si se conoce.
    pub current: Option<String>,
    /// Ninguna fuente respondió: se usa la liga guardada.
    pub offline: bool,
    /// La liga guardada ya no existe (fin de liga, US3-AS3).
    pub saved_missing: Option<String>,
}

/// Selección pura con fallback (contracts/core-interfaces.md `select_current_league`).
#[must_use]
pub fn select_current_league(
    primary: Result<Vec<League>, SourceError>,
    secondary: impl FnOnce() -> Result<Vec<League>, SourceError>,
    saved: Option<&str>,
) -> LeagueSelection {
    let leagues = match primary {
        Ok(l) if !l.is_empty() => l,
        _ => secondary().ok().filter(|l| !l.is_empty()).unwrap_or_default(),
    };
    let offline = leagues.is_empty();
    let current = leagues
        .iter()
        .find(|l| l.is_current && !l.hardcore && l.kind == LeagueKind::Challenge)
        .map(|l| l.name.clone());
    let (selected, saved_missing) = match saved {
        Some(s) if offline => (Some(s.to_owned()), None),
        Some(s) if leagues.iter().any(|l| l.name == s) => (Some(s.to_owned()), None),
        Some(s) => (current.clone(), Some(s.to_owned())),
        None => (current.clone(), None),
    };
    LeagueSelection {
        leagues,
        selected,
        current,
        offline,
        saved_missing,
    }
}
