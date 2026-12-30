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
pub use client::{Client, Listing, SearchResult, base_icons, listed_item};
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
    /// El trade rechazó la búsqueda y dijo por qué (HTTP 400 con `error.message`).
    Rejected(String),
    Format(String),
}

/// Mensaje en español para los rechazos conocidos del trade; el original si no se conoce.
fn rejected_es(msg: &str) -> String {
    if msg.contains("too complex") {
        "el trade rechaza la búsqueda por compleja: sin iniciar sesión ya no deja buscar los anuncios de          una cuenta"
            .to_owned()
    } else {
        format!("el trade rechazó la búsqueda: {msg}")
    }
}

/// Error de una respuesta que no es 200: con el motivo del trade si lo trae.
#[must_use]
pub fn http_error(status: u16, body: &str) -> TradeError {
    let msg = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(|m| m.replace('\n', " ")));
    match msg {
        Some(m) if status == 400 => TradeError::Rejected(m),
        _ => TradeError::Http(status),
    }
}

impl std::fmt::Display for TradeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wait(s) => write!(f, "límite de peticiones: espera {s} s"),
            Self::Network => f.write_str("sin conexión con el trade"),
            Self::Http(c) => write!(f, "el trade respondió HTTP {c}"),
            Self::Rejected(m) => f.write_str(&rejected_es(m)),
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

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn rejected_queries_say_why() {
        let body = r#"{"error":{"code":2,"message":"Query is too complex. Please reduce the amount of filters used.\nLogging in will increase this limit."}}"#;
        let e = http_error(400, body);
        assert!(matches!(e, TradeError::Rejected(_)));
        assert!(e.to_string().contains("iniciar sesión"));
        assert_eq!(http_error(500, body), TradeError::Http(500));
        assert_eq!(http_error(400, "basura"), TradeError::Http(400));
    }
}
