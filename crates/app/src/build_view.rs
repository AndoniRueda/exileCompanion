//! Dibujo de la build y sus mejoras (spec 006): el mismo en la pestaña «Build» y en la ventana
//! sobre el juego (ésta, compacta: sin elegir build ni guía).

use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText};

use ec_build::guide::{Have, State};
use ec_build::rating::Grade;
use ec_build::upgrades::{self, Proposal};
use ec_build::{RESIST_CAP, Stats};

use crate::build::{BuildState, Source, View};
use crate::pricecheck_panel::{DOWN, GOLD, MUTED, UP};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildCommand {
    Rescan,
    SetPobDir(String),
    LoadFile(PathBuf),
    LoadCode,
    Reload,
    SetActive {
        items: Option<i64>,
        skills: Option<i64>,
        tree: Option<i64>,
    },
    Proposals(String),
    Cancel,
    /// Abrir en el navegador la búsqueda de la propuesta (sin ninguna petición de búsqueda).
    OpenTrade(String),
    /// Una búsqueda para tasar la propuesta.
    Appraise(String),
    SelectGuide(Option<usize>),
    // --- Fase 4b ---
    /// Cargar como guía el código de PoB pegado (y guardarlo).
    LoadGuideCode,
    ClearGuide,
    SetStage(usize),
    /// Propuestas de todos los slots, para el loadout mejorado.
    ProposalsAll,
    /// Build «Actual» elegida a mano (`None` = la del personaje importada más reciente).
    ChooseCharacter(Option<PathBuf>),
    /// Abrir PoB2 (o traerlo al frente) para importar el personaje.
    UpdateInPob,
    // --- Fase 4c ---
    /// Presupuesto global (`slot = None`) o de un slot, en centésimas (0 = sin límite).
    SetBudget {
        slot: Option<String>,
        cents: u64,
        currency: String,
    },
    ClearSlotBudget(String),
    /// Una búsqueda de objetos reales para el slot.
    RealItems(String),
    StartPlan,
    StopPlan,
    TogglePlanSlot(String),
    /// Presupuesto = valor de la currency del alijo leído.
    UseStashCurrency,
    /// Copiar al portapapeles (mensaje de compra).
    CopyText(String),
    OpenUrl(String),
    SetComparePc(bool),
    /// Skill principal de la build (`None` = automática: la de la guía o la de PoB2).
    SetMainSkill(Option<String>),
    /// Situaciones de combate de la build (opción de PoB2 → valor; 0 = sin marcar).
    SetCombat(std::collections::BTreeMap<String, u32>),
}

pub struct BuildCtx {
    pub units: crate::units::Units,
    /// Segundos desde la época (cuentas atrás del trade).
    pub epoch: f64,
    /// Ventana sobre el juego: sin elegir build ni guía.
    pub compact: bool,
    /// Presupuesto y tasas (fase 4c).
    pub budget: crate::build_view_items::BudgetView,
}

pub(crate) fn grade_color(g: Grade) -> Color32 {
    match g {
        Grade::Empty | Grade::VeryWeak => DOWN,
        Grade::Weak => Color32::from_rgb(230, 150, 80),
        Grade::Ok => Color32::from_rgb(220, 200, 90),
        Grade::Unique => Color32::from_rgb(175, 96, 37),
        Grade::Good | Grade::Excellent => UP,
    }
}

/// Nombre del slot de PoB2 en español.
pub fn slot_es(slot: &str) -> String {
    let (base, rest) = slot.split_once(' ').map_or((slot, ""), |(a, b)| (a, b));
    let named = match slot {
        "Helmet" => Some("Casco"),
        "Body Armour" => Some("Armadura"),
        "Gloves" => Some("Guantes"),
        "Boots" => Some("Botas"),
        "Amulet" => Some("Amuleto"),
        "Belt" => Some("Cinturón"),
        _ => None,
    };
    if let Some(n) = named {
        return n.to_owned();
    }
    let word = match base {
        "Weapon" => "Arma",
        "Ring" => "Anillo",
        "Flask" => "Frasco",
        "Charm" => "Charm",
        _ => return slot.to_owned(),
    };
    format!("{word} {}", rest.replace("Swap", "(cambio)"))
}

pub(crate) fn fmt_num(v: f64) -> String {
    let n = v.round();
    if n.abs() >= 10_000.0 {
        format!("{:.1}k", n / 1000.0)
    } else {
        format!("{n:.0}")
    }
}

