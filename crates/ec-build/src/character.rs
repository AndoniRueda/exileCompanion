//! La build del personaje del jugador (spec 007 FR-008, FR-012; research R7–R8).
//!
//! El personaje llega a PoB2 con la importación del propio PoB2 (su conexión oficial con GGG). Aquí
//! solo se lee el resultado guardado en disco. La conexión propia con la API de GGG implementaría
//! [`CharacterSource`] cuando GGG admita aplicaciones nuevas; hoy no existe ningún código de red ni OAuth.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::pob::BuildFile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterBuild {
    pub file: BuildFile,
    pub character_hash: String,
}

/// De dónde sale el personaje del jugador.
pub trait CharacterSource {
    fn latest(&self) -> Option<CharacterBuild>;
}

/// `<Import … lastCharacterHash="…"/>` no vacío: PoB2 importó la build de un personaje.
#[must_use]
pub fn character_hash(xml: &str) -> Option<String> {
    let at = xml.find("<Import ")?;
    let tag = &xml[at..at + xml[at..].find('>')?];
    let key = "lastCharacterHash=\"";
    let s = tag.find(key)? + key.len();
    let end = tag[s..].find('"')?;
    let h = &tag[s..s + end];
    (!h.is_empty()).then(|| h.to_owned())
}

/// Las builds de la carpeta de PoB2.
pub struct PobFolder {
    pub dir: PathBuf,
}

/// Solo la cabecera del XML (la etiqueta `<Import>` está al principio de la build guardada).
fn head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 256 * 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

impl CharacterSource for PobFolder {
    fn latest(&self) -> Option<CharacterBuild> {
        let mut found: Vec<(SystemTime, CharacterBuild)> = crate::pob::list_builds(&self.dir)
            .into_iter()
            .filter_map(|file| {
                let xml = std::fs::read_to_string(&file.path)
                    .ok()
                    .or_else(|| head(&file.path))?;
                let character_hash = character_hash(&xml)?;
                Some((
                    file.modified.unwrap_or(SystemTime::UNIX_EPOCH),
                    CharacterBuild { file, character_hash },
                ))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.file.name.cmp(&b.1.file.name)));
        found.into_iter().next().map(|(_, c)| c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_imported_characters() {
        assert_eq!(
            character_hash(r#"<Import exportParty="false" lastCharacterHash="abc123" lastRealm="PoE2"/>"#)
                .as_deref(),
            Some("abc123")
        );
        assert_eq!(character_hash(r#"<Import lastCharacterHash="" />"#), None);
        assert_eq!(
            character_hash("<PathOfBuilding2><Build/></PathOfBuilding2>"),
            None
        );
    }

    #[test]
    fn latest_character_build_wins() {
        let dir = std::env::temp_dir().join(format!("ec-build-char-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let build =
            |hash: &str| format!("<PathOfBuilding2><Import lastCharacterHash=\"{hash}\"/></PathOfBuilding2>");
        std::fs::write(dir.join("guia.xml"), build("")).unwrap();
        std::fs::write(dir.join("viejo.xml"), build("h1")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(dir.join("nuevo.xml"), build("h2")).unwrap();
        let c = PobFolder { dir: dir.clone() }.latest().unwrap();
        assert_eq!(c.file.name, "nuevo");
        assert_eq!(c.character_hash, "h2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
