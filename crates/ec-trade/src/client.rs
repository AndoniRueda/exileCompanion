//! Búsqueda + lectura de anuncios (research R4), con un limitador por política (R5).
//!
//! De cada anuncio se usan precio, moneda, fecha, el objeto y el nombre de cuenta del vendedor **solo para
//! mostrarlo** en el panel (como en el trade). Nunca se guardan ni se registran en el log; el personaje y el
//! mensaje de compra ni se leen.

use serde_json::Value;

use crate::http::Http;
use crate::limiter::Limiter;
use crate::query::Query;
use crate::{SITE, TradeError, url_segment};

/// Anuncios que se leen por búsqueda (una petición de lectura).
pub const FETCH_COUNT: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    pub amount: f64,
    /// ID de la moneda del trade (`exalted`, `divine`, `chaos`, `aug`…).
    pub currency: String,
    /// Precio convertido a Exalted (`None` sin tasa conocida).
    pub value_ex: Option<f64>,
    /// Fecha ISO del anuncio.
    pub indexed: Option<String>,
    pub ilvl: Option<u32>,
    pub quality: Option<i32>,
    /// Cuenta del vendedor, solo para mostrarla.
    pub account: Option<String>,
    /// Mensaje de compra que da el trade (para copiarlo; nunca se envía al juego).
    pub whisper: Option<String>,
    pub item: ListedItem,
}

/// Tipo de línea de un objeto anunciado, para colorearla como en el juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Property,
    Requirement,
    Implicit,
    Rune,
    Enchant,
    Explicit,
    Crafted,
    Fractured,
    Desecrated,
    Flag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedLine {
    pub text: String,
    pub kind: LineKind,
    /// `P5` / `S2` si el trade lo indica.
    pub tier: Option<String>,
}

/// Objeto anunciado, para verlo completo como en el juego.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListedItem {
    pub name: String,
    pub base: String,
    /// 0 normal, 1 mágico, 2 raro, 3 único (`frameType` del trade).
    pub frame: u8,
    pub ilvl: Option<u32>,
    pub icon: Option<String>,
    pub sections: Vec<Vec<ListedLine>>,
    /// Base sin afijos (`baseType`): «Sapphire Ring» aunque el mágico se llame «Hale Sapphire Ring».
    pub base_type: String,
}

/// Iconos que traen los anuncios, por base: sirven para cualquier objeto no único de esa base (el arte
/// depende solo de la base) y para las gemas. Los únicos tienen arte propio y no entran.
#[must_use]
pub fn base_icons(items: &[&ListedItem]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = items
        .iter()
        .filter(|i| matches!(i.frame, 0..=2 | 4) && !i.base_type.is_empty())
        .filter_map(|i| Some((i.base_type.clone(), i.icon.clone()?)))
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

fn prop_text(p: &Value) -> Option<String> {
    let name = ec_items::strip_markup(p["name"].as_str()?);
    let values: Vec<&str> = p["values"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v[0].as_str())
        .collect();
    Some(if values.is_empty() {
        name
    } else if p["displayMode"].as_u64() == Some(3) {
        // `{0}` en el nombre se sustituye por los valores.
        let mut t = name;
        for (i, v) in values.iter().enumerate() {
            t = t.replace(&format!("{{{i}}}"), v);
        }
        t
    } else {
        format!("{name}: {}", values.join(", "))
    })
}

fn mod_lines(item: &Value, key: &str, kind: LineKind) -> Vec<ListedLine> {
    item[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let (text, tier) = match m {
                Value::String(s) => (s.clone(), None),
                _ => (
                    m["description"].as_str()?.to_owned(),
                    m["mods"][0]["tier"].as_str().map(str::to_owned),
                ),
            };
            Some(ListedLine {
                text: ec_items::strip_markup(&text),
                kind,
                tier,
            })
        })
        .collect()
}