pub(crate) fn stats_line(ui: &mut egui::Ui, s: &Stats, dps_stat: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("DPS {}", fmt_num(s.get(dps_stat)))).strong());
        ui.separator();
        ui.label(format!("Vida {}", fmt_num(s.get("Life"))));
        if s.get("EnergyShield") > 0.0 {
            ui.label(format!("ES {}", fmt_num(s.get("EnergyShield"))));
        }
        ui.label(format!("EHP {}", fmt_num(s.get("TotalEHP"))));
        ui.separator();
        for (k, n) in [
            ("FireResist", "Fuego"),
            ("ColdResist", "Frío"),
            ("LightningResist", "Rayo"),
            ("ChaosResist", "Caos"),
        ] {
            if s.ignores(k) {
                ui.label(RichText::new(format!("{n} —")).color(MUTED))
                    .on_hover_text("PoB2 dice que no te afecta");
                continue;
            }
            let v = s.get(k);
            let c = if v >= RESIST_CAP {
                UP
            } else if k == "ChaosResist" {
                MUTED
            } else {
                DOWN
            };
            ui.label(RichText::new(format!("{n} {v:.0}%")).color(c));
        }
    });
}

pub fn ui(ui: &mut egui::Ui, st: &mut BuildState, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    if !c.compact {
        source_bar(ui, st, out);
    }
    if let Some(b) = &st.busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(b);
            if ui.button("Cancelar").clicked() {
                out.push(BuildCommand::Cancel);
            }
        });
    }
    if let Some(e) = &st.error {
        ui.colored_label(DOWN, e);
    }
    for w in st.loadout.iter().flat_map(|l| &l.warnings) {
        ui.colored_label(Color32::from_rgb(230, 180, 60), w);
    }
    let Some(l) = &st.loaded else {
        if st.install.is_some() && st.busy.is_none() {
            ui.add_space(8.0);
            ui.weak(if c.compact {
                "Carga una build en la pestaña Build de la ventana principal."
            } else {
                "Elige una build guardada en PoB2 o pega un código de PoB."
            });
        }
        return;
    };
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let ch = &l.character;
        ui.heading(format!(
            "{} {} · nivel {}",
            ch.ascendancy.as_deref().unwrap_or(&ch.class),
            if ch.ascendancy.is_some() {
                format!("({})", ch.class)
            } else {
                String::new()
            },
            ch.level
        ));
        if c.compact {
            if let Some(m) = &ch.main_skill {
                ui.label(RichText::new(m).color(GOLD));
            }
        } else {
            main_skill_picker(ui, st, out);
        }
    });
    if !c.compact {
        combat_panel(ui, st, out);
    }
    totals(ui, st);
    if !c.compact {
        crate::build_view_items::budget_bar(ui, st, c, out);
        set_pickers(ui, st, out);
    }
    ui.separator();
    ui.horizontal(|ui| {
        for (v, label) in [
            (View::Equipo, "Equipo"),
            (View::Pasivas, "Pasivas"),
            (View::Gemas, "Gemas"),
        ] {
            ui.selectable_value(&mut st.view, v, RichText::new(label).strong());
        }
        ui.separator();
        if ui
            .add_enabled(st.busy.is_none(), egui::Button::new("Calcular todo"))
            .on_hover_text("Propuestas de mejora de todos los slots, para que Mejorado las tenga en cuenta")
            .clicked()
        {
            out.push(BuildCommand::ProposalsAll);
        }
    });
    free_art(st);
    match st.view {
        View::Equipo => equipment_view(ui, st, c, out),
        View::Pasivas => passives(ui, st),
        View::Gemas => {
            egui::ScrollArea::vertical()
                .id_salt("gems")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !crate::build_view_gems::ui(ui, st) {
                        gem_changes(ui, st);
                        gems(ui, st);
                    }
                });
        }
    }
}

/// Skill con la que juegas: su DPS es el que valoran las mejoras. Por defecto, la de la guía (o la de
/// PoB2); elegir otra se recuerda para esta build.
fn main_skill_picker(ui: &mut egui::Ui, st: &BuildState, out: &mut Vec<BuildCommand>) {
    let Some(l) = &st.loaded else { return };
    let current = l.character.main_skill.clone().unwrap_or_default();
    let origin = if st.main_chosen.is_some() {
        "elegida"
    } else if st
        .guide_main
        .as_deref()
        .is_some_and(|g| g.eq_ignore_ascii_case(&current))
    {
        "de la guía"
    } else {
        "de PoB2"
    };
    ui.label(RichText::new("Skill principal:").color(MUTED));
    egui::ComboBox::from_id_salt("main_skill")
        .selected_text(RichText::new(&current).color(GOLD))
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(st.main_chosen.is_none(), "Automática (guía o PoB2)")
                .clicked()
                && st.main_chosen.is_some()
            {
                out.push(BuildCommand::SetMainSkill(None));
            }
            for o in st.main_options() {
                let sel = st.main_chosen.as_deref() == Some(o.as_str());
                if ui.selectable_label(sel, &o).clicked() && !sel {
                    out.push(BuildCommand::SetMainSkill(Some(o)));
                }
            }
        })
        .response
        .on_hover_text(
            "El DPS que calcula PoB2 es el de esta skill, y con él se valoran objetos, pasivas y gemas.              Elige la que usas de verdad: se recuerda para esta build.",
        );
    ui.label(RichText::new(format!("({origin})")).small().color(MUTED));
}

