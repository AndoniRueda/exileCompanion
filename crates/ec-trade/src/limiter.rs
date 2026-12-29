//! Limitador según las cabeceras del trade (research R5).
//!
//! `X-Rate-Limit-Ip: 5:10:60,15:60:300` = reglas `máx:ventana:penalización`;
//! `X-Rate-Limit-Ip-State: 1:10:0,…` = `usadas:ventana:penalización activa`. Cada regla lleva su propia
//! cuenta (lo que el servidor dice de la ventana de 6 h no cuenta en la de 10 s). Se deja margen en cada
//! regla (una petición, o el 10 % en las grandes: una penalización cuesta minutos) y se respeta
//! `Retry-After`.

use std::collections::VecDeque;

use crate::http::Response;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    max: u32,
    window: u64,
    /// Instantes (s) de las peticiones que cuentan en esta ventana.
    sent: VecDeque<u64>,
}

impl Rule {
    fn new(max: u32, window: u64) -> Self {
        Self {
            max,
            window,
            sent: VecDeque::new(),
        }
    }

    fn expire(&mut self, now: u64) {
        while self
            .sent
            .front()
            .is_some_and(|t| now.saturating_sub(*t) >= self.window)
        {
            self.sent.pop_front();
        }
    }

    /// Segundos hasta poder enviar otra (0 = ya), con una de margen.
    fn wait(&mut self, now: u64) -> u64 {
        self.expire(now);
        let margin = (self.max / 10).max(1);
        let allowed = self.max.saturating_sub(margin).max(1) as usize;
        if self.sent.len() < allowed {
            return 0;
        }
        let oldest = self.sent[self.sent.len() - allowed];
        (oldest + self.window).saturating_sub(now).max(1)
    }
}

/// Separación mínima entre dos peticiones (s). El trade tiene un freno que no anuncia en las cabeceras:
/// varias peticiones a menos de un segundo dan un 429 de 10 minutos sin reglas ni estado.
pub const MIN_GAP: u64 = 2;

#[derive(Debug, Clone, Default)]
pub struct Limiter {
    rules: Vec<Rule>,
    /// Hasta cuándo no se puede enviar nada (429, penalización activa).
    blocked_until: u64,
    /// Instante (s) de la última petición enviada.
    last_sent: Option<u64>,
}

fn parse_triplets(s: &str) -> Vec<(u64, u64, u64)> {
    s.split(',')
        .filter_map(|t| {
            let mut it = t.trim().split(':').map(|x| x.trim().parse::<u64>().ok());
            Some((it.next()??, it.next()??, it.next()??))
        })
        .collect()
}

impl Limiter {
    #[must_use]
    pub fn new() -> Self {
        // Reglas por defecto antes de conocer las cabeceras (las más estrictas vistas para búsquedas).
        Self {
            rules: vec![Rule::new(5, 10), Rule::new(15, 60)],
            blocked_until: 0,
            last_sent: None,
        }
    }

    /// ¿Se puede enviar una petición ahora? `Err(segundos)` si hay que esperar.
    pub fn check(&mut self, now: u64) -> Result<(), u64> {
        if now < self.blocked_until {
            return Err(self.blocked_until - now);
        }
        let gap = self.last_sent.map_or(0, |t| (t + MIN_GAP).saturating_sub(now));
        let wait = self
            .rules
            .iter_mut()
            .map(|r| r.wait(now))
            .max()
            .unwrap_or(0)
            .max(gap);
        if wait > 0 { Err(wait) } else { Ok(()) }
    }

    /// Anota una petición enviada.
    pub fn record(&mut self, now: u64) {
        self.last_sent = Some(now);
        // El reloj va en segundos enteros: se anota en el segundo siguiente para que la petición nunca
        // «caduque» aquí antes que en el servidor (una enviada a x.95 cuenta hasta x+1+ventana).
        for r in &mut self.rules {
            r.sent.push_back(now + 1);
        }
    }

