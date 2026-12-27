//! T035: contratos de ligas con respuestas reales grabadas (sin red).

use ec_core::events::SourceId;
use ec_core::time::Timestamp;
use ec_prices::league::{parse_ninja_index, parse_scout_leagues, scout_divine_price, select_current_league};
use ec_prices::model::{LeagueKind, SourceError};

const NINJA: &str = include_str!("fixtures/ninja/index-state.json");
const SCOUT: &str = include_str!("fixtures/scout/leagues.json");
const T: Timestamp = Timestamp(1_798_416_000);
const CURRENT: &str = "Conquerors of Wraeclast";

#[test]
fn ninja_index_state() {
    let l = parse_ninja_index(NINJA, T).unwrap();
    let cur: Vec<_> = l.iter().filter(|x| x.is_current && !x.hardcore).collect();
    assert_eq!(cur.len(), 1);
    assert_eq!(cur[0].name, CURRENT);
    assert_eq!(cur[0].source, SourceId::PoeNinja);
    let std = l.iter().find(|x| x.name == "Standard").unwrap();
    assert_eq!(std.kind, LeagueKind::Permanent);
    assert!(!std.is_current);
    assert!(
        l.iter()
            .find(|x| x.name == "HC Conquerors of Wraeclast")
            .unwrap()
            .hardcore
    );
    let names: Vec<_> = l
        .iter()
        .map(|x| (x.name.as_str(), x.hardcore, x.kind.as_str(), x.is_current))
        .collect();
    insta::assert_yaml_snapshot!(names);
}

#[test]
fn scout_leagues() {
    let l = parse_scout_leagues(SCOUT, T).unwrap();
    let cur: Vec<_> = l
        .iter()
        .filter(|x| x.is_current && !x.hardcore)
        .map(|x| x.name.as_str())
        .collect();
    assert_eq!(cur, vec![CURRENT]);
    assert!(scout_divine_price(SCOUT, CURRENT).unwrap() > 1.0);
    assert!(scout_divine_price(SCOUT, "No existe").is_err());
    let names: Vec<_> = l
        .iter()
        .map(|x| (x.name.as_str(), x.hardcore, x.kind.as_str(), x.is_current))
        .collect();
    insta::assert_yaml_snapshot!(names);
}

#[test]
fn schema_errors_never_panic() {
    assert!(matches!(parse_ninja_index("{}", T), Err(SourceError::Schema(_))));
    assert!(matches!(
        parse_ninja_index("no es json", T),
        Err(SourceError::Schema(_))
    ));
    assert!(matches!(
        parse_scout_leagues("{\"x\":1}", T),
        Err(SourceError::Schema(_))
    ));
}

#[test]
fn selection_with_primary_ok() {
    let s = select_current_league(
        parse_ninja_index(NINJA, T),
        || panic!("no debe llamar a la secundaria"),
        None,
    );
    assert_eq!(s.selected.as_deref(), Some(CURRENT));
    assert!(!s.offline);
}

#[test]
fn selection_falls_back_to_secondary() {
    let s = select_current_league(
        Err(SourceError::Network("x".into())),
        || parse_scout_leagues(SCOUT, T),
        None,
    );
    assert_eq!(s.selected.as_deref(), Some(CURRENT));
    assert!(s.leagues.iter().all(|l| l.source == SourceId::Poe2Scout));
}

#[test]
fn selection_offline_uses_saved() {
    let s = select_current_league(
        Err(SourceError::Network("x".into())),
        || {
            Err(SourceError::Http {
                status: 503,
                retry_after: None,
            })
        },
        Some("Standard"),
    );
    assert!(s.offline);
    assert_eq!(s.selected.as_deref(), Some("Standard"));
}

#[test]
fn selection_keeps_valid_saved_league() {
    let s = select_current_league(parse_ninja_index(NINJA, T), || unreachable!(), Some("Standard"));
    assert_eq!(s.selected.as_deref(), Some("Standard"));
    assert_eq!(s.current.as_deref(), Some(CURRENT));
    assert_eq!(s.saved_missing, None);
}

#[test]
fn selection_saved_league_ended() {
    let s = select_current_league(
        parse_ninja_index(NINJA, T),
        || unreachable!(),
        Some("Liga Antigua"),
    );
    assert_eq!(s.saved_missing.as_deref(), Some("Liga Antigua"));
    assert_eq!(s.selected.as_deref(), Some(CURRENT));
}
