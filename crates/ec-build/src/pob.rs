//! Instalación de Path of Building 2, sus builds guardadas y los códigos de PoB (research R4, R5).
//! Todo en solo lectura.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use base64::Engine as _;

/// Carpeta de una instalación de PoB2 válida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pob2Install {
    pub dir: PathBuf,
    pub version: Option<String>,
}

/// Una build guardada en PoB2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildFile {
    /// Nombre relativo a la carpeta de builds, sin `.xml` («Carpeta/Mi build»).
    pub name: String,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
}

/// True si `dir` tiene lo que necesita el motor.
#[must_use]
pub fn is_pob2_dir(dir: &Path) -> bool {
    ["lua51.dll", "Launch.lua", "Modules/Main.lua"]
        .iter()
        .all(|f| dir.join(f).is_file())
        // PoB de PoE1 tiene los mismos archivos: el de PoE2 trae su árbol de PoE2.
        && dir.join("GameVersions.lua").is_file()
        && std::fs::read_to_string(dir.join("GameVersions.lua"))
            .is_ok_and(|s| s.contains("liveTargetVersion = \"0_"))
}

fn version_of(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("manifest.xml")).ok()?;
    let at = text.find("<Version")?;
    let rest = &text[at..];
    let n = rest.find("number=\"")? + 8;
    let end = rest[n..].find('"')?;
    Some(rest[n..n + end].to_owned())
}

fn candidates(configured: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = configured.map(Path::to_path_buf).into_iter().collect();
    if let Ok(dir) = std::env::var("EXILE_POB2_DIR") {
        out.push(PathBuf::from(dir));
    }
    for (var, rel) in [
        ("APPDATA", "Path of Building Community (PoE2)"),
        ("LOCALAPPDATA", "Programs/Path of Building Community (PoE2)"),
        ("ProgramFiles", "Path of Building Community (PoE2)"),
    ] {
        if let Ok(base) = std::env::var(var) {
            out.push(Path::new(&base).join(rel));
        }
    }
    out
}

/// Primera instalación válida: la configurada, `EXILE_POB2_DIR` y las rutas del instalador.
#[must_use]
pub fn find_pob2(configured: Option<&Path>) -> Option<Pob2Install> {
    candidates(configured)
        .into_iter()
        .find(|d| is_pob2_dir(d))
        .map(|dir| Pob2Install {
            version: version_of(&dir),
            dir,
        })
}

/// Carpeta de builds: la `buildPath` del `Settings.xml` de PoB2 si existe, si no
/// `Documentos\Path of Building (PoE2)\Builds`; en la versión portable, `<carpeta>/Builds`.
#[must_use]
pub fn builds_dir(install: &Pob2Install) -> Option<PathBuf> {
    let portable = install.dir.join("Builds");
    let user = directories::UserDirs::new()
        .and_then(|u| u.document_dir().map(|d| d.join("Path of Building (PoE2)")));
    for settings_dir in user.iter().chain(std::iter::once(&install.dir)) {
        if let Ok(xml) = std::fs::read_to_string(settings_dir.join("Settings.xml"))
            && let Some(p) = attr(&xml, "buildPath")
        {
            let p = PathBuf::from(p);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    if let Some(u) = user.map(|u| u.join("Builds")).filter(|d| d.is_dir()) {
        return Some(u);
    }
    portable.is_dir().then_some(portable)
}

fn attr(xml: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let at = xml.find(&key)? + key.len();
    let end = xml[at..].find('"')?;
    Some(unescape(&xml[at..at + end]))
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Builds `.xml` de la carpeta (y subcarpetas, un nivel), por nombre.
#[must_use]
pub fn list_builds(dir: &Path) -> Vec<BuildFile> {
    let mut out = Vec::new();
    collect(dir, dir, 0, &mut out);
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

fn collect(root: &Path, dir: &Path, depth: u8, out: &mut Vec<BuildFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            if depth < 2 {
                collect(root, &path, depth + 1, out);
            }
        } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml")) {
            let rel = path.strip_prefix(root).unwrap_or(&path).with_extension("");
            out.push(BuildFile {
                name: rel.to_string_lossy().replace('\\', "/"),
                modified: e.metadata().and_then(|m| m.modified()).ok(),
                path,
            });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeError {
    /// Es un enlace (pobb.in, poe.ninja…): no se descarga nada.
    Link,
    Invalid,
    NotPob2,
}

impl std::fmt::Display for CodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Link => "Es un enlace: abre la página y copia el código de PoB (la app no descarga nada)",
            Self::Invalid => "No es un código de PoB válido",
            Self::NotPob2 => "Es una build de Path of Building de PoE1, no de PoE2",
        })
    }
}

