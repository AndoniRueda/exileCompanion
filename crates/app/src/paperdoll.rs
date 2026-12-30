//! Equipo con la distribución del inventario del juego (spec 009 US2; research R2) y tooltip con el
//! estilo del juego: cabecera y separador de PoB2 por rareza y cada mod con borde de color.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, TextureId, Vec2};

use ec_build::rating::RatedMod;

use crate::build_view_gems::{GREEN, RED, YELLOW};
use crate::pob_art::{PobArt, rarity_word};

/// Lado de una celda en los iconos del CDN de GGG (un casco 2×2 mide 94×94).
pub const NATIVE_CELL: f32 = 47.0;

/// Columnas y filas de la rejilla del muñeco.
pub const COLS: f32 = 8.0;
pub const ROWS: f32 = 8.0;

/// Celda de un slot: columna, fila, ancho y alto (en celdas).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub col: f32,
    pub row: f32,
    pub w: f32,
    pub h: f32,
}

const fn c(col: f32, row: f32, w: f32, h: f32) -> Cell {
    Cell { col, row, w, h }
}

/// Dónde va cada slot, como en el inventario de PoE2. `None` = no se dibuja en el muñeco.
#[must_use]
pub fn cell(slot: &str) -> Option<Cell> {
    Some(match slot {
        "Weapon 1" => c(0.0, 0.0, 2.0, 4.0),
        "Helmet" => c(3.0, 0.0, 2.0, 2.0),
        "Weapon 2" => c(6.0, 0.0, 2.0, 4.0),
        "Amulet" => c(5.0, 1.0, 1.0, 1.0),
        "Body Armour" => c(3.0, 2.0, 2.0, 3.0),
        "Ring 1" => c(2.0, 3.0, 1.0, 1.0),
        "Ring 2" => c(5.0, 3.0, 1.0, 1.0),
        "Gloves" => c(1.0, 4.0, 2.0, 2.0),
        "Belt" => c(3.0, 5.0, 2.0, 1.0),
        "Boots" => c(5.0, 4.0, 2.0, 2.0),
        "Flask 1" => c(2.0, 6.0, 1.0, 2.0),
        "Flask 2" => c(5.0, 6.0, 1.0, 2.0),
        _ => return None,
    })
}

/// Los slots del muñeco, en orden de dibujo.
pub const SLOTS: &[&str] = &[
    "Weapon 1",
    "Helmet",
    "Weapon 2",
    "Amulet",
    "Body Armour",
    "Ring 1",
    "Ring 2",
    "Gloves",
    "Belt",
    "Boots",
    "Flask 1",
    "Flask 2",
];

/// Color del texto del nombre, como en el juego.
#[must_use]
pub fn rarity_color(rarity: &str) -> Color32 {
    match rarity_word(rarity) {
        "magic" => Color32::from_rgb(136, 136, 255),
        "rare" => Color32::from_rgb(255, 255, 119),
        "unique" => Color32::from_rgb(175, 96, 37),
        _ => Color32::from_rgb(200, 200, 200),
    }
}

/// Color de un mod según su tier (research R2): rojo = no aporta, amarillo = hay un tier mejor
/// llevable, verde = el mejor llevable (o casi); sin tier, sin color.
#[must_use]
pub fn mod_color(m: &RatedMod) -> Option<Color32> {
    if !m.used {
        return Some(RED);
    }
    match (m.tier, m.best_tier) {
        (Some(t), Some(b)) if t > b => Some(YELLOW),
        (Some(_), _) => Some(GREEN),
        _ => None,
    }
}

/// Una línea del tooltip.
#[derive(Debug, Clone, PartialEq)]
pub struct ModLine {
    pub text: String,
    pub border: Option<Color32>,
    /// Lo que va debajo (el mod propuesto, en los rojos).
    pub below: Option<String>,
}

/// Lo que hace falta para dibujar un objeto en el muñeco y su tooltip.
#[derive(Debug, Clone, Default)]
pub struct DollItem {
    pub slot: String,
    pub name: String,
    pub base: String,
    pub rarity: String,
    pub icon: Option<TextureId>,
    /// Marca en la esquina («guía», «+12»…).
    pub badge: Option<(String, Color32)>,
    /// Color de la nota del slot (débil, bueno…) para el borde.
    pub grade: Option<Color32>,
    pub lines: Vec<ModLine>,
    pub note: Option<String>,
    /// Tooltip de PoB2 (estilo del juego) y la nota de cada mod por su texto (spec 009).
    pub tip: Option<ec_build::tooltip::Tooltip>,
    pub notes: std::collections::HashMap<String, crate::game_tooltip::ModNote>,
}

