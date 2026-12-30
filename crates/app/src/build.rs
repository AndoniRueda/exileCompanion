//! Build y mejoras (spec 006): hilo que habla con el motor de PoB2 y estado que comparten la
//! pestaña «Build» y la ventana sobre el juego.
//!
//! El hilo es dueño del proceso del motor. Lo cierra tras `keep_alive` sin peticiones: 90 s con la
//! pestaña y la ventana cerradas, 5 min con alguna abierta (research R2, SC-006).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime};

use ec_build::engine::{self, EngineError, WorkerEngine};
use ec_build::guide::Guide;
use ec_build::pob::{BuildFile, Pob2Install};
use ec_build::rating::{self, SlotRating};
use ec_build::upgrades::{self, Proposal};
use ec_build::{Audit, Character, GemGroup, Stats};
use ec_trade::{Estimate, TradeError};

pub const KEEP_ALIVE_OPEN: Duration = Duration::from_secs(300);
pub const KEEP_ALIVE_CLOSED: Duration = Duration::from_secs(90);
/// Por encima de esto (memoria comprometida del motor, MB) el motor se reinicia tras leer una guía o
/// calcular loadouts: LuaJIT no devuelve a Windows la memoria que libera al recargar builds, y el
/// presupuesto de la constitución es 400 MB (spec 007 SC-006).
const ENGINE_RESTART_MB: f64 = 380.0;

pub enum Job {
    Load {
        seq: u64,
        xml: String,
        /// Skill principal y situaciones de combate.
        opts: engine::LoadOptions,
    },
    SetActive {
        seq: u64,
        items: Option<i64>,
        skills: Option<i64>,
        tree: Option<i64>,
    },
    Proposals {
        seq: u64,
        slot: String,
    },
    KeepAlive(Duration),
    /// Fase 4b: cargar la guía en el motor, volcar sus etapas y volver a la build propia.
    LoadGuide {
        seq: u64,
        xml: String,
    },
    /// Guía `.build`: (título de la etapa, texto JSON) de cada archivo.
    LoadPlanner {
        seq: u64,
        files: Vec<(String, String)>,
    },
    /// Calcular los dos loadouts con la etapa `stage` de la guía (o sin guía).
    Loadouts {
        seq: u64,
        stage: Option<usize>,
        proposals: HashMap<String, Vec<Proposal>>,
    },
    /// Propuestas de todos los slots mejorables (para «Calcular todo»).
    ProposalsAll {
        seq: u64,
    },
    /// Fase 4c: calcular en la build los objetos anunciados para un slot.
    Evaluate {
        seq: u64,
        slot: String,
        plan: bool,
        listings: Vec<ec_trade::Listing>,
        link: Option<String>,
    },
    /// Totales de la build con los objetos del plan de compras puestos a la vez.
    PlanTotals {
        seq: u64,
        items: std::collections::BTreeMap<String, String>,
    },
    /// `Alt+D`: el objeto copiado frente a lo equipado (no usa `seq` de la build).
    Compare {
        id: u64,
        text: String,
    },
}

/// `Alt+D` con la build: veredicto por slot y el detalle de PoB2 (líneas con color).
pub type Comparison = (
    Option<ec_build::engine::Comparison>,
    Vec<ec_build::tooltip::TipLine>,
);

/// Objetos reales de un slot.
#[derive(Debug, Clone, Default)]
pub struct RealItems {
    pub busy: bool,
    pub candidates: Vec<ec_build::listing::Candidate>,
    pub link: Option<String>,
    pub skipped: Vec<String>,
    pub error: Option<String>,
    pub wait_until: Option<f64>,
    /// Anuncios leídos (para «sin resultados dentro del presupuesto»).
    pub read: Option<usize>,
}

/// Plan de compras.
#[derive(Debug, Clone, Default)]
pub struct PlanState {
    pub marked: std::collections::BTreeSet<String>,
    pub running: bool,
    pub pending: Vec<String>,
    pub done: Vec<String>,
    pub picks: Vec<(String, ec_build::listing::Candidate)>,
    pub spent_ex: f64,
    pub totals: Option<Stats>,
    pub wait_until: Option<f64>,
    /// Ya se pidieron las propuestas que faltaban (una vez por plan: sin bucles).
    pub proposals_asked: bool,
}

/// Resultado de los dos loadouts.
pub struct LoadoutResult {
    pub picks: Vec<ec_build::loadout::SlotPick>,
    pub tree_plan: Option<ec_build::loadout::TreePlan>,
    pub tree: Option<Arc<ec_build::tree::TreeData>>,
    pub own_tree: ec_build::guide_pob::TreeSpec,
    pub gems: Vec<ec_build::loadout::GemPlan>,
    pub totals: Option<Stats>,
    pub warnings: Vec<String>,
    /// Tooltips de PoB2 de los objetos de la guía (por slot) y de sus gemas (spec 009).
    pub item_tips: HashMap<String, ec_build::tooltip::Tooltip>,
    pub gem_tips: HashMap<String, ec_build::tooltip::Tooltip>,
}

