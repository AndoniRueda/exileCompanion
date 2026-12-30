//! Imágenes del árbol de PoB2 (spec 009 US4; research R4): hojas `TreeData/<ver>/*.dds.zst`.
//!
//! Cada hoja es un DDS (cabecera DX10, array de texturas BC1 o BC7 con mipmaps) comprimido con zstd.
//! `tree.json` dice en qué hoja y capa está cada icono (`ddsCoords[<hoja>][<icono>] = capa`, desde 1).
//! Solo se lee de la instalación local de PoB2; nada se copia.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bc1,
    Bc7,
    /// Sin comprimir, 4 bytes por píxel (las hojas `_RGBA` de las gemas).
    Rgba8,
}

impl Format {
    /// Bytes de un nivel de mipmap de `w × h`.
    fn level_bytes(self, w: usize, h: usize) -> usize {
        match self {
            Self::Bc1 => w.div_ceil(4) * h.div_ceil(4) * 8,
            Self::Bc7 => w.div_ceil(4) * h.div_ceil(4) * 16,
            Self::Rgba8 => w * h * 4,
        }
    }
}

/// Una hoja ya descomprimida (los bloques BC siguen sin decodificar: se decodifica solo lo que se pide).
#[derive(Debug, Clone)]
pub struct Sheet {
    pub width: usize,
    pub height: usize,
    pub layers: usize,
    pub mips: usize,
    pub format: Format,
    data: Vec<u8>,
}

/// Imagen RGBA (sin premultiplicar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

fn u32_at(b: &[u8], o: usize) -> Option<usize> {
    let s: [u8; 4] = b.get(o..o + 4)?.try_into().ok()?;
    usize::try_from(u32::from_le_bytes(s)).ok()
}

fn mip_size(w: usize, h: usize, level: usize, format: Format) -> (usize, usize, usize) {
    let (mw, mh) = ((w >> level).max(1), (h >> level).max(1));
    (mw, mh, format.level_bytes(mw, mh))
}

impl Sheet {
    /// Desde los bytes de un `.dds` (ya sin zstd).
    pub fn from_dds(b: Vec<u8>) -> Result<Self, String> {
        if b.get(0..4) != Some(b"DDS ") {
            return Err("no es un DDS".into());
        }
        if b.get(84..88) != Some(b"DX10") {
            return Err("DDS sin cabecera DX10".into());
        }
        let field = |o| u32_at(&b, o).ok_or_else(|| "cabecera DDS corta".to_owned());
        let (height, width) = (field(12)?, field(16)?);
        let mips = field(28)?.max(1);
        let format = match field(128)? {
            70..=72 => Format::Bc1,
            97..=99 => Format::Bc7,
            27..=29 => Format::Rgba8,
            f => return Err(format!("formato DXGI {f} no soportado")),
        };
        let layers = field(140)?.max(1);
        let need: usize = (0..mips)
            .map(|m| mip_size(width, height, m, format).2)
            .sum::<usize>()
            * layers;
        if b.len() < 148 + need {
            return Err("DDS con menos datos de los que dice su cabecera".into());
        }
        let mut data = b;
        data.drain(..148);
        Ok(Self {
            width,
            height,
            layers,
            mips,
            format,
            data,
        })
    }

    /// Lee y descomprime una hoja `.dds.zst`.
    pub fn read(path: &Path) -> Result<Self, String> {
        let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut d = ruzstd::decoding::StreamingDecoder::new(f).map_err(|e| e.to_string())?;
        let mut b = Vec::new();
        d.read_to_end(&mut b).map_err(|e| e.to_string())?;
        Self::from_dds(b)
    }