/// Situaciones de combate de PoB2 que tu build usa (moverte, Rage, matar recientemente…): sin marcar,
/// PoB2 no cuenta las pasivas que dependen de ellas. Se guardan por build y se aplican al recargar.
fn combat_panel(ui: &mut egui::Ui, st: &mut BuildState, out: &mut Vec<BuildCommand>) {
    let Some(l) = &st.loaded else { return };
    if l.combat.is_empty() {
        return;
    }
    // Lo que PoB2 tiene aplicado ahora (los valores llegan con la build).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // contadores pequeños y positivos
    let applied: std::collections::BTreeMap<String, u32> = l
        .combat
        .iter()
        .map(|o| (o.var.clone(), o.value.max(0.0) as u32))
        .collect();
    let options = l.combat.clone();
    let marked = applied.values().filter(|v| **v != 0).count();
    let busy = st.busy.is_some();
    let edit = st.combat_edit.get_or_insert_with(|| applied.clone());
    egui::CollapsingHeader::new(
        RichText::new(format!("Situación de combate ({marked} de {} marcadas)", options.len())).strong(),
    )
    .id_salt("combat")
    .show(ui, |ui| {
        ui.label(
            RichText::new(
                "PoB2 solo cuenta las pasivas condicionales («while moving», Rage, «Killed Recently»…) si                  marcas la situación. Marca lo que se cumple mientras juegas tu skill principal.",
            )
            .small()
            .color(MUTED),
        );
        ui.horizontal_wrapped(|ui| {
            for o in &options {
                let v = edit.entry(o.var.clone()).or_insert(0);
                if o.check {
                    let mut on = *v != 0;
                    if ui.checkbox(&mut on, &o.label).changed() {
                        *v = u32::from(on);
                    }
                } else {
                    ui.label(&o.label);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let max = o.max.map_or(100, |m| m.max(1.0) as u32);
                    ui.add(egui::DragValue::new(v).range(0..=max));
                }
                ui.add_space(8.0);
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button("Lo habitual en combate")
                .on_hover_text("Moverse, Rage al máximo, haber matado y golpeado recientemente y hacer leech")
                .clicked()
            {
                for o in &options {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let n = match o.var.as_str() {
                        "conditionMoving" | "conditionKilledRecently" | "conditionLeeching"
                        | "conditionHitRecently" => 1,
                        "multiplierRage" => o.max.map_or(30, |m| m.max(0.0) as u32),
                        "multiplierKilledRecently" => 5,
                        _ => continue,
                    };
                    edit.insert(o.var.clone(), n);
                }
            }
            if ui.button("Desmarcar todo").clicked() {
                for v in edit.values_mut() {
                    *v = 0;
                }
            }
            let changed = *edit != applied;
            if ui
                .add_enabled(changed && !busy, egui::Button::new("Aplicar y recalcular"))
                .clicked()
            {
                out.push(BuildCommand::SetCombat(edit.clone()));
            }
        });
    });
}

/// Totales de Actual y Mejorado.
fn totals(ui: &mut egui::Ui, st: &BuildState) {
    let Some(l) = &st.loaded else { return };
    let dps = l.audit.dps_stat.as_str();
    egui::Grid::new("totals")
        .num_columns(2)
        .spacing([12.0, 2.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Actual").strong());
            stats_line(ui, &l.stats, dps);
            ui.end_row();
            ui.label(RichText::new("Mejorado").strong().color(GOLD));
            match st.loadout.as_ref().and_then(|x| x.totals.as_ref()) {
                Some(t) => stats_line(ui, t, dps),
                None => {
                    ui.weak(if st.busy.is_some() { "calculando…" } else { "—" });
                }
            }
            ui.end_row();
        });
}

/// Tres columnas: equipo actual, detalle del slot elegido (y plan de compras) y equipo mejorado.
fn equipment_view(ui: &mut egui::Ui, st: &mut BuildState, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    ui.columns(3, |cols| {
        egui::ScrollArea::vertical()
            .id_salt("actual")
            .auto_shrink([false, true])
            .show(&mut cols[0], |ui| {
                crate::build_view_equip::ui(ui, st, crate::build_view_equip::Side::Actual);
            });
        egui::ScrollArea::vertical()
            .id_salt("detail")
            .auto_shrink([false, true])
            .show(&mut cols[1], |ui| {
                // Las columnas de egui son «justificadas»: el texto de varias líneas estiraba los espacios.
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    crate::build_view_items::slot_budget(ui, st, c, out);
                    detail(ui, st, c, out);
                    crate::build_view_items::purchase_plan(ui, st, c, out);
                });
            });
        egui::ScrollArea::vertical()
            .id_salt("mejorado")
            .auto_shrink([false, true])
            .show(&mut cols[2], |ui| {
                crate::build_view_equip::ui(ui, st, crate::build_view_equip::Side::Mejorado);
            });
    });
}

