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
        sparkline: vec![0.0, 2.5, -1.0],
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

#[test]
fn all_prices_series_and_volume_roundtrip() {
    let (_d, c) = open();
    let now = Timestamp::now();
    let mut a = line("a", "Alpha", 1.0);
    a.sparkline = vec![f64::NAN, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let mut b = line("b", "Beta", 2.0);
    b.sparkline = Vec::new();
    b.volume = None;
    c.upsert_prices("L", &[a, b], SourceId::PoeNinja, now, 1800)
        .unwrap();
    c.upsert_prices("Other", &[line("z", "Zed", 1.0)], SourceId::PoeNinja, now, 1800)
        .unwrap();
    let mut all = c.all_prices("L", now).unwrap();
    all.sort_by(|x, y| x.item_id.cmp(&y.item_id));
    assert_eq!(all.len(), 2);
    assert_eq!(
        all[0].sparkline,
        vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        "≤7, finitos, los últimos"
    );
    assert_eq!(all[0].volume, Some(10.0));
    assert_eq!(all[1].sparkline, Vec::<f64>::new());
    assert_eq!(all[1].volume, None);
}

#[test]
fn daily_series_oldest_first() {
    let (_d, c) = open();
    let day = 86_400;
    let base = Timestamp(1_800_000_000);
    for i in 0..9 {
        let at = Timestamp(base.0 + i * day);
        #[allow(clippy::cast_precision_loss)]
        let v = 1.0 + i as f64;
        c.upsert_prices("L", &[line("a", "Alpha", v)], SourceId::Poe2Scout, at, 1800)
            .unwrap();
    }
    assert_eq!(
        c.daily_series("L", "a", 7).unwrap(),
        vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]
    );
    assert_eq!(c.daily_series("L", "missing", 7).unwrap(), Vec::<f64>::new());
}

#[test]
fn v0_database_is_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE price (league TEXT NOT NULL, item_id TEXT NOT NULL, name TEXT NOT NULL, category TEXT NOT NULL,
                value_divine REAL NOT NULL, exalted_per_divine REAL NOT NULL, chaos_per_divine REAL NOT NULL,
                trend_7d REAL, volume REAL, icon_url TEXT, source TEXT NOT NULL, fetched_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL, PRIMARY KEY (league, item_id));
             INSERT INTO price VALUES ('L','a','Alpha','Currency',1,400,25,NULL,5,NULL,'poe.ninja',1,2);",
        )
        .unwrap();
    }
    let c = Cache::open(&path).unwrap().cache;
    let all = c.all_prices("L", Timestamp::now()).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].sparkline, Vec::<f64>::new());
    c.upsert_prices(
        "L",
        &[line("a", "Alpha", 1.0)],
        SourceId::PoeNinja,
        Timestamp::now(),
        1800,
    )
    .unwrap();
    assert_eq!(
        c.all_prices("L", Timestamp::now()).unwrap()[0].sparkline,
        vec![0.0, 2.5, -1.0]
    );
    drop(c);
    // Reabrir no vuelve a migrar ni falla.
    assert!(Cache::open(&path).is_ok());
}

#[test]
fn price_check_history_is_local_per_base_and_pruned() {
    use ec_prices::cache::CheckRecord;
    let (_d, c) = open();
    let rec = |base: &str, at: i64, v: f64| CheckRecord {
        league: "L".into(),
        base: base.into(),
        rarity: "Rare".into(),
        mode: "Quick".into(),
        value_ex: Some(v),
        min_ex: Some(v / 2.0),
        max_ex: Some(v * 2.0),
        reliability: Some("Media".into()),
        total: 12,
        at: Timestamp(at),
    };
    let now = 1_800_000_000;
    c.record_check(&rec("Gold Ring", now - 100 * 86_400, 1.0))
        .unwrap();
    c.record_check(&rec("Gold Ring", now - 3600, 4.0)).unwrap();
    c.record_check(&rec("Ruby Ring", now - 60, 9.0)).unwrap();
    c.record_check(&rec("Gold Ring", now, 5.0)).unwrap();
    let h = c.check_history("L", "Gold Ring", 10).unwrap();
    let values: Vec<Option<f64>> = h.iter().map(|r| r.value_ex).collect();
    assert_eq!(
        values,
        vec![Some(5.0), Some(4.0)],
        "más reciente primero; lo de hace 100 días se borra"
    );
    assert_eq!(c.check_history("Other", "Gold Ring", 10).unwrap(), vec![]);
}

