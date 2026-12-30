//! Captura de la pantalla del juego (spec 005 FR-001, research R1): **una** copia del rectángulo de la
//! ventana del juego por pulsación, con `BitBlt` desde la pantalla. No toca el proceso del juego.

use ec_vision::Image;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};

/// Copia el rectángulo `(x, y, w, h)` de la pantalla (píxeles físicos) a una imagen RGBA.
pub fn capture_rect(x: i32, y: i32, w: u32, h: u32) -> Result<Image, String> {
    if w == 0 || h == 0 || w > 16_384 || h > 16_384 {
        return Err(format!("tamaño de captura no válido: {w}×{h}"));
    }
    let (wi, hi) = (
        i32::try_from(w).map_err(|e| e.to_string())?,
        i32::try_from(h).map_err(|e| e.to_string())?,
    );
    // SAFETY: cada objeto GDI se crea, se usa y se libera dentro de esta función; `bits` apunta al búfer
    // del DIB, válido mientras el bitmap exista, y se copia antes de borrarlo.
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err("sin acceso a la pantalla".into());
        }
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
                biWidth: wi,
                biHeight: -hi, // de arriba abajo
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem), &raw const info, DIB_RGB_COLORS, &raw mut bits, None, 0);
        let result = match dib {
            Ok(bmp) if !bits.is_null() => {
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                let ok = BitBlt(mem, 0, 0, wi, hi, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
                let out = if ok {
                    let len = (w * h * 4) as usize;
                    let src = std::slice::from_raw_parts(bits.cast::<u8>(), len);
                    let mut rgba = vec![0u8; len];
                    for (d, s) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                    Ok(Image::new(w, h, rgba))
                } else {
                    Err("BitBlt falló".to_owned())
                };
                SelectObject(mem, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                out
            }
            Ok(_) | Err(_) => Err("no se pudo crear el búfer de captura".to_owned()),
        };
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        result
    }
}
