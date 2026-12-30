//! Tooltips con el estilo del juego (spec 009): cabecera de PoB2 según el tipo, la fuente del juego si
//! está instalada, separadores y los colores de PoB2. Lo usan objetos, gemas y pasivas.

use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2, text::LayoutJob};

use ec_build::tooltip::{TipLine, Tooltip, spans};

use crate::pob_art::PobArt;

pub const WIDTH: f32 = 400.0;
const BG: Color32 = Color32::from_rgba_premultiplied(8, 7, 6, 245);
const MOD_BLUE: [u8; 3] = [0x88, 0x88, 0xff];

/// Nota de un mod (vista avanzada): borde de color, línea pequeña encima y lo que va debajo.
#[derive(Debug, Clone)]
pub struct ModNote {
    pub border: Color32,
    pub label: String,
    pub below: Option<String>,
}

/// Tipo de cabecera de PoB2: `itemsheader<palabra>…` o `<palabra>passiveheader…`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Header {
    Item(&'static str),
    Gem,
    Passive(&'static str),
}

impl Header {
    fn files(self) -> [String; 3] {
        let (a, b) = match self {
            Self::Item(w) => (format!("itemsheader{w}"), String::new()),
            Self::Gem => ("itemsheadergem".to_owned(), String::new()),
            Self::Passive(w) => (format!("{w}passiveheader"), String::new()),
        };
        let _ = b;
        [format!("{a}left"), format!("{a}middle"), format!("{a}right")]
    }

    fn separator(self) -> String {
        match self {
            Self::Item(w) => format!("itemsseparator{w}"),
            Self::Gem => "itemsseparatorgem".to_owned(),
            Self::Passive(_) => "itemsseparatorwhite".to_owned(),
        }
    }
}

fn c32([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Tamaño de PoB2 (px a 1080p) → puntos de egui.
fn font(size: u8) -> FontId {
    FontId::new((f32::from(size) * 0.78).clamp(11.0, 20.0), crate::fonts::family())
}

/// Imagen recortada en círculo (iconos de pasivas, skills y supports como en el juego): un abanico de
/// triángulos con las coordenadas de textura del círculo inscrito.
#[allow(clippy::many_single_char_names)] // geometría: radio, ángulo, seno y coseno
pub fn circle_image(p: &egui::Painter, tex: egui::TextureId, center: Pos2, r: f32, tint: Color32) {
    use std::f32::consts::TAU;
    let mut mesh = egui::Mesh::with_texture(tex);
    let n: u32 = if r > 24.0 { 48 } else { 28 };
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: Pos2::new(0.5, 0.5),
        color: tint,
    });
    for i in 0..=n {
        #[allow(clippy::cast_precision_loss)]
        let a = TAU * i as f32 / n as f32;
        let (s, c) = a.sin_cos();
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center + Vec2::new(c, s) * r,
            uv: Pos2::new(0.5 + c * 0.5, 0.5 + s * 0.5),
            color: tint,
        });
    }
    for i in 1..=n {
        mesh.add_triangle(0, i, i + 1);
    }
    p.add(egui::Shape::mesh(mesh));
}

/// La fuente del juego trae ligaduras «ff», «fi», «ffi» y «fl» que se dibujan en blanco («E ciency»).
/// egui solo las aplica dentro de una misma sección, así que se corta la sección tras cada «f».
pub fn append_no_ligatures(j: &mut LayoutJob, text: &str, fmt: &egui::TextFormat) {
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if ch == 'f' || ch == 'F' {
            let end = i + ch.len_utf8();
            j.append(&text[start..end], 0.0, fmt.clone());
            start = end;
        }
    }
    if start < text.len() {
        j.append(&text[start..], 0.0, fmt.clone());
    }
}

fn job(text: &str, size: u8, italic: bool, default: [u8; 3], wrap: f32, center: bool) -> LayoutJob {
    let mut j = LayoutJob::default();
    for (col, t) in spans(text, default) {
        let mut fmt = egui::TextFormat::simple(font(size), c32(col));
        fmt.italics = italic;
        append_no_ligatures(&mut j, &t, &fmt);
    }
    j.wrap.max_width = wrap;
    if center {
        j.halign = egui::Align::Center;
    }
    j
}

