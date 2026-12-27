//! Cliente HTTP mínimo (research.md R8): `ureq` síncrono con TLS del sistema (`SChannel`) y
//! User-Agent genérico sin datos personales.

use std::fmt::Write as _;
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::model::SourceError;

pub const USER_AGENT: &str = concat!("exileCompanion/", env!("CARGO_PKG_VERSION"));

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    #[must_use]
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .tls_config(tls)
            .build();
        Self { agent: config.into() }
    }

    /// GET que devuelve el cuerpo como texto. Los 429/503 incluyen `Retry-After` si la fuente lo envía.
    pub fn get_text(&self, url: &str) -> Result<String, SourceError> {
        let mut resp = self
            .agent
            .get(url)
            .call()
            .map_err(|e| SourceError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok());
            return Err(SourceError::Http { status, retry_after });
        }
        resp.body_mut()
            .read_to_string()
            .map_err(|e| SourceError::Network(e.to_string()))
    }
}

/// Codifica un valor para la query (`Conquerors of Wraeclast` → `Conquerors%20of%20Wraeclast`).
#[must_use]
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_league_names() {
        assert_eq!(
            super::encode("Conquerors of Wraeclast"),
            "Conquerors%20of%20Wraeclast"
        );
        assert_eq!(super::encode("HC Liga/ñ"), "HC%20Liga%2F%C3%B1");
    }
}
