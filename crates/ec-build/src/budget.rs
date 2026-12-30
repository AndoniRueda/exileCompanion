//! Presupuesto en una moneda del trade y reparto de un presupuesto entre slots (spec 008 FR-001,
//! FR-006, FR-008; research R3).

/// Moneda del presupuesto: la que usa el trade en su filtro de precio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Currency {
    Exalted,
    Chaos,
    Divine,
}

impl Currency {
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "exalted" => Self::Exalted,
            "chaos" => Self::Chaos,
            "divine" => Self::Divine,
            _ => return None,
        })
    }

    /// Id de la moneda en el trade (`trade_filters.price.option`).
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Exalted => "exalted",
            Self::Chaos => "chaos",
            Self::Divine => "divine",
        }
    }

    #[must_use]
    pub fn short(self) -> &'static str {
        match self {
            Self::Exalted => "ex",
            Self::Chaos => "c",
            Self::Divine => "div",
        }
    }
}

/// Presupuesto: `None` en `amount` = sin límite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Budget {
    pub amount: Option<f64>,
    pub currency: Currency,
}

impl Budget {
    #[must_use]
    pub fn unlimited(currency: Currency) -> Self {
        Self {
            amount: None,
            currency,
        }
    }

    /// Desde la configuración (0 = sin límite; moneda desconocida = Divine).
    #[must_use]
    pub fn from_config(amount: f64, currency: &str) -> Self {
        Self {
            amount: (amount > 0.0).then_some(amount),
            currency: Currency::from_id(currency).unwrap_or(Currency::Divine),
        }
    }

    /// El presupuesto en Exalted con las tasas (Exalted por unidad de la moneda).
    #[must_use]
    pub fn in_exalted(&self, ex_per_unit: f64) -> Option<f64> {
        self.amount.map(|a| a * ex_per_unit)
    }
}

/// Un candidato para un slot: precio (Exalted) y ganancia.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub price_ex: f64,
    pub gain: f64,
}

const BUCKETS: usize = 200;

/// Mochila de elección múltiple: como mucho un candidato por slot, gasto ≤ `budget_ex` y máxima suma de
/// ganancias. Devuelve el índice elegido de cada slot (`None` = no comprar). Los precios se redondean
/// hacia arriba a 1/200 del presupuesto, así que nunca se pasa.
#[must_use]
pub fn plan(slots: &[Vec<Choice>], budget_ex: f64) -> Vec<Option<usize>> {
    if budget_ex <= 0.0 || slots.is_empty() {
        return vec![None; slots.len()];
    }
    #[allow(clippy::cast_precision_loss)]
    let unit = budget_ex / BUCKETS as f64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cost = |c: &Choice| (c.price_ex / unit).ceil().max(0.0) as usize;
    // best[s][b] = mejor ganancia usando los slots < s con b tramos.
    let mut best = vec![vec![f64::NEG_INFINITY; BUCKETS + 1]; slots.len() + 1];
    best[0][0] = 0.0;
    let mut take = vec![vec![None; BUCKETS + 1]; slots.len()];
    for (s, choices) in slots.iter().enumerate() {
        for b in 0..=BUCKETS {
            let skip = best[s][b];
            if skip > best[s + 1][b] {
                best[s + 1][b] = skip;
                take[s][b] = None;
            }
        }
        for (i, c) in choices.iter().enumerate() {
            let w = cost(c);
            if c.gain <= 0.0 || w > BUCKETS {
                continue;
            }
            for b in w..=BUCKETS {
                let v = best[s][b - w] + c.gain;
                if best[s][b - w].is_finite() && v > best[s + 1][b] {
                    best[s + 1][b] = v;
                    take[s][b] = Some(i);
                }
            }
        }
    }
    let mut b = (0..=BUCKETS)
        .max_by(|x, y| {
            best[slots.len()][*x]
                .partial_cmp(&best[slots.len()][*y])
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0);
    let mut out = vec![None; slots.len()];
    for s in (0..slots.len()).rev() {
        out[s] = take[s][b];
        if let Some(i) = take[s][b] {
            b -= cost(&slots[s][i]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(price_ex: f64, gain: f64) -> Choice {
        Choice { price_ex, gain }
    }

    #[test]
    fn budget_from_config() {
        let b = Budget::from_config(2.0, "divine");
        assert_eq!(b.amount, Some(2.0));
        assert_eq!(b.in_exalted(300.0), Some(600.0));
        assert_eq!(Budget::from_config(0.0, "chaos").amount, None);
        assert_eq!(Budget::from_config(5.0, "mirror").currency, Currency::Divine);
    }

    #[test]
    fn plan_maximises_gain_within_budget() {
        // 100 ex: (60, 10) + (40, 9) = 19 gana a (90, 15) o (60,10)+(30,5)
        let slots = vec![
            vec![c(60.0, 10.0), c(90.0, 15.0)],
            vec![c(40.0, 9.0), c(30.0, 5.0)],
            vec![c(150.0, 50.0)],
        ];
        let p = plan(&slots, 100.0);
        assert_eq!(p, [Some(0), Some(0), None]);
        let spent: f64 = p
            .iter()
            .zip(&slots)
            .filter_map(|(i, s)| i.map(|i| s[i].price_ex))
            .sum();
        assert!(spent <= 100.0);
    }

    #[test]
    fn plan_skips_losses_and_empty_budget() {
        let slots = vec![vec![c(1.0, -3.0)], vec![c(10.0, 2.0)]];
        assert_eq!(plan(&slots, 50.0), [None, Some(0)]);
        assert_eq!(plan(&slots, 0.0), [None, None]);
    }
}
