//! Logging a fichero con rotación diaria (research.md R11).
//!
//! Regla: nunca registrar datos personales (POESESSID, nombres de cuenta, textos de items de terceros).

use std::path::Path;

pub use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};

/// Inicializa el logging en `logs_dir` (7 ficheros diarios, nivel `info`, o `debug` si `verbose`).
/// Devuelve el guard que debe vivir hasta el final de `main` para vaciar el buffer.
pub fn init(logs_dir: &Path, verbose: bool) -> Result<WorkerGuard, String> {
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("exile-companion")
        .filename_suffix("log")
        .max_log_files(7)
        .build(logs_dir)
        .map_err(|e| e.to_string())?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let level = if verbose {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(level)
        .with_target(true)
        .try_init()
        .map_err(|e| e.to_string())?;
    Ok(guard)
}