    /// Actualiza reglas y estado con la respuesta. Devuelve el bloqueo (s) si la fuente impone uno.
    pub fn update(&mut self, resp: &Response, now: u64) -> Option<u64> {
        if let Some(r) = resp.header("x-rate-limit-ip") {
            let new: Vec<(u32, u64)> = parse_triplets(r)
                .into_iter()
                .filter_map(|(max, window, _)| Some((u32::try_from(max).ok()?, window)))
                .filter(|(m, w)| *m > 0 && *w > 0)
                .collect();
            if !new.is_empty() {
                // Conserva lo contado en las reglas que siguen existiendo (misma ventana).
                let old = std::mem::take(&mut self.rules);
                self.rules = new
                    .into_iter()
                    .map(|(max, window)| {
                        // La misma ventana conserva su cuenta; una ventana nueva hereda las peticiones
                        // reales de la regla más larga conocida (la que tiene más historia).
                        let sent = old
                            .iter()
                            .find(|o| o.window == window)
                            .or_else(|| old.iter().max_by_key(|o| o.window))
                            .map_or_else(VecDeque::new, |o| o.sent.clone());
                        let mut r = Rule { max, window, sent };
                        r.expire(now);
                        r
                    })
                    .collect();
            }
        }
        let mut block = 0;
        if let Some(st) = resp.header("x-rate-limit-ip-state") {
            for (used, window, penalty) in parse_triplets(st) {
                block = block.max(penalty);
                // Alinea solo la regla de esa ventana con lo que cuenta el servidor (otras apps en la misma IP).
                if let Some(r) = self.rules.iter_mut().find(|r| r.window == window) {
                    r.expire(now);
                    let local = r.sent.len() as u64;
                    for _ in local..used.min(u64::from(r.max)) {
                        r.sent.push_back(now + 1);
                    }
                }
            }
        }
        if resp.status == 429 {
            let ra = resp
                .header("retry-after")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(60);
            block = block.max(ra);
        }
        if block > 0 {
            // Qué regla ha saltado (para corregir el margen si vuelve a pasar).
            log_limit(resp, block);
            self.blocked_until = self.blocked_until.max(now + block);
            Some(block)
        } else {
            None
        }
    }

    /// Bloqueo pendiente (para guardarlo y que reiniciar la app no lo salte).
    #[must_use]
    pub fn blocked_until(&self) -> u64 {
        self.blocked_until
    }

    pub fn restore_block(&mut self, until: u64) {
        self.blocked_until = self.blocked_until.max(until);
    }
}