/// Lo que se sabe de la build cargada.
pub struct Loaded {
    pub character: Character,
    pub stats: Stats,
    pub audit: Audit,
    pub ratings: Vec<SlotRating>,
    pub gems: Vec<GemGroup>,
    /// Tooltips de PoB2 de lo equipado (por slot) y de tus gemas (spec 009).
    pub item_tips: HashMap<String, ec_build::tooltip::Tooltip>,
    pub gem_tips: HashMap<String, ec_build::tooltip::Tooltip>,
    /// Situaciones de combate de la configuración de PoB2 que importan a esta build.
    pub combat: Vec<engine::CombatOption>,
}

pub enum BuildReply {
    Progress(u64, String),
    Loaded(u64, Box<Loaded>),
    Proposals(u64, String, Result<Vec<Proposal>, String>),
    Failed(u64, String),
    GuideDumped(u64, Box<ec_build::guide_pob::GuideDump>),
    Loadouts(u64, Box<LoadoutResult>),
    ProposalsAll(u64, HashMap<String, Vec<Proposal>>),
    Evaluated {
        seq: u64,
        slot: String,
        plan: bool,
        candidates: Vec<ec_build::listing::Candidate>,
        link: Option<String>,
        read: usize,
    },
    PlanTotals(u64, Result<Stats, String>),
    Compared(u64, Result<Comparison, String>),
}

pub struct Worker {
    pub dir: PathBuf,
    tx: Sender<Job>,
    rx: Receiver<BuildReply>,
    pub cancel: Arc<AtomicBool>,
}

impl Worker {
    pub fn spawn(pob_dir: PathBuf, waker: impl Fn() + Send + 'static) -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let (tx, jobs) = mpsc::channel::<Job>();
        let (reply_tx, rx) = mpsc::channel::<BuildReply>();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = Arc::clone(&cancel);
        let dir = pob_dir.clone();
        std::thread::Builder::new()
            .name("build".into())
            .spawn(move || run(&jobs, &reply_tx, WorkerEngine::new(exe, pob_dir), &c2, &waker))
            .map_err(|e| tracing::error!(%e, "no se pudo iniciar el hilo de la build"))
            .ok()?;
        Some(Self { dir, tx, rx, cancel })
    }

    pub fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }

    pub fn try_recv(&self) -> Option<BuildReply> {
        self.rx.try_recv().ok()
    }
}

fn err_text(e: &EngineError) -> String {
    match e {
        EngineError::Pob(m) if m.contains("could not calculate") => {
            "PoB2 no pudo calcular esta build (¿es de una versión muy distinta?)".to_owned()
        }
        other => other.to_string(),
    }
}

struct Session {
    engine: WorkerEngine,
    /// XML y conjuntos activos: para recargar la build si el motor se reinicia.
    xml: Option<String>,
    /// Skill principal y situaciones de combate: se vuelven a aplicar en cada recarga del motor.
    opts: engine::LoadOptions,
    active: (Option<i64>, Option<i64>, Option<i64>),
    audit: Option<Audit>,
    pob_dir: PathBuf,
    guide: Option<ec_build::guide_pob::GuideDump>,
    trees: HashMap<String, Arc<ec_build::tree::TreeData>>,
}

impl Session {
    /// El motor tiene la build cargada (tras cerrarse por inactividad o fallar, se recarga).
    fn ensure_loaded(&mut self) -> Result<(), EngineError> {
        if self.engine.is_running() && self.audit.is_some() {
            return Ok(());
        }
        let Some(xml) = self.xml.clone() else {
            return Err(EngineError::Pob("no hay build cargada".to_owned()));
        };
        engine::load_with(&mut self.engine, &xml, &self.opts)?;
        let (i, s, t) = self.active;
        if i.is_some() || s.is_some() || t.is_some() {
            engine::set_active(&mut self.engine, i, s, t)?;
        }
        // Tras cerrarse por inactividad la valoración se perdió: las propuestas la necesitan.
        if self.audit.is_none() {
            self.audit = Some(engine::audit(&mut self.engine)?);
        }
        Ok(())
    }

    fn load_guide(&mut self, xml: &str) -> Result<ec_build::guide_pob::GuideDump, EngineError> {
        self.ensure_loaded()?;
        engine::load(&mut self.engine, xml)?;
        let dump = engine::guide_dump(&mut self.engine);
        // Pase lo que pase, el motor vuelve a la build del jugador (con sus conjuntos activos).
        self.audit = None;
        let back = self.ensure_loaded();
        let dump = dump?;
        back?;
        self.guide = Some(dump.clone());
        Ok(dump)
    }

    /// Si el motor ha crecido de más, se reinicia y se vuelve a cargar la build (la guía ya leída se guarda aquí).
    fn trim_engine(&mut self) {
        let Some(mb) = self.engine.pid().and_then(ec_win::memory::process_private_mb) else {
            return;
        };
        if mb > ENGINE_RESTART_MB {
            tracing::info!(mb = mb.round(), "build: motor reiniciado para devolver memoria");
            self.engine.stop();
            self.audit = None;
            if let Err(e) = self.ensure_loaded() {
                tracing::warn!(%e, "build: no se pudo recargar tras reiniciar el motor");
            }
        }
    }