/// Las imágenes de una subvista se sueltan al dejarla (spec 009 FR-011).
fn free_art(st: &mut BuildState) {
    if st.view != View::Pasivas {
        st.tree_art = None;
    }
    if st.view != View::Gemas {
        st.gem_art = None;
    }
}

/// Imágenes de PoB2 del árbol: se piden al abrir Pasivas (spec 009 FR-011) y llegan de un hilo.
fn tree_art(
    ui: &egui::Ui,
    art: &mut Option<crate::pob_art::TreeArt>,
    install: Option<&ec_build::pob::Pob2Install>,
    t: &ec_build::tree::TreeData,
    asc: Option<&str>,
) {
    // La clave incluye la ascendencia: su fondo es lo único que cambia de un personaje a otro.
    let key = format!("{}|{}", t.version, asc.unwrap_or(""));
    if art.as_ref().and_then(|a| a.version.as_deref()) != Some(key.as_str())
        && let Some(i) = install
    {
        let mut icons: Vec<String> = t.nodes.values().filter_map(|n| n.icon.clone()).collect();
        // Solo el fondo de tu ascendencia (son grandes): se dibuja en el centro del árbol.
        icons.extend(
            asc.and_then(|a| t.ascendancy_art.get(a))
                .map(|(img, _)| img.clone()),
        );
        let mut a = crate::pob_art::TreeArt::start(&i.dir, &t.version, icons, ui.ctx().clone());
        a.version = Some(key);
        *art = Some(a);
    }
    if let Some(a) = art.as_mut() {
        a.poll(ui.ctx());
    }
}

// Árbol a un lado y lista de cambios al otro, en un mismo reparto de espacio.
#[allow(clippy::too_many_lines)]
fn passives(ui: &mut egui::Ui, st: &mut BuildState) {
    if st.art.is_none()
        && let Some(i) = &st.install
    {
        st.art = Some(crate::pob_art::PobArt::load(ui.ctx(), &i.dir));
    }
    let Some(lo) = &st.loadout else {
        ui.weak("Calculando…");
        return;
    };
    let own: std::collections::BTreeSet<u32> = lo.own_tree.nodes.iter().map(|n| n.0).collect();
    let plan = lo.tree_plan.as_ref().filter(|p| p.comparable);
    let tree = lo.tree.clone();
    let asc = lo.own_tree.ascendancy.clone();
    let list_w = 330.0_f32.min(ui.available_width() * 0.35);
    ui.horizontal_top(|ui| {
        let w = ui.available_width() - list_w - 10.0;
        let h = ui.available_height().max(400.0);
        ui.allocate_ui_with_layout(egui::vec2(w, h), egui::Layout::top_down(egui::Align::Min), |ui| {
            match &tree {
                Some(t) => {
                    tree_art(ui, &mut st.tree_art, st.install.as_ref(), t, asc.as_deref());
                    st.hover_node = crate::tree_view::show(
                        ui,
                        t,
                        &own,
                        plan,
                        asc.as_deref(),
                        &mut st.tree_cam,
                        crate::tree_view::Images {
                            icons: st.tree_art.as_ref(),
                            pob: st.art.as_ref(),
                        },
                    );
                }
                None => {
                    ui.weak("No hay datos del árbol de esta versión en PoB2.");
                }
            }
        });
        ui.allocate_ui_with_layout(
            egui::vec2(list_w, h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(list_w);
                egui::ScrollArea::vertical().id_salt("tree_list").show(ui, |ui| {
                    let Some(p) = plan else {
                        ui.weak(if st.guide_dump.is_some() {
                            "La guía no es comparable con tu árbol."
                        } else {
                            "Carga una guía para ver qué cambiar."
                        });
                        return;
                    };
                    ui.label(format!(
                        "Puntos a tu nivel: {} · tienes {} nodos",
                        p.points_available,
                        own.len()
                    ));
                    ui.label(
                        RichText::new(format!("Respec: {} puntos", p.respec_points))
                            .color(crate::tree_view::REMOVE),
                    );
                    let name = |id: u32| {
                        tree.as_ref()
                            .and_then(|t| t.nodes.get(&id))
                            .map_or_else(|| id.to_string(), |n| n.name.clone())
                    };
                    let row = |ui: &mut egui::Ui, c: &ec_build::loadout::NodeChange, col: Color32| {
                        let g = if c.calculated {
                            format!("{:+.1}", c.gain)
                        } else {
                            "—".to_owned()
                        };
                        ui.label(
                            RichText::new(format!("{g:>6}  {}", name(c.id)))
                                .color(col)
                                .monospace(),
                        );
                    };
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Añadir ({})", p.add.len()))
                            .strong()
                            .color(crate::tree_view::ADD),
                    );
                    for c in &p.add {
                        row(ui, c, crate::tree_view::ADD);
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Quitar ({})", p.remove.len()))
                            .strong()
                            .color(crate::tree_view::REMOVE),
                    );
                    for c in &p.remove {
                        row(ui, c, crate::tree_view::REMOVE);
                    }
                    if !p.pending.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Pendientes, con más nivel ({})", p.pending.len()))
                                .strong()
                                .color(crate::tree_view::PENDING),
                        );
                        for c in &p.pending {
                            row(ui, c, crate::tree_view::PENDING);
                        }
                    }
                });
            },
        );
    });
}