    /// Una capa (desde 0) en el nivel de mipmap `mip` (0 = tamaño completo, 1 = la mitad…).
    #[must_use]
    #[allow(clippy::many_single_char_names)] // ancho, alto y canales de color
    pub fn layer(&self, layer: usize, mip: usize) -> Option<Rgba> {
        if layer >= self.layers {
            return None;
        }
        let mip = mip.min(self.mips - 1);
        let block = self.format;
        let per_layer: usize = (0..self.mips)
            .map(|m| mip_size(self.width, self.height, m, block).2)
            .sum();
        let before: usize = (0..mip)
            .map(|m| mip_size(self.width, self.height, m, block).2)
            .sum();
        let (w, h, len) = mip_size(self.width, self.height, mip, block);
        let start = layer * per_layer + before;
        let src = self.data.get(start..start + len)?;
        if block == Format::Rgba8 {
            return Some(Rgba {
                width: w,
                height: h,
                pixels: src.to_vec(),
            });
        }
        let mut out = vec![0_u32; w * h];
        let ok = match self.format {
            Format::Bc1 => texture2ddecoder::decode_bc1a(src, w, h, &mut out),
            Format::Bc7 => texture2ddecoder::decode_bc7(src, w, h, &mut out),
            Format::Rgba8 => return None,
        };
        ok.ok()?;
        // El decodificador da cada píxel como `[b, g, r, a]` en little-endian.
        let pixels = out
            .iter()
            .flat_map(|p| {
                let [b, g, r, a] = p.to_le_bytes();
                [r, g, b, a]
            })
            .collect();
        Some(Rgba {
            width: w,
            height: h,
            pixels,
        })
    }
}

/// Dónde está cada imagen: nombre (ruta del icono o nombre del marco) → (hoja, capa desde 0).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtIndex {
    pub by_name: HashMap<String, (String, usize)>,
}

impl ArtIndex {
    /// Desde `tree.json` (`ddsCoords`).
    #[must_use]
    pub fn from_tree_json(v: &Value) -> Self {
        let mut by_name = HashMap::new();
        if let Some(sheets) = v.get("ddsCoords").and_then(Value::as_object) {
            for (sheet, entries) in sheets {
                // Solo las hojas normales de iconos y las de marcos; las «disabled» se tiñen en su lugar.
                if sheet.starts_with("skills-disabled") {
                    continue;
                }
                for (name, layer) in entries.as_object().into_iter().flatten() {
                    if let Some(l) = layer
                        .as_u64()
                        .and_then(|l| usize::try_from(l).ok())
                        .filter(|l| *l >= 1)
                    {
                        // Un icono puede estar en varias hojas (64 y 128 px): gana la de más resolución.
                        let keep = by_name
                            .get(name)
                            .is_none_or(|(s, _): &(String, usize)| sheet_px(sheet) > sheet_px(s));
                        if keep {
                            by_name.insert(name.clone(), (sheet.clone(), l - 1));
                        }
                    }
                }
            }
        }
        Self { by_name }
    }
}

impl ArtIndex {
    /// Desde `Data/Skills/SkillAssets.lua` de PoB2: solo las hojas de iconos de gema
    /// (`["gem-icons_…"]={ ["Art/…dds"]=capa, … }`).
    #[must_use]
    pub fn from_skill_assets(lua: &str) -> Self {
        let mut by_name = HashMap::new();
        let mut sheet: Option<String> = None;
        for line in lua.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("[\"").and_then(|r| r.strip_suffix("\"]={")) {
                sheet = rest.starts_with("gem-icons").then(|| rest.to_owned());
                continue;
            }
            let Some(sh) = &sheet else { continue };
            if t.starts_with('}') {
                sheet = None;
                continue;
            }
            if let Some((name, n)) = t.strip_prefix("[\"").and_then(|r| r.split_once("\"]="))
                && let Ok(l) = n.trim_end_matches(',').parse::<usize>()
                && l >= 1
            {
                by_name.insert(name.to_owned(), (sh.clone(), l - 1));
            }
        }
        Self { by_name }
    }
}

