//! Portapapeles de texto (spec 003 FR-002/FR-003, contracts/win-input.md).

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Cambia cada vez que alguien escribe en el portapapeles.
#[must_use]
pub fn sequence_number() -> u32 {
    // SAFETY: sin precondiciones.
    unsafe { GetClipboardSequenceNumber() }
}

/// Abre el portapapeles reintentando unos milisegundos (otra aplicación puede tenerlo abierto).
fn open() -> Result<(), String> {
    for _ in 0..10 {
        // SAFETY: sin ventana propietaria; se cierra siempre con `CloseClipboard` en `Guard`.
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err("el portapapeles está ocupado".into())
}

struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: solo se crea tras un `OpenClipboard` correcto.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Texto del portapapeles (`None` si no hay texto).
#[must_use]
pub fn read_text() -> Option<String> {
    open().ok()?;
    let _g = Guard;
    // SAFETY: el portapapeles está abierto; el HANDLE devuelto pertenece al sistema y no se libera.
    let h = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT.0)) }.ok()?;
    let mem = HGLOBAL(h.0);
    // SAFETY: `mem` es la memoria global del texto; se bloquea, se lee dentro de su tamaño y se desbloquea.
    unsafe {
        let ptr = GlobalLock(mem).cast::<u16>();
        if ptr.is_null() {
            return None;
        }
        let max = GlobalSize(mem) / 2;
        let mut len = 0;
        while len < max && *ptr.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        let _ = GlobalUnlock(mem);
        Some(text)
    }
}

/// Sustituye el contenido del portapapeles por `text`.
pub fn write_text(text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    open()?;
    let _g = Guard;
    // SAFETY: memoria móvil del tamaño exacto; se copia dentro de sus límites. Tras `SetClipboardData`
    // correcto la memoria pasa a ser del sistema; si algo falla antes, se libera aquí.
    unsafe {
        EmptyClipboard().map_err(|e| e.to_string())?;
        let mem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(|e| e.to_string())?;
        let ptr = GlobalLock(mem).cast::<u16>();
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err("no se pudo bloquear la memoria".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(mem);
        if let Err(e) = SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(mem.0))) {
            let _ = GlobalFree(Some(mem));
            return Err(e.to_string());
        }
    }
    Ok(())
}

/// Vacía el portapapeles (tras un price check, si antes no tenía texto).
pub fn clear() -> Result<(), String> {
    open()?;
    let _g = Guard;
    // SAFETY: el portapapeles está abierto por este hilo (se cierra en `Guard`).
    unsafe { EmptyClipboard() }.map_err(|e| e.to_string())
}