    fn load_planner(
        &mut self,
        files: &[(String, String)],
    ) -> Result<ec_build::guide_pob::GuideDump, EngineError> {
        self.ensure_loaded()?;
        let dump = engine::planner_dump(&mut self.engine, files);
        // La importación añadió árboles y habilidades a la build: se vuelve a cargar tal cual era.
        self.audit = None;
        let back = self.ensure_loaded();
        let dump = dump?;
        back?;
        self.guide = Some(dump.clone());
        Ok(dump)
    }

    fn tree_data(&mut self, version: &str) -> Option<Arc<ec_build::tree::TreeData>> {
        if let Some(t) = self.trees.get(version) {
            return Some(Arc::clone(t));
        }
        match ec_build::tree::TreeData::load(&self.pob_dir, version) {
            Ok(t) => {
                let t = Arc::new(t);
                self.trees.insert(version.to_owned(), Arc::clone(&t));
                Some(t)
            }
            Err(e) => {
                tracing::warn!(%e, "build: sin datos del árbol");
                None
            }
        }
    }

    fn loadouts(
        &mut self,
        stage: Option<usize>,
        proposals: &HashMap<String, Vec<Proposal>>,
    ) -> Result<LoadoutResult, EngineError> {
        use ec_build::loadout;
        self.ensure_loaded()?;
        let audit = self
            .audit
            .clone()
            .ok_or_else(|| EngineError::Pob("sin build".to_owned()))?;
        let guide = self.guide.clone();
        let stages = guide
            .as_ref()
            .map_or_default(ec_build::guide_pob::GuideDump::stages);
        let st = stage.and_then(|i| stages.get(i));
        let mut warnings = Vec::new();
        let picks = loadout::best_items(&audit, st.and_then(|s| s.items), proposals, &mut self.engine)?;
        let (own_tree, own_groups) = engine::tree_nodes(&mut self.engine)?;
        let tree = self.tree_data(&own_tree.version);
        let tree_plan = match (st.and_then(|s| s.tree), &tree) {
            (Some(g), Some(t)) => {
                let p = loadout::tree_plan(&own_tree, g, t, audit.level, &audit.dps_stat, &mut self.engine)?;
                if !p.comparable {
                    warnings.push(format!(
                        "La guía es de otra clase o ascendencia ({}): no se comparan las pasivas.",
                        g.ascendancy.as_deref().unwrap_or(&g.class)
                    ));
                }
                Some(p)
            }
            (Some(_), None) => {
                warnings.push(
                    "Faltan los datos del árbol en PoB2: las pasivas se muestran sin dibujo.".to_owned(),
                );
                None
            }
            _ => None,
        };
        let gems = match st.and_then(|s| s.groups) {
            Some(g) => loadout::gem_plan(&own_groups, g, &mut self.engine)?,
            None => Vec::new(),
        };
        // Mejorado nunca empeora: equipo, luego gemas, luego árbol, cada bloque solo si sube el total.
        let full = loadout::improved_changes(&picks, tree_plan.as_ref().filter(|p| p.comparable), &gems);
        let mut steps: Vec<(&str, engine::LoadoutChanges)> = Vec::new();
        let mut acc = engine::LoadoutChanges {
            items: full.items.clone(),
            ..Default::default()
        };
        steps.push(("equipo", acc.clone()));
        if !full.supports.is_empty() {
            acc.supports.clone_from(&full.supports);
            steps.push(("gemas", acc.clone()));
        }
        if full.tree.is_some() {
            acc.tree.clone_from(&full.tree);
            steps.push(("árbol", acc.clone()));
        }
        let dps = audit.dps_stat.clone();
        let mut best = (0.0_f64, audit.base.clone());
        for (what, c) in steps {
            if c == engine::LoadoutChanges::default() {
                continue;
            }
            match engine::loadout_stats(&mut self.engine, &c) {
                Ok(t) => {
                    let sc = ec_build::upgrades::score(&audit.base, &t, &dps);
                    if sc > best.0 {
                        best = (sc, t);
                    } else if what == "árbol" {
                        warnings.push("El árbol de esta etapa de la guía rinde menos que el tuyo con tu equipo y gemas: Mejorado mantiene tu árbol (los cambios siguen en Pasivas).".to_owned());
                    } else if what == "gemas" {
                        warnings.push(
                            "Los supports de la guía no mejoran tu build: Mejorado mantiene los tuyos."
                                .to_owned(),
                        );
                    }
                }
                Err(EngineError::Crashed(m)) => {
                    self.audit = None;
                    self.ensure_loaded()?;
                    warnings.push(format!("No se pudo calcular Mejorado con {what}: {m}"));
                }
                Err(e) => warnings.push(format!("No se pudo calcular Mejorado con {what}: {e}")),
            }
        }
        // Las propuestas (mods sueltos, sin item real) no entran en los totales: se ven por slot.
        let totals = Some(best.1);
        let (item_tips, gem_tips) = self.guide_tips(&picks, st.and_then(|s| s.groups));
        Ok(LoadoutResult {
            picks,
            tree_plan,
            tree,
            own_tree,
            gems,
            totals,
            warnings,
            item_tips,
            gem_tips,
        })
    }

