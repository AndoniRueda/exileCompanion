//! Clasificación de la ventana en primer plano (T017, FR-004).

use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::PWSTR;

/// Programas de captura de pantalla: con ellos delante, el panel del price check no se cierra.
const CAPTURE_TOOLS: &[&str] = &[
    "snippingtool.exe",
    "screenclippinghost.exe",
    "screensketch.exe",
    "sharex.exe",
    "greenshot.exe",
    "lightshot.exe",
    "obs64.exe",
];

/// Regla pura: ¿es este ejecutable una herramienta de captura?
#[must_use]
pub fn is_capture_exe(path: &str) -> bool {
    let name = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    CAPTURE_TOOLS.contains(&name.as_str())
}

/// ¿La ventana es de una herramienta de captura (Recortes de Windows, `ShareX`…)?
#[must_use]
pub fn is_capture_tool(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: puntero válido a una variable local; la API tolera hwnd inválidos devolviendo 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid == 0 {
        return false;
    }
    // SAFETY: solo pide leer el nombre del ejecutable; el handle se cierra antes de salir.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 512];
    let mut len = u32::try_from(buf.len()).unwrap_or(0);
    // SAFETY: `buf` y `len` son locales y describen el tamaño real del búfer.
    let ok =
        unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &raw mut len) }
            .is_ok();
    // SAFETY: `h` viene de OpenProcess y no se usa después.
    let _ = unsafe { CloseHandle(h) };
    ok && is_capture_exe(&String::from_utf16_lossy(&buf[..len as usize]))
}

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

    #[test]
    fn capture_tools() {
        assert!(is_capture_exe(r"C:\Program Files\WindowsApps\SnippingTool.exe"));
        assert!(is_capture_exe("ScreenClippingHost.exe"));
        assert!(!is_capture_exe(r"C:\Windows\explorer.exe"));
    }
}