/// Lado en px de una hoja por su nombre (`skills_128_128_BC1.dds.zst` → 128).
#[must_use]
pub fn sheet_px(name: &str) -> usize {
    name.split('_').find_map(|p| p.parse().ok()).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// DDS sintético: 8×8 BC1, 2 capas, 2 mips (bloques de color sólido).
    fn tiny_dds() -> Vec<u8> {
        let mut b = vec![0_u8; 148];
        b[0..4].copy_from_slice(b"DDS ");
        let put = |b: &mut Vec<u8>, o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut b, 12, 8);
        put(&mut b, 16, 8);
        put(&mut b, 28, 2);
        b[84..88].copy_from_slice(b"DX10");
        put(&mut b, 128, 71);
        put(&mut b, 140, 2);
        // Bloque BC1: color0 = color1 = rojo puro (RGB565 0xF800), índices 0 → todo rojo.
        let red = [0x00, 0xF8, 0x00, 0xF8, 0, 0, 0, 0];
        // Bloque azul (0x001F) para la segunda capa.
        let blue = [0x1F, 0x00, 0x1F, 0x00, 0, 0, 0, 0];
        for layer in [red, blue] {
            // mip 0: 2×2 bloques; mip 1: 1 bloque.
            for _ in 0..5 {
                b.extend_from_slice(&layer);
            }
        }
        b
    }

    #[test]
    fn reads_layers_and_mips() {
        let s = Sheet::from_dds(tiny_dds()).unwrap();
        assert_eq!(
            (s.width, s.height, s.layers, s.mips, s.format),
            (8, 8, 2, 2, Format::Bc1)
        );
        let a = s.layer(0, 0).unwrap();
        assert_eq!((a.width, a.height), (8, 8));
        assert_eq!(&a.pixels[0..4], &[255, 0, 0, 255]);
        let b = s.layer(1, 1).unwrap();
        assert_eq!((b.width, b.height), (4, 4));
        assert_eq!(&b.pixels[0..4], &[0, 0, 255, 255]);
        assert!(s.layer(2, 0).is_none());
    }

    #[test]
    fn rejects_bad_files() {
        assert!(Sheet::from_dds(b"nope".to_vec()).is_err());
        let mut short = tiny_dds();
        short.truncate(150);
        assert!(Sheet::from_dds(short).is_err());
    }

    #[test]
    fn skill_assets_index() {
        let lua = "return {\n\tddsCoords={\n\t\t[\"gem-backgrounds_708_380_BC7.dds.zst\"]={\n\t\t\tArcPlayer={\n\t\t\t\t[1]=0,\n\t\t\t}\n\t\t},\n\t\t[\"gem-icons_64_64_BC1.dds.zst\"]={\n\t\t\t[\"Art/2DArt/SkillIcons/SorceressSpark.dds\"]=7,\n\t\t\t[\"Art/2DArt/SkillIcons/Arc.dds\"]=1\n\t\t}\n\t}\n}";
        let i = ArtIndex::from_skill_assets(lua);
        assert_eq!(i.by_name.len(), 2);
        assert_eq!(
            i.by_name["Art/2DArt/SkillIcons/SorceressSpark.dds"],
            ("gem-icons_64_64_BC1.dds.zst".to_owned(), 6)
        );
    }

    #[test]
    fn index_prefers_big_sheets() {
        let v = json!({"ddsCoords": {
            "skills_128_128_BC1.dds.zst": {"Art/a.dds": 3, "Art/b.dds": 1},
            "skills_64_64_BC1.dds.zst": {"Art/a.dds": 2},
            "skills-disabled_64_64_BC1.dds.zst": {"Art/c.dds": 1},
            "group-background_112_112_BC7.dds.zst": {"PSSkillFrame": 1}
        }});
        let i = ArtIndex::from_tree_json(&v);
        assert_eq!(
            i.by_name["Art/a.dds"],
            ("skills_128_128_BC1.dds.zst".to_owned(), 2)
        );
        assert_eq!(
            i.by_name["Art/b.dds"],
            ("skills_128_128_BC1.dds.zst".to_owned(), 0)
        );
        assert_eq!(i.by_name["PSSkillFrame"].1, 0);
        assert!(!i.by_name.contains_key("Art/c.dds"));
        assert_eq!(sheet_px("skills_168_168_BC7.dds.zst"), 168);
    }
}