    /// Tooltips de PoB2 de los objetos y gemas de la guía. No son imprescindibles: un fallo los deja fuera.
    fn guide_tips(
        &mut self,
        picks: &[ec_build::loadout::SlotPick],
        groups: Option<&[ec_build::guide_pob::GroupDump]>,
    ) -> (
        HashMap<String, ec_build::tooltip::Tooltip>,
        HashMap<String, ec_build::tooltip::Tooltip>,
    ) {
        let guide_items: std::collections::BTreeMap<String, String> = picks
            .iter()
            .filter_map(|p| match &p.pick {
                ec_build::loadout::Pick::Guide { text, .. } => Some((p.slot.clone(), text.clone())),
                _ => None,
            })
            .collect();
        let item_tips = if guide_items.is_empty() {
            HashMap::new()
        } else {
            ec_build::tooltip::item_tooltips(&mut self.engine, Some(&guide_items)).unwrap_or_default()
        };
        let guide_gems: Vec<(String, u32, u32)> = groups
            .unwrap_or(&[])
            .iter()
            .flat_map(|g| g.gems.iter())
            .filter(|x| !x.id.is_empty())
            .map(|x| (x.id.clone(), x.level.max(1), 0))
            .collect();
        let gem_tips =
            ec_build::tooltip::gem_tooltips(&mut self.engine, &dedup_gems(guide_gems)).unwrap_or_default();
        (item_tips, gem_tips)
    }

    fn snapshot(&mut self) -> Result<Loaded, EngineError> {
        let character = engine::character(&mut self.engine)?;
        let audit = engine::audit(&mut self.engine)?;
        let gems = engine::gems(&mut self.engine)?;
        let ratings = rating::rate_slots(&audit, Some(&mut self.engine));
        let stats = audit.base.clone();
        self.audit = Some(audit.clone());
        let item_tips = ec_build::tooltip::item_tooltips(&mut self.engine, None).unwrap_or_default();
        let own: Vec<(String, u32, u32)> = gems
            .iter()
            .flat_map(|g| g.gems.iter())
            .filter(|x| !x.id.is_empty())
            .map(|x| (x.id.clone(), x.level.max(1), x.quality))
            .collect();
        let gem_tips =
            ec_build::tooltip::gem_tooltips(&mut self.engine, &dedup_gems(own)).unwrap_or_default();
        let combat = engine::combat_options(&mut self.engine).unwrap_or_default();
        Ok(Loaded {
            character,
            stats,
            audit,
            ratings,
            gems,
            item_tips,
            gem_tips,
            combat,
        })
    }
}

