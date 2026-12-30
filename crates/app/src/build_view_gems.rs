//! Subvista Gemas (spec 009 US1): cada skill con sus supports como fichas con borde de color frente a la
//! guía. Verde = como la guía; amarillo = versión inferior; rojo = la guía lleva otro mejor (debajo);
//! morado = la guía lleva otro, pero el tuyo rinde más.

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};

use ec_build::gem_view::{Chip, SupportState};
use ec_build::loadout::GemPlan;

use crate::build::BuildState;
use crate::pricecheck_panel::{DOWN, GOLD, UP};

pub const GREEN: Color32 = Color32::from_rgb(80, 190, 90);
pub const YELLOW: Color32 = Color32::from_rgb(225, 195, 60);
pub const RED: Color32 = Color32::from_rgb(220, 70, 60);
pub const PURPLE: Color32 = Color32::from_rgb(170, 100, 230);
const NEUTRAL: Color32 = Color32::from_rgb(110, 105, 95);

std::thread_local! {
    /// Iconos de las gemas de este frame (nombre → textura): se rellena al empezar la vista y lo leen
    /// las fichas, para no pasarlo por cada llamada. Solo se usa en el hilo de la interfaz.
    static GEM_ICONS: std::cell::RefCell<std::collections::HashMap<String, egui::TextureId>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// Tooltips de PoB2 por nombre de gema y las imágenes de PoB2 (cabecera de gema), del mismo frame.
    static GEM_TIPS: std::cell::RefCell<GemTips> = std::cell::RefCell::new(GemTips::default());
}

#[derive(Default)]
struct GemTips {
    by_name: std::collections::HashMap<String, ec_build::tooltip::Tooltip>,
    art: Option<crate::pob_art::PobArt>,
}

/// Al pasar el ratón: el tooltip de la gema como en el juego (si PoB2 lo dio) y debajo lo de la build.
fn hover(ui: &mut egui::Ui, name: &str, ours: &str) {
    let drawn = GEM_TIPS.with(|t| {
        let t = t.borrow();
        let Some(tip) = t.by_name.get(name) else {
            return false;
        };
        crate::game_tooltip::draw(ui, tip, t.art.as_ref(), &|_| None);
        true
    });
    if drawn {
        // La primera línea de lo nuestro es el nombre, que ya está en la cabecera.
        let rest: Vec<&str> = ours.lines().skip(1).filter(|l| !l.trim().is_empty()).collect();
        if !rest.is_empty() {
            ui.label(RichText::new(rest.join("\n")).color(Color32::from_gray(215)));
        }
    } else {
        ui.label(ours);
    }
}

/// Icono de la gema (recogido de los anuncios del trade) o, si no lo hay, el círculo de su atributo.
fn gem_dot(p: &egui::Painter, rect: egui::Rect, name: &str, attr: &str) {
    if let Some(t) = GEM_ICONS.with(|m| m.borrow().get(name).copied()) {
        let r = rect.width() / 2.0 + 1.0;
        crate::game_tooltip::circle_image(p, t, rect.center(), r, Color32::WHITE);
        p.circle_stroke(rect.center(), r, Stroke::new(1.0, Color32::from_gray(90)));
    } else {
        p.circle_filled(rect.center(), rect.width() / 2.0 - 0.5, attr_color(attr));
    }
}

pub const KEEP_MSG: &str = "Ya llevas un support que mejora la estadística frente al de la guía";

/// Color del atributo de la gema (círculo cuando no hay icono).
#[must_use]
pub fn attr_color(attr: &str) -> Color32 {
    match attr {
        "str" => Color32::from_rgb(200, 70, 60),
        "dex" => Color32::from_rgb(90, 180, 80),
        "int" => Color32::from_rgb(80, 130, 225),
        _ => Color32::from_rgb(150, 150, 150),
    }
}

fn state_color(s: SupportState) -> Color32 {
    match s {
        SupportState::Match => GREEN,
        SupportState::LowerTier => YELLOW,
        SupportState::Swap => RED,
        SupportState::Keep => PURPLE,
        SupportState::Missing | SupportState::Extra => NEUTRAL,
    }
}

