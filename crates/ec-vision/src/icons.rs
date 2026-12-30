//! Reconocimiento por icono (research R4): el recorte de la captura se compara con los iconos oficiales
//! del mismo tamaño en casillas. Firma = miniatura en color de 8×8 px por casilla, normalizada; la
//! semejanza es la correlación (1 = idénticas). Ante la duda, nada: mejor «no reconocida» que el precio
//! de otro objeto (SC-002).

use crate::Image;
use crate::ritual::{COLS, Grid, ROWS};

/// Lado de la miniatura por casilla.
pub const PX_PER_CELL: usize = 8;
/// Fondo de las casillas de Favours: los iconos (con transparencia) se componen sobre él.
pub const SLOT_BG: [u8; 3] = [4, 4, 29];
/// Semejanza mínima para aceptar y margen mínimo sobre el segundo mejor. Calibrados con una captura real
/// de Favours a 720p, 1080p, 1440p y 4K contra 1135 iconos: los aciertos dan 0,72–0,97 con 0,05–0,6 de
/// margen; las casillas sueltas de un objeto mayor, < 0,01 de margen.
pub const MIN_SCORE: f32 = 0.70;
pub const MIN_MARGIN: f32 = 0.04;

#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    /// Tamaño en casillas.
    pub cells: (u8, u8),
    /// Brillo normalizado (la forma).
    luma: Vec<f32>,
    /// Color normalizado (rojo−verde y azul−verde): distingue iconos con la misma forma y distinto
    /// tono, como los omens.
    chroma: Vec<f32>,
}

/// Miniatura `tw×th` (RGB, compuesta sobre `SLOT_BG`) por promedio de cajas.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn thumb(img: &Image, tw: usize, th: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(tw * th * 3);
    let sx = img.w as f32 / tw as f32;
    let sy = img.h as f32 / th as f32;
    for ty in 0..th {
        for tx in 0..tw {
            let (x0, x1) = (
                (tx as f32 * sx) as u32,
                (((tx + 1) as f32 * sx) as u32).max(tx as u32 + 1),
            );
            let (y0, y1) = (
                (ty as f32 * sy) as u32,
                (((ty + 1) as f32 * sy) as u32).max(ty as u32 + 1),
            );
            let mut acc = [0f32; 3];
            let mut n = 0f32;
            for y in y0..y1.min(img.h) {
                for x in x0..x1.min(img.w) {
                    let p = img.px(x, y);
                    let a = f32::from(p[3]) / 255.0;
                    for c in 0..3 {
                        acc[c] += f32::from(p[c]) * a + f32::from(SLOT_BG[c]) * (1.0 - a);
                    }
                    n += 1.0;
                }
            }
            for v in acc {
                out.push(v / n.max(1.0));
            }
        }
    }
    out
}

fn normalized(mut v: Vec<f32>) -> Vec<f32> {
    #[allow(clippy::cast_precision_loss)]
    let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
    for x in &mut v {
        *x -= mean;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    for x in &mut v {
        *x /= norm;
    }
    v
}

impl Signature {
    /// Firma de una imagen que ocupa `cells` casillas (icono oficial o recorte de la captura).
    #[must_use]
    pub fn of(img: &Image, cells: (u8, u8)) -> Self {
        let tw = usize::from(cells.0) * PX_PER_CELL;
        let th = usize::from(cells.1) * PX_PER_CELL;
        let rgb = thumb(img, tw, th);
        let luma = rgb
            .chunks(3)
            .map(|p| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2])
            .collect();
        let chroma = rgb.chunks(3).flat_map(|p| [p[0] - p[1], p[2] - p[1]]).collect();
        Self {
            cells,
            luma: normalized(luma),
            chroma: normalized(chroma),
        }
    }

    /// Semejanza entre −1 y 1: media de la correlación de forma y la de color (0 si los tamaños no
    /// coinciden).
    #[must_use]
    pub fn similarity(&self, other: &Self) -> f32 {
        if self.cells != other.cells {
            return 0.0;
        }
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        0.8 * dot(&self.luma, &other.luma) + 0.2 * dot(&self.chroma, &other.chroma)
    }
}

/// Tamaño en casillas de un icono oficial: los del CDN de GGG miden 47 px por casilla; el resto
/// (poe.ninja, cuadrados) es 1×1.
#[must_use]
pub fn cells_of_icon(w: u32, h: u32) -> (u8, u8) {
    if w % 47 == 0 && h % 47 == 0 && w >= 47 {
        let c = |v: u32| u8::try_from(v / 47).unwrap_or(1).clamp(1, 4);
        (c(w), c(h))
    } else if w == h {
        (1, 1)
    } else {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let ratio = (h as f32 / w as f32).round() as u8;
        (1, ratio.clamp(1, 4))
    }
}

/// Un objeto reconocido en la rejilla.
#[derive(Debug, Clone, PartialEq)]
pub struct GridMatch {
    pub col: usize,
    pub row: usize,
    pub cells: (u8, u8),
    /// Índice en la lista de candidatos.
    pub candidate: usize,
    pub score: f32,
}

