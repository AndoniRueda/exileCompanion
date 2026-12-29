//! Rutas de la aplicación (research.md R10).
//!
//! - Configuración: `%APPDATA%\exileCompanion` (se conserva aunque se borre la caché, FR-020).
//! - Caché y logs: `%LOCALAPPDATA%\exileCompanion`.

use std::io;
use std::path::{Path, PathBuf};

const APP_DIR: &str = "exileCompanion";

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppPaths {
    /// Rutas estándar del usuario actual.
    pub fn standard() -> io::Result<Self> {
        let base = directories::BaseDirs::new()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no se encontró el perfil del usuario"))?;
        Ok(Self::from_bases(base.config_dir(), base.data_local_dir()))
    }

    /// Construye las rutas a partir de bases arbitrarias (útil en tests).
    #[must_use]
    pub fn from_bases(roaming: &Path, local: &Path) -> Self {
        let data_dir = local.join(APP_DIR);
        Self {
            config_dir: roaming.join(APP_DIR),
            logs_dir: data_dir.join("logs"),
            data_dir,
        }
    }

    /// Crea los directorios si no existen.
    pub fn ensure(&self) -> io::Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.logs_dir,
            &self.icons_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    #[must_use]
    pub fn cache_db(&self) -> PathBuf {
        self.data_dir.join("cache.sqlite")
    }

    /// Iconos oficiales descargados (spec 002 FR-011).
    #[must_use]
    pub fn icons_dir(&self) -> PathBuf {
        self.data_dir.join("icons")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_ensure() {
        let tmp = tempfile::tempdir().unwrap();
        let p = AppPaths::from_bases(&tmp.path().join("roaming"), &tmp.path().join("local"));
        p.ensure().unwrap();
        assert!(
            p.config_dir
                .ends_with(std::path::Path::new("roaming").join("exileCompanion"))
        );
        assert!(p.logs_dir.is_dir());
        assert_eq!(p.config_file().file_name().unwrap(), "config.toml");
        assert_eq!(p.cache_db().parent().unwrap(), p.data_dir);
        assert!(p.icons_dir().is_dir());
    }
}
