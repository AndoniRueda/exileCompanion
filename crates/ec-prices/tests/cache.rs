//! T040 / T051: caché local de precios.

use std::time::Instant;

use ec_core::events::SourceId;
use ec_core::time::Timestamp;
use ec_prices::cache::Cache;
use ec_prices::model::PriceLine;

fn line(id: &str, name: &str, v: f64) -> PriceLine {
    PriceLine {
        item_id: id.into(),
        name: name.into(),
        category: "Currency".into(),
        value_divine: v,
        exalted_per_divine: 400.0,
        chaos_per_divine: 25.0,
        trend_7d: Some(1.5),
        volume: Some(10.0),
        icon_url: None,
    }
}

fn open() -> (tempfile::TempDir, Cache) {
    let dir = tempfile::tempdir().unwrap();
    let opened = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
    assert!(!opened.recreated);
    (dir, opened.cache)
}

// 2026-12-27T23:59:00Z y 2026-12-28T00:01:00Z
const BEFORE_MIDNIGHT: Timestamp = Timestamp(1_798_415_940);
const AFTER_MIDNIGHT: Timestamp = Timestamp(1_798_416_060);

#[test]
fn upsert_lookup_and_leagues_do_not_mix() {
    let (_d, c) = open();
    c.upsert_prices(
        "Liga A",
        &[line("divine", "Divine Orb", 1.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        1800,
    )
    .unwrap();
    c.upsert_prices(
        "Liga B",
        &[
            line("divine", "Divine Orb", 1.0),
            line("chaos", "Chaos Orb", 0.04),
        ],
        SourceId::Poe2Scout,
        BEFORE_MIDNIGHT,
        1800,
    )
    .unwrap();
    let p = c
        .lookup("Liga A", "divine orb", BEFORE_MIDNIGHT)
        .unwrap()
        .unwrap();
    assert_eq!(p.source, SourceId::PoeNinja);
    assert!((p.value_exalted() - 400.0).abs() < 1e-9);
    assert!(
        c.lookup("Liga A", "Chaos Orb", BEFORE_MIDNIGHT)
            .unwrap()
            .is_none()
    );
    assert_eq!(c.search("Liga B", "orb", 10, BEFORE_MIDNIGHT).unwrap().len(), 2);
    assert_eq!(
        c.search("Liga B", "cha", 10, BEFORE_MIDNIGHT).unwrap()[0].name,
        "Chaos Orb"
    );
}

#[test]
fn stale_flag_and_age() {
    let (_d, c) = open();
    c.upsert_prices(
        "L",
        &[line("divine", "Divine Orb", 1.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        1800,
    )
    .unwrap();
    let fresh = c
        .lookup("L", "Divine Orb", BEFORE_MIDNIGHT.plus_secs(60))
        .unwrap()
        .unwrap();
    assert!(!fresh.stale);
    assert_eq!(fresh.age_secs(BEFORE_MIDNIGHT.plus_secs(60)), 60);
    let old = c
        .lookup("L", "Divine Orb", BEFORE_MIDNIGHT.plus_secs(1801))
        .unwrap()
        .unwrap();
    assert!(old.stale);
    // reloj desajustado hacia atrás: antigüedad 0, nunca negativa
    assert_eq!(old.age_secs(BEFORE_MIDNIGHT.plus_secs(-500)), 0);
    assert_eq!(c.next_expiry("L").unwrap(), Some(BEFORE_MIDNIGHT.plus_secs(1800)));
}

#[test]
fn daily_summary_incremental_mean_and_utc_days() {
    let (_d, c) = open();
    c.upsert_prices(
        "L",
        &[line("x", "X", 1.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT.plus_secs(-3600),
        60,
    )
    .unwrap();
    c.upsert_prices(
        "L",
        &[line("x", "X", 3.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        60,
    )
    .unwrap();
    c.upsert_prices(
        "L",
        &[line("x", "X", 10.0)],
        SourceId::Poe2Scout,
        AFTER_MIDNIGHT,
        60,
    )
    .unwrap();
    let rows = c.daily_rows("L").unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].1, "2026-12-27");
    assert!((rows[0].2 - 2.0).abs() < 1e-9);
    assert_eq!(rows[0].3, 2);
    assert_eq!(rows[1].1, "2026-12-28");
    assert_eq!(rows[1].3, 1);
}

#[test]
fn corrupt_db_is_recreated_and_config_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cache.sqlite");
    let cfg = dir.path().join("config.toml");
    std::fs::write(
        &db,
        b"esto no es una base de datos sqlite, solo basura de prueba......",
    )
    .unwrap();
    std::fs::write(&cfg, "league = \"Standard\"\n").unwrap();
    let opened = Cache::open(&db).unwrap();
    assert!(opened.recreated);
    opened
        .cache
        .upsert_prices(
            "L",
            &[line("x", "X", 1.0)],
            SourceId::PoeNinja,
            BEFORE_MIDNIGHT,
            60,
        )
        .unwrap();
    assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "league = \"Standard\"\n");
    assert!(
        std::fs::read_dir(dir.path()).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("corrupt"))
    );
}

#[test]
fn archive_and_delete_league() {
    let (d, c) = open();
    c.upsert_prices(
        "Liga Vieja",
        &[line("x", "X", 1.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        60,
    )
    .unwrap();
    c.upsert_prices(
        "Liga Nueva",
        &[line("x", "X", 1.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        60,
    )
    .unwrap();
    assert_eq!(
        c.ended_leagues_with_history(&["Liga Nueva".into()]).unwrap(),
        vec!["Liga Vieja".to_owned()]
    );
    let path = c.archive_league("Liga Vieja").unwrap();
    assert!(path.starts_with(d.path()) && path.exists());
    assert_eq!(c.daily_rows("Liga Vieja").unwrap().len(), 0);
    assert_eq!(c.daily_rows("Liga Nueva").unwrap().len(), 1);
    c.delete_league_history("Liga Nueva").unwrap();
    assert!(c.lookup("Liga Nueva", "X", BEFORE_MIDNIGHT).unwrap().is_none());
}

#[test]
fn lookup_under_100ms_on_10k_rows() {
    let (_d, c) = open();
    let lines: Vec<_> = (0..10_000)
        .map(|i| line(&format!("item-{i}"), &format!("Item {i}"), 0.01))
        .collect();
    c.upsert_prices("L", &lines, SourceId::PoeNinja, BEFORE_MIDNIGHT, 1800)
        .unwrap();
    let t = Instant::now();
    let p = c.lookup("L", "Item 9876", BEFORE_MIDNIGHT).unwrap();
    let s = c.search("L", "Item 98", 20, BEFORE_MIDNIGHT).unwrap();
    assert!(p.is_some() && !s.is_empty());
    assert!(t.elapsed().as_millis() < 100, "{:?}", t.elapsed());
}

/// T051 / SC-009: una liga completa (120 días × 650 items) ocupa < 50 MB.
#[test]
fn full_league_history_under_50mb() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cache.sqlite");
    let c = Cache::open(&db).unwrap().cache;
    let lines: Vec<_> = (0..650)
        .map(|i| line(&format!("item-{i}"), &format!("Item {i}"), 0.5))
        .collect();
    for day in 0..120 {
        c.upsert_prices(
            "L",
            &lines,
            SourceId::PoeNinja,
            BEFORE_MIDNIGHT.plus_secs(day * 86_400),
            1800,
        )
        .unwrap();
    }
    assert_eq!(c.daily_rows("L").unwrap().len(), 650 * 120);
    drop(c);
    let size: u64 = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert!(size < 50 * 1024 * 1024, "{} MB", size / 1024 / 1024);
    eprintln!("historial de 120 días: {} KB", size / 1024);
}

/// Revisión T055: los items que dejan de venir en una categoría se borran (evita bucles de refresco y
/// duplicados entre fuentes) y `lookup` devuelve siempre la fila más reciente.
#[test]
fn rows_missing_from_feed_are_removed() {
    let (_d, c) = open();
    c.upsert_prices(
        "L",
        &[
            line("divine", "Divine Orb", 1.0),
            line("retirado", "Retirado", 0.1),
        ],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        60,
    )
    .unwrap();
    // Siguiente refresco: "retirado" ya no viene; "Divine Orb" llega con otro id (como desde poe2scout).
    c.upsert_prices(
        "L",
        &[line("divine-orb", "Divine Orb", 1.0)],
        SourceId::Poe2Scout,
        AFTER_MIDNIGHT,
        60,
    )
    .unwrap();
    assert!(c.lookup("L", "Retirado", AFTER_MIDNIGHT).unwrap().is_none());
    assert_eq!(c.search("L", "Divine", 10, AFTER_MIDNIGHT).unwrap().len(), 1);
    assert_eq!(
        c.lookup("L", "Divine Orb", AFTER_MIDNIGHT)
            .unwrap()
            .unwrap()
            .source,
        SourceId::Poe2Scout
    );
    assert_eq!(c.next_expiry("L").unwrap(), Some(AFTER_MIDNIGHT.plus_secs(60)));
}

/// Revisión T055: las ligas que ya no publica ninguna fuente salen de la lista, para que el aviso de fin de liga funcione.
#[test]
fn leagues_no_longer_listed_are_removed() {
    use ec_prices::model::{League, LeagueKind};
    let (_d, c) = open();
    let l = |name: &str, cur| League {
        name: name.into(),
        hardcore: false,
        kind: LeagueKind::Challenge,
        is_current: cur,
        source: SourceId::PoeNinja,
        fetched_at: BEFORE_MIDNIGHT,
    };
    c.upsert_leagues(&[l("Vieja", true), l("Standard", false)])
        .unwrap();
    c.upsert_prices(
        "Vieja",
        &[line("x", "X", 1.0)],
        SourceId::PoeNinja,
        BEFORE_MIDNIGHT,
        60,
    )
    .unwrap();
    c.upsert_leagues(&[l("Nueva", true), l("Standard", false)])
        .unwrap();
    let names: Vec<String> = c.leagues().unwrap().into_iter().map(|x| x.name).collect();
    assert!(!names.contains(&"Vieja".to_owned()));
    assert_eq!(
        c.ended_leagues_with_history(&names).unwrap(),
        vec!["Vieja".to_owned()]
    );
    // una respuesta vacía (sin conexión) no borra nada
    c.upsert_leagues(&[]).unwrap();
    assert_eq!(c.leagues().unwrap().len(), 2);
}
