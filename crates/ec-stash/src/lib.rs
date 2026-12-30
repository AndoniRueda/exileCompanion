//! Valoración del alijo a partir de tus anuncios públicos (spec 004, contracts/stash.md).
//!
//! Sin red ni UI: reconstruye las pestañas, valora cada objeto según su fuente, suma totales y compara
//! snapshots. Solo trata anuncios de la cuenta del usuario.

use std::collections::{BTreeMap, HashMap, HashSet};

use ec_trade::client::ListedItem;
use serde_json::Value;

/// Lado de la pestaña normal y de la cuádruple.
pub const GRID_NORMAL: u32 = 12;
pub const GRID_QUAD: u32 = 24;

/// De dónde sale el valor de un objeto (research R5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// Caché de intercambiables (nombre × montón).
    Exchange,
    /// Precio histórico de únicos (poe2scout).
    Unique,
    /// Tasación con el trade (cola).
    Appraisal,
    /// Precio pedido por ti: aún sin tasar.
    Asked,
    /// Raro con mods bajos: sin valor de mercado, sin gastar una búsqueda en el trade.
    Junk,
}

impl Source {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exchange => "exchange",
            Self::Unique => "unique",
            Self::Appraisal => "appraisal",
            Self::Asked => "asked",
            Self::Junk => "junk",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "exchange" => Self::Exchange,
            "unique" => Self::Unique,
            "appraisal" => Self::Appraisal,
            "junk" => Self::Junk,
            _ => Self::Asked,
        }
    }

    /// Cuenta como tasado para el % (FR-004a).
    #[must_use]
    pub fn appraised(self) -> bool {
        self != Self::Asked
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Valued {
    pub ex: f64,
    pub source: Source,
}

/// Objeto de una pestaña.
#[derive(Debug, Clone, PartialEq)]
pub struct StashItem {
    pub listing_id: String,
    pub tab: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub item: ListedItem,
    /// JSON `item` del anuncio, para tasarlo (`listed_to_item`).
    pub raw: Value,
    pub stack: Option<u32>,
    /// Precio pedido: (cantidad, moneda del trade).
    pub asked: Option<(f64, String)>,
    pub value: Option<Valued>,
    /// Colocado por la app (pestaña especial): su posición no es la del juego.
    pub packed: bool,
}

impl StashItem {
    /// Desde un resultado de lectura del trade (`result[i]`).
    #[must_use]
    /// Los anuncios del mercader no son del alijo y dan `None`.
    pub fn from_listing(r: &Value) -> Option<Self> {
        if ec_trade::is_merchant(r) {
            return None;
        }
        let listing_id = r["id"].as_str()?.to_owned();
        let stash = &r["listing"]["stash"];
        let n = |v: &Value, d: u32| v.as_u64().and_then(|x| u32::try_from(x).ok()).unwrap_or(d);
        let item = &r["item"];
        Some(Self {
            listing_id,
            tab: stash["name"].as_str().unwrap_or("?").to_owned(),
            x: n(&stash["x"], 0),
            y: n(&stash["y"], 0),
            w: n(&item["w"], 1).max(1),
            h: n(&item["h"], 1).max(1),
            item: ec_trade::listed_item(item),
            stack: item["stackSize"].as_u64().and_then(|x| u32::try_from(x).ok()),
            asked: ec_trade::asked_price(r),
            raw: item.clone(),
            value: None,
            packed: false,
        })
    }

    #[must_use]
    pub fn is_rare(&self) -> bool {
        self.item.frame == 2
    }

    #[must_use]
    pub fn is_unique(&self) -> bool {
        self.item.frame == 3
    }
}

/// Pestaña reconstruida: nombre, lado de la rejilla e índices de sus objetos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub name: String,
    pub grid: u32,
    pub items: Vec<usize>,
    /// Pestaña especial (únicos, currency, mapas…): el trade no da su cuadrícula y los objetos se
    /// colocan aquí ordenados por clase, no como en el juego.
    pub special: bool,
}

