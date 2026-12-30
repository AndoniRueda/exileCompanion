//! Fase 4c (spec 008): presupuesto, objetos reales del trade, plan de compras y la comparación del
//! price check con la build. Métodos de `App` (en `main.rs`) separados aquí por tamaño.

use ec_build::budget::{self, Budget, Choice};

use crate::build_view::BuildCommand;
use crate::pricecheck::{Reply, TradeRequest};
use crate::{App, build};

impl App {
    /// Presupuesto del slot (el suyo o el global).
    pub(crate) fn budget_for(&self, slot: Option<&str>) -> Budget {
        let b = slot
            .and_then(|s| self.config.build.budget_slot.get(s))
            .unwrap_or(&self.config.build.budget);
        Budget::from_config(b.amount, &b.currency)
    }

    /// La búsqueda de una propuesta con el precio máximo del presupuesto.
    pub(crate) fn with_budget(
        &self,
        mut spec: ec_build::trade_spec::TradeSpec,
        slot: &str,
    ) -> ec_build::trade_spec::TradeSpec {
        let b = self.budget_for(Some(slot));
        spec.max_price = b.amount.map(|a| (a, b.currency.id().to_owned()));
        spec
    }

    /// Exalted por unidad de una moneda (tasas de la caché).
    pub(crate) fn ex_per(&mut self, currency: budget::Currency) -> Option<f64> {
        match currency {
            budget::Currency::Exalted => Some(1.0),
            c => self.currency_rates().get(c.id()).copied().filter(|v| *v > 0.0),
        }
    }

    fn send_real_items(&mut self, slot: &str, plan: bool) -> bool {
        let Some(p) = self
            .build
            .proposals
            .get(slot)
            .and_then(|v| v.as_ref())
            .and_then(|v| v.first())
        else {
            return false;
        };
        let spec = Box::new(self.with_budget(p.trade.clone(), slot));
        let Some(league) = self.config.league.clone() else {
            self.build.error = Some("Aún no hay liga: abre el juego o elige la liga en Ajustes.".to_owned());
            return false;
        };
        let rates = self.currency_rates();
        let r = self.build.real.entry(slot.to_owned()).or_default();
        r.busy = true;
        r.error = None;
        if let Some(w) = &self.pricecheck {
            w.trade(TradeRequest::RealItems {
                seq: self.build.seq_trade(),
                league,
                slot: slot.to_owned(),
                spec,
                rates,
                plan,
            });
        }
        true
    }

    /// Respuesta del trade con los anuncios de un slot: a la build para calcularlos.
    pub(crate) fn on_real_items(&mut self, r: Reply) {
        let Reply::RealItems {
            seq,
            slot,
            plan,
            result,
            skipped,
        } = r
        else {
            return;
        };
        if seq != self.build.seq_trade() {
            return;
        }
        match result {
            Ok(res) => {
                {
                    let st = self.build.real.entry(slot.clone()).or_default();
                    st.skipped = skipped;
                    st.wait_until = None;
                }
                if let Some(w) = &self.build_worker {
                    w.send(build::Job::Evaluate {
                        seq: self.build.seq,
                        slot,
                        plan,
                        listings: res.listings,
                        link: Some(res.link),
                    });
                }
            }
            Err(ec_trade::TradeError::Wait(w)) => {
                #[allow(clippy::cast_precision_loss)]
                let until = Self::rates_clock() + w as f64;
                let st = self.build.real.entry(slot).or_default();
                st.busy = false;
                st.wait_until = Some(until);
            }
            Err(e) => {
                let st = self.build.real.entry(slot.clone()).or_default();
                st.busy = false;
                st.error = Some(e.to_string());
                if plan {
                    self.build.plan.pending.retain(|x| *x != slot);
                    self.build.plan.done.push(slot);
                    if self.build.plan.pending.is_empty() {
                        self.build.plan.running = false;
                        self.plan_ready();
                    }
                }
            }
        }
    }

