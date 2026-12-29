//! Integración con Windows. Todo el código `unsafe`/Win32 del proyecto vive aquí (plan.md).
//! Solo APIs públicas del sistema y nada de lectura de memoria del juego (constitución, principio I).
//! El único envío de teclas del proyecto es la combinación de copia del price check (`input::send_chord`).

#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod foreground;
#[cfg(windows)]
pub mod game_window;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
pub mod memory;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod single_instance;
pub mod window_style;
