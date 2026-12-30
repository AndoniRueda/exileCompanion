//! Imágenes de la instalación local de PoB2 (spec 009 FR-012): siluetas de slot, cabeceras y separadores
//! del tooltip por rareza. Se leen en solo lectura al abrir Equipo y se sueltan al dejar la pestaña Build.
//! No se copian a ningún sitio.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions};

/// Archivos de `Assets/` que usa la vista.
const FILES: &[&str] = &[
    "icon_helmet",
    "icon_body_armour",
    "icon_gloves",
    "icon_boots",
    "icon_belt",
    "icon_amulet",
    "icon_ring_left",
    "icon_ring_right",
    "icon_weapon",
    "icon_weapon_2",
    "icon_flask",
    "icon_jewel",
    "itemsheaderwhiteleft",
    "itemsheaderwhitemiddle",
    "itemsheaderwhiteright",
    "itemsheadermagicleft",
    "itemsheadermagicmiddle",
    "itemsheadermagicright",
    "itemsheaderrareleft",
    "itemsheaderraremiddle",
    "itemsheaderrareright",
    "itemsheaderuniqueleft",
    "itemsheaderuniquemiddle",
    "itemsheaderuniqueright",
    "itemsseparatorwhite",
    "itemsseparatormagic",
    "itemsseparatorrare",
    "itemsseparatorunique",
    "itemsheadergemleft",
    "itemsheadergemmiddle",
    "itemsheadergemright",
    "itemsseparatorgem",
    "normalpassiveheaderleft",
    "normalpassiveheadermiddle",
    "normalpassiveheaderright",
    "notablepassiveheaderleft",
    "notablepassiveheadermiddle",
    "notablepassiveheaderright",
    "keystonepassiveheaderleft",
    "keystonepassiveheadermiddle",
    "keystonepassiveheaderright",
    "ascendancypassiveheaderleft",
    "ascendancypassiveheadermiddle",
    "ascendancypassiveheaderright",
    "jewelpassiveheaderleft",
    "jewelpassiveheadermiddle",
    "jewelpassiveheaderright",
];

#[derive(Default, Clone)]
pub struct PobArt {
    tex: HashMap<&'static str, TextureHandle>,
}

impl PobArt {
    /// Lee las imágenes de `<pob2>/Assets`. Las que falten se dibujan con formas simples.
    pub fn load(ctx: &egui::Context, pob_dir: &Path) -> Self {
        let dir = pob_dir.join("Assets");
        let mut tex = HashMap::new();
        for &f in FILES {
            let Some(img) = read_png(&dir.join(format!("{f}.png"))) else {
                tracing::debug!(file = f, "imagen de PoB2 no disponible");
                continue;
            };
            let opts = if f.starts_with("icon_") {
                TextureOptions::NEAREST
            } else {
                TextureOptions::LINEAR
            };
            tex.insert(f, ctx.load_texture(format!("pob2/{f}"), img, opts));
        }
        Self { tex }
    }

    pub fn get(&self, name: &str) -> Option<TextureId> {
        self.tex.get(name).map(TextureHandle::id)
    }

    /// Silueta del slot (`Ring 1`, `Weapon 2`…).
    pub fn slot_icon(&self, slot: &str) -> Option<TextureId> {
        let f = match slot {
            "Helmet" => "icon_helmet",
            "Body Armour" => "icon_body_armour",
            "Gloves" => "icon_gloves",
            "Boots" => "icon_boots",
            "Belt" => "icon_belt",
            "Amulet" => "icon_amulet",
            "Ring 1" => "icon_ring_left",
            "Ring 2" => "icon_ring_right",
            "Weapon 2" => "icon_weapon_2",
            s if s.starts_with("Weapon") => "icon_weapon",
            s if s.starts_with("Flask") || s.starts_with("Charm") => "icon_flask",
            _ => "icon_jewel",
        };
        self.get(f)
    }
}

/// Palabra de PoB2 para la rareza (`itemsheader<palabra>…`).
pub fn rarity_word(rarity: &str) -> &'static str {
    match rarity.to_ascii_uppercase().as_str() {
        "MAGIC" => "magic",
        "RARE" => "rare",
        "UNIQUE" | "RELIC" => "unique",
        _ => "white",
    }
}

