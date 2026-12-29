//! Bus de eventos de los hilos de trabajo hacia la UI (contracts/core-interfaces.md).
//!
//! Cada envío despierta a la UI mediante un "waker" inyectado (en la app, `egui::Context::request_repaint`),
//! de modo que la UI nunca hace polling.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use crate::time::Timestamp;

/// Identificador estable de una acción con atajo, p. ej. `"overlay.toggle"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(pub &'static str);

/// Rectángulo en píxeles físicos de pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GameEvent {
    Started,
    Foreground,
    /// El foco pasó a una ventana propia (panel interactivo): sigue contando como juego (FR-004).
    OwnForeground,
    Background,
    /// El foco pasó a una herramienta de captura (Recortes…): fondo, pero el panel del price check se queda.
    CaptureForeground,
    Minimized,
    Restored,
    /// Rectángulo y factor de escala del monitor del juego.
    Moved(Rect, f32),
    /// `true` si el juego está en pantalla completa exclusiva (el overlay no puede dibujarse).
    Fullscreen(bool),
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SourceId {
    PoeNinja,
    Poe2Scout,
}

impl SourceId {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PoeNinja => "poe.ninja",
            Self::Poe2Scout => "poe2scout",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "poe.ninja" => Some(Self::PoeNinja),
            "poe2scout" => Some(Self::Poe2Scout),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceStatus {
    Ok,
    Error,
    Limited,
    Offline,
}

impl SourceStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Limited => "limited",
            Self::Offline => "offline",
        }
    }

    #[must_use]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Error => "error",
            Self::Limited => "limitada",
            Self::Offline => "sin conexión",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WarningKind {
    ExclusiveFullscreen,
    Hdr,
    CacheRecreated,
    LeagueEnded(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    Game(GameEvent),
    Action(ActionId),
    PricesUpdated {
        league: String,
        at: Timestamp,
    },
    SourceStatus(SourceId, SourceStatus),
    ShowMainWindow,
    Warning(WarningKind),
    /// Resultado de consultar las ligas (US3).
    Leagues {
        available: Vec<String>,
        selected: Option<String>,
        current: Option<String>,
        offline: bool,
        saved_missing: Option<String>,
    },
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// Emisor clonable. El waker puede fijarse después de crear el canal (la UI aún no existe al arrancar).
#[derive(Clone)]
pub struct EventSender {
    tx: Sender<AppEvent>,
    waker: Arc<OnceLock<Waker>>,
}

impl EventSender {
    pub fn send(&self, event: AppEvent) {
        if self.tx.send(event).is_ok()
            && let Some(wake) = self.waker.get()
        {
            wake();
        }
    }

    /// Fija el waker una única vez (las llamadas posteriores se ignoran).
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.waker.set(Arc::new(wake));
    }
}

#[must_use]
pub fn channel() -> (EventSender, Receiver<AppEvent>) {
    let (tx, rx) = mpsc::channel();
    (
        EventSender {
            tx,
            waker: Arc::new(OnceLock::new()),
        },
        rx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn send_wakes_after_waker_is_set() {
        let (tx, rx) = channel();
        tx.send(AppEvent::ShowMainWindow); // sin waker: no falla
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        tx.clone().set_waker(move || {
            h.fetch_add(1, Ordering::SeqCst);
        });
        tx.send(AppEvent::Action(ActionId("overlay.toggle")));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(rx.try_iter().count(), 2);
    }

    #[test]
    fn source_id_roundtrip() {
        for s in [SourceId::PoeNinja, SourceId::Poe2Scout] {
            assert_eq!(SourceId::parse(s.as_str()), Some(s));
        }
    }
}