fn pct(d: Option<f64>) -> String {
    d.map_or_else(
        || "PoB2 no lo pudo calcular".to_owned(),
        |d| format!("{d:+.1} % DPS"),
    )
}

/// Una ficha: círculo del atributo y nombre, con borde del color del estado.
fn chip(ui: &mut egui::Ui, name: &str, attr: &str, border: Color32, dim: bool) -> egui::Response {
    let text_col = if dim {
        Color32::from_gray(140)
    } else {
        Color32::from_gray(225)
    };
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(20, 18, 16, 230))
        .stroke(Stroke::new(2.0, border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, p) = ui.allocate_painter(egui::vec2(12.0, 12.0), egui::Sense::hover());
                gem_dot(&p, r.rect, name, attr);
                ui.label(RichText::new(name).color(text_col));
            });
        })
        .response
        .interact(egui::Sense::hover())
}

fn tooltip(c: &Chip) -> String {
    let guide = c.guide.as_ref().map_or("", |g| g.0.as_str());
    match c.state {
        SupportState::Match => format!("{}\nComo en la guía.", c.name),
        SupportState::LowerTier => format!("{}\nLa guía lleva {guide}: {}.", c.name, pct(c.dps_pct)),
        SupportState::Swap => format!("{}\nCambiarlo por {guide}: {}.", c.name, pct(c.dps_pct)),
        SupportState::Keep => format!("{}\n{KEEP_MSG} ({guide}: {}).", c.name, pct(c.dps_pct)),
        SupportState::Missing => match c.dps_pct {
            Some(d) => format!("{}\nLa guía lo lleva y tú no. Añadirlo: {d:+.1} % DPS.", c.name),
            None => format!("{}\nLa guía lo lleva y tú no.", c.name),
        },
        SupportState::Extra => format!(
            "{}\nLa guía no lleva nada en su lugar. Quitarlo: {}.",
            c.name,
            pct(c.dps_pct)
        ),
    }
}

/// Fichas de los supports de una skill, con lo que va debajo de cada una.
/// Coloca `items` en filas que caben en el ancho de la columna. Cada uno se dibuja antes sin mostrarlo
/// para medirlo (`horizontal_wrapped` no sabe lo que ocupa un chip enmarcado hasta colocarlo: se salía,
/// ensanchaba la columna e invadía la de al lado), y cada fila crece hasta lo más alto que lleve.
fn flow<T>(ui: &mut egui::Ui, items: &[T], mut draw: impl FnMut(&mut egui::Ui, &T)) {
    let gap = ui.spacing().item_spacing.x;
    let avail = ui.available_width();
    let mut rows: Vec<Vec<&T>> = vec![Vec::new()];
    let mut used = 0.0;
    for (i, it) in items.iter().enumerate() {
        let mut probe = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("medir", i))
                .max_rect(ui.max_rect())
                .layout(egui::Layout::top_down(egui::Align::Min))
                .sizing_pass()
                .invisible(),
        );
        draw(&mut probe, it);
        let w = probe.min_rect().width();
        if used > 0.0 && used + w > avail {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += w + gap;
        if let Some(r) = rows.last_mut() {
            r.push(it);
        }
    }
    for (i, row) in rows.iter().enumerate() {
        ui.push_id(("fila", i), |ui| {
            ui.horizontal_top(|ui| {
                for it in row {
                    draw(ui, it);
                }
            });
        });
    }
}

