//! Visión para las mecánicas (spec 005, contracts/vision.md): localizar la ventana de recompensas en una
//! captura del juego, separar las recompensas, reconocer iconos y analizar el texto del OCR.
//!
//! Sin E/S ni código unsafe: la captura y el OCR los hace `ec-win`; aquí todo se prueba con capturas
//! reales recortadas.

// Geometría de píxeles: conversiones entre coordenadas enteras y reales, siempre dentro de los límites
// de la imagen (se comprueban o se recortan antes de leer). Nombres cortos (x, y, w, h) como en el resto
// del código de imágenes.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names
)]

pub mod icons;
pub mod ritual;
pub mod text;

/// Imagen RGBA (8 bits por canal), fila a fila.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    #[must_use]
    pub fn new(w: u32, h: u32, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(rgba.len(), (w * h * 4) as usize);
        Self { w, h, rgba }
    }

    /// Píxel `(x, y)` como `[r, g, b, a]` (fuera de la imagen: negro transparente).
    #[must_use]
    pub fn px(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.w || y >= self.h {
            return [0; 4];
        }
        let i = ((y * self.w + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }

    /// Recorte (se ajusta a los bordes de la imagen).
    #[must_use]
    pub fn crop(&self, r: Rect) -> Self {
        let x0 = r.x.max(0) as u32;
        let y0 = r.y.max(0) as u32;
        let x1 = ((r.x + r.w as i32).max(0) as u32).min(self.w);
        let y1 = ((r.y + r.h as i32).max(0) as u32).min(self.h);
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y1 {
            let i = ((y * self.w + x0) * 4) as usize;
            out.extend_from_slice(&self.rgba[i..i + (w * 4) as usize]);
        }
        Self { w, h, rgba: out }
    }
}

/// Rectángulo en píxeles de la captura.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    #[must_use]
    pub fn right(&self) -> i32 {
        self.x + self.w as i32
    }

    #[must_use]
    pub fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }

    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

/// Una línea del OCR con su caja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrLine {
    pub text: String,
    pub rect: Rect,
}

/// Tipo de ventana de recompensas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelKind {
    Ritual,
    Runeshape,
    /// Vendedor de Expedition (nombre en minúsculas).
    Vendor(String),
}

/// Ventana encontrada: tipo y caja de su título (o de su primera línea).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panel {
    pub kind: PanelKind,
    pub title: Rect,
}
