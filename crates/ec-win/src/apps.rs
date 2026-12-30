//! Abrir otra aplicación o traer su ventana al frente (spec 007 FR-010: «Actualizar en PoB2»).
//! Solo ejecuta el `.exe` sin argumentos o llama a `SetForegroundWindow`: nunca envía clics ni teclas.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};
use windows::core::{BOOL, PWSTR};

fn exe_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    // SAFETY: puntero a una variable local; la API tolera hwnd inválidos.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid == 0 {
        return None;
    }
    // SAFETY: solo se pide leer el nombre del ejecutable; el handle se cierra antes de salir.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 512];
    let mut len = u32::try_from(buf.len()).unwrap_or(0);
    // SAFETY: búfer y longitud locales.
    let ok =
        unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &raw mut len) }
            .is_ok();
    // SAFETY: `h` viene de OpenProcess.
    let _ = unsafe { CloseHandle(h) };
    ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

struct Search {
    exe: String,
    found: Option<HWND>,
}

unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` es el puntero a `Search` que pasa `find_window` y vive durante EnumWindows.
    let s = unsafe { &mut *(data.0 as *mut Search) };
    // SAFETY: consulta sin efectos.
    if unsafe { IsWindowVisible(hwnd) }.as_bool()
        && exe_of(hwnd).is_some_and(|e| e.eq_ignore_ascii_case(&s.exe))
    {
        s.found = Some(hwnd);
        return BOOL(0);
    }
    BOOL(1)
}

/// Ventana visible de un proceso con ese ejecutable.
#[must_use]
pub fn find_window(exe: &Path) -> Option<HWND> {
    let mut s = Search {
        exe: exe.to_string_lossy().into_owned(),
        found: None,
    };
    // SAFETY: la retrollamada solo usa `s`, que vive hasta que EnumWindows termina.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(&mut s) as isize)) };
    s.found
}

/// Trae al frente la ventana de `exe` si está abierto; si no, lo ejecuta sin argumentos.
/// `Ok(true)` = ya estaba abierto.
pub fn focus_or_launch(exe: &Path) -> Result<bool, String> {
    if let Some(hwnd) = find_window(exe) {
        // SAFETY: hwnd de EnumWindows; estas llamadas toleran ventanas que ya no existan.
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        return Ok(true);
    }
    let dir = exe.parent().ok_or("ruta sin carpeta")?;
    std::process::Command::new(exe)
        .current_dir(dir)
        .spawn()
        .map(|_| false)
        .map_err(|e| e.to_string())
}
