//! Precios de las recompensas de Ritual y Expedition (spec 005): un hilo que, por petición, toma **una**
//! captura del juego, la lee con el OCR de Windows, reconoce las recompensas y les pone precio con la
//! caché local. La captura vive solo en memoria y se descarta al terminar.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ec_prices::cache::Cache;
use ec_vision::icons::{Signature, cells_of_icon, match_grid};
use ec_vision::ritual::{COLS, ROWS};
use ec_vision::text::{find_panel, match_name, parse_reward_line, tribute_cost};
use ec_vision::{Image, PanelKind, Rect};

/// Sin usar el atajo durante este tiempo, se liberan el OCR y las firmas de los iconos.
const IDLE: Duration = Duration::from_secs(60);
/// Pausa entre descargas de iconos (solo la primera vez).
const FETCH_GAP: Duration = Duration::from_millis(60);
/// Espera antes de capturar, para que las etiquetas anteriores desaparezcan de la pantalla.
const HIDE_DELAY: Duration = Duration::from_millis(120);

pub struct ScanRequest {
    pub seq: u64,
    /// Rectángulo del juego en píxeles físicos.
    pub game: (i32, i32, u32, u32),
    /// Cursor en píxeles físicos.
    pub cursor: Option<(i32, i32)>,
    pub league: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKind {
    Priced,
    /// Reconocida, pero sin precio en la caché.
    NoPrice,
    /// Pieza rara o normal (o sin reconocer en la rejilla): hay que mirarla con el price check.
    PriceCheck,
}

#[derive(Debug, Clone)]
pub struct Label {
    /// Caja en píxeles relativos al juego.
    pub rect: Rect,
    pub name: Option<String>,
    pub qty: u32,
    pub value_ex: Option<f64>,
    /// Coste en Tribute leído del tooltip (Ritual, solo la recompensa bajo el ratón).
    pub tribute: Option<u32>,
    pub kind: LabelKind,
}

#[derive(Debug, Clone)]
pub struct Scan {
    pub labels: Vec<Label>,
    /// Índice de la más valiosa.
    pub best: Option<usize>,
}

pub enum Reply {
    /// Mensaje de progreso o aviso (p. ej. la primera descarga de iconos).
    Progress(u64, String),
    Done(u64, Scan),
    /// Nada que mostrar (sin ventana de recompensas, OCR no disponible…).
    Failed(u64, String),
}

struct Candidate {
    name: String,
    value_ex: f64,
    sig: Signature,
}

pub struct Worker {
    tx: Sender<ScanRequest>,
    rx: Receiver<Reply>,
}

impl Worker {
    pub fn spawn(cache_path: PathBuf, icons_dir: PathBuf, waker: impl Fn() + Send + 'static) -> Option<Self> {
        let (tx, req_rx) = mpsc::channel::<ScanRequest>();
        let (reply_tx, rx) = mpsc::channel::<Reply>();
        std::thread::Builder::new()
            .name("mechanics".into())
            .spawn(move || run(&req_rx, &reply_tx, &cache_path, &icons_dir, &waker))
            .map_err(|e| tracing::error!(%e, "no se pudo iniciar el escaneo de mecánicas"))
            .ok()?;
        Some(Self { tx, rx })
    }

    pub fn scan(&self, r: ScanRequest) {
        let _ = self.tx.send(r);
    }

