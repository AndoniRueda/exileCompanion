//! T043: contratos de precios con respuestas reales grabadas (sin red).

use ec_prices::model::{Category, SourceError};
use ec_prices::{ninja, scout};

const CURRENCY: &str = include_str!("fixtures/ninja/overview-Currency.json");
const BREACH: &str = include_str!("fixtures/ninja/overview-Breach.json");
const RITUAL: &str = include_str!("fixtures/ninja/overview-Ritual.json");
const SCOUT_BREACH: &str = include_str!("fixtures/scout/currencies-breach.json");

#[test]
fn ninja_currency_rates() {
    let lines = ninja::parse_overview(CURRENCY, Category::Currency).unwrap();
    let divine = lines.iter().find(|l| l.item_id == "divine").unwrap();
    assert!((divine.value_divine - 1.0).abs() < 1e-9);
    let exalted = lines.iter().find(|l| l.item_id == "exalted").unwrap();
    // 1 Exalted en Exalted = 1 (dentro del redondeo de la fuente)
    assert!(
        (exalted.value_divine * exalted.exalted_per_divine - 1.0).abs() < 0.01,
        "{exalted:?}"
    );
    assert!(exalted.chaos_per_divine > 0.0);
    assert_eq!(divine.name, "Divine Orb");
    assert_eq!(divine.category, "Currency");
}

#[test]
fn ninja_breach_and_ritual() {
    let breach = ninja::parse_overview(BREACH, Category::Breach).unwrap();
    let splinter = breach.iter().find(|l| l.name == "Breach Splinter").unwrap();
    assert!(splinter.value_divine > 0.0 && splinter.icon_url.is_some() && splinter.volume.is_some());
    assert!(breach.iter().all(|l| l.category == "Breach"));
    let ritual = ninja::parse_overview(RITUAL, Category::Ritual).unwrap();
    assert!(ritual.iter().any(|l| l.name.starts_with("Omen")));
    let snap: Vec<_> = breach
        .iter()
        .map(|l| (l.item_id.as_str(), l.name.as_str()))
        .collect();
    insta::assert_yaml_snapshot!(snap);
}

#[test]
fn ninja_schema_errors() {
    assert!(matches!(
        ninja::parse_overview("{\"lines\":[]}", Category::Currency),
        Err(SourceError::Schema(_))
    ));
    assert!(matches!(
        ninja::parse_overview(
            "{\"core\":{\"rates\":{\"exalted\":300}},\"lines\":[{\"id\":\"x\"}]}",
            Category::Currency
        ),
        Err(SourceError::Schema(_))
    ));
    assert!(matches!(
        ninja::parse_overview(
            "{\"core\":{\"rates\":{\"exalted\":0}},\"lines\":[]}",
            Category::Currency
        ),
        Err(SourceError::Schema(_))
    ));
}

#[test]
fn scout_breach_converted_to_divine() {
    let (lines, pages) = scout::parse_page(SCOUT_BREACH, Category::Breach, 400.0).unwrap();
    assert!(pages >= 1);
    assert_ne!(lines, [] as [ec_prices::model::PriceLine; 0]);
    let l = &lines[0];
    assert!((l.value_divine * 400.0 - l.value_divine * l.exalted_per_divine).abs() < 1e-9);
    assert_eq!(l.chaos_per_divine, 0.0);
    assert!(
        lines
            .iter()
            .all(|l| l.category == "Breach" && l.value_divine > 0.0)
    );
    assert!(matches!(
        scout::parse_page("{}", Category::Breach, 400.0),
        Err(SourceError::Schema(_))
    ));
    assert!(matches!(
        scout::parse_page(SCOUT_BREACH, Category::Breach, 0.0),
        Err(SourceError::Schema(_))
    ));
    let snap: Vec<_> = lines
        .iter()
        .map(|l| (l.item_id.as_str(), l.name.as_str()))
        .collect();
    insta::assert_yaml_snapshot!(snap);
}

#[test]
fn seven_day_series_from_both_sources() {
    let lines = ninja::parse_overview(CURRENCY, Category::Currency).unwrap();
    let alch = lines.iter().find(|l| l.item_id == "alch").unwrap();
    assert_eq!(
        alch.sparkline,
        vec![6.06, 27.31, 7.85, -2.3, -7.25, -2.23, -22.16]
    );
    assert_eq!(alch.sparkline.last().copied(), alch.trend_7d);
    let scout = scout::parse_page(SCOUT_BREACH, Category::Breach, 400.0)
        .unwrap()
        .0;
    let with_series = scout.iter().filter(|l| l.sparkline.len() > 1).count();
    assert!(with_series > 0);
    for l in &scout {
        assert!(l.sparkline.len() <= 7);
        if let Some(first) = l.sparkline.first() {
            assert!(first.abs() < 1e-9, "empieza en 0 %: {l:?}");
        }
    }
}

#[test]
fn scout_uniques_and_categories() {
    let (u, pages) = scout::parse_uniques(include_str!("fixtures/scout/uniques-accessory.json")).unwrap();
    assert_eq!(pages, 20);
    let mageblood = u.iter().find(|x| x.name == "Mageblood").unwrap();
    assert_eq!(mageblood.base, "Utility Belt");
    assert!(mageblood.value_ex > 10_000.0, "en Exalted");
    assert!(mageblood.sparkline.len() <= 7);
    let cats = scout::parse_unique_categories(include_str!("fixtures/scout/item-categories.json")).unwrap();
    assert!(cats.contains(&"armour".to_owned()) && cats.contains(&"accessory".to_owned()));
    assert!(scout::parse_uniques("{").is_err());
}
