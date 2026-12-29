//! Datos del trade (IDs de stats) descargados en tiempo de ejecución y guardados 24 h (FR-010, research R3).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ec_items::{ModKind, template};

use crate::http::Http;
use crate::{SITE, TradeError};

/// Caducidad del fichero de stats en disco.
pub const MAX_AGE: Duration = Duration::from_hours(24);

/// Clave normalizada para comparar textos del juego con los del trade.
fn key(text: &str) -> String {
    let t = template(text)
        .replace("+#", "#")
        .replace("-#", "#")
        .to_ascii_lowercase();
    t.trim_end_matches(" (local)").to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    id: String,
    local: bool,
}

/// `(tipo, plantilla) → candidatos`.
#[derive(Debug, Default)]
pub struct StatIndex {
    map: HashMap<(String, String), Vec<Entry>>,
}

#[must_use]
pub fn kind_name(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Implicit => "implicit",
        ModKind::Explicit => "explicit",
        // El trade clasifica los stats de runas como «augment» (grupo «rune»).
        ModKind::Rune => "augment",
        ModKind::Enchant => "enchant",
        ModKind::Crafted => "crafted",
        ModKind::Fractured => "fractured",
        ModKind::Desecrated => "desecrated",
    }
}

impl StatIndex {
    pub fn from_json(json: &str) -> Result<Self, TradeError> {
        let v: serde_json::Value =
            serde_json::from_str(json).map_err(|e| TradeError::Format(e.to_string()))?;
        let groups = v["result"]
            .as_array()
            .ok_or_else(|| TradeError::Format("sin result".into()))?;
        let mut map: HashMap<(String, String), Vec<Entry>> = HashMap::new();
        for g in groups {
            for e in g["entries"].as_array().into_iter().flatten() {
                let (Some(id), Some(text), Some(kind)) =
                    (e["id"].as_str(), e["text"].as_str(), e["type"].as_str())
                else {
                    continue;
                };
                let local = text.ends_with("(Local)");
                map.entry((kind.to_owned(), key(text))).or_default().push(Entry {
                    id: id.to_owned(),
                    local,
                });
            }
        }
        if map.is_empty() {
            return Err(TradeError::Format("lista de stats vacía".into()));
        }
        Ok(Self { map })
    }

    /// ID del stat para un mod. `local` = el objeto es un arma o una armadura (los stats locales aplican).
    #[must_use]
    pub fn lookup(&self, kind: ModKind, text: &str, local: bool) -> Option<&str> {
        let k = key(text);
        let find = |k: &str| {
            let c = self.map.get(&(kind_name(kind).to_owned(), k.to_owned()))?;
            c.iter()
                .find(|e| e.local == local)
                .or_else(|| c.first())
                .map(|e| e.id.as_str())
        };
        if let Some(id) = find(&k) {
            return Some(id);
        }
        // «reduced» se busca como «increased» (el trade guarda la forma positiva con valor negativo).
        for (a, b) in [("reduced", "increased"), ("less", "more")] {
            if k.contains(a)
                && let Some(id) = find(&k.replace(a, b))
            {
                return Some(id);
            }
        }
        None
    }

    #[must_use]
    pub fn pseudo(&self, id: &str) -> bool {
        self.map.values().flatten().any(|e| e.id == id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Bases de objetos (sin únicos), para encontrar la base dentro del nombre de un objeto mágico.
#[derive(Debug, Default)]
pub struct Bases {
    names: Vec<String>,
}

impl Bases {
    pub fn from_json(json: &str) -> Result<Self, TradeError> {
        let v: serde_json::Value =
            serde_json::from_str(json).map_err(|e| TradeError::Format(e.to_string()))?;
        let groups = v["result"]
            .as_array()
            .ok_or_else(|| TradeError::Format("sin result".into()))?;
        let mut names: Vec<String> = groups
            .iter()
            .flat_map(|g| g["entries"].as_array().into_iter().flatten())
            .filter(|e| e.get("name").is_none())
            .filter_map(|e| e["type"].as_str().map(str::to_owned))
            .collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Err(TradeError::Format("lista de bases vacía".into()));
        }
        Ok(Self { names })
    }

    /// Base contenida en el nombre de un objeto mágico («Ample Ultimate Life Flask of the Surgeon» →
    /// «Ultimate Life Flask»): la más larga que aparece como palabras completas.
    #[must_use]
    pub fn resolve(&self, magic_name: &str) -> Option<&str> {
        let padded = format!(" {magic_name} ");
        self.names
            .iter()
            .filter(|b| padded.contains(&format!(" {b} ")))
            .max_by_key(|b| b.len())
            .map(String::as_str)
    }
}

/// Stats y bases del trade con su caché en disco.
pub struct TradeData {
    pub index: StatIndex,
    pub bases: Bases,
}

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MAX_AGE)
}