    /// Plan de compras: si faltan propuestas, se calculan primero; luego, un slot por trabajo en la cola.
    pub(crate) fn continue_plan(&mut self) {
        let marked: Vec<String> = self.build.plan.marked.iter().cloned().collect();
        let missing = marked
            .iter()
            .any(|s| !matches!(self.build.proposals.get(s), Some(Some(_))));
        // Faltan propuestas: se calculan una vez y el plan sigue al llegar (`FollowUp::Loadouts`).
        if missing && !self.build.plan.proposals_asked && self.build.busy.is_none() {
            self.build.plan.proposals_asked = true;
            self.run_build_loadouts(BuildCommand::ProposalsAll);
            return;
        }
        let mut pending = Vec::new();
        for s in marked {
            if self.send_real_items(&s, true) {
                pending.push(s);
            }
        }
        self.build.plan.pending = pending;
        if self.build.plan.pending.is_empty() {
            self.build.plan.running = false;
            self.build.error =
                Some("Ningún slot marcado tiene una propuesta de mejora: no hay nada que buscar.".to_owned());
        }
    }

    /// Todos los slots del plan leídos: reparto del presupuesto y totales con PoB2.
    pub(crate) fn plan_ready(&mut self) {
        let b = self.budget_for(None);
        let budget_ex = match (b.amount, self.ex_per(b.currency)) {
            (Some(a), Some(r)) => a * r,
            // Sin límite: el mejor de cada slot.
            (None, _) => f64::MAX / 4.0,
            (Some(_), None) => {
                self.build.error = Some("No hay tasa de cambio para la moneda del presupuesto.".to_owned());
                return;
            }
        };
        let slots: Vec<String> = self.build.plan.done.clone();
        let choices: Vec<Vec<(Choice, ec_build::listing::Candidate)>> = slots
            .iter()
            .map(|s| {
                self.build.real.get(s).map_or_else(Vec::new, |r| {
                    r.candidates
                        .iter()
                        .filter(|c| c.problem.is_none())
                        .filter_map(|c| {
                            Some((
                                Choice {
                                    price_ex: c.price_ex?,
                                    gain: c.score,
                                },
                                c.clone(),
                            ))
                        })
                        .collect()
                })
            })
            .collect();
        let plain: Vec<Vec<Choice>> = choices.iter().map(|v| v.iter().map(|x| x.0).collect()).collect();
        let budget_ex = if b.amount.is_none() {
            plain.iter().flatten().map(|c| c.price_ex).sum::<f64>().max(1.0)
        } else {
            budget_ex
        };
        let picks = budget::plan(&plain, budget_ex);
        let mut chosen = Vec::new();
        let mut items = std::collections::BTreeMap::new();
        for ((slot, opts), pick) in slots.iter().zip(&choices).zip(picks) {
            if let Some(i) = pick {
                let c = opts[i].1.clone();
                items.insert(slot.clone(), c.text.clone());
                chosen.push((slot.clone(), c));
            }
        }
        self.build.plan.spent_ex = chosen.iter().filter_map(|(_, c)| c.price_ex).sum();
        self.build.plan.picks = chosen;
        self.build.plan.totals = None;
        if items.is_empty() {
            return;
        }
        self.build.seq += 1;
        self.build.busy = Some("Calculando la build con el plan de compras…".to_owned());
        if let Some(w) = &self.build_worker {
            w.send(build::Job::PlanTotals {
                seq: self.build.seq,
                items,
            });
        }
    }

    /// Presupuesto y tasas para pintar la pestaña.
    pub(crate) fn budget_view(&mut self) -> crate::build_view_items::BudgetView {
        let g = &self.config.build.budget;
        crate::build_view_items::BudgetView {
            global: (g.amount, g.currency.clone()),
            slots: self
                .config
                .build
                .budget_slot
                .iter()
                .map(|(k, v)| (k.clone(), (v.amount, v.currency.clone())))
                .collect(),
            chaos_ex: self.ex_per(budget::Currency::Chaos),
            divine_ex: self.ex_per(budget::Currency::Divine),
            compare_pc: self.config.build.compare_in_price_check,
            stash_ex: self.stash_currency_ex(),
        }
    }

    /// Valor de la currency del último alijo leído (Exalted).
    fn stash_currency_ex(&self) -> f64 {
        self.stash
            .items
            .iter()
            .filter(|i| i.item.frame == 5)
            .filter_map(|i| {
                i.value
                    .as_ref()
                    .filter(|v| v.source == ec_stash::Source::Exchange)
                    .map(|v| v.ex)
            })
            .sum()
    }

