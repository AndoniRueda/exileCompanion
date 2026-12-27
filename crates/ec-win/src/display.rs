//! Pantalla completa exclusiva, HDR y escala DPI del monitor del juego (T018, research.md R4).

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};

/// `true` si hay una aplicación Direct3D en pantalla completa exclusiva (el overlay no puede dibujarse encima).
/// Con "ventana sin bordes" Windows informa `QUNS_BUSY` (2), no este valor (verificado en el spike T006).
#[must_use]
pub fn exclusive_fullscreen() -> bool {
    // SAFETY: llamada sin punteros de entrada.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Factor de escala del monitor donde está `hwnd` (1.0 = 96 DPI).
#[must_use]
pub fn dpi_scale(hwnd: HWND) -> f32 {
    // SAFETY: GetDpiForWindow tolera handles inválidos devolviendo 0.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    #[allow(clippy::cast_precision_loss)]
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// `true` si el monitor donde está `hwnd` tiene HDR ("advanced color") activado.
#[must_use]
pub fn hdr_enabled(hwnd: HWND) -> bool {
    hdr_enabled_impl(hwnd).unwrap_or(false)
}

fn hdr_enabled_impl(hwnd: HWND) -> Option<bool> {
    // SAFETY: todas las estructuras se inicializan con su tamaño real antes de pasarlas a la API, y los
    // buffers de QueryDisplayConfig se dimensionan con GetDisplayConfigBufferSizes.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = u32::try_from(size_of::<MONITORINFOEXW>()).ok()?;
        if !GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()).as_bool() {
            return None;
        }

        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &raw mut np, &raw mut nm) != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut np,
            paths.as_mut_ptr(),
            &raw mut nm,
            modes.as_mut_ptr(),
            None,
        ) != ERROR_SUCCESS
        {
            return None;
        }

        for path in paths.iter().take(np as usize) {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: u32::try_from(size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>()).ok()?,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&raw mut source.header) != 0
                || !same_wide(&source.viewGdiDeviceName, &info.szDevice)
            {
                continue;
            }
            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: u32::try_from(size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>()).ok()?,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&raw mut color.header) != 0 {
                return None;
            }
            // bit 0: advancedColorSupported, bit 1: advancedColorEnabled
            return Some(color.Anonymous.Anonymous._bitfield & 0b10 != 0);
        }
        None
    }
}

fn same_wide(a: &[u16], b: &[u16]) -> bool {
    let trim = |s: &[u16]| s.iter().position(|&c| c == 0).unwrap_or(s.len());
    a[..trim(a)] == b[..trim(b)]
}

#[cfg(test)]
mod tests {
    use super::same_wide;

    #[test]
    fn wide_compare_ignores_trailing_nuls() {
        let a: Vec<u16> = "\\\\.\\DISPLAY1\0\0\0".encode_utf16().collect();
        let b: Vec<u16> = "\\\\.\\DISPLAY1\0".encode_utf16().collect();
        let c: Vec<u16> = "\\\\.\\DISPLAY2\0".encode_utf16().collect();
        assert!(same_wide(&a, &b));
        assert!(!same_wide(&a, &c));
    }
}
