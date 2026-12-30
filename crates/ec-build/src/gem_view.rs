//! Supports de una skill frente a la guía, como fichas de color (spec 009 US1; research R1).
//!
//! - verde (`Match`): el mismo support que la guía;
//! - amarillo (`LowerTier`): la misma gema en otra versión, y pasar a la de la guía sube el DPS;
//! - rojo (`Swap`): la guía lleva otro en su lugar y cambiarlo sube el DPS;
//! - morado (`Keep`): la guía lleva otro (o otra versión), pero cambiarlo no sube el DPS: el tuyo rinde más;
//! - `Missing` / `Extra`: sin pareja.

use crate::guide_pob::GemDump;

/// Por debajo de este % de DPS, el cambio no cuenta como mejora (ruido del cálculo).
pub const SAME_DPS_PCT: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportState {
    Match,
    LowerTier,
    Swap,
    Keep,
    Missing,
    Extra,
}

/// Un support en la vista de gemas.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    pub name: String,
    pub gem_id: String,
    pub attr: String,
    pub state: SupportState,
    /// El de la guía con el que se compara (amarillo, rojo y morado): (nombre, id, atributo).
    pub guide: Option<(String, String, String)>,
    /// % de DPS del cambio: pasar al de la guía, añadir (falta) o quitar (sobra).
    pub dps_pct: Option<f64>,
}

/// El nombre sin «I/II/III…»: dos versiones de la misma gema lo comparten.
#[must_use]
pub fn tier_base(name: &str) -> &str {
    for s in [" V", " IV", " III", " II", " I"] {
        if let Some(b) = name.strip_suffix(s) {
            return b;
        }
    }
    name
}

/// Un cambio que calcular con PoB2: en el hueco `index` del grupo, la gema `gem` (vacía = quitar).
pub type Variant = Vec<(usize, String)>;

/// Plan de cálculo de una skill: qué variantes pedir y cómo leer sus resultados.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan<'a> {
    own: Vec<(usize, &'a GemDump)>,
    guide: Vec<&'a GemDump>,
    /// Tuyo (posición en `own`) → guía (posición en `guide`): mismo nombre.
    matched: Vec<(usize, usize)>,
    /// Misma gema en otra versión.
    tiers: Vec<(usize, usize)>,
    rest_own: Vec<usize>,
    rest_guide: Vec<usize>,
    pub variants: Vec<Variant>,
}

/// `own`: supports tuyos con su hueco en el grupo (1 = primera gema). `slots`: gemas del grupo.
#[must_use]
pub fn plan<'a>(own: Vec<(usize, &'a GemDump)>, guide: Vec<&'a GemDump>, slots: usize) -> Plan<'a> {
    let mut used_own = vec![false; own.len()];
    let mut used_guide = vec![false; guide.len()];
    let mut matched = Vec::new();
    for (i, (_, o)) in own.iter().enumerate() {
        if let Some(j) = (0..guide.len()).find(|&j| !used_guide[j] && guide[j].name == o.name) {
            used_own[i] = true;
            used_guide[j] = true;
            matched.push((i, j));
        }
    }
    let mut tiers = Vec::new();
    for (i, (_, o)) in own.iter().enumerate() {
        if used_own[i] {
            continue;
        }
        if let Some(j) =
            (0..guide.len()).find(|&j| !used_guide[j] && tier_base(&guide[j].name) == tier_base(&o.name))
        {
            used_own[i] = true;
            used_guide[j] = true;
            tiers.push((i, j));
        }
    }
    let rest_own: Vec<usize> = (0..own.len()).filter(|&i| !used_own[i]).collect();
    let rest_guide: Vec<usize> = (0..guide.len()).filter(|&j| !used_guide[j]).collect();
    let mut variants = Vec::new();
    for &(i, j) in &tiers {
        variants.push(vec![(own[i].0, guide[j].id.clone())]);
    }
    for &i in &rest_own {
        for &j in &rest_guide {
            variants.push(vec![(own[i].0, guide[j].id.clone())]);
        }
    }
    for &j in &rest_guide {
        variants.push(vec![(slots + 1, guide[j].id.clone())]);
    }
    for &i in &rest_own {
        variants.push(vec![(own[i].0, String::new())]);
    }
    Plan {
        own,
        guide,
        matched,
        tiers,
        rest_own,
        rest_guide,
        variants,
    }
}