/// Deja constancia de las cabeceras de límite cuando el trade impone una espera (sin datos personales).
fn log_limit(resp: &Response, block: u64) {
    let h = |k: &str| resp.header(k).unwrap_or("-").to_owned();
    tracing::warn!(
        status = resp.status,
        espera = block,
        politica = %h("x-rate-limit-policy"),
        reglas = %h("x-rate-limit-ip"),
        estado = %h("x-rate-limit-ip-state"),
        retry_after = %h("retry-after"),
        "trade: límite de peticiones alcanzado"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(status: u16, rules: &str, state: &str, retry: Option<&str>) -> Response {
        let mut headers = vec![
            ("x-rate-limit-ip".to_owned(), rules.to_owned()),
            ("x-rate-limit-ip-state".to_owned(), state.to_owned()),
        ];
        if let Some(r) = retry {
            headers.push(("retry-after".to_owned(), r.to_owned()));
        }
        Response {
            status,
            headers,
            body: String::new(),
        }
    }

    const SEARCH: &str = "5:10:60,15:60:300,30:300:1800,600:21600:3600";

    #[test]
    fn keeps_one_request_of_margin() {
        let mut l = Limiter::new();
        let r = resp(200, SEARCH, "1:10:0,1:60:0,1:300:0,1:21600:0", None);
        let mut now = 1000;
        for _ in 0..4 {
            assert_eq!(l.check(now), Ok(()));
            l.record(now);
            l.update(&r, now);
            l.last_sent = None; // aquí se prueban las reglas, no la separación mínima
            now += 1;
        }
        // 4 en 10 s: la 5.ª (el máximo) se reserva como margen.
        assert!(
            matches!(l.check(now), Err(w) if w > 0 && w <= 10),
            "{:?}",
            l.check(now)
        );
        assert_eq!(
            l.check(1000 + 10),
            Err(1),
            "a los 10 s justos aún no: se anotó en el segundo siguiente"
        );
        assert_eq!(l.check(1000 + 11), Ok(()), "pasada la ventana se puede otra vez");
    }

    #[test]
    fn server_state_counts_other_apps_on_the_same_ip() {
        let mut l = Limiter::new();
        l.record(500);
        l.update(&resp(200, SEARCH, "4:10:0,4:60:0,4:300:0,4:21600:0", None), 500);
        assert!(l.check(501).is_err());
    }

    #[test]
    fn penalty_and_retry_after_block() {
        let mut l = Limiter::new();
        assert_eq!(
            l.update(
                &resp(429, SEARCH, "6:10:60,6:60:0,6:300:0,6:21600:0", Some("60")),
                100
            ),
            Some(60)
        );
        assert_eq!(l.check(130), Err(30));
        assert_eq!(l.blocked_until(), 160);
        let mut restored = Limiter::new();
        restored.restore_block(160);
        assert_eq!(restored.check(150), Err(10));
        assert_eq!(restored.check(160), Ok(()));
    }

    #[test]
    fn long_windows_do_not_block_short_ones() {
        // Estado real: 10 búsquedas en 6 h desde esta IP. No debe impedir la siguiente en 10 s.
        let mut l = Limiter::new();
        l.record(1000);
        l.update(&resp(200, SEARCH, "1:10:0,1:60:0,1:300:0,10:21600:0", None), 1000);
        assert_eq!(l.check(1003), Ok(()));
        l.record(1003);
        l.update(&resp(200, SEARCH, "2:10:0,2:60:0,2:300:0,11:21600:0", None), 1003);
        assert_eq!(l.check(1006), Ok(()));
        l.record(1006);
        l.update(&resp(200, SEARCH, "3:10:0,3:60:0,3:300:0,12:21600:0", None), 1006);
        assert_eq!(l.check(1009), Ok(()));
        l.record(1009);
        l.update(&resp(200, SEARCH, "4:10:0,4:60:0,4:300:0,13:21600:0", None), 1009);
        // 4 en 10 s: la siguiente espera solo hasta que salga la primera de la ventana corta.
        assert_eq!(l.check(1009), Err(2));
        assert_eq!(l.check(1011), Ok(()));
    }

    #[test]
    fn defaults_before_headers_are_strict() {
        let mut l = Limiter::new();
        for t in 0..4 {
            assert_eq!(l.check(t), Ok(()));
            l.record(t);
            l.last_sent = None;
        }
        assert!(l.check(4).is_err());
    }

    #[test]
    fn requests_are_spaced() {
        let mut l = Limiter::new();
        assert_eq!(l.check(100), Ok(()));
        l.record(100);
        assert_eq!(l.check(100), Err(MIN_GAP));
        assert_eq!(l.check(101), Err(1));
        assert_eq!(l.check(100 + MIN_GAP), Ok(()));
    }

    #[test]
    fn big_rules_keep_ten_percent() {
        let mut r = Rule::new(30, 300);
        for t in 0..27 {
            assert_eq!(r.wait(1000 + t), 0, "petición {t}");
            r.sent.push_back(1000 + t + 1);
        }
        assert!(r.wait(1030) > 0, "con 30 por ventana se dejan 3 de margen");
        let mut small = Rule::new(5, 10);
        for t in 0..4 {
            assert_eq!(small.wait(2000 + t), 0);
            small.sent.push_back(2000 + t + 1);
        }
        assert!(small.wait(2004) > 0);
    }
}
