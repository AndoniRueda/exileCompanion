//! Moneda en que se muestra un valor: Exalted si no llega a 3 Chaos, Chaos si no llega a 1 Divine,
//! Divine si no llega a 1 Mirror y Mirror por encima.

use crate::prices_view::fmt_num;

/// Exalted por unidad de cada moneda (0 = desconocida).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Units {
    pub chaos: f64,
    pub divine: f64,
    pub mirror: f64,
}

impl Units {
    pub fn from_rates(rate: impl Fn(&str) -> Option<f64>) -> Self {
        let r = |id: &str| rate(id).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0);
        Self {
            chaos: r("chaos"),
            divine: r("divine"),
            mirror: r("mirror"),
        }
    }

    /// `(cantidad, id de la moneda del trade)`.
    #[must_use]
    pub fn pick(&self, ex: f64) -> (f64, &'static str) {
        let below = |rate: f64, n: f64| rate <= 0.0 || ex < rate * n;
        if below(self.chaos, 3.0) && (self.chaos > 0.0 || below(self.divine, 1.0)) {
            (ex, "exalted")
        } else if self.chaos > 0.0 && below(self.divine, 1.0) {
            (ex / self.chaos, "chaos")
        } else if self.divine > 0.0 && below(self.mirror, 1.0) {
            (ex / self.divine, "divine")
        } else if self.mirror > 0.0 {
            (ex / self.mirror, "mirror")
        } else {
            (ex, "exalted")
        }
    }

    /// «12 ex», «15 c», «1,2 div», «2 mirror».
    #[must_use]
    pub fn text(&self, ex: f64) -> String {
        let (v, id) = self.pick(ex);
        format!("{} {}", fmt_num(v), abbrev(id))
    }

    /// Etiqueta corta de la cuadrícula del alijo: «<1ex», «3ex», «15c», «1.2div».
    #[must_use]
    pub fn short(&self, ex: f64) -> String {
        if ex < 1.0 {
            return "<1ex".to_owned();
        }
        let (v, id) = self.pick(ex);
        let n = if v < 10.0 && id != "exalted" {
            format!("{:.1}", (v * 10.0).floor() / 10.0)
        } else {
            format!("{v:.0}")
        };
        format!("{n}{}", abbrev(id))
    }
}

pub fn abbrev(id: &str) -> &'static str {
    match id {
        "chaos" => "c",
        "divine" => "div",
        "mirror" => "mirror",
        _ => "ex",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const U: Units = Units {
        chaos: 23.0,
        divine: 357.0,
        mirror: 100_000.0,
    };

    #[test]
    fn thresholds() {
        assert_eq!(U.pick(50.0), (50.0, "exalted"), "menos de 3 chaos (69 ex)");
        let (c, id) = U.pick(341.0);
        assert_eq!(id, "chaos");
        assert!((c - 341.0 / 23.0).abs() < 1e-9);
        assert_eq!(U.pick(714.0).1, "divine");
        assert_eq!(U.pick(250_000.0).1, "mirror");
        assert_eq!(U.short(0.4), "<1ex");
        assert_eq!(U.short(341.0), "15c");
        assert_eq!(U.short(500.0), "1.4div");
    }

    #[test]
    fn unknown_rates_fall_back() {
        let none = Units::default();
        assert_eq!(none.pick(5000.0), (5000.0, "exalted"));
        let no_chaos = Units {
            divine: 357.0,
            ..Units::default()
        };
        assert_eq!(no_chaos.pick(100.0).1, "exalted");
        assert_eq!(no_chaos.pick(700.0).1, "divine");
    }
}
