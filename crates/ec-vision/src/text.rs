//! Análisis del texto del OCR (research R2, R5, R6). Tolera los errores típicos del OCR de Windows con el
//! texto del juego (capturas reales): «1x» leído como «IX», letras cambiadas («RINC» por «RING»).

use crate::{OcrLine, Panel, PanelKind};

/// Número con separador de miles con espacio, punto o coma («2 060», «1.522», «3,121»).
#[must_use]
pub fn parse_number(s: &str) -> Option<u32> {
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 9 {
        return None;
    }
    digits.parse().ok()
}

/// «2x Artificer's Orb» → (2, «Artificer's Orb»). Acepta «IX», «lx», «|x» como 1 (el OCR confunde el 1).
#[must_use]
pub fn parse_reward_line(text: &str) -> Option<(u32, String)> {
    let t = text.trim();
    let (qty, rest) = t.split_once(|c: char| c.is_whitespace())?;
    let q = qty.strip_suffix(['x', 'X'])?;
    if q.is_empty() || q.len() > 4 {
        return None;
    }
    let digits: String = q
        .chars()
        .map(|c| match c {
            'I' | 'l' | '|' | 'i' => '1',
            'O' | 'o' => '0',
            c => c,
        })
        .collect();
    let n: u32 = digits.parse().ok()?;
    let name = rest.trim();
    (n > 0 && name.len() >= 3).then(|| (n, name.to_owned()))
}

/// Normaliza para comparar: minúsculas, sin acentos ni signos, espacios simples.
#[must_use]
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if (c.is_whitespace() || c == '-') && !space && !out.is_empty() {
            out.push(' ');
            space = true;
        }
    }
    out.trim_end().to_owned()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Nombre de `names` más parecido a `ocr` (sin distinguir mayúsculas, signos ni acentos), si está a una
/// distancia de edición de como mucho 2 (1 en nombres cortos) y sin empate con otro.
#[must_use]
pub fn match_name<'a>(ocr: &str, names: &'a [String]) -> Option<&'a str> {
    let q = normalize(ocr);
    if q.len() < 3 {
        return None;
    }
    let limit = if q.len() < 8 { 1 } else { 2 };
    let mut best: Option<(usize, &str)> = None;
    let mut tie = false;
    for n in names {
        let d = edit_distance(&q, &normalize(n));
        if d > limit {
            continue;
        }
        match best {
            Some((bd, _)) if d > bd => {}
            Some((bd, _)) if d == bd => tie = true,
            _ => {
                best = Some((d, n));
                tie = false;
            }
        }
    }
    best.filter(|_| !tie).map(|(_, n)| n)
}

/// Coste en Tribute del tooltip de una recompensa de Ritual: la línea de compra si la hay; si no
/// (objeto aplazado), «Total Deferral Cost».
#[must_use]
pub fn tribute_cost(lines: &[OcrLine]) -> Option<u32> {
    let costs: Vec<(String, u32)> = lines
        .iter()
        .filter_map(|l| {
            let t = normalize(&l.text);
            let (label, rest) = t.split_once(' ').map(|_| t.rsplit_once(' '))??;
            if !rest.starts_with("tribut") || t.contains("remaining") {
                return None;
            }
            let num = label.rsplit_once(':').map_or(label, |(_, n)| n);
            parse_number(num.trim_end_matches('x')).map(|n| (t.clone(), n))
        })
        .collect();
    let pick = |pred: &dyn Fn(&str) -> bool| costs.iter().find(|(t, _)| pred(t)).map(|c| c.1);
    pick(&|t| t.starts_with("cost") || t.contains("purchase"))
        .or_else(|| pick(&|t| t.contains("total deferral")))
        .or_else(|| pick(&|t| !t.contains("discount") && !t.contains("fee")))
}

