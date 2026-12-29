//! Price check con el trade oficial de `PoE2` (spec 003, contracts/trade.md).
//!
//! Uso anónimo y a mano: cada búsqueda la provoca una pulsación del usuario; se respetan siempre las
//! cabeceras `X-Rate-Limit-*` y `Retry-After` (constitución I). Nunca se guardan ni registran nombres
//! de cuenta, de personaje ni mensajes de compra de otros jugadores.

pub mod account;
pub mod client;
pub mod data;
pub mod estimate;
pub mod http;
pub mod limiter;
pub mod query;

pub use account::{AccountQuery, Ids, Sale, asked_price, is_merchant, listed_to_item};
pub use client::{Client, Listing, SearchResult, listed_item};
pub use data::{StatIndex, TradeData};
pub use estimate::{Estimate, Reliability, estimate};
pub use http::{Http, NetError, Response, UreqHttp};
pub use query::{Filter, Mode, Query, build_query};

/// Raíz de todas las peticiones.
pub const SITE: &str = "https://www.pathofexile.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TradeError {
    /// El límite de peticiones obliga a esperar estos segundos (no se ha enviado nada).
    Wait(u64),
    Network,
    Http(u16),
    Format(String),
}

impl std::fmt::Display for TradeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wait(s) => write!(f, "límite de peticiones: espera {s} s"),
            Self::Network => f.write_str("sin conexión con el trade"),
            Self::Http(c) => write!(f, "el trade respondió HTTP {c}"),
            Self::Format(e) => write!(f, "respuesta inesperada del trade ({e})"),
        }
    }
}

/// Codifica un segmento de URL (la liga lleva espacios).
#[must_use]
pub fn url_segment(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