    pub fn try_recv(&self) -> Option<Reply> {
        self.rx.try_recv().ok()
    }
}

struct State {
    ocr: Option<ec_win::ocr::Ocr>,
    /// Firmas de los iconos por liga.
    candidates: Option<(String, Vec<Candidate>)>,
    /// Nombres y precios por nombre (para Runeshape y los tooltips).
    names: Option<(String, Vec<(String, f64)>)>,
}

fn run(
    rx: &Receiver<ScanRequest>,
    tx: &Sender<Reply>,
    cache_path: &std::path::Path,
    icons: &std::path::Path,
    waker: &dyn Fn(),
) {
    let mut st = State {
        ocr: None,
        candidates: None,
        names: None,
    };
    let send = |r: Reply| {
        let _ = tx.send(r);
        waker();
    };
    loop {
        let mut req = match rx.recv_timeout(IDLE) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                if st.ocr.is_some() || st.candidates.is_some() {
                    tracing::debug!("mecánicas: OCR e iconos liberados");
                }
                st = State {
                    ocr: None,
                    candidates: None,
                    names: None,
                };
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Pulsaciones acumuladas: solo la última (una captura).
        while let Ok(newer) = rx.try_recv() {
            req = newer;
        }
        let seq = req.seq;
        match scan(&mut st, &req, cache_path, icons, &|t| {
            send(Reply::Progress(seq, t));
        }) {
            Ok(s) => send(Reply::Done(seq, s)),
            Err(e) => send(Reply::Failed(seq, e)),
        }
    }
}

fn scan(
    st: &mut State,
    req: &ScanRequest,
    cache_path: &std::path::Path,
    icons: &std::path::Path,
    progress: &dyn Fn(String),
) -> Result<Scan, String> {
    std::thread::sleep(HIDE_DELAY);
    let t0 = Instant::now();
    let (gx, gy, gw, gh) = req.game;
    let img = debug_image().map_or_else(|| ec_win::capture::capture_rect(gx, gy, gw, gh), Ok)?;
    if st.ocr.is_none() {
        st.ocr = Some(ec_win::ocr::Ocr::new()?);
    }
    let ocr = st.ocr.as_ref().ok_or("sin OCR")?;
    let lines = ocr.lines(&img)?;
    let panel = find_panel(&lines)
        .ok_or("No se ha encontrado ninguna ventana de recompensas (Ritual o Expedition).")?;
    tracing::info!(ventana = ?panel.kind, lineas = lines.len(), ms = t0.elapsed().as_millis(), "mecánicas: captura leída");
    let cache = Cache::open(cache_path).map_err(|e| e.to_string())?.cache;
    if st.names.as_ref().is_none_or(|(l, _)| *l != req.league) {
        st.names = Some((req.league.clone(), price_names(&cache, &req.league)));
    }
    let cursor = req.cursor.map(|(x, y)| (x - gx, y - gy));
    let mut labels = match &panel.kind {
        PanelKind::Ritual => {
            if st.candidates.as_ref().is_none_or(|(l, _)| *l != req.league) {
                st.candidates = Some((
                    req.league.clone(),
                    build_candidates(&cache, &req.league, icons, progress),
                ));
            }
            let cands = st.candidates.as_ref().map_or(&[][..], |(_, c)| c.as_slice());
            let names = st.names.as_ref().map_or(&[][..], |(_, n)| n.as_slice());
            ritual_labels(&img, panel.title, cands, &lines, names, cursor)
        }
        PanelKind::Runeshape | PanelKind::Vendor(_) => {
            let names = st.names.as_ref().map_or(&[][..], |(_, n)| n.as_slice());
            text_labels(&lines, names)
        }
    };
    let best = labels
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind == LabelKind::Priced)
        .max_by(|a, b| total(a.1).total_cmp(&total(b.1)))
        .map(|(i, _)| i);
    labels.shrink_to_fit();
    tracing::info!(
        etiquetas = labels.len(),
        ms = t0.elapsed().as_millis(),
        "mecánicas: escaneo"
    );
    for l in &labels {
        tracing::debug!(nombre = ?l.name, valor = ?l.value_ex, tribute = ?l.tribute, tipo = ?l.kind, caja = ?l.rect, "mecánicas: etiqueta");
    }
    Ok(Scan { labels, best })
}

/// Solo en depuración: `EXILE_MECH_IMAGE=<png>` usa esa imagen en vez de capturar la pantalla.
fn debug_image() -> Option<Image> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let path = std::env::var("EXILE_MECH_IMAGE").ok()?;
    let file = std::fs::File::open(path).ok()?;
    let mut r = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let n = usize::try_from(w * h).ok()?;
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => buf[..n * 3]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Rgba => buf[..n * 4].to_vec(),
        _ => return None,
    };
    Some(Image::new(w, h, rgba))
}

