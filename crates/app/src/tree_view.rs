//! Árbol de pasivas dibujado (spec 007 FR-004): nodos y conexiones de `tree.json` de PoB2, con los
//! tuyos, los de la guía, los que añadir y quitar. Se arrastra y se amplía con la rueda; solo se
//! redibuja con eventos (arrastrar, rueda, ratón encima).

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Color32, Pos2, Sense, Stroke, Vec2};

use ec_build::loadout::{NodeChange, TreePlan};
use ec_build::tree::{NodeKind, TreeData, TreeNode};

pub const COMMON: Color32 = Color32::from_rgb(200, 160, 80);
pub const ADD: Color32 = Color32::from_rgb(110, 200, 110);
pub const REMOVE: Color32 = Color32::from_rgb(220, 90, 90);
pub const PENDING: Color32 = Color32::from_rgb(100, 150, 230);
const EMPTY: Color32 = Color32::from_rgb(70, 70, 70);
const LINK_DIM: Color32 = Color32::from_rgb(45, 45, 45);

/// Cámara del árbol: centro en coordenadas del árbol y zoom (píxeles por unidad).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeCam {
    pub center: (f32, f32),
    pub zoom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Common,
    Add,
    Remove,
    Pending,
    Empty,
}

fn color(m: Mark) -> Color32 {
    match m {
        Mark::Common => COMMON,
        Mark::Add => ADD,
        Mark::Remove => REMOVE,
        Mark::Pending => PENDING,
        Mark::Empty => EMPTY,
    }
}

fn radius(n: &TreeNode) -> f32 {
    match n.kind {
        NodeKind::Keystone => 38.0,
        NodeKind::Notable | NodeKind::ClassStart | NodeKind::AscendancyStart => 28.0,
        NodeKind::Jewel => 26.0,
        NodeKind::Small | NodeKind::Attribute => 16.0,
    }
}

/// Icono y marco de PoB2 con el color del estado en un anillo. `false` si no hay imagen (dibujo simple).
fn draw_art(
    painter: &egui::Painter,
    art: &crate::pob_art::TreeArt,
    n: &TreeNode,
    p: Pos2,
    r: f32,
    m: Mark,
) -> bool {
    let Some(icon) = n.icon.as_deref().and_then(|i| art.get(i)) else {
        return false;
    };
    let on = m != Mark::Empty;
    let uv = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    // Sin asignar: más apagado, pero el marco se sigue viendo y el icono es redondo como en el juego.
    let tint = if on {
        Color32::WHITE
    } else {
        Color32::from_gray(120)
    };
    crate::game_tooltip::circle_image(painter, icon, p, r * 0.95, tint);
    let (frame, scale) = match n.kind {
        NodeKind::Keystone => (
            if on {
                "KeystoneFrameAllocated"
            } else {
                "KeystoneFrameUnallocated"
            },
            1.45,
        ),
        NodeKind::Notable | NodeKind::ClassStart | NodeKind::AscendancyStart => (
            if on {
                "NotableFrameAllocated"
            } else {
                "NotableFrameUnallocated"
            },
            1.5,
        ),
        NodeKind::Jewel => (
            if on {
                "JewelFrameAllocated"
            } else {
                "JewelFrameUnallocated"
            },
            1.5,
        ),
        NodeKind::Small | NodeKind::Attribute => {
            (if on { "PSSkillFrameActive" } else { "PSSkillFrame" }, 1.45)
        }
    };
    if let Some(f) = art.get(frame) {
        painter.image(
            f,
            egui::Rect::from_center_size(p, Vec2::splat(r * 2.0 * scale)),
            uv,
            if on {
                Color32::WHITE
            } else {
                Color32::from_gray(175)
            },
        );
    }
    if on {
        painter.circle_stroke(p, r * 1.05, Stroke::new((r * 0.16).clamp(1.5, 3.5), color(m)));
    }
    true
}

