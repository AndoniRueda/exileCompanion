//! Subvista Equipo (spec 009 US2): dos muñecos, Actual y Mejorado, con la distribución del juego.

use eframe::egui::{self, Color32, RichText};

use ec_build::loadout::Pick;
use ec_build::rating::SlotRating;
use ec_build::upgrades::Proposal;

use crate::build::BuildState;
use crate::build_view::{grade_color, slot_es};
use crate::paperdoll::{self, DollItem, ModLine};
use crate::pricecheck_panel::{GOLD, MUTED, UP};

const GUIDE_BLUE: Color32 = Color32::from_rgb(120, 170, 255);

fn split_name(n: &str) -> (String, String) {
    match n.split_once(", ") {
        Some((a, b)) => (a.to_owned(), b.to_owned()),
        None => (String::new(), n.to_owned()),
    }
}

/// Mods del objeto equipado con su color; bajo los rojos, los mods de la mejor propuesta del slot.
fn own_lines(r: &SlotRating, best: Option<&Proposal>) -> Vec<ModLine> {
    let mut offers: Vec<(bool, String)> = best.map_or_else(Vec::new, |p| {
        p.mods.iter().map(|m| (m.prefix, m.lines.join(" / "))).collect()
    });
    r.mods
        .iter()
        .map(|m| {
            let border = paperdoll::mod_color(m);
            let below = (!m.used)
                .then(|| {
                    let i = offers
                        .iter()
                        .position(|o| m.prefix.is_none_or(|p| p == o.0))
                        .or_else(|| (!offers.is_empty()).then_some(0))?;
                    Some(offers.remove(i).1)
                })
                .flatten();
            let tier = match (m.tier, m.tiers) {
                (Some(t), Some(n)) => format!("  (T{t}/{n})"),
                _ => String::new(),
            };
            ModLine {
                text: format!("{}{tier}", m.lines.join(" / ")),
                border,
                below,
            }
        })
        .collect()
}

/// Nota de cada línea de mod (vista avanzada): tipo, tier, color y, en los rojos, el mod propuesto.
fn mod_notes(
    r: &SlotRating,
    lines: &[ModLine],
) -> std::collections::HashMap<String, crate::game_tooltip::ModNote> {
    let mut out = std::collections::HashMap::new();
    for (m, l) in r.mods.iter().zip(lines) {
        let Some(border) = l.border else { continue };
        let kind = match m.prefix {
            Some(true) => "Prefijo",
            Some(false) => "Sufijo",
            None => "Mod",
        };
        let label = match (m.tier, m.tiers) {
            (Some(t), Some(n)) => format!("{kind} · tier {t} de {n}"),
            _ => kind.to_owned(),
        };
        let note = crate::game_tooltip::ModNote {
            border,
            label,
            below: l.below.clone(),
        };
        // Un mod de varias líneas: cada una lleva la nota (la primera, con lo de debajo).
        for (i, text) in m.lines.iter().enumerate() {
            let mut n = note.clone();
            if i > 0 {
                n.below = None;
            }
            out.insert(text.trim().to_owned(), n);
        }
    }
    out
}

/// Texto de PoB2 de un objeto de la guía → rareza y mods (las líneas sin «clave: valor»).
fn guide_lines(text: &str) -> (String, Vec<ModLine>) {
    let mut rarity = String::from("RARE");
    let mut out = Vec::new();
    let mut header = 0;
    for l in text.lines() {
        let l = l.trim();
        if let Some(r) = l.strip_prefix("Rarity: ") {
            r.clone_into(&mut rarity);
            continue;
        }
        if l.is_empty() || l.starts_with("--") {
            continue;
        }
        // Nombre y base van justo después de «Rarity:» (los mágicos solo llevan una línea).
        let names = if matches!(rarity.as_str(), "RARE" | "UNIQUE" | "RELIC") {
            2
        } else {
            1
        };
        if header < names && !l.contains(':') {
            header += 1;
            continue;
        }
        if l.contains(": ") && !l.starts_with('+') && !l.starts_with('-') {
            continue;
        }
        out.push(ModLine {
            text: l.to_owned(),
            border: None,
            below: None,
        });
    }
    (rarity, out)
}