    pub(crate) fn run_build_items(&mut self, cmd: BuildCommand) {
        match cmd {
            BuildCommand::SetBudget {
                slot,
                cents,
                currency,
            } => {
                #[allow(clippy::cast_precision_loss)]
                let b = ec_core::config::BudgetConfig {
                    amount: cents as f64 / 100.0,
                    currency,
                };
                match slot {
                    Some(s) => {
                        self.config.build.budget_slot.insert(s, b);
                    }
                    None => self.config.build.budget = b,
                }
                // Las búsquedas abiertas con otro precio ya no valen.
                self.build.trade.clear();
                self.save_config();
            }
            BuildCommand::ClearSlotBudget(s) => {
                self.config.build.budget_slot.remove(&s);
                self.build.trade.clear();
                self.save_config();
            }
            BuildCommand::RealItems(slot) => {
                if !self.send_real_items(&slot, false) {
                    self.build.error = Some("Calcula antes las mejoras de este slot.".to_owned());
                }
            }
            BuildCommand::StartPlan => {
                if self.build.plan.marked.is_empty() {
                    self.build.error = Some("Marca al menos un slot para el plan de compras.".to_owned());
                    return;
                }
                self.build.plan.running = true;
                self.build.plan.pending.clear();
                self.build.plan.done.clear();
                self.build.plan.picks.clear();
                self.build.plan.totals = None;
                self.build.plan.proposals_asked = false;
                self.continue_plan();
            }
            BuildCommand::StopPlan => {
                self.build.plan.running = false;
                if let Some(w) = &self.pricecheck {
                    w.trade(TradeRequest::StopPlan);
                }
                // Con lo leído hasta ahora.
                self.build.plan.pending.clear();
                self.plan_ready();
            }
            BuildCommand::TogglePlanSlot(s) => {
                if !self.build.plan.marked.remove(&s) {
                    self.build.plan.marked.insert(s);
                }
            }
            BuildCommand::UseStashCurrency => {
                let ex = self.stash_currency_ex();
                let cur = self.budget_for(None).currency;
                match self.ex_per(cur) {
                    Some(r) if ex > 0.0 => {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let cents = (ex / r * 100.0).floor().max(0.0) as u64;
                        self.run_build_items(BuildCommand::SetBudget {
                            slot: None,
                            cents,
                            currency: cur.id().to_owned(),
                        });
                        #[allow(clippy::cast_precision_loss)]
                        let shown = cents as f64 / 100.0;
                        self.build.budget_input = format!("{shown}");
                    }
                    _ => {
                        self.build.error = Some("No hay currency en el alijo leído: lee tus pestañas públicas en la pestaña Alijo.".to_owned());
                    }
                }
            }
            BuildCommand::CopyText(t) => {
                if let Err(e) = ec_win::clipboard::write_text(&t) {
                    tracing::warn!(%e, "no se pudo copiar al portapapeles");
                }
            }
            BuildCommand::OpenUrl(url) => {
                if let Err(e) = ec_win::shell::open_trade_url(&url) {
                    tracing::warn!(%e, "no se pudo abrir el navegador");
                }
            }
            BuildCommand::SetComparePc(on) => {
                self.config.build.compare_in_price_check = on;
                self.save_config();
            }
            _ => {}
        }
    }

    /// Tras un `Alt+D` con objeto: la comparación con la build, si el ajuste está activado.
    pub(crate) fn compare_with_build(&mut self, text: &str) {
        if !self.config.build.compare_in_price_check || text.is_empty() {
            return;
        }
        self.ensure_build();
        if self.build.loaded.is_none() && self.build.source.is_none() {
            return;
        }
        let Some(w) = &self.build_worker else { return };
        self.build.compare_id += 1;
        self.build.compare = None;
        self.build.compare_pending = true;
        w.send(build::Job::Compare {
            id: self.build.compare_id,
            text: text.to_owned(),
        });
    }

    /// La comparación para el panel del price check.
    pub(crate) fn build_cmp_view(&self) -> Option<crate::pricecheck_panel::BuildCmp> {
        use crate::pricecheck_panel::{BuildCmp, CmpSlot};
        if !self.config.build.compare_in_price_check {
            return None;
        }
        match &self.build.compare {
            None if self.build.compare_pending => Some(BuildCmp::Waiting),
            None | Some((_, Ok((None, _)))) => None,
            Some((_, Err(e))) => Some(BuildCmp::Error(e.clone())),
            Some((_, Ok((Some(c), lines)))) => Some(BuildCmp::Ready(
                c.slots
                    .iter()
                    .map(|(slot, equipped, st)| CmpSlot {
                        slot: slot.clone(),
                        equipped: equipped.clone(),
                        score: ec_build::upgrades::score(&c.base, st, &c.dps_stat),
                    })
                    .collect(),
                lines.clone(),
            )),
        }
    }
}
