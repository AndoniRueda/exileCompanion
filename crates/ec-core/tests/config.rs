use ec_core::config::{Config, REFRESH_DEFAULT, RefCurrency};

#[test]
fn missing_file_gives_defaults_without_warnings() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, warn) = Config::load(&tmp.path().join("config.toml"));
    assert_eq!(cfg, Config::default());
    assert_eq!(warn, [] as [std::string::String; 0]);
    assert_eq!(
        cfg.hotkeys.get("overlay.toggle").map(String::as_str),
        Some("Alt+Shift+O")
    );
}

#[test]
fn invalid_fields_fall_back_with_warnings() {
    let (cfg, warn) = Config::parse(
        r#"
        league = 42
        reference_currency = "mirror"
        refresh_minutes = 5
        autostart = "sí"
        [overlay.panels.status]
        x = 1.5
        y = 0.1
        "#,
    );
    assert_eq!(cfg.league, None);
    assert_eq!(cfg.reference_currency, RefCurrency::Exalted);
    assert_eq!(cfg.refresh_minutes, REFRESH_DEFAULT);
    assert!(!cfg.autostart);
    assert_eq!(
        cfg.overlay.panels["status"],
        Config::default().overlay.panels["status"]
    );
    assert_eq!(warn.len(), 5, "{warn:?}");
}

#[test]
fn refresh_bounds() {
    for (v, ok) in [(9, false), (10, true), (240, true), (241, false), (-1, false)] {
        let (cfg, warn) = Config::parse(&format!("refresh_minutes = {v}"));
        assert_eq!(warn.is_empty(), ok, "valor {v}");
        if ok {
            assert_eq!(i64::from(cfg.refresh_minutes), v);
        }
    }
}

#[test]
fn not_toml_is_tolerated() {
    let (cfg, warn) = Config::parse("esto no es [toml");
    assert_eq!(cfg, Config::default());
    assert_eq!(warn.len(), 1);
}

#[test]
fn roundtrip_save_load() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sub").join("config.toml");
    let mut cfg = Config {
        league: Some("Standard".into()),
        reference_currency: RefCurrency::Divine,
        refresh_minutes: 60,
        autostart: true,
        ..Config::default()
    };
    cfg.hotkeys.insert("window.show".into(), String::new());
    cfg.save(&path).unwrap();
    let (loaded, warn) = Config::load(&path);
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(loaded, cfg);
    assert!(!path.with_extension("toml.tmp").exists());
}

#[test]
fn price_check_copy_chord() {
    use ec_core::config::CopyChord;
    let (c, w) = Config::parse("");
    assert_eq!(c.price_check.copy_chord, CopyChord::Advanced);
    assert_eq!(c.hotkeys.get("pricecheck.run").map(String::as_str), Some("Alt+D"));
    assert_eq!(w, [] as [String; 0]);
    let (c, w) = Config::parse("[price_check]\ncopy_chord = \"ctrl + c\"\n");
    assert_eq!(c.price_check.copy_chord, CopyChord::Plain);
    assert_eq!(w, [] as [String; 0]);
    let (c, w) = Config::parse("[price_check]\ncopy_chord = \"Ctrl+V\"\n");
    assert_eq!(c.price_check.copy_chord, CopyChord::Advanced);
    assert_eq!(w.len(), 1);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    c.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("copy_chord = \"Ctrl+Alt+C\""), "{text}");
    assert_eq!(CopyChord::Plain.chord().to_string(), "Ctrl+C");
}

#[test]
fn account_is_validated() {
    use ec_core::config::{Config, valid_account};
    assert!(valid_account("Me#1234"));
    for bad in ["Me", "Me#12", "Me #1234", "#1234", "Me#12a4"] {
        assert!(!valid_account(bad), "{bad}");
    }
    let (c, w) = Config::parse("account = \"Exile#0042\"\n");
    assert_eq!(c.account.as_deref(), Some("Exile#0042"));
    assert_eq!(w.len(), 0);
    let (c, w) = Config::parse("account = \"bad\"\n");
    assert_eq!(c.account, None);
    assert_eq!(w.len(), 1);
    assert_eq!(Config::default().hotkeys["stash.toggle"], "Alt+Shift+S");
}

#[test]
fn build_section_round_trips() {
    use ec_core::config::Config;
    let (c, w) = Config::parse(concat!(
        "[build]
pob2_dir = 'C:/PoB2'
last_build = \"code\"
guide = 3
",
        "guide_source = \"code\"
[build.guide_stage]
\"Act 1|Act 2\" = 4
[build.main_skill]
MiBuild = \"Cyclone\"
[build.combat.MiBuild]
conditionMoving = 1
multiplierRage = 44.0
"
    ));
    assert_eq!(c.build.main_skill.get("MiBuild").map(String::as_str), Some("Cyclone"));
    assert_eq!(c.build.combat["MiBuild"].get("conditionMoving"), Some(&1.0));
    assert_eq!(c.build.combat["MiBuild"].get("multiplierRage"), Some(&44.0));
    assert_eq!(c.build.pob2_dir.as_deref(), Some("C:/PoB2"));
    assert_eq!(c.build.last_build.as_deref(), Some("code"));
    assert_eq!(c.build.guide, None);
    assert_eq!(c.build.guide_source.as_deref(), Some("code"));
    assert_eq!(c.build.guide_stage.get("Act 1|Act 2"), Some(&4));
    assert_eq!(w.len(), 1);
    assert_eq!(
        c.hotkeys.get("build.toggle").map(String::as_str),
        Some("Alt+Shift+B")
    );
    let text = toml::to_string_pretty(&c).unwrap();
    let (back, w2) = Config::parse(&text);
    assert!(w2.is_empty(), "{w2:?}");
    assert_eq!(back.build, c.build);
}

#[test]
fn budget_round_trips() {
    use ec_core::config::Config;
    let (c, w) = Config::parse(
        "[build]
compare_in_price_check = false
[build.budget]
amount = 2.5
currency = \"divine\"
[build.budget_slot.\"Weapon 1\"]
amount = 40
currency = \"exalted\"
[build.budget_slot.Ring]
amount = 1
currency = \"mirror\"
",
    );
    assert_eq!(w.len(), 1, "{w:?}");
    assert!((c.build.budget.amount - 2.5).abs() < 1e-9);
    assert_eq!(c.build.budget.currency, "divine");
    assert_eq!(c.build.budget_slot["Weapon 1"].currency, "exalted");
    assert!(!c.build.compare_in_price_check);
    let (d, _) = Config::parse("");
    assert!(d.build.compare_in_price_check, "activado por defecto");
    let (back, w2) = Config::parse(&toml::to_string_pretty(&c).unwrap());
    assert!(w2.is_empty(), "{w2:?}");
    assert_eq!(back.build, c.build);
}
