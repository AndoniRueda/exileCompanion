//! Dibujo del alijo (spec 004 FR-003): el mismo en la pestaña **Alijo** y en la ventana sobre el juego.

use eframe::egui::{self, Color32, RichText, Sense, Stroke};

use ec_stash::{Source, StashItem};

use crate::icons::IconTextures;
use crate::pricecheck_panel::{BORDER, GOLD, MAGIC, MUTED, NORMAL, RARE, UNIQUE};
use crate::stash::{Layout, SECS_PER_APPRAISAL, StashState, display_name};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StashCommand {
    Refresh,
    Appraise,
    /// Tasar también los raros de mods bajos (que se dan por sin valor sin buscar).
    AppraiseLow,
    StopAppraise,
    SetAccount(String),
    /// Abrir la ventana de login de GGG para obtener la sesión automáticamente.
    StartSessionLogin,
    /// Guardar (cifrada) la sesión de pathofexile.com para leer tus anuncios.
    SetSession(String),
    ClearSession,
    /// Quitar un objeto de la pestaña privada local.
    RemoveLocal(i64),
}

pub struct StashCtx<'a> {
    pub icons: &'a mut IconTextures,
    /// Reloj de egui (para los iconos).
    pub now: f64,
    /// Segundos desde la época (para las esperas).
    pub epoch: f64,
    /// Moneda en que se muestran los valores.
    pub units: crate::units::Units,
    pub account: Option<&'a str>,
    pub league: Option<&'a str>,
    /// Escala (1 en la ventana principal; la del juego en la ventana sobre él).
    pub s: f32,
}

fn rarity_color(frame: u8) -> Color32 {
    match frame {
        1 => MAGIC,
        2 => RARE,
        3 => UNIQUE,
        5 => Color32::from_rgb(170, 158, 130),
        4 => Color32::from_rgb(27, 162, 155),
        _ => NORMAL,
    }
}

fn source_label(s: Source) -> &'static str {
    match s {
        Source::Exchange => "caché de precios",
        Source::Unique => "precio histórico de únicos (poe2scout)",
        Source::Appraisal => "tasación con el trade",
        Source::Asked => "precio que pides (sin tasar)",
        Source::Junk => "mods bajos: sin valor de mercado (no se ha buscado en el trade)",
    }
}

/// Valor en la moneda que toca (ex < 3 c ≤ chaos < 1 div ≤ divine < 1 mirror).
pub fn fmt_value(ex: f64, units: crate::units::Units) -> String {
    units.text(ex)
}

pub fn ui(ui: &mut egui::Ui, st: &mut StashState, c: &mut StashCtx<'_>, out: &mut Vec<StashCommand>) {
    c.icons.poll(ui.ctx(), c.now);
    let Some(account) = c.account else {
        account_form(ui, st, out);
        return;
    };
    session_form(ui, st, out);
    toolbar(ui, st, c, account, out);
    if let Some(at) = st.retry_at {
        let left = (at - c.epoch).max(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let secs = left.ceil() as u64;
        ui.colored_label(
            Color32::from_rgb(230, 180, 60),
            format!(
                "El trade pide esperar {}:{:02} (límite de peticiones). Se actualizará solo al terminar.",
                secs / 60,
                secs % 60
            ),
        );
    }
    for e in &st.errors {
        ui.colored_label(Color32::from_rgb(230, 180, 60), e);
    }
    if st.items.is_empty() {
        ui.add_space(12.0);
        ui.label(if st.busy() {
            "Leyendo tus anuncios del trade…"
        } else {
            "No hay objetos. Pulsa Actualizar para leer tus pestañas públicas (las privadas y la de mercader no salen)."
        });
        return;
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (i, tab) in st.tabs.iter().enumerate() {
            let t = st.tab_totals(tab);
            let text = format!("{} · {}", tab.name, fmt_value(t.total_ex, c.units));
            if ui.selectable_label(st.tab == i, text).clicked() {
                st.tab = i;
            }
        }
    });
    ui.separator();
    let avail = ui.available_size();
    let side_min = (300.0 * c.s).min(avail.x * 0.4);
    let main_w = match st.layout {
        // La cuadrícula es cuadrada: lo que sobra de ancho es para el lateral.
        Layout::Grid => (avail.x - side_min - 16.0).min(avail.y - 28.0).max(200.0),
        Layout::List => (avail.x - side_min - 16.0).max(200.0),
    };
    let side = (avail.x - main_w - 16.0).max(side_min);
    let top_down = egui::Layout::top_down(egui::Align::Min);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(main_w, avail.y), top_down, |ui| {
            ui.set_width(main_w);
            match st.layout {
                Layout::Grid => grid(ui, st, c),
                Layout::List => list(ui, st, c, out),
            }
        });
        ui.separator();
        ui.allocate_ui_with_layout(egui::vec2(side, avail.y), top_down, |ui| {
            ui.set_width(side);
            history(ui, st, c);
        });
    });
}