fn gem_changes(ui: &mut egui::Ui, st: &BuildState) {
    if st.guide_dump.is_none() {
        ui.weak("Carga una guía para comparar tus gemas con las suyas.");
    }
}

// Barra de fuentes en un solo sitio: PoB2, build actual, código y guías (de PoB2 y .build).
#[allow(clippy::too_many_lines)]
fn source_bar(ui: &mut egui::Ui, st: &mut BuildState, out: &mut Vec<BuildCommand>) {
    match &st.install {
        None => {
            ui.label(RichText::new("No se encuentra Path of Building 2.").strong());
            ui.label(
                "Las mejoras se calculan con el motor de tu PoB2 (gratuito, de la comunidad). Instálalo desde \
                 github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2 o indica su carpeta:",
            );
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut st.dir_input)
                        .desired_width(420.0)
                        .hint_text("C:\\…\\Path of Building Community (PoE2)"),
                );
                if ui.button("Usar esta carpeta").clicked() {
                    out.push(BuildCommand::SetPobDir(st.dir_input.trim().to_owned()));
                }
                if ui.button("Buscar otra vez").clicked() {
                    out.push(BuildCommand::Rescan);
                }
            });
            return;
        }
        Some(i) => {
            ui.horizontal(|ui| {
                ui.weak(format!(
                    "Path of Building 2 {}",
                    i.version.as_deref().unwrap_or("")
                ));
                if ui.small_button("Buscar builds otra vez").clicked() {
                    out.push(BuildCommand::Rescan);
                }
            });
        }
    }
    ui.horizontal_wrapped(|ui| {
        let current = match &st.source {
            Some(Source::File { path, .. }) => st
                .builds
                .iter()
                .find(|b| &b.path == path)
                .map_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), |b| b.name.clone()),
            Some(Source::Code) => "(código pegado)".to_owned(),
            None => "Elige una build…".to_owned(),
        };
        ui.label("Actual:");
        let current = match &st.character {
            Some(ch) if matches!(&st.source, Some(Source::File { path, .. }) if *path == ch.file.path) => format!("{current} (tu personaje)"),
            _ => current,
        };
        egui::ComboBox::from_id_salt("builds").selected_text(current).width(320.0).show_ui(ui, |ui| {
            if ui.selectable_label(false, "Automático: tu personaje importado más reciente").clicked() {
                out.push(BuildCommand::ChooseCharacter(None));
            }
            if st.builds.is_empty() {
                ui.weak("No hay builds guardadas en PoB2");
            }
            for b in &st.builds {
                if ui.selectable_label(false, &b.name).clicked() {
                    out.push(BuildCommand::ChooseCharacter(Some(b.path.clone())));
                }
            }
        });
        if ui
            .button("Actualizar en PoB2")
            .on_hover_text("Abre PoB2 para importar tu personaje: allí pulsas Importar y guardas; aquí se actualiza solo")
            .clicked()
        {
            out.push(BuildCommand::UpdateInPob);
        }
        ui.label("o código:");
        let r = ui.add(egui::TextEdit::singleline(&mut st.code_input).desired_width(260.0).hint_text("Ctrl+V: código de PoB de tu build"));
        // Ctrl+V en el campo: se carga al pegar (los códigos son muy largos para revisarlos a mano).
        if r.changed() && st.code_input.trim().len() > 200 {
            out.push(BuildCommand::LoadCode);
        }
    });
    if let Some(n) = &st.pob_note {
        ui.colored_label(Color32::from_rgb(120, 170, 255), n);
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Guía:");
        if let Some(d) = &st.guide_dump {
            let titles: Vec<String> = d.stages().iter().map(|x| clean_title(&x.title)).collect();
            if !titles.is_empty() {
                let cur = st.guide_stage.unwrap_or(0).min(titles.len() - 1);
                let mut pick = cur;
                egui::ComboBox::from_id_salt("pob_stage").selected_text(titles[cur].clone()).width(260.0).show_ui(ui, |ui| {
                    for (i, t) in titles.iter().enumerate() {
                        ui.selectable_value(&mut pick, i, t);
                    }
                });
                if pick != cur {
                    out.push(BuildCommand::SetStage(pick));
                }
            }
            if ui.small_button("Quitar guía").clicked() {
                out.push(BuildCommand::ClearGuide);
            }
        } else if st.guide_xml.is_some() {
            ui.weak("leyendo…");
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut st.guide_input)
                .desired_width(260.0)
                .hint_text("Ctrl+V: código de PoB de la guía (Mobalytics…)"),
        );
        if r.changed() && st.guide_input.trim().len() > 200 {
            out.push(BuildCommand::LoadGuideCode);
        }
        ui.separator();
        ui.label("o .build:");
        let guide = st.guide.and_then(|g| st.guides.get(g)).map_or("Sin guía .build".to_owned(), |g| clean_title(&g.name));
        egui::ComboBox::from_id_salt("guide").selected_text(guide).width(240.0).show_ui(ui, |ui| {
            if ui.selectable_label(st.guide.is_none(), "Sin guía .build").clicked() {
                out.push(BuildCommand::SelectGuide(None));
            }
            for (i, g) in st.guides.iter().enumerate() {
                let label = match &g.author {
                    Some(a) => format!("{} · {a}", clean_title(&g.name)),
                    None => clean_title(&g.name),
                };
                if ui.selectable_label(st.guide == Some(i), label).clicked() {
                    out.push(BuildCommand::SelectGuide(Some(i)));
                }
            }
        })
        .response
        .on_hover_text("Guías .build de Documentos\\My Games\\Path of Exile 2\\BuildPlanner (las que exportan Mobalytics o poe.ninja)");
    });
}

