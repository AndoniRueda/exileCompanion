//! Hilos de trabajo del price check (spec 003, research R1/R4).
//!
//! - **Copia** en un hilo propio: nunca espera detrás de una búsqueda lenta. Una petición de copia que
//!   lleve más de 250 ms esperando se descarta (la combinación de copia solo sale justo tras la pulsación).
//! - **Trade** en otro hilo: búsquedas de una en una; si se acumulan, solo se hace la última. Cada
//!   respuesta lleva el número de la petición para que la UI ignore las atrasadas.
//! - El mismo hilo (y el mismo `Client`, con sus limitadores) lee el alijo y tasa en cola (spec 004
//!   research R4): un trabajo por vuelta; un price check del usuario pasa siempre delante de la cola.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ec_core::hotkeys::Chord;
use ec_items::Item;
use ec_trade::{
    AccountQuery, Client, Estimate, Mode, Query, SearchResult, TradeData, TradeError, UreqHttp, build_query,
};

/// Espera máxima a que el juego deje el objeto en el portapapeles.
const COPY_WAIT: Duration = Duration::from_millis(300);
/// Tras rendirse, se sigue vigilando un poco: si el juego escribe tarde, se restaura lo del usuario.
const LATE_COPY_WAIT: Duration = Duration::from_millis(700);
/// Una copia pedida hace más de esto ya no se envía (FR-002: solo justo tras la pulsación).
const COPY_MAX_DELAY: Duration = Duration::from_millis(250);
/// Una búsqueda idéntica dentro de este tiempo reutiliza el resultado sin preguntar al trade.
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(300);
/// Búsquedas recordadas como mucho (las más antiguas se olvidan).
const SEARCH_CACHE_MAX: usize = 64;
/// Sin price checks de únicos/raros durante este tiempo, se libera el índice de stats (RAM en reposo).
const DATA_IDLE: Duration = Duration::from_secs(600);

pub struct CopyRequest {
    pub chord: Chord,
    /// Momento de la pulsación.
    pub at: Instant,
}

pub enum TradeRequest {
    /// Construir la búsqueda por defecto y lanzarla.
    Price {
        seq: u64,
        item: Box<Item>,
        league: String,
        rates: HashMap<String, f64>,
    },
    /// Repetir con filtros/modo cambiados por el usuario.
    Search {
        seq: u64,
        query: Box<Query>,
        rates: HashMap<String, f64>,
    },
    /// Leer tus anuncios públicos (spec 004 US1). Cancela una lectura anterior.
    Stash {
        seq: u64,
        league: String,
        account: String,
    },
    /// Tasar en cola estos objetos: `(id del anuncio, JSON del objeto)` (FR-005). Sustituye a la cola anterior.
    Appraise {
        seq: u64,
        league: String,
        items: Vec<(String, serde_json::Value)>,
        rates: HashMap<String, f64>,
    },
    StopAppraise,
    /// Detener el plan de compras (fase 4c): quita de la cola los slots que faltan.
    StopPlan,
    /// Relee la sesión del alijo del disco (cifrada): tras guardarla, borrarla o el login.
    ReloadSession,
    /// Propuesta de mejora de la build (spec 006): con `appraise`, **una** búsqueda para tasarla; sin él,
    /// solo construye la URL del navegador (ninguna petición de búsqueda).
    Proposal {
        seq: u64,
        league: String,
        id: String,
        spec: Box<ec_build::trade_spec::TradeSpec>,
        appraise: bool,
        rates: HashMap<String, f64>,
    },
    /// Fase 4c: **una** búsqueda y una lectura con los mods de la propuesta y el presupuesto, para
    /// evaluar en la build los objetos que salen. `plan` = viene de la cola del plan de compras.
    RealItems {
        seq: u64,
        league: String,
        slot: String,
        spec: Box<ec_build::trade_spec::TradeSpec>,
        rates: HashMap<String, f64>,
        plan: bool,
    },
}

/// Resultado de una propuesta de mejora.
#[derive(Debug, Clone)]
pub struct ProposalTrade {
    pub id: String,
    /// URL de la búsqueda (para el navegador).
    pub url: String,
    /// Líneas sin stat en el trade.
    pub skipped: Vec<String>,
    /// `None` si solo se pidió la URL.
    pub price: Option<Result<(Option<Estimate>, u32), TradeError>>,
}

