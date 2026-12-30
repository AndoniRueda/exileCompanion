//! Iconos oficiales de los objetos: descarga bajo demanda, caché en disco y decodificación fuera del hilo
//! de la UI (spec 002 FR-010..FR-013, contracts/icons.md).

pub mod decode;
pub mod disk;
pub mod url;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub use decode::{DecodeError, MAX_SIDE, Rgba};
pub use url::{file_name, is_allowed};

/// Descargas simultáneas como máximo (FR-012).
pub const MAX_WORKERS: usize = 4;
/// Tamaño máximo de una respuesta.
pub const MAX_BYTES: usize = 512 * 1024;
/// Un hilo sin trabajo durante este tiempo termina (0 hilos en reposo).
const IDLE_EXIT: Duration = Duration::from_secs(5);
/// Peticiones en cola sin renovar durante este tiempo se descartan (scroll rápido).
const STALE_REQUEST: Duration = Duration::from_secs(2);
/// Pausa máxima por `Retry-After`.
const MAX_PAUSE: Duration = Duration::from_secs(600);
/// Pausa si la fuente pide esperar sin decir cuánto.
const DEFAULT_PAUSE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconImage {
    pub url: String,
    pub image: Rgba,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconEvent {
    Ready(IconImage),
    Failed { url: String, retry_allowed: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Sin conexión, timeout, TLS…
    Network,
    Status {
        code: u16,
        retry_after: Option<u64>,
    },
    TooLarge,
}

/// Descargador inyectable (los tests no usan la red).
pub trait Fetcher: Send + Sync + 'static {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError>;
}

/// Descargador real con `ureq` (TLS del sistema, User-Agent genérico).
pub struct UreqFetcher {
    agent: ureq::Agent,
}

impl Default for UreqFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqFetcher {
    #[must_use]
    pub fn new() -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .user_agent(concat!("exileCompanion/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .max_redirects(0)
            .tls_config(tls)
            .build();
        Self { agent: config.into() }
    }
}

impl Fetcher for UreqFetcher {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError> {
        let mut resp = self.agent.get(url).call().map_err(|_| FetchError::Network)?;
        let code = resp.status().as_u16();
        if !(200..300).contains(&code) {
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok());
            return Err(FetchError::Status { code, retry_after });
        }
        resp.body_mut()
            .with_config()
            .limit(max_bytes as u64)
            .read_to_vec()
            .map_err(|e| match e {
                ureq::Error::BodyExceedsLimit(_) => FetchError::TooLarge,
                _ => FetchError::Network,
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Queued,
    Loading,
    Failed { retry_allowed: bool },
}

#[derive(Default)]
struct State {
    queue: VecDeque<(String, Instant)>,
    status: HashMap<String, Status>,
    /// URLs que ya gastaron su reintento de la sesión.
    retried: HashSet<String>,
    workers: usize,
    paused_until: Option<Instant>,
    shutdown: bool,
}

struct Inner {
    dir: PathBuf,
    fetcher: Box<dyn Fetcher>,
    state: Mutex<State>,
    cv: Condvar,
    out: Mutex<Vec<IconEvent>>,
    waker: Box<dyn Fn() + Send + Sync>,
    /// Lado máximo de las imágenes decodificadas.
    max_side: usize,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Entrega un resultado. Solo despierta a la UI si no había nada pendiente: un repintado ya pedido
    /// recogerá todo el lote (un `waker` por lote).
    fn emit(&self, ev: IconEvent) {
        let was_empty = {
            let mut out = self.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let e = out.is_empty();
            out.push(ev);
            e
        };
        if was_empty {
            (self.waker)();
        }
    }
}

/// Resultado de `load_blocking`.
#[derive(Debug)]
pub enum Loaded {
    /// Del disco (sin red).
    Disk(Rgba),
    /// Descargado ahora (y guardado en disco).
    Fetched(Rgba),
    /// URL no permitida, error de red o imagen no válida.
    Failed,
}

/// Icono de forma síncrona, para hilos de trabajo (spec 005): del disco si está; si no, se descarga
/// (solo de los hosts permitidos), se guarda y se decodifica hasta `max_side`. Quien llama espacia las
/// descargas.
pub fn load_blocking(dir: &std::path::Path, fetcher: &dyn Fetcher, url: &str, max_side: usize) -> Loaded {
    let (Some(name), Some(ext)) = (file_name(url), url::ext_of(url)) else {
        return Loaded::Failed;
    };
    if let Ok(Some(bytes)) = disk::read(dir, &name)
        && let Ok(img) = decode::decode_max(&bytes, ext, max_side)
    {
        return Loaded::Disk(img);
    }
    if !is_allowed(url) {
        return Loaded::Failed;
    }
    match fetcher.get(url, MAX_BYTES) {
        Ok(bytes) => match decode::decode_max(&bytes, ext, max_side) {
            Ok(img) => {
                let _ = disk::write(dir, &name, &bytes);
                Loaded::Fetched(img)
            }
            Err(_) => Loaded::Failed,
        },
        Err(_) => Loaded::Failed,
    }
}

/// Servicio de iconos. Clonarlo comparte el mismo estado.
#[derive(Clone)]
pub struct IconService {
    inner: Arc<Inner>,
}

enum Outcome {
    Ready(Rgba),
    Failed { retryable: bool },
    Pause(Duration),
}

impl IconService {
    /// `dir` = carpeta de iconos. No lanza hilos ni toca la red al crearse.
    pub fn new(dir: PathBuf, waker: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_fetcher(dir, UreqFetcher::new(), waker)
    }

    pub fn with_fetcher(
        dir: PathBuf,
        fetcher: impl Fetcher,
        waker: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir,
                fetcher: Box::new(fetcher),
                state: Mutex::new(State::default()),
                cv: Condvar::new(),
                out: Mutex::new(Vec::new()),
                waker: Box::new(waker),
                max_side: decode::MAX_SIDE,
            }),
        }
    }

    /// Como `new`, para iconos que se dibujan grandes: se decodifican hasta `decode::LARGE_SIDE`.
    pub fn new_large(dir: PathBuf, waker: impl Fn() + Send + Sync + 'static) -> Self {
        let mut s = Self::new(dir, waker);
        if let Some(inner) = Arc::get_mut(&mut s.inner) {
            inner.max_side = decode::LARGE_SIDE;
        }
        s
    }

    /// Pide un icono (idempotente). Lo pedido más recientemente va primero. `false` si la URL no está permitida.
    #[allow(clippy::must_use_candidate)] // la UI puede ignorar si la URL estaba permitida
    pub fn request(&self, url: &str) -> bool {
        if !is_allowed(url) {
            return false;
        }
        let now = Instant::now();
        let mut st = self.inner.lock();
        if st.shutdown {
            return true;
        }
        match st.status.get(url).copied() {
            Some(Status::Loading | Status::Failed { retry_allowed: false }) => return true,
            Some(Status::Queued) => {
                if let Some(pos) = st.queue.iter().position(|(u, _)| u == url) {
                    st.queue.remove(pos);
                }
            }
            Some(Status::Failed { retry_allowed: true }) => {
                st.retried.insert(url.to_owned());
            }
            None => {}
        }
        st.status.insert(url.to_owned(), Status::Queued);
        st.queue.push_front((url.to_owned(), now));
        if st.workers < MAX_WORKERS && st.workers < st.queue.len() {
            st.workers += 1;
            let inner = Arc::clone(&self.inner);
            let spawned = std::thread::Builder::new()
                .name("icons".into())
                .spawn(move || worker(&inner));
            if spawned.is_err() {
                st.workers -= 1;
            }
        }
        drop(st);
        self.inner.cv.notify_one();
        true
    }

    /// Resultados listos desde la última llamada (no bloquea).
    #[must_use]
    pub fn drain(&self) -> Vec<IconEvent> {
        std::mem::take(
            &mut *self
                .inner
                .out
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// Hilos vivos (para tests y diagnóstico).
    #[must_use]
    pub fn workers(&self) -> usize {
        self.inner.lock().workers
    }

    pub fn shutdown(&self) {
        self.inner.lock().shutdown = true;
        self.inner.cv.notify_all();
    }
}

fn worker(inner: &Inner) {
    loop {
        let url = {
            let mut st = inner.lock();
            loop {
                if st.shutdown {
                    st.workers -= 1;
                    return;
                }
                let now = Instant::now();
                if let Some(until) = st.paused_until {
                    if until > now {
                        st = inner
                            .cv
                            .wait_timeout(st, until - now)
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .0;
                        continue;
                    }
                    st.paused_until = None;
                }
                // Descarta lo que lleva tiempo sin pedirse (ya no está en pantalla).
                while let Some((u, _)) = st
                    .queue
                    .back()
                    .filter(|(_, t)| now.duration_since(*t) > STALE_REQUEST)
                    .cloned()
                {
                    st.queue.pop_back();
                    st.status.remove(&u);
                }
                if let Some((u, _)) = st.queue.pop_front() {
                    st.status.insert(u.clone(), Status::Loading);
                    break u;
                }
                let (g, timeout) = inner
                    .cv
                    .wait_timeout(st, IDLE_EXIT)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                st = g;
                if timeout.timed_out() && st.queue.is_empty() {
                    st.workers -= 1;
                    return;
                }
            }
        };
        let outcome = load(inner, &url);
        let mut st = inner.lock();
        match outcome {
            Outcome::Ready(image) => {
                st.status.remove(&url);
                drop(st);
                inner.emit(IconEvent::Ready(IconImage { url, image }));
            }
            Outcome::Failed { retryable } => {
                let retry_allowed = retryable && !st.retried.contains(&url);
                st.status.insert(url.clone(), Status::Failed { retry_allowed });
                drop(st);
                inner.emit(IconEvent::Failed { url, retry_allowed });
            }
            Outcome::Pause(d) => {
                tracing::info!(secs = d.as_secs(), "iconos: la fuente pide esperar");
                st.paused_until = Some(Instant::now() + d);
                st.status.insert(url.clone(), Status::Queued);
                st.queue.push_front((url, Instant::now() + d));
            }
        }
    }
}

fn load(inner: &Inner, url: &str) -> Outcome {
    let (Some(name), Some(ext)) = (file_name(url), url::ext_of(url)) else {
        return Outcome::Failed { retryable: false };
    };
    match disk::read(&inner.dir, &name) {
        Ok(Some(bytes)) => match decode::decode_max(&bytes, ext, inner.max_side) {
            Ok(img) => return Outcome::Ready(img),
            Err(e) => {
                tracing::warn!(%e, file = %name, "icono en disco no válido: se descarga de nuevo");
                disk::remove(&inner.dir, &name);
            }
        },
        Ok(None) => {}
        Err(e) => tracing::warn!(%e, file = %name, "no se pudo leer el icono"),
    }
    match inner.fetcher.get(url, MAX_BYTES) {
        Ok(bytes) => match decode::decode_max(&bytes, ext, inner.max_side) {
            Ok(img) => {
                if let Err(e) = disk::write(&inner.dir, &name, &bytes) {
                    tracing::warn!(%e, "no se pudo guardar el icono");
                }
                Outcome::Ready(img)
            }
            Err(e) => {
                tracing::warn!(%e, file = %name, "icono descargado no válido");
                Outcome::Failed { retryable: false }
            }
        },
        Err(FetchError::Status {
            code: 429 | 503,
            retry_after,
        }) => Outcome::Pause(retry_after.map_or(DEFAULT_PAUSE, |s| Duration::from_secs(s).min(MAX_PAUSE))),
        Err(FetchError::Status { code, .. }) if code >= 500 => Outcome::Failed { retryable: true },
        Err(FetchError::Network) => Outcome::Failed { retryable: true },
        Err(FetchError::Status { .. } | FetchError::TooLarge) => Outcome::Failed { retryable: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PNG: &[u8] = include_bytes!("../tests/fixtures/icon.png");
    const WEBP: &[u8] = include_bytes!("../tests/fixtures/icon.webp");
    const U1: &str = "https://web.poecdn.com/gen/image/a/b/One.png";
    const U2: &str = "https://assets.poe.ninja/poe2/items/two.webp";

    /// Respuestas programadas por URL; cuenta llamadas y concurrencia máxima.
    type Responses = Arc<Mutex<HashMap<String, VecDeque<Result<Vec<u8>, FetchError>>>>>;

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<AtomicUsize>,
        in_flight: Arc<AtomicUsize>,
        max_in_flight: Arc<AtomicUsize>,
        responses: Responses,
        delay: Duration,
    }

    impl Fake {
        fn respond(&self, url: &str, r: Result<Vec<u8>, FetchError>) {
            self.responses
                .lock()
                .unwrap()
                .entry(url.into())
                .or_default()
                .push_back(r);
        }
    }

    impl Fetcher for Fake {
        fn get(&self, url: &str, _max: usize) -> Result<Vec<u8>, FetchError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let n = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            let next = self
                .responses
                .lock()
                .unwrap()
                .get_mut(url)
                .and_then(VecDeque::pop_front);
            next.unwrap_or(Err(FetchError::Status {
                code: 404,
                retry_after: None,
            }))
        }
    }

    fn wait_events(svc: &IconService, n: usize) -> Vec<IconEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut all = Vec::new();
        while all.len() < n && Instant::now() < deadline {
            all.extend(svc.drain());
            std::thread::sleep(Duration::from_millis(5));
        }
        all
    }

    fn service(fake: &Fake) -> (IconService, tempfile::TempDir, Arc<AtomicUsize>) {
        let tmp = tempfile::tempdir().unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = Arc::clone(&wakes);
        let svc = IconService::with_fetcher(tmp.path().join("icons"), fake.clone(), move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        (svc, tmp, wakes)
    }

    #[test]
    fn downloads_once_then_serves_from_disk() {
        let fake = Fake::default();
        fake.respond(U1, Ok(PNG.to_vec()));
        let (svc, tmp, wakes) = service(&fake);
        assert!(svc.request(U1));
        let ev = wait_events(&svc, 1);
        assert!(matches!(&ev[..], [IconEvent::Ready(i)] if i.url == U1 && i.image.size == [47, 47]));
        assert!(wakes.load(Ordering::SeqCst) >= 1);
        assert!(tmp.path().join("icons").join(file_name(U1).unwrap()).is_file());
        // La UI libera la textura y lo vuelve a pedir: sale de disco, sin red.
        svc.request(U1);
        let ev = wait_events(&svc, 1);
        assert!(matches!(&ev[..], [IconEvent::Ready(_)]));
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn rejects_urls_outside_allow_list_without_network() {
        let fake = Fake::default();
        let (svc, _tmp, _) = service(&fake);
        assert!(!svc.request("https://example.com/x.png"));
        assert_eq!(svc.workers(), 0);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn network_errors_retry_once_per_session() {
        let fake = Fake::default();
        let (svc, _tmp, _) = service(&fake);
        fake.respond(U1, Err(FetchError::Network));
        fake.respond(U1, Err(FetchError::Network));
        svc.request(U1);
        assert_eq!(
            wait_events(&svc, 1),
            vec![IconEvent::Failed {
                url: U1.into(),
                retry_allowed: true
            }]
        );
        svc.request(U1);
        assert_eq!(
            wait_events(&svc, 1),
            vec![IconEvent::Failed {
                url: U1.into(),
                retry_allowed: false
            }]
        );
        svc.request(U1);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(svc.drain(), vec![]);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn not_found_and_bad_data_are_final() {
        let fake = Fake::default();
        let (svc, _tmp, _) = service(&fake);
        fake.respond(U2, Ok(b"garbage".to_vec()));
        svc.request(U1); // 404 por defecto
        svc.request(U2);
        let ev = wait_events(&svc, 2);
        assert_eq!(ev.len(), 2);
        assert!(ev.iter().all(|e| matches!(
            e,
            IconEvent::Failed {
                retry_allowed: false,
                ..
            }
        )));
        svc.request(U1);
        svc.request(U2);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn at_most_four_downloads_in_flight() {
        let fake = Fake {
            delay: Duration::from_millis(60),
            ..Fake::default()
        };
        let (svc, _tmp, _) = service(&fake);
        let urls: Vec<String> = (0..12)
            .map(|i| format!("https://assets.poe.ninja/poe2/items/i{i}.webp"))
            .collect();
        for u in &urls {
            fake.respond(u, Ok(WEBP.to_vec()));
            svc.request(u);
        }
        assert!(svc.workers() <= MAX_WORKERS);
        let ev = wait_events(&svc, 12);
        assert_eq!(ev.len(), 12);
        assert!(fake.max_in_flight.load(Ordering::SeqCst) <= MAX_WORKERS);
        assert!(
            fake.max_in_flight.load(Ordering::SeqCst) >= 2,
            "descarga en paralelo"
        );
    }

    #[test]
    fn retry_after_pauses_the_queue() {
        let fake = Fake::default();
        let (svc, _tmp, _) = service(&fake);
        fake.respond(
            U1,
            Err(FetchError::Status {
                code: 429,
                retry_after: Some(1),
            }),
        );
        fake.respond(U1, Ok(PNG.to_vec()));
        let t0 = Instant::now();
        svc.request(U1);
        let ev = wait_events(&svc, 1);
        assert!(
            matches!(&ev[..], [IconEvent::Ready(_)]),
            "no cuenta como fallo: {ev:?}"
        );
        assert!(t0.elapsed() >= Duration::from_millis(900));
    }

    #[test]
    fn workers_exit_when_idle() {
        let fake = Fake::default();
        fake.respond(U1, Ok(PNG.to_vec()));
        let (svc, _tmp, _) = service(&fake);
        svc.request(U1);
        wait_events(&svc, 1);
        let deadline = Instant::now() + IDLE_EXIT + Duration::from_secs(2);
        while svc.workers() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(svc.workers(), 0);
    }

    #[test]
    fn corrupt_file_on_disk_is_downloaded_again() {
        let fake = Fake::default();
        fake.respond(U1, Ok(PNG.to_vec()));
        let (svc, tmp, _) = service(&fake);
        disk::write(&tmp.path().join("icons"), &file_name(U1).unwrap(), b"broken").unwrap();
        svc.request(U1);
        assert!(matches!(&wait_events(&svc, 1)[..], [IconEvent::Ready(_)]));
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    }
}
