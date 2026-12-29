//! Tipos de datos de ligas y precios (data-model.md § league, § price).

use std::fmt;

use ec_core::events::SourceId;
use ec_core::time::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeagueKind {
    Challenge,
    Permanent,
}

impl LeagueKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Challenge => "challenge",
            Self::Permanent => "permanent",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        if s == "permanent" {
            Self::Permanent
        } else {
            Self::Challenge
        }
    }

    /// Standard/Hardcore y los restos de acceso anticipado se consideran permanentes.
    #[must_use]
    pub fn classify(name: &str) -> Self {
        let n = name.to_ascii_lowercase();
        if matches!(n.as_str(), "standard" | "hardcore") || n.contains("early access") {
            Self::Permanent
        } else {
            Self::Challenge
        }
    }
}

/// data-model.md `league.*`.
#[derive(Debug, Clone, PartialEq)]
pub struct League {
    pub name: String,
    pub hardcore: bool,
    pub kind: LeagueKind,
    pub is_current: bool,
    pub source: SourceId,
    pub fetched_at: Timestamp,
}

/// Categorías comerciables que se descargan (research.md R7, FR-010).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Currency,
    Fragments,
    Runes,
    Ritual,
    Breach,
    Expedition,
    Delirium,
    Abyss,
    Essences,
    SoulCores,
    Idols,
    UncutGems,
    LineageSupportGems,
    Verisium,
}

impl Category {
    pub const ALL: [Category; 14] = [
        Category::Currency,
        Category::Fragments,
        Category::Runes,
        Category::Ritual,
        Category::Breach,
        Category::Expedition,
        Category::Delirium,
        Category::Abyss,
        Category::Essences,
        Category::SoulCores,
        Category::Idols,
        Category::UncutGems,
        Category::LineageSupportGems,
        Category::Verisium,
    ];

    /// Valor de `type=` en poe.ninja (también es el nombre que se guarda en `price.category`).
    #[must_use]
    pub fn ninja_type(self) -> &'static str {
        match self {
            Category::Currency => "Currency",
            Category::Fragments => "Fragments",
            Category::Runes => "Runes",
            Category::Ritual => "Ritual",
            Category::Breach => "Breach",
            Category::Expedition => "Expedition",
            Category::Delirium => "Delirium",
            Category::Abyss => "Abyss",
            Category::Essences => "Essences",
            Category::SoulCores => "SoulCores",
            Category::Idols => "Idols",
            Category::UncutGems => "UncutGems",
            Category::LineageSupportGems => "LineageSupportGems",
            Category::Verisium => "Verisium",
        }
    }

    /// Categoría equivalente en poe2scout, si existe.
    #[must_use]
    pub fn scout_category(self) -> Option<&'static str> {
        Some(match self {
            Category::Currency => "currency",
            Category::Fragments => "fragments",
            Category::Runes => "runes",
            Category::Ritual => "ritual",
            Category::Breach => "breach",
            Category::Expedition => "expedition",
            Category::Delirium => "delirium",
            Category::Abyss => "abyss",
            Category::Essences => "essences",
            Category::Idols => "idol",
            Category::UncutGems => "uncutgems",
            Category::LineageSupportGems => "lineagesupportgems",
            Category::Verisium => "verisium",
            Category::SoulCores => return None,
        })
    }
}

/// Una línea de precio tal como la entrega una fuente (data-model.md `price.*`, sin liga ni fechas).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PriceLine {
    pub item_id: String,
    pub name: String,
    pub category: String,
    pub value_divine: f64,
    pub exalted_per_divine: f64,
    /// 0 si la fuente no da la tasa a Chaos.
    pub chaos_per_divine: f64,
    pub trend_7d: Option<f64>,
    pub volume: Option<f64>,
    pub icon_url: Option<String>,
    /// Hasta 7 valores diarios, del más antiguo al más reciente, en % acumulado respecto al primero
    /// (spec 002 FR-007). Vacío si la fuente no da serie.
    pub sparkline: Vec<f64>,
}

/// Deja como mucho los 7 últimos valores finitos.
#[must_use]
pub fn clean_series(v: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut out: Vec<f64> = v.into_iter().filter(|x| x.is_finite()).collect();
    if out.len() > 7 {
        out.drain(..out.len() - 7);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// Sin conexión, DNS, timeout…
    Network(String),
    /// Respuesta HTTP no satisfactoria (`retry_after` en segundos si la fuente lo indica).
    Http { status: u16, retry_after: Option<u64> },
    /// Falta un campo obligatorio o el JSON no es válido.
    Schema(String),
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::Network(e) => write!(f, "sin conexión ({e})"),
            SourceError::Http { status, .. } => write!(f, "HTTP {status}"),
            SourceError::Schema(e) => write!(f, "formato inesperado ({e})"),
        }
    }
}

/// Mensaje corto para `source_state.last_error`: sin URLs ni datos personales (data-model.md).
#[must_use]
pub fn short_error(e: &SourceError) -> String {
    match e {
        SourceError::Network(_) => "sin conexión".to_owned(),
        SourceError::Http { status, .. } => format!("HTTP {status}"),
        SourceError::Schema(_) => "formato inesperado".to_owned(),
    }
}
