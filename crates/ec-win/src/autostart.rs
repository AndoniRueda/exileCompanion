//! "Arrancar con Windows" (T023, FR-022, research.md R5): valor en `HKCU\...\Run` con `--minimized`.

use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("exileCompanion");

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: la clave se abrió con RegOpenKeyExW y se cierra una sola vez.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open() -> Result<Key, WIN32_ERROR> {
    let mut hkey = HKEY::default();
    // SAFETY: nombre constante terminado en NUL y puntero válido a `hkey`.
    let r = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            None,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            &raw mut hkey,
        )
    };
    if r == ERROR_SUCCESS { Ok(Key(hkey)) } else { Err(r) }
}

/// Línea de comandos que se registra: `"<exe>" --minimized`.
#[must_use]
pub fn command_line(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

/// `true` si existe el valor de autoarranque.
#[must_use]
pub fn is_enabled() -> bool {
    let Ok(key) = open() else { return false };
    // SAFETY: consulta solo de existencia, sin buffer de datos.
    unsafe { RegQueryValueExW(key.0, VALUE_NAME, None, None, None, None) == ERROR_SUCCESS }
}

/// Activa o desactiva el autoarranque para `exe`.
pub fn set(enabled: bool, exe: &Path) -> Result<(), String> {
    let key = open().map_err(|e| format!("no se pudo abrir la clave Run: {e:?}"))?;
    if enabled {
        let wide: Vec<u16> = command_line(exe)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
        // SAFETY: `bytes` es una cadena UTF-16LE terminada en NUL, como exige REG_SZ.
        let r = unsafe { RegSetValueExW(key.0, VALUE_NAME, None, REG_SZ, Some(&bytes)) };
        if r != ERROR_SUCCESS {
            return Err(format!("no se pudo escribir el autoarranque: {r:?}"));
        }
    } else {
        // SAFETY: nombre constante terminado en NUL.
        let r = unsafe { RegDeleteValueW(key.0, VALUE_NAME) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(format!("no se pudo borrar el autoarranque: {r:?}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::command_line;
    use std::path::Path;

    #[test]
    fn quoted_command_line() {
        assert_eq!(
            command_line(Path::new(
                "C:\\Program Files\\exileCompanion\\exile-companion.exe"
            )),
            "\"C:\\Program Files\\exileCompanion\\exile-companion.exe\" --minimized"
        );
    }
}
