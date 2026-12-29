//! Seguimiento de la ventana de `PoE2` por eventos de Windows (T016, research.md R4). Sin polling.
//!
//! Un hilo propio instala `SetWinEventHook` (fuera de contexto) y bombea mensajes con `GetMessageW`,
//! así que en reposo está bloqueado y no consume CPU. Los callbacks emiten [`GameEvent`]s por el bus.

use std::cell::RefCell;

use ec_core::events::{AppEvent, EventSender, GameEvent, Rect, WarningKind};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, FindWindowW, GetClassNameW, GetForegroundWindow,
    GetMessageW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, KillTimer, MSG, PostThreadMessageW,
    SetTimer, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER,
};
use windows::core::w;

use crate::display;
use crate::foreground::{self, Focus};

pub const POE2_CLASS: &str = "POEWindowClass";
pub const POE2_TITLE_PREFIX: &str = "Path of Exile 2";

/// Regla pura de identificación: `PoE1` comparte la clase, así que hace falta también el título.
#[must_use]
pub fn is_poe2(class: &str, title: &str) -> bool {
    class == POE2_CLASS && title.starts_with(POE2_TITLE_PREFIX)
}

/// Solo en builds de depuración: `EXILE_FAKE_GAME_TITLE` hace que una ventana con ese título exacto
/// cuente como el juego, para probar el overlay sin `PoE2` en primer plano.
fn fake_game_title() -> Option<&'static str> {
    #[cfg(debug_assertions)]
    {
        static FAKE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        FAKE.get_or_init(|| std::env::var("EXILE_FAKE_GAME_TITLE").ok())
            .as_deref()
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

fn is_game(class: &str, title: &str) -> bool {
    match fake_game_title() {
        Some(fake) => title == fake,
        None => is_poe2(class, title),
    }
}

/// Rectángulo real (sin sombras DWM) de `hwnd`, en píxeles físicos.
#[must_use]
pub fn window_rect(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: buffer del tamaño exacto de RECT, como exige DWMWA_EXTENDED_FRAME_BOUNDS.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            u32::try_from(size_of::<RECT>()).ok()?,
        )
        .ok()?;
    }
    Some(Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    })
}

/// HWND de la ventana del juego si está abierta.
#[must_use]
pub fn find_poe2() -> Option<HWND> {
    if let Some(fake) = fake_game_title() {
        let wide: Vec<u16> = fake.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: cadena UTF-16 terminada en NUL que vive durante la llamada.
        let hwnd = unsafe {
            FindWindowW(
                windows::core::PCWSTR::null(),
                windows::core::PCWSTR(wide.as_ptr()),
            )
        }
        .ok()?;
        return (!hwnd.is_invalid()).then_some(hwnd);
    }
    // SAFETY: cadenas constantes terminadas en NUL.
    let hwnd = unsafe { FindWindowW(w!("POEWindowClass"), w!("Path of Exile 2")) }.ok()?;
    (!hwnd.is_invalid()).then_some(hwnd)
}

/// ¿Está `PoE2` en primer plano ahora mismo? (el price check solo copia si lo está, spec 003 FR-002).
#[must_use]
pub fn poe2_is_foreground() -> bool {
    // SAFETY: sin precondiciones; devuelve un HWND (posiblemente nulo).
    let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    find_poe2().is_some_and(|g| g == fg)
}

/// Fija el primer plano en `hwnd` (devolver el foco al juego al cerrar un panel, FR-003a).
pub fn focus(hwnd: HWND) {
    // SAFETY: la API tolera hwnd inválidos.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
    }
}

fn class_and_title(hwnd: HWND) -> (String, String) {
    let mut class = [0u16; 64];
    let mut title = [0u16; 128];
    // SAFETY: buffers locales con su longitud; las APIs truncan si no caben.
    let (nc, nt) = unsafe { (GetClassNameW(hwnd, &mut class), GetWindowTextW(hwnd, &mut title)) };
    let take =
        |b: &[u16], n: i32| String::from_utf16_lossy(&b[..usize::try_from(n).unwrap_or(0).min(b.len())]);
    (take(&class, nc), take(&title, nt))
}

struct Tracker {
    tx: EventSender,
    own_pid: u32,
    game: Option<HWND>,
    location_hook: Option<HWINEVENTHOOK>,
    last_geom: Option<(Rect, f32)>,
    fullscreen: Option<bool>,
    hdr_warned: bool,
    /// Último foco notificado (para no repetir eventos).
    last_focus: Option<Focus>,
    /// Temporizador de re-comprobación del primer plano (0 = ninguno).
    recheck_timer: usize,
}