/// Quita emojis (⚡, ✨…) de los nombres de las guías: la fuente de la app no los tiene.
pub fn clean_title(s: &str) -> String {
    let t: String = s
        .chars()
        .filter(|c| !matches!(u32::from(*c), 0x2600..=0x27BF | 0x1F000..=0x1FAFF | 0xFE0F | 0x200D | 0xFFFD))
        .collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn set_pickers(ui: &mut egui::Ui, st: &BuildState, out: &mut Vec<BuildCommand>) {
    let Some(l) = &st.loaded else { return };
    let ch = &l.character;
    if ch.item_sets.len() <= 1 && ch.skill_sets.len() <= 1 && ch.tree_specs.len() <= 1 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (label, sets, which) in [
            ("Equipo", &ch.item_sets, 0),
            ("Habilidades", &ch.skill_sets, 1),
            ("Árbol", &ch.tree_specs, 2),
        ] {
            if sets.len() <= 1 {
                continue;
            }
            ui.label(label);
            let current = sets.iter().find(|s| s.active).map_or("—", |s| s.title.as_str());
            egui::ComboBox::from_id_salt(label)
                .selected_text(current)
                .width(180.0)
                .show_ui(ui, |ui| {
                    for s in sets {
                        if ui.selectable_label(s.active, &s.title).clicked() && !s.active {
                            let id = Some(s.id);
                            out.push(match which {
                                0 => BuildCommand::SetActive {
                                    items: id,
                                    skills: None,
                                    tree: None,
                                },
                                1 => BuildCommand::SetActive {
                                    items: None,
                                    skills: id,
                                    tree: None,
                                },
                                _ => BuildCommand::SetActive {
                                    items: None,
                                    skills: None,
                                    tree: id,
                                },
                            });
                        }
                    }
                });
        }
    });
}

