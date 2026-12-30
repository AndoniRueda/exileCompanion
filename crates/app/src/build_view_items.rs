//! Pestaña Build, fase 4c (spec 008): presupuesto, objetos reales del trade y plan de compras.

use eframe::egui::{self, Color32, RichText};

use crate::build::BuildState;
use crate::build_view::{BuildCommand, BuildCtx, fmt_num, slot_es, stats_line};
use crate::pricecheck_panel::{DOWN, GOLD, UP};

/// Presupuesto para pintar: global, por slot, Exalted por unidad de cada moneda y currency del alijo.
#[derive(Debug, Clone, Default)]
pub struct BudgetView {
    pub global: (f64, String),
    pub slots: std::collections::BTreeMap<String, (f64, String)>,
    /// Exalted por unidad de Chaos y de Divine.
    pub chaos_ex: Option<f64>,
    pub divine_ex: Option<f64>,
    pub compare_pc: bool,
    pub stash_ex: f64,
}

impl BudgetView {
    pub fn ex_per(&self, currency: &str) -> Option<f64> {
        match currency {
            "exalted" => Some(1.0),
            "chaos" => self.chaos_ex,
            "divine" => self.divine_ex,
            _ => None,
        }
    }

    pub fn for_slot(&self, slot: &str) -> (f64, String) {
        self.slots
            .get(slot)
            .cloned()
            .unwrap_or_else(|| self.global.clone())
    }

    /// Precio en la moneda del presupuesto del slot («1.50 div»).
    pub fn price(&self, slot: &str, ex: Option<f64>) -> String {
        let (_, cur) = self.for_slot(slot);
        match (ex, self.ex_per(&cur)) {
            (Some(e), Some(r)) => format!("{:.2} {}", e / r, cur_short(&cur)),
            (Some(e), None) => format!("{e:.1} ex"),
            _ => "¿?".to_owned(),
        }
    }
}

pub fn cur_short(c: &str) -> &'static str {
    match c {
        "exalted" => "ex",
        "chaos" => "c",
        _ => "div",
    }
}

pub fn budget_text((amount, cur): &(f64, String)) -> String {
    if *amount <= 0.0 {
        "sin límite".to_owned()
    } else {
        format!("{amount} {}", cur_short(cur))
    }
}

fn parse_cents(t: &str) -> Option<u64> {
    let v: f64 = t.trim().replace(',', ".").parse().ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (v.is_finite() && v >= 0.0).then(|| (v * 100.0).round() as u64)
}

/// Barra de presupuesto: cantidad, moneda, sin límite, tu currency y la comparación de Alt+D.
pub fn budget_bar(ui: &mut egui::Ui, st: &mut BuildState, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    let (amount, cur) = c.budget.global.clone();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Presupuesto:").strong());
        if st.budget_input.is_empty() && amount > 0.0 && !st.budget_editing {
            st.budget_input = format!("{amount}");
        }
        let r = ui.add(egui::TextEdit::singleline(&mut st.budget_input).desired_width(70.0).hint_text("sin límite"));
        st.budget_editing = r.has_focus();
        let mut pick = cur.clone();
        egui::ComboBox::from_id_salt("budget_cur").selected_text(cur_short(&cur)).width(60.0).show_ui(ui, |ui| {
            for (id, label) in [("exalted", "Exalted"), ("chaos", "Chaos"), ("divine", "Divine")] {
                ui.selectable_value(&mut pick, id.to_owned(), label);
            }
        });
        if r.lost_focus() || pick != cur {
            let cents = if st.budget_input.trim().is_empty() { Some(0) } else { parse_cents(&st.budget_input) };
            if let Some(cents) = cents {
                #[allow(clippy::cast_precision_loss)]
                let changed = (cents as f64 / 100.0 - amount).abs() > 1e-9 || pick != cur;
                if changed {
                    out.push(BuildCommand::SetBudget { slot: None, cents, currency: pick.clone() });
                }
            }
        }
        if ui.small_button("Sin límite").clicked() {
            st.budget_input.clear();
            out.push(BuildCommand::SetBudget { slot: None, cents: 0, currency: cur.clone() });
        }
        let stash = c.budget.ex_per(&cur).filter(|_| c.budget.stash_ex > 0.0).map(|r| c.budget.stash_ex / r);
        let label = stash.map_or_else(|| "Usar mi currency".to_owned(), |v| format!("Usar mi currency (≈{v:.1} {})", cur_short(&cur)));
        if ui
            .small_button(label)
            .on_hover_text("El valor de la currency de tus pestañas públicas ya leídas (pestaña Alijo)")
            .clicked()
        {
            st.budget_input.clear();
            out.push(BuildCommand::UseStashCurrency);
        }
        ui.separator();
        let mut cmp = c.budget.compare_pc;
        if ui
            .checkbox(&mut cmp, "Comparar con mi build en Alt+D")
            .on_hover_text("El price check añade qué haría el objeto en tu build (abre el motor de PoB2 si está cerrado)")
            .changed()
        {
            out.push(BuildCommand::SetComparePc(cmp));
        }
    });
}