// Bucle del hilo: cada orden es un brazo corto; partirlo solo movería el estado de la sesión.
#[allow(clippy::too_many_lines)]
fn run(
    jobs: &Receiver<Job>,
    tx: &Sender<BuildReply>,
    engine: WorkerEngine,
    cancel: &AtomicBool,
    waker: &dyn Fn(),
) {
    let reply = |r: BuildReply| {
        let _ = tx.send(r);
        waker();
    };
    let mut s = Session {
        pob_dir: engine.pob_dir().to_path_buf(),
        engine,
        xml: None,
        opts: engine::LoadOptions::default(),
        active: (None, None, None),
        audit: None,
        guide: None,
        trees: HashMap::new(),
    };
    let mut keep_alive = KEEP_ALIVE_CLOSED;
    loop {
        let job = match jobs.recv_timeout(keep_alive) {
            Ok(j) => j,
            Err(RecvTimeoutError::Timeout) => {
                if s.engine.is_running() {
                    s.engine.stop();
                    s.audit = None;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match job {
            Job::KeepAlive(d) => keep_alive = d,
            Job::Load { seq, xml, opts } => {
                reply(BuildReply::Progress(
                    seq,
                    "Cargando la build en Path of Building 2…".to_owned(),
                ));
                s.xml = Some(xml);
                s.opts = opts;
                s.active = (None, None, None);
                s.audit = None;
                let started = std::time::Instant::now();
                match s.ensure_loaded().and_then(|()| s.snapshot()) {
                    Ok(l) => {
                        tracing::info!(ms = started.elapsed().as_millis(), "build: cargada");
                        reply(BuildReply::Loaded(seq, Box::new(l)));
                    }
                    Err(e) => {
                        tracing::warn!(%e, "build: no se pudo cargar");
                        s.xml = None;
                        reply(BuildReply::Failed(seq, err_text(&e)));
                    }
                }
            }
            Job::SetActive {
                seq,
                items,
                skills,
                tree,
            } => {
                reply(BuildReply::Progress(seq, "Cambiando de conjunto…".to_owned()));
                let r = s.ensure_loaded().and_then(|()| {
                    engine::set_active(&mut s.engine, items, skills, tree)?;
                    s.active = (items.or(s.active.0), skills.or(s.active.1), tree.or(s.active.2));
                    s.snapshot()
                });
                match r {
                    Ok(l) => reply(BuildReply::Loaded(seq, Box::new(l))),
                    Err(e) => reply(BuildReply::Failed(seq, err_text(&e))),
                }
            }
            Job::Proposals { seq, slot } => {
                cancel.store(false, Ordering::Relaxed);
                reply(BuildReply::Progress(
                    seq,
                    format!("Calculando mejoras para {slot}…"),
                ));
                let started = std::time::Instant::now();
                let r = s.ensure_loaded().and_then(|()| {
                    let audit = s
                        .audit
                        .clone()
                        .ok_or_else(|| EngineError::Pob("sin build".to_owned()))?;
                    upgrades::proposals(&audit, &slot, &mut s.engine, cancel)
                });
                tracing::info!(%slot, ms = started.elapsed().as_millis(), "build: propuestas");
                reply(BuildReply::Proposals(seq, slot, r.map_err(|e| err_text(&e))));
            }
            Job::LoadGuide { seq, xml } => {
                reply(BuildReply::Progress(seq, "Leyendo la guía en PoB2…".to_owned()));
                let started = std::time::Instant::now();
                match s.load_guide(&xml) {
                    Ok(d) => {
                        tracing::info!(
                            ms = started.elapsed().as_millis(),
                            etapas = d.stages().len(),
                            "build: guía leída"
                        );
                        reply(BuildReply::GuideDumped(seq, Box::new(d)));
                        // La guía cargada y descargada deja memoria retenida: se recorta antes de calcular.
                        s.trim_engine();
                    }
                    Err(e) => reply(BuildReply::Failed(
                        seq,
                        format!("No se pudo leer la guía: {}", err_text(&e)),
                    )),
                }
            }
            Job::LoadPlanner { seq, files } => {
                reply(BuildReply::Progress(
                    seq,
                    "Leyendo la guía .build en PoB2…".to_owned(),
                ));
                match s.load_planner(&files) {
                    Ok(d) => {
                        tracing::info!(etapas = d.stages().len(), "build: guía .build leída");
                        reply(BuildReply::GuideDumped(seq, Box::new(d)));
                        s.trim_engine();
                    }
                    Err(e) => reply(BuildReply::Failed(
                        seq,
                        format!("No se pudo leer la guía .build: {}", err_text(&e)),
                    )),
                }
            }
            Job::Loadouts {
                seq,
                stage,
                proposals,
            } => {
                reply(BuildReply::Progress(
                    seq,
                    "Calculando los loadouts con PoB2…".to_owned(),
                ));
                let started = std::time::Instant::now();
                match s.loadouts(stage, &proposals) {
                    Ok(r) => {
                        tracing::info!(ms = started.elapsed().as_millis(), "build: loadouts");
                        reply(BuildReply::Loadouts(seq, Box::new(r)));
                    }
                    Err(e) => reply(BuildReply::Failed(seq, err_text(&e))),
                }
                // Después de responder: el reinicio no retrasa lo que ve el usuario.
                s.trim_engine();
            }
            Job::Evaluate {
                seq,
                slot,
                plan,
                listings,
                link,
            } => {
                let r = s.ensure_loaded().and_then(|()| {
                    let audit = s
                        .audit
                        .clone()
                        .ok_or_else(|| EngineError::Pob("sin build".to_owned()))?;
                    evaluate(&audit, &slot, &listings, &mut s.engine)
                });
                match r {
                    Ok(candidates) => reply(BuildReply::Evaluated {
                        seq,
                        slot,
                        plan,
                        candidates,
                        link,
                        read: listings.len(),
                    }),
                    Err(e) => reply(BuildReply::Failed(seq, err_text(&e))),
                }
            }
            Job::PlanTotals { seq, items } => {
                let r = s.ensure_loaded().and_then(|()| {
                    engine::loadout_stats(
                        &mut s.engine,
                        &engine::LoadoutChanges {
                            items,
                            ..Default::default()
                        },
                    )
                });
                if matches!(r, Err(EngineError::Crashed(_))) {
                    s.audit = None;
                    let _ = s.ensure_loaded();
                }
                reply(BuildReply::PlanTotals(seq, r.map_err(|e| err_text(&e))));
                s.trim_engine();
            }
            Job::Compare { id, text } => {
                let r = s.ensure_loaded().and_then(|()| {
                    let c = engine::compare(&mut s.engine, &text)?;
                    // El detalle de PoB2 (ganancias y pérdidas) no es imprescindible: si falla, sin él.
                    let lines = ec_build::tooltip::compare_lines(&mut s.engine, &text).unwrap_or_default();
                    Ok((c, lines))
                });
                reply(BuildReply::Compared(id, r.map_err(|e| err_text(&e))));
            }
            Job::ProposalsAll { seq } => {
                cancel.store(false, Ordering::Relaxed);
                let mut all = HashMap::new();
                let r = s.ensure_loaded().and_then(|()| {
                    let audit = s
                        .audit
                        .clone()
                        .ok_or_else(|| EngineError::Pob("sin build".to_owned()))?;
                    let slots: Vec<String> = audit
                        .slots
                        .iter()
                        .filter(|x| upgrades::upgradable(x))
                        .map(|x| x.slot.clone())
                        .collect();
                    for (i, slot) in slots.iter().enumerate() {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        reply(BuildReply::Progress(
                            seq,
                            format!("Calculando mejoras {}/{}: {slot}…", i + 1, slots.len()),
                        ));
                        // Un slot que falla no tira los demás (se puede pedir suelto en su detalle).
                        match upgrades::proposals(&audit, slot, &mut s.engine, cancel) {
                            Ok(list) => {
                                all.insert(slot.clone(), list);
                            }
                            Err(EngineError::Crashed(e)) => return Err(EngineError::Crashed(e)),
                            Err(e) => tracing::warn!(%slot, error = %err_text(&e), "build: propuestas"),
                        }
                    }
                    Ok(())
                });
                match r {
                    Ok(()) => reply(BuildReply::ProposalsAll(seq, all)),
                    Err(e) => reply(BuildReply::Failed(seq, err_text(&e))),
                }
            }
        }
    }
}

fn dedup_gems(mut v: Vec<(String, u32, u32)>) -> Vec<(String, u32, u32)> {
    v.sort();
    v.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    v
}

/// Cada anuncio en la build: texto de PoB2, nivel, puntuación y antes→después.
fn evaluate(
    audit: &Audit,
    slot: &str,
    listings: &[ec_trade::Listing],
    e: &mut WorkerEngine,
) -> Result<Vec<ec_build::listing::Candidate>, EngineError> {
    let mut out = Vec::new();
    for l in listings {
        let text = ec_build::listing::pob_text(&l.item);
        let (_, req) = ec_build::loadout::item_name_level(&text);
        let stats = engine::try_item(e, slot, &text)?;
        let problem = if req > audit.level {
            Some(format!("pide nivel {req}"))
        } else if stats.is_none() {
            Some("PoB2 no lo puede poner en este slot".to_owned())
        } else {
            None
        };
        let (score, compare) = stats.as_ref().map_or((0.0, Vec::new()), |st| {
            (
                upgrades::score(&audit.base, st, &audit.dps_stat),
                upgrades::compare(&audit.base, st, &audit.dps_stat),
            )
        });
        out.push(ec_build::listing::Candidate {
            name: l.item.name.clone(),
            base: l.item.base.clone(),
            asked: format!("{} {}", fmt_amount(l.amount), l.currency),
            price_ex: l.value_ex,
            score,
            compare,
            problem,
            whisper: l.whisper.clone(),
            text,
        });
    }
    Ok(ec_build::listing::ranked(out, 5))
}

fn fmt_amount(a: f64) -> String {
    if (a - a.round()).abs() < 1e-9 {
        format!("{a:.0}")
    } else {
        format!("{a:.2}")
    }
}

/// De dónde salió la build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File {
        path: PathBuf,
        modified: Option<SystemTime>,
    },
    Code,
}

/// Estado de la búsqueda de trade de una propuesta.
#[derive(Debug, Clone, Default)]
pub struct ProposalTradeState {
    pub url: Option<String>,
    pub skipped: Vec<String>,
    pub busy: bool,
    pub price: Option<(Option<Estimate>, u32)>,
    pub error: Option<String>,
    /// Hasta cuándo pide esperar el trade (segundos desde la época).
    pub wait_until: Option<f64>,
    /// Abrir el navegador cuando llegue la URL.
    pub open_when_ready: bool,
}

// Estados independientes de la vista (ya leído, editando, comparando…): un enum no los simplificaría.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
pub struct BuildState {
    pub install: Option<Pob2Install>,
    pub builds_dir: Option<PathBuf>,
    pub builds: Vec<BuildFile>,
    pub source: Option<Source>,
    pub loaded: Option<Loaded>,
    pub selected: Option<String>,
    /// Slot → propuestas (`None` mientras se calculan).
    pub proposals: HashMap<String, Option<Vec<Proposal>>>,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub changed_on_disk: bool,
    pub code_input: String,
    pub dir_input: String,
    pub trade: HashMap<String, ProposalTradeState>,
    pub guides: Vec<Guide>,
    pub guide: Option<usize>,
    pub stage: usize,
    pub seq: u64,
    /// Cambia con cada build cargada.
    pub trade_seq: u64,
    pub scanned: bool,
    // --- Fase 4b ---
    /// Código o XML de la guía (de Mobalytics u otra build de PoB2).
    pub guide_xml: Option<String>,
    pub guide_dump: Option<ec_build::guide_pob::GuideDump>,
    pub guide_input: String,
    /// Etapa elegida de la guía.
    pub guide_stage: Option<usize>,
    pub loadout: Option<LoadoutResult>,
    pub view: View,
    /// Build del personaje detectada sola.
    pub character: Option<ec_build::character::CharacterBuild>,
    /// Línea de ayuda tras «Actualizar en PoB2».
    pub pob_note: Option<String>,
    /// Nodo bajo el ratón en el árbol.
    pub hover_node: Option<u32>,
    pub tree_cam: Option<crate::tree_view::TreeCam>,
    // --- Fase 4c ---
    /// Slot → objetos reales leídos.
    pub real: HashMap<String, RealItems>,
    pub plan: PlanState,
    /// Texto del presupuesto en edición (cantidad) y de su slot.
    pub budget_input: String,
    pub budget_editing: bool,
    pub slot_budget_input: String,
    /// Comparación del último `Alt+D` (id, resultado).
    pub compare: Option<(u64, Result<Comparison, String>)>,
    pub compare_id: u64,
    pub compare_pending: bool,
    /// Build recién cargada: al llegar su primer loadout se calculan las propuestas de todos los slots,
    /// para que Mejorado salga ya con lo mejor (solo PoB2 en local, sin trade).
    pub auto_proposals: bool,
    /// Skill principal de la guía para la etapa elegida (se usa si no eliges otra).
    pub guide_main: Option<String>,
    /// Skill principal elegida a mano para esta build (de la configuración).
    pub main_chosen: Option<String>,
    /// Situaciones de combate editadas en la vista y aún sin aplicar (var → valor).
    pub combat_edit: Option<std::collections::BTreeMap<String, u32>>,
    // --- Fase 4d ---
    /// Imágenes de PoB2 (siluetas, cabeceras): solo con la pestaña Build abierta.
    pub art: Option<crate::pob_art::PobArt>,
    /// Iconos de únicos y su URL por nombre (caché de precios).
    pub icons: Option<crate::icons::IconTextures>,
    pub unique_icons: HashMap<String, String>,
    pub unique_icons_read: bool,
    /// Base (o gema) → URL del icono, recogidos de los anuncios del trade que la app ya lee.
    pub base_icons: HashMap<String, String>,
    /// Supports de linaje (poe.ninja): los únicos supports con icono propio; el resto va en círculo.
    pub lineage: std::collections::HashSet<String>,
    /// Iconos del árbol: solo con Pasivas a la vista.
    pub tree_art: Option<crate::pob_art::TreeArt>,
    /// Iconos de gema de PoB2: solo con Gemas a la vista.
    pub gem_art: Option<crate::pob_art::TreeArt>,
}

/// Subvista de la pestaña Build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Equipo,
    Pasivas,
    Gemas,
}

