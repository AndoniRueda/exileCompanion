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
    /// Con la sesión del usuario (`POESESSID`): solo para leer sus propios anuncios (el alijo).
    fn get_session(&self, url: &str, _session: Option<&str>) -> Result<Response, NetError> {
        self.get(url)
    }
    fn post_json_session(&self, url: &str, body: &str, _session: Option<&str>) -> Result<Response, NetError> {
        self.post_json(url, body)
    }
}

/// Cabecera `Cookie` con la sesión; `None` si no es un valor válido (solo hexadecimal).
fn session_cookie(session: Option<&str>) -> Option<String> {
    let s = session?.trim();
    (!s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("POESESSID={s}"))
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

    fn get_session(&self, url: &str, session: Option<&str>) -> Result<Response, NetError> {
        Self::check(url)?;
        let mut req = self.agent.get(url);
        if let Some(c) = session_cookie(session) {
            req = req.header("Cookie", &c);
        }
        Self::finish(req.call())
    }

    fn post_json_session(&self, url: &str, body: &str, session: Option<&str>) -> Result<Response, NetError> {
        Self::check(url)?;
        let mut req = self.agent.post(url).header("Content-Type", "application/json");
        if let Some(c) = session_cookie(session) {
            req = req.header("Cookie", &c);
        }
        Self::finish(req.send(body))
    }
}

#[cfg(test)]
mod tests {
    use super::session_cookie;

    #[test]
    fn only_hex_sessions_become_a_cookie() {
        assert_eq!(session_cookie(Some(" ab12CD ")).as_deref(), Some("POESESSID=ab12CD"));
        assert_eq!(session_cookie(Some("ab;cd")), None);
        assert_eq!(session_cookie(Some("")), None);
        assert_eq!(session_cookie(None), None);
    }
}
