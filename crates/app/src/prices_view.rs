//! Visor de precios al estilo del Currency Exchange del juego (spec 002).
//!
//! La lógica (filtrar, agrupar, navegar) son funciones puras con tests; `PricesView::ui` solo dibuja.

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, TextureId, Vec2, pos2, text::LayoutJob, vec2,
};

use ec_core::config::RefCurrency;
use ec_core::events::SourceId;
use ec_core::time;
use ec_prices::cache::{Cache, CachedPrice};
use ec_prices::model::Category;

use std::collections::HashMap;

use crate::icons::IconTextures;
use crate::main_window::View;

// ---------------------------------------------------------------------------------------------------------
// Lógica pura
// ---------------------------------------------------------------------------------------------------------

/// Orden de la columna de categorías (como en el juego) y de las secciones de «Todas».
pub const DISPLAY_ORDER: [Category; 14] = [
    Category::Currency,
    Category::Essences,
    Category::Delirium,
    Category::Breach,
    Category::Abyss,
    Category::Fragments,
    Category::Runes,
    Category::Ritual,
    Category::SoulCores,
    Category::Idols,
    Category::UncutGems,
    Category::LineageSupportGems,
    Category::Expedition,
    Category::Verisium,
];

/// Filas por sección en «Todas» sin texto de búsqueda (FR-004): 3 filas de 4 = 12 fichas, sin partir familias.
pub const SECTION_ROWS: usize = 3;

#[must_use]
pub fn label(c: Category) -> &'static str {
    match c {
        Category::Currency => "Currency",
        Category::Essences => "Essences",
        Category::Delirium => "Delirium",
        Category::Breach => "Breach",
        Category::Abyss => "Abyss",
        Category::Fragments => "Fragments",
        Category::Runes => "Runes",
        Category::Ritual => "Ritual",
        Category::SoulCores => "Soul Cores",
        Category::Idols => "Idols",
        Category::UncutGems => "Uncut Gems",
        Category::LineageSupportGems => "Lineage Gems",
        Category::Expedition => "Expedition",
        Category::Verisium => "Verisium",
    }
}