#[derive(Debug)]
pub enum CopyError {
    NotForeground,
    NoItem,
    NotAnItem,
    Send(String),
}

pub enum Reply {
    Copied(Result<Box<Item>, CopyError>),
    /// Búsqueda por defecto construida para la petición `seq`.
    Query(u64, Box<Query>),
    /// Resultado de la petición `seq`, con la búsqueda que lo produjo.
    Result(u64, Box<Query>, Result<SearchResult, TradeError>),
    /// La petición `seq` no llegó a buscar (p. ej. sin datos del trade).
    Failed(u64, TradeError),
    /// Alijo: anuncios leídos hasta ahora de `total`.
    StashProgress {
        seq: u64,
        read: usize,
        total: usize,
    },
    /// Alijo: un lote de anuncios (`result[]` de una lectura).
    StashListings(u64, Vec<serde_json::Value>),
    /// Alijo: un error en una búsqueda o lectura (la lectura sigue con lo demás).
    StashError(u64, String),
    /// Alijo: lectura terminada.
    StashDone(u64),
    /// Alijo: el trade obliga a esperar estos segundos antes de buscar (la app reintenta sola).
    StashWait(u64, u64),
    /// Tasación de un anuncio: `None` si no hubo anuncios comparables.
    Appraised {
        seq: u64,
        id: String,
        result: Result<Option<Estimate>, TradeError>,
        total: u32,
    },
    /// Espera por el límite del trade (la cola sigue después).
    Waiting(u64, u64),
    /// Propuesta de mejora (spec 006): URL y, si se pidió, su tasación.
    Proposal(u64, Box<ProposalTrade>),
    /// La propuesta no pudo construirse (sin datos del trade).
    ProposalFailed(u64, String, TradeError),
    /// Iconos por base de los anuncios recién leídos (spec 009): se guardan en la caché.
    BaseIcons(Vec<(String, String)>),
    /// Objetos reales para un slot (fase 4c): anuncios leídos o el error (incluida la espera).
    RealItems {
        seq: u64,
        slot: String,
        plan: bool,
        result: Result<SearchResult, TradeError>,
        skipped: Vec<String>,
    },
}

pub struct Worker {
    copy_tx: Sender<CopyRequest>,
    trade_tx: Sender<TradeRequest>,
    rx: Receiver<Reply>,
}

impl Worker {
    /// `trade_dir`: caché de stats y bloqueos; `samples_dir`: solo en depuración, guarda los objetos copiados.
    pub fn spawn(
        trade_dir: PathBuf,
        samples_dir: Option<PathBuf>,
        waker: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let (copy_tx, copy_rx) = mpsc::channel::<CopyRequest>();
        let (trade_tx, trade_rx) = mpsc::channel::<TradeRequest>();
        let (reply_tx, rx) = mpsc::channel::<Reply>();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(waker);
        let (tx2, w2) = (reply_tx.clone(), Arc::clone(&waker));
        std::thread::Builder::new()
            .name("pricecheck-copy".into())
            .spawn(move || {
                while let Ok(req) = copy_rx.recv() {
                    if req.at.elapsed() > COPY_MAX_DELAY {
                        tracing::info!("price check: copia descartada (llegó tarde)");
                        continue;
                    }
                    let _ = tx2.send(Reply::Copied(copy_item(&req.chord, samples_dir.as_deref())));
                    w2();
                }
            })
            .map_err(|e| tracing::error!(%e, "no se pudo iniciar el price check"))
            .ok()?;
        std::thread::Builder::new()
            .name("pricecheck-trade".into())
            .spawn(move || run_trade(&trade_rx, &reply_tx, &trade_dir, &*waker))
            .map_err(|e| tracing::error!(%e, "no se pudo iniciar el price check"))
            .ok()?;
        Some(Self {
            copy_tx,
            trade_tx,
            rx,
        })
    }

    pub fn copy(&self, chord: Chord) {
        let _ = self.copy_tx.send(CopyRequest {
            chord,
            at: Instant::now(),
        });
    }

    pub fn trade(&self, r: TradeRequest) {
        let _ = self.trade_tx.send(r);
    }

    pub fn try_recv(&self) -> Option<Reply> {
        self.rx.try_recv().ok()
    }
}

