//! Clasificación de la ventana en primer plano (T017, FR-004).

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// La ventana de `PoE2`.
    Game,
    /// Una ventana de nuestro propio proceso (panel interactivo, ventana principal): no cuenta como pérdida de foco.
    Own,
    /// Cualquier otra aplicación.
    Other,
}

/// Regla pura: el juego gana sobre "propio" si coincidiera el hwnd.
#[must_use]
pub fn classify_ids(is_game_window: bool, window_pid: u32, own_pid: u32) -> Focus {
    if is_game_window {
        Focus::Game
    } else if window_pid != 0 && window_pid == own_pid {
        Focus::Own
    } else {
        Focus::Other
    }
}

/// Clasifica `hwnd` respecto a la ventana del juego y al proceso propio.
#[must_use]
pub fn classify(hwnd: HWND, game: Option<HWND>, own_pid: u32) -> Focus {
    let mut pid = 0u32;
    // SAFETY: puntero válido a una variable local; la API tolera hwnd inválidos devolviendo 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    classify_ids(game.is_some_and(|g| g == hwnd), pid, own_pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert_eq!(classify_ids(true, 10, 20), Focus::Game);
        assert_eq!(classify_ids(false, 20, 20), Focus::Own);
        assert_eq!(classify_ids(false, 30, 20), Focus::Other);
        assert_eq!(classify_ids(false, 0, 0), Focus::Other);
    }
}
