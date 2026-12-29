//! Estado de la aplicación alimentado por el bus de eventos.
//! `GameState` implementa la máquina de estados de data-model.md § Estado del juego (T019).

use std::collections::BTreeMap;

use ec_core::events::{AppEvent, GameEvent, Rect, SourceId, SourceStatus, WarningKind};
use ec_core::time::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameStatus {
    #[default]
    NotRunning,
    Background,
    Foreground,
    Minimized,
}

impl GameStatus {
    pub fn label_es(self) -> &'static str {
        match self {
            Self::NotRunning => "PoE2 no detectado",
            Self::Background => "PoE2 en segundo plano",
            Self::Foreground => "PoE2 en primer plano",
            Self::Minimized => "PoE2 minimizado",
        }
    }
}

/// Efectos que la app debe aplicar tras una transición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transition {
    /// Cerrar el panel interactivo (el usuario cambió a otra app, minimizó o cerró el juego).
    pub close_panel: bool,
    /// El juego acaba de arrancar (`NotRunning` → otro): refrescar precios caducados (FR-012).
    pub game_started: bool,
    /// El juego se cerró (→ NotRunning): parar el refresco automático.
    pub game_stopped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameState {
    pub status: GameStatus,
    pub rect: Option<Rect>,
    pub scale: f32,
    pub exclusive_fullscreen: bool,
    /// Hay un panel interactivo abierto: el foco en ventanas propias cuenta como juego (FR-004).
    pub panel_open: bool,
}

impl Default for GameState {
    fn default() -> Self {
        Self {
            status: GameStatus::NotRunning,
            rect: None,
            scale: 1.0,
            exclusive_fullscreen: false,
            panel_open: false,
        }
    }
}

impl GameState {
    pub fn on_event(&mut self, ev: &GameEvent) -> Transition {
        let was_running = self.status != GameStatus::NotRunning;
        let mut t = Transition::default();
        match ev {
            GameEvent::Started => {
                if self.status == GameStatus::NotRunning {
                    self.status = GameStatus::Background;
                }
            }
            GameEvent::Foreground => self.status = GameStatus::Foreground,
            // El foco en una ventana propia solo cuenta como juego si es el panel interactivo (FR-004);
            // la ventana principal cuenta como otra aplicación.
            GameEvent::OwnForeground if self.panel_open && self.status == GameStatus::Foreground => {}
            GameEvent::OwnForeground
            | GameEvent::Background
            | GameEvent::CaptureForeground
            | GameEvent::Restored => {
                if self.status == GameStatus::Foreground {
                    t.close_panel = true;
                }
                self.status = GameStatus::Background;
            }
            GameEvent::Minimized => {
                t.close_panel = true;
                self.status = GameStatus::Minimized;
            }
            GameEvent::Moved(rect, scale) => {
                self.rect = Some(*rect);
                self.scale = *scale;
                if self.status == GameStatus::NotRunning {
                    self.status = GameStatus::Background;
                }
            }
            GameEvent::Fullscreen(fs) => self.exclusive_fullscreen = *fs,
            GameEvent::Closed => {
                t.close_panel = true;
                *self = Self::default();
            }
        }
        let running = self.status != GameStatus::NotRunning;
        t.game_started = !was_running && running;
        t.game_stopped = was_running && !running;
        t
    }

    /// Overlay visible ⇔ juego en primer plano y no ocultado por el usuario.
    /// La pantalla completa exclusiva solo genera un aviso: Windows puede informarla también con
    /// juegos en ventana sin bordes (presentación optimizada), y ocultar el overlay por un falso positivo
    /// es peor que intentar dibujarlo.
    pub fn overlay_visible(&self, user_enabled: bool) -> bool {
        user_enabled && self.status == GameStatus::Foreground && self.rect.is_some()
    }

    /// Los atajos solo se registran con el juego en primer plano (research.md R3).
    pub fn hotkeys_active(&self) -> bool {
        self.status == GameStatus::Foreground
    }

    pub fn running(&self) -> bool {
        self.status != GameStatus::NotRunning
    }
}