/// Ventana de recompensas de la captura (research R2): Favours por su título; Runeshape por tener al
/// menos 3 líneas «Nx Nombre» (su título lo lee mal el OCR); vendedores por su nombre.
#[must_use]
pub fn find_panel(lines: &[OcrLine]) -> Option<Panel> {
    if let Some(l) = lines.iter().find(|l| normalize(&l.text) == "favours") {
        return Some(Panel {
            kind: PanelKind::Ritual,
            title: l.rect,
        });
    }
    for vendor in ["tujen", "gwennen", "rog", "dannig"] {
        if let Some(l) = lines
            .iter()
            .find(|l| normalize(&l.text).split(' ').next() == Some(vendor))
        {
            return Some(Panel {
                kind: PanelKind::Vendor(vendor.to_owned()),
                title: l.rect,
            });
        }
    }
    let rewards: Vec<&OcrLine> = lines
        .iter()
        .filter(|l| parse_reward_line(&l.text).is_some())
        .collect();
    if rewards.len() >= 3 {
        return Some(Panel {
            kind: PanelKind::Runeshape,
            title: rewards[0].rect,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;

    fn l(t: &str) -> OcrLine {
        OcrLine {
            text: t.into(),
            rect: Rect::default(),
        }
    }

    #[test]
    fn reward_lines_from_real_ocr() {
        assert_eq!(
            parse_reward_line("IX Ancient Rune of Blades"),
            Some((1, "Ancient Rune of Blades".into()))
        );
        assert_eq!(
            parse_reward_line("2x Artificer's Orb"),
            Some((2, "Artificer's Orb".into()))
        );
        assert_eq!(
            parse_reward_line("12x Exalted Orb"),
            Some((12, "Exalted Orb".into()))
        );
        assert_eq!(parse_reward_line("OFFER TRIBUTE TO THE KING"), None);
        assert_eq!(parse_reward_line("x Orb"), None);
    }

    #[test]
    fn names_tolerate_ocr_mistakes() {
        let names: Vec<String> = [
            "Amethyst Ring",
            "Ancient Rune of Blades",
            "Ancient Rune of the Horde",
            "Artificer's Orb",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        assert_eq!(match_name("AMETHYST RINC", &names), Some("Amethyst Ring"));
        assert_eq!(match_name("Artificer's Orb", &names), Some("Artificer's Orb"));
        assert_eq!(
            match_name("Ancient Rune of Bladez", &names),
            Some("Ancient Rune of Blades")
        );
        assert_eq!(match_name("Something else", &names), None);
    }

    #[test]
    fn tribute_cost_from_real_tooltip() {
        let lines = [
            l("FUTURE DISCOUNT: 2060X TRIBUTE"),
            l("DEFERRAL FEE: 1 061X TRIBUTE"),
            l("TOTAL DEFERRAL COST: 3 121X TRIBUTE"),
            l("2 982 TRIBUTE REMAINING"),
        ];
        assert_eq!(tribute_cost(&lines), Some(3121));
        assert_eq!(tribute_cost(&[l("COST: 1.250X TRIBUTE")]), Some(1250));
        assert_eq!(tribute_cost(&[l("2 982 TRIBUTE REMAINING")]), None);
        assert_eq!(parse_number("1.522"), Some(1522));
    }

    #[test]
    fn panels_from_real_ocr() {
        let ritual = [l("FAVOURS"), l("91.522 TRIBUTE"), l("OFFER TRIBUTE TO THE KING")];
        assert_eq!(find_panel(&ritual).map(|p| p.kind), Some(PanelKind::Ritual));
        let rune = [
            l("QuEhape Combinüows"),
            l("IX Rune of Vital Flame"),
            l("IX Ancient Rune of Blades"),
            l("2x Artificer's Orb"),
        ];
        assert_eq!(find_panel(&rune).map(|p| p.kind), Some(PanelKind::Runeshape));
        assert_eq!(find_panel(&[l("GAME PAUSED")]), None);
    }
}