/// Lo que la app debe pedir después de una respuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowUp {
    Loadouts,
    /// Hay guía guardada pero sin leer: leerla.
    LoadGuide,
    /// Guía leída: elegir etapa (recordada o sugerida) y calcular.
    PickStage,
    /// Plan de compras: todos los slots leídos; repartir el presupuesto.
    PlanReady,
    /// Primer loadout de una build recién cargada: calcular las propuestas de todos los slots.
    ProposalsAll,
}

impl BuildState {
    /// Busca PoB2, sus builds y las guías del planificador (solo disco).
    pub fn scan(&mut self, configured: Option<&str>) {
        self.scanned = true;
        self.install = ec_build::pob::find_pob2(configured.map(std::path::Path::new));
        self.builds_dir = self.install.as_ref().and_then(ec_build::pob::builds_dir);
        self.builds = self
            .builds_dir
            .as_deref()
            .map_or_else(Vec::new, ec_build::pob::list_builds);
        if let Some(i) = &self.install {
            self.dir_input = i.dir.display().to_string();
        }
        let gems = self
            .install
            .as_ref()
            .map_or_else(HashMap::new, |i| ec_build::guide::gem_names(&i.dir));
        self.guides = planner_dir().map_or_else(Vec::new, |d| ec_build::guide::guides_in(&d, &gems));
        if self.guide.is_some_and(|g| g >= self.guides.len()) {
            self.guide = None;
        }
    }