/// Primera posición libre (de arriba abajo, de izquierda a derecha) en `cols` columnas.
pub fn free_spot<S: std::hash::BuildHasher>(
    taken: &mut HashSet<(u32, u32), S>,
    cols: u32,
    w: u32,
    h: u32,
) -> (u32, u32) {
    let w = w.min(cols);
    for y in 0..1000 {
        for x in 0..=(cols - w) {
            if (0..w).all(|dx| (0..h).all(|dy| !taken.contains(&(x + dx, y + dy)))) {
                for dx in 0..w {
                    for dy in 0..h {
                        taken.insert((x + dx, y + dy));
                    }
                }
                return (x, y);
            }
        }
    }
    (0, 0)
}

/// ¿Las posiciones del trade no forman una cuadrícula real? (se solapan o se salen de 24×24).
fn is_special(items: &[StashItem], idx: &[usize]) -> bool {
    let mut taken = HashSet::new();
    idx.iter().any(|&i| {
        let it = &items[i];
        if it.x + it.w > GRID_QUAD || it.y + it.h > GRID_QUAD {
            return true;
        }
        let mut clash = false;
        for dx in 0..it.w {
            for dy in 0..it.h {
                clash |= !taken.insert((it.x + dx, it.y + dy));
            }
        }
        clash
    })
}

/// Clase del objeto («Rings», «Body Armour»…) para ordenar las pestañas especiales.
fn class_of(it: &StashItem) -> String {
    it.raw["properties"][0]["name"]
        .as_str()
        .filter(|n| !n.contains('{'))
        .unwrap_or(&it.item.base)
        .to_owned()
}

/// Agrupa los objetos por pestaña, en orden de nombre; 24×24 si algo no cabe en 12×12 (research R2).
/// En las pestañas especiales recoloca los objetos (por clase y sin solaparse).
pub fn build_tabs(items: &mut [StashItem]) -> Vec<Tab> {
    let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, it) in items.iter().enumerate() {
        by.entry(it.tab.clone()).or_default().push(i);
    }
    by.into_iter()
        .map(|(name, mut idx)| {
            let special = idx.iter().any(|&i| items[i].packed) || is_special(items, &idx);
            if special {
                idx.sort_by_cached_key(|&i| (class_of(&items[i]), items[i].x, items[i].item.name.clone()));
                let area: u32 = idx.iter().map(|&i| items[i].w * items[i].h).sum();
                let cols = if area <= GRID_NORMAL * GRID_NORMAL * 3 / 4 {
                    GRID_NORMAL
                } else {
                    GRID_QUAD
                };
                let mut taken = HashSet::new();
                for &i in &idx {
                    let (x, y) = free_spot(&mut taken, cols, items[i].w, items[i].h);
                    items[i].x = x;
                    items[i].y = y;
                    items[i].packed = true;
                }
            }
            let side = idx
                .iter()
                .map(|&i| (items[i].x + items[i].w).max(items[i].y + items[i].h))
                .max()
                .unwrap_or(0);
            let grid = if side <= GRID_NORMAL {
                GRID_NORMAL
            } else {
                side.max(GRID_QUAD)
            };
            Tab {
                name,
                grid,
                items: idx,
                special,
            }
        })
        .collect()
}

/// Precios disponibles para valorar (los pone la app desde la caché).
pub trait Prices {
    /// Exalted por unidad de un intercambiable, por nombre.
    fn exchange(&self, name: &str) -> Option<f64>;
    /// Exalted de un único por nombre y base.
    fn unique(&self, name: &str, base: &str) -> Option<f64>;
    /// Tasación vigente de un anuncio (Exalted).
    fn appraisal(&self, listing_id: &str) -> Option<f64>;
    /// Exalted por unidad de una moneda del trade (`divine`, `chaos`, `exalted`…).
    fn rate(&self, currency: &str) -> Option<f64>;
}

