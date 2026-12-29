//! Valor estimado a partir de los anuncios (FR-007b, research R6). Cálculo estadístico, no un modelo.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reliability {
    High,
    Medium,
    Low,
}

impl Reliability {
    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::High => "Alta",
            Self::Medium => "Media",
            Self::Low => "Baja",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub value_ex: f64,
    pub min_ex: f64,
    pub max_ex: f64,
    pub reliability: Reliability,
    /// Anuncios usados tras descartar atípicos.
    pub used: usize,
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
    }
}

/// Precios en Exalted (`None` = sin tasa conocida, no cuentan).
#[must_use]
pub fn estimate(prices_ex: &[Option<f64>]) -> Option<Estimate> {
    let mut v: Vec<f64> = prices_ex
        .iter()
        .flatten()
        .copied()
        .filter(|p| p.is_finite() && *p > 0.0)
        .collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    // El precio de mercado está en los más baratos: los caros (p. ej. la mitad de los anuncios en divine)
    // no deben arrastrar la mediana. Referencia = mediana de la mitad barata.
    let cheap_median = |s: &[f64]| median(&s[..s.len().div_ceil(2).max(3).min(s.len())]);
    // 1. Cebos: muy por debajo de la referencia.
    let r = cheap_median(&v);
    let kept: Vec<f64> = v.iter().copied().filter(|p| *p >= 0.5 * r).collect();
    let kept = if kept.is_empty() { v } else { kept };
    // 2. Grupo de mercado: hasta el doble de la referencia barata (sin los cebos).
    let base = cheap_median(&kept);
    let group: Vec<f64> = kept.iter().copied().filter(|p| *p <= 2.0 * base).collect();
    let kept = if group.is_empty() { kept } else { group };
    let (min, max) = (kept[0], kept[kept.len() - 1]);
    let spread = max / min;
    let reliability = if kept.len() >= 8 && spread <= 2.0 {
        Reliability::High
    } else if kept.len() >= 3 && spread <= 4.0 {
        Reliability::Medium
    } else {
        Reliability::Low
    };
    Some(Estimate {
        value_ex: median(&kept),
        min_ex: min,
        max_ex: max,
        reliability,
        used: kept.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[f64]) -> Vec<Option<f64>> {
        v.iter().map(|x| Some(*x)).collect()
    }

    #[test]
    fn discards_bait_and_outliers() {
        let e = estimate(&s(&[0.1, 10.0, 11.0, 12.0, 12.0, 13.0, 14.0, 15.0, 16.0, 200.0])).unwrap();
        assert_eq!(e.used, 8);
        assert!((e.min_ex - 10.0).abs() < 1e-9 && (e.max_ex - 16.0).abs() < 1e-9);
        assert!((e.value_ex - 12.5).abs() < 1e-9);
        assert_eq!(e.reliability, Reliability::High);
    }

    #[test]
    fn expensive_half_does_not_drag_the_value() {
        // 5 anuncios a 10–15 ex y 5 a 1–2 div (~357 ex): el mercado son los baratos.
        let e = estimate(&s(&[
            10.0, 10.0, 10.0, 14.0, 15.0, 357.0, 357.0, 357.0, 357.0, 714.0,
        ]))
        .unwrap();
        assert!((e.value_ex - 10.0).abs() < 1e-9, "{e:?}");
        assert!((e.min_ex - 10.0).abs() < 1e-9 && (e.max_ex - 15.0).abs() < 1e-9);
        assert_eq!(e.used, 5);
    }

    #[test]
    fn few_results_are_low_confidence() {
        assert_eq!(estimate(&s(&[5.0, 6.0])).unwrap().reliability, Reliability::Low);
        assert_eq!(
            estimate(&s(&[5.0, 6.0, 9.0])).unwrap().reliability,
            Reliability::Medium
        );
        assert_eq!(estimate(&[None, None]), None);
        assert_eq!(estimate(&[]), None);
    }

    #[test]
    fn unknown_currencies_do_not_count() {
        let e = estimate(&[Some(4.0), None, Some(6.0), Some(5.0)]).unwrap();
        assert_eq!(e.used, 3);
        assert!((e.value_ex - 5.0).abs() < 1e-9);
    }
}