    /// Número de las peticiones de trade de la build (las de otra build cargada se ignoran).
    pub fn seq_trade(&self) -> u64 {
        // Muy por encima de los números del alijo: las esperas (`Reply::Waiting`) no se confunden.
        1_000_000_000 + self.trade_seq
    }

    pub fn proposal_id(p: &Proposal) -> String {
        format!("{}#{:?}", p.slot, p.kind)
    }

    /// Comprueba si el XML cargado cambió en disco (al ganar foco o abrir la vista).
    pub fn check_changed(&mut self) {
        if let Some(Source::File { path, modified }) = &self.source {
            let now = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            self.changed_on_disk = now.is_some() && now != *modified;
        }
    }

    /// Clave de la build en `build.main_skill` de la configuración: el nombre de su archivo.
    pub fn main_key(&self) -> Option<String> {
        match &self.source {
            Some(Source::File { path, .. }) => path.file_stem().map(|s| s.to_string_lossy().into_owned()),
            Some(Source::Code) => Some("code".to_owned()),
            None => None,
        }
    }

    /// Skills activas de tus grupos habilitados (para elegir la principal).
    pub fn main_options(&self) -> Vec<String> {
        let mut v: Vec<String> = self.loaded.as_ref().map_or_default(|l| {
            l.gems
                .iter()
                .filter(|g| g.enabled)
                .filter_map(|g| g.gems.iter().find(|x| !x.support).map(|x| x.name.clone()))
                .collect()
        });
        v.dedup();
        v
    }

