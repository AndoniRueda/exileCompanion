//! Cliente HTTP mínimo e inyectable (los tests no usan la red).

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Cabeceras con el nombre en minúsculas.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetError;

pub trait Http: Send + Sync {
    fn get(&self, url: &str) -> Result<Response, NetError>;
    fn post_json(&self, url: &str, body: &str) -> Result<Response, NetError>;
}

/// `ureq` con TLS del sistema y User-Agent genérico. Solo admite URLs del trade oficial.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqHttp {
    #[must_use]
    pub fn new() -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .user_agent(concat!("exileCompanion/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .max_redirects(0)
            .tls_config(tls)
            .build();
        Self { agent: config.into() }
    }

    fn finish(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Response, NetError> {
        let mut resp = resp.map_err(|_| NetError)?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_ascii_lowercase(), v.to_str().ok()?.to_owned())))
            .collect();
        let body = resp
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_string()
            .map_err(|_| NetError)?;
        Ok(Response {
            status,
            headers,
            body,
        })
    }

    fn check(url: &str) -> Result<(), NetError> {
        if url.starts_with(concat!("https://www.pathofexile.com", "/api/trade2/")) {
            Ok(())
        } else {
            Err(NetError)
        }
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str) -> Result<Response, NetError> {
        Self::check(url)?;
        Self::finish(self.agent.get(url).call())
    }

    fn post_json(&self, url: &str, body: &str) -> Result<Response, NetError> {
        Self::check(url)?;
        Self::finish(
            self.agent
                .post(url)
                .header("Content-Type", "application/json")
                .send(body),
        )
    }
}