/// Presupuesto propio del slot elegido.
pub fn slot_budget(ui: &mut egui::Ui, st: &mut BuildState, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    let Some(slot) = st.selected.clone() else { return };
    let own = c.budget.slots.contains_key(&slot);
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!(
            "Presupuesto de este slot: {}",
            budget_text(&c.budget.for_slot(&slot))
        ));
        if own {
            ui.weak("(propio)");
            if ui.small_button("Usar el global").clicked() {
                out.push(BuildCommand::ClearSlotBudget(slot.clone()));
            }
        }
        ui.add(
            egui::TextEdit::singleline(&mut st.slot_budget_input)
                .desired_width(60.0)
                .hint_text("otro"),
        );
        if ui.small_button("Fijar").clicked()
            && let Some(cents) = parse_cents(&st.slot_budget_input)
        {
            out.push(BuildCommand::SetBudget {
                slot: Some(slot.clone()),
                cents,
                currency: c.budget.global.1.clone(),
            });
            st.slot_budget_input.clear();
        }
    });
}

fn countdown(ui: &mut egui::Ui, until: f64, now: f64) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let secs = (until - now).ceil() as u64;
    ui.colored_label(
        Color32::from_rgb(230, 180, 60),
        format!("El trade pide esperar {}:{:02}", secs / 60, secs % 60),
    );
}

/// Objetos reales del trade para el slot.
pub fn real_items(ui: &mut egui::Ui, st: &BuildState, slot: &str, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    let r = st.real.get(slot);
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let busy = r.is_some_and(|r| r.busy);
        let waiting = r.and_then(|r| r.wait_until).filter(|w| *w > c.epoch);
        if ui
            .add_enabled(!busy && waiting.is_none(), egui::Button::new("Buscar objetos reales"))
            .on_hover_text(format!(
                "Una búsqueda en el trade con los mods de la mejor propuesta y tu presupuesto ({}); PoB2 calcula cada objeto en tu build",
                budget_text(&c.budget.for_slot(slot))
            ))
            .clicked()
        {
            out.push(BuildCommand::RealItems(slot.to_owned()));
        }
        if busy {
            ui.spinner();
        }
        if let Some(w) = waiting {
            countdown(ui, w, c.epoch);
        }
        if let Some(link) = r.and_then(|r| r.link.clone())
            && ui.small_button("Abrir búsqueda").clicked()
        {
            out.push(BuildCommand::OpenUrl(link));
        }
    });
    let Some(r) = r else { return };
    if let Some(e) = &r.error {
        ui.colored_label(DOWN, e);
    }
    if !r.skipped.is_empty() {
        ui.weak(format!(
            "Sin stat en el trade (no se buscan): {}",
            r.skipped.join(" · ")
        ));
    }
    if r.read.is_some() && r.candidates.iter().all(|x| x.problem.is_some()) {
        ui.weak("Ningún objeto del trade dentro del presupuesto mejora tu build: sube el presupuesto o prueba otra propuesta.");
    }
    for cand in &r.candidates {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let title = if cand.name.is_empty() {
                    cand.base.clone()
                } else {
                    format!("{}, {}", cand.name, cand.base)
                };
                ui.label(RichText::new(title).strong());
                ui.label(RichText::new(c.budget.price(slot, cand.price_ex)).color(GOLD));
                ui.weak(format!("(pide {})", cand.asked));
                if let Some(p) = &cand.problem {
                    ui.colored_label(DOWN, p);
                } else {
                    ui.label(RichText::new(format!("+{:.0} puntos", cand.score)).color(UP));
                    let (_, cur) = c.budget.for_slot(slot);
                    if let (Some(ex), Some(rate)) = (cand.price_ex, c.budget.ex_per(&cur))
                        && ex > 0.0
                    {
                        ui.weak(format!(
                            "{:.1} puntos por {}",
                            cand.score / (ex / rate),
                            cur_short(&cur)
                        ));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for row in &cand.compare {
                    let better = row.target >= row.now;
                    let unit = if row.label.starts_with("Res.") { "%" } else { "" };
                    ui.label(
                        RichText::new(format!(
                            "{} {}{unit} -> {}{unit}",
                            row.label,
                            fmt_num(row.now),
                            fmt_num(row.target)
                        ))
                        .color(if better { UP } else { DOWN }),
                    );
                }
                if let Some(w) = &cand.whisper
                    && ui
                        .small_button("Copiar mensaje")
                        .on_hover_text(
                            "Copia el mensaje de compra del vendedor para pegarlo en el chat del juego",
                        )
                        .clicked()
                {
                    out.push(BuildCommand::CopyText(w.clone()));
                }
            });
        });
    }
}