fn gems(ui: &mut egui::Ui, st: &BuildState) {
    let Some(l) = &st.loaded else { return };
    ui.add_space(10.0);
    ui.label(RichText::new("Gemas").strong());
    let stage = st
        .guide
        .and_then(|g| st.guides.get(g))
        .and_then(|g| g.stages.get(st.stage.min(g.stages.len().saturating_sub(1))));
    for g in l.gems.iter().filter(|g| g.enabled) {
        let issues = ec_build::rating::gem_issues(g);
        let head = if g.main {
            format!("{} (principal)", g.label)
        } else {
            g.label.clone()
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(head).color(if g.main { GOLD } else { Color32::LIGHT_GRAY }));
            let supports: Vec<&str> = g
                .gems
                .iter()
                .filter(|x| x.support)
                .map(|x| x.name.as_str())
                .collect();
            if !supports.is_empty() {
                ui.weak(supports.join(", "));
            }
        });
        for i in issues {
            ui.label(RichText::new(format!("   · {i}")).color(Color32::from_rgb(230, 180, 60)));
        }
    }
    if let Some(stage) = stage {
        let level = u32::from(l.character.level);
        let dev = ec_build::guide::skill_deviations(stage, &l.gems, level);
        if !dev.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Gemas de la guía ({})", stage.name)).strong());
        }
        for d in dev {
            ui.horizontal_wrapped(|ui| {
                let (mark, col) = if d.have { ("tienes", UP) } else { ("falta", DOWN) };
                ui.label(RichText::new(format!("{}: {mark}", d.name)).color(col));
                if let Some(lv) = d.from_level {
                    ui.weak(format!("desde nivel {lv}"));
                }
                for (s, h) in &d.supports {
                    let (t, c) = match h {
                        Have::Yes => (format!("{s}: sí"), UP),
                        Have::Partly => (format!("{s}: otra versión"), Color32::from_rgb(220, 200, 90)),
                        _ => (format!("{s}: falta"), DOWN),
                    };
                    ui.label(RichText::new(t).color(c).small());
                }
            });
        }
    }
}

fn detail(ui: &mut egui::Ui, st: &BuildState, c: &BuildCtx, out: &mut Vec<BuildCommand>) {
    let (Some(l), Some(slot)) = (&st.loaded, st.selected.as_deref()) else {
        ui.weak("Elige un slot para ver su valoración y sus mejoras.");
        return;
    };
    let Some(r) = l.ratings.iter().find(|r| r.slot == slot) else {
        return;
    };
    ui.label(RichText::new(slot_es(slot)).heading().color(GOLD));
    if !r.name.is_empty() {
        ui.label(RichText::new(&r.name).strong());
    }
    ui.label(
        RichText::new(format!(
            "Valoración: {} ({})",
            r.grade.label_es(),
            r.grade.group_es()
        ))
        .color(grade_color(r.grade)),
    );
    for reason in &r.reasons {
        ui.label(format!("· {reason}"));
    }
    if let Some(imp) = &r.impact
        && !imp.is_empty()
    {
        ui.weak(format!(
            "Sin este item: {}",
            imp.iter()
                .map(|i| format!("{} {}", i.label, i.text))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !r.mods.is_empty() {
        ui.add_space(4.0);
        for m in &r.mods {
            let tier = m.tier.map_or("¿?".to_owned(), |t| format!("T{t}"));
            let col = if m.used { Color32::LIGHT_GRAY } else { MUTED };
            ui.label(
                RichText::new(format!("{tier:>4}  {}", m.lines.join(" / ")))
                    .color(col)
                    .monospace(),
            );
        }
    }
    if let Some(stage) = st
        .guide
        .and_then(|g| st.guides.get(g))
        .and_then(|g| g.stages.get(st.stage.min(g.stages.len().saturating_sub(1))))
    {
        guide_slot(ui, stage, l, slot);
    }
    ui.separator();
    let Some(entry) = l.audit.slot(slot) else {
        ui.weak("Slot vacío: cualquier item con los mods que te faltan es una mejora.");
        return;
    };
    if !upgrades::upgradable(entry) {
        ui.weak(if entry.is_flask_or_charm() {
            "Frascos y charms: PoB2 no los cuenta siempre activos, así que no se calculan mejoras."
        } else {
            "Único: no se proponen mods sueltos para sustituirlo."
        });
        return;
    }
    match st.proposals.get(slot) {
        None => {
            if ui
                .add_enabled(st.busy.is_none(), egui::Button::new("Calcular mejoras"))
                .clicked()
            {
                out.push(BuildCommand::Proposals(slot.to_owned()));
            }
        }
        Some(None) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Calculando con PoB2…");
            });
        }
        Some(Some(list)) if list.is_empty() => {
            ui.weak("PoB2 no encuentra ninguna mejora clara para este slot.");
        }
        Some(Some(list)) => {
            for p in list {
                proposal(ui, st, p, c, &l.audit.dps_stat, out);
            }
            crate::build_view_items::real_items(ui, st, slot, c, out);
        }
    }
}

