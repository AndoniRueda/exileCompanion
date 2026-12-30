//! Anuncios del trade como items de PoB2 (spec 008 FR-004; research R1).

use std::fmt::Write as _;

use ec_trade::client::{LineKind, ListedItem};

/// Texto que PoB2 lee para un objeto anunciado: rareza, nombre, base, nivel, implícitos y explícitos.
#[must_use]
pub fn pob_text(item: &ListedItem) -> String {
    let rarity = match item.frame {
        1 => "MAGIC",
        2 => "RARE",
        3 => "UNIQUE",
        _ => "NORMAL",
    };
    let mut t = format!("Rarity: {rarity}\n");
    if matches!(item.frame, 2 | 3) && !item.name.is_empty() {
        t.push_str(&item.name);
        t.push('\n');
    }
    t.push_str(&item.base);
    t.push('\n');
    if let Some(l) = item.ilvl {
        let _ = writeln!(t, "Item Level: {l}");
    }
    let lines: Vec<_> = item.sections.iter().flatten().collect();
    if let Some(req) = lines
        .iter()
        .filter(|l| l.kind == LineKind::Requirement)
        // «Requires Level: 56, Int: 30»
        .find_map(|l| {
            l.text
                .find("Level")
                .map(|i| l.text[i + 5..].trim_start_matches([':', ' ']))
        })
        .and_then(|n| n.split(|c: char| !c.is_ascii_digit()).next())
        .filter(|n| !n.is_empty())
    {
        let _ = writeln!(t, "LevelReq: {req}");
    }
    let implicit: Vec<&str> = lines
        .iter()
        .filter(|l| matches!(l.kind, LineKind::Implicit | LineKind::Rune | LineKind::Enchant))
        .map(|l| l.text.as_str())
        .collect();
    let _ = writeln!(t, "Implicits: {}", implicit.len());
    for l in implicit {
        t.push_str(l);
        t.push('\n');
    }
    for l in lines.iter().filter(|l| {
        matches!(
            l.kind,
            LineKind::Explicit | LineKind::Crafted | LineKind::Fractured | LineKind::Desecrated
        )
    }) {
        t.push_str(&l.text);
        t.push('\n');
    }
    if lines
        .iter()
        .any(|l| l.kind == LineKind::Flag && l.text.eq_ignore_ascii_case("Corrupted"))
    {
        t.push_str("Corrupted\n");
    }
    t
}

/// Un objeto anunciado ya calculado en la build.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub name: String,
    pub base: String,
    /// Precio pedido tal cual («2 divine»).
    pub asked: String,
    /// Precio en Exalted (`None` sin tasa conocida).
    pub price_ex: Option<f64>,
    pub score: f64,
    pub compare: Vec<crate::upgrades::CompareRow>,
    /// Motivo si no se puede llevar o PoB2 no lo pudo calcular.
    pub problem: Option<String>,
    /// Mensaje de compra del vendedor (para copiarlo).
    pub whisper: Option<String>,
    pub text: String,
}

/// Los mejores: los que se pueden llevar y mejoran, por ganancia; luego el resto con su motivo.
#[must_use]
pub fn ranked(mut all: Vec<Candidate>, keep: usize) -> Vec<Candidate> {
    all.sort_by(|a, b| {
        a.problem
            .is_some()
            .cmp(&b.problem.is_some())
            .then(b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal))
            .then(
                a.price_ex
                    .partial_cmp(&b.price_ex)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    all.retain(|c| c.problem.is_some() || c.score > 0.0);
    all.truncate(keep);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_becomes_pob_text() {
        let f: serde_json::Value =
            serde_json::from_str(include_str!("../../ec-trade/tests/fixtures/fetch_anon.json")).unwrap();
        let it = ec_trade::listed_item(&f["result"][0]["item"]);
        let t = pob_text(&it);
        assert!(t.starts_with("Rarity: RARE\nBeast Hold\nSapphire Ring\nItem Level: 78\nLevelReq: 56\nImplicits: 1\n+26% to Cold Resistance\n"), "{t}");
        assert!(
            t.contains("Adds 9 to 17 Cold damage to Attacks\n"),
            "sin marcado [..|..]: {t}"
        );
        assert!(!t.contains('['));
    }

    #[test]
    fn ranking_drops_losses_and_puts_problems_last() {
        let c = |score: f64, problem: Option<&str>| Candidate {
            name: String::new(),
            base: String::new(),
            asked: String::new(),
            price_ex: Some(1.0),
            score,
            compare: Vec::new(),
            problem: problem.map(str::to_owned),
            whisper: None,
            text: String::new(),
        };
        let r = ranked(
            vec![
                c(5.0, None),
                c(-2.0, None),
                c(9.0, None),
                c(0.0, Some("nivel 70")),
            ],
            5,
        );
        let scores: Vec<f64> = r.iter().map(|x| x.score).collect();
        assert_eq!(scores, [9.0, 5.0, 0.0]);
        assert!(r[2].problem.is_some());
    }
}