/// Tooltip con el estilo del juego.
pub fn tooltip(ui: &mut egui::Ui, it: &DollItem, art: Option<&PobArt>) {
    let word = rarity_word(&it.rarity);
    let width = 380.0;
    ui.set_width(width);
    let head_h = if it.name.is_empty() || it.name == it.base {
        34.0
    } else {
        52.0
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, head_h), Sense::hover());
    let p = ui.painter();
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    match art.map(|a| {
        (
            a.get(&format!("itemsheader{word}left")),
            a.get(&format!("itemsheader{word}middle")),
            a.get(&format!("itemsheader{word}right")),
        )
    }) {
        Some((Some(l), Some(m), Some(r))) => {
            let side = head_h * 71.0 / 88.0;
            p.image(
                l,
                Rect::from_min_size(rect.min, Vec2::new(side, head_h)),
                uv,
                Color32::WHITE,
            );
            p.image(
                m,
                Rect::from_min_max(
                    rect.min + Vec2::new(side, 0.0),
                    Pos2::new(rect.max.x - side, rect.max.y),
                ),
                uv,
                Color32::WHITE,
            );
            p.image(
                r,
                Rect::from_min_max(Pos2::new(rect.max.x - side, rect.min.y), rect.max),
                uv,
                Color32::WHITE,
            );
        }
        _ => {
            p.rect_filled(rect, 3.0, Color32::from_rgb(30, 24, 18));
        }
    }
    let col = rarity_color(&it.rarity);
    let font = egui::FontId::proportional(16.0);
    if head_h > 40.0 {
        p.text(
            rect.center() - Vec2::new(0.0, 10.0),
            egui::Align2::CENTER_CENTER,
            &it.name,
            font.clone(),
            col,
        );
        p.text(
            rect.center() + Vec2::new(0.0, 10.0),
            egui::Align2::CENTER_CENTER,
            &it.base,
            font,
            col,
        );
    } else {
        let t = if it.base.is_empty() { &it.name } else { &it.base };
        p.text(rect.center(), egui::Align2::CENTER_CENTER, t, font, col);
    }
    if it.lines.is_empty() {
        ui.add_space(4.0);
        ui.weak(it.note.as_deref().unwrap_or("Sin mods que valorar."));
        return;
    }
    separator(ui, art, word, width);
    for l in &it.lines {
        let text = RichText::new(&l.text).color(Color32::from_rgb(136, 136, 255));
        match l.border {
            Some(b) => {
                egui::Frame::new()
                    .stroke(Stroke::new(1.5, b))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        ui.label(text);
                    });
            }
            None => {
                ui.label(text);
            }
        }
        if let Some(b) = &l.below {
            ui.label(RichText::new(format!("-> {b}")).small().color(GREEN));
        }
    }
    if let Some(n) = &it.note {
        separator(ui, art, word, width);
        ui.label(RichText::new(n).small().weak());
    }
}

fn separator(ui: &mut egui::Ui, art: Option<&PobArt>, word: &str, width: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, 10.0), Sense::hover());
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let Some(t) = art.and_then(|a| a.get(&format!("itemsseparator{word}"))) {
        ui.painter()
            .image(t, r.shrink2(Vec2::new(20.0, 0.0)), uv, Color32::WHITE);
    } else {
        ui.painter().hline(
            r.x_range(),
            r.center().y,
            Stroke::new(1.0, Color32::from_gray(80)),
        );
    }
}

/// Tooltip del objeto: el de PoB2 con el estilo del juego o, sin él, el propio.
fn hover_item(resp: egui::Response, it: &DollItem, art: Option<&PobArt>) {
    resp.on_hover_ui(|ui| match &it.tip {
        Some(t) => {
            crate::game_tooltip::draw(ui, t, art, &|l| it.notes.get(l).cloned());
            if let Some(n) = &it.note {
                ui.label(RichText::new(n).small().weak());
            }
        }
        None => tooltip(ui, it, art),
    });
}

/// Dibuja un muñeco y devuelve el slot pulsado.
/// Hueco del muñeco centrado en el ancho disponible (la celda tiene tope: suele sobrar a los lados).
fn centered(ui: &mut egui::Ui, size: Vec2, width: f32) -> Rect {
    let (row, _) = ui.allocate_exact_size(Vec2::new(width.max(size.x), size.y), Sense::hover());
    Rect::from_center_size(row.center(), size)
}

