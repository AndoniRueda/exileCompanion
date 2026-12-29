//! PNG/WebP → RGBA premultiplicado de como mucho 64×64 (research R2).

use std::io::Cursor;

use crate::url::Ext;

/// Lado máximo de la imagen entregada a la UI.
pub const MAX_SIDE: usize = 64;
/// Lado máximo para iconos que se dibujan grandes (cuadrícula del alijo, spec 004).
pub const LARGE_SIDE: usize = 256;
/// Lado máximo aceptado al decodificar (protege de imágenes enormes).
const MAX_SOURCE_SIDE: u32 = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub size: [usize; 2],
    /// RGBA premultiplicado, `size[0] * size[1] * 4` bytes.
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "icono no válido: {}", self.0)
    }
}

/// Detecta el formato por la firma; si no se reconoce, usa la extensión de la URL.
fn sniff(bytes: &[u8], ext: Ext) -> Ext {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ext::Png
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Ext::Webp
    } else {
        ext
    }
}

pub fn decode(bytes: &[u8], ext: Ext) -> Result<Rgba, DecodeError> {
    decode_max(bytes, ext, MAX_SIDE)
}

/// Como `decode`, con el lado máximo que se pida.
pub fn decode_max(bytes: &[u8], ext: Ext, max_side: usize) -> Result<Rgba, DecodeError> {
    let (w, h, rgba) = match sniff(bytes, ext) {
        Ext::Png => decode_png(bytes)?,
        Ext::Webp => decode_webp(bytes)?,
    };
    Ok(downscale(&premultiply(rgba), w as usize, h as usize, max_side))
}

fn check_dims(w: u32, h: u32) -> Result<(), DecodeError> {
    if w == 0 || h == 0 || w > MAX_SOURCE_SIDE || h > MAX_SOURCE_SIDE {
        return Err(DecodeError(format!("tamaño {w}×{h}")));
    }
    Ok(())
}

fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), DecodeError> {
    let err = |e: png::DecodingError| DecodeError(e.to_string());
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(err)?;
    let (w, h) = {
        let i = reader.info();
        (i.width, i.height)
    };
    check_dims(w, h)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| DecodeError("tamaño de búfer".into()))?;
    let mut buf = vec![0; size];
    let frame = reader.next_frame(&mut buf).map_err(err)?;
    let data = &buf[..frame.buffer_size()];
    let px = (w * h) as usize;
    let rgba = match frame.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err(DecodeError("PNG indexado sin expandir".into())),
    };
    if rgba.len() != px * 4 {
        return Err(DecodeError("datos incompletos".into()));
    }
    Ok((w, h, rgba))
}

fn decode_webp(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), DecodeError> {
    let err = |e: image_webp::DecodingError| DecodeError(e.to_string());
    let mut dec = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(err)?;
    let (w, h) = dec.dimensions();
    check_dims(w, h)?;
    let size = dec
        .output_buffer_size()
        .ok_or_else(|| DecodeError("tamaño de búfer".into()))?;
    let mut buf = vec![0; size];
    dec.read_image(&mut buf).map_err(err)?;
    let rgba = if dec.has_alpha() {
        buf
    } else {
        buf.as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect()
    };
    if rgba.len() != (w * h) as usize * 4 {
        return Err(DecodeError("datos incompletos".into()));
    }
    Ok((w, h, rgba))
}

#[allow(clippy::cast_possible_truncation)]
fn premultiply(mut rgba: Vec<u8>) -> Vec<u8> {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    rgba
}

/// Reduce con filtro de caja para que el lado mayor sea ≤ `MAX_SIDE`. Las imágenes pequeñas se dejan igual:
/// la UI las escala al dibujar con filtrado lineal.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn downscale(src: &[u8], w: usize, h: usize, max_side: usize) -> Rgba {
    let side = w.max(h);
    if side <= max_side {
        return Rgba {
            size: [w, h],
            pixels: src.to_vec(),
        };
    }
    let tw = ((w * max_side) as f64 / side as f64).round().max(1.0) as usize;
    let th = ((h * max_side) as f64 / side as f64).round().max(1.0) as usize;
    let mut out = vec![0u8; tw * th * 4];
    for ty in 0..th {
        let y0 = ty * h / th;
        let y1 = ((ty + 1) * h).div_ceil(th).min(h);
        for tx in 0..tw {
            let x0 = tx * w / tw;
            let x1 = ((tx + 1) * w).div_ceil(tw).min(w);
            let mut acc = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 4;
                    for c in 0..4 {
                        acc[c] += u32::from(src[i + c]);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            let o = (ty * tw + tx) * 4;
            for c in 0..4 {
                out[o + c] = ((acc[c] + n / 2) / n) as u8;
            }
        }
    }
    Rgba {
        size: [tw, th],
        pixels: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = include_bytes!("../tests/fixtures/icon.png");
    const WEBP: &[u8] = include_bytes!("../tests/fixtures/icon.webp");

    fn has_transparency(img: &Rgba) -> bool {
        img.pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0)
            && img.pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255)
    }

    #[test]
    fn decodes_official_png() {
        let img = decode(PNG, Ext::Png).unwrap();
        assert_eq!(img.size, [47, 47], "más pequeño que 64: no se reescala");
        assert_eq!(img.pixels.len(), 47 * 47 * 4);
        assert!(has_transparency(&img));
    }

    #[test]
    fn decodes_ninja_webp_and_downscales() {
        let img = decode(WEBP, Ext::Webp).unwrap();
        assert_eq!(img.size, [64, 64]);
        assert_eq!(img.pixels.len(), 64 * 64 * 4);
        assert!(has_transparency(&img));
    }

    #[test]
    fn sniffs_format_over_extension() {
        assert!(decode(WEBP, Ext::Png).is_ok());
        assert!(decode(PNG, Ext::Webp).is_ok());
    }

    #[test]
    fn rejects_garbage_and_truncated() {
        assert!(decode(b"not an image", Ext::Png).is_err());
        assert!(decode(&PNG[..PNG.len() / 2], Ext::Png).is_err());
        assert!(decode(&WEBP[..40], Ext::Webp).is_err());
    }

    #[test]
    fn premultiplied_alpha() {
        let p = premultiply(vec![200, 100, 50, 0, 200, 100, 50, 255, 200, 100, 50, 128]);
        assert_eq!(&p[0..4], &[0, 0, 0, 0]);
        assert_eq!(&p[4..8], &[200, 100, 50, 255]);
        assert_eq!(&p[8..12], &[100, 50, 25, 128]);
    }

    #[test]
    fn box_filter_keeps_aspect() {
        let src = vec![255u8; 128 * 64 * 4];
        let img = downscale(&src, 128, 64, MAX_SIDE);
        assert_eq!(img.size, [64, 32]);
        assert!(img.pixels.iter().all(|&v| v == 255));
    }
}