fn order_of(c: Category) -> usize {
    DISPLAY_ORDER.iter().position(|x| *x == c).unwrap_or(usize::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    #[default]
    All,
    Category(Category),
}

#[derive(Debug, Clone)]
pub struct ViewerItem {
    pub price: CachedPrice,
    pub category: Category,
    /// Nombre en minúsculas y sin diacríticos (research R7).
    pub folded: String,
    /// Barras de tier sobre el icono, como en el juego (2 = Greater, 3 = Perfect); solo cuando la
    /// variante comparte icono con otra de su familia.
    pub marks: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub category: Category,
    /// Filas de la cuadrícula (índices en `items`). Las variantes de un objeto nunca se parten entre filas
    /// si caben en una.
    pub rows: Vec<Vec<usize>>,
    /// Lo mismo que `rows`, aplanado en orden de lectura.
    pub items: Vec<usize>,
    /// Nº de objetos de la categoría que pasan el filtro (≥ `items.len()`).
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Minúsculas y sin diacríticos latinos comunes.
#[must_use]
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn category_of(name: &str) -> Option<Category> {
    Category::ALL.into_iter().find(|c| c.ninja_type() == name)
}

/// Filas del visor ordenadas por categoría (orden de pantalla), volumen descendente (sin volumen al final) y nombre.
#[must_use]
pub fn build_items(prices: Vec<CachedPrice>) -> Vec<ViewerItem> {
    let items: Vec<ViewerItem> = prices
        .into_iter()
        .filter_map(|p| {
            let Some(category) = category_of(&p.category) else {
                tracing::warn!(category = %p.category, "categoría desconocida en la caché");
                return None;
            };
            let folded = fold(&p.name);
            Some(ViewerItem {
                price: p,
                category,
                folded,
                marks: 0,
            })
        })
        .collect();
    // Las variantes de un mismo objeto (Chaos Orb → Greater → Perfect) van juntas y de menor a mayor
    // categoría; cada familia se ordena por el mayor volumen de sus miembros.
    let mut family_volume: HashMap<(Category, &str), f64> = HashMap::new();
    let keys: Vec<(&str, u8)> = items.iter().map(|it| tier_split(&it.price.name)).collect();
    for (it, (base, _)) in items.iter().zip(&keys) {
        let v = it.price.volume.unwrap_or(f64::NEG_INFINITY);
        let e = family_volume
            .entry((it.category, base))
            .or_insert(f64::NEG_INFINITY);
        *e = e.max(v);
    }
    let order: Vec<(usize, f64, String, u8)> = items
        .iter()
        .zip(&keys)
        .map(|(it, (base, tier))| {
            (
                order_of(it.category),
                family_volume[&(it.category, *base)],
                (*base).to_owned(),
                *tier,
            )
        })
        .collect();
    let mut idx: Vec<usize> = (0..items.len()).collect();
    idx.sort_by(|&a, &b| {
        let (ca, va, ba, ta) = &order[a];
        let (cb, vb, bb, tb) = &order[b];
        ca.cmp(cb)
            .then_with(|| vb.total_cmp(va))
            .then_with(|| ba.cmp(bb))
            .then_with(|| ta.cmp(tb))
            .then_with(|| items[a].price.name.cmp(&items[b].price.name))
    });
    // Variantes con el mismo icono que otra de su familia: llevan las barras del juego (|| / |||).
    let mut shared: HashMap<(Category, &str, &str), usize> = HashMap::new();
    for (it, (base, _)) in items.iter().zip(&keys) {
        if let Some(icon) = it.price.icon_url.as_deref() {
            *shared.entry((it.category, base, icon)).or_default() += 1;
        }
    }
    let marks: Vec<u8> = items
        .iter()
        .zip(&keys)
        .map(|(it, (base, tier))| {
            let same = it
                .price
                .icon_url
                .as_deref()
                .is_some_and(|icon| shared[&(it.category, *base, icon)] > 1);
            if same && *tier >= 2 { *tier } else { 0 }
        })
        .collect();
    let mut slots: Vec<Option<ViewerItem>> = items
        .into_iter()
        .zip(marks)
        .map(|(mut it, m)| {
            it.marks = m;
            Some(it)
        })
        .collect();
    idx.into_iter().filter_map(|i| slots[i].take()).collect()
}

/// Nombre base y rango de la variante: «Lesser» 0, sin prefijo 1, «Greater» 2, «Perfect» 3.
#[must_use]
pub fn tier_split(name: &str) -> (&str, u8) {
    for (prefix, tier) in [("Lesser ", 0), ("Greater ", 2), ("Perfect ", 3)] {
        if let Some(base) = name.strip_prefix(prefix) {
            return (base, tier);
        }
    }
    (name, 1)
}

/// Nº de objetos por categoría, en el orden de `DISPLAY_ORDER`.
#[must_use]
pub fn counts(items: &[ViewerItem]) -> [usize; 14] {
    let mut out = [0; 14];
    for it in items {
        out[order_of(it.category)] += 1;
    }
    out
}

/// Orden de las familias de Currency (nombre base), como en el juego; las demás van por volumen.
pub const FAMILY_ORDER: [&str; 6] = [
    "Chaos Orb",
    "Exalted Orb",
    "Orb of Augmentation",
    "Orb of Transmutation",
    "Regal Orb",
    "Jeweller's Orb",
];

/// Reparte en filas de `cols` las fichas de una sección (ya ordenadas, con las familias contiguas).
///
/// Cada familia (Chaos → Greater → Perfect) empieza fila y el hueco que deja se rellena con los siguientes
/// objetos sueltos (3/1). Las familias más largas que una fila se parten en filas completas. Los sueltos
/// llenan el resto de filas en su orden.
#[must_use]
pub fn pack_rows(items: &[ViewerItem], order: &[usize], cols: usize) -> Vec<Vec<usize>> {
    let cols = cols.max(1);
    // Grupos consecutivos con el mismo nombre base.
    let mut units: Vec<Vec<usize>> = Vec::new();
    for &i in order {
        let base = tier_split(&items[i].price.name).0;
        match units.last_mut() {
            Some(u) if tier_split(&items[u[0]].price.name).0 == base => u.push(i),
            _ => units.push(vec![i]),
        }
    }
    // Primero las familias con niveles (en el orden preferido y, si no, por volumen); después los sueltos.
    units.sort_by_key(|u| {
        let base = tier_split(&items[u[0]].price.name).0;
        let pref = FAMILY_ORDER.iter().position(|f| *f == base).unwrap_or(usize::MAX);
        (u.len() == 1, pref)
    });
    let mut used = vec![false; units.len()];
    let mut rows = Vec::new();
    for u in 0..units.len() {
        if used[u] {
            continue;
        }
        used[u] = true;
        let mut chunks: Vec<Vec<usize>> = units[u].chunks(cols).map(<[usize]>::to_vec).collect();
        let mut row = chunks.pop().unwrap_or_default();
        rows.extend(chunks);
        let mut next = u + 1;
        while row.len() < cols {
            let Some(v) = (next..units.len()).find(|&v| !used[v] && units[v].len() == 1) else {
                break;
            };
            used[v] = true;
            row.push(units[v][0]);
            next = v + 1;
        }
        rows.push(row);
    }
    rows
}

/// Secciones a mostrar. `items` debe venir de `build_items` (ya ordenado). `query` ya plegada.
#[must_use]
pub fn layout(items: &[ViewerItem], tab: Tab, query: &str, cols: usize) -> Vec<Section> {
    let max_rows = if tab == Tab::All && query.is_empty() {
        SECTION_ROWS
    } else {
        usize::MAX
    };
    let mut groups: Vec<(Category, Vec<usize>)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if let Tab::Category(c) = tab
            && it.category != c
        {
            continue;
        }
        if !query.is_empty() && !it.folded.contains(query) {
            continue;
        }
        match groups.last_mut() {
            Some((c, v)) if *c == it.category => v.push(i),
            _ => groups.push((it.category, vec![i])),
        }
    }
    groups
        .into_iter()
        .map(|(category, order)| {
            let mut rows = pack_rows(items, &order, cols);
            rows.truncate(max_rows);
            let flat = rows.iter().flatten().copied().collect();
            Section {
                category,
                rows,
                items: flat,
                total: order.len(),
            }
        })
        .collect()
}

pub const TILE_W: f32 = 300.0;
pub const TILE_H: f32 = 60.0;
pub const GAP: f32 = 8.0;

/// Escala de la ventana principal según la resolución (la pone la app en cada frame).
static SCALE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000); // 1.0