fn now_secs() -> u64 {
    u64::try_from(ec_core::time::Timestamp::now().0).unwrap_or(0)
}

/// Bloqueos del trade guardados en disco (que reiniciar la app no se salte un `Retry-After`).
fn load_blocks(dir: &Path) -> (u64, u64) {
    let text = std::fs::read_to_string(dir.join("limits.txt")).unwrap_or_default();
    let mut it = text.split_whitespace().map(|v| v.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn save_blocks(dir: &Path, b: (u64, u64)) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("limits.txt"), format!("{} {}", b.0, b.1));
}

/// Trabajo en cola del hilo de trade.
enum Job {
    /// Un slot del plan de compras (fase 4c).
    RealItems {
        seq: u64,
        league: String,
        slot: String,
        spec: Box<ec_build::trade_spec::TradeSpec>,
        rates: std::sync::Arc<HashMap<String, f64>>,
    },
    Fetch {
        seq: u64,
        query_id: String,
        ids: Vec<String>,
    },
    Appraise {
        seq: u64,
        league: String,
        id: String,
        item: serde_json::Value,
        rates: std::sync::Arc<HashMap<String, f64>>,
    },
}

struct Trade<'a> {
    client: Client<UreqHttp>,
    /// Resultados recientes por búsqueda (JSON de la consulta): repetirla no gasta peticiones.
    cache: HashMap<String, (Instant, SearchResult)>,
    data: Option<TradeData>,
    dir: &'a Path,
    tx: &'a Sender<Reply>,
    waker: &'a dyn Fn(),
}