/// Rareza como `frameType` clásico (0 normal, 1 mágico, 2 raro, 3 único, 4 gema, 5 currency). Manda el
/// campo `rarity`: los objetos *Runeforged* llegan con `frameType` 13 aunque sean raros.
#[must_use]
pub fn frame_of(item: &Value) -> u8 {
    match item["rarity"].as_str() {
        Some("Normal") => 0,
        Some("Magic") => 1,
        Some("Rare") => 2,
        Some("Unique") => 3,
        _ => item["frameType"]
            .as_u64()
            .and_then(|f| u8::try_from(f).ok())
            .unwrap_or(0),
    }
}

/// Objeto de un anuncio (JSON `item` del trade), para dibujarlo.
#[must_use]
pub fn listed_item(item: &Value) -> ListedItem {
    let mut sections = Vec::new();
    let props: Vec<ListedLine> = item["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(prop_text)
        .map(|text| ListedLine {
            text,
            kind: LineKind::Property,
            tier: None,
        })
        .collect();
    if !props.is_empty() {
        sections.push(props);
    }
    let reqs: Vec<String> = item["requirements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(prop_text)
        .collect();
    if !reqs.is_empty() {
        sections.push(vec![ListedLine {
            text: format!("Requires {}", reqs.join(", ")),
            kind: LineKind::Requirement,
            tier: None,
        }]);
    }
    for (key, kind) in [
        ("enchantMods", LineKind::Enchant),
        ("runeMods", LineKind::Rune),
        ("implicitMods", LineKind::Implicit),
    ] {
        let lines = mod_lines(item, key, kind);
        if !lines.is_empty() {
            sections.push(lines);
        }
    }
    let mut explicit = mod_lines(item, "fracturedMods", LineKind::Fractured);
    explicit.extend(mod_lines(item, "explicitMods", LineKind::Explicit));
    explicit.extend(mod_lines(item, "desecratedMods", LineKind::Desecrated));
    explicit.extend(mod_lines(item, "craftedMods", LineKind::Crafted));
    if !explicit.is_empty() {
        sections.push(explicit);
    }
    let mut flags = Vec::new();
    if item["corrupted"].as_bool() == Some(true) {
        flags.push(ListedLine {
            text: "Corrupted".into(),
            kind: LineKind::Flag,
            tier: None,
        });
    }
    if !flags.is_empty() {
        sections.push(flags);
    }
    ListedItem {
        name: item["name"].as_str().unwrap_or_default().to_owned(),
        base: item["typeLine"].as_str().unwrap_or_default().to_owned(),
        frame: frame_of(item),
        ilvl: item["ilvl"].as_u64().and_then(|n| u32::try_from(n).ok()),
        icon: item["icon"].as_str().map(str::to_owned),
        sections,
        base_type: item["baseType"]
            .as_str()
            .or_else(|| item["typeLine"].as_str())
            .unwrap_or_default()
            .to_owned(),
    }
}

fn quality(item: &Value) -> Option<i32> {
    item["properties"].as_array()?.iter().find_map(|p| {
        if !p["name"].as_str()?.contains("Quality") {
            return None;
        }
        let v = p["values"][0][0].as_str()?;
        v.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok()
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub id: String,
    pub total: u32,
    pub listings: Vec<Listing>,
    pub link: String,
}

pub struct Client<H: Http> {
    http: H,
    search: Limiter,
    fetch: Limiter,
    /// Sesión del usuario (`POESESSID`), solo para leer sus anuncios: sin ella el trade ya no deja buscar
    /// por cuenta. El price check y las demás búsquedas siguen siendo anónimas.
    session: Option<String>,
}

/// Lee los anuncios de la respuesta de lectura. `rate(moneda)` = Exalted por unidad.
pub fn parse_fetch(body: &str, rate: &dyn Fn(&str) -> Option<f64>) -> Result<Vec<Listing>, TradeError> {
    let v: Value = serde_json::from_str(body).map_err(|e| TradeError::Format(e.to_string()))?;
    let results = v["result"]
        .as_array()
        .ok_or_else(|| TradeError::Format("sin result".into()))?;
    Ok(results
        .iter()
        .filter_map(|r| {
            let price = &r["listing"]["price"];
            let amount = price["amount"].as_f64().filter(|a| *a > 0.0)?;
            let currency = price["currency"].as_str()?.to_owned();
            Some(Listing {
                value_ex: rate(&currency).map(|x| x * amount),
                amount,
                currency,
                indexed: r["listing"]["indexed"].as_str().map(str::to_owned),
                ilvl: r["item"]["ilvl"].as_u64().and_then(|n| u32::try_from(n).ok()),
                quality: quality(&r["item"]),
                account: r["listing"]["account"]["name"].as_str().map(str::to_owned),
                whisper: r["listing"]["whisper"].as_str().map(str::to_owned),
                item: listed_item(&r["item"]),
            })
        })
        .collect())
}

impl<H: Http> Client<H> {
    pub fn new(http: H) -> Self {
        Self {
            http,
            search: Limiter::new(),
            fetch: Limiter::new(),
            session: None,
        }
    }

    /// Sesión para leer tus anuncios (`None` = sin sesión).
    pub fn set_session(&mut self, s: Option<String>) {
        self.session = s;
    }

    #[must_use]
    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    /// Restaura bloqueos guardados (para que reiniciar la app no los salte).
    pub fn restore_blocks(&mut self, search_until: u64, fetch_until: u64) {
        self.search.restore_block(search_until);
        self.fetch.restore_block(fetch_until);
    }

    #[must_use]
    pub fn blocks(&self) -> (u64, u64) {
        (self.search.blocked_until(), self.fetch.blocked_until())
    }

    /// Datos del trade (stats y bases): de disco si son recientes; si no, se descargan **por el limitador
    /// de lecturas** (respeta `Retry-After` y el bloqueo guardado, como las búsquedas).
    pub fn trade_data(&mut self, dir: &std::path::Path, now: u64) -> Result<crate::TradeData, TradeError> {
        let http = &self.http;
        let lim = &mut self.fetch;
        crate::TradeData::load_with(dir, &mut |url| {
            lim.check(now).map_err(TradeError::Wait)?;
            lim.record(now);
            let r = http.get(url).map_err(|_| TradeError::Network)?;
            if let Some(block) = lim.update(&r, now)
                && r.status == 429
            {
                return Err(TradeError::Wait(block));
            }
            if r.status == 200 {
                Ok(r.body)
            } else {
                Err(crate::http_error(r.status, &r.body))
            }
        })
    }

    /// Segundos de espera si ahora no se puede buscar (sin enviar nada).
    pub fn wait_needed(&mut self, now: u64) -> Option<u64> {
        let s = self.search.check(now).err();
        let f = self.fetch.check(now).err();
        s.max(f)
    }

    /// Una búsqueda: `(id, total, ids)`. No envía nada si un límite lo impide.
    pub fn search_raw(
        &mut self,
        url: &str,
        body: &str,
        now: u64,
    ) -> Result<(String, u32, Vec<String>), TradeError> {
        self.search_inner(url, body, now, false)
    }

    /// `own`: búsqueda de tus anuncios, con tu sesión si la hay.
    pub(crate) fn search_inner(
        &mut self,
        url: &str,
        body: &str,
        now: u64,
        own: bool,
    ) -> Result<(String, u32, Vec<String>), TradeError> {
        if let Err(w) = self.search.check(now) {
            return Err(TradeError::Wait(w));
        }
        self.search.record(now);
        let session = if own { self.session.as_deref() } else { None };
        let resp = self
            .http
            .post_json_session(url, body, session)
            .map_err(|_| TradeError::Network)?;
        if let Some(block) = self.search.update(&resp, now)
            && resp.status == 429
        {
            return Err(TradeError::Wait(block));
        }
        if resp.status != 200 {
            return Err(crate::http_error(resp.status, &resp.body));
        }
        let v: Value = serde_json::from_str(&resp.body).map_err(|e| TradeError::Format(e.to_string()))?;
        let id = v["id"]
            .as_str()
            .ok_or_else(|| TradeError::Format("sin id".into()))?
            .to_owned();
        let total = v["total"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let ids = v["result"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        Ok((id, total, ids))
    }

    /// Una lectura de hasta `FETCH_COUNT` ids: el JSON tal cual. No envía nada si el límite lo impide.
    pub fn fetch_raw(&mut self, query_id: &str, ids: &[String], now: u64) -> Result<String, TradeError> {
        self.fetch_inner(query_id, ids, now, false)
    }

    /// Lectura de tus anuncios (el alijo), con tu sesión si la hay.
    pub fn fetch_own(&mut self, query_id: &str, ids: &[String], now: u64) -> Result<String, TradeError> {
        self.fetch_inner(query_id, ids, now, true)
    }

    fn fetch_inner(&mut self, query_id: &str, ids: &[String], now: u64, own: bool) -> Result<String, TradeError> {
        if let Err(w) = self.fetch.check(now) {
            return Err(TradeError::Wait(w));
        }
        self.fetch.record(now);
        let ids: Vec<String> = ids.iter().take(FETCH_COUNT).map(|s| url_segment(s)).collect();
        let url = format!(
            "{SITE}/api/trade2/fetch/{}?query={}&realm=poe2",
            ids.join(","),
            url_segment(query_id)
        );
        let session = if own { self.session.as_deref() } else { None };
        let resp = self
            .http
            .get_session(&url, session)
            .map_err(|_| TradeError::Network)?;
        if let Some(block) = self.fetch.update(&resp, now)
            && resp.status == 429
        {
            return Err(TradeError::Wait(block));
        }
        if resp.status != 200 {
            return Err(crate::http_error(resp.status, &resp.body));
        }
        Ok(resp.body)
    }

    /// Una búsqueda y una lectura de los `FETCH_COUNT` más baratos. No envía nada si un límite lo impide.
    pub fn search(
        &mut self,
        q: &Query,
        now: u64,
        rate: &dyn Fn(&str) -> Option<f64>,
    ) -> Result<SearchResult, TradeError> {
        self.search_body(&q.league, &q.to_json(), now, rate)
    }

    /// Como [`Client::search`], con el JSON de la búsqueda ya hecho (p. ej. las propuestas de mejora).
    pub fn search_body(
        &mut self,
        league: &str,
        body: &str,
        now: u64,
        rate: &dyn Fn(&str) -> Option<f64>,
    ) -> Result<SearchResult, TradeError> {
        if let Some(w) = self.wait_needed(now) {
            return Err(TradeError::Wait(w));
        }
        let started = std::time::Instant::now();
        let url = format!("{SITE}/api/trade2/search/poe2/{}", url_segment(league));
        let (id, total, ids) = self.search_raw(&url, body, now)?;
        let link = format!(
            "{SITE}/trade2/search/poe2/{}/{}",
            url_segment(league),
            url_segment(&id)
        );
        if ids.is_empty() {
            return Ok(SearchResult {
                id,
                total,
                listings: Vec::new(),
                link,
            });
        }
        // Reloj fresco para la lectura: la búsqueda puede haber tardado varios segundos.
        let now = now + started.elapsed().as_secs();
        let body = self.fetch_raw(&id, &ids, now)?;
        Ok(SearchResult {
            listings: parse_fetch(&body, rate)?,
            id,
            total,
            link,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{NetError, Response};
    use crate::query::{Mode, build_query};
    use std::sync::Mutex;

    const FETCH: &str = include_str!("../tests/fixtures/fetch_anon.json");

    struct Fake {
        calls: Mutex<Vec<String>>,
        search_status: u16,
    }

    impl Http for Fake {
        fn get(&self, url: &str) -> Result<Response, NetError> {
            self.calls.lock().unwrap().push(format!("GET {url}"));
            Ok(Response {
                status: 200,
                headers: vec![
                    ("x-rate-limit-ip".into(), "12:4:10,16:12:300".into()),
                    ("x-rate-limit-ip-state".into(), "1:4:0,1:12:0".into()),
                ],
                body: FETCH.into(),
            })
        }
        fn post_json(&self, url: &str, _body: &str) -> Result<Response, NetError> {
            self.calls.lock().unwrap().push(format!("POST {url}"));
            let mut headers = vec![
                ("x-rate-limit-ip".into(), "5:10:60,15:60:300".into()),
                ("x-rate-limit-ip-state".into(), "1:10:0,1:60:0".into()),
            ];
            if self.search_status == 429 {
                headers.push(("retry-after".into(), "60".into()));
            }
            Ok(Response {
                status: self.search_status,
                headers,
                body: r#"{"id":"Q1","complexity":4,"result":["a","b","c"],"total":6338}"#.into(),
            })
        }
    }

    /// Apunta qué peticiones llevan sesión.
    struct SessionSpy(Mutex<Vec<(String, bool)>>);

    impl Http for SessionSpy {
        fn get(&self, url: &str) -> Result<Response, NetError> {
            self.get_session(url, None)
        }
        fn post_json(&self, url: &str, body: &str) -> Result<Response, NetError> {
            self.post_json_session(url, body, None)
        }
        fn get_session(&self, url: &str, session: Option<&str>) -> Result<Response, NetError> {
            self.0.lock().unwrap().push((format!("GET {url}"), session.is_some()));
            Ok(Response {
                status: 200,
                headers: Vec::new(),
                body: FETCH.into(),
            })
        }
        fn post_json_session(&self, url: &str, _b: &str, session: Option<&str>) -> Result<Response, NetError> {
            self.0.lock().unwrap().push((format!("POST {url}"), session.is_some()));
            Ok(Response {
                status: 200,
                headers: Vec::new(),
                body: r#"{"id":"Q1","result":["a"],"total":1}"#.into(),
            })
        }
    }

    #[test]
    fn session_only_reads_your_own_listings() {
        let mut c = Client::new(SessionSpy(Mutex::new(Vec::new())));
        c.set_session(Some("abcdef0123456789".into()));
        // Price check: anónimo aunque haya sesión.
        c.search(&query(), 1_000, &|_| Some(1.0)).unwrap();
        // Tu alijo: con sesión.
        let ids = c
            .search_ids(&crate::AccountQuery::new("Standard", "Example#0000"), 2_000)
            .unwrap();
        c.fetch_own(&ids.query_id, &ids.ids, 3_000).unwrap();
        let calls = c.http.0.lock().unwrap().clone();
        assert_eq!(calls.len(), 4, "{calls:?}");
        assert!(!calls[0].1 && !calls[1].1, "el price check no lleva sesión: {calls:?}");
        assert!(calls[2].1 && calls[3].1, "el alijo sí: {calls:?}");
    }

    fn query() -> Query {
        let index = crate::data::StatIndex::from_json(
            r##"{"result":[{"id":"explicit","entries":[{"id":"explicit.x","text":"# to maximum Life","type":"explicit"}]}]}"##,
        )
        .unwrap();
        let t = std::fs::read_to_string(format!(
            "{}/../ec-items/tests/fixtures/rare_ring.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        build_query(
            &ec_items::parse(&t).unwrap(),
            &index,
            "Conquerors of Wraeclast",
            Mode::Quick,
        )
    }

    fn rate(c: &str) -> Option<f64> {
        match c {
            "exalted" => Some(1.0),
            "aug" => Some(0.05),
            "divine" => Some(350.0),
            _ => None,
        }
    }

    #[test]
    fn search_then_fetch_without_account_data() {
        let mut c = Client::new(Fake {
            calls: Mutex::default(),
            search_status: 200,
        });
        let r = c.search(&query(), 1000, &rate).unwrap();
        assert_eq!(r.total, 6338);
        assert_eq!(
            r.link,
            "https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast/Q1"
        );
        assert_eq!(r.listings.len(), 10);
        assert_eq!(r.listings[0].currency, "aug");
        assert!((r.listings[0].value_ex.unwrap() - 0.1).abs() < 1e-9);
        let calls = c.http.calls.lock().unwrap();
        assert!(calls[0].starts_with("POST https://www.pathofexile.com/api/trade2/search/poe2/"));
        assert!(
            calls[1]
                .starts_with("GET https://www.pathofexile.com/api/trade2/fetch/a,b,c?query=Q1&realm=poe2")
        );
        // Solo el mensaje de compra (para copiarlo bajo pulsación, spec 008) lleva el personaje.
        assert!(
            r.listings[0]
                .whisper
                .as_deref()
                .is_some_and(|w| w.starts_with('@'))
        );
        let dbg = format!("{:?}", r.listings.iter().map(|l| &l.item).collect::<Vec<_>>());
        assert!(!dbg.contains("Char0"), "el objeto no lleva el personaje");
        assert_eq!(r.listings[0].account.as_deref(), Some("Seller#1000"));
        let icons = base_icons(&r.listings.iter().map(|l| &l.item).collect::<Vec<_>>());
        assert!(
            icons
                .iter()
                .any(|(b, u)| b == "Sapphire Ring" && u.contains("poecdn")),
            "{icons:?}"
        );
        let item = &r.listings[0].item;
        assert_eq!(item.frame, 2);
        assert!(
            item.sections
                .iter()
                .flatten()
                .any(|l| l.kind == LineKind::Explicit && l.tier.is_some())
        );
        assert!(item.sections.iter().flatten().all(|l| !l.text.contains('[')));
    }

    #[test]
    fn rate_limit_blocks_without_sending() {
        let mut c = Client::new(Fake {
            calls: Mutex::default(),
            search_status: 429,
        });
        assert_eq!(c.search(&query(), 1000, &rate), Err(TradeError::Wait(60)));
        assert_eq!(c.search(&query(), 1010, &rate), Err(TradeError::Wait(50)));
        assert_eq!(c.http.calls.lock().unwrap().len(), 1, "la segunda no se envía");
        assert_eq!(c.blocks().0, 1060);
    }

    struct Blocked(Mutex<u32>);

    impl Http for Blocked {
        fn get(&self, _url: &str) -> Result<Response, NetError> {
            *self.0.lock().unwrap() += 1;
            Ok(Response {
                status: 429,
                headers: vec![("retry-after".into(), "120".into())],
                body: String::new(),
            })
        }
        fn post_json(&self, _url: &str, _body: &str) -> Result<Response, NetError> {
            unreachable!()
        }
    }

    #[test]
    fn trade_data_download_respects_retry_after() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = Client::new(Blocked(Mutex::new(0)));
        assert_eq!(c.trade_data(tmp.path(), 1000).err(), Some(TradeError::Wait(120)));
        assert_eq!(c.trade_data(tmp.path(), 1050).err(), Some(TradeError::Wait(70)));
        assert_eq!(
            *c.http.0.lock().unwrap(),
            1,
            "durante el bloqueo no se envía nada"
        );
        assert_eq!(c.blocks().1, 1120, "el bloqueo queda para guardarlo");
    }

    #[test]
    fn many_quick_searches_respect_the_margin() {
        let mut c = Client::new(Fake {
            calls: Mutex::default(),
            search_status: 200,
        });
        let mut ok = 0;
        let mut waited = 0;
        for i in 0..10 {
            match c.search(&query(), 1000 + i, &rate) {
                Ok(_) => ok += 1,
                Err(TradeError::Wait(_)) => waited += 1,
                Err(e) => panic!("{e:?}"),
            }
        }
        assert_eq!(ok, 4, "5 por 10 s menos 1 de margen");
        assert_eq!(waited, 6);
    }
}