/// Windows no siempre emite `EVENT_SYSTEM_FOREGROUND` cuando el foco vuelve solo a otra ventana
/// (p. ej. al ocultarse una ventana propia): tras cada cambio se re-comprueba a los 200 ms.
const RECHECK_MS: u32 = 200;

thread_local! {
    static TRACKER: RefCell<Option<Tracker>> = const { RefCell::new(None) };
}

impl Tracker {
    fn emit(&self, ev: GameEvent) {
        tracing::debug!(?ev, "juego");
        self.tx.send(AppEvent::Game(ev));
    }

    fn start(&mut self, hwnd: HWND) {
        if self.game == Some(hwnd) {
            return;
        }
        self.game = Some(hwnd);
        let mut pid = 0u32;
        // SAFETY: puntero válido a variable local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
        // Cambios de posición solo del proceso del juego, para no recibir los de todo el sistema.
        // SAFETY: callback `extern "system"` válido durante toda la vida del hilo.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(win_event_proc),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        self.location_hook = (!hook.is_invalid()).then_some(hook);
        tracing::info!("PoE2 detectado");
        self.emit(GameEvent::Started);
        self.update_geometry(hwnd);
        // SAFETY: sin punteros.
        if unsafe { IsIconic(hwnd) }.as_bool() {
            self.emit(GameEvent::Minimized);
        } else {
            // SAFETY: sin punteros.
            let fg = unsafe { GetForegroundWindow() };
            self.last_focus = None;
            self.on_foreground(fg);
        }
        if !self.hdr_warned && display::hdr_enabled(hwnd) {
            self.hdr_warned = true;
            self.tx.send(AppEvent::Warning(WarningKind::Hdr));
        }
    }

    fn stop(&mut self) {
        if self.game.take().is_some() {
            if let Some(h) = self.location_hook.take() {
                // SAFETY: hook instalado por este hilo.
                unsafe {
                    let _ = UnhookWinEvent(h);
                }
            }
            self.last_geom = None;
            self.fullscreen = None;
            self.last_focus = None;
            tracing::info!("PoE2 cerrado");
            self.emit(GameEvent::Closed);
        }
    }

    fn update_geometry(&mut self, hwnd: HWND) {
        if let Some(rect) = window_rect(hwnd) {
            let geom = (rect, display::dpi_scale(hwnd));
            if self.last_geom != Some(geom) {
                self.last_geom = Some(geom);
                self.emit(GameEvent::Moved(geom.0, geom.1));
            }
        }
    }

    fn schedule_recheck(&mut self) {
        // SAFETY: temporizador de hilo (sin ventana); se procesa en el bucle de mensajes de este hilo.
        unsafe {
            if self.recheck_timer != 0 {
                let _ = KillTimer(None, self.recheck_timer);
            }
            self.recheck_timer = SetTimer(None, 0, RECHECK_MS, None);
        }
    }

    fn on_recheck_timer(&mut self, id: usize) {
        if id != self.recheck_timer {
            return;
        }
        // SAFETY: temporizador creado por este hilo.
        unsafe {
            let _ = KillTimer(None, id);
        }
        self.recheck_timer = 0;
        if self.game.is_some() {
            // SAFETY: sin punteros.
            let fg = unsafe { GetForegroundWindow() };
            self.apply_focus(fg);
        }
    }

    fn on_foreground(&mut self, hwnd: HWND) {
        self.apply_focus(hwnd);
        if self.game.is_some() {
            self.schedule_recheck();
        }
    }

    fn apply_focus(&mut self, hwnd: HWND) {
        let focus = foreground::classify(hwnd, self.game, self.own_pid);
        if self.last_focus == Some(focus) {
            return;
        }
        self.last_focus = Some(focus);
        match focus {
            Focus::Game => {
                let fs = display::exclusive_fullscreen();
                if self.fullscreen != Some(fs) {
                    tracing::info!(exclusive_fullscreen = fs, "modo de pantalla del juego");
                    self.fullscreen = Some(fs);
                    self.emit(GameEvent::Fullscreen(fs));
                    if fs {
                        self.tx.send(AppEvent::Warning(WarningKind::ExclusiveFullscreen));
                    }
                }
                self.emit(GameEvent::Foreground);
            }
            Focus::Own if self.game.is_some() => self.emit(GameEvent::OwnForeground),
            Focus::Own => {}
            Focus::Other => {
                if self.game.is_some() {
                    if foreground::is_capture_tool(hwnd) {
                        self.emit(GameEvent::CaptureForeground);
                    } else {
                        self.emit(GameEvent::Background);
                    }
                }
            }
        }
    }

