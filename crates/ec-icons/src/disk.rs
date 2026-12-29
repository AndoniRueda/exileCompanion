//! Caché de iconos en disco: bytes originales, escritura atómica (research R4).

use std::io;
use std::path::{Path, PathBuf};

/// Lee el icono si existe (`Ok(None)` si no está).
pub fn read(dir: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(dir.join(name)) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Escribe en un temporal y lo renombra: un corte a medias nunca deja un icono truncado con el nombre final.
pub fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let final_path = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, &final_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(final_path)
}

/// Borra un icono que no se puede decodificar (se volverá a descargar una vez).
pub fn remove(dir: &Path, name: &str) {
    let _ = std::fs::remove_file(dir.join(name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("icons");
        assert_eq!(read(&dir, "a.png").unwrap(), None);
        write(&dir, "a.png", b"123").unwrap();
        write(&dir, "a.png", b"4567").unwrap();
        assert_eq!(read(&dir, "a.png").unwrap().unwrap(), b"4567");
        assert!(!dir.join("a.png.tmp").exists());
        remove(&dir, "a.png");
        assert_eq!(read(&dir, "a.png").unwrap(), None);
    }
}
