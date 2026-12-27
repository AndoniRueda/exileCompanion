//! Tipos y servicios comunes de exileCompanion: rutas, tiempo, logging, eventos y configuración.

pub mod config;
pub mod events;
pub mod hotkeys;
pub mod logging;
pub mod paths;
pub mod time;

/// Aviso obligatorio (constitución, principio I; FR-015).
pub const DISCLAIMER: &str = "No afiliado ni respaldado por Grinding Gear Games";
/// Versión corta del aviso para el overlay (FR-015).
pub const DISCLAIMER_SHORT: &str = "No afiliado a GGG";