    fn on_event(&mut self, event: u32, hwnd: HWND, id_object: i32, id_child: i32) {
        // Solo nos interesan ventanas (OBJID_WINDOW = 0, CHILDID_SELF = 0).
        let is_window = id_object == 0 && id_child == 0;
        match event {
            EVENT_SYSTEM_FOREGROUND => self.on_foreground(hwnd),
            EVENT_OBJECT_SHOW if is_window && self.game.is_none() => {
                let (class, title) = class_and_title(hwnd);
                if is_game(&class, &title) {
                    self.start(hwnd);
                }
            }
            EVENT_OBJECT_DESTROY if is_window && self.game == Some(hwnd) => self.stop(),
            EVENT_SYSTEM_MINIMIZESTART if self.game == Some(hwnd) => self.emit(GameEvent::Minimized),
            EVENT_SYSTEM_MINIMIZEEND if self.game == Some(hwnd) => {
                self.emit(GameEvent::Restored);
                self.update_geometry(hwnd);
                // `Restored` deja el estado en segundo plano: hay que volver a notificar el foco real aunque no
                // haya cambiado (si no, el filtro de repetidos lo descartaría y el overlay quedaría oculto).
                self.last_focus = None;
                // SAFETY: sin punteros.
                let fg = unsafe { GetForegroundWindow() };
                self.on_foreground(fg);
            }
            EVENT_OBJECT_LOCATIONCHANGE if is_window && self.game == Some(hwnd) => self.update_geometry(hwnd),
            _ => {}
        }
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    TRACKER.with(|t| {
        if let Ok(mut guard) = t.try_borrow_mut()
            && let Some(tracker) = guard.as_mut()
        {
            tracker.on_event(event, hwnd, id_object, id_child);
        }
    });
}

/// Hilo de seguimiento. Al soltarlo se detiene el hilo (`WM_QUIT`).
pub struct GameWatcher {
    thread_id: u32,
}

impl Drop for GameWatcher {
    fn drop(&mut self) {
        // SAFETY: id de un hilo propio con cola de mensajes.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

/// Arranca el seguimiento de `PoE2` y emite eventos por `tx`.
#[must_use]
pub fn spawn(tx: EventSender) -> GameWatcher {
    let (id_tx, id_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("game-watcher".into())
        .spawn(move || {
            // SAFETY: todas las llamadas son a APIs de hooks/mensajes del propio hilo; los hooks se
            // instalan y desinstalan en este mismo hilo, que bombea mensajes hasta WM_QUIT.
            unsafe {
                let _ = id_tx.send(GetCurrentThreadId());
                TRACKER.with(|t| {
                    *t.borrow_mut() = Some(Tracker {
                        tx,
                        own_pid: std::process::id(),
                        game: None,
                        location_hook: None,
                        last_geom: None,
                        fullscreen: None,
                        hdr_warned: false,
                        last_focus: None,
                        recheck_timer: 0,
                    });
                });
                let hooks = [
                    // Primer plano (incluido el propio proceso, para los paneles: FR-004).
                    SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        None,
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    ),
                    SetWinEventHook(
                        EVENT_SYSTEM_MINIMIZESTART,
                        EVENT_SYSTEM_MINIMIZEEND,
                        None,
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    ),
                    // Aparición / destrucción de ventanas de otros procesos (detectar que se abre o cierra el juego).
                    SetWinEventHook(
                        EVENT_OBJECT_DESTROY,
                        EVENT_OBJECT_SHOW,
                        None,
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    ),
                ];
                if let Some(hwnd) = find_poe2() {
                    TRACKER.with(|t| {
                        if let Some(tr) = t.borrow_mut().as_mut() {
                            tr.start(hwnd);
                        }
                    });
                }
                let mut msg = MSG::default();
                while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_TIMER && msg.hwnd.is_invalid() {
                        let id = msg.wParam.0;
                        TRACKER.with(|t| {
                            if let Some(tr) = t.borrow_mut().as_mut() {
                                tr.on_recheck_timer(id);
                            }
                        });
                    }
                }
                for h in hooks {
                    let _ = UnhookWinEvent(h);
                }
                TRACKER.with(|t| {
                    if let Some(tr) = t.borrow_mut().as_mut()
                        && let Some(h) = tr.location_hook.take()
                    {
                        let _ = UnhookWinEvent(h);
                    }
                });
            }
        })
        .expect("no se pudo crear el hilo game-watcher");
    GameWatcher {
        thread_id: id_rx.recv().unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::is_poe2;

    #[test]
    fn identifies_only_poe2() {
        assert!(is_poe2("POEWindowClass", "Path of Exile 2"));
        assert!(!is_poe2("POEWindowClass", "Path of Exile"));
        assert!(!is_poe2("Notepad", "Path of Exile 2 - notas.txt"));
    }
}