fn rating_item(r: &SlotRating, icon: Option<egui::TextureId>, best: Option<&Proposal>) -> DollItem {
    let (name, base) = split_name(&r.name);
    DollItem {
        slot: r.slot.clone(),
        name,
        base,
        rarity: r.rarity.clone(),
        icon,
        badge: None,
        grade: Some(grade_color(r.grade)),
        lines: own_lines(r, best),
        note: Some(format!("{} · {}", slot_es(&r.slot), r.grade.label_es())),
        ..Default::default()
    }
}

/// Icono del único (caché de iconos, URL de la caché de precios).
/// Icono del objeto: el del único (caché de precios) o el de su base, recogido de los anuncios del
/// trade (spec 009 US3). Sin icono guardado, `None` y se pinta la silueta.
fn item_icon(st: &mut BuildState, rarity: &str, full_name: &str, now: f64) -> Option<egui::TextureId> {
    let (name, base) = split_name(full_name);
    let url = if matches!(rarity.to_ascii_uppercase().as_str(), "UNIQUE" | "RELIC") {
        st.unique_icons.get(&name)?.clone()
    } else {
        base_url(&st.base_icons, &name, &base)?
    };
    st.icons.as_mut()?.get(Some(&url), now)
}

/// La base de un raro va tras la coma; la de un mágico va dentro del nombre («Hale Sapphire Ring of
/// Fire»): se busca la base guardada más larga que contenga.
fn base_url(icons: &std::collections::HashMap<String, String>, name: &str, base: &str) -> Option<String> {
    if let Some(u) = icons.get(base) {
        return Some(u.clone());
    }
    let full = if name.is_empty() { base } else { name };
    icons
        .iter()
        .filter(|(b, _)| full.contains(b.as_str()))
        .max_by_key(|(b, _)| b.len())
        .map(|(_, u)| u.clone())
}

/// Qué muñeco: el equipo de ahora o el mejorado (columnas 1 y 3 de la pestaña, spec 009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Actual,
    Mejorado,
}

