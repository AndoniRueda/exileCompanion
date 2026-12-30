//! Árbol de pasivas de PoB2 (`TreeData/<versión>/tree.json`, solo lectura) para dibujarlo y para
//! recortar el árbol de la guía a los puntos del jugador (spec 007 FR-004, FR-005; research R1–R2).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use serde_json::Value;

/// Conexión que PoB2 no dibuja.
const HIDDEN: i64 = 2_147_483_647;
/// Margen entre el nodo de ascendencia más alejado y el borde de su fondo.
const ASC_MARGIN: f32 = 160.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Small,
    Notable,
    Keystone,
    Jewel,
    Attribute,
    ClassStart,
    AscendancyStart,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeNode {
    pub id: u32,
    pub name: String,
    pub stats: Vec<String>,
    pub kind: NodeKind,
    pub pos: (f32, f32),
    /// Centro del grupo y radio de su órbita: dos nodos de la misma órbita se unen con un arco.
    pub center: (f32, f32),
    pub radius: f32,
    pub ascendancy: Option<String>,
    /// Clases que empiezan aquí.
    pub class_start: Vec<String>,
    /// Ruta del icono en las hojas de PoB2 (`Art/2DArt/SkillIcons/…dds`, spec 009).
    pub icon: Option<String>,
    /// Solo decorativo (las «Mastery» de PoE2): no se asigna ni tiene stats.
    pub only_image: bool,
}

/// Conexión entre dos nodos; `arc` es el radio con signo (0 = recta).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub a: u32,
    pub b: u32,
    pub arc: f32,
}

#[derive(Debug, Clone, Default)]
pub struct TreeData {
    pub version: String,
    pub nodes: HashMap<u32, TreeNode>,
    pub links: Vec<Link>,
    neighbours: HashMap<u32, Vec<u32>>,
    pub bounds: (f32, f32, f32, f32),
    /// Fondo de cada ascendencia (nombre → imagen de PoB2 y lado). Sus nodos se mueven al centro del
    /// árbol, como en el juego, y el fondo se dibuja ahí (spec 009).
    pub ascendancy_art: HashMap<String, (String, f32)>,
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

impl TreeData {
    /// Lee el árbol de la versión de la build desde la instalación de PoB2.
    pub fn load(pob_dir: &Path, version: &str) -> Result<Self, String> {
        let path = pob_dir.join("TreeData").join(version).join("tree.json");
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text, version)
    }