/// Un chip y lo que va debajo (el support de la guía, el % de DPS, «falta»…).
fn chip_block(ui: &mut egui::Ui, c: &Chip) {
    ui.vertical(|ui| {
        let missing = c.state == SupportState::Missing;
        chip(ui, &c.name, &c.attr, state_color(c.state), missing)
            .on_hover_ui(|ui| hover(ui, &c.name, &tooltip(c)));
        match c.state {
            SupportState::Swap | SupportState::LowerTier => {
                if let Some(g) = &c.guide {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("->").small().color(UP));
                        let t = format!(
                            "{}
De la guía: {}.",
                            g.0,
                            pct(c.dps_pct)
                        );
                        chip(ui, &g.0, &g.2, GREEN, false).on_hover_ui(|ui| hover(ui, &g.0, &t));
                    });
                    ui.label(RichText::new(pct(c.dps_pct)).small().color(UP));
                }
            }
            SupportState::Keep => {
                ui.label(RichText::new(pct(c.dps_pct)).small().color(PURPLE));
            }
            SupportState::Missing => {
                ui.label(
                    RichText::new(
                        c.dps_pct
                            .map_or_else(|| "falta".to_owned(), |d| format!("falta · {d:+.1} % DPS")),
                    )
                    .small()
                    .color(DOWN),
                );
            }
            SupportState::Extra => {
                ui.label(
                    RichText::new(format!("sobra · quitarlo {}", pct(c.dps_pct)))
                        .small()
                        .weak(),
                );
            }
            SupportState::Match => {}
        }
    });
}

/// Los supports en filas. No con `horizontal_wrapped`: su fila mide lo que el primer chip, sin lo que
/// llevan debajo, y la siguiente fila se pintaba encima al estrechar la ventana.
fn chips(ui: &mut egui::Ui, plan: &GemPlan) {
    flow(ui, &plan.chips, chip_block);
    let keep_notes: Vec<String> = plan
        .chips
        .iter()
        .filter(|c| c.state == SupportState::Keep)
        .filter_map(|c| Some(format!("{} frente a {}", c.name, c.guide.as_ref()?.0)))
        .collect();
    if !keep_notes.is_empty() {
        ui.label(
            RichText::new(format!("{KEEP_MSG}: {}.", keep_notes.join("; ")))
                .small()
                .color(PURPLE),
        );
    }
}

fn skill_head(ui: &mut egui::Ui, name: &str, attr: &str, main: bool, note: Option<(&str, Color32)>) {
    let resp = ui.horizontal(|ui| {
        let (r, p) = ui.allocate_painter(egui::vec2(22.0, 22.0), egui::Sense::hover());
        gem_dot(&p, r.rect, name, attr);
        p.circle_stroke(
            r.rect.center(),
            10.0,
            Stroke::new(1.5, if main { GOLD } else { Color32::from_gray(60) }),
        );
        let head = if main {
            format!("{name} (principal)")
        } else {
            name.to_owned()
        };
        ui.label(
            RichText::new(head)
                .strong()
                .color(if main { GOLD } else { Color32::LIGHT_GRAY }),
        );
        if let Some((t, c)) = note {
            ui.label(RichText::new(t).small().color(c));
        }
    });
    // La skill también enseña su tooltip de PoB2 al pasar el ratón (icono o nombre).
    let label = if main {
        "Habilidad principal de la build"
    } else {
        ""
    };
    let text = format!(
        "{name}
{label}"
    );
    resp.response
        .interact(egui::Sense::hover())
        .on_hover_ui(|ui| hover(ui, name, &text));
}

/// Tooltip de PoB2 de cada gema por su nombre (de tus gemas y de las de la guía, cualquier nivel).
fn gem_tips(
    st: &BuildState,
    names: &[String],
) -> std::collections::HashMap<String, ec_build::tooltip::Tooltip> {
    let mut ids: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    if let Some(l) = &st.loaded {
        for x in l.gems.iter().flat_map(|g| g.gems.iter()) {
            ids.insert(&x.name, &x.id);
        }
    }
    if let Some(lo) = &st.loadout {
        for p in &lo.gems {
            ids.entry(&p.skill).or_insert(&p.skill_id);
        }
        for c in lo.gems.iter().flat_map(|p| p.chips.iter()) {
            ids.entry(&c.name).or_insert(&c.gem_id);
            if let Some(g) = &c.guide {
                ids.entry(&g.0).or_insert(&g.1);
            }
        }
    }
    let mut by_id: std::collections::HashMap<&str, &ec_build::tooltip::Tooltip> =
        std::collections::HashMap::new();
    let maps = st
        .loaded
        .as_ref()
        .map(|l| &l.gem_tips)
        .into_iter()
        .chain(st.loadout.as_ref().map(|lo| &lo.gem_tips));
    for m in maps {
        for (k, t) in m {
            by_id.entry(k.split('@').next().unwrap_or(k)).or_insert(t);
        }
    }
    names
        .iter()
        .filter_map(|n| Some((n.clone(), (*by_id.get(ids.get(n.as_str())?)?).clone())))
        .collect()
}