fn account_form(ui: &mut egui::Ui, st: &mut StashState, out: &mut Vec<StashCommand>) {
    ui.heading("Alijo");
    ui.label("Para ver tus pestañas públicas, escribe tu nombre de cuenta del trade (aparece en tus anuncios, con el #).");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut st.account_edit).hint_text("Nombre#1234"));
        let ok = ec_core::config::valid_account(st.account_edit.trim());
        if ui.add_enabled(ok, egui::Button::new("Guardar")).clicked() {
            out.push(StashCommand::SetAccount(st.account_edit.trim().to_owned()));
        }
        if !ok && !st.account_edit.is_empty() {
            ui.weak("formato: Nombre#1234");
        }
    });
    ui.weak("La cuenta solo se envía al trade oficial, para buscar tus anuncios.");
}

/// Sesión de pathofexile.com: GGG ya no deja buscar los anuncios de una cuenta sin iniciar sesión.
fn session_form(ui: &mut egui::Ui, st: &mut StashState, out: &mut Vec<StashCommand>) {
    if st.session.saved {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Sesión del trade guardada (cifrada)").color(GOLD))
                .on_hover_text(
                    "Cifrada con la protección de datos de Windows: solo tu usuario, en este equipo, puede \
                     descifrarla. Solo se usa para leer tus anuncios; el price check sigue siendo anónimo.",
                );
            if ui.small_button("Borrar sesión").clicked() {
                out.push(StashCommand::ClearSession);
            }
        });
        return;
    }
    ui.group(|ui| {
        ui.label(
            RichText::new("GGG ya no deja leer los anuncios de una cuenta sin iniciar sesión.").strong(),
        );
        if st.login.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Inicia sesión en la ventana de GGG que se ha abierto…");
            });
            return;
        }
        if ui
            .button("Iniciar sesión en GGG (abre una ventana)")
            .on_hover_text(
                "Abre la página de login real de pathofexile.com en una ventana aparte. Inicias sesión tú \
                 (la app no ve tu contraseña ni el 2FA) y, al entrar, guarda tu sesión cifrada. La ventana \
                 se cierra sola.",
            )
            .clicked()
        {
            out.push(StashCommand::StartSessionLogin);
        }
        ui.add_space(4.0);
        ui.label(RichText::new("o pega el POESESSID a mano:").weak());
        ui.label(
            "es la cookie de sesión de pathofexile.com (en el navegador, con la sesión iniciada: F12 → \
             Aplicación/Almacenamiento → Cookies → POESESSID).",
        );
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.session.edit)
                    .password(true)
                    .hint_text("POESESSID")
                    .desired_width(260.0),
            );
            let v = st.session.edit.trim();
            let ok = v.len() >= 16 && v.chars().all(|c| c.is_ascii_hexdigit());
            if ui.add_enabled(ok, egui::Button::new("Guardar cifrada")).clicked() {
                out.push(StashCommand::SetSession(std::mem::take(&mut st.session.edit).trim().to_owned()));
            }
        });
        ui.weak(
            "Se guarda cifrada con la protección de datos de Windows (solo tu usuario, en este equipo, puede \
             leerla) y solo se envía a pathofexile.com al leer tus anuncios. Da acceso a tu cuenta: no la \
             compartas. Al cerrar sesión en la web deja de valer.",
        );
    });
}