/// Valor de un objeto por orden de fuente: intercambiable, único, tasación, precio pedido.
#[must_use]
pub fn value_of(it: &StashItem, p: &dyn Prices) -> Option<Valued> {
    let frame = it.item.frame;
    // Normales, mágicos y raros no son intercambiables por nombre (el nombre es la base).
    if !matches!(frame, 0..=3)
        && let Some(u) = p.exchange(&it.item.base)
    {
        let n = f64::from(it.stack.unwrap_or(1));
        return Some(Valued {
            ex: u * n,
            source: Source::Exchange,
        });
    }
    if frame == 3
        && let Some(v) = p.unique(&it.item.name, &it.item.base)
    {
        return Some(Valued {
            ex: v,
            source: Source::Unique,
        });
    }
    if let Some(v) = p.appraisal(&it.listing_id) {
        return Some(Valued {
            ex: v,
            source: Source::Appraisal,
        });
    }
    if frame == 2 && !it.raw.is_null() && !worth_searching(&it.raw) {
        return Some(Valued {
            ex: 0.0,
            source: Source::Junk,
        });
    }
    let (amount, cur) = it.asked.as_ref()?;
    Some(Valued {
        ex: amount * p.rate(cur)?,
        source: Source::Asked,
    })
}

pub fn value_all(items: &mut [StashItem], p: &dyn Prices) {
    for it in items {
        it.value = value_of(it, p);
    }
}

/// Mínimo de mods buenos (tier 1–2) para que un raro merezca una búsqueda.
pub const GOOD_MODS_MIN: usize = 2;

/// Número del tier del trade (`"P2"` → 2, `"S1"` → 1); en `PoE2` el 1 es el mejor.
fn tier_number(t: &str) -> Option<u32> {
    t.trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .parse()
        .ok()
}

fn mods_of<'a>(item: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    item[key].as_array().into_iter().flatten()
}

/// Mods de tier 1–2 de un objeto (JSON `item` del trade; los híbridos cuentan una vez).
#[must_use]
pub fn good_mods(item: &Value) -> usize {
    ["explicitMods", "fracturedMods", "desecratedMods"]
        .iter()
        .flat_map(|k| mods_of(item, k))
        .filter(|m| {
            m["mods"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x["tier"].as_str().and_then(tier_number))
                .any(|t| t <= 2)
        })
        .count()
}