    /// Propuestas ya calculadas, para el loadout mejorado.
    pub fn proposals_done(&self) -> HashMap<String, Vec<Proposal>> {
        self.proposals
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.clone()?)))
            .collect()
    }

    // Un brazo por respuesta del hilo de la build; partirlo solo esparciría el estado.
    #[allow(clippy::too_many_lines)]
    pub fn on_reply(&mut self, r: BuildReply) -> Option<FollowUp> {
        let mut follow = None;
        match r {
            BuildReply::Progress(seq, t) if seq == self.seq => self.busy = Some(t),
            BuildReply::Loaded(seq, l) if seq == self.seq => {
                self.busy = None;
                self.error = None;
                self.proposals.clear();
                self.auto_proposals = true;
                self.combat_edit = None;
                self.trade.clear();
                self.trade_seq += 1;
                if self.selected.as_ref().is_none_or(|s| l.audit.slot(s).is_none()) {
                    self.selected = l
                        .ratings
                        .iter()
                        .find(|r| l.audit.slot(&r.slot).is_some_and(upgrades::upgradable))
                        .map(|r| r.slot.clone());
                }
                if let Some(g) = self.guide.and_then(|g| self.guides.get(g)) {
                    self.stage = ec_build::guide::suggest_stage(g, u32::from(l.character.level));
                }
                // Plan de compras: por defecto, los slots flojos que se pueden mejorar (spec 008).
                if self.plan.marked.is_empty() {
                    self.plan.marked = l
                        .ratings
                        .iter()
                        .filter(|r| {
                            matches!(
                                r.grade,
                                ec_build::rating::Grade::Empty
                                    | ec_build::rating::Grade::VeryWeak
                                    | ec_build::rating::Grade::Weak
                            )
                        })
                        .filter(|r| l.audit.slot(&r.slot).is_some_and(upgrades::upgradable))
                        .map(|r| r.slot.clone())
                        .collect();
                }
                self.loaded = Some(*l);
                follow = Some(
                    if (self.guide_xml.is_some() || self.guide.is_some()) && self.guide_dump.is_none() {
                        FollowUp::LoadGuide
                    } else {
                        FollowUp::Loadouts
                    },
                );
            }
            BuildReply::GuideDumped(seq, d) if seq == self.seq => {
                self.busy = None;
                self.guide_dump = Some(*d);
                follow = Some(FollowUp::PickStage);
            }
            BuildReply::Loadouts(seq, r) if seq == self.seq => {
                self.busy = None;
                self.loadout = Some(*r);
                if std::mem::take(&mut self.auto_proposals) {
                    follow = Some(FollowUp::ProposalsAll);
                }
            }
            BuildReply::Evaluated {
                seq,
                slot,
                plan,
                candidates,
                link,
                read,
            } if seq == self.seq || plan => {
                if plan {
                    self.plan.done.push(slot.clone());
                    self.plan.pending.retain(|x| *x != slot);
                    if self.plan.pending.is_empty() {
                        self.plan.running = false;
                        follow = Some(FollowUp::PlanReady);
                    }
                }
                let r = self.real.entry(slot).or_default();
                r.busy = false;
                r.candidates = candidates;
                r.link = link;
                r.read = Some(read);
            }
            BuildReply::PlanTotals(seq, r) if seq == self.seq => {
                self.busy = None;
                match r {
                    Ok(t) => self.plan.totals = Some(t),
                    Err(e) => self.error = Some(e),
                }
            }
            BuildReply::Compared(id, r) if id == self.compare_id => {
                self.compare_pending = false;
                self.compare = Some((id, r));
            }
            BuildReply::ProposalsAll(seq, all) if seq == self.seq => {
                self.busy = None;
                for (k, v) in all {
                    self.proposals.insert(k, Some(v));
                }
                follow = Some(FollowUp::Loadouts);
            }
            BuildReply::Failed(seq, e) if seq == self.seq => {
                self.busy = None;
                self.error = Some(e);
                // Un fallo del motor a mitad de plan lo termina (sin quedarse en «Buscando»).
                self.plan.running = false;
                self.plan.pending.clear();
            }
            BuildReply::Proposals(seq, slot, r) if seq == self.seq => {
                self.busy = None;
                match r {
                    Ok(list) => {
                        self.proposals.insert(slot, Some(list));
                        follow = Some(FollowUp::Loadouts);
                    }
                    Err(e) => {
                        self.proposals.remove(&slot);
                        self.error = Some(e);
                    }
                }
            }
            _ => {}
        }
        follow
    }

    pub fn on_trade(&mut self, t: crate::pricecheck::ProposalTrade, epoch: f64) -> Option<String> {
        let st = self.trade.entry(t.id.clone()).or_default();
        st.url = Some(t.url.clone());
        st.skipped = t.skipped;
        st.busy = false;
        let mut open = None;
        match t.price {
            Some(Ok(p)) => {
                st.price = Some(p);
                st.error = None;
                st.wait_until = None;
            }
            Some(Err(TradeError::Wait(w))) => {
                #[allow(clippy::cast_precision_loss)]
                let until = epoch + w as f64;
                st.wait_until = Some(until);
                st.error = None;
            }
            Some(Err(e)) => st.error = Some(e.to_string()),
            None => {}
        }
        if std::mem::take(&mut st.open_when_ready) {
            open = Some(t.url);
        }
        open
    }

    pub fn find_proposal(&self, id: &str) -> Option<&Proposal> {
        self.proposals
            .values()
            .flatten()
            .flatten()
            .find(|p| Self::proposal_id(p) == id)
    }
}

/// Clave estable de una guía (los títulos de sus etapas), para recordar la etapa elegida.
pub fn guide_key(d: &ec_build::guide_pob::GuideDump) -> String {
    d.stages()
        .iter()
        .map(|s| s.title.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

/// `Documentos\My Games\Path of Exile 2\BuildPlanner`.
pub fn planner_dir() -> Option<PathBuf> {
    let d = directories::UserDirs::new()?
        .document_dir()?
        .join("My Games/Path of Exile 2/BuildPlanner");
    d.is_dir().then_some(d)
}