#[test]
fn uniques_snapshots_and_appraisals() {
    use ec_prices::cache::{AppraisalRec, SnapshotRec, StashItemRec};
    use ec_prices::scout::UniquePrice;
    let (_d, c) = open();
    let now = Timestamp(1_800_000_000);
    let u = |n: &str, v: f64| UniquePrice {
        name: n.into(),
        base: "Utility Belt".into(),
        value_ex: v,
        sparkline: vec![0.0, 5.0],
        icon_url: None,
    };
    c.upsert_uniques("L", &[u("Mageblood", 200_000.0)], now).unwrap();
    assert_eq!(
        c.unique_price("L", "Mageblood", "Utility Belt")
            .unwrap()
            .unwrap()
            .0,
        200_000.0
    );
    c.upsert_uniques("L", &[u("Other", 5.0)], now).unwrap();
    assert_eq!(
        c.unique_price("L", "Mageblood", "Utility Belt").unwrap(),
        None,
        "se sustituye la lista"
    );
    assert_eq!(c.upsert_uniques("L", &[], now).unwrap(), 0);
    assert!(
        c.unique_price("L", "Other", "Utility Belt").unwrap().is_some(),
        "lista vacía no borra"
    );

    let item = |id: &str, v: Option<f64>| StashItemRec {
        listing_id: id.into(),
        tab: "~price 1 div".into(),
        x: 0,
        y: 0,
        w: 1,
        h: 1,
        name: "A".into(),
        base: "B".into(),
        rarity: "Rare".into(),
        stack: None,
        icon_url: None,
        asked_amount: Some(1.0),
        asked_currency: Some("divine".into()),
        value_ex: v,
        source: "asked".into(),
        item_json: Some(format!("{{\"name\":\"{id}\"}}")),
    };
    let mut s = SnapshotRec {
        id: 0,
        league: "L".into(),
        account: "Me#1".into(),
        at: now,
        total_ex: 10.0,
        appraised_pct: 0.0,
        tabs_json: "[]".into(),
    };
    let id = c
        .save_snapshot(&s, &[item("a", None), item("b", Some(3.0))])
        .unwrap();
    s.id = id;
    s.appraised_pct = 50.0;
    c.update_snapshot(&s, &[item("a", Some(7.0))]).unwrap();
    let snaps = c.snapshots("L", "Me#1", 10).unwrap();
    assert_eq!(snaps.len(), 1);
    assert!((snaps[0].appraised_pct - 50.0).abs() < 1e-9);
    let items = c.snapshot_items(id).unwrap();
    assert_eq!(
        items.iter().find(|i| i.listing_id == "a").unwrap().value_ex,
        Some(7.0)
    );
    // El objeto completo se guarda (para verlo con sus mods al volver a abrir)…
    assert_eq!(items[0].item_json.as_deref().map(|j| j.contains("name")), Some(true));
    // …pero solo en el snapshot más reciente.
    let next = SnapshotRec {
        at: Timestamp(now.0 + 60),
        ..s.clone()
    };
    let id2 = c.save_snapshot(&next, &[item("c", None)]).unwrap();
    assert!(c.snapshot_items(id).unwrap().iter().all(|i| i.item_json.is_none()));
    assert!(c.snapshot_items(id2).unwrap()[0].item_json.is_some());
    // Snapshots de hace más de 90 días se borran al guardar uno nuevo.
    let later = SnapshotRec {
        at: Timestamp(now.0 + 91 * 86_400),
        ..s.clone()
    };
    c.save_snapshot(&later, &[]).unwrap();
    assert_eq!(c.snapshots("L", "Me#1", 10).unwrap().len(), 1);
    assert_eq!(c.snapshot_items(id).unwrap(), vec![]);

    let a = AppraisalRec {
        value_ex: Some(4.0),
        min_ex: Some(3.0),
        max_ex: Some(5.0),
        reliability: Some("Media".into()),
        total: 9,
        at: now,
    };
    c.put_appraisal("L", "a", &a).unwrap();
    assert_eq!(c.appraisal("L", "a").unwrap(), Some(a));
    assert_eq!(c.appraisal("L", "zz").unwrap(), None);
}

#[test]
fn local_stash_items() {
    use ec_prices::cache::LocalItemRec;
    let (_d, c) = open();
    let rec = LocalItemRec {
        id: 0,
        name: "Doom Shell".into(),
        base: "Vaal Cuirass".into(),
        frame: 2,
        w: 2,
        h: 3,
        icon_url: None,
        value_ex: 40.0,
        at: Timestamp(1),
    };
    let id = c.add_local_item("L", &rec).unwrap();
    assert_eq!(c.local_items("L").unwrap().len(), 1);
    assert_eq!(c.local_items("Other").unwrap().len(), 0);
    c.remove_local_item(id).unwrap();
    assert_eq!(c.local_items("L").unwrap().len(), 0);
}

#[test]
fn base_icons_are_kept_and_updated() {
    let (_d, c) = open();
    let n = c
        .save_base_icons(
            &[
                ("Sapphire Ring".into(), "https://web.poecdn.com/a.png".into()),
                ("Felt Cap".into(), "https://web.poecdn.com/b.png".into()),
            ],
            Timestamp(100),
        )
        .unwrap();
    assert_eq!(n, 2);
    c.save_base_icons(
        &[("Felt Cap".into(), "https://web.poecdn.com/c.png".into())],
        Timestamp(200),
    )
    .unwrap();
    let m = c.base_icons().unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m["Felt Cap"], "https://web.poecdn.com/c.png");
}