fn total(l: &Label) -> f64 {
    l.value_ex.unwrap_or(0.0) * f64::from(l.qty.max(1))
}

/// Nombres con precio de la liga (intercambiables y únicos), en Exalted.
fn price_names(cache: &Cache, league: &str) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = cache
        .all_prices(league, ec_core::time::Timestamp::now())
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let v = p.value_exalted();
            (p.name, v)
        })
        .collect();
    out.extend(
        cache
            .uniques_with_icons(league)
            .unwrap_or_default()
            .into_iter()
            .map(|(n, _, v, _)| (n, v)),
    );
    out
}

/// Firmas de los iconos con precio. La primera vez descarga los que falten (una sola vez: después están
/// en disco). Los iconos repetidos (variantes con el mismo dibujo) se quedan con el más barato.
fn build_candidates(
    cache: &Cache,
    league: &str,
    dir: &std::path::Path,
    progress: &dyn Fn(String),
) -> Vec<Candidate> {
    let mut list: Vec<(String, f64, String)> = cache
        .all_prices(league, ec_core::time::Timestamp::now())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            let v = p.value_exalted();
            Some((p.name, v, p.icon_url?))
        })
        .collect();
    list.extend(
        cache
            .uniques_with_icons(league)
            .unwrap_or_default()
            .into_iter()
            .map(|(n, _, v, url)| (n, v, url)),
    );
    list.sort_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)));
    list.dedup_by(|a, b| a.2 == b.2);
    let fetcher = ec_icons::UreqFetcher::new();
    let total = list.len();
    let mut downloaded = 0usize;
    let mut out = Vec::with_capacity(total);
    for (i, (name, value_ex, url)) in list.into_iter().enumerate() {
        let img = match ec_icons::load_blocking(dir, &fetcher, &url, 256) {
            ec_icons::Loaded::Disk(img) => img,
            ec_icons::Loaded::Fetched(img) => {
                downloaded += 1;
                if downloaded % 50 == 1 {
                    progress(format!(
                        "Preparando iconos para reconocer recompensas ({i}/{total}), solo la primera vez…"
                    ));
                }
                std::thread::sleep(FETCH_GAP);
                img
            }
            ec_icons::Loaded::Failed => continue,
        };
        let (w, h) = (
            u32::try_from(img.size[0]).unwrap_or(0),
            u32::try_from(img.size[1]).unwrap_or(0),
        );
        if w == 0 || h == 0 {
            continue;
        }
        let rgba: Vec<u8> = img
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let a = p[3];
                let un = |c: u8| {
                    if a == 0 {
                        0
                    } else {
                        u8::try_from((u32::from(c) * 255 / u32::from(a)).min(255)).unwrap_or(255)
                    }
                };
                [un(p[0]), un(p[1]), un(p[2]), a]
            })
            .collect();
        out.push(Candidate {
            name,
            value_ex,
            sig: Signature::of(&Image::new(w, h, rgba), cells_of_icon(w, h)),
        });
    }
    tracing::info!(
        iconos = out.len(),
        descargados = downloaded,
        "mecánicas: firmas de iconos"
    );
    out
}