impl Trade<'_> {
    fn reply(&self, r: Reply) {
        let _ = self.tx.send(r);
        (self.waker)();
    }

    fn persist(&self, before: (u64, u64)) {
        if self.client.blocks() != before {
            save_blocks(self.dir, self.client.blocks());
        }
    }

    /// Búsqueda con caché: la misma consulta en `SEARCH_CACHE_TTL` no envía nada al trade.
    fn search(&mut self, q: &Query, rates: &HashMap<String, f64>) -> Result<SearchResult, TradeError> {
        let key = format!("{}|{}", q.search_url(), q.to_json());
        if let Some((at, r)) = self.cache.get(&key)
            && at.elapsed() < SEARCH_CACHE_TTL
        {
            tracing::info!(base = %q.base, "price check: resultado reciente (sin petición)");
            return Ok(r.clone());
        }
        let r = search(&mut self.client, q, rates, self.dir);
        if let Ok(res) = &r {
            self.send_icons(res);
            self.cache.retain(|_, (at, _)| at.elapsed() < SEARCH_CACHE_TTL);
            if self.cache.len() >= SEARCH_CACHE_MAX
                && let Some(oldest) = self
                    .cache
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                self.cache.remove(&oldest);
            }
            self.cache.insert(key, (Instant::now(), res.clone()));
        }
        r
    }

    /// Búsqueda con el JSON ya hecho, con la misma caché que [`Trade::search`].
    fn search_body(
        &mut self,
        league: &str,
        body: &str,
        rates: &HashMap<String, f64>,
    ) -> Result<SearchResult, TradeError> {
        let key = format!("{league}|{body}");
        if let Some((at, r)) = self.cache.get(&key)
            && at.elapsed() < SEARCH_CACHE_TTL
        {
            tracing::info!("build: tasación reciente (sin petición)");
            return Ok(r.clone());
        }
        tracing::info!("build: búsqueda en el trade para tasar una propuesta");
        let before = self.client.blocks();
        let r = self
            .client
            .search_body(league, body, now_secs(), &|c| rates.get(c).copied());
        self.persist(before);
        if let Ok(res) = &r {
            self.send_icons(res);
            self.cache.retain(|_, (at, _)| at.elapsed() < SEARCH_CACHE_TTL);
            self.cache.insert(key, (Instant::now(), res.clone()));
        }
        r
    }

    /// Los iconos que ya traen los anuncios leídos (sin peticiones nuevas).
    fn send_icons(&self, res: &SearchResult) {
        let icons = ec_trade::base_icons(&res.listings.iter().map(|l| &l.item).collect::<Vec<_>>());
        if !icons.is_empty() {
            self.reply(Reply::BaseIcons(icons));
        }
    }

    fn proposal(
        &mut self,
        seq: u64,
        league: &str,
        id: String,
        spec: &ec_build::trade_spec::TradeSpec,
        appraise: bool,
        rates: &HashMap<String, f64>,
    ) {
        if let Err(e) = self.ensure_data() {
            self.reply(Reply::ProposalFailed(seq, id, e));
            return;
        }
        let Some(d) = &self.data else { return };
        let q = ec_build::trade_spec::to_query(spec, &d.index, league);
        tracing::debug!(consulta = %q.json, omitidas = ?q.skipped, "build: búsqueda de la propuesta");
        let price = appraise.then(|| {
            self.search_body(league, &q.json, rates).map(|res| {
                let prices: Vec<Option<f64>> = res.listings.iter().map(|l| l.value_ex).collect();
                (ec_trade::estimate(&prices), res.total)
            })
        });
        self.reply(Reply::Proposal(
            seq,
            Box::new(ProposalTrade {
                id,
                url: q.url,
                skipped: q.skipped,
                price,
            }),
        ));
    }

    fn real_items(
        &mut self,
        seq: u64,
        league: &str,
        slot: String,
        spec: &ec_build::trade_spec::TradeSpec,
        rates: &HashMap<String, f64>,
        plan: bool,
    ) {
        if let Err(e) = self.ensure_data() {
            self.reply(Reply::RealItems {
                seq,
                slot,
                plan,
                result: Err(e),
                skipped: Vec::new(),
            });
            return;
        }
        let Some(d) = &self.data else { return };
        let q = ec_build::trade_spec::to_query(spec, &d.index, league);
        tracing::debug!(consulta = %q.json, "build: búsqueda de objetos reales");
        let result = self.search_body(league, &q.json, rates);
        self.reply(Reply::RealItems {
            seq,
            slot,
            plan,
            result,
            skipped: q.skipped,
        });
    }

    fn ensure_data(&mut self) -> Result<(), TradeError> {
        if self.data.is_none() {
            let before = self.client.blocks();
            let loaded = self.client.trade_data(self.dir, now_secs());
            self.persist(before);
            self.data = Some(loaded?);
        }
        Ok(())
    }

    fn price(&mut self, seq: u64, mut item: Box<Item>, league: &str, rates: &HashMap<String, f64>) {
        if let Err(e) = self.ensure_data() {
            self.reply(Reply::Failed(seq, e));
            return;
        }
        let Some(d) = &self.data else { return };
        // Los mágicos llevan afijos en el nombre: el trade busca por la base.
        if matches!(item.rarity, ec_items::Rarity::Magic | ec_items::Rarity::Normal)
            && let Some(base) = d.bases.resolve(&item.base)
        {
            base.clone_into(&mut item.base);
        }
        let q = build_query(&item, &d.index, league, Mode::Quick);
        self.reply(Reply::Query(seq, Box::new(q.clone())));
        let r = self.search(&q, rates);
        self.reply(Reply::Result(seq, Box::new(q), r));
    }

    /// Búsquedas del alijo (pocas; aquí sí se espera al límite) y los lotes de lectura a la cola.
    fn stash(&mut self, seq: u64, league: &str, account: &str, jobs: &mut VecDeque<Job>) {
        let mut errors = Vec::new();
        let mut long_wait: Option<u64> = None;
        let base = AccountQuery::new(league, account);
        let client = &mut self.client;
        let dir = self.dir;
        let mut search = |q: &AccountQuery| loop {
            let before = client.blocks();
            let r = client.search_ids(q, now_secs());
            if client.blocks() != before {
                save_blocks(dir, client.blocks());
            }
            match r {
                Ok(ids) => {
                    tracing::info!(total = ids.total, categoria = ?q.category, "alijo: búsqueda");
                    return Some((ids.total, ids));
                }
                Err(TradeError::Wait(w)) if w <= 60 => std::thread::sleep(Duration::from_secs(w.max(1))),
                Err(TradeError::Wait(w)) => {
                    long_wait = Some(long_wait.map_or(w, |x| x.max(w)));
                    return None;
                }
                Err(e) => {
                    errors.push(e.to_string());
                    return None;
                }
            }
        };
        let found = ec_stash::plan_searches(&base, &mut search);
        if let Some(w) = long_wait {
            // Una espera larga anula la lectura: sería incompleta. Se repite entera al terminar la espera.
            tracing::info!(espera = w, "alijo: límite del trade, se reintenta solo");
            self.reply(Reply::StashWait(seq, w));
            return;
        }
        let total: usize = found.iter().map(|f| f.ids.len()).sum();
        self.reply(Reply::StashProgress { seq, read: 0, total });
        for f in found {
            for chunk in f.ids.chunks(ec_trade::client::FETCH_COUNT) {
                jobs.push_back(Job::Fetch {
                    seq,
                    query_id: f.query_id.clone(),
                    ids: chunk.to_vec(),
                });
            }
        }
        for e in errors {
            self.reply(Reply::StashError(seq, e));
        }
        if total == 0 {
            self.reply(Reply::StashDone(seq));
        }
    }

    /// Un trabajo de la cola. `Err(espera)` si el límite obliga a esperar (no se ha enviado nada).
    fn run_job(&mut self, job: &Job) -> Result<(), u64> {
        match job {
            Job::RealItems {
                seq,
                league,
                slot,
                spec,
                rates,
            } => {
                if let Err(e) = self.ensure_data() {
                    if let TradeError::Wait(w) = e {
                        return Err(w);
                    }
                    self.reply(Reply::RealItems {
                        seq: *seq,
                        slot: slot.clone(),
                        plan: true,
                        result: Err(e),
                        skipped: Vec::new(),
                    });
                    return Ok(());
                }
                let Some(d) = &self.data else { return Ok(()) };
                let q = ec_build::trade_spec::to_query(spec, &d.index, league);
                let result = self.search_body(league, &q.json, rates);
                if let Err(TradeError::Wait(w)) = result {
                    return Err(w);
                }
                self.reply(Reply::RealItems {
                    seq: *seq,
                    slot: slot.clone(),
                    plan: true,
                    result,
                    skipped: q.skipped,
                });
            }
            Job::Fetch { seq, query_id, ids } => {
                let before = self.client.blocks();
                let r = self.client.fetch_own(query_id, ids, now_secs());
                self.persist(before);
                match r {
                    Err(TradeError::Wait(w)) => return Err(w),
                    Ok(body) => {
                        let results = serde_json::from_str::<serde_json::Value>(&body)
                            .ok()
                            .and_then(|v| v["result"].as_array().cloned())
                            .unwrap_or_default();
                        self.reply(Reply::StashListings(*seq, results));
                    }
                    Err(e) => self.reply(Reply::StashError(*seq, e.to_string())),
                }
            }
            Job::Appraise {
                seq,
                league,
                id,
                item,
                rates,
            } => {
                if let Err(e) = self.ensure_data() {
                    if let TradeError::Wait(w) = e {
                        return Err(w);
                    }
                    self.reply(Reply::Appraised {
                        seq: *seq,
                        id: id.clone(),
                        result: Err(e),
                        total: 0,
                    });
                    return Ok(());
                }
                let Some(d) = &self.data else { return Ok(()) };
                let parsed = ec_trade::listed_to_item(item);
                let q = build_query(&parsed, &d.index, league, Mode::Quick);
                // Sin comprobar antes el límite: una búsqueda repetida sale de la caché sin esperar.
                let r = self.search(&q, rates);
                if let Err(TradeError::Wait(w)) = r {
                    return Err(w);
                }
                let total = r.as_ref().map_or(0, |x| x.total);
                let result = r.map(|res| {
                    let prices: Vec<Option<f64>> = res.listings.iter().map(|l| l.value_ex).collect();
                    ec_trade::estimate(&prices)
                });
                self.reply(Reply::Appraised {
                    seq: *seq,
                    id: id.clone(),
                    result,
                    total,
                });
            }
        }
        Ok(())
    }
}