#[derive(Debug, Default)]
pub struct AppState {
    pub game: GameState,
    pub sources: BTreeMap<SourceId, SourceStatus>,
    pub warnings: Vec<WarningKind>,
    pub prices_updated: Option<(String, Timestamp)>,
    /// Ligas disponibles (US3).
    pub leagues: Vec<String>,
    pub current_league: Option<String>,
    pub leagues_offline: bool,
}

impl AppState {
    /// Aplica un evento de estado. Devuelve la transición del juego (si la hubo).
    pub fn apply(&mut self, event: &AppEvent) -> Transition {
        match event {
            AppEvent::Game(g) => return self.game.on_event(g),
            AppEvent::SourceStatus(id, st) => {
                self.sources.insert(*id, *st);
            }
            AppEvent::Warning(w) => {
                if !self.warnings.contains(w) {
                    self.warnings.push(w.clone());
                }
            }
            AppEvent::PricesUpdated { league, at } => self.prices_updated = Some((league.clone(), *at)),
            AppEvent::Leagues {
                available,
                current,
                offline,
                ..
            } => {
                if !available.is_empty() {
                    self.leagues.clone_from(available);
                }
                self.current_league.clone_from(current);
                self.leagues_offline = *offline;
            }
            AppEvent::Action(_) | AppEvent::ShowMainWindow => {}
        }
        Transition::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rect = Rect {
        x: 0,
        y: 0,
        w: 2560,
        h: 1440,
    };

    fn running_foreground() -> GameState {
        let mut g = GameState::default();
        g.on_event(&GameEvent::Started);
        g.on_event(&GameEvent::Moved(R, 1.0));
        g.on_event(&GameEvent::Foreground);
        g
    }

    #[test]
    fn start_reports_game_started_once() {
        let mut g = GameState::default();
        assert!(g.on_event(&GameEvent::Started).game_started);
        assert!(!g.on_event(&GameEvent::Moved(R, 1.0)).game_started);
        assert!(!g.on_event(&GameEvent::Foreground).game_started);
        assert!(g.overlay_visible(true));
        assert!(g.hotkeys_active());
    }

    #[test]
    fn panel_focus_keeps_game_context() {
        let mut g = running_foreground();
        g.panel_open = true;
        let t = g.on_event(&GameEvent::OwnForeground);
        assert!(!t.close_panel);
        assert!(g.overlay_visible(true) && g.hotkeys_active());
    }

    #[test]
    fn main_window_focus_counts_as_other_app() {
        let mut g = running_foreground();
        let t = g.on_event(&GameEvent::OwnForeground);
        assert!(t.close_panel);
        assert!(!g.overlay_visible(true) && !g.hotkeys_active());
        // y si el juego estaba en segundo plano, abrir la ventana principal no lo pone en primer plano
        let mut g = running_foreground();
        g.on_event(&GameEvent::Background);
        g.on_event(&GameEvent::OwnForeground);
        assert_eq!(g.status, GameStatus::Background);
    }

    #[test]
    fn alt_tab_closes_panel_and_hides_overlay() {
        let mut g = running_foreground();
        let t = g.on_event(&GameEvent::Background);
        assert!(t.close_panel);
        assert!(!g.overlay_visible(true));
        assert!(!g.hotkeys_active());
        assert!(g.running());
    }

    #[test]
    fn minimize_and_close() {
        let mut g = running_foreground();
        assert!(g.on_event(&GameEvent::Minimized).close_panel);
        assert!(!g.overlay_visible(true));
        let t = g.on_event(&GameEvent::Closed);
        assert!(t.game_stopped);
        assert_eq!(g, GameState::default());
    }

    #[test]
    fn exclusive_fullscreen_only_warns() {
        let mut g = running_foreground();
        g.on_event(&GameEvent::Fullscreen(true));
        assert!(g.exclusive_fullscreen);
        assert!(g.overlay_visible(true));
    }

    #[test]
    fn user_toggle_hides_overlay() {
        let g = running_foreground();
        assert!(!g.overlay_visible(false));
    }
}