fn read_png(path: &Path) -> Option<ColorImage> {
    let file = std::fs::File::open(path).ok()?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let n = w * h;
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf[..n * 4].to_vec(),
        png::ColorType::Rgb => buf[..n * 3]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf[..n * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf[..n].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

/// Iconos y marcos del árbol (spec 009 US4): se decodifican en un hilo al abrir Pasivas y se sueltan al
/// salir. Si algo falla, el árbol se dibuja como antes.
#[derive(Default)]
pub struct TreeArt {
    tex: HashMap<String, TextureHandle>,
    rx: Option<std::sync::mpsc::Receiver<Vec<(String, ec_build::tree_art::Rgba)>>>,
    /// Versión del árbol pedida (para no repetir).
    pub version: Option<String>,
}

/// Marcos de nodo de `tree.json` (`nodeOverlay`): normal, notable y keystone, asignado y sin asignar.
pub const FRAMES: &[&str] = &[
    "PSSkillFrame",
    "PSSkillFrameActive",
    "NotableFrameUnallocated",
    "NotableFrameAllocated",
    "KeystoneFrameUnallocated",
    "KeystoneFrameAllocated",
    "JewelFrameUnallocated",
    "JewelFrameAllocated",
];

impl TreeArt {
    /// Arranca la lectura de `<pob2>/TreeData/<versión>`: iconos de los nodos y marcos.
    pub fn start(pob_dir: &Path, version: &str, icons: Vec<String>, waker: egui::Context) -> Self {
        let dir = pob_dir.join("TreeData").join(version);
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("tree-art".into())
            .spawn(move || {
                let t = std::time::Instant::now();
                let out = decode_all(&dir, icons, false);
                tracing::info!(
                    n = out.len(),
                    ms = t.elapsed().as_millis(),
                    "árbol: imágenes de PoB2 leídas"
                );
                let _ = tx.send(out);
                waker.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!(%e, "árbol: sin hilo para las imágenes");
        }
        Self {
            tex: HashMap::new(),
            rx: Some(rx),
            version: Some(version.to_owned()),
        }
    }

    /// Iconos de gemas de `<pob2>/Data/Skills` (`SkillAssets.lua`), para la subvista Gemas.
    pub fn start_gems(pob_dir: &Path, icons: Vec<String>, waker: egui::Context) -> Self {
        let dir = pob_dir.join("Data").join("Skills");
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("gem-art".into()).spawn(move || {
            let out = decode_all(&dir, icons, true);
            tracing::info!(n = out.len(), "gemas: iconos de PoB2 leídos");
            let _ = tx.send(out);
            waker.request_repaint();
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "gemas: sin hilo para los iconos");
        }
        Self {
            tex: HashMap::new(),
            rx: Some(rx),
            version: Some("gems".to_owned()),
        }
    }

    /// Sube a texturas lo que haya llegado.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        if let Ok(list) = rx.try_recv() {
            for (name, img) in list {
                let c = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.pixels);
                let h = ctx.load_texture(format!("tree/{name}"), c, crate::icons::MIPMAPPED);
                self.tex.insert(name, h);
            }
            self.rx = None;
        }
    }

    pub fn get(&self, name: &str) -> Option<TextureId> {
        self.tex.get(name).map(TextureHandle::id)
    }
}

/// `gems`: índice de `SkillAssets.lua` (iconos de gema); si no, el de `tree.json` más los marcos.
fn decode_all(dir: &Path, mut names: Vec<String>, gems: bool) -> Vec<(String, ec_build::tree_art::Rgba)> {
    use ec_build::tree_art::{ArtIndex, Sheet};
    let file = if gems { "SkillAssets.lua" } else { "tree.json" };
    let text = match std::fs::read_to_string(dir.join(file)) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(%e, file, "imágenes de PoB2: sin índice");
            return Vec::new();
        }
    };
    let idx = if gems {
        ArtIndex::from_skill_assets(&text)
    } else {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Vec::new();
        };
        names.extend(FRAMES.iter().map(|s| (*s).to_owned()));
        ArtIndex::from_tree_json(&v)
    };
    names.sort_unstable();
    names.dedup();
    let mut sheets: HashMap<String, Option<Sheet>> = HashMap::new();
    let mut out = Vec::new();
    for name in names {
        let Some((sheet, layer)) = idx.by_name.get(&name) else {
            continue;
        };
        let s = sheets
            .entry(sheet.clone())
            .or_insert_with(|| match Sheet::read(&dir.join(sheet)) {
                Ok(s) => Some(s),
                Err(e) => {
                    tracing::warn!(%e, sheet = %sheet, "árbol: hoja de PoB2 ilegible");
                    None
                }
            });
        let Some(s) = s else { continue };
        // Tamaño completo: la textura lleva sus mipmaps para cuando el zoom aleja.
        // Los fondos de ascendencia son enormes (hasta 4008 px): basta un mipmap de ~1000 px.
        let mut mip = 0;
        while (s.width >> mip) > 1100 {
            mip += 1;
        }
        if let Some(img) = s.layer(*layer, mip) {
            out.push((name, img));
        }
    }
    out
}
