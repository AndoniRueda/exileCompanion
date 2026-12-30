//! Texturas de los iconos oficiales: solo las de las fichas que se están mostrando (spec 002 FR-013, research R5).

use std::collections::HashMap;

use ec_icons::{IconEvent, IconService};
use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions};

/// Una textura sin dibujar durante este tiempo se libera (seguirá en disco).
const EVICT_AFTER: f64 = 30.0;
/// Cada cuánto se buscan texturas sin uso (aprovechando un frame; sin temporizador propio).
const SWEEP_EVERY: f64 = 10.0;
/// Mientras una ficha siga visible, su petición se renueva para no caer como «vieja» en la cola.
const RENEW_REQUEST: f64 = 0.5;
/// Tras un fallo que admite reintento, cuándo volver a intentarlo si el icono sigue visible.
const RETRY_AFTER: f64 = 60.0;

enum Entry {
    Pending { last_request: f64 },
    Ready { tex: TextureHandle, last_used: f64 },
    Failed { retry_at: Option<f64> },
}

pub struct IconTextures {
    service: Option<IconService>,
    map: HashMap<String, Entry>,
    last_sweep: f64,
    opts: TextureOptions,
}

/// Lineal con mipmaps: los iconos reducidos no tiemblan ni pierden detalle (spec 009).
pub const MIPMAPPED: TextureOptions = TextureOptions {
    mipmap_mode: Some(egui::TextureFilter::Linear),
    ..TextureOptions::LINEAR
};

impl IconTextures {
    pub fn new(service: Option<IconService>) -> Self {
        Self {
            service,
            map: HashMap::new(),
            last_sweep: 0.0,
            opts: TextureOptions::LINEAR,
        }
    }

    /// Como `new`, con mipmaps (iconos que se dibujan a varios tamaños).
    pub fn mipmapped(service: Option<IconService>) -> Self {
        Self {
            opts: MIPMAPPED,
            ..Self::new(service)
        }
    }

    /// Convierte en texturas los iconos que han llegado y libera las que llevan tiempo sin usarse.
    pub fn poll(&mut self, ctx: &egui::Context, now: f64) {
        let Some(svc) = &self.service else { return };
        for ev in svc.drain() {
            match ev {
                IconEvent::Ready(img) => {
                    let color = ColorImage::from_rgba_premultiplied(img.image.size, &img.image.pixels);
                    let tex = ctx.load_texture(img.url.clone(), color, self.opts);
                    self.map.insert(img.url, Entry::Ready { tex, last_used: now });
                }
                IconEvent::Failed { url, retry_allowed } => {
                    let retry_at = retry_allowed.then_some(now + RETRY_AFTER);
                    self.map.insert(url, Entry::Failed { retry_at });
                }
            }
        }
        if now - self.last_sweep >= SWEEP_EVERY {
            self.last_sweep = now;
            self.map.retain(
                |_, e| !matches!(e, Entry::Ready { last_used, .. } if now - *last_used > EVICT_AFTER),
            );
        }
    }

    /// Textura del icono si ya está lista; si no, la pide (solo se llama para fichas visibles).
    pub fn get(&mut self, url: Option<&str>, now: f64) -> Option<TextureId> {
        let url = url?;
        let svc = self.service.as_ref()?;
        match self.map.get_mut(url) {
            Some(Entry::Ready { tex, last_used }) => {
                *last_used = now;
                return Some(tex.id());
            }
            Some(Entry::Pending { last_request }) => {
                if now - *last_request >= RENEW_REQUEST {
                    *last_request = now;
                    svc.request(url);
                }
            }
            Some(Entry::Failed { retry_at: Some(at) }) if now >= *at => {
                svc.request(url);
                self.map
                    .insert(url.to_owned(), Entry::Pending { last_request: now });
            }
            Some(Entry::Failed { .. }) => {}
            None => {
                let entry = if svc.request(url) {
                    Entry::Pending { last_request: now }
                } else {
                    Entry::Failed { retry_at: None }
                };
                self.map.insert(url.to_owned(), entry);
            }
        }
        None
    }

    /// Libera todas las texturas (al ocultar la ventana principal).
    pub fn clear(&mut self) {
        self.map
            .retain(|_, e| matches!(e, Entry::Failed { retry_at: None }));
    }

    pub fn shutdown(&self) {
        if let Some(s) = &self.service {
            s.shutdown();
        }
    }
}