/// Puntos de un arco de la órbita entre dos nodos del mismo grupo y radio (por el lado corto).
#[allow(clippy::many_single_char_names)] // geometría: centro, radio, extremos y ángulo
fn arc_points(c: (f32, f32), r: f32, a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let ang = |p: (f32, f32)| (p.1 - c.1).atan2(p.0 - c.0);
    let (a0, mut a1) = (ang(a), ang(b));
    let mut d = a1 - a0;
    while d > std::f32::consts::PI {
        a1 -= std::f32::consts::TAU;
        d = a1 - a0;
    }
    while d < -std::f32::consts::PI {
        a1 += std::f32::consts::TAU;
        d = a1 - a0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let steps = ((d.abs() / 0.12).ceil() as usize).clamp(2, 24);
    #[allow(clippy::cast_precision_loss)]
    (0..=steps)
        .map(|i| a0 + d * i as f32 / steps as f32)
        .map(|t| (c.0 + r * t.cos(), c.1 + r * t.sin()))
        .collect()
}

/// Dibuja el árbol en todo el espacio disponible. Devuelve el nodo bajo el ratón.
/// Tooltip de un nodo como en el juego: cabecera de PoB2 según su tipo, nombre y stats en azul; debajo,
/// lo que el cambio aporta a tu build.
pub fn node_tooltip(
    ui: &mut egui::Ui,
    n: &TreeNode,
    gain: Option<&NodeChange>,
    col: Color32,
    pob_art: Option<&crate::pob_art::PobArt>,
) {
    use crate::game_tooltip as gt;
    let word = if n.ascendancy.is_some() {
        "ascendancy"
    } else {
        match n.kind {
            NodeKind::Keystone => "keystone",
            NodeKind::Notable | NodeKind::ClassStart | NodeKind::AscendancyStart => "notable",
            NodeKind::Jewel => "jewel",
            NodeKind::Small | NodeKind::Attribute => "normal",
        }
    };
    gt::frame(ui, |ui| {
        gt::header(
            ui,
            pob_art,
            gt::Header::Passive(word),
            &[(n.name.clone(), 20)],
            [230, 214, 182],
        );
        for s in &n.stats {
            gt::line(ui, &format!("^x8888FF{s}"), 18, false, true);
        }
        if let Some(g) = gain {
            gt::separator(ui, pob_art, gt::Header::Passive(word));
            let t = if g.calculated {
                format!(
                    "Cambio en tu build: {:+.1} puntos · DPS {:+.1}% · EHP {:+.0}",
                    g.gain, g.dps_pct, g.ehp
                )
            } else {
                "PoB2 no calcula este cambio suelto (keystone o ascendencia)".to_owned()
            };
            gt::line(
                ui,
                &format!("^x{:02X}{:02X}{:02X}{t}", col.r(), col.g(), col.b()),
                16,
                false,
                true,
            );
        }
    });
}

/// Imágenes de PoB2 para el árbol: iconos y marcos de nodo, y cabeceras del tooltip.
#[derive(Clone, Copy, Default)]
pub struct Images<'a> {
    pub icons: Option<&'a crate::pob_art::TreeArt>,
    pub pob: Option<&'a crate::pob_art::PobArt>,
}