/// Parejas de mayor a menor ganancia (`gains[i][j]`; `None` = PoB2 no lo calculó, va al final).
#[must_use]
pub fn pair(gains: &[Vec<Option<f64>>]) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize, f64)> = gains
        .iter()
        .enumerate()
        .flat_map(|(i, row)| {
            row.iter()
                .enumerate()
                .map(move |(j, g)| (i, j, g.unwrap_or(f64::NEG_INFINITY)))
        })
        .collect();
    all.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let (mut ui, mut uj) = (Vec::new(), Vec::new());
    let mut out = Vec::new();
    for (i, j, _) in all {
        if !ui.contains(&i) && !uj.contains(&j) {
            ui.push(i);
            uj.push(j);
            out.push((i, j));
        }
    }
    out.sort_unstable();
    out
}

fn chip(o: &GemDump, state: SupportState, guide: Option<&GemDump>, dps_pct: Option<f64>) -> Chip {
    Chip {
        name: o.name.clone(),
        gem_id: o.id.clone(),
        attr: o.attr.clone(),
        state,
        guide: guide.map(|g| (g.name.clone(), g.id.clone(), g.attr.clone())),
        dps_pct,
    }
}

fn changes(d: Option<f64>) -> bool {
    d.is_some_and(|d| d > SAME_DPS_PCT)
}

impl Plan<'_> {
    /// Fichas en el orden de tus supports, y después las que faltan. `dps[k]` = % del variante `k`.
    #[must_use]
    pub fn chips(&self, dps: &[Option<f64>]) -> Vec<Chip> {
        let at = |k: usize| dps.get(k).copied().flatten();
        let mut by_own: Vec<Option<Chip>> = vec![None; self.own.len()];
        for &(i, j) in &self.matched {
            by_own[i] = Some(chip(
                self.own[i].1,
                SupportState::Match,
                Some(self.guide[j]),
                None,
            ));
        }
        for (k, &(i, j)) in self.tiers.iter().enumerate() {
            let d = at(k);
            let state = if changes(d) {
                SupportState::LowerTier
            } else {
                SupportState::Keep
            };
            by_own[i] = Some(chip(self.own[i].1, state, Some(self.guide[j]), d));
        }
        let base = self.tiers.len();
        let cols = self.rest_guide.len();
        let gains: Vec<Vec<Option<f64>>> = (0..self.rest_own.len())
            .map(|a| (0..cols).map(|b| at(base + a * cols + b)).collect())
            .collect();
        let pairs = pair(&gains);
        let adds = base + self.rest_own.len() * cols;
        let removes = adds + cols;
        for &(a, b) in &pairs {
            let (i, j) = (self.rest_own[a], self.rest_guide[b]);
            let d = gains[a][b];
            let state = if changes(d) {
                SupportState::Swap
            } else {
                SupportState::Keep
            };
            by_own[i] = Some(chip(self.own[i].1, state, Some(self.guide[j]), d));
        }
        for (a, &i) in self.rest_own.iter().enumerate() {
            if by_own[i].is_none() {
                by_own[i] = Some(chip(self.own[i].1, SupportState::Extra, None, at(removes + a)));
            }
        }
        let mut out: Vec<Chip> = by_own.into_iter().flatten().collect();
        for (b, &j) in self.rest_guide.iter().enumerate() {
            if !pairs.iter().any(|p| p.1 == b) {
                out.push(chip(self.guide[j], SupportState::Missing, None, at(adds + b)));
            }
        }
        out
    }
}