/// ¿Merece este raro una búsqueda en el trade? Sí si tiene al menos `GOOD_MODS_MIN` mods de tier 1–2,
/// algún mod fracturado o +nivel de gemas; también si el trade no da los tiers (no se puede juzgar).
#[must_use]
pub fn worth_searching(item: &Value) -> bool {
    let has_tiers = ["explicitMods", "fracturedMods"]
        .iter()
        .flat_map(|k| mods_of(item, k))
        .any(|m| !m["mods"][0]["tier"].is_null());
    if !has_tiers {
        return true;
    }
    let text = |m: &Value| {
        m["description"]
            .as_str()
            .or_else(|| m.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let gem_levels = ["explicitMods", "fracturedMods", "desecratedMods", "implicitMods"]
        .iter()
        .flat_map(|k| mods_of(item, k))
        .any(|m| text(m).contains("to Level of all"));
    good_mods(item) >= GOOD_MODS_MIN || mods_of(item, "fracturedMods").next().is_some() || gem_levels
}

/// Lo que hay que tasar en cola: raros, y únicos sin precio histórico (FR-005).
#[must_use]
pub fn needs_appraisal(it: &StashItem) -> bool {
    match it.value.map(|v| v.source) {
        Some(Source::Exchange | Source::Unique | Source::Appraisal | Source::Junk) => false,
        _ => it.is_rare() || it.is_unique(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Totals {
    pub total_ex: f64,
    pub appraised_ex: f64,
    pub items: usize,
}

impl Totals {
    /// Porcentaje del valor que ya está tasado (0–100).
    #[must_use]
    pub fn appraised_pct(&self) -> f64 {
        if self.total_ex > 0.0 {
            (self.appraised_ex / self.total_ex * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        }
    }
}

#[must_use]
pub fn totals<'a>(items: impl IntoIterator<Item = &'a StashItem>) -> Totals {
    let mut t = Totals::default();
    for it in items {
        t.items += 1;
        if let Some(v) = it.value {
            t.total_ex += v.ex;
            if v.source.appraised() {
                t.appraised_ex += v.ex;
            }
        }
    }
    t
}

/// Cambios entre dos snapshots, por id de anuncio (research R6).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Diff {
    /// (nombre, valor) de los objetos nuevos.
    pub added: Vec<(String, f64)>,
    /// (nombre, valor) de los retirados: vendidos o quitados.
    pub removed: Vec<(String, f64)>,
    /// Variación del valor total.
    pub delta_ex: f64,
}

/// Elemento comparable de un snapshot: (id, nombre, valor).
pub type DiffRow<'a> = (&'a str, &'a str, f64);

#[must_use]
pub fn diff(prev: &[DiffRow<'_>], next: &[DiffRow<'_>]) -> Diff {
    let p: HashMap<&str, (&str, f64)> = prev.iter().map(|(id, n, v)| (*id, (*n, *v))).collect();
    let n: HashMap<&str, (&str, f64)> = next.iter().map(|(id, n, v)| (*id, (*n, *v))).collect();
    let mut d = Diff {
        delta_ex: next.iter().map(|r| r.2).sum::<f64>() - prev.iter().map(|r| r.2).sum::<f64>(),
        ..Diff::default()
    };
    for (id, name, v) in next {
        if !p.contains_key(id) {
            d.added.push(((*name).to_owned(), *v));
        }
    }
    for (id, name, v) in prev {
        if !n.contains_key(id) {
            d.removed.push(((*name).to_owned(), *v));
        }
    }
    let by_value = |a: &(String, f64), b: &(String, f64)| b.1.total_cmp(&a.1);
    d.added.sort_by(by_value);
    d.removed.sort_by(by_value);
    d
}

/// Etiqueta corta como en POE Overlay II: «<1ex», «3ex», «1.2div», «45div».
#[must_use]
pub fn short_label(ex: f64, ex_per_div: f64) -> String {
    if ex < 1.0 {
        "<1ex".to_owned()
    } else if ex_per_div > 0.0 && ex >= ex_per_div {
        let d = ex / ex_per_div;
        if d < 10.0 {
            format!("{:.1}div", (d * 10.0).floor() / 10.0)
        } else {
            format!("{d:.0}div")
        }
    } else {
        format!("{ex:.0}ex")
    }
}

/// Búsquedas que hacen falta para leer todo (research R1). Si la general pasa de 100: por categoría; si
/// una categoría pasa de 100: con precio y sin precio por separado; con precio, por tramos de precio
/// partidos en dos; sin precio, por rareza. `search` hace una búsqueda y devuelve su total y su resultado
/// (o `None` si falló, y esa rama se salta); se devuelven los resultados finales, sin repetir ninguna.
pub fn plan_searches<T>(
    base: &ec_trade::AccountQuery,
    search: &mut dyn FnMut(&ec_trade::AccountQuery) -> Option<(u32, T)>,
) -> Vec<T> {
    let limit = u32::try_from(ec_trade::account::SEARCH_MAX).unwrap_or(100);
    let mut out = Vec::new();
    match search(base) {
        Some((n, r)) if n <= limit => {
            out.push(r);
            return out;
        }
        None => return out,
        _ => {}
    }
    for cat in ec_trade::account::CATEGORIES {
        let q = ec_trade::AccountQuery {
            category: Some((*cat).to_owned()),
            ..base.clone()
        };
        split(&q, limit, search, &mut out, 0);
    }
    out
}

fn split<T>(
    q: &ec_trade::AccountQuery,
    limit: u32,
    search: &mut dyn FnMut(&ec_trade::AccountQuery) -> Option<(u32, T)>,
    out: &mut Vec<T>,
    depth: u32,
) {
    use ec_trade::Sale;
    let Some((n, r)) = search(q) else { return };
    if n == 0 {
        return;
    }
    if n <= limit || depth >= 12 {
        out.push(r);
        return;
    }
    let subs: Vec<ec_trade::AccountQuery> = match (q.sale, q.price, &q.rarity) {
        (Sale::Any, ..) => [Sale::Priced, Sale::Unpriced]
            .into_iter()
            .map(|sale| ec_trade::AccountQuery { sale, ..q.clone() })
            .collect(),
        (Sale::Priced, range, _) => {
            let (lo, hi) = range.unwrap_or((0.0, 1_000_000.0));
            if hi - lo < 0.01 {
                out.push(r);
                return;
            }
            // Primer corte en 10 ex (casi todo lo barato está ahí); después, por la mitad.
            let mid = if range.is_none() {
                10.0
            } else {
                f64::midpoint(lo, hi)
            };
            [(lo, mid), (mid, hi)]
                .into_iter()
                .map(|p| ec_trade::AccountQuery {
                    price: Some(p),
                    ..q.clone()
                })
                .collect()
        }
        (Sale::Unpriced, _, None) => ec_trade::account::RARITIES
            .iter()
            .map(|r| ec_trade::AccountQuery {
                rarity: Some((*r).to_owned()),
                ..q.clone()
            })
            .collect(),
        // Sin más formas de partir: se leen los 100 primeros.
        (Sale::Unpriced, _, Some(_)) => {
            out.push(r);
            return;
        }
    };
    for sub in subs {
        split(&sub, limit, search, out, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FETCH: &str = include_str!("../tests/fixtures/stash_fetch.json");

    struct P;
    impl Prices for P {
        fn exchange(&self, name: &str) -> Option<f64> {
            (name == "Exalted Orb").then_some(1.0)
        }
        fn unique(&self, name: &str, _base: &str) -> Option<f64> {
            (name == "Andvarius").then_some(300.0)
        }
        fn appraisal(&self, id: &str) -> Option<f64> {
            (id == "rare2").then_some(40.0)
        }
        fn rate(&self, c: &str) -> Option<f64> {
            match c {
                "exalted" => Some(1.0),
                "divine" => Some(400.0),
                _ => None,
            }
        }
    }

    fn items() -> Vec<StashItem> {
        let v: Value = serde_json::from_str(FETCH).unwrap();
        v["result"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(StashItem::from_listing)
            .collect()
    }

    #[test]
    fn tabs_positions_and_grid() {
        let mut it = items();
        assert_eq!(it.len(), 5);
        let tabs = build_tabs(&mut it);
        assert_eq!(tabs.len(), 2);
        let quad = tabs.iter().find(|t| t.name == "Venta").unwrap();
        assert_eq!(quad.grid, GRID_QUAD, "un objeto en x=20");
        let normal = tabs.iter().find(|t| t.name == "~price 1 div").unwrap();
        assert_eq!(normal.grid, GRID_NORMAL);
        let armour = &it[0];
        assert_eq!((armour.x, armour.y, armour.w, armour.h), (0, 0, 2, 3));
    }

    #[test]
    fn values_by_source_and_totals() {
        let mut it = items();
        value_all(&mut it, &P);
        let src: Vec<Option<Source>> = it.iter().map(|i| i.value.map(|v| v.source)).collect();
        assert_eq!(
            src,
            vec![
                Some(Source::Asked),
                Some(Source::Appraisal),
                Some(Source::Unique),
                Some(Source::Exchange),
                None
            ]
        );
        assert!((it[3].value.unwrap().ex - 20.0).abs() < 1e-9, "montón de 20");
        let t = totals(&it);
        assert!((t.total_ex - (400.0 + 40.0 + 300.0 + 20.0)).abs() < 1e-9);
        assert!((t.appraised_pct() - 360.0 / 760.0 * 100.0).abs() < 1e-9);
        assert!(needs_appraisal(&it[0]));
        assert!(!needs_appraisal(&it[1]) && !needs_appraisal(&it[2]) && !needs_appraisal(&it[3]));
        assert!(!needs_appraisal(&it[4]), "un mágico sin precio no se tasa");
    }

    #[test]
    fn diff_and_labels() {
        let d = diff(
            &[("a", "A", 10.0), ("b", "B", 5.0)],
            &[("b", "B", 7.0), ("c", "C", 1.0)],
        );
        assert_eq!(d.added, vec![("C".into(), 1.0)]);
        assert_eq!(d.removed, vec![("A".into(), 10.0)]);
        assert!((d.delta_ex - (8.0 - 15.0)).abs() < 1e-9);
        assert_eq!(short_label(0.4, 400.0), "<1ex");
        assert_eq!(short_label(3.4, 400.0), "3ex");
        assert_eq!(short_label(480.0, 400.0), "1.2div");
        assert_eq!(short_label(18_000.0, 400.0), "45div");
    }

    #[test]
    fn plan_splits_over_100() {
        use ec_trade::Sale;
        let base = ec_trade::AccountQuery::new("L", "Me#1");
        let mut calls = 0;
        let mut search = |q: &ec_trade::AccountQuery| {
            calls += 1;
            let n = match (q.category.as_deref(), q.sale, q.price, q.rarity.as_deref()) {
                (None, ..) => 250,
                (Some("armour"), Sale::Any, ..) => 230,
                (Some("armour"), Sale::Priced, None, _) => 180,
                (Some("armour"), Sale::Priced, Some(_), _) => 90,
                (Some("armour"), Sale::Unpriced, _, None) => 50,
                (Some("currency"), Sale::Any, ..) => 40,
                _ => 0,
            };
            Some((
                n,
                format!("{:?}{:?}{:?}", q.category, q.sale, q.price.map(|p| p.0)),
            ))
        };
        let plan = plan_searches(&base, &mut search);
        assert_eq!(plan.len(), 4, "armour: 2 tramos + sin precio; currency: {plan:?}");
        assert_eq!(
            calls,
            1 + ec_trade::account::CATEGORIES.len() + 2 + 2,
            "sin repetir búsquedas"
        );
        let plan = plan_searches(&base, &mut |_| Some((30, 7)));
        assert_eq!(plan, vec![7]);
    }

    #[test]
    fn low_rares_are_not_searched() {
        let m = |t: &str| serde_json::json!({"description": "+10 to x", "mods": [{"tier": t}]});
        let low = serde_json::json!({"explicitMods": [m("P5"), m("S2"), m("P8")]});
        let good = serde_json::json!({"explicitMods": [m("P1"), m("S2"), m("P8")]});
        let fractured = serde_json::json!({"explicitMods": [m("P7")], "fracturedMods": [m("S6")]});
        let gems = serde_json::json!({"explicitMods": [{"description": "+2 to Level of all Melee Skills", "mods": [{"tier": "P4"}]}]});
        let no_tiers = serde_json::json!({"explicitMods": ["+10 to x"]});
        assert_eq!(good_mods(&low), 1);
        assert!(!worth_searching(&low));
        assert!(worth_searching(&good) && worth_searching(&fractured) && worth_searching(&gems));
        assert!(worth_searching(&no_tiers), "sin tiers no se puede juzgar");
        let mut it = items();
        it[0].raw = low;
        value_all(&mut it, &P);
        assert_eq!(it[0].value.map(|v| v.source), Some(Source::Junk));
        assert!(!needs_appraisal(&it[0]));
    }

    #[test]
    fn merchant_listings_are_not_stash() {
        let r = serde_json::json!({"id": "m", "listing": {"fee": 5000, "stash": {"name": "5", "x": 0, "y": 0}}, "item": {}});
        assert!(StashItem::from_listing(&r).is_none());
    }

    #[test]
    fn special_tabs_are_repacked_without_overlaps() {
        // Pestaña de únicos: el trade da y = 0 y x = casilla de su sección (se repite y pasa de 24).
        let mk = |id: &str, x: u32, w: u32, h: u32, class: &str| StashItem {
            listing_id: id.into(),
            tab: "Unicos".into(),
            x,
            y: 0,
            w,
            h,
            item: ListedItem::default(),
            raw: serde_json::json!({"properties": [{"name": class}]}),
            stack: None,
            asked: None,
            value: None,
            packed: false,
        };
        let mut it = vec![
            mk("a", 0, 2, 3, "Body Armour"),
            mk("b", 0, 1, 1, "Ring"),
            mk("c", 0, 2, 4, "Crossbow"),
            mk("d", 64, 2, 2, "Helmet"),
            mk("e", 1, 1, 4, "Spear"),
        ];
        let tabs = build_tabs(&mut it);
        assert!(tabs[0].special);
        let mut taken = HashSet::new();
        for i in &it {
            assert!(
                i.x + i.w <= tabs[0].grid && i.y + i.h <= tabs[0].grid,
                "dentro de la cuadrícula"
            );
            for dx in 0..i.w {
                for dy in 0..i.h {
                    assert!(taken.insert((i.x + dx, i.y + dy)), "sin solapes");
                }
            }
        }
        let mut normal = items();
        let tabs = build_tabs(&mut normal);
        assert!(tabs.iter().all(|t| !t.special), "pestañas normales intactas");
    }
}