/// Reconoce los objetos de la rejilla: para cada casilla ocupada como esquina y cada tamaño de
/// candidato que quepa en casillas ocupadas, compara con los candidatos de ese tamaño; acepta de mejor a
/// peor sin solapar casillas y solo si supera `MIN_SCORE` con `MIN_MARGIN` sobre el segundo mejor.
#[must_use]
pub fn match_grid(img: &Image, grid: &Grid, candidates: &[Signature]) -> Vec<GridMatch> {
    let mut sizes: Vec<(u8, u8)> = candidates.iter().map(|c| c.cells).collect();
    sizes.sort_unstable();
    sizes.dedup();
    let fits = |col: usize, row: usize, (w, h): (u8, u8)| {
        let (w, h) = (usize::from(w), usize::from(h));
        col + w <= COLS
            && row + h <= ROWS
            && (row..row + h).all(|r| (col..col + w).all(|c| grid.occupied[r][c]))
    };
    let mut found = Vec::new();
    for row in 0..ROWS {
        for col in 0..COLS {
            if !grid.occupied[row][col] {
                continue;
            }
            for &size in &sizes {
                if !fits(col, row, size) {
                    continue;
                }
                let r = grid.rect(col, row, usize::from(size.0), usize::from(size.1));
                let sig = Signature::of(&img.crop(r), size);
                let mut best = (f32::MIN, usize::MAX);
                let mut second = f32::MIN;
                for (i, c) in candidates.iter().enumerate().filter(|(_, c)| c.cells == size) {
                    let s = sig.similarity(c);
                    if s > best.0 {
                        second = best.0;
                        best = (s, i);
                    } else if s > second {
                        second = s;
                    }
                }
                if best.1 != usize::MAX && best.0 >= MIN_SCORE && best.0 - second >= MIN_MARGIN {
                    found.push(GridMatch {
                        col,
                        row,
                        cells: size,
                        candidate: best.1,
                        score: best.0,
                    });
                }
            }
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut claimed = [[false; COLS]; ROWS];
    let mut out = Vec::new();
    for m in found {
        let (w, h) = (usize::from(m.cells.0), usize::from(m.cells.1));
        if (m.row..m.row + h).any(|r| (m.col..m.col + w).any(|c| claimed[r][c])) {
            continue;
        }
        for row in claimed.iter_mut().skip(m.row).take(h) {
            for c in row.iter_mut().skip(m.col).take(w) {
                *c = true;
            }
        }
        out.push(m);
    }
    out.sort_by_key(|m| (m.row, m.col));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_cells_from_size() {
        assert_eq!(cells_of_icon(94, 141), (2, 3));
        assert_eq!(cells_of_icon(47, 47), (1, 1));
        assert_eq!(cells_of_icon(108, 108), (1, 1));
        assert_eq!(cells_of_icon(212, 420), (1, 2));
    }

    #[test]
    fn identical_images_match_and_different_do_not() {
        let mk = |f: &dyn Fn(u32, u32) -> [u8; 4]| {
            let mut v = Vec::new();
            for y in 0..47 {
                for x in 0..47 {
                    v.extend_from_slice(&f(x, y));
                }
            }
            Image::new(47, 47, v)
        };
        let a = mk(&|x, y| {
            [
                u8::try_from(x * 5).unwrap(),
                u8::try_from(y * 5).unwrap(),
                40,
                255,
            ]
        });
        let b = mk(&|x, y| {
            if (x / 6 + y / 6) % 2 == 0 {
                [200, 60, 200, 255]
            } else {
                [10, 10, 10, 255]
            }
        });
        let (sa, sb) = (Signature::of(&a, (1, 1)), Signature::of(&b, (1, 1)));
        assert!(sa.similarity(&sa) > 0.999);
        assert!(sa.similarity(&sb) < MIN_SCORE);
        assert!(
            sa.similarity(&Signature::of(&a, (1, 2))).abs() < 1e-6,
            "tamaños distintos"
        );
    }

    #[test]
    fn grid_matches_real_capture_against_its_own_crops() {
        let img = crate::ritual::tests::load("ritual_1440p.png");
        let grid = crate::ritual::grid(
            &img,
            crate::Rect {
                x: 408,
                y: 22,
                w: 131,
                h: 24,
            },
        );
        // Candidatos: los objetos reales de la captura (como si fueran sus iconos) y distractores
        // (otras zonas de la misma captura con el mismo tamaño).
        let items = [
            (0, 0, 2, 1),
            (2, 0, 2, 2),
            (0, 1, 2, 2),
            (2, 2, 2, 2),
            (0, 3, 2, 1),
            (0, 4, 2, 2),
            (2, 4, 1, 1),
            (0, 6, 2, 4),
        ];
        let mut cands: Vec<Signature> = items
            .iter()
            .map(|&(c, r, w, h)| Signature::of(&img.crop(grid.rect(c, r, w, h)), (w as u8, h as u8)))
            .collect();
        cands.push(Signature::of(&img.crop(grid.rect(6, 6, 1, 1)), (1, 1)));
        cands.push(Signature::of(&img.crop(grid.rect(1, 0, 2, 2)), (2, 2)));
        let found = match_grid(&img, &grid, &cands);
        let got: Vec<(usize, usize, usize)> = found.iter().map(|m| (m.col, m.row, m.candidate)).collect();
        let want: Vec<(usize, usize, usize)> = items
            .iter()
            .enumerate()
            .map(|(i, &(c, r, _, _))| (c, r, i))
            .collect();
        let mut got_sorted = got.clone();
        got_sorted.sort_unstable();
        let mut want_sorted = want;
        want_sorted.sort_unstable();
        assert_eq!(got_sorted, want_sorted);
    }
}