/// Sesión del trade guardada, cifrada con DPAPI (solo tu usuario de Windows en este equipo la abre).
pub fn session_path(trade_dir: &Path) -> PathBuf {
    trade_dir.join("session.dpapi")
}

// Bucle de mensajes y cola en un solo sitio: partirlo obligaría a pasar todo su estado de un lado a otro.
#[allow(clippy::too_many_lines)]
fn run_trade(rx: &Receiver<TradeRequest>, tx: &Sender<Reply>, trade_dir: &Path, waker: &dyn Fn()) {
    let mut client = Client::new(UreqHttp::new());
    // La sesión (si la guardaste) solo se descifra aquí, en memoria; nunca se registra.
    client.set_session(ec_win::secret::load(&session_path(trade_dir)));
    let (search_until, fetch_until) = load_blocks(trade_dir);
    client.restore_blocks(search_until, fetch_until);
    let mut t = Trade {
        client,
        cache: HashMap::new(),
        data: None,
        dir: trade_dir,
        tx,
        waker,
    };
    let mut jobs: VecDeque<Job> = VecDeque::new();
    let mut wait_until: Option<Instant> = None;
    // Lecturas pendientes por alijo, para avisar del final.
    let mut fetch_left: HashMap<u64, (usize, usize)> = HashMap::new();
    loop {
        let mut msgs = Vec::new();
        let first = if jobs.is_empty() {
            rx.recv_timeout(DATA_IDLE)
        } else {
            let d = wait_until.map_or(Duration::ZERO, |w| w.saturating_duration_since(Instant::now()));
            rx.recv_timeout(d)
        };
        match first {
            Ok(m) => msgs.push(m),
            Err(RecvTimeoutError::Timeout) => {
                if jobs.is_empty() && t.data.take().is_some() {
                    tracing::debug!("price check: índice de stats liberado");
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(m) = rx.try_recv() {
            msgs.push(m);
        }
        // Varias búsquedas seguidas: solo cuenta la última. Lo del alijo se procesa todo, en orden.
        let mut latest = None;
        for m in msgs {
            match m {
                TradeRequest::Price { .. } | TradeRequest::Search { .. } => latest = Some(m),
                TradeRequest::Stash { seq, league, account } => {
                    // Una lectura nueva sustituye a la anterior y a su cola de tasación.
                    jobs.clear();
                    fetch_left.clear();
                    t.stash(seq, &league, &account, &mut jobs);
                    let n = jobs.iter().filter(|j| matches!(j, Job::Fetch { .. })).count();
                    if n > 0 {
                        fetch_left.insert(seq, (n, 0));
                    }
                }
                TradeRequest::Appraise {
                    seq,
                    league,
                    items,
                    rates,
                } => {
                    jobs.retain(|j| !matches!(j, Job::Appraise { .. }));
                    let rates = std::sync::Arc::new(rates);
                    jobs.extend(items.into_iter().map(|(id, item)| Job::Appraise {
                        seq,
                        league: league.clone(),
                        id,
                        item,
                        rates: std::sync::Arc::clone(&rates),
                    }));
                }
                TradeRequest::StopAppraise => jobs.retain(|j| !matches!(j, Job::Appraise { .. })),
                TradeRequest::StopPlan => jobs.retain(|j| !matches!(j, Job::RealItems { .. })),
                TradeRequest::ReloadSession => {
                    t.client.set_session(ec_win::secret::load(&session_path(t.dir)));
                }
                // Pulsación del usuario: se atiende ya, delante de la cola (una búsqueda como mucho).
                TradeRequest::Proposal {
                    seq,
                    league,
                    id,
                    spec,
                    appraise,
                    rates,
                } => t.proposal(seq, &league, id, &spec, appraise, &rates),
                TradeRequest::RealItems {
                    seq,
                    league,
                    slot,
                    spec,
                    rates,
                    plan,
                } => {
                    if plan {
                        // El plan de compras va a la cola: un slot por vuelta, con sus esperas.
                        jobs.push_back(Job::RealItems {
                            seq,
                            league,
                            slot,
                            spec,
                            rates: std::sync::Arc::new(rates),
                        });
                    } else {
                        t.real_items(seq, &league, slot, &spec, &rates, false);
                    }
                }
            }
        }
        match latest {
            Some(TradeRequest::Price {
                seq,
                item,
                league,
                rates,
            }) => t.price(seq, item, &league, &rates),
            Some(TradeRequest::Search { seq, query, rates }) => {
                let r = t.search(&query, &rates);
                t.reply(Reply::Result(seq, query, r));
            }
            _ => {}
        }
        if wait_until.is_some_and(|w| Instant::now() < w) {
            continue;
        }
        wait_until = None;
        let Some(job) = jobs.pop_front() else { continue };
        match t.run_job(&job) {
            Err(w) => {
                let (Job::Appraise { seq, .. } | Job::Fetch { seq, .. } | Job::RealItems { seq, .. }) = &job;
                t.reply(Reply::Waiting(*seq, w));
                wait_until = Some(Instant::now() + Duration::from_secs(w.max(1)));
                jobs.push_front(job);
            }
            Ok(()) => {
                if let Job::Fetch { seq, ids, .. } = &job
                    && let Some((left, read)) = fetch_left.get_mut(seq)
                {
                    *left -= 1;
                    *read += ids.len();
                    let total = *read
                        + jobs
                            .iter()
                            .filter_map(|j| match j {
                                Job::Fetch { ids, .. } => Some(ids.len()),
                                Job::Appraise { .. } | Job::RealItems { .. } => None,
                            })
                            .sum::<usize>();
                    t.reply(Reply::StashProgress {
                        seq: *seq,
                        read: *read,
                        total,
                    });
                    if *left == 0 {
                        fetch_left.remove(seq);
                        t.reply(Reply::StashDone(*seq));
                    }
                }
            }
        }
    }
}

fn search(
    client: &mut Client<UreqHttp>,
    q: &Query,
    rates: &HashMap<String, f64>,
    trade_dir: &Path,
) -> Result<SearchResult, TradeError> {
    let active: Vec<String> = q
        .filters
        .iter()
        .filter(|f| f.enabled)
        .map(|f| format!("{}≥{}", f.label, f.min.unwrap_or(0.0)))
        .collect();
    tracing::info!(base = %q.base, unico = q.name.is_some(), modo = ?q.mode, filtros = ?active, "price check: búsqueda");
    tracing::debug!(consulta = %q.to_json(), "price check: consulta");
    let before = client.blocks();
    let r = client.search(q, now_secs(), &|c| rates.get(c).copied());
    if client.blocks() != before {
        save_blocks(trade_dir, client.blocks());
    }
    match &r {
        Ok(res) => tracing::info!(
            total = res.total,
            anuncios = res.listings.len(),
            "price check: búsqueda en el trade"
        ),
        Err(e) => tracing::info!(%e, "price check: búsqueda no completada"),
    }
    r
}

/// Deja el portapapeles como estaba antes de la copia: su texto o, si no había texto, vacío (que el
/// objeto copiado no se quede ahí).
fn restore_clipboard(previous: Option<&str>) {
    let r = match previous {
        Some(prev) => ec_win::clipboard::write_text(prev),
        None => ec_win::clipboard::clear(),
    };
    if let Err(e) = r {
        tracing::warn!(%e, "no se pudo restaurar el portapapeles");
    }
}

/// Copia el objeto bajo el cursor: **una** combinación de copia y nada más (FR-002), y deja el
/// portapapeles como estaba (FR-003; si tenía algo que no era texto, queda vacío).
fn copy_item(chord: &Chord, samples_dir: Option<&Path>) -> Result<Box<Item>, CopyError> {
    if !ec_win::game_window::poe2_is_foreground() {
        return Err(CopyError::NotForeground);
    }
    let previous = ec_win::clipboard::read_text();
    let seq = ec_win::clipboard::sequence_number();
    ec_win::input::send_chord(chord).map_err(CopyError::Send)?;
    let start = Instant::now();
    while ec_win::clipboard::sequence_number() == seq && start.elapsed() < COPY_WAIT {
        std::thread::sleep(Duration::from_millis(15));
    }
    if ec_win::clipboard::sequence_number() == seq {
        // El juego aún podría escribir tarde: si lo hace, se deshace para no pisar lo del usuario.
        while ec_win::clipboard::sequence_number() == seq && start.elapsed() < COPY_WAIT + LATE_COPY_WAIT {
            std::thread::sleep(Duration::from_millis(25));
        }
        if ec_win::clipboard::sequence_number() != seq {
            restore_clipboard(previous.as_deref());
        }
        return Err(CopyError::NoItem);
    }
    let text = ec_win::clipboard::read_text();
    restore_clipboard(previous.as_deref());
    let text = text.ok_or(CopyError::NoItem)?;
    let item = ec_items::parse(&text).map_err(|_| CopyError::NotAnItem)?;
    if let Some(dir) = samples_dir {
        // Solo en depuración y solo si era un objeto: ejemplos reales para los tests del parser.
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(
            dir.join(format!("{}.txt", ec_core::time::Timestamp::now().0)),
            &text,
        );
    }
    Ok(Box::new(item))
}
