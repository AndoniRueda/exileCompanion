//! Abrir una búsqueda del trade en el navegador predeterminado (spec 003 FR-008, research R8).

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

const PREFIX: &str = "https://www.pathofexile.com/trade2/";

/// Solo URLs del trade oficial, sin espacios ni comillas.
#[must_use]
pub fn is_trade_url(url: &str) -> bool {
    url.starts_with(PREFIX)
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c.is_control())
}

pub fn open_trade_url(url: &str) -> Result<(), String> {
    if !is_trade_url(url) {
        return Err("URL no permitida".into());
    }
    let target = HSTRING::from(url);
    // SAFETY: cadenas válidas terminadas en nulo durante la llamada; sin ventana propietaria.
    let r = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
    // ShellExecute devuelve un valor > 32 si funcionó.
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecute falló ({})", r.0 as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_official_trade_urls() {
        assert!(is_trade_url(
            "https://www.pathofexile.com/trade2/search/poe2/Standard/abc"
        ));
        assert!(!is_trade_url("https://www.pathofexile.com/forum"));
        assert!(!is_trade_url("http://www.pathofexile.com/trade2/x"));
        assert!(!is_trade_url("https://www.pathofexile.com.evil.com/trade2/x"));
        assert!(!is_trade_url("https://www.pathofexile.com/trade2/x\" & calc"));
        assert!(!is_trade_url("file:///C:/Windows/System32/calc.exe"));
    }
}