pub fn set_scale(s: f32) {
    SCALE_BITS.store(s.clamp(0.5, 3.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

#[must_use]
pub fn scale() -> f32 {
    f32::from_bits(SCALE_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Medida escalada.
fn sc(v: f32) -> f32 {
    v * scale()
}

/// Columnas según el ancho: 4 si caben; si no, 2 (las familias de 4 quedan 2+2); si no, 1.
#[must_use]
pub fn columns_for(width: f32) -> usize {
    let fits = |n: f32| n * sc(TILE_W) + (n - 1.0) * sc(GAP) <= width;
    if fits(4.0) {
        4
    } else if fits(2.0) {
        2
    } else {
        1
    }
}

/// Posición (fila global, columna) de un objeto, contando las filas de todas las secciones.
fn locate(rows: &[&Vec<usize>], item: usize) -> Option<(usize, usize)> {
    rows.iter()
        .enumerate()
        .find_map(|(r, row)| row.iter().position(|&i| i == item).map(|c| (r, c)))
}

/// Nueva selección tras una flecha. Sin selección, cualquier flecha va al primer objeto.
#[must_use]
pub fn navigate(sections: &[Section], current: Option<usize>, dir: Dir) -> Option<usize> {
    let rows: Vec<&Vec<usize>> = sections
        .iter()
        .flat_map(|s| &s.rows)
        .filter(|r| !r.is_empty())
        .collect();
    let first = rows.first().map(|r| r[0]);
    let Some((r, c)) = current.and_then(|cur| locate(&rows, cur)) else {
        return first;
    };
    let at = |r: usize| rows.get(r).map(|row| row[c.min(row.len() - 1)]);
    let next = match dir {
        Dir::Left if c > 0 => Some(rows[r][c - 1]),
        Dir::Left => r.checked_sub(1).map(|p| *rows[p].last().expect("no vacía")),
        Dir::Right if c + 1 < rows[r].len() => Some(rows[r][c + 1]),
        Dir::Right => rows.get(r + 1).map(|n| n[0]),
        Dir::Up => r.checked_sub(1).and_then(at),
        Dir::Down => at(r + 1),
    };
    next.or(current)
}

/// Fila (dentro de su sección) tras la que va el detalle de `item`.
#[must_use]
pub fn detail_row(section: &Section, item: usize) -> Option<usize> {
    section.rows.iter().position(|r| r.contains(&item))
}

/// Abrir o cerrar el detalle de `key` (clic o Enter): solo uno abierto a la vez (FR-008).
pub fn toggle(open: &mut Option<String>, key: &str) {
    if open.as_deref() == Some(key) {
        *open = None;
    } else {
        *open = Some(key.to_owned());
    }
}

pub fn fmt_num(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else if v >= 0.1 {
        format!("{v:.2}")
    } else {
        format!("{v:.4}")
    }
}

/// Como `fmt_num`, pero abrevia los valores grandes para que quepan en la ficha (1.13M, 196k, 37.5k).
pub fn fmt_compact(v: f64) -> String {
    if v >= 1e6 {
        format!("{:.2}M", v / 1e6)
    } else if v >= 1e5 {
        format!("{:.0}k", v / 1e3)
    } else if v >= 1e4 {
        format!("{:.1}k", v / 1e3)
    } else {
        fmt_num(v)
    }
}

/// Precio corto de la ficha en la moneda de referencia.
pub fn format_tile_value(p: &CachedPrice, currency: RefCurrency) -> String {
    use std::fmt::Write as _;
    let mut out = match currency {
        RefCurrency::Exalted => format!("{} ex", fmt_compact(p.value_exalted())),
        RefCurrency::Divine => format!("{} div", fmt_compact(p.value_divine)),
        RefCurrency::Chaos => p.value_chaos().map_or_else(
            || format!("{} ex", fmt_compact(p.value_exalted())),
            |c| format!("{} c", fmt_compact(c)),
        ),
    };
    // Además, en Chaos si vale al menos 1 Chaos y en Divine si vale al menos 1 Divine.
    if currency != RefCurrency::Chaos
        && let Some(c) = p.value_chaos().filter(|c| *c >= 0.995)
    {
        let _ = write!(out, " · {} c", fmt_compact(c));
    }
    if currency != RefCurrency::Divine && p.value_divine >= 0.995 {
        let _ = write!(out, " · {} div", fmt_compact(p.value_divine));
    }
    out
}

pub fn format_value(p: &CachedPrice, currency: RefCurrency) -> String {
    match currency {
        RefCurrency::Exalted => format!("{} ex", fmt_num(p.value_exalted())),
        RefCurrency::Divine => format!("{} div", fmt_num(p.value_divine)),
        RefCurrency::Chaos => p.value_chaos().map_or_else(
            || format!("{} ex", fmt_num(p.value_exalted())),
            |c| format!("{} c", fmt_num(c)),
        ),
    }
}

// ---------------------------------------------------------------------------------------------------------
// Estado y dibujo
// ---------------------------------------------------------------------------------------------------------

const BG: Color32 = Color32::from_rgb(20, 18, 16);
const BG_LIGHT: Color32 = Color32::from_rgb(30, 27, 22);
const TILE: Color32 = Color32::from_rgb(28, 25, 21);
const TILE_HOVER: Color32 = Color32::from_rgb(38, 34, 27);
const BORDER: Color32 = Color32::from_rgb(90, 74, 42);
const GOLD: Color32 = Color32::from_rgb(200, 160, 80);
const TEXT: Color32 = Color32::from_rgb(220, 212, 196);
const MUTED: Color32 = Color32::from_rgb(150, 140, 122);
const STALE: Color32 = Color32::from_rgb(230, 180, 60);
const UP: Color32 = Color32::from_rgb(120, 200, 120);
const DOWN: Color32 = Color32::from_rgb(220, 110, 110);
const DETAIL_H: f32 = 140.0;
const SEARCH_ID: &str = "prices_search";
// Solo tres tamaños de letra (los dos últimos son los de egui por defecto): cada tamaño rasteriza sus
// propios glifos en el atlas de fuentes y ocupa memoria.
const SMALL: f32 = 12.5;
const BODY: f32 = 14.5;
const HEAD: f32 = 20.0;

#[derive(Default)]
pub struct PricesView {
    tab: Tab,
    query: String,
    selected: Option<String>,
    open: Option<String>,
    items: Vec<ViewerItem>,
    counts: [usize; 14],
    /// (liga, refresco) de los datos cargados.
    data_key: Option<(String, i64)>,
    /// Secciones memorizadas por (pestaña, consulta) para los datos actuales.
    sections: Option<((Tab, String, usize), Vec<Section>)>,
    /// Historial local del detalle abierto (solo si la fuente no dio serie).
    daily: Option<(String, Vec<f64>)>,
    /// La selección cambió con el teclado: desplazar la vista hasta ella.
    scroll_to_selected: bool,
    /// Columnas del último frame (para las flechas arriba/abajo).
    cols: usize,
}

/// Lo que el dibujo de una ficha devuelve.
struct TileOut {
    clicked: bool,
}

impl PricesView {
    fn reload(&mut self, cache: &Cache, league: &str, refreshed: i64, now: time::Timestamp) {
        let key = (league.to_owned(), refreshed);
        if self.data_key.as_ref() == Some(&key) {
            return;
        }
        let prices = cache.all_prices(league, now).unwrap_or_else(|e| {
            tracing::warn!(%e, "no se pudieron leer los precios");
            Vec::new()
        });
        self.items = build_items(prices);
        self.counts = counts(&self.items);
        self.data_key = Some(key);
        self.sections = None;
        self.daily = None;
    }

    fn sections(&mut self) -> &[Section] {
        let key = (self.tab, fold(self.query.trim()), self.cols.max(1));
        if self.sections.as_ref().is_none_or(|(k, _)| *k != key) {
            let s = layout(&self.items, key.0, &key.1, key.2);
            self.sections = Some((key, s));
        }
        &self.sections.as_ref().expect("recién calculadas").1
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i.price.item_id == id)
    }

    /// Cierra el detalle y la selección si su objeto ya no se muestra.
    fn prune(&mut self) {
        let visible: Vec<usize> = self.sections().iter().flat_map(|s| s.items.clone()).collect();
        let shown = |me: &Self, id: &Option<String>| {
            id.as_deref()
                .and_then(|id| me.index_of(id))
                .is_some_and(|i| visible.contains(&i))
        };
        if !shown(self, &self.open) {
            self.open = None;
        }
        if !shown(self, &self.selected) {
            self.selected = None;
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, view: &View<'_>, icons: &mut IconTextures) {
        let Some(league) = view.config.league.clone() else {
            ui.weak("Aún no hay liga seleccionada.");
            return;
        };
        let Some(cache) = view.cache else {
            ui.colored_label(STALE, "La caché de precios no está disponible.");
            return;
        };
        let now = time::Timestamp::now();
        let t = ui.input(|i| i.time);
        icons.poll(ui.ctx(), t);
        let refreshed = view.state.prices_updated.as_ref().map_or(0, |(_, t)| t.0);
        self.reload(cache, &league, refreshed, now);

        let search_id = egui::Id::unique(SEARCH_ID);
        self.keyboard(ui, search_id);
        self.prune();

        // Cabecera: buscador y estado de los precios.
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(search_id)
                    .hint_text("Buscar… (p. ej. Divine, Splinter, Omen)")
                    .desired_width(260.0),
            );
            if r.changed() {
                self.prune();
            }
            match view.last_fetch {
                Some(f) => ui.weak(format!(
                    "{league} · actualizado a las {} UTC ({})",
                    f.hh_mm(0),
                    time::format_age_es(time::age_secs(now, f))
                )),
                None => ui.weak(format!(
                    "Aún no hay precios de {league}. Abre el juego o pulsa «Actualizar»."
                )),
            };
        });
        ui.add_space(4.0);

        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(sc(170.0), height), Layout::top_down(Align::Min), |ui| {
                self.categories(ui);
            });
            let size = vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                egui::Frame::new()
                    .fill(BG)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(4.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_min_size(vec2(size.x - 18.0, height - 18.0));
                        ui.set_max_width(size.x - 18.0);
                        egui::ScrollArea::vertical()
                            .id_salt("prices_grid")
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.grid(ui, view, icons, now, t));
                    });
            });
        });
    }

    /// Teclado (FR-009): escribir lleva al buscador; flechas, Enter y Esc sobre la cuadrícula.
    fn keyboard(&mut self, ui: &egui::Ui, search_id: egui::Id) {
        let focused = ui.memory(egui::Memory::focused);
        let in_search = focused == Some(search_id);
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            if self.open.is_some() {
                self.open = None;
            } else if in_search {
                ui.memory_mut(|m| m.surrender_focus(search_id));
            }
        }
        if in_search {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown)) {
                ui.memory_mut(|m| m.surrender_focus(search_id));
                let first = self.sections().iter().find_map(|s| s.items.first().copied());
                self.selected = first.map(|i| self.items[i].price.item_id.clone());
                self.scroll_to_selected = true;
            }
            return;
        }
        if focused.is_none() {
            let typed: String = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Text(t) => Some(t.as_str()),
                        _ => None,
                    })
                    .collect()
            });
            if !typed.trim().is_empty() {
                self.query.push_str(&typed);
                ui.memory_mut(|m| m.request_focus(search_id));
                return;
            }
        }
        let dir = ui.input_mut(|i| {
            [
                (Key::ArrowLeft, Dir::Left),
                (Key::ArrowRight, Dir::Right),
                (Key::ArrowUp, Dir::Up),
                (Key::ArrowDown, Dir::Down),
            ]
            .into_iter()
            .find(|(k, _)| i.consume_key(egui::Modifiers::NONE, *k))
            .map(|(_, d)| d)
        });
        if let Some(dir) = dir {
            let cur = self.selected.as_deref().and_then(|id| self.index_of(id));
            let next = navigate(self.sections(), cur, dir);
            self.selected = next.map(|i| self.items[i].price.item_id.clone());
            self.scroll_to_selected = true;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
            && let Some(sel) = self.selected.clone()
        {
            toggle(&mut self.open, &sel);
        }
    }

    fn categories(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("prices_cats")
            .show(ui, |ui| {
                let total: usize = self.counts.iter().sum();
                let mut clicked = None;
                if cat_button(ui, "Todas", total, self.tab == Tab::All) {
                    clicked = Some(Tab::All);
                }
                ui.add_space(4.0);
                for (i, c) in DISPLAY_ORDER.into_iter().enumerate() {
                    if cat_button(ui, label(c), self.counts[i], self.tab == Tab::Category(c)) {
                        clicked = Some(Tab::Category(c));
                    }
                }
                if let Some(tab) = clicked {
                    self.tab = tab;
                    self.prune();
                }
            });
    }

    fn grid(
        &mut self,
        ui: &mut egui::Ui,
        view: &View<'_>,
        icons: &mut IconTextures,
        now: time::Timestamp,
        t: f64,
    ) {
        let width = ui.available_width();
        let cols = columns_for(width);
        self.cols = cols;
        #[allow(clippy::cast_precision_loss)]
        let tile_w = ((width - sc(GAP) * (cols as f32 - 1.0)) / cols as f32).max(80.0);
        let sections = self.sections().to_vec();

        if sections.is_empty() {
            ui.add_space(12.0);
            let msg = if !self.query.trim().is_empty() {
                "Sin resultados."
            } else if matches!(self.tab, Tab::Category(_)) {
                "Sin precios en esta categoría."
            } else {
                "Aún no hay precios guardados."
            };
            ui.label(RichText::new(msg).color(MUTED));
            return;
        }

        let open_idx = self.open.as_deref().and_then(|id| self.index_of(id));
        let sel_idx = self.selected.as_deref().and_then(|id| self.index_of(id));
        let currency = view.config.reference_currency;
        let mut click: Option<usize> = None;
        let mut see_all: Option<Category> = None;

        for sec in &sections {
            ui.add_space(4.0);
            ui.label(
                RichText::new(label(sec.category).to_uppercase())
                    .size(sc(BODY))
                    .strong()
                    .extra_letter_spacing(1.5)
                    .color(GOLD),
            );
            ui.add_space(2.0);
            let detail_after = open_idx.and_then(|o| detail_row(sec, o));
            for (row, chunk) in sec.rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = sc(GAP);
                    for &i in chunk {
                        let out = self.tile(
                            ui,
                            i,
                            tile_w,
                            sel_idx == Some(i),
                            open_idx == Some(i),
                            currency,
                            icons,
                            t,
                        );
                        if out.clicked {
                            click = Some(i);
                        }
                    }
                });
                ui.add_space(sc(GAP));
                if detail_after == Some(row)
                    && let Some(o) = open_idx
                {
                    self.detail(ui, view, o, icons, now, t);
                    ui.add_space(sc(GAP));
                }
            }
            if sec.total > sec.items.len() {
                let r = ui.add(
                    egui::Label::new(
                        RichText::new(format!("ver todos ({})", sec.total))
                            .color(GOLD)
                            .underline(),
                    )
                    .sense(Sense::click()),
                );
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    see_all = Some(sec.category);
                }
            }
            ui.add_space(6.0);
        }

        if let Some(i) = click {
            let id = self.items[i].price.item_id.clone();
            toggle(&mut self.open, &id);
            self.selected = Some(id);
        }
        if let Some(c) = see_all {
            self.tab = Tab::Category(c);
            self.prune();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(
        &mut self,
        ui: &mut egui::Ui,
        i: usize,
        w: f32,
        selected: bool,
        open: bool,
        currency: RefCurrency,
        icons: &mut IconTextures,
        t: f64,
    ) -> TileOut {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, sc(TILE_H)), Sense::click());
        if selected && std::mem::take(&mut self.scroll_to_selected) {
            resp.scroll_to_me(None);
        }
        if !ui.is_rect_visible(rect) {
            return TileOut {
                clicked: resp.clicked(),
            };
        }
        let item = &self.items[i];
        let p = ui.painter();
        p.rect_filled(rect, 3.0, if resp.hovered() { TILE_HOVER } else { TILE });
        let (stroke_w, stroke_c) = if open || selected {
            (2.0, GOLD)
        } else {
            (1.0, BORDER)
        };
        p.rect_stroke(rect, 3.0, Stroke::new(stroke_w, stroke_c), StrokeKind::Inside);
        let icon_rect = Rect::from_min_size(
            rect.min + vec2(sc(8.0), sc(8.0)),
            Vec2::splat(sc(TILE_H) - sc(16.0)),
        );
        draw_icon(p, icons.get(item.price.icon_url.as_deref(), t), icon_rect);
        draw_marks(p, icon_rect, item.marks);
        // Nombre arriba (entero si cabe) y precio debajo.
        let name_x = icon_rect.right() + sc(10.0);
        let max_w = (rect.right() - 8.0 - name_x).max(20.0);
        let mut job =
            LayoutJob::simple_singleline(item.price.name.clone(), FontId::proportional(sc(BODY)), TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
        let galley = p.layout_job(job);
        let name_h = galley.size().y;
        let top = rect.center().y - (name_h + sc(SMALL) + 2.0) / 2.0;
        p.galley(pos2(name_x, top), galley, TEXT);
        p.text(
            pos2(name_x, top + name_h + 2.0),
            Align2::LEFT_TOP,
            format_tile_value(&item.price, currency),
            FontId::proportional(sc(SMALL)),
            if item.price.stale { STALE } else { GOLD },
        );
        let name = item.price.name.clone();
        let full = format_value(&item.price, currency);
        let resp = resp
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{name} · {full}"));
        TileOut {
            clicked: resp.clicked(),
        }
    }

    #[allow(clippy::many_single_char_names)]
    fn detail(
        &mut self,
        ui: &mut egui::Ui,
        view: &View<'_>,
        i: usize,
        icons: &mut IconTextures,
        now: time::Timestamp,
        t: f64,
    ) {
        let price = self.items[i].price.clone();
        let category = self.items[i].category;
        // Serie: la de la fuente (% acumulado); si no hay, historial local (valor en Divine).
        let series: Vec<f64> = if price.sparkline.len() >= 2 {
            price.sparkline.clone()
        } else {
            if self.daily.as_ref().is_none_or(|(id, _)| *id != price.item_id) {
                let league = view.config.league.as_deref().unwrap_or_default();
                let d = view
                    .cache
                    .and_then(|c| c.daily_series(league, &price.item_id, 7).ok())
                    .unwrap_or_default();
                self.daily = Some((price.item_id.clone(), d));
            }
            let d = &self.daily.as_ref().expect("recién calculado").1;
            match d.first() {
                Some(first) if d.len() >= 2 && *first > 0.0 => {
                    d.iter().map(|v| (v / first - 1.0) * 100.0).collect()
                }
                _ => Vec::new(),
            }
        };

        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, sc(DETAIL_H)), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 4.0, BG_LIGHT);
        p.rect_stroke(rect, 4.0, Stroke::new(1.0, GOLD), StrokeKind::Inside);
        let icon_rect = Rect::from_min_size(rect.min + vec2(sc(12.0), sc(12.0)), Vec2::splat(sc(80.0)));
        draw_icon(p, icons.get(price.icon_url.as_deref(), t), icon_rect);

        let x = icon_rect.right() + 14.0;
        let mut y = rect.top() + 10.0;
        let line = |y: &mut f32, text: String, size: f32, color: Color32| {
            p.text(
                pos2(x, *y),
                Align2::LEFT_TOP,
                text,
                FontId::proportional(size),
                color,
            );
            *y += size + 6.0;
        };
        line(&mut y, price.name.clone(), sc(HEAD), TEXT);
        line(
            &mut y,
            format!(
                "{} ex  ·  {} div",
                fmt_num(price.value_exalted()),
                fmt_num(price.value_divine)
            ),
            sc(BODY),
            GOLD,
        );
        line(
            &mut y,
            format!("Categoría: {}", label(category)),
            sc(SMALL),
            MUTED,
        );
        let source = match price.source {
            SourceId::PoeNinja => "poe.ninja",
            SourceId::Poe2Scout => "poe2scout",
        };
        let age = time::format_age_es(price.age_secs(now));
        if price.stale {
            line(
                &mut y,
                format!("Fuente: {source} · {age} · antiguo"),
                sc(SMALL),
                STALE,
            );
        } else {
            line(&mut y, format!("Fuente: {source} · {age}"), sc(SMALL), MUTED);
        }

        // Gráfica de 7 días a la derecha.
        let chart_w = (rect.width() * 0.38).clamp(140.0, 320.0);
        let chart = Rect::from_min_max(
            pos2(rect.right() - chart_w - 14.0, rect.top() + 30.0),
            pos2(rect.right() - 14.0, rect.bottom() - 14.0),
        );
        if chart.left() > x + 160.0 {
            draw_chart(p, chart, &series);
        }
    }
}