    // Un solo recorrido de tree.json: grupos, nodos, posiciones, conexiones y vecinos van juntos.
    #[allow(clippy::too_many_lines)]
    pub fn parse(text: &str, version: &str) -> Result<Self, String> {
        let d: Value = serde_json::from_str(text).map_err(|e| format!("tree.json ilegible: {e}"))?;
        let groups = d
            .get("groups")
            .and_then(Value::as_array)
            .ok_or("tree.json sin groups")?;
        let constants = d.get("constants").ok_or("tree.json sin constants")?;
        let radii: Vec<f64> = constants
            .get("orbitRadii")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |a| a.iter().map(num).collect());
        let angles: Vec<Vec<f64>> = constants
            .get("orbitAnglesByOrbit")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |a| {
                a.iter()
                    .map(|o| {
                        o.as_array()
                            .map_or_else(Vec::new, |x| x.iter().map(num).collect())
                    })
                    .collect()
            });
        let raw = d
            .get("nodes")
            .and_then(Value::as_object)
            .ok_or("tree.json sin nodes")?;
        // Centro del fondo de cada ascendencia: sus nodos se trasladan al centro del árbol.
        let mut asc_center: HashMap<String, (f32, f32)> = HashMap::new();
        let mut ascendancy_art = HashMap::new();
        for c in d.get("classes").and_then(Value::as_array).into_iter().flatten() {
            for a in c
                .get("ascendancies")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (Some(name), Some(bg)) = (a.get("name").and_then(Value::as_str), a.get("background"))
                else {
                    continue;
                };
                #[allow(clippy::cast_possible_truncation)]
                asc_center.insert(name.to_owned(), (num(&bg["x"]) as f32, num(&bg["y"]) as f32));
                if let Some(img) = bg.get("image").and_then(Value::as_str) {
                    #[allow(clippy::cast_possible_truncation)]
                    ascendancy_art.insert(name.to_owned(), (img.to_owned(), num(&bg["width"]) as f32));
                }
            }
        }
        let mut nodes = HashMap::with_capacity(raw.len());
        let mut links = Vec::new();
        let mut neighbours: HashMap<u32, Vec<u32>> = HashMap::new();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (key, n) in raw {
            let Ok(id) = key.parse::<u32>() else { continue };
            // Los grupos van numerados desde 1.
            let Some(g) = n
                .get("group")
                .and_then(Value::as_u64)
                .and_then(|g| usize::try_from(g).ok())
                .and_then(|g| groups.get(g.checked_sub(1)?))
            else {
                continue;
            };
            let orbit = n
                .get("orbit")
                .and_then(Value::as_u64)
                .and_then(|o| usize::try_from(o).ok())
                .unwrap_or(0);
            let index = n
                .get("orbitIndex")
                .and_then(Value::as_u64)
                .and_then(|o| usize::try_from(o).ok())
                .unwrap_or(0);
            let r = radii.get(orbit).copied().unwrap_or(0.0);
            let a = angles
                .get(orbit)
                .and_then(|o| o.get(index))
                .copied()
                .unwrap_or(0.0);
            #[allow(clippy::cast_possible_truncation)]
            let pos = (
                (num(&g["x"]) + r * a.sin()) as f32,
                (num(&g["y"]) - r * a.cos()) as f32,
            );
            #[allow(clippy::cast_possible_truncation)]
            let (center, radius) = ((num(&g["x"]) as f32, num(&g["y"]) as f32), r as f32);
            let shift = n
                .get("ascendancyName")
                .and_then(Value::as_str)
                .and_then(|a| asc_center.get(a))
                .copied()
                .unwrap_or((0.0, 0.0));
            let pos = (pos.0 - shift.0, pos.1 - shift.1);
            let center = (center.0 - shift.0, center.1 - shift.1);
            min_x = min_x.min(pos.0);
            min_y = min_y.min(pos.1);
            max_x = max_x.max(pos.0);
            max_y = max_y.max(pos.1);
            let flag = |k: &str| n.get(k).and_then(Value::as_bool).unwrap_or(false);
            let class_start: Vec<String> = crate::strings(n.get("classesStart").unwrap_or(&Value::Null));
            let kind = if !class_start.is_empty() {
                NodeKind::ClassStart
            } else if flag("isAscendancyStart") {
                NodeKind::AscendancyStart
            } else if flag("isKeystone") {
                NodeKind::Keystone
            } else if flag("isJewelSocket") {
                NodeKind::Jewel
            } else if flag("isNotable") {
                NodeKind::Notable
            } else if flag("isAttribute") {
                NodeKind::Attribute
            } else {
                NodeKind::Small
            };
            for c in n
                .get("connections")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (Some(other), orbit) = (
                    c.get("id")
                        .and_then(Value::as_u64)
                        .and_then(|v| u32::try_from(v).ok()),
                    c.get("orbit").and_then(Value::as_i64).unwrap_or(0),
                ) else {
                    continue;
                };
                neighbours.entry(id).or_default().push(other);
                neighbours.entry(other).or_default().push(id);
                if orbit != HIDDEN {
                    let r = radii
                        .get(usize::try_from(orbit.unsigned_abs()).unwrap_or(0))
                        .copied()
                        .unwrap_or(0.0);
                    #[allow(clippy::cast_possible_truncation)]
                    let arc = (if orbit < 0 { -r } else { r }) as f32;
                    links.push(Link { a: id, b: other, arc });
                }
            }
            nodes.insert(
                id,
                TreeNode {
                    id,
                    name: n.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
                    stats: crate::strings(n.get("stats").unwrap_or(&Value::Null)),
                    kind,
                    pos,
                    center,
                    radius,
                    ascendancy: n.get("ascendancyName").and_then(Value::as_str).map(str::to_owned),
                    class_start,
                    icon: n.get("icon").and_then(Value::as_str).map(str::to_owned),
                    only_image: flag("isOnlyImage"),
                },
            );
        }
        for v in neighbours.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        links.retain(|l| nodes.contains_key(&l.a) && nodes.contains_key(&l.b));
        // El fondo de tree.json (1500) es más pequeño que lo que ocupan sus nodos (hasta ~1400 del
        // centro): se agranda para que todos queden dentro, con margen para el marco del nodo.
        for n in nodes.values() {
            if let Some((_, side)) = n.ascendancy.as_ref().and_then(|a| ascendancy_art.get_mut(a)) {
                let reach = n.pos.0.hypot(n.pos.1);
                *side = side.max(2.0 * (reach + ASC_MARGIN));
            }
        }
        if nodes.is_empty() {
            return Err("tree.json sin nodos".to_owned());
        }
        Ok(Self {
            version: version.to_owned(),
            nodes,
            links,
            neighbours,
            bounds: (min_x, min_y, max_x, max_y),
            ascendancy_art,
        })
    }

    #[must_use]
    pub fn neighbours(&self, id: u32) -> &[u32] {
        self.neighbours.get(&id).map_or(&[][..], Vec::as_slice)
    }

    /// Nodos que cuestan un punto de pasiva (ni inicio de clase ni ascendencia).
    #[must_use]
    pub fn costs_point(&self, id: u32) -> bool {
        self.nodes.get(&id).is_some_and(|n| {
            n.ascendancy.is_none() && !matches!(n.kind, NodeKind::ClassStart | NodeKind::AscendancyStart)
        })
    }

    /// Recorta `nodes` hasta `points` puntos quitando hojas (un solo vecino asignado, así no se rompe
    /// el camino) de menor ganancia. Devuelve lo que queda y lo quitado, en orden de quitado.
    #[must_use]
    pub fn trim_to<S: std::hash::BuildHasher>(
        &self,
        nodes: &BTreeSet<u32>,
        gain: &HashMap<u32, f64, S>,
        points: u32,
    ) -> (BTreeSet<u32>, Vec<u32>) {
        let mut keep = nodes.clone();
        let mut removed = Vec::new();
        let cost = |k: &BTreeSet<u32>| {
            u32::try_from(k.iter().filter(|id| self.costs_point(**id)).count()).unwrap_or(u32::MAX)
        };
        while cost(&keep) > points {
            let leaf = keep
                .iter()
                .copied()
                .filter(|id| self.costs_point(*id))
                .filter(|id| self.neighbours(*id).iter().filter(|n| keep.contains(n)).count() <= 1)
                .min_by(|a, b| {
                    let (ga, gb) = (
                        gain.get(a).copied().unwrap_or(0.0),
                        gain.get(b).copied().unwrap_or(0.0),
                    );
                    ga.partial_cmp(&gb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.cmp(b))
                });
            let Some(id) = leaf else { break };
            keep.remove(&id);
            removed.push(id);
        }
        (keep, removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inicio (1) — 2 — 3 — 4 y 2 — 5; con ascendencia 9.
    const MINI: &str = r#"{
        "constants": {"orbitRadii": [0, 100], "orbitAnglesByOrbit": [[0], [0, 1.5707963267949, 3.1415926535898]]},
        "groups": [{"x": 0, "y": 0}, {"x": 1000, "y": 0}],
        "nodes": {
            "1": {"group": 1, "orbit": 0, "orbitIndex": 0, "name": "Start", "stats": [], "classesStart": ["Sorceress"], "connections": [{"id": 2, "orbit": 0}]},
            "2": {"group": 2, "orbit": 0, "orbitIndex": 0, "name": "Two", "stats": ["+10 Int"], "connections": [{"id": 3, "orbit": 1}, {"id": 5, "orbit": 0}]},
            "3": {"group": 2, "orbit": 1, "orbitIndex": 1, "name": "Three", "stats": [], "isNotable": true, "connections": [{"id": 4, "orbit": 2147483647}]},
            "4": {"group": 2, "orbit": 1, "orbitIndex": 2, "name": "Four", "stats": [], "isKeystone": true, "connections": []},
            "5": {"group": 2, "orbit": 1, "orbitIndex": 0, "name": "Five", "stats": [], "connections": []},
            "9": {"group": 1, "orbit": 1, "orbitIndex": 0, "name": "Asc", "stats": [], "ascendancyName": "Stormweaver", "connections": []}
        }
    }"#;

    #[test]
    fn positions_and_links() {
        let t = TreeData::parse(MINI, "x").unwrap();
        assert_eq!(t.nodes.len(), 6);
        assert_eq!(t.nodes[&1].kind, NodeKind::ClassStart);
        assert_eq!(t.nodes[&3].kind, NodeKind::Notable);
        assert_eq!(t.nodes[&4].kind, NodeKind::Keystone);
        // Órbita 1, ángulo 90°: a la derecha del grupo.
        let p = t.nodes[&3].pos;
        assert!((p.0 - 1100.0).abs() < 0.01 && p.1.abs() < 0.01, "{p:?}");
        // Ángulo 0: arriba (y negativa).
        assert!((t.nodes[&5].pos.1 + 100.0).abs() < 0.01);
        assert_eq!(t.neighbours(2), [1, 3, 5]);
        // La conexión oculta une los nodos pero no se dibuja.
        assert_eq!(t.neighbours(4), [3]);
        assert!(!t.links.iter().any(|l| l.a == 3 && l.b == 4));
        assert!(
            t.links
                .iter()
                .any(|l| l.a == 2 && l.b == 3 && (l.arc - 100.0).abs() < 0.01)
        );
    }

    #[test]
    fn trim_removes_low_gain_leaves_only() {
        let t = TreeData::parse(MINI, "x").unwrap();
        let nodes: BTreeSet<u32> = [1, 2, 3, 4, 5, 9].into_iter().collect();
        assert!(!t.costs_point(1) && !t.costs_point(9));
        let gain: HashMap<u32, f64> = [(2, 50.0), (3, 1.0), (4, 30.0), (5, 5.0)].into_iter().collect();
        // 4 puntos (2, 3, 4, 5) → caben 2: se quita la hoja 5 (5) y luego la 4 (30), nunca la 3,
        // que sostiene a la 4 mientras está.
        let (keep, removed) = t.trim_to(&nodes, &gain, 2);
        assert_eq!(removed, [5, 4]);
        assert_eq!(keep.into_iter().collect::<Vec<_>>(), [1, 2, 3, 9]);
    }
}