/// Plan de compras: slots marcados, progreso y resultado.
pub fn purchase_plan(ui: &mut egui::Ui, st: &BuildState, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    let Some(l) = &st.loaded else { return };
    ui.add_space(10.0);
    ui.label(RichText::new("Plan de compras").strong());
    ui.weak(format!(
        "Reparte el presupuesto ({}) entre los slots marcados para mejorar la build lo máximo posible.",
        budget_text(&c.budget.global)
    ));
    if !l
        .ratings
        .iter()
        .any(|r| l.audit.slot(&r.slot).is_some_and(ec_build::upgrades::upgradable))
    {
        ui.weak("Ningún slot se puede mejorar con mods (los únicos no se rehacen): no hay nada que comprar.");
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for r in l
            .ratings
            .iter()
            .filter(|r| l.audit.slot(&r.slot).is_some_and(ec_build::upgrades::upgradable))
        {
            let mut on = st.plan.marked.contains(&r.slot);
            if ui.checkbox(&mut on, slot_es(&r.slot)).changed() {
                out.push(BuildCommand::TogglePlanSlot(r.slot.clone()));
            }
        }
    });
    ui.horizontal(|ui| {
        if st.plan.running {
            ui.spinner();
            ui.label(format!(
                "Buscando: {} de {} slots",
                st.plan.done.len(),
                st.plan.done.len() + st.plan.pending.len()
            ));
            if let Some(w) = st.plan.wait_until.filter(|w| *w > c.epoch) {
                countdown(ui, w, c.epoch);
            }
            if ui.button("Detener").clicked() {
                out.push(BuildCommand::StopPlan);
            }
        } else if ui
            .add_enabled(st.busy.is_none(), egui::Button::new("Plan de compras"))
            .clicked()
        {
            out.push(BuildCommand::StartPlan);
        }
    });
    if !st.plan.picks.is_empty() {
        let (_, cur) = c.budget.global.clone();
        let spent = c.budget.ex_per(&cur).map_or_else(
            || format!("{:.1} ex", st.plan.spent_ex),
            |r| format!("{:.2} {}", st.plan.spent_ex / r, cur_short(&cur)),
        );
        ui.label(RichText::new(format!("Comprar {} objetos por {spent}", st.plan.picks.len())).color(GOLD));
        for (slot, cand) in &st.plan.picks {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{}: {}",
                    slot_es(slot),
                    if cand.name.is_empty() {
                        &cand.base
                    } else {
                        &cand.name
                    }
                ));
                ui.label(RichText::new(c.budget.price(slot, cand.price_ex)).color(GOLD));
                ui.label(RichText::new(format!("+{:.0}", cand.score)).color(UP));
                if let Some(w) = &cand.whisper
                    && ui.small_button("Copiar mensaje").clicked()
                {
                    out.push(BuildCommand::CopyText(w.clone()));
                }
            });
        }
        if let Some(t) = &st.plan.totals {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Con el plan:").strong());
                stats_line(ui, t, &l.audit.dps_stat);
            });
        }
    } else if !st.plan.running && !st.plan.done.is_empty() {
        ui.weak("Ningún objeto encontrado cabe en el presupuesto y mejora la build.");
    }
}