/// Texturas de los iconos de gema que haya (pedidas a la caché de iconos).
fn load_icons(ui: &egui::Ui, st: &mut BuildState) {
    let now = ui.input(|i| i.time);
    let mut names: Vec<String> = Vec::new();
    if let Some(l) = &st.loaded {
        names.extend(l.gems.iter().flat_map(|g| g.gems.iter().map(|x| x.name.clone())));
    }
    if let Some(lo) = &st.loadout {
        for p in &lo.gems {
            names.push(p.skill.clone());
            for c in &p.chips {
                names.push(c.name.clone());
                if let Some(g) = &c.guide {
                    names.push(g.0.clone());
                }
            }
        }
    }
    names.sort_unstable();
    names.dedup();
    let mut supports: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(l) = &st.loaded {
        supports.extend(
            l.gems
                .iter()
                .flat_map(|g| g.gems.iter())
                .filter(|x| x.support)
                .map(|x| x.name.clone()),
        );
    }
    if let Some(lo) = &st.loadout {
        for c in lo.gems.iter().flat_map(|p| p.chips.iter()) {
            supports.insert(c.name.clone());
            if let Some(g) = &c.guide {
                supports.insert(g.0.clone());
            }
        }
    }
    let tips = gem_tips(st, &names);
    // Iconos de PoB2 (Data/Skills): se leen una vez al abrir Gemas, en un hilo.
    if st.gem_art.is_none()
        && let Some(i) = &st.install
    {
        let paths: Vec<String> = tips.values().filter_map(|t| t.icon.clone()).collect();
        st.gem_art = Some(crate::pob_art::TreeArt::start_gems(
            &i.dir,
            paths,
            ui.ctx().clone(),
        ));
    }
    if let Some(a) = st.gem_art.as_mut() {
        a.poll(ui.ctx());
    }
    if st.art.is_none()
        && let Some(i) = &st.install
    {
        st.art = Some(crate::pob_art::PobArt::load(ui.ctx(), &i.dir));
    }
    let mut map = std::collections::HashMap::new();
    for (n, t) in &tips {
        if let Some(tex) = t.icon.as_deref().and_then(|p| st.gem_art.as_ref()?.get(p)) {
            map.insert(n.clone(), tex);
        }
    }
    GEM_TIPS.with(|g| {
        *g.borrow_mut() = GemTips {
            by_name: tips,
            art: st.art.clone(),
        };
    });
    if let Some(ic) = st.icons.as_mut() {
        ic.poll(ui.ctx(), now);
        // Sin icono de PoB2: el de los anuncios del trade. Los supports, solo los de linaje (los demás
        // comparten un icono genérico que no dice nada): el resto va en círculo de su color.
        let missing: Vec<String> = names.into_iter().filter(|n| !map.contains_key(n)).collect();
        for n in missing {
            if supports.contains(&n) && !st.lineage.contains(&n) {
                continue;
            }
            if let Some(url) = st.base_icons.get(&n).cloned()
                && let Some(t) = ic.get(Some(&url), now)
            {
                map.insert(n, t);
            }
        }
    }
    GEM_ICONS.with(|m| *m.borrow_mut() = map);
}