/// Fichero de datos del trade: de disco si tiene menos de 24 h; si no, una descarga. Sin conexión, la
/// copia antigua si existe.
fn load_one<T>(
    dir: &Path,
    kind: &str,
    get: &mut dyn FnMut(&str) -> Result<String, TradeError>,
    parse: impl Fn(&str) -> Result<T, TradeError>,
) -> Result<T, TradeError> {
    let path: PathBuf = dir.join(format!("{kind}.json"));
    if fresh(&path)
        && let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(v) = parse(&text)
    {
        return Ok(v);
    }
    let downloaded =
        get(&format!("{SITE}/api/trade2/data/{kind}")).and_then(|body| parse(&body).map(|v| (v, body)));
    match downloaded {
        Ok((v, body)) => {
            let _ = std::fs::create_dir_all(dir);
            let tmp = dir.join(format!("{kind}.json.tmp"));
            if std::fs::write(&tmp, &body).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
            Ok(v)
        }
        Err(e) => std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| parse(&t).ok())
            .ok_or(e),
    }
}

impl TradeData {
    /// Carga con un descargador propio (el de `Client::trade_data` pasa por el limitador).
    pub fn load_with(
        dir: &Path,
        get: &mut dyn FnMut(&str) -> Result<String, TradeError>,
    ) -> Result<Self, TradeError> {
        Ok(Self {
            index: load_one(dir, "stats", get, StatIndex::from_json)?,
            // Sin bases solo se pierde la búsqueda de objetos mágicos: no es motivo para fallar.
            bases: load_one(dir, "items", get, Bases::from_json).unwrap_or_default(),
        })
    }

    /// Carga sin limitador (solo para herramientas locales de prueba).
    pub fn load(dir: &Path, http: &dyn Http) -> Result<Self, TradeError> {
        Self::load_with(dir, &mut |url| {
            let r = http.get(url).map_err(|_| TradeError::Network)?;
            if r.status == 200 {
                Ok(r.body)
            } else {
                Err(TradeError::Http(r.status))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const STATS: &str = r##"{"result":[
      {"id":"pseudo","label":"Pseudo","entries":[
        {"id":"pseudo.pseudo_total_elemental_resistance","text":"+#% total Elemental Resistance","type":"pseudo"}]},
      {"id":"explicit","label":"Explicit","entries":[
        {"id":"explicit.stat_3299347043","text":"# to maximum Life","type":"explicit"},
        {"id":"explicit.stat_4220027924","text":"#% to Cold Resistance","type":"explicit"},
        {"id":"explicit.stat_210067635","text":"#% increased Attack Speed (Local)","type":"explicit"},
        {"id":"explicit.stat_681332047","text":"#% increased Attack Speed","type":"explicit"},
        {"id":"explicit.stat_1940865751","text":"Adds # to # Physical Damage","type":"explicit"},
        {"id":"explicit.stat_983749596","text":"#% increased maximum Life","type":"explicit"}]},
      {"id":"implicit","label":"Implicit","entries":[
        {"id":"implicit.stat_3372524247","text":"#% to Fire Resistance","type":"implicit"}]}
    ]}"##;

    #[test]
    fn lookup_by_template_kind_and_locality() {
        let i = StatIndex::from_json(STATS).unwrap();
        assert_eq!(
            i.lookup(ModKind::Explicit, "+78 to maximum Life", false),
            Some("explicit.stat_3299347043")
        );
        assert_eq!(
            i.lookup(ModKind::Explicit, "+12% to Cold Resistance", false),
            Some("explicit.stat_4220027924")
        );
        assert_eq!(
            i.lookup(ModKind::Implicit, "+28% to Fire Resistance", false),
            Some("implicit.stat_3372524247")
        );
        assert_eq!(
            i.lookup(ModKind::Explicit, "+28% to Fire Resistance", false),
            None,
            "otro tipo"
        );
        assert_eq!(
            i.lookup(ModKind::Explicit, "25% increased Attack Speed", true),
            Some("explicit.stat_210067635")
        );
        assert_eq!(
            i.lookup(ModKind::Explicit, "8% increased Attack Speed", false),
            Some("explicit.stat_681332047")
        );
        assert_eq!(
            i.lookup(ModKind::Explicit, "10% reduced maximum Life", false),
            Some("explicit.stat_983749596")
        );
        assert_eq!(i.lookup(ModKind::Explicit, "Something unknown", false), None);
    }

    #[test]
    fn real_stats_file_parses() {
        // Fichero real grabado del trade (si está disponible en local; no se sube por tamaño).
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stats.json");
        if let Ok(t) = std::fs::read_to_string(p) {
            let i = StatIndex::from_json(&t).unwrap();
            assert!(i.len() > 5000);
            assert!(
                i.lookup(ModKind::Explicit, "+34% to Lightning Resistance", false)
                    .is_some()
            );
        }
    }

    #[test]
    fn magic_names_resolve_to_their_base() {
        let b = Bases::from_json(
            r#"{"result":[{"id":"flask","entries":[{"type":"Life Flask"},{"type":"Ultimate Life Flask"}]},
               {"id":"accessory","entries":[{"type":"Ruby Ring"},{"type":"Gold Ring","name":"Andvarius","flags":{"unique":true}}]}]}"#,
        )
        .unwrap();
        assert_eq!(
            b.resolve("Ample Ultimate Life Flask of the Surgeon"),
            Some("Ultimate Life Flask")
        );
        assert_eq!(b.resolve("Glinting Ruby Ring of the Fox"), Some("Ruby Ring"));
        assert_eq!(b.resolve("Something Else"), None);
    }

    #[test]
    fn bad_json_is_an_error_not_a_panic() {
        assert!(StatIndex::from_json("{").is_err());
        assert!(StatIndex::from_json(r#"{"result":[]}"#).is_err());
    }
}