fn cat_button(ui: &mut egui::Ui, name: &str, count: usize, active: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 3.0, BG_LIGHT);
        p.rect_stroke(rect, 3.0, Stroke::new(1.0, GOLD), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(rect, 3.0, TILE_HOVER);
    }
    let color = if active {
        GOLD
    } else if count == 0 {
        MUTED
    } else {
        TEXT
    };
    p.text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(sc(BODY)),
        color,
    );
    p.text(
        pos2(rect.right() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        count.to_string(),
        FontId::proportional(sc(SMALL)),
        MUTED,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Icono o hueco neutro del mismo tamaño (FR-002, caso «icono no disponible»).
fn draw_icon(p: &egui::Painter, tex: Option<TextureId>, rect: Rect) {
    if let Some(id) = tex {
        p.image(
            id,
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        p.rect_filled(rect, 4.0, Color32::from_rgb(40, 36, 30));
    }
}

/// Marca de tier en la esquina inferior derecha del icono («II» Greater, «III» Perfect), pequeña y con
/// la tipografía del juego si está, como la dibuja el juego.
fn draw_marks(painter: &egui::Painter, icon: Rect, count: u8) {
    let text = match count {
        2 => "II",
        3 => "III",
        _ => return,
    };
    let font = FontId::new((icon.height() * 0.28).max(9.0), crate::fonts::family());
    let at = icon.right_bottom() - vec2(icon.width() * 0.04, icon.height() * 0.02);
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        painter.text(
            at + vec2(dx, dy),
            Align2::RIGHT_BOTTOM,
            text,
            font.clone(),
            Color32::BLACK,
        );
    }
    painter.text(
        at,
        Align2::RIGHT_BOTTOM,
        text,
        font,
        Color32::from_rgb(230, 225, 210),
    );
}

/// Gráfica de la serie en % (línea base en 0 %).
#[allow(clippy::cast_precision_loss)]
fn draw_chart(p: &egui::Painter, rect: Rect, series: &[f64]) {
    p.text(
        rect.left_top() - vec2(0.0, 18.0),
        Align2::LEFT_TOP,
        "Últimos 7 días",
        FontId::proportional(sc(SMALL)),
        MUTED,
    );
    if series.len() < 2 {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Sin historial suficiente",
            FontId::proportional(sc(SMALL)),
            MUTED,
        );
        return;
    }
    let last = *series.last().expect("len ≥ 2");
    let color = if last >= 0.0 { UP } else { DOWN };
    p.text(
        rect.right_top() - vec2(0.0, 18.0),
        Align2::RIGHT_TOP,
        format!("{}{last:.1} %", if last >= 0.0 { "+" } else { "" }),
        FontId::proportional(sc(SMALL)),
        color,
    );
    let lo = series.iter().copied().fold(0.0_f64, f64::min);
    let hi = series.iter().copied().fold(0.0_f64, f64::max);
    let span = (hi - lo).max(1e-6);
    #[allow(clippy::cast_possible_truncation)]
    let to_y = |v: f64| rect.bottom() - ((v - lo) / span) as f32 * rect.height();
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let zero = to_y(0.0);
    p.line_segment(
        [pos2(rect.left(), zero), pos2(rect.right(), zero)],
        Stroke::new(1.0, BORDER),
    );
    let n = series.len() - 1;
    let pts: Vec<Pos2> = series
        .iter()
        .enumerate()
        .map(|(i, v)| pos2(rect.left() + rect.width() * i as f32 / n as f32, to_y(*v)))
        .collect();
    for pt in &pts {
        p.circle_filled(*pt, 2.0, color);
    }
    p.add(Shape::line(pts, Stroke::new(1.5, color)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ec_core::time::Timestamp;

    fn price(id: &str, name: &str, cat: Category, volume: Option<f64>) -> CachedPrice {
        CachedPrice {
            item_id: id.into(),
            name: name.into(),
            category: cat.ninja_type().into(),
            value_divine: 1.0,
            exalted_per_divine: 400.0,
            chaos_per_divine: 0.0,
            trend_7d: None,
            volume,
            icon_url: None,
            sparkline: Vec::new(),
            source: SourceId::PoeNinja,
            fetched_at: Timestamp(0),
            stale: false,
        }
    }

    fn sample() -> Vec<ViewerItem> {
        let mut v = Vec::new();
        for i in 0..20 {
            #[allow(clippy::cast_precision_loss)]
            let vol = Some(f64::from(i));
            v.push(price(
                &format!("r{i}"),
                &format!("Rune {i}"),
                Category::Runes,
                vol,
            ));
        }
        v.push(price("div", "Divine Orb", Category::Currency, Some(100.0)));
        v.push(price("ex", "Exalted Orb", Category::Currency, Some(500.0)));
        v.push(price("chance", "Orb of Chance", Category::Currency, None));
        v.push(price("spl", "Breach Splinter", Category::Breach, Some(3.0)));
        v.push(price("x", "Unknown", Category::Breach, None));
        let mut bad = price("bad", "Bad", Category::Breach, None);
        bad.category = "Nope".into();
        v.push(bad);
        build_items(v)
    }

    fn ids(items: &[ViewerItem], s: &Section) -> Vec<String> {
        s.items.iter().map(|&i| items[i].price.item_id.clone()).collect()
    }

    #[test]
    fn fold_lowercases_and_strips_accents() {
        assert_eq!(fold("Órbita DIVINA ñ"), "orbita divina n");
        assert_eq!(fold("Breach Splinter"), "breach splinter");
    }

    #[test]
    fn build_orders_by_display_then_volume_then_name() {
        let items = sample();
        assert_eq!(items.len(), 25, "la categoría desconocida se descarta");
        let first: Vec<&str> = items.iter().take(3).map(|i| i.price.item_id.as_str()).collect();
        assert_eq!(
            first,
            ["ex", "div", "chance"],
            "Currency primero; sin volumen al final"
        );
        let c = counts(&items);
        assert_eq!(c[order_of(Category::Runes)], 20);
        assert_eq!(c[order_of(Category::Breach)], 2);
        assert_eq!(c[order_of(Category::Verisium)], 0);
    }

    #[test]
    fn tiers_of_the_same_item_go_together_low_to_high() {
        let items = build_items(vec![
            price("pc", "Perfect Chaos Orb", Category::Currency, Some(5.0)),
            price("ex", "Exalted Orb", Category::Currency, Some(500.0)),
            price("c", "Chaos Orb", Category::Currency, Some(300.0)),
            price("gc", "Greater Chaos Orb", Category::Currency, Some(10.0)),
            price("ge", "Greater Exalted Orb", Category::Currency, None),
            price("lj", "Lesser Jeweller's Orb", Category::Currency, Some(1.0)),
            price("pj", "Perfect Jeweller's Orb", Category::Currency, Some(2.0)),
            price("j", "Jeweller's Orb", Category::Currency, None),
        ]);
        let ids: Vec<&str> = items.iter().map(|i| i.price.item_id.as_str()).collect();
        assert_eq!(ids, ["ex", "ge", "c", "gc", "pc", "lj", "j", "pj"]);
        assert_eq!(tier_split("Greater Essence of Horror"), ("Essence of Horror", 2));
        assert_eq!(tier_split("Divine Orb"), ("Divine Orb", 1));
    }

    #[test]
    fn all_tab_limits_sections_to_three_rows() {
        let items = sample();
        let s = layout(&items, Tab::All, "", 4);
        let cats: Vec<Category> = s.iter().map(|s| s.category).collect();
        assert_eq!(cats, [Category::Currency, Category::Breach, Category::Runes]);
        let runes = &s[2];
        assert_eq!(runes.rows.len(), SECTION_ROWS);
        assert_eq!(runes.items.len(), 12);
        assert_eq!(runes.total, 20);
        assert_eq!(ids(&items, runes)[0], "r19", "por volumen");
    }

    #[test]
    fn category_tab_and_query_remove_the_limit() {
        let items = sample();
        let s = layout(&items, Tab::Category(Category::Runes), "", 4);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].items.len(), 20);
        assert_eq!(s[0].rows.len(), 5);
        let q = layout(&items, Tab::All, "rune 1", 4);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].total, 11, "Rune 1 y Rune 10..19");
        assert_eq!(q[0].items.len(), 11);
        let inside = layout(&items, Tab::Category(Category::Currency), "orb", 4);
        assert_eq!(ids(&items, &inside[0]), ["ex", "div", "chance"]);
        assert_eq!(
            layout(&items, Tab::Category(Category::Breach), "divine", 4),
            vec![]
        );
        assert_eq!(layout(&items, Tab::Category(Category::Verisium), "", 4), vec![]);
    }

    fn currency_families() -> Vec<ViewerItem> {
        build_items(vec![
            price("c", "Chaos Orb", Category::Currency, Some(300.0)),
            price("gc", "Greater Chaos Orb", Category::Currency, Some(10.0)),
            price("pc", "Perfect Chaos Orb", Category::Currency, Some(5.0)),
            price("div", "Divine Orb", Category::Currency, Some(250.0)),
            price("ann", "Orb of Annulment", Category::Currency, Some(200.0)),
            price("e", "Exalted Orb", Category::Currency, Some(100.0)),
            price("ge", "Greater Exalted Orb", Category::Currency, Some(9.0)),
            price("pe", "Perfect Exalted Orb", Category::Currency, Some(8.0)),
            price("mir", "Mirror of Kalandra", Category::Currency, Some(1.0)),
            price("le", "Lesser Essence of Ice", Category::Essences, Some(4.0)),
            price("ess", "Essence of Ice", Category::Essences, Some(3.0)),
            price("gess", "Greater Essence of Ice", Category::Essences, Some(2.0)),
            price("pess", "Perfect Essence of Ice", Category::Essences, Some(1.0)),
            price("x", "Essence of Horror", Category::Essences, Some(90.0)),
        ])
    }

    fn row_ids(items: &[ViewerItem], s: &Section) -> Vec<Vec<String>> {
        s.rows
            .iter()
            .map(|r| r.iter().map(|&i| items[i].price.item_id.clone()).collect())
            .collect()
    }

    #[test]
    fn families_of_three_share_a_row_with_one_single() {
        let items = currency_families();
        let s = layout(&items, Tab::Category(Category::Currency), "", 4);
        assert_eq!(
            row_ids(&items, &s[0]),
            [
                vec!["c", "gc", "pc", "div"],
                vec!["e", "ge", "pe", "ann"],
                vec!["mir"]
            ]
            .map(|r| r.into_iter().map(String::from).collect::<Vec<_>>()),
            "familias primero; 3/1 con el suelto de más volumen al lado"
        );
    }

    #[test]
    fn families_of_four_fill_a_row_and_split_evenly_in_two_columns() {
        let items = currency_families();
        let s = layout(&items, Tab::Category(Category::Essences), "", 4);
        assert_eq!(
            row_ids(&items, &s[0]),
            [vec!["le", "ess", "gess", "pess"], vec!["x"]]
                .map(|r| r.into_iter().map(String::from).collect::<Vec<_>>())
        );
        let two = layout(&items, Tab::Category(Category::Essences), "", 2);
        assert_eq!(
            row_ids(&items, &two[0]),
            [vec!["le", "ess"], vec!["gess", "pess"], vec!["x"]]
                .map(|r| r.into_iter().map(String::from).collect::<Vec<_>>())
        );
    }

    #[test]
    fn columns_are_four_two_or_one() {
        assert_eq!(columns_for(10.0), 1);
        assert_eq!(columns_for(2.0 * TILE_W + GAP), 2);
        assert_eq!(columns_for(4.0 * TILE_W + 3.0 * GAP - 1.0), 2, "nunca 3");
        assert_eq!(columns_for(4.0 * TILE_W + 3.0 * GAP), 4);
        assert_eq!(columns_for(5000.0), 4);
    }

    fn sec(rows: Vec<Vec<usize>>) -> Section {
        let items: Vec<usize> = rows.iter().flatten().copied().collect();
        Section {
            category: Category::Currency,
            total: items.len(),
            rows,
            items,
        }
    }

    #[test]
    fn detail_goes_under_the_row_of_the_item() {
        let s = sec(vec![vec![10, 11, 12, 13], vec![14, 15], vec![16]]);
        assert_eq!(detail_row(&s, 10), Some(0));
        assert_eq!(detail_row(&s, 15), Some(1));
        assert_eq!(detail_row(&s, 16), Some(2));
        assert_eq!(detail_row(&s, 99), None);
    }

    #[test]
    fn only_one_detail_open() {
        let mut open = None;
        toggle(&mut open, "a");
        assert_eq!(open.as_deref(), Some("a"));
        toggle(&mut open, "b");
        assert_eq!(open.as_deref(), Some("b"), "otra ficha sustituye al detalle");
        toggle(&mut open, "b");
        assert_eq!(open, None, "la misma ficha lo cierra");
    }

    #[test]
    fn arrows_move_within_and_across_sections() {
        // Sección A: filas [0,1,2] y [3,4]; sección B: [10,11].
        let s = vec![sec(vec![vec![0, 1, 2], vec![3, 4]]), sec(vec![vec![10, 11]])];
        assert_eq!(
            navigate(&s, None, Dir::Down),
            Some(0),
            "sin selección: el primero"
        );
        assert_eq!(navigate(&s, Some(0), Dir::Right), Some(1));
        assert_eq!(navigate(&s, Some(0), Dir::Left), Some(0), "borde: se queda");
        assert_eq!(
            navigate(&s, Some(2), Dir::Down),
            Some(4),
            "columna sin ficha: la última de la fila"
        );
        assert_eq!(navigate(&s, Some(1), Dir::Down), Some(4));
        assert_eq!(
            navigate(&s, Some(4), Dir::Down),
            Some(11),
            "cruza a la sección siguiente"
        );
        assert_eq!(
            navigate(&s, Some(10), Dir::Up),
            Some(3),
            "sube a la última fila de la anterior"
        );
        assert_eq!(
            navigate(&s, Some(2), Dir::Right),
            Some(3),
            "fin de fila: la siguiente"
        );
        assert_eq!(navigate(&s, Some(10), Dir::Left), Some(4));
        assert_eq!(navigate(&s, Some(11), Dir::Down), Some(11));
        assert_eq!(
            navigate(&s, Some(99), Dir::Up),
            Some(0),
            "selección perdida: el primero"
        );
        assert_eq!(navigate(&[], None, Dir::Up), None);
    }

    #[test]
    fn value_formatting() {
        let p = price("a", "A", Category::Currency, None);
        assert_eq!(format_value(&p, RefCurrency::Exalted), "400 ex");
        assert_eq!(format_value(&p, RefCurrency::Divine), "1.00 div");
        assert_eq!(format_value(&p, RefCurrency::Chaos), "400 ex", "sin tasa a Chaos");
        assert_eq!(fmt_compact(1_130_622.0), "1.13M");
        assert_eq!(fmt_compact(196_065.0), "196k");
        assert_eq!(fmt_compact(37_520.0), "37.5k");
        assert_eq!(fmt_compact(6521.0), "6521");
        assert_eq!(fmt_compact(20.6), "20.6");
    }

    #[test]
    fn tiles_add_chaos_and_divine_when_worth_one() {
        let mut p = price("x", "X", Category::Currency, None);
        p.chaos_per_divine = 16.0;
        p.value_divine = 2.0;
        assert_eq!(
            format_tile_value(&p, RefCurrency::Exalted),
            "800 ex · 32.0 c · 2.00 div"
        );
        p.value_divine = 0.1; // 40 ex, 1.6 c
        assert_eq!(format_tile_value(&p, RefCurrency::Exalted), "40.0 ex · 1.60 c");
        p.value_divine = 0.01; // 4 ex, 0.16 c
        assert_eq!(format_tile_value(&p, RefCurrency::Exalted), "4.00 ex");
    }

    #[test]
    fn tier_marks_only_when_the_icon_is_shared() {
        let mk = |name: &str, icon: &str| {
            let mut p = price(name, name, Category::Currency, None);
            p.icon_url = Some(icon.into());
            p
        };
        let items = build_items(vec![
            mk("Chaos Orb", "chaos.webp"),
            mk("Greater Chaos Orb", "chaos.webp"),
            mk("Perfect Chaos Orb", "chaos.webp"),
            mk("Essence of Haste", "haste.webp"),
            mk("Greater Essence of Haste", "haste-greater.webp"),
        ]);
        let m = |n: &str| items.iter().find(|i| i.price.name == n).unwrap().marks;
        assert_eq!(
            (m("Chaos Orb"), m("Greater Chaos Orb"), m("Perfect Chaos Orb")),
            (0, 2, 3)
        );
        assert_eq!(m("Greater Essence of Haste"), 0, "icono propio: sin marcas");
    }
}
