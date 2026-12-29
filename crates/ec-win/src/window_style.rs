//! Ventanas del overlay fuera de Alt+Tab.
//!
//! Quitar una ventana de la barra de tareas no la saca de Alt+Tab: para eso Windows exige el estilo
//! extendido `WS_EX_TOOLWINDOW` (y sin `WS_EX_APPWINDOW`).

use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, SetWindowLongPtrW,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::HSTRING;

/// Marca como ventana de herramientas la ventana **de este proceso** con ese título. Devuelve `true` si
/// la encontró (ya marcada o marcada ahora). El estilo se queda mientras la ventana exista.
#[must_use]
pub fn hide_from_alt_tab(title: &str) -> bool {
    let t = HSTRING::from(title);
    // SAFETY: FindWindowW solo lee los dos punteros, que son válidos durante la llamada.
    let Ok(hwnd) = (unsafe { FindWindowW(None, &t) }) else {
        return false;
    };
    let mut pid = 0u32;
    // SAFETY: hwnd viene de FindWindowW y `pid` es una variable local válida.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid != std::process::id() {
        return false; // otra aplicación con el mismo título: no se toca
    }
    // SAFETY: hwnd es una ventana de este proceso; leer y escribir su estilo extendido no tiene más efectos.
    unsafe {
        #[allow(clippy::cast_possible_wrap)]
        let tool = WS_EX_TOOLWINDOW.0 as isize;
        #[allow(clippy::cast_possible_wrap)]
        let app = WS_EX_APPWINDOW.0 as isize;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = (ex | tool) & !app;
        if want != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
        }
    }
    true
}