pub fn doll(
    ui: &mut egui::Ui,
    id: &str,
    items: &[DollItem],
    art: Option<&PobArt>,
    selected: Option<&str>,
    width: f32,
) -> Option<String> {
    // 47 px por celda es el tamaño de los iconos del CDN del juego: a ese tamaño se ven nítidos.
    // (en píxeles: con escalado de Windows la celda en puntos es menor; no baja de 32 puntos).
    let cell_px = (width / COLS).clamp(24.0, (NATIVE_CELL / ui.ctx().pixels_per_point()).max(32.0));
    let size = Vec2::new(cell_px * COLS, cell_px * ROWS);
    let area = centered(ui, size, width);
    let mut clicked = None;
    for slot in SLOTS {
        let Some(c) = cell(slot) else { continue };
        let full = Rect::from_min_size(
            area.min + Vec2::new(c.col * cell_px, c.row * cell_px),
            Vec2::new(c.w * cell_px, c.h * cell_px),
        );
        let r = full.shrink(2.0);
        let item = items.iter().find(|i| i.slot == *slot);
        let resp = ui.interact(r, ui.scope_id().with((id, *slot)), Sense::click());
        let p = ui.painter();
        let is_sel = selected == Some(*slot);
        if let Some(it) = item {
            let rc = rarity_color(&it.rarity);
            p.rect_filled(
                r,
                4.0,
                Color32::from_rgba_unmultiplied(rc.r() / 6, rc.g() / 6, rc.b() / 6, 235),
            );
            let border = if is_sel {
                Stroke::new(2.5, Color32::WHITE)
            } else {
                Stroke::new(1.5, it.grade.unwrap_or(rc.gamma_multiply(0.7)))
            };
            p.rect_stroke(r, 4.0, border, egui::StrokeKind::Inside);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            if let Some(icon) = it.icon {
                // Al tamaño real de la textura (el arte del objeto: una varita es 1×3 aunque el hueco sea
                // 2×4), píxel a píxel; nunca se amplía, solo se reduce si no cabe.
                let px = ui.ctx().pixels_per_point();
                let tex = ui.ctx().tex_manager().read().meta(icon).map(|m| m.resolution);
                #[allow(clippy::cast_precision_loss)]
                let native = tex.map_or_else(
                    || Vec2::new(c.w, c.h) * NATIVE_CELL,
                    |[w, h]| Vec2::new(w as f32, h as f32),
                ) / px;
                let room = r.shrink(2.0).size();
                let k = (room.x / native.x).min(room.y / native.y).min(1.0);
                let size = native * k;
                let ir = Rect::from_center_size(full.center(), size);
                let ir = Rect::from_min_size((ir.min * px).round() / px, ir.size());
                p.image(icon, ir, uv, Color32::WHITE);
            } else if let Some(sil) = art.and_then(|a| a.slot_icon(slot)) {
                let s = (cell_px * 0.6).round();
                p.image(
                    sil,
                    Rect::from_center_size(r.center() - Vec2::new(0.0, 6.0), Vec2::splat(s)),
                    uv,
                    rc,
                );
            }
            // El nombre solo cabe en los huecos de 2 celdas de ancho (los frascos lo enseñan en el tooltip).
            if it.icon.is_none() && r.height() >= cell_px * 1.5 && r.width() >= cell_px * 1.5 {
                let t = if it.name.is_empty() { &it.base } else { &it.name };
                let galley = p.layout(t.clone(), egui::FontId::proportional(11.0), rc, r.width() - 6.0);
                p.galley(
                    Pos2::new(
                        r.center().x - galley.size().x / 2.0,
                        r.max.y - galley.size().y - 4.0,
                    ),
                    galley,
                    rc,
                );
            }
            if let Some((b, col)) = &it.badge {
                p.text(
                    r.right_top() + Vec2::new(-4.0, 3.0),
                    egui::Align2::RIGHT_TOP,
                    b,
                    egui::FontId::proportional(11.0),
                    *col,
                );
            }
            let it = it.clone();
            let art_ref = art;
            if resp.clicked() {
                clicked = Some((*slot).to_owned());
            }
            hover_item(resp, &it, art_ref);
        } else {
            p.rect_filled(r, 4.0, Color32::from_rgba_unmultiplied(12, 11, 10, 200));
            p.rect_stroke(
                r,
                4.0,
                Stroke::new(1.0, Color32::from_gray(45)),
                egui::StrokeKind::Inside,
            );
            if let Some(sil) = art.and_then(|a| a.slot_icon(slot)) {
                let s = (cell_px * 0.5).round();
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                p.image(
                    sil,
                    Rect::from_center_size(r.center(), Vec2::splat(s)),
                    uv,
                    Color32::from_gray(70),
                );
            }
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlap(a: Cell, b: Cell) -> bool {
        a.col < b.col + b.w && b.col < a.col + a.w && a.row < b.row + b.h && b.row < a.row + a.h
    }

    #[test]
    fn slots_fit_and_do_not_overlap() {
        let cells: Vec<(&str, Cell)> = SLOTS.iter().map(|s| (*s, cell(s).unwrap())).collect();
        for (i, (sa, a)) in cells.iter().enumerate() {
            assert!(
                a.col >= 0.0 && a.row >= 0.0 && a.col + a.w <= COLS && a.row + a.h <= ROWS,
                "{sa}"
            );
            for (sb, b) in &cells[i + 1..] {
                assert!(!overlap(*a, *b), "{sa} pisa {sb}");
            }
        }
        assert_eq!(cell("Weapon 1 Swap"), None);
    }

    #[test]
    fn mod_colors() {
        let m = |tier, best, used| RatedMod {
            prefix: Some(true),
            lines: vec!["x".into()],
            tier,
            tiers: Some(8),
            best_tier: best,
            quality: None,
            used,
        };
        assert_eq!(mod_color(&m(Some(1), Some(1), true)), Some(GREEN));
        assert_eq!(mod_color(&m(Some(4), Some(2), true)), Some(YELLOW));
        assert_eq!(mod_color(&m(Some(1), Some(1), false)), Some(RED));
        assert_eq!(mod_color(&m(None, None, true)), None);
    }
}