fn legend(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        for (c, t) in [
            (GREEN, "como la guía"),
            (YELLOW, "versión inferior"),
            (RED, "la guía lleva otro mejor"),
            (PURPLE, "el tuyo rinde más"),
            (NEUTRAL, "falta / sobra"),
        ] {
            let (r, p) = ui.allocate_painter(egui::vec2(14.0, 14.0), egui::Sense::hover());
            p.rect_stroke(
                r.rect.shrink(1.0),
                3.0,
                Stroke::new(2.0, c),
                egui::StrokeKind::Inside,
            );
            ui.label(RichText::new(t).small());
            ui.add_space(6.0);
        }
    });
}

/// Ancho mínimo de una columna de grupos de gemas.
const COLUMN_WIDTH: f32 = 520.0;

/// Un grupo tuyo: la skill y sus supports frente a la guía (o tal cual si la guía no la usa).
fn own_group(ui: &mut egui::Ui, g: &ec_build::GemGroup, plan: Option<&GemPlan>) {
    let skill = g.gems.iter().find(|x| !x.support);
    let attr = skill.map_or("", |s| s.attr.as_str());
    let name = skill.map_or(g.label.as_str(), |s| s.name.as_str());
    ui.push_id(g.index, |ui| {
        if let Some(p) = plan {
            let note = p
                .chips
                .iter()
                .all(|c| c.state == SupportState::Match)
                .then_some(("como en la guía", UP));
            skill_head(ui, name, attr, g.main, note);
            ui.indent("sup", |ui| chips(ui, p));
        } else {
            skill_head(
                ui,
                name,
                attr,
                g.main,
                Some(("la guía no usa esta skill", Color32::from_gray(140))),
            );
            ui.indent("sup", |ui| {
                let supports: Vec<_> = g.gems.iter().filter(|x| x.support).collect();
                flow(ui, &supports, |ui, x| {
                    chip(ui, &x.name, &x.attr, NEUTRAL, false).on_hover_ui(|ui| hover(ui, &x.name, &x.name));
                });
            });
        }
        for i in ec_build::rating::gem_issues(g) {
            ui.label(RichText::new(format!("   · {i}")).small().color(YELLOW));
        }
    });
}

/// Una skill de la guía que no llevas.
fn missing_group(ui: &mut egui::Ui, p: &GemPlan) {
    ui.push_id(&p.skill, |ui| {
        skill_head(
            ui,
            &p.skill,
            &p.skill_attr,
            false,
            Some(("falta la skill (está en la guía)", DOWN)),
        );
        ui.indent("sup", |ui| chips(ui, p));
    });
}

/// La subvista entera. `false` si no hay comparación con la guía (se pinta la vista antigua).
pub fn ui(ui: &mut egui::Ui, st: &mut BuildState) -> bool {
    if st.loaded.is_none() || st.loadout.as_ref().is_none_or(|lo| lo.gems.is_empty()) {
        return false;
    }
    load_icons(ui, st);
    let (Some(l), Some(lo)) = (&st.loaded, &st.loadout) else {
        return false;
    };
    ui.label(RichText::new("Gemas: tuyas frente a la guía").strong());
    legend(ui);
    ui.add_space(6.0);
    let own: Vec<&ec_build::GemGroup> = l.gems.iter().filter(|g| g.enabled).collect();
    let missing: Vec<&GemPlan> = lo.gems.iter().filter(|p| p.own_group.is_none()).collect();
    let n = own.len() + missing.len();
    // Con sitio, en columnas: una sola deja media pantalla vacía.
    let fit = if ui.available_width() >= 3.0 * COLUMN_WIDTH {
        3
    } else if ui.available_width() >= 2.0 * COLUMN_WIDTH {
        2
    } else {
        1
    };
    let cols = fit.min(n.max(1));
    ui.columns(cols, |cs| {
        for i in 0..n {
            // Las columnas de egui son «justificadas»: el texto de varias líneas estiraba los espacios.
            cs[i % cols].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                if let Some(g) = own.get(i) {
                    own_group(ui, g, lo.gems.iter().find(|p| p.own_group == Some(g.index)));
                } else {
                    missing_group(ui, missing[i - own.len()]);
                }
                ui.add_space(8.0);
            });
        }
    });
    true
}