fn toolbar(
    ui: &mut egui::Ui,
    st: &mut StashState,
    c: &StashCtx<'_>,
    account: &str,
    out: &mut Vec<StashCommand>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(account);
        ui.separator();
        let busy = st.busy();
        if ui
            .add_enabled(!busy && c.league.is_some(), egui::Button::new("Actualizar"))
            .on_hover_text("Leer tus anuncios del trade y guardar un snapshot")
            .clicked()
        {
            out.push(StashCommand::Refresh);
        }
        if let Some(a) = &st.appraising {
            {
                if ui.button("Detener").clicked() {
                    out.push(StashCommand::StopAppraise);
                }
                let left = a.total.saturating_sub(a.done);
                #[allow(clippy::cast_precision_loss)]
                let eta = (left as f64 * SECS_PER_APPRAISAL).ceil();
                let wait = a
                    .waiting_until
                    .map(|w| (w - c.epoch).max(0.0))
                    .filter(|w| *w >= 1.0)
                    .map_or_else(String::new, |w| {
                        format!(" · esperando al límite del trade {w:.0} s")
                    });
                ui.label(format!(
                    "Tasando {}/{} · ~{} restante{wait}",
                    a.done,
                    a.total,
                    fmt_secs(eta)
                ));
            }
        } else {
            {
                let pending = st.to_appraise(false).len();
                let can = !busy && !st.from_snapshot && pending > 0;
                if ui
                    .add_enabled(can, egui::Button::new(format!("Tasar ({pending})")))
                    .on_hover_text(
                        "Tasar en el trade los raros (y los únicos sin precio histórico), de uno en uno",
                    )
                    .clicked()
                {
                    out.push(StashCommand::Appraise);
                }
                let low = st.to_appraise(true).len();
                if low > 0
                    && ui
                        .add_enabled(!busy && !st.from_snapshot, egui::Button::new(format!("Tasar también los de mods bajos ({low})")))
                        .on_hover_text(format!(
                            "Raros sin al menos {} mods de tier 1–2, fracturados ni +nivel de gemas: se dan por sin valor sin gastar búsquedas",
                            ec_stash::GOOD_MODS_MIN
                        ))
                        .clicked()
                {
                    out.push(StashCommand::AppraiseLow);
                }
            }
        }
        if let Some((read, total)) = st.loading {
            ui.spinner();
            let wait = st
                .load_wait
                .map(|w| (w - c.epoch).max(0.0))
                .filter(|w| *w >= 1.0)
                .map_or_else(String::new, |w| {
                    format!(" · esperando al límite del trade {}", fmt_secs(w.ceil()))
                });
            ui.label(format!("leyendo {read}/{total}{wait}"));
        }
        ui.separator();
        let t = st.totals();
        ui.label(
            RichText::new(format!("≈ {}", fmt_value(t.total_ex, c.units)))
                .strong()
                .color(GOLD),
        );
        let pending = st.to_appraise(false).len();
        let pct = if pending > 0 {
            format!("{:.0} % tasado · {pending} sin tasar", t.appraised_pct())
        } else {
            format!("{:.0} % tasado", t.appraised_pct())
        };
        ui.label(pct)
            .on_hover_text("Parte del total que sale de precios de mercado; el resto es el precio que pides");
        if st.from_snapshot
            && let Some(s) = &st.snapshot
        {
            ui.weak(format!(
                "· snapshot {}",
                ec_core::time::format_age_es(ec_core::time::age_secs(ec_core::time::Timestamp::now(), s.at))
            ));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.selectable_value(&mut st.layout, Layout::List, "Lista");
            ui.selectable_value(&mut st.layout, Layout::Grid, "Alijos");
        });
    });
}

fn fmt_secs(s: f64) -> String {
    if s >= 60.0 {
        format!("{:.0} min", (s / 60.0).ceil())
    } else {
        format!("{s:.0} s")
    }
}

