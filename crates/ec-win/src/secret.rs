//! Secretos guardados en disco cifrados con DPAPI (`CryptProtectData`), como hacen los navegadores con
//! sus contraseñas: solo tu usuario de Windows, en este equipo, puede descifrarlos. Copiar el archivo a
//! otro equipo u otro usuario no sirve. Lleva además una entropía propia de la app, para que otro
//! programa que use DPAPI sin conocerla no lo abra por casualidad.

/// Entropía propia de la app (no es una clave: solo separa estos datos de otros de DPAPI).
const ENTROPY: &[u8] = b"exileCompanion/trade-session/v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretError;

impl std::fmt::Display for SecretError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no se pudo cifrar o descifrar con la protección de datos de Windows")
    }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;

    use super::{ENTROPY, SecretError};

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len()).unwrap_or(0),
            // DPAPI no escribe en la entrada.
            pbData: data.as_ptr().cast_mut(),
        }
    }

    /// Copia la salida de DPAPI y libera su memoria.
    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if out.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: DPAPI devuelve `cbData` bytes válidos en `pbData`, reservados con LocalAlloc.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: memoria de DPAPI; se libera una sola vez.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        }
        v
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
        let (input, entropy) = (blob(data), blob(ENTROPY));
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: punteros a datos vivos durante la llamada; `out` lo rellena DPAPI.
        unsafe {
            CryptProtectData(
                &raw const input,
                PCWSTR::null(),
                Some(&raw const entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut out,
            )
        }
        .map_err(|_| SecretError)?;
        Ok(take(out))
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
        let (input, entropy) = (blob(data), blob(ENTROPY));
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: como en `protect`.
        unsafe {
            CryptUnprotectData(
                &raw const input,
                None,
                Some(&raw const entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut out,
            )
        }
        .map_err(|_| SecretError)?;
        Ok(take(out))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::SecretError;

    pub fn protect(_: &[u8]) -> Result<Vec<u8>, SecretError> {
        Err(SecretError)
    }

    pub fn unprotect(_: &[u8]) -> Result<Vec<u8>, SecretError> {
        Err(SecretError)
    }
}

/// Cifra para tu usuario de Windows en este equipo.
pub fn protect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
    imp::protect(data)
}

/// Descifra lo cifrado con [`protect`] (falla en otro equipo u otro usuario).
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
    imp::unprotect(data)
}

/// Guarda `secret` cifrado en `path`.
pub fn save(path: &std::path::Path, secret: &str) -> Result<(), SecretError> {
    let enc = protect(secret.as_bytes())?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|_| SecretError)?;
    }
    std::fs::write(path, enc).map_err(|_| SecretError)
}

/// Lee y descifra lo guardado con [`save`]; `None` si no hay o no se puede descifrar.
#[must_use]
pub fn load(path: &std::path::Path) -> Option<String> {
    let enc = std::fs::read(path).ok()?;
    String::from_utf8(unprotect(&enc).ok()?).ok()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_not_plain_text() {
        let s = "0123456789abcdef0123456789abcdef";
        let enc = protect(s.as_bytes()).unwrap();
        assert!(!enc.windows(s.len()).any(|w| w == s.as_bytes()), "no se guarda en claro");
        assert_eq!(unprotect(&enc).unwrap(), s.as_bytes());
        // Alterado, no se descifra.
        let mut bad = enc.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xff;
        assert!(unprotect(&bad).is_err());
    }
}