fn guide_slot(ui: &mut egui::Ui, stage: &ec_build::guide::GuideStage, l: &crate::build::Loaded, slot: &str) {
    let level = u32::from(l.character.level);
    let devs = ec_build::guide::slot_deviations(stage, &l.audit.slots, level);
    let Some(d) = devs
        .iter()
        .find(|d| d.slot == slot || slot == format!("{} Swap", d.slot))
    else {
        return;
    };
    ui.add_space(6.0);
    let (t, col) = match d.state {
        State::Same => ("Como en la guía", UP),
        State::Different => ("Distinto de la guía", Color32::from_rgb(230, 180, 60)),
        State::Missing => ("Falta (la guía pone un item)", DOWN),
    };
    ui.label(RichText::new(format!("Guía: {t}")).strong().color(col));
    if !d.unique.is_empty() {
        ui.label(format!("La guía usa el único {}", d.unique));
    } else if !d.base.is_empty() {
        ui.weak(format!("Base: {}", d.base));
    }
    if let Some(lv) = d.from_level {
        ui.weak(format!("Desde nivel {lv}"));
    }
    for w in &d.wants {
        let (mark, c) = match w.have {
            Have::Yes => ("sí", UP),
            Have::Partly => ("en parte", Color32::from_rgb(220, 200, 90)),
            Have::No => ("no", DOWN),
            Have::Unknown => ("consejo", MUTED),
        };
        ui.label(RichText::new(format!("{} · {mark}", w.text)).color(c));
    }
    for n in &d.notes {
        ui.weak(format!("Nota: {n}"));
    }
}

fn proposal(
    ui: &mut egui::Ui,
    st: &BuildState,
    p: &Proposal,
    c: &BuildCtx,
    dps_stat: &str,
    out: &mut Vec<BuildCommand>,
) {
    let _ = dps_stat;
    let id = BuildState::proposal_id(p);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(p.kind.label_es()).strong().color(GOLD));
            ui.weak(format!("+{:.0} puntos · nivel {}", p.score, p.required_level));
            if let Some(n) = p.wait_until {
                ui.label(
                    RichText::new(format!("Espera al nivel {n}")).color(Color32::from_rgb(230, 180, 60)),
                );
            }
        });
        for m in &p.mods {
            ui.label(format!(
                "{} {}",
                if m.prefix { "P" } else { "S" },
                m.lines.join(" / ")
            ));
        }
        ui.horizontal_wrapped(|ui| {
            for row in &p.compare {
                let better = if row.label.starts_with("Res.") {
                    row.target.min(RESIST_CAP) >= row.now.min(RESIST_CAP)
                } else {
                    row.target >= row.now
                };
                let unit = if row.label.starts_with("Res.") || row.label.ends_with('%') {
                    "%"
                } else {
                    ""
                };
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
        });
        let t = st.trade.get(&id);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Buscar en trade")
                .on_hover_text("Abre la búsqueda en el navegador (la app no busca nada)")
                .clicked()
            {
                out.push(BuildCommand::OpenTrade(id.clone()));
            }
            let waiting = t.and_then(|t| t.wait_until).filter(|w| *w > c.epoch);
            let busy = t.is_some_and(|t| t.busy);
            if ui
                .add_enabled(!busy && waiting.is_none(), egui::Button::new("Tasar"))
                .on_hover_text("Una búsqueda en el trade para estimar el precio")
                .clicked()
            {
                out.push(BuildCommand::Appraise(id.clone()));
            }
            if busy {
                ui.spinner();
            }
            if let Some(w) = waiting {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let secs = (w - c.epoch).ceil() as u64;
                ui.colored_label(
                    Color32::from_rgb(230, 180, 60),
                    format!("El trade pide esperar {}:{:02}", secs / 60, secs % 60),
                );
            }
            match t.and_then(|t| t.price.as_ref()) {
                Some((Some(e), total)) => {
                    ui.label(
                        RichText::new(format!("unos {} · {total} anuncios", c.units.text(e.value_ex)))
                            .color(GOLD),
                    );
                }
                Some((None, total)) => {
                    ui.weak(format!("Sin precio comparable ({total} anuncios)"));
                }
                None => {}
            }
            if let Some(e) = t.and_then(|t| t.error.as_ref()) {
                ui.colored_label(DOWN, e);
            }
        });
        if let Some(t) = t
            && !t.skipped.is_empty()
        {
            ui.weak(format!(
                "Sin stat en el trade (no se buscan): {}",
                t.skipped.join(" · ")
            ));
        }
    });
}
