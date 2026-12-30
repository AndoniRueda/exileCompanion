//! Tipografía del panel del price check (spec 003 FR-007c).
//!
//! El juego usa `Fontin SmallCaps`. Su licencia no permite incluirla en el programa, así que **no se
//! distribuye**: si el usuario la tiene (instalada en Windows o en `%APPDATA%\exileCompanion\fonts\`), se
//! usa; si no, las versalitas se imitan con la fuente por defecto (minúsculas → mayúsculas más pequeñas).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, FontFamily, FontId, text::LayoutJob};

static FONTIN: AtomicBool = AtomicBool::new(false);

/// Familia de las versalitas del juego.
pub fn family() -> FontFamily {
    FontFamily::Name("poe".into())
}

fn candidates(user_dir: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(user_dir) {
        v.extend(rd.flatten().map(|e| e.path()));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        v.push(PathBuf::from(local).join("Microsoft/Windows/Fonts/Fontin-SmallCaps.otf"));
    }
    if let Some(win) = std::env::var_os("WINDIR") {
        v.push(PathBuf::from(&win).join("Fonts/Fontin-SmallCaps.otf"));
        v.push(PathBuf::from(win).join("Fonts/Fontin_SmallCaps.otf"));
    }
    v
}

/// Registra la familia `poe`: `Fontin SmallCaps` si está disponible; si no, la proporcional por defecto.
pub fn install(ctx: &egui::Context, user_dir: &Path) {
    let mut defs = egui::FontDefinitions::default();
    let fallback = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let found = candidates(user_dir).into_iter().find(|p| {
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        name.contains("fontin")
            && name.contains("smallcaps")
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("otf") || e.eq_ignore_ascii_case("ttf"))
    });
    let mut list = Vec::new();
    if let Some(path) = found
        && let Ok(bytes) = std::fs::read(&path)
    {
        defs.font_data
            .insert("fontin".into(), egui::FontData::from_owned(bytes).into());
        list.push("fontin".to_owned());
        FONTIN.store(true, Ordering::Relaxed);
        tracing::info!("tipografía del juego (Fontin SmallCaps) encontrada");
    }
    list.extend(fallback);
    defs.families.insert(family(), list);
    ctx.set_fonts(defs);
}

/// Texto en versalitas como en el juego. Con Fontin las da la fuente; sin ella, las minúsculas se
/// escriben como mayúsculas al 78 % del tamaño.
pub fn small_caps(job: &mut LayoutJob, text: &str, size: f32, color: Color32) {
    let fmt = |size: f32| egui::TextFormat {
        font_id: FontId::new(size, family()),
        color,
        ..Default::default()
    };
    if FONTIN.load(Ordering::Relaxed) {
        crate::game_tooltip::append_no_ligatures(job, text, &fmt(size));
        return;
    }
    let mut run = String::new();
    let mut run_small = false;
    for ch in text.chars() {
        let small = ch.is_lowercase();
        if small != run_small && !run.is_empty() {
            job.append(&run, 0.0, fmt(if run_small { size * 0.78 } else { size }));
            run.clear();
        }
        run_small = small;
        if small {
            run.extend(ch.to_uppercase());
        } else {
            run.push(ch);
        }
    }
    if !run.is_empty() {
        job.append(&run, 0.0, fmt(if run_small { size * 0.78 } else { size }));
    }
}
