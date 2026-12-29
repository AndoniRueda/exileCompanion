//! Hilos de trabajo del price check (spec 003, research R1/R4).
//!
//! - **Copia** en un hilo propio: nunca espera detrás de una búsqueda lenta. Una petición de copia que
//!   lleve más de 250 ms esperando se descarta (la combinación de copia solo sale justo tras la pulsación).
//! - **Trade** en otro hilo: búsquedas de una en una; si se acumulan, solo se hace la última. Cada
//!   respuesta lleva el número de la petición para que la UI ignore las atrasadas.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ec_core::hotkeys::Chord;
use ec_items::Item;
use ec_trade::{Client, Mode, Query, SearchResult, TradeData, TradeError, UreqHttp, build_query};

/// Espera máxima a que el juego deje el objeto en el portapapeles.
const COPY_WAIT: Duration = Duration::from_millis(300);
/// Tras rendirse, se sigue vigilando un poco: si el juego escribe tarde, se restaura lo del usuario.
const LATE_COPY_WAIT: Duration = Duration::from_millis(700);
/// Una copia pedida hace más de esto ya no se envía (FR-002: solo justo tras la pulsación).
const COPY_MAX_DELAY: Duration = Duration::from_millis(250);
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

fn run_trade(rx: &Receiver<TradeRequest>, tx: &Sender<Reply>, trade_dir: &Path, waker: &dyn Fn()) {
    let mut client = Client::new(UreqHttp::new());
    let (search_until, fetch_until) = load_blocks(trade_dir);
    client.restore_blocks(search_until, fetch_until);
    let mut data: Option<TradeData> = None;
    let reply = |r: Reply| {
        let _ = tx.send(r);
        waker();
    };
    loop {
        let mut req = match rx.recv_timeout(DATA_IDLE) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                if data.take().is_some() {
                    tracing::debug!("price check: índice de stats liberado");
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Si se han acumulado peticiones (varios clics seguidos), solo cuenta la última.
        while let Ok(newer) = rx.try_recv() {
            req = newer;
        }
        match req {
            TradeRequest::Price {
                seq,
                mut item,
                league,
                rates,
            } => {
                if data.is_none() {
                    let before = client.blocks();
                    let loaded = client.trade_data(trade_dir, now_secs());
                    if client.blocks() != before {
                        save_blocks(trade_dir, client.blocks());
                    }
                    match loaded {
                        Ok(d) => data = Some(d),
                        Err(e) => {
                            reply(Reply::Failed(seq, e));
                            continue;
                        }
                    }
                }
                let Some(d) = &data else { continue };
                // Los mágicos llevan afijos en el nombre: el trade busca por la base.
                if matches!(item.rarity, ec_items::Rarity::Magic | ec_items::Rarity::Normal)
                    && let Some(base) = d.bases.resolve(&item.base)
                {
                    base.clone_into(&mut item.base);
                }
                let q = build_query(&item, &d.index, &league, Mode::Quick);
                reply(Reply::Query(seq, Box::new(q.clone())));
                let r = search(&mut client, &q, &rates, trade_dir);
                reply(Reply::Result(seq, Box::new(q), r));
            }
            TradeRequest::Search { seq, query, rates } => {
                let r = search(&mut client, &query, &rates, trade_dir);
                reply(Reply::Result(seq, query, r));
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
