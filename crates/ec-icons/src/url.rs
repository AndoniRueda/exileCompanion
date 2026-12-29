//! Lista blanca de URLs de iconos y nombre del fichero en disco (data-model.md, reglas de URL).

/// Formato de imagen según la extensión de la URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ext {
    Png,
    Webp,
}

impl Ext {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Ext::Png => "png",
            Ext::Webp => "webp",
        }
    }
}

/// Únicos hosts permitidos: imágenes de poe.ninja y CDN oficial de GGG (constitución II).
const HOSTS: [&str; 2] = ["assets.poe.ninja", "web.poecdn.com"];

/// Extensión de una URL permitida; `None` si no pasa la lista blanca.
#[must_use]
pub fn ext_of(url: &str) -> Option<Ext> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    if !HOSTS.contains(&host) {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("png") {
        Some(Ext::Png)
    } else if ext.eq_ignore_ascii_case("webp") {
        Some(Ext::Webp)
    } else {
        None
    }
}

#[must_use]
pub fn is_allowed(url: &str) -> bool {
    ext_of(url).is_some()
}

/// FNV-1a de 64 bits: estable entre versiones de Rust (a diferencia de `DefaultHasher`).
#[must_use]
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// `"<hex16>.png|webp"`, o `None` si la URL no está permitida.
#[must_use]
pub fn file_name(url: &str) -> Option<String> {
    ext_of(url).map(|e| format!("{:016x}.{}", fnv1a64(url.as_bytes()), e.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_list() {
        assert!(is_allowed(
            "https://assets.poe.ninja/poe2/items/stackablecurrency/x.webp"
        ));
        assert!(is_allowed("https://web.poecdn.com//gen/image/abc/def/Jewel.png"));
        assert!(is_allowed("https://web.poecdn.com/gen/x.PNG?v=1"));
        assert!(!is_allowed("http://web.poecdn.com/x.png"), "solo https");
        assert!(!is_allowed("https://evil.com/x.png"));
        assert!(!is_allowed("https://web.poecdn.com.evil.com/x.png"));
        assert!(!is_allowed("https://assets.poe.ninja/x.svg"));
        assert!(!is_allowed("https://assets.poe.ninja"));
        assert!(!is_allowed(""));
    }

    #[test]
    fn stable_file_names() {
        let u = "https://assets.poe.ninja/poe2/items/stackablecurrency/currencyupgradetorare.webp";
        let n = file_name(u).unwrap();
        assert_eq!(n.len(), 16 + 5);
        assert_eq!(&n[16..], ".webp");
        assert_eq!(n, file_name(u).unwrap());
        assert_ne!(n, file_name(&u.replace("rare", "magic")).unwrap());
        // Vector de prueba conocido de FNV-1a 64.
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(file_name("https://x.com/a.png"), None);
    }
}