/// Cabecera: imágenes de PoB2 con el título encima (una o dos líneas).
#[allow(clippy::many_single_char_names, clippy::single_match_else)] // geometría (l, m, r, h, p) y respaldo sin imágenes
pub fn header(
    ui: &mut egui::Ui,
    art: Option<&PobArt>,
    kind: Header,
    titles: &[(String, u8)],
    color: [u8; 3],
) {
    let h = if titles.len() > 1 { 54.0 } else { 36.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(WIDTH, h), Sense::hover());
    let p = ui.painter();
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let [l, m, r] = kind.files();
    match art.map(|a| (a.get(&l), a.get(&m), a.get(&r))) {
        Some((Some(l), Some(m), Some(r))) => {
            let side = (h * 0.8).min(WIDTH / 4.0);
            p.image(
                l,
                Rect::from_min_size(rect.min, Vec2::new(side, h)),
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
            p.rect_filled(rect, 2.0, Color32::from_rgb(28, 22, 16));
            p.rect_stroke(
                rect,
                2.0,
                Stroke::new(1.0, c32(color).gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
        }
    }
    let n = titles.len().max(1);
    #[allow(clippy::cast_precision_loss)]
    let step = h / (n as f32 + 1.0);
    for (i, (t, size)) in titles.iter().enumerate() {
        let g = ui
            .ctx()
            .fonts_mut(|f| f.layout_job(job(t.trim(), (*size).min(22), false, color, WIDTH - 40.0, true)));
        #[allow(clippy::cast_precision_loss)]
        let y = rect.min.y + step * (i as f32 + 1.0) - g.size().y / 2.0;
        ui.painter().galley(
            Pos2::new(rect.center().x - g.rect.center().x, y),
            g,
            Color32::WHITE,
        );
    }
}

pub fn separator(ui: &mut egui::Ui, art: Option<&PobArt>, kind: Header) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(WIDTH, 9.0), Sense::hover());
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let Some(t) = art.and_then(|a| a.get(&kind.separator())) {
        ui.painter().image(
            t,
            Rect::from_center_size(r.center(), Vec2::new(WIDTH * 0.85, 9.0)),
            uv,
            Color32::WHITE,
        );
    } else {
        ui.painter().hline(
            r.x_range().shrink(30.0),
            r.center().y,
            Stroke::new(1.0, Color32::from_gray(70)),
        );
    }
}

/// Una línea de texto (con códigos de color), centrada o no.
pub fn line(ui: &mut egui::Ui, text: &str, size: u8, italic: bool, center: bool) {
    let text = if center {
        text.trim().to_owned()
    } else {
        text.trim_start().to_owned()
    };
    let j = job(&text, size, italic, MOD_BLUE, WIDTH - 24.0, center);
    let g = ui.ctx().fonts_mut(|f| f.layout_job(j));
    let (r, _) = ui.allocate_exact_size(Vec2::new(WIDTH, g.size().y + 2.0), Sense::hover());
    let x = if center {
        r.center().x - g.rect.center().x
    } else {
        r.min.x + 12.0
    };
    ui.painter()
        .galley(Pos2::new(x, r.min.y + 1.0), g, Color32::WHITE);
}

fn noted_line(ui: &mut egui::Ui, text: &str, size: u8, note: &ModNote, center: bool) {
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new(&note.label)
                .size(10.5)
                .color(Color32::from_gray(125)),
        );
    });
    egui::Frame::new()
        .stroke(Stroke::new(1.5, note.border))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(0, 1))
        .outer_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.set_width(WIDTH - 22.0);
            let j = job(text.trim(), size, false, MOD_BLUE, WIDTH - 40.0, center);
            let g = ui.ctx().fonts_mut(|f| f.layout_job(j));
            let (r, _) = ui.allocate_exact_size(Vec2::new(WIDTH - 22.0, g.size().y + 2.0), Sense::hover());
            let x = if center {
                r.center().x - g.rect.center().x
            } else {
                r.min.x + 4.0
            };
            ui.painter()
                .galley(Pos2::new(x, r.min.y + 1.0), g, Color32::WHITE);
        });
    if let Some(b) = &note.below {
        line(ui, &format!("^x50BE5A-> {b}"), 15, false, center);
    }
    ui.add_space(2.0);
}

/// Marco del tooltip entero.
pub fn frame(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(BG)
        .stroke(Stroke::new(1.0, Color32::from_gray(50)))
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = 1.0;
            add(ui);
            ui.add_space(4.0);
        });
}

/// Un tooltip de PoB2 entero. `notes`: nota de cada línea de mod (por su texto sin códigos).
pub fn draw(ui: &mut egui::Ui, tip: &Tooltip, art: Option<&PobArt>, notes: &dyn Fn(&str) -> Option<ModNote>) {
    let kind = match tip.header.as_deref() {
        Some("GEM") => Header::Gem,
        Some(r) => Header::Item(crate::pob_art::rarity_word(r)),
        None => Header::Item("white"),
    };
    let center = kind != Header::Gem;
    let n = tip.title_len();
    let titles: Vec<(String, u8)> = tip.lines[..n]
        .iter()
        .filter_map(|l| match l {
            TipLine::Text { size, text, .. } => Some((text.clone(), *size)),
            TipLine::Sep => None,
        })
        .collect();
    let first = titles
        .first()
        .map(|t| ec_build::tooltip::spans(&t.0, [200, 200, 200]));
    let color = first
        .and_then(|s| s.first().map(|x| x.0))
        .unwrap_or([200, 200, 200]);
    frame(ui, |ui| {
        header(ui, art, kind, &titles, color);
        let body = &tip.lines[n..];
        for (i, l) in body.iter().enumerate() {
            match l {
                // El primer separador va justo debajo de la cabecera y el último cierra: no se pintan.
                TipLine::Sep if i == 0 || i + 1 == body.len() => {}
                TipLine::Sep => separator(ui, art, kind),
                TipLine::Text { size, text, italic } => {
                    let plain = ec_build::tooltip::plain(text);
                    match notes(plain.trim()) {
                        Some(note) => noted_line(ui, text, *size, &note, center),
                        None => line(ui, text, *size, *italic, center),
                    }
                }
            }
        }
    });
}
