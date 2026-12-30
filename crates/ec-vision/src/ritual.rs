//! Rejilla de Favours de Ritual (research R3): se sitúa a partir del título «FAVOURS» que devuelve el OCR
//! y se ajusta buscando sus líneas; cada casilla se marca ocupada si tiene el fondo de color del juego
//! (azul, o rojo en los objetos aplazados) o dibujo suficiente (algunos objetos no llevan fondo).

use crate::{Image, Rect};

pub const COLS: usize = 12;
pub const ROWS: usize = 10;

/// Casilla a 1440p y alto del texto del título a esa resolución (medidos en capturas reales).
const CELL_1440: f32 = 70.0;
const TITLE_H_1440: f32 = 24.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub left: f32,
    pub top: f32,
    pub cell: f32,
    /// `occupied[fila][columna]`.
    pub occupied: [[bool; COLS]; ROWS],
}

impl Grid {
    /// Rectángulo de la casilla `(col, fila)` (o de un bloque de `w×h` casillas).
    #[must_use]
    pub fn rect(&self, col: usize, row: usize, w: usize, h: usize) -> Rect {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        Rect {
            x: (self.left + col as f32 * self.cell).round() as i32,
            y: (self.top + row as f32 * self.cell).round() as i32,
            w: (w as f32 * self.cell).round() as u32,
            h: (h as f32 * self.cell).round() as u32,
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.occupied.iter().flatten().filter(|o| **o).count()
    }
}

fn lum(p: [u8; 4]) -> i32 {
    (299 * i32::from(p[0]) + 587 * i32::from(p[1]) + 114 * i32::from(p[2])) / 1000
}

fn tinted(p: [u8; 4]) -> bool {
    let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
    (b - r.max(g) >= 15 && b >= 18) || (r - g.max(b) >= 20 && r >= 25)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn at(img: &Image, x: f32, y: f32) -> [u8; 4] {
    if x < 0.0 || y < 0.0 {
        return [0; 4];
    }
    img.px(x as u32, y as u32)
}

/// Desplazamiento (px) que mejor alinea las líneas de la rejilla en un eje: las líneas son más claras
/// que el centro de las casillas.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn phase(img: &Image, left: f32, top: f32, cell: f32, along_x: bool) -> f32 {
    let (lines, span) = if along_x { (COLS, ROWS) } else { (ROWS, COLS) };
    let reach = (cell * 0.3) as i32;
    let mut best = (f32::MIN, 0.0);
    for d in -reach..=reach {
        let d = d as f32;
        let (mut score, mut n) = (0i64, 0i64);
        for k in 1..lines {
            let mut t = 0.0;
            while t < span as f32 * cell {
                let (x, y, mx, my) = if along_x {
                    let x = left + d + k as f32 * cell;
                    (x, top + t, x + cell / 2.0, top + t)
                } else {
                    let y = top + d + k as f32 * cell;
                    (left + t, y, left + t, y + cell / 2.0)
                };
                score += i64::from(lum(at(img, x, y)) - lum(at(img, mx, my)));
                n += 1;
                t += 3.0;
            }
        }
        let s = if n > 0 { score as f32 / n as f32 } else { f32::MIN };
        if s > best.0 {
            best = (s, d);
        }
    }
    best.1
}

/// Rejilla a partir de la caja del título «FAVOURS» (OCR), en píxeles de `img`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn grid(img: &Image, title: Rect) -> Grid {
    let cell = title.h as f32 * CELL_1440 / TITLE_H_1440;
    let cx = title.x as f32 + title.w as f32 / 2.0;
    let left0 = cx - 6.0 * cell;
    let top0 = title.bottom() as f32 + 2.0 * cell;
    let left = left0 + phase(img, left0, top0, cell, true);
    let top = top0 + phase(img, left0, top0, cell, false);
    let mut occupied = [[false; COLS]; ROWS];
    for (r, row) in occupied.iter_mut().enumerate() {
        for (c, slot) in row.iter_mut().enumerate() {
            *slot = cell_occupied(img, left + c as f32 * cell, top + r as f32 * cell, cell);
        }
    }
    Grid {
        left,
        top,
        cell,
        occupied,
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn cell_occupied(img: &Image, x0: f32, y0: f32, cell: f32) -> bool {
    if x0 + cell > img.w as f32 || y0 + cell > img.h as f32 {
        return false;
    }
    // Fondo de color: una franja junto al borde interior.
    let band = (cell * 0.06).max(2.0);
    let (mut tint, mut total) = (0u32, 0u32);
    let mut k = cell * 0.1;
    while k < cell * 0.9 {
        let mut off = band;
        while off < band * 3.0 {
            for (x, y) in [
                (x0 + off, y0 + k),
                (x0 + cell - off, y0 + k),
                (x0 + k, y0 + off),
                (x0 + k, y0 + cell - off),
            ] {
                total += 1;
                tint += u32::from(tinted(at(img, x, y)));
            }
            off += 2.0;
        }
        k += 2.0;
    }
    // Dibujo: píxeles claros en el interior.
    let (mut bright, mut n) = (0u32, 0u32);
    let mut y = y0 + cell * 0.15;
    while y < y0 + cell * 0.85 {
        let mut x = x0 + cell * 0.15;
        while x < x0 + cell * 0.85 {
            n += 1;
            bright += u32::from(lum(at(img, x, y)) > 40);
            x += 3.0;
        }
        y += 3.0;
    }
    let tint_ratio = f64::from(tint) / f64::from(total.max(1));
    let bright_ratio = f64::from(bright) / f64::from(n.max(1));
    tint_ratio >= 0.25 || bright_ratio >= 0.15
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn load(name: &str) -> Image {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        let (w, h) = (info.width, info.height);
        let rgba = match info.color_type {
            png::ColorType::Rgb => buf[..(w * h * 3) as usize]
                .chunks(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            _ => buf[..(w * h * 4) as usize].to_vec(),
        };
        Image::new(w, h, rgba)
    }

    /// Reducción por promedio de cajas (como vería el juego a menos resolución).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn scale(img: &Image, s: f32) -> Image {
        let (w, h) = ((img.w as f32 * s) as u32, (img.h as f32 * s) as u32);
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (sx0, sy0) = ((x as f32 / s) as u32, (y as f32 / s) as u32);
                let (sx1, sy1) = ((((x + 1) as f32) / s) as u32, (((y + 1) as f32) / s) as u32);
                let mut acc = [0u32; 3];
                let mut n = 0;
                for yy in sy0..sy1.max(sy0 + 1) {
                    for xx in sx0..sx1.max(sx0 + 1) {
                        let p = img.px(xx, yy);
                        for i in 0..3 {
                            acc[i] += u32::from(p[i]);
                        }
                        n += 1;
                    }
                }
                let i = ((y * w + x) * 4) as usize;
                for c in 0..3 {
                    out[i + c] = (acc[c] / n) as u8;
                }
                out[i + 3] = 255;
            }
        }
        Image::new(w, h, out)
    }

    /// Lo que se ve en la captura real a 1440p: columnas 0–1 enteras; 2–3 en las filas 0–3; la casilla (2, 4).
    fn expected() -> [[bool; COLS]; ROWS] {
        let mut e = [[false; COLS]; ROWS];
        for (r, row) in e.iter_mut().enumerate() {
            row[0] = true;
            row[1] = true;
            if r < 4 {
                row[2] = true;
                row[3] = true;
            }
        }
        e[4][2] = true;
        e
    }

    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn occupied_cells_at_every_resolution() {
        let base = load("ritual_1440p.png");
        let title = Rect {
            x: 408,
            y: 22,
            w: 131,
            h: 24,
        };
        let g = grid(&base, title);
        assert_eq!(g.occupied, expected(), "1440p");
        assert_eq!(g.count(), 29);
        for s in [0.5_f32, 0.75] {
            let img = scale(&base, s);
            let t = Rect {
                x: (title.x as f32 * s).round() as i32,
                y: (title.y as f32 * s).round() as i32,
                w: (title.w as f32 * s).round() as u32,
                h: (title.h as f32 * s).round() as u32,
            };
            assert_eq!(grid(&img, t).occupied, expected(), "escala {s}");
        }
    }
}
