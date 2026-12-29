//! Contratos del parser con textos copiados (spec 003 SC-003). Los fixtures de anillo y arco proceden de
//! los tests de Path of Assistant v1.11.1 (MIT).

use ec_items::{ModKind, Rarity, parse};

fn fx(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn currency_stack() {
    let it = parse(&fx("currency_exalted.txt")).unwrap();
    assert_eq!(it.rarity, Rarity::Currency);
    assert_eq!(it.base, "Exalted Orb");
    assert_eq!(it.name, None);
    assert_eq!(it.stack, Some((17, 20)));
    assert_eq!(it.mods, vec![], "las descripciones no son mods");
}

#[test]
fn rare_ring_plain_and_advanced_agree() {
    let plain = parse(&fx("rare_ring.txt")).unwrap();
    let adv = parse(&fx("rare_ring_advanced.txt")).unwrap();
    assert_eq!(plain.rarity, Rarity::Rare);
    assert_eq!(plain.name.as_deref(), Some("Viper Loop"));
    assert_eq!(plain.base, "Ruby Ring");
    assert_eq!(plain.item_level, Some(79));
    assert!(!plain.advanced && adv.advanced);
    assert_eq!(plain.mods.len(), 5);
    for (a, b) in plain.mods.iter().zip(&adv.mods) {
        assert_eq!(a.text, b.text);
        assert_eq!(a.values, b.values);
        assert_eq!(a.template, b.template);
        assert_eq!(a.kind, b.kind);
    }
    assert_eq!(adv.mods[0].kind, ModKind::Implicit);
    assert_eq!(adv.mods[0].tier, None);
    assert_eq!(adv.mods[1].tier.as_deref(), Some("P3"));
    assert_eq!(adv.mods[2].tier.as_deref(), Some("S6"));
    assert_eq!(adv.mods[1].ranges, vec![(70.0, 84.0)]);
    assert_eq!(adv.mods[1].template, "+# to maximum Life");
}

#[test]
fn rare_weapon_with_properties_and_corruption() {
    let it = parse(&fx("rare_bow.txt")).unwrap();
    assert_eq!(it.quality, Some(20));
    assert_eq!(it.item_level, Some(75));
    assert!(it.corrupted);
    let texts: Vec<&str> = it.mods.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Bow Attacks fire an additional Arrow",
            "112% increased Physical Damage",
            "Adds 10 to 90 Lightning Damage",
            "25% increased Attack Speed",
            "+28% to Lightning Resistance",
        ]
    );
    assert_eq!(it.mods[2].values, vec![10.0, 90.0]);
}

#[test]
fn unique_drops_flavour_text() {
    let it = parse(&fx("unique_helmet_advanced.txt")).unwrap();
    assert_eq!(it.rarity, Rarity::Unique);
    assert_eq!(it.name.as_deref(), Some("Goldrim"));
    assert_eq!(it.base, "Felt Cap");
    assert_eq!(it.mods.len(), 3);
    assert_eq!(it.mods[1].ranges, vec![(30.0, 35.0)]);
    assert!(it.mods.iter().all(|m| !m.text.contains("gold")));
}

#[test]
fn gem_and_magic_flask() {
    let g = parse(&fx("gem.txt")).unwrap();
    assert_eq!(g.rarity, Rarity::Gem);
    assert_eq!(g.base, "Uncut Skill Gem");
    let f = parse(&fx("magic_flask.txt")).unwrap();
    assert_eq!(f.rarity, Rarity::Magic);
    assert_eq!(f.name, None);
    assert_eq!(f.base, "Ample Ultimate Life Flask of the Surgeon");
    assert_eq!(f.mods.len(), 2);
}

#[test]
fn not_items() {
    assert!(parse("hola").is_err());
    assert!(parse("Item Class: Rings\nRarity: Rare").is_err(), "sin secciones");
    assert!(ec_items::is_item_text(
        "Item Class: Rings\r\nRarity: Rare\r\nA\r\nB\r\n--------\r\n"
    ));
}

#[test]
fn display_keeps_the_game_layout() {
    use ec_items::Line;
    let it = parse(&fx("rare_bow.txt")).unwrap();
    assert_eq!(it.display[0][0], Line::Prop("Quality: +20% (augmented)".into()));
    let mods: Vec<usize> = it
        .display
        .iter()
        .flatten()
        .filter_map(|l| match l {
            Line::Mod(i) => Some(*i),
            _ => None,
        })
        .collect();
    assert_eq!(
        mods,
        (0..it.mods.len()).collect::<Vec<_>>(),
        "cada mod aparece una vez y en orden"
    );
    assert_eq!(it.display.last().unwrap(), &vec![Line::Flag("Corrupted".into())]);
    let u = parse(&fx("unique_helmet_advanced.txt")).unwrap();
    assert!(
        matches!(u.display.last().unwrap()[0], Line::Text(ref t) if t.contains("gold")),
        "ambientación"
    );
    let adv = parse(&fx("rare_ring_advanced.txt")).unwrap();
    assert!(
        adv.display
            .iter()
            .flatten()
            .all(|l| !matches!(l, Line::Prop(p) if p.contains('{')))
    );
    assert_eq!(
        ec_items::strip_markup("+26% to [Resistances|Cold Resistance]"),
        "+26% to Cold Resistance"
    );
}

#[test]
fn fractured_hybrid_and_desecrated_from_advanced_headers() {
    use ec_items::Line;
    // Copia real (Ctrl+Alt+C) de unos guantes del usuario.
    let it = parse(&fx("rare_gloves_fractured_advanced.txt")).unwrap();
    let kinds: Vec<(&str, ModKind, Option<&str>)> = it
        .mods
        .iter()
        .map(|m| (m.text.as_str(), m.kind, m.tier.as_deref()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("+18% to Fire Resistance", ModKind::Rune, None),
            ("12% increased Armour", ModKind::Fractured, Some("P6")),
            ("+8 to maximum Life", ModKind::Fractured, Some("P6")),
            ("+90 to Armour", ModKind::Explicit, Some("P4")),
            ("+40 to maximum Life", ModKind::Desecrated, Some("P6")),
            ("+20 to Strength", ModKind::Fractured, Some("S5")),
            ("+2 to Level of all Melee Skills", ModKind::Explicit, Some("S1")),
            (
                "Leech 7.54% of Physical Attack Damage as Life",
                ModKind::Explicit,
                Some("S3")
            ),
        ]
    );
    let flat: Vec<&Line> = it.display.iter().flatten().collect();
    assert!(flat.contains(&&Line::Prop("Runic Ward: 26 (augmented)".into())));
    assert!(flat.contains(&&Line::Flag("Fractured Item".into())));
    assert_eq!(it.item_level, Some(43));
}
