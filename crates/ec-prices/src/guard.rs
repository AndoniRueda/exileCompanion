//! Control de peticiones por fuente (T032, FR-014, research.md R9, data-model.md § `source_state`).
//!
//! - Intervalo mínimo de 1 s entre peticiones.
//! - 429/503 → `limited` hasta `Retry-After` (60 s si no lo indica).
//! - Error de red → `offline`; otros errores → `error`. En ambos casos, backoff exponencial de 30 s a
//!   30 min, sin bucles de reintento.
//! - `max-age` de poe.ninja (600 s) siempre es menor que el intervalo de refresco mínimo (10 min), así
//!   que respetarlo no requiere estado adicional.

use ec_core::events::SourceStatus;
use ec_core::time::Timestamp;

use crate::model::{SourceError, short_error};

pub const MIN_INTERVAL_SECS: i64 = 1;
pub const BACKOFF_MIN_SECS: i64 = 30;
pub const BACKOFF_MAX_SECS: i64 = 30 * 60;
pub const DEFAULT_RETRY_AFTER_SECS: i64 = 60;

/// Estado de una fuente: data-model.md `source_state.status`, `.next_allowed_at`, `.last_ok_at`, `.last_error`.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceGuard {
    pub status: SourceStatus,
    pub next_allowed_at: Option<Timestamp>,
    pub last_ok_at: Option<Timestamp>,
    /// Mensaje corto (código HTTP o tipo de error), sin URLs ni datos personales.
    pub last_error: Option<String>,
    last_request_at: Option<Timestamp>,
    backoff_secs: i64,
}

impl Default for SourceGuard {
    fn default() -> Self {
        Self {
            status: SourceStatus::Ok,
            next_allowed_at: None,
            last_ok_at: None,
            last_error: None,
            last_request_at: None,
            backoff_secs: BACKOFF_MIN_SECS,
        }
    }
}

impl SourceGuard {
    /// ¿Se puede hacer una petición ahora?
    #[must_use]
    pub fn can_request(&self, now: Timestamp) -> bool {
        self.next_allowed_at.is_none_or(|t| now >= t)
            && self
                .last_request_at
                .is_none_or(|t| now.0 - t.0 >= MIN_INTERVAL_SECS)
    }

    /// Segundos que faltan para poder pedir (0 si ya se puede).
    #[must_use]
    pub fn wait_secs(&self, now: Timestamp) -> u64 {
        let a = self.next_allowed_at.map_or(0, |t| t.0 - now.0);
        let b = self
            .last_request_at
            .map_or(0, |t| t.0 + MIN_INTERVAL_SECS - now.0);
        u64::try_from(a.max(b).max(0)).unwrap_or(0)
    }

    pub fn on_request(&mut self, now: Timestamp) {
        self.last_request_at = Some(now);
    }

    pub fn on_success(&mut self, now: Timestamp) {
        self.status = SourceStatus::Ok;
        self.last_ok_at = Some(now);
        self.last_error = None;
        self.next_allowed_at = None;
        self.backoff_secs = BACKOFF_MIN_SECS;
    }

    pub fn on_error(&mut self, now: Timestamp, err: &SourceError) {
        self.last_error = Some(short_error(err));
        match err {
            SourceError::Http {
                status: 429 | 503,
                retry_after,
            } => {
                self.status = SourceStatus::Limited;
                let wait = retry_after
                    .and_then(|s| i64::try_from(s).ok())
                    .unwrap_or(DEFAULT_RETRY_AFTER_SECS);
                self.next_allowed_at = Some(now.plus_secs(wait));
            }
            SourceError::Network(_) => self.backoff(now, SourceStatus::Offline),
            // 5xx: la fuente está mal → backoff de toda la fuente.
            SourceError::Http { status: 500.., .. } => self.backoff(now, SourceStatus::Error),
            // 4xx o formato inesperado afectan a una petición concreta (p. ej. una categoría que la liga no
            // tiene): se registra el error pero no se bloquean las demás peticiones a la fuente.
            SourceError::Http { .. } | SourceError::Schema(_) => self.status = SourceStatus::Error,
        }
    }

    fn backoff(&mut self, now: Timestamp, status: SourceStatus) {
        self.status = status;
        self.next_allowed_at = Some(now.plus_secs(self.backoff_secs));
        self.backoff_secs = (self.backoff_secs * 2).min(BACKOFF_MAX_SECS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Timestamp = Timestamp(1_000_000);

    #[test]
    fn min_interval_between_requests() {
        let mut g = SourceGuard::default();
        assert!(g.can_request(T0));
        g.on_request(T0);
        assert!(!g.can_request(T0));
        assert!(g.can_request(T0.plus_secs(1)));
    }

    #[test]
    fn retry_after_is_respected() {
        let mut g = SourceGuard::default();
        g.on_error(
            T0,
            &SourceError::Http {
                status: 429,
                retry_after: Some(120),
            },
        );
        assert_eq!(g.status, SourceStatus::Limited);
        assert!(!g.can_request(T0.plus_secs(119)));
        assert!(g.can_request(T0.plus_secs(120)));
        assert_eq!(g.last_error.as_deref(), Some("HTTP 429"));
    }

    #[test]
    fn exponential_backoff_capped_and_reset() {
        let mut g = SourceGuard::default();
        let mut now = T0;
        let mut waits = Vec::new();
        for _ in 0..8 {
            g.on_error(now, &SourceError::Network("timeout".into()));
            let w = g.next_allowed_at.unwrap().0 - now.0;
            waits.push(w);
            now = g.next_allowed_at.unwrap();
        }
        assert_eq!(waits, vec![30, 60, 120, 240, 480, 960, 1800, 1800]);
        assert_eq!(g.status, SourceStatus::Offline);
        assert_eq!(g.last_error.as_deref(), Some("sin conexión"));
        g.on_success(now);
        assert_eq!(g.status, SourceStatus::Ok);
        g.on_error(
            now,
            &SourceError::Http {
                status: 500,
                retry_after: None,
            },
        );
        assert_eq!(g.next_allowed_at.unwrap().0 - now.0, 30);
        assert_eq!(g.status, SourceStatus::Error);
    }

    #[test]
    fn request_level_errors_do_not_block_the_source() {
        let mut g = SourceGuard::default();
        g.on_error(
            T0,
            &SourceError::Http {
                status: 404,
                retry_after: None,
            },
        );
        assert_eq!(g.status, SourceStatus::Error);
        assert!(g.can_request(T0.plus_secs(1)));
        g.on_error(T0, &SourceError::Schema("falta lines".into()));
        assert!(g.next_allowed_at.is_none());
    }

    #[test]
    fn wait_secs() {
        let mut g = SourceGuard::default();
        g.on_error(
            T0,
            &SourceError::Http {
                status: 503,
                retry_after: None,
            },
        );
        assert_eq!(g.wait_secs(T0), 60);
        assert_eq!(g.wait_secs(T0.plus_secs(100)), 0);
    }
}
