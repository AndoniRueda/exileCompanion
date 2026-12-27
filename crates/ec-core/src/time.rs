//! Marcas de tiempo UTC, antigüedad y formato en español.

use std::time::{SystemTime, UNIX_EPOCH};

/// Segundos desde la época Unix, en UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Timestamp(pub i64);

impl Timestamp {
    #[must_use]
    pub fn now() -> Self {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self(i64::try_from(secs).unwrap_or(i64::MAX))
    }

    #[must_use]
    pub fn plus_secs(self, secs: i64) -> Self {
        Self(self.0.saturating_add(secs))
    }

    /// Día UTC en formato `YYYY-MM-DD` (data-model.md `price_daily.day`).
    #[must_use]
    pub fn utc_day(self) -> String {
        let (y, m, d) = civil_from_days(self.0.div_euclid(86_400));
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// Hora y minuto UTC desplazados por `offset_secs` (para "actualizado a las HH:MM").
    #[must_use]
    pub fn hh_mm(self, offset_secs: i64) -> String {
        let s = (self.0 + offset_secs).rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
    }
}

/// Antigüedad en segundos; nunca negativa aunque el reloj del sistema esté desajustado.
#[must_use]
pub fn age_secs(now: Timestamp, fetched_at: Timestamp) -> u64 {
    u64::try_from(now.0.saturating_sub(fetched_at.0)).unwrap_or(0)
}

/// "hace unos segundos", "hace 12 min", "hace 3 h", "hace 2 días".
#[must_use]
pub fn format_age_es(secs: u64) -> String {
    match secs {
        0..60 => "hace unos segundos".to_owned(),
        60..3_600 => format!("hace {} min", secs / 60),
        3_600..86_400 => format!("hace {} h", secs / 3_600),
        _ => {
            let d = secs / 86_400;
            if d == 1 {
                "hace 1 día".to_owned()
            } else {
                format!("hace {d} días")
            }
        }
    }
}

/// Algoritmo de Howard Hinnant: días desde 1970-01-01 → (año, mes, día).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_never_negative() {
        assert_eq!(age_secs(Timestamp(100), Timestamp(200)), 0);
        assert_eq!(age_secs(Timestamp(200), Timestamp(100)), 100);
    }

    #[test]
    fn format_age() {
        assert_eq!(format_age_es(5), "hace unos segundos");
        assert_eq!(format_age_es(12 * 60 + 30), "hace 12 min");
        assert_eq!(format_age_es(3 * 3600), "hace 3 h");
        assert_eq!(format_age_es(86_400), "hace 1 día");
        assert_eq!(format_age_es(3 * 86_400), "hace 3 días");
    }

    #[test]
    fn utc_day_boundaries() {
        assert_eq!(Timestamp(0).utc_day(), "1970-01-01");
        // 2026-12-27T23:59:00Z y 2026-12-28T00:01:00Z
        assert_eq!(Timestamp(1_798_415_940).utc_day(), "2026-12-27");
        assert_eq!(Timestamp(1_798_416_060).utc_day(), "2026-12-28");
        assert_eq!(Timestamp(951_782_400).utc_day(), "2000-02-29");
        assert_eq!(Timestamp(-1).utc_day(), "1969-12-31");
    }

    #[test]
    fn hh_mm() {
        assert_eq!(Timestamp(1_798_415_940).hh_mm(0), "23:59");
        assert_eq!(Timestamp(1_798_415_940).hh_mm(3600), "00:59");
    }
}
