//! Integración con Windows. Todo el código `unsafe`/Win32 del proyecto vive aquí (plan.md).
//! Solo APIs públicas del sistema: ni lectura de memoria del juego ni envío de input (constitución, principio I).

#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod foreground;
#[cfg(windows)]
pub mod game_window;
#[cfg(windows)]
pub mod single_instance;