/// Supports del Mejorado: los tuyos con los cambios que suben el DPS (rojos y amarillos) y los que
/// faltan y suben el DPS. `None` si no cambia nada.
#[must_use]
pub fn improved(chips: &[Chip]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut changed = false;
    for c in chips {
        match c.state {
            SupportState::Swap | SupportState::LowerTier => {
                out.push(c.guide.as_ref().map_or_else(|| c.gem_id.clone(), |g| g.1.clone()));
                changed = true;
            }
            SupportState::Missing => {
                if changes(c.dps_pct) {
                    out.push(c.gem_id.clone());
                    changed = true;
                }
            }
            SupportState::Match | SupportState::Keep | SupportState::Extra => out.push(c.gem_id.clone()),
        }
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(name: &str) -> GemDump {
        GemDump {
            name: name.to_owned(),
            id: format!("id:{name}"),
            support: true,
            level: 1,
            enabled: true,
            attr: "int".to_owned(),
        }
    }

    #[test]
    fn states_from_the_guide() {
        // Tuyos: A, B I, C, D. Guía: A, B II, E, F.
        let own = [g("A"), g("B I"), g("C"), g("D")];
        let guide = [g("A"), g("B II"), g("E"), g("F")];
        let p = plan(
            own.iter().enumerate().map(|(i, x)| (i + 2, x)).collect(),
            guide.iter().collect(),
            5,
        );
        // B I→B II; C→E, C→F, D→E, D→F; añadir E, F; quitar C, D.
        assert_eq!(p.variants.len(), 1 + 4 + 2 + 2);
        assert_eq!(p.variants[0], vec![(3, "id:B II".to_owned())]);
        assert_eq!(p.variants[5], vec![(6, "id:E".to_owned())]);
        // B II +5 %; C→E +8, C→F +2, D→E +3, D→F −4.
        let dps = [
            Some(5.0),
            Some(8.0),
            Some(2.0),
            Some(3.0),
            Some(-4.0),
            Some(1.0),
            Some(1.0),
            Some(-1.0),
            Some(-1.0),
        ];
        let chips = p.chips(&dps);
        let st: Vec<(&str, SupportState, Option<&str>)> = chips
            .iter()
            .map(|c| (c.name.as_str(), c.state, c.guide.as_ref().map(|x| x.0.as_str())))
            .collect();
        assert_eq!(
            st,
            [
                ("A", SupportState::Match, Some("A")),
                ("B I", SupportState::LowerTier, Some("B II")),
                ("C", SupportState::Swap, Some("E")),
                // D solo puede ir con F, que baja el DPS: el tuyo rinde más.
                ("D", SupportState::Keep, Some("F")),
            ]
        );
        assert_eq!(improved(&chips).unwrap(), ["id:A", "id:B II", "id:E", "id:D"]);
    }

    #[test]
    fn small_gains_keep_yours_and_leftovers() {
        let own = [g("X I"), g("Y")];
        let guide = [g("X II"), g("Z"), g("W")];
        let p = plan(
            own.iter().enumerate().map(|(i, x)| (i + 2, x)).collect(),
            guide.iter().collect(),
            3,
        );
        // X I→X II +0,5 % (≤ 1 %): morado. Y→Z +4, Y→W +6: Y→W. Z falta (+2 al añadirlo).
        let dps = [Some(0.5), Some(4.0), Some(6.0), Some(2.0), Some(0.2), Some(-3.0)];
        let chips = p.chips(&dps);
        assert_eq!(chips[0].state, SupportState::Keep);
        assert_eq!(
            (chips[1].state, chips[1].guide.as_ref().unwrap().0.as_str()),
            (SupportState::Swap, "W")
        );
        assert_eq!(
            (chips[2].name.as_str(), chips[2].state, chips[2].dps_pct),
            ("Z", SupportState::Missing, Some(2.0))
        );
        assert_eq!(improved(&chips).unwrap(), ["id:X I", "id:W", "id:Z"]);
    }

    #[test]
    fn nothing_to_change() {
        let own = [g("A")];
        let guide = [g("A")];
        let p = plan(vec![(2, &own[0])], guide.iter().collect(), 2);
        assert_eq!(p.variants.len(), 0);
        let chips = p.chips(&[]);
        assert_eq!(chips[0].state, SupportState::Match);
        assert_eq!(improved(&chips), None);
    }

    #[test]
    fn pairs_best_first() {
        let gains = vec![vec![Some(1.0), Some(9.0)], vec![Some(8.0), None]];
        assert_eq!(pair(&gains), [(0, 1), (1, 0)]);
    }
}