#[allow(clippy::too_many_lines, clippy::many_single_char_names)] // dibujo en un solo pase: cámara, conexiones, nodos y tooltip
pub fn show(
    ui: &mut egui::Ui,
    tree: &TreeData,
    own: &BTreeSet<u32>,
    plan: Option<&TreePlan>,
    ascendancy: Option<&str>,
    cam: &mut Option<TreeCam>,
    images: Images<'_>,
) -> Option<u32> {
    let (art, pob_art) = (images.icons, images.pob);
    let size = ui.available_size().max(Vec2::new(300.0, 300.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(12, 12, 14));

    let improved: BTreeSet<u32> = plan
        .and_then(|p| p.improved.as_ref())
        .map_or_else(|| own.clone(), |t| t.nodes.iter().map(|n| n.0).collect());
    let pending: BTreeSet<u32> =
        plan.map_or_else(BTreeSet::new, |p| p.pending.iter().map(|c| c.id).collect());
    let gains: HashMap<u32, NodeChange> = plan.map_or_else(HashMap::new, |p| {
        p.add
            .iter()
            .chain(&p.remove)
            .chain(&p.pending)
            .map(|c| (c.id, *c))
            .collect()
    });
    let mark = |id: u32| match (own.contains(&id), improved.contains(&id)) {
        (true, true) => Mark::Common,
        (false, true) => Mark::Add,
        (true, false) => Mark::Remove,
        (false, false) if pending.contains(&id) => Mark::Pending,
        _ => Mark::Empty,
    };
    // Las ascendencias de otras clases no se dibujan.
    let visible = |n: &TreeNode| n.ascendancy.is_none() || n.ascendancy.as_deref() == ascendancy;

    let c = cam.get_or_insert_with(|| {
        let pts: Vec<(f32, f32)> = own
            .iter()
            .filter_map(|id| tree.nodes.get(id))
            .filter(|n| n.ascendancy.is_none())
            .map(|n| n.pos)
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let center = if pts.is_empty() {
            (0.0, 0.0)
        } else {
            (
                pts.iter().map(|p| p.0).sum::<f32>() / pts.len() as f32,
                pts.iter().map(|p| p.1).sum::<f32>() / pts.len() as f32,
            )
        };
        TreeCam {
            center,
            zoom: rect.height() / 9000.0,
        }
    });
    if resp.dragged() {
        let d = resp.drag_delta();
        c.center.0 -= d.x / c.zoom;
        c.center.1 -= d.y / c.zoom;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            let before = c.zoom;
            c.zoom = (c.zoom * (scroll * 0.0025).exp()).clamp(0.01, 1.5);
            // Zoom anclado al cursor.
            if let Some(p) = resp.hover_pos() {
                let w = (
                    c.center.0 + (p.x - rect.center().x) / before,
                    c.center.1 + (p.y - rect.center().y) / before,
                );
                c.center = (
                    w.0 - (p.x - rect.center().x) / c.zoom,
                    w.1 - (p.y - rect.center().y) / c.zoom,
                );
            }
        }
    }
    let cam_v = *c;
    let to_screen = |p: (f32, f32)| {
        Pos2::new(
            rect.center().x + (p.0 - cam_v.center.0) * cam_v.zoom,
            rect.center().y + (p.1 - cam_v.center.1) * cam_v.zoom,
        )
    };
    let view = rect.expand(40.0);
    // Fondo de tu ascendencia en el centro del árbol, como en el juego (sus nodos ya están ahí).
    if let (Some(asc), Some(icons)) = (ascendancy, art)
        && let Some((img, side)) = tree.ascendancy_art.get(asc)
        && let Some(tex) = icons.get(img)
    {
        let r = egui::Rect::from_center_size(to_screen((0.0, 0.0)), Vec2::splat(side * cam_v.zoom));
        let uv = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(tex, r, uv, Color32::from_white_alpha(170));
    }
    let link_w = (cam_v.zoom * 6.0).clamp(0.6, 4.0);

    for l in &tree.links {
        let (Some(a), Some(b)) = (tree.nodes.get(&l.a), tree.nodes.get(&l.b)) else {
            continue;
        };
        if !visible(a) || !visible(b) {
            continue;
        }
        let (pa, pb) = (to_screen(a.pos), to_screen(b.pos));
        if !view.contains(pa) && !view.contains(pb) {
            continue;
        }
        let (ma, mb) = (mark(l.a), mark(l.b));
        let col = match (ma, mb) {
            (Mark::Common, Mark::Common) => COMMON,
            (Mark::Add | Mark::Common, Mark::Add) | (Mark::Add, Mark::Common) => ADD,
            (Mark::Remove | Mark::Common, Mark::Remove) | (Mark::Remove, Mark::Common) => REMOVE,
            _ => LINK_DIM,
        };
        let stroke = Stroke::new(if col == LINK_DIM { link_w * 0.6 } else { link_w }, col);
        let same_orbit = a.center == b.center && (a.radius - b.radius).abs() < 0.5 && a.radius > 0.0;
        if same_orbit && cam_v.zoom > 0.03 {
            let pts: Vec<Pos2> = arc_points(a.center, a.radius, a.pos, b.pos)
                .into_iter()
                .map(to_screen)
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
        } else {
            painter.line_segment([pa, pb], stroke);
        }
    }

    let hover = resp.hover_pos();
    let mut hovered: Option<(u32, f32)> = None;
    for n in tree.nodes.values() {
        if !visible(n) {
            continue;
        }
        let p = to_screen(n.pos);
        if !view.contains(p) {
            continue;
        }
        let m = mark(n.id);
        let r = (radius(n) * cam_v.zoom).max(if m == Mark::Empty { 1.2 } else { 2.2 });
        if r >= 5.0
            && let Some(a) = art
            && draw_art(&painter, a, n, p, r, m)
        {
        } else if m == Mark::Empty {
            painter.circle_filled(p, r, EMPTY);
        } else {
            painter.circle_filled(p, r, color(m));
            if matches!(n.kind, NodeKind::Keystone | NodeKind::Notable) && r > 4.0 {
                painter.circle_stroke(p, r + 1.5, Stroke::new(1.2, Color32::from_black_alpha(200)));
            }
        }
        // Las «Mastery» de PoE2 son solo decoración (sin stats): no llevan tooltip.
        if let Some(h) = hover.filter(|_| !n.only_image) {
            let d = h.distance(p);
            if d <= r + 4.0 && hovered.is_none_or(|(_, best)| d < best) {
                hovered = Some((n.id, d));
            }
        }
    }

    // Leyenda.
    let mut y = rect.top() + 8.0;
    for (col, text) in [
        (COMMON, "tuyo y de la guía"),
        (ADD, "añadir"),
        (REMOVE, "quitar"),
        (PENDING, "pendiente (más nivel)"),
        (EMPTY, "sin asignar"),
    ] {
        let p = Pos2::new(rect.left() + 14.0, y + 7.0);
        painter.circle_filled(p, 5.0, col);
        painter.text(
            p + Vec2::new(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(12.0),
            Color32::LIGHT_GRAY,
        );
        y += 18.0;
    }

    let hovered = hovered.map(|h| h.0);
    if let Some(id) = hovered
        && let Some(n) = tree.nodes.get(&id)
    {
        // Como en el juego: cabecera de PoB2 según el tipo de nodo, el nombre y sus stats en azul.
        let gain = gains.get(&id).copied();
        let col = color(mark(id));
        resp.on_hover_ui_at_pointer(|ui| node_tooltip(ui, n, gain.as_ref(), col, pob_art));
    }
    hovered
}