/// Límite del XML descomprimido (las builds reales ocupan ~150 KB).
const MAX_XML: u64 = 16 * 1024 * 1024;

/// Código de PoB (XML comprimido con zlib y en base64 url-safe) → XML.
pub fn decode_code(code: &str) -> Result<String, CodeError> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.starts_with("http://") || code.starts_with("https://") || code.contains("pobb.in/") {
        return Err(CodeError::Link);
    }
    let std = code.replace('-', "+").replace('_', "/");
    let std = std.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(std)
        .map_err(|_| CodeError::Invalid)?;
    let xml = inflate(&bytes).ok_or(CodeError::Invalid)?;
    check_xml(&xml).map(|()| xml)
}

fn inflate(bytes: &[u8]) -> Option<String> {
    let data = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(bytes, usize::try_from(MAX_XML).ok()?)
        .ok()?;
    String::from_utf8(data).ok()
}

/// XML de build: comprueba que es de PoB2.
pub fn check_xml(xml: &str) -> Result<(), CodeError> {
    if xml.contains("<PathOfBuilding2") {
        Ok(())
    } else if xml.contains("<PathOfBuilding") {
        Err(CodeError::NotPob2)
    } else {
        Err(CodeError::Invalid)
    }
}

/// Lee un XML de build (como mucho 16 MB).
pub fn read_build(path: &Path) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut xml = String::new();
    f.take(MAX_XML)
        .read_to_string(&mut xml)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    check_xml(&xml).map_err(|e| e.to_string())?;
    Ok(xml)
}

/// XML → código de PoB (para los tests y para copiar la build).
#[must_use]
pub fn encode_code(xml: &str) -> String {
    let z = miniz_oxide::deflate::compress_to_vec_zlib(xml.as_bytes(), 9);
    base64::engine::general_purpose::STANDARD
        .encode(z)
        .replace('+', "-")
        .replace('/', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<?xml version=\"1.0\"?><PathOfBuilding2><Build level=\"10\"/></PathOfBuilding2>";

    #[test]
    fn code_round_trips() {
        let code = encode_code(XML);
        assert!(!code.contains('+') && !code.contains('/'));
        assert_eq!(decode_code(&code).unwrap(), XML);
        // Con saltos de línea y sin relleno.
        let wrapped = format!("{}\n{}", &code[..10], code[10..].trim_end_matches('='));
        assert_eq!(decode_code(&wrapped).unwrap(), XML);
    }

    #[test]
    fn bad_codes_are_explained() {
        assert_eq!(decode_code("https://pobb.in/abc"), Err(CodeError::Link));
        assert_eq!(decode_code("hola mundo"), Err(CodeError::Invalid));
        let poe1 = encode_code("<PathOfBuilding><Build/></PathOfBuilding>");
        assert_eq!(decode_code(&poe1), Err(CodeError::NotPob2));
    }

    #[test]
    fn finds_install_and_builds() {
        let tmp = std::env::temp_dir().join(format!("ec-build-pob-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("Modules")).unwrap();
        for f in ["lua51.dll", "Launch.lua", "Modules/Main.lua"] {
            std::fs::write(tmp.join(f), "").unwrap();
        }
        assert!(!is_pob2_dir(&tmp), "sin GameVersions de PoE2");
        std::fs::write(tmp.join("GameVersions.lua"), "liveTargetVersion = \"3_0\"").unwrap();
        assert!(!is_pob2_dir(&tmp), "PoB de PoE1");
        std::fs::write(tmp.join("GameVersions.lua"), "liveTargetVersion = \"0_1\"").unwrap();
        std::fs::write(
            tmp.join("manifest.xml"),
            "<PoBVersion><Version number=\"0.28.0\"/></PoBVersion>",
        )
        .unwrap();
        let found = find_pob2(Some(&tmp)).unwrap();
        assert_eq!(found.version.as_deref(), Some("0.28.0"));

        let builds = tmp.join("Builds");
        std::fs::create_dir_all(builds.join("Liga")).unwrap();
        std::fs::write(builds.join("b.xml"), XML).unwrap();
        std::fs::write(builds.join("Liga/a.xml"), XML).unwrap();
        std::fs::write(builds.join("notas.txt"), "").unwrap();
        let list = list_builds(&builds);
        let names: Vec<_> = list.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["b", "Liga/a"]);
        assert_eq!(read_build(&list[0].path).unwrap(), XML);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn settings_build_path_is_read() {
        let xml = r#"<PathOfBuilding2><Misc buildPath="D:/Mis builds/" showTitlebarName="true"/></PathOfBuilding2>"#;
        assert_eq!(attr(xml, "buildPath").as_deref(), Some("D:/Mis builds/"));
    }
}
