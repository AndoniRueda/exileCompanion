//! Reconocimiento de texto con el OCR que trae Windows (spec 005, research R7). Local: la imagen no sale
//! del PC. Inglés si está instalado; si no, el idioma de Windows (alfabeto latino).

use ec_vision::{Image, OcrLine, Rect};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::core::HSTRING;

pub struct Ocr {
    engine: OcrEngine,
    /// Etiqueta del idioma usado (p. ej. `en-US`, `es-ES`).
    pub language: String,
}

impl Ocr {
    /// Motor de OCR: inglés si está; si no, el de los idiomas del perfil. `Err` si Windows no tiene ninguno.
    pub fn new() -> Result<Self, String> {
        init_winrt();
        for tag in ["en-US", "en-GB"] {
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag))
                && OcrEngine::IsLanguageSupported(&lang).unwrap_or(false)
                && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang)
            {
                return Ok(Self {
                    engine,
                    language: tag.to_owned(),
                });
            }
        }
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|_| "Windows no tiene ningún idioma con reconocimiento de texto".to_owned())?;
        let language = engine
            .RecognizerLanguage()
            .and_then(|l| l.LanguageTag())
            .map_or_else(|_| String::new(), |t| t.to_string_lossy());
        Ok(Self { engine, language })
    }

    /// Líneas de texto con su caja (en píxeles de `img`).
    pub fn lines(&self, img: &Image) -> Result<Vec<OcrLine>, String> {
        let max = OcrEngine::MaxImageDimension().unwrap_or(10_000);
        if img.w == 0 || img.h == 0 || img.w > max || img.h > max {
            return Err(format!("imagen fuera del rango del OCR: {}×{}", img.w, img.h));
        }
        // BGRA8 premultiplicado (alfa 255: da igual).
        let mut bgra = img.rgba.clone();
        for p in bgra.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let err = |e: windows::core::Error| e.message();
        let buf = CryptographicBuffer::CreateFromByteArray(&bgra).map_err(err)?;
        let w = i32::try_from(img.w).map_err(|e| e.to_string())?;
        let h = i32::try_from(img.h).map_err(|e| e.to_string())?;
        let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buf,
            BitmapPixelFormat::Bgra8,
            w,
            h,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(err)?;
        let result = self
            .engine
            .RecognizeAsync(&bmp)
            .map_err(err)?
            .join()
            .map_err(err)?;
        let mut out = Vec::new();
        for line in result.Lines().map_err(err)? {
            let text = line.Text().map_err(err)?.to_string_lossy();
            let mut rect: Option<(f32, f32, f32, f32)> = None;
            for word in line.Words().map_err(err)? {
                let r = word.BoundingRect().map_err(err)?;
                let (x0, y0, x1, y1) = (r.X, r.Y, r.X + r.Width, r.Y + r.Height);
                rect = Some(rect.map_or((x0, y0, x1, y1), |(a, b, c, d)| {
                    (a.min(x0), b.min(y0), c.max(x1), d.max(y1))
                }));
            }
            let Some((x0, y0, x1, y1)) = rect else { continue };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            out.push(OcrLine {
                text,
                rect: Rect {
                    x: x0 as i32,
                    y: y0 as i32,
                    w: (x1 - x0).max(0.0) as u32,
                    h: (y1 - y0).max(0.0) as u32,
                },
            });
        }
        Ok(out)
    }
}

/// `WinRT` en este hilo (multihilo). Repetirlo no hace daño.
fn init_winrt() {
    // SAFETY: inicializa el apartamento de WinRT del hilo actual; si ya estaba, devuelve un error que se ignora.
    let _ = unsafe {
        windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED)
    };
}