/// Etiquetas de la rejilla de Favours: recompensas reconocidas por icono, el resto como «price check»
/// (bloques de casillas ocupadas sin reconocer) y el coste en Tribute de la que está bajo el ratón.
fn ritual_labels(
    img: &Image,
    title: Rect,
    cands: &[Candidate],
    lines: &[ec_vision::OcrLine],
    names: &[(String, f64)],
    cursor: Option<(i32, i32)>,
) -> Vec<Label> {
    let grid = ec_vision::ritual::grid(img, title);
    let sigs: Vec<Signature> = cands.iter().map(|c| c.sig.clone()).collect();
    let found = match_grid(img, &grid, &sigs);
    let mut claimed = [[false; COLS]; ROWS];
    let mut labels = Vec::new();
    for m in &found {
        let (w, h) = (usize::from(m.cells.0), usize::from(m.cells.1));
        for row in claimed.iter_mut().skip(m.row).take(h) {
            for c in row.iter_mut().skip(m.col).take(w) {
                *c = true;
            }
        }
        let c = &cands[m.candidate];
        labels.push(Label {
            rect: grid.rect(m.col, m.row, w, h),
            name: Some(c.name.clone()),
            qty: 1,
            value_ex: Some(c.value_ex),
            tribute: None,
            kind: LabelKind::Priced,
        });
    }
    // Bloques ocupados sin reconocer (4-conexos): una etiqueta «price check» por bloque.
    let mut seen = [[false; COLS]; ROWS];
    for r in 0..ROWS {
        for c in 0..COLS {
            if !grid.occupied[r][c] || claimed[r][c] || seen[r][c] {
                continue;
            }
            let (mut c0, mut r0, mut c1, mut r1) = (c, r, c, r);
            let mut stack = vec![(r, c)];
            seen[r][c] = true;
            while let Some((y, x)) = stack.pop() {
                (c0, r0, c1, r1) = (c0.min(x), r0.min(y), c1.max(x), r1.max(y));
                let neighbours = [
                    (Some(y), x.checked_add(1).filter(|v| *v < COLS)),
                    (y.checked_add(1).filter(|v| *v < ROWS), Some(x)),
                    (Some(y), x.checked_sub(1)),
                    (y.checked_sub(1), Some(x)),
                ];
                for (ny, nx) in neighbours {
                    let (Some(ny), Some(nx)) = (ny, nx) else { continue };
                    if grid.occupied[ny][nx] && !claimed[ny][nx] && !seen[ny][nx] {
                        seen[ny][nx] = true;
                        stack.push((ny, nx));
                    }
                }
            }
            labels.push(Label {
                rect: grid.rect(c0, r0, c1 - c0 + 1, r1 - r0 + 1),
                name: None,
                qty: 1,
                value_ex: None,
                tribute: None,
                kind: LabelKind::PriceCheck,
            });
        }
    }
    // Tooltip de la recompensa bajo el ratón: su coste en Tribute y, si no se reconoció, su nombre.
    if let Some((cx, cy)) = cursor
        && let Some(l) = labels.iter_mut().find(|l| l.rect.contains(cx, cy))
    {
        l.tribute = tribute_cost(lines);
        if l.kind == LabelKind::PriceCheck {
            let list: Vec<String> = names.iter().map(|n| n.0.clone()).collect();
            if let Some(name) = lines.iter().find_map(|line| match_name(&line.text, &list)) {
                let value = names.iter().find(|n| n.0 == name).map(|n| n.1);
                l.name = Some(name.to_owned());
                l.value_ex = value;
                l.kind = LabelKind::Priced;
            }
        }
    }
    labels
}

/// Runeshape y vendedores: líneas «Nx Nombre» emparejadas con la caché; la etiqueta va a su derecha.
fn text_labels(lines: &[ec_vision::OcrLine], names: &[(String, f64)]) -> Vec<Label> {
    let list: Vec<String> = names.iter().map(|n| n.0.clone()).collect();
    lines
        .iter()
        .filter_map(|line| {
            let (qty, raw) = parse_reward_line(&line.text)?;
            let found = match_name(&raw, &list);
            let value = found.and_then(|n| names.iter().find(|x| x.0 == n).map(|x| x.1));
            let h = line.rect.h.max(16);
            Some(Label {
                rect: Rect {
                    x: line.rect.right() + i32::try_from(h).unwrap_or(16),
                    y: line.rect.y,
                    w: h * 6,
                    h,
                },
                name: Some(found.map_or(raw, str::to_owned)),
                qty,
                value_ex: value,
                tribute: None,
                kind: if value.is_some() {
                    LabelKind::Priced
                } else {
                    LabelKind::NoPrice
                },
            })
        })
        .collect()
}