/// Un muñeco; un clic elige el slot del detalle.
// Monta los dos loadouts y los pinta: partirlo solo movería los mismos datos de un lado a otro.
#[allow(clippy::too_many_lines)]
pub fn ui(ui: &mut egui::Ui, st: &mut BuildState, side: Side) {
    let Some(l) = &st.loaded else { return };
    let ratings = l.ratings.clone();
    if st.art.is_none()
        && let Some(i) = &st.install
    {
        st.art = Some(crate::pob_art::PobArt::load(ui.ctx(), &i.dir));
    }
    let now = ui.input(|i| i.time);
    if let Some(ic) = st.icons.as_mut() {
        ic.poll(ui.ctx(), now);
    }
    let picks = st.loadout.as_ref().map_or_default(|x| x.picks.clone());
    let mut actual = Vec::new();
    let mut improved = Vec::new();
    for r in &ratings {
        let best = st
            .proposals
            .get(&r.slot)
            .and_then(|p| p.as_ref())
            .and_then(|v| v.first())
            .cloned();
        let icon = item_icon(st, &r.rarity, &r.name, now);
        let mut own = rating_item(r, icon, best.as_ref());
        own.notes = mod_notes(r, &own.lines);
        own.tip = st.loaded.as_ref().and_then(|l| l.item_tips.get(&r.slot)).cloned();
        // Únicos (sin tiers): sus mods tal cual, sin color.
        if own.lines.is_empty()
            && let Some(a) = st.loaded.as_ref().and_then(|l| l.audit.slot(&r.slot))
        {
            own.lines = a
                .explicits
                .iter()
                .map(|t| ModLine {
                    text: t.clone(),
                    border: None,
                    below: None,
                })
                .collect();
        }
        let pick = picks.iter().find(|p| p.slot == r.slot);
        let better = match pick.map(|p| (&p.pick, p.score)) {
            Some((Pick::Guide { text, name }, score)) => {
                let (n, b) = split_name(name);
                let (rarity, lines) = guide_lines(text);
                let gicon = item_icon(st, &rarity, name, now);
                DollItem {
                    slot: r.slot.clone(),
                    name: n,
                    base: b,
                    rarity,
                    icon: gicon,
                    badge: Some((format!("guía +{score:.0}"), GUIDE_BLUE)),
                    grade: Some(GUIDE_BLUE),
                    lines,
                    note: Some("Objeto de la guía".to_owned()),
                    tip: st
                        .loadout
                        .as_ref()
                        .and_then(|lo| lo.item_tips.get(&r.slot))
                        .cloned(),
                    notes: std::collections::HashMap::new(),
                }
            }
            Some((Pick::Proposal(p), score)) => {
                let mut it = own.clone();
                it.badge = Some((format!("+{score:.0}"), UP));
                it.grade = Some(UP);
                it.lines = p
                    .mods
                    .iter()
                    .map(|m| ModLine {
                        text: m.lines.join(" / "),
                        border: Some(crate::build_view_gems::GREEN),
                        below: None,
                    })
                    .collect();
                it.note = Some("Mods de la propuesta (búscalos en el detalle del slot)".to_owned());
                // Una propuesta no es un objeto real: sin tooltip de PoB2.
                it.tip = None;
                it
            }
            _ => own.clone(),
        };
        let mut better = better;
        if let Some((g, lv)) = pick.and_then(|p| p.guide_waits.as_ref()) {
            better.note = Some(format!(
                "{} · la guía lleva {} desde nivel {lv}",
                better.note.unwrap_or_default(),
                g.split(',').next().unwrap_or(g)
            ));
        }
        actual.push(own);
        improved.push(better);
    }
    let art = st.art.as_ref();
    let selected = st.selected.clone();
    let (title, color, items, id) = match side {
        Side::Actual => ("Actual", Color32::LIGHT_GRAY, &actual, "actual"),
        Side::Mejorado => ("Mejorado", GOLD, &improved, "mejorado"),
    };
    ui.vertical_centered(|ui| ui.label(RichText::new(title).strong().color(color)));
    let clicked = paperdoll::doll(ui, id, items, art, selected.as_deref(), ui.available_width());
    if side == Side::Mejorado {
        if let Some(s) = clicked {
            st.selected = Some(s);
        }
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Mods:").small().color(MUTED));
        for (c, t) in [
            (crate::build_view_gems::GREEN, "tier alto"),
            (crate::build_view_gems::YELLOW, "hay un tier mejor"),
            (crate::build_view_gems::RED, "no aporta (debajo, el propuesto)"),
        ] {
            let (r, p) = ui.allocate_painter(egui::vec2(12.0, 12.0), egui::Sense::hover());
            p.rect_stroke(
                r.rect.shrink(1.0),
                2.0,
                egui::Stroke::new(2.0, c),
                egui::StrokeKind::Inside,
            );
            ui.label(RichText::new(t).small());
        }
        ui.label(RichText::new("· clic: detalle del slot").small().color(MUTED));
    });
    if let Some(s) = clicked {
        st.selected = Some(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_of_rares_and_magics() {
        let m: std::collections::HashMap<String, String> = [
            ("Ring".to_owned(), "r".to_owned()),
            ("Sapphire Ring".to_owned(), "s".to_owned()),
        ]
        .into();
        assert_eq!(base_url(&m, "Beast Hold", "Sapphire Ring").as_deref(), Some("s"));
        assert_eq!(
            base_url(&m, "", "Hale Sapphire Ring of Fire").as_deref(),
            Some("s")
        );
        assert_eq!(base_url(&m, "", "Felt Cap"), None);
    }

    #[test]
    fn guide_text_to_lines() {
        let (r, l) = guide_lines(
            "Rarity: RARE\nGuide Ring\nLazuli Ring\nItem Level: 80\nLevelReq: 40\nImplicits: 1\n+20 to maximum Mana\n+30% to Cold Resistance\n",
        );
        assert_eq!(r, "RARE");
        let t: Vec<&str> = l.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(t, ["+20 to maximum Mana", "+30% to Cold Resistance"]);
    }
}