fn grid(ui: &mut egui::Ui, st: &StashState, c: &mut StashCtx<'_>) {
    let Some(tab) = st.tabs.get(st.tab) else { return };
    #[allow(clippy::cast_precision_loss)]
    let n = tab.grid as f32;
    let size = ui.available_width().min(ui.available_height() - 24.0).max(120.0);
    let cell = size / n;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, Color32::from_rgb(14, 12, 10));
    for i in 0..tab.grid {
        for j in 0..tab.grid {
            #[allow(clippy::cast_precision_loss)]
            let r = egui::Rect::from_min_size(
                rect.min + egui::vec2(i as f32 * cell, j as f32 * cell),
                egui::vec2(cell, cell),
            )
            .shrink(0.5);
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, Color32::from_rgb(34, 30, 24)),
                egui::StrokeKind::Inside,
            );
        }
    }
    for &idx in &tab.items {
        let it = &st.items[idx];
        #[allow(clippy::cast_precision_loss)]
        let r = egui::Rect::from_min_size(
            rect.min + egui::vec2(it.x as f32 * cell, it.y as f32 * cell),
            egui::vec2(it.w as f32 * cell, it.h as f32 * cell),
        )
        .shrink(1.0);
        let color = rarity_color(it.item.frame);
        p.rect_filled(r, 2.0, color.gamma_multiply(0.12));
        p.rect_stroke(
            r,
            2.0,
            Stroke::new(1.0, color.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        if let Some(tex) = c.icons.get(it.item.icon.as_deref(), c.now) {
            let img = r.shrink(cell * 0.06);
            p.image(
                tex,
                img,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if let Some(v) = it.value.filter(|v| v.source != Source::Junk) {
            let label = c.units.short(v.ex);
            let asked = v.source == Source::Asked;
            let font = egui::FontId::proportional((cell * 0.32).clamp(9.0, 15.0));
            let galley = p.layout_no_wrap(
                if asked { format!("~{label}") } else { label },
                font,
                if asked { MUTED } else { Color32::WHITE },
            );
            let at = egui::pos2(r.max.x - galley.size().x - 2.0, r.max.y - galley.size().y - 1.0);
            p.rect_filled(
                egui::Rect::from_min_size(at - egui::vec2(2.0, 0.0), galley.size() + egui::vec2(4.0, 0.0)),
                2.0,
                Color32::from_black_alpha(200),
            );
            p.galley(at, galley, Color32::WHITE);
        }
        let resp = ui.interact(r, ui.scope_id().with(("stash-item", idx)), Sense::hover());
        resp.on_hover_ui(|ui| item_tooltip(ui, it, c));
    }
    if tab.special {
        ui.weak(
            "Pestaña especial (únicos, currency, mapas…): el trade no da su cuadrícula, así que los objetos se ordenan por tipo y no están en la posición del juego.",
        );
    }
}

fn item_tooltip(ui: &mut egui::Ui, it: &StashItem, c: &StashCtx<'_>) {
    ui.set_max_width(380.0);
    if it.item.sections.is_empty() {
        ui.label(
            RichText::new(display_name(it))
                .color(rarity_color(it.item.frame))
                .strong(),
        );
        if !it.item.name.is_empty() {
            ui.label(&it.item.base);
        }
    } else {
        crate::pricecheck_panel::listed_item(ui, &it.item, 0.85);
    }
    ui.separator();
    if let Some(v) = it.value {
        ui.label(
            RichText::new(format!("≈ {}", fmt_value(v.ex, c.units)))
                .color(GOLD)
                .strong(),
        );
        ui.weak(source_label(v.source));
    } else {
        ui.weak("Sin precio");
    }
    if let Some((a, cur)) = &it.asked {
        ui.label(format!("Pides: {a} {cur}"));
    }
    if let Some(n) = it.stack {
        ui.label(format!("Montón: {n}"));
    }
}

fn list(ui: &mut egui::Ui, st: &StashState, c: &mut StashCtx<'_>, out: &mut Vec<StashCommand>) {
    let mut idx: Vec<usize> = (0..st.items.len()).collect();
    idx.sort_by(|&a, &b| {
        let v = |i: usize| st.items[i].value.map_or(0.0, |v| v.ex);
        v(b).total_cmp(&v(a))
    });
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("stash-list")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    ui.strong("Objeto");
                    ui.strong("Pestaña");
                    ui.strong("Valor");
                    ui.strong("Fuente");
                    ui.label("");
                    ui.end_row();
                    for i in idx {
                        let it = &st.items[i];
                        let r = ui.label(RichText::new(display_name(it)).color(rarity_color(it.item.frame)));
                        r.on_hover_ui(|ui| item_tooltip(ui, it, c));
                        ui.label(&it.tab);
                        if let Some(v) = it.value {
                            {
                                ui.label(fmt_value(v.ex, c.units));
                                ui.weak(match v.source {
                                    Source::Exchange => "caché",
                                    Source::Unique => "único",
                                    Source::Appraisal => "tasado",
                                    Source::Asked => "pedido",
                                    Source::Junk => "mods bajos",
                                });
                            }
                        } else {
                            ui.weak("—");
                            ui.weak("");
                        }
                        if let Some(id) = crate::stash::local_id(it) {
                            if ui.small_button("Quitar").clicked() {
                                out.push(StashCommand::RemoveLocal(id));
                            }
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
        });
}

#[allow(clippy::many_single_char_names)]
fn history(ui: &mut egui::Ui, st: &StashState, c: &StashCtx<'_>) {
    ui.strong("Más valiosos");
    let mut top: Vec<&StashItem> = st.items.iter().filter(|i| i.value.is_some()).collect();
    top.sort_by(|a, b| {
        let v = |i: &StashItem| i.value.map_or(0.0, |v| v.ex);
        v(b).total_cmp(&v(a))
    });
    for it in top.iter().take(8) {
        let v = it.value.map_or(0.0, |v| v.ex);
        let asked = it.value.is_some_and(|v| v.source == Source::Asked);
        ui.horizontal(|ui| {
            let r = ui.label(RichText::new(display_name(it)).color(rarity_color(it.item.frame)));
            r.on_hover_ui(|ui| item_tooltip(ui, it, c));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let t = fmt_value(v, c.units);
                if asked {
                    ui.weak(format!("~{t}"));
                } else {
                    ui.label(t);
                }
            });
        });
    }
    ui.add_space(8.0);
    ui.strong("Evolución");
    let points: Vec<f64> = st.history.iter().rev().map(|s| s.total_ex).collect();
    if points.len() < 2 {
        ui.weak("Con dos o más actualizaciones verás aquí la evolución del total.");
    } else {
        let w = ui.available_width();
        let h = 90.0 * c.s;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
        let (lo, hi) = points
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let span = (hi - lo).max(1e-9);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let pts: Vec<egui::Pos2> = points
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = rect.left() + 4.0 + (w - 8.0) * i as f32 / (points.len() - 1) as f32;
                let y = rect.bottom() - 4.0 - (h - 8.0) * ((v - lo) / span) as f32;
                egui::pos2(x, y)
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.5, GOLD)));
        ui.weak(format!(
            "{} actualizaciones · de {} a {}",
            points.len(),
            fmt_value(lo, c.units),
            fmt_value(hi, c.units)
        ));
    }
    ui.add_space(8.0);
    if let Some(d) = &st.diff {
        ui.strong("Desde la actualización anterior");
        let sign = if d.delta_ex >= 0.0 { "+" } else { "−" };
        ui.label(
            RichText::new(format!("{sign}{}", fmt_value(d.delta_ex.abs(), c.units))).color(
                if d.delta_ex >= 0.0 {
                    crate::pricecheck_panel::UP
                } else {
                    crate::pricecheck_panel::DOWN
                },
            ),
        );
        if !d.removed.is_empty() {
            ui.label(format!("Retirados o vendidos: {}", d.removed.len()));
            for (n, v) in d.removed.iter().take(5) {
                ui.weak(format!("  {n} · {}", fmt_value(*v, c.units)));
            }
        }
        if !d.added.is_empty() {
            ui.label(format!("Nuevos: {}", d.added.len()));
            for (n, v) in d.added.iter().take(5) {
                ui.weak(format!("  {n} · {}", fmt_value(*v, c.units)));
            }
        }
    }
}
