//! Forgetful Fish (ENGINE.md 281): one library and one graveyard shared by both
//! players (`GameSpec::shared_zones`), cards owned by the player who drew or
//! cast them, the free mulligan (`GameSpec::free_mulligan`), the Fish card
//! table (`CardDb::fish`) and its spec (`"fish": true`).
use engine::az::{fish, MtgSpec};
use engine::db::CardDb;
use engine::game::GameSpec;
use engine::rng::Rng;
use engine::testkit::Scenario;
use engine::{Choice, DecisionKind, Game, Step, Zone};

fn fish_spec() -> GameSpec {
    GameSpec { shared_zones: true, free_mulligan: Some((2, 5)), auto_single: false, ..GameSpec::default() }
}

/// A Fish game from its start: the list's supported cards as the one library;
/// the chooser's play-or-draw answered (its first option).
fn new_game(seed: u64, mulligans: bool) -> Game {
    let db = CardDb::fish();
    let lib = fish::supported_library(db);
    let mut g = Game::new(db, GameSpec { mulligans, ..fish_spec() }, [&lib, &[]], seed).unwrap();
    assert_eq!(g.kind(), Some(DecisionKind::PlayDraw));
    let c = g.offered()[0];
    g.choose(c);
    g
}

fn at_priority(g: &Game) -> bool {
    g.kind() == Some(DecisionKind::Priority)
}

/// The cards the Fish card table plays today; the rest are listed with their
/// blockers (`cargo test -p engine --test fish -- --nocapture`).
#[test]
fn the_fish_table_holds_the_list() {
    let db = CardDb::fish();
    for (name, why) in db.unsupported() {
        println!("unsupported {name}: {}", why.join(" | "));
    }
    for n in fish::names() {
        assert!(db.id(n).is_some() || db.unsupported().contains_key(n), "{n}: not in the Fish table");
    }
    for n in [
        "Accumulated Knowledge",
        "Brainstorm",
        "Crystal Spray",
        "Dance of the Skywise",
        "Dand\u{e2}n",
        "Diminishing Returns",
        "Island",
        "Memory Lapse",
        "Halimar Depths",
        "Izzet Boilerworks",
        "Lonely Sandbar",
        "Metamorphose",
        "Mind Bend",
        "Mystic Retrieval",
        "Portent",
        "Predict",
        "Ray of Command",
        "Remote Isle",
        "Supplant Form",
        "Svyelunite Temple",
        "Temple of Epiphany",
        "Unsubstantiate",
        "Vision Charm",
    ] {
        assert!(db.id(n).is_some(), "{n} is supported");
    }
    assert_eq!(fish::names().len(), fish::LIBRARY_SIZE);
}

/// Both players draw from the one library (the format's rule; CR 121.1 reads
/// "their library"): player 1's own list stays empty, and every card in a hand
/// is owned by its holder (the format's "a card is owned by the player who drew
/// it", not CR 108.3).
#[test]
fn both_players_draw_from_the_one_library_and_own_what_they_draw() {
    for seed in 0..20 {
        let g = new_game(seed, false);
        let n = fish::supported_library(CardDb::fish()).len();
        assert_eq!(g.player(1).library.len(), 0, "seed {seed}: P1's own list is empty");
        assert!(std::ptr::eq(g.zones_of(1), g.zones_of(0)), "seed {seed}: P1's library is P0's");
        for p in 0..2u8 {
            assert_eq!(g.player(p).hand.len(), 7, "seed {seed}: P{p}'s opening hand");
            for &c in &g.player(p).hand {
                assert_eq!(g.obj(c).owner, p, "seed {seed}: a card in P{p}'s hand is P{p}'s");
            }
        }
        assert_eq!(g.zones_of(0).library.len(), n - 14, "seed {seed}: both hands came from the one library");
    }
}

/// Brainstorm (CR 121.1 draw, 401.4 the put-back) of the player without the
/// list: it draws from and puts back on the one library, and goes to the one
/// graveyard (CR 608.2n: "its owner's graveyard" - every owner's is the shared
/// one); the cards it put back keep its knowledge only.
#[test]
fn brainstorm_draws_from_and_puts_back_on_the_shared_library() {
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(1, &["Island"])
        .hand(1, &["Brainstorm", "Memory Lapse", "Island"])
        .library(0, &["Mystic Retrieval", "Halimar Depths", "Remote Isle", "Island", "Island"])
        .at(Step::Main1, 1)
        .start();
    assert_eq!(g.zones_of(1).library.len(), 5);
    let bs = g.card(1, "Brainstorm", Zone::Hand);
    g.choose(Choice::Cast(bs));
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseHandCard));
    assert_eq!(g.zones_of(0).library.len(), 2, "three drawn from the one library");
    assert_eq!(g.player(1).hand.len(), 5);
    for &c in &g.player(1).hand {
        assert_eq!(g.obj(c).owner, 1, "the drawer owns what it drew");
    }
    let ml = g.card(1, "Memory Lapse", Zone::Hand);
    let island = g.card(1, "Island", Zone::Hand);
    g.choose(Choice::Card(ml));
    g.choose(Choice::Card(island));
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    let lib = &g.zones_of(0).library;
    assert_eq!(lib.len(), 4, "two put back on the one library");
    assert_eq!(lib[lib.len() - 1], island, "the last card chosen is on top");
    assert!(g.knows(1, island) && !g.knows(0, island), "the put-back is private");
    assert_eq!(g.player(1).library.len() + g.player(1).graveyard.len(), 0, "P1's own lists stay empty");
    let gy = &g.zones_of(1).graveyard;
    assert_eq!(gy.len(), 1);
    assert_eq!(g.name(gy[0]), "Brainstorm", "the spell went to the one graveyard");
    assert_eq!(g.player(1).hand.len(), 3);
}

/// Mystic Retrieval's "from your graveyard to your hand": the shared graveyard
/// is every player's, so a card the other player cast is a legal target, and
/// it goes to the caster's hand, the caster's from then on.
#[test]
fn a_card_from_the_shared_graveyard_goes_to_the_returners_hand() {
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(1, &["Island", "Island", "Island", "Island"])
        .hand(1, &["Mystic Retrieval"])
        .graveyard(0, &["Brainstorm"])
        .library(0, &["Island", "Island", "Island"])
        .at(Step::Main1, 1)
        .start();
    let bs = g.zones_of(0).graveyard[0];
    assert_eq!(g.obj(bs).owner, 0, "the other player's card");
    let mr = g.card(1, "Mystic Retrieval", Zone::Hand);
    g.choose(Choice::Cast(mr));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target) || at_priority(g));
    if g.kind() == Some(DecisionKind::Target) {
        let t = g.tgt(bs);
        assert!(g.has_option(t), "the other player's card in the shared graveyard is a legal target: {:?}", g.options_desc());
        g.choose(t);
    }
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert_eq!(g.obj(bs).zone, Zone::Hand);
    assert!(g.player(1).hand.contains(&bs), "into the returner's hand");
    assert_eq!(g.obj(bs).owner, 1, "the returner's from now on");
}

/// `determinize` (ENGINE.md 10) with shared zones deals one pool to the viewer:
/// the other player's hand and the library together. Over worlds, the other
/// player's hand takes identities that were in the library: it is not kept
/// (which would show the viewer that hand). The viewer's own hand stays.
#[test]
fn a_viewers_worlds_deal_the_other_hand_from_the_whole_pool() {
    let g = new_game(7, false);
    let mine: Vec<u16> = g.player(0).hand.iter().map(|&c| g.ident(c)).collect();
    let theirs: Vec<u16> = {
        let mut v: Vec<u16> = g.player(1).hand.iter().map(|&c| g.ident(c)).collect();
        v.sort_unstable();
        v
    };
    let mut pool0: Vec<u16> = g.player(1).hand.iter().chain(&g.zones_of(0).library).map(|&c| g.ident(c)).collect();
    pool0.sort_unstable();
    let mut changed = 0;
    for k in 0..40u64 {
        let mut w = g.clone();
        w.determinize(0, &mut Rng::new(k));
        let m: Vec<u16> = w.player(0).hand.iter().map(|&c| w.ident(c)).collect();
        assert_eq!(m, mine, "the viewer's own hand stays");
        let mut t: Vec<u16> = w.player(1).hand.iter().map(|&c| w.ident(c)).collect();
        t.sort_unstable();
        changed += (t != theirs) as u32;
        let mut pool: Vec<u16> = w.player(1).hand.iter().chain(&w.zones_of(0).library).map(|&c| w.ident(c)).collect();
        pool.sort_unstable();
        assert_eq!(pool, pool0, "world {k}: the pool's cards are kept");
    }
    assert!(changed >= 30, "the other hand is dealt from the pool ({changed} of 40 worlds differ)");
}

/// The Dandans in player 1's hand, over `n` worlds of viewer 0 dealt by `deal` (seeds from `s0`), each
/// world checked: the viewer's own hand and the pool's cards kept, the invariants.
fn dandans_dealt(g: &Game, n: u64, s0: u64, deal: &dyn Fn(&mut Game, &mut Rng)) -> u64 {
    let dandan = CardDb::fish().expect_id("Dand\u{e2}n").unwrap();
    let mine: Vec<u16> = g.player(0).hand.iter().map(|&c| g.ident(c)).collect();
    let pool = |w: &Game| {
        let mut v: Vec<u16> = w.player(1).hand.iter().chain(&w.zones_of(0).library).map(|&c| w.ident(c)).collect();
        v.sort_unstable();
        v
    };
    let pool0 = pool(g);
    let mut total = 0;
    for k in 0..n {
        let mut w = g.clone();
        deal(&mut w, &mut Rng::new(s0 + k));
        if k < 50 {
            assert_eq!(w.player(0).hand.iter().map(|&c| w.ident(c)).collect::<Vec<_>>(), mine, "the viewer's own hand stays");
            assert_eq!(pool(&w), pool0, "world {k}: the pool's cards are kept");
            w.check_invariants().unwrap();
        }
        total += w.player(1).hand.iter().filter(|&&c| w.ident(c) == dandan).count() as u64;
    }
    total
}

/// `determinize_weighted` with shared zones (ENGINE.md 281.9) draws the other player's hand from the one pool
/// by the weights: a card they favour is in that hand far more often than the uniform deal puts it there, one
/// they disfavour far less, and weights all 1 deal as `determinize` does.
#[test]
fn a_weighted_fish_deal_draws_the_other_hand_by_the_weights() {
    let g = new_game(7, false);
    let dandan = CardDb::fish().expect_id("Dand\u{e2}n").unwrap();
    let n = 3000;
    let uniform = dandans_dealt(&g, n, 0, &|w, r| w.determinize(0, r));
    let ones = dandans_dealt(&g, n, 100_000, &|w, r| w.determinize_weighted(0, r, &|_| 1.0));
    let up = dandans_dealt(&g, n, 200_000, &|w, r| w.determinize_weighted(0, r, &|d| if d == dandan { 8.0 } else { 1.0 }));
    let down = dandans_dealt(&g, n, 300_000, &|w, r| w.determinize_weighted(0, r, &|d| if d == dandan { 0.125 } else { 1.0 }));
    println!("Dandans in the other hand over {n} worlds: determinize {uniform}, weights 1 {ones}, x8 {up}, x1/8 {down}");
    // (a hand's Dandans: hypergeometric, variance below its mean; 4 standard errors of the difference of two means)
    let tol = 4.0 * (2.0 * uniform as f64).sqrt();
    assert!((ones as f64 - uniform as f64).abs() < tol, "weights 1: {ones} Dandans dealt, determinize {uniform}");
    assert!(up as f64 > 1.8 * uniform as f64, "Dandan x8: {up} dealt, uniform {uniform}");
    assert!((down as f64) < 0.4 * uniform as f64, "Dandan x1/8: {down} dealt, uniform {uniform}");
}

/// The deal's weights read only the viewer's information with shared zones too (ENGINE.md 69.2, 281.9): the
/// uniform expectation is the whole pool's - the other hand and the library -, so worlds that deal that hand
/// differently give the same weights, bit for bit (reading the other player's own unknown cards, the hand alone,
/// would show it).
#[test]
fn fish_deal_weights_read_the_whole_pool() {
    let mut differ = 0;
    for seed in 0..12u64 {
        let g = new_game(seed, false);
        let mut r = Rng::new(seed);
        let p: Vec<f32> = (0..engine::az::identity::D).map(|_| r.below(1000) as f32 + 1.0).collect();
        let s: f32 = p.iter().sum();
        let p: Vec<f32> = p.iter().map(|x| x / s).collect();
        for viewer in 0..2u8 {
            let w0 = engine::az::belief::deal_weights(&g, viewer, &p, 1.0, 20.0);
            for k in 0..4 {
                let mut d = g.clone();
                d.determinize(viewer, &mut Rng::new(seed * 10 + k));
                differ += g.player(1 - viewer).hand.iter().any(|&c| g.ident(c) != d.ident(c)) as u32;
                assert_eq!(w0, engine::az::belief::deal_weights(&d, viewer, &p, 1.0, 20.0), "seed {seed}, viewer {viewer}: the weights read the other hand");
            }
        }
    }
    assert!(differ > 60, "{differ} of 96 worlds with another hand");
}

/// The free mulligan (ENGINE.md 281; mtg-bot's Forgetful Fish rule): a hand of
/// fewer than two or more than five lands goes back with no card to the bottom
/// (`mulligans` stays 0), while a regular London mulligan (CR 103.5) counts.
#[test]
fn a_hand_outside_the_land_bounds_mulligans_for_free() {
    let db = CardDb::fish();
    let lands = |g: &Game, p: u8| g.player(p).hand.iter().filter(|&&c| db.def(g.obj(c).def).is(engine::db::types::LAND)).count();
    let (mut free_seen, mut regular_seen) = (false, false);
    for seed in 0..200u64 {
        let mut g = new_game(seed, true);
        // (The chooser's play-or-draw first, then the first mulligan question.)
        g.drive_until(|g| g.kind() == Some(DecisionKind::Mulligan));
        if g.kind() != Some(DecisionKind::Mulligan) {
            continue;
        }
        let Some(p) = g.to_move() else { continue };
        let n = lands(&g, p);
        let free = !(2..=5).contains(&n);
        if (free && free_seen) || (!free && regular_seen) {
            continue;
        }
        g.choose(Choice::Yes);
        // The other player keeps; then the mulligan runs.
        if g.kind() == Some(DecisionKind::Mulligan) && g.to_move() != Some(p) {
            g.choose(Choice::Pass);
        }
        g.drive_until(|g| matches!(g.kind(), Some(DecisionKind::Mulligan) | Some(DecisionKind::MulliganBottom)));
        let pl = g.player(p);
        if free {
            assert_eq!((pl.mulligans, pl.free_mulligans), (0, 1), "seed {seed}: a free mulligan of {n} lands");
            assert_ne!(g.kind(), Some(DecisionKind::MulliganBottom), "seed {seed}: nothing to the bottom");
            free_seen = true;
        } else {
            assert_eq!((pl.mulligans, pl.free_mulligans), (1, 0), "seed {seed}: a regular mulligan of {n} lands");
            assert_eq!(g.kind(), Some(DecisionKind::MulliganBottom), "seed {seed}: one card to the bottom");
            regular_seen = true;
        }
        if free_seen && regular_seen {
            return;
        }
    }
    panic!("no seed in 0..200 showed both mulligans (free {free_seen}, regular {regular_seen})");
}

/// The spec (`"fish": true`): the Fish table, one list, best-of-one; the
/// settings of other formats are refused.
#[test]
fn the_fish_spec() {
    let names: Vec<&str> = fish::names().into_iter().filter(|n| CardDb::fish().id(n).is_some()).collect();
    let sp = MtgSpec::parse(&serde_json::json!({"fish": true, "decks": {"p0": names, "p1": []}}).to_string()).unwrap();
    assert!(sp.fish && std::ptr::eq(sp.db(), CardDb::fish()));
    assert_eq!(sp.free_mulligan, Some((2, 5)));
    let none = MtgSpec::parse(&serde_json::json!({"fish": true, "free_mulligan": null, "decks": {"p0": names, "p1": []}}).to_string()).unwrap();
    assert_eq!(none.free_mulligan, None);
    for bad in [
        serde_json::json!({"fish": true, "constructed": true, "decks": {"p0": names, "p1": []}}),
        serde_json::json!({"fish": true, "decks": {"p0": names, "p1": names}}),
        serde_json::json!({"fish": true, "format": "bo3", "decks": {"p0": names, "p1": []}}),
        serde_json::json!({"free_mulligan": [2, 5]}),
        serde_json::json!({"fish": true, "free_mulligan": [6, 2], "decks": {"p0": names, "p1": []}}),
    ] {
        assert!(MtgSpec::parse(&bad.to_string()).is_err(), "{bad} is refused");
    }
    // A game of it plays from the one list.
    let az = engine::az::MtgAz::new(&sp, 3).unwrap();
    assert_eq!(az.g.player(1).library.len(), 0);
    assert!(az.g.shared_zones());
    // No decks: the list's supported cards; the evaluation spec keeps the one list (no evaluation decks).
    let bare = r#"{"fish": true, "max_turns": 60}"#;
    let d = MtgSpec::parse(bare).unwrap();
    assert!(matches!(&d.decks, engine::az::DeckMode::Lists(a, b) if *a == fish::supported_library(CardDb::fish()) && b.is_empty()));
    let ev: serde_json::Value = serde_json::from_str(&MtgSpec::eval_json(bare).unwrap()).unwrap();
    assert!(ev.get("decks").is_none(), "{ev}");
}

const DANDAN: &str = "Dand\u{e2}n";

/// A Fish position at player 0's first main phase: Dandan and `mine` on
/// player 0's battlefield, `theirs` on player 1's.
fn dandan_game(mine: &[&str], theirs: &[&str]) -> Game {
    let mut on: Vec<&str> = vec![DANDAN];
    on.extend_from_slice(mine);
    Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &on)
        .battlefield(1, theirs)
        .library(0, &["Island", "Island", "Island", "Island"])
        .at(Step::Main1, 0)
        .start()
}

/// Dandan: "Dandan can't attack unless defending player controls an Island"
/// (CR 508.1c: a restriction checked as attackers are declared).
#[test]
fn dandan_attacks_only_into_an_island() {
    for (theirs, can) in [(&["Island"][..], true), (&["Halimar Depths"][..], false), (&[][..], false)] {
        let mut g = dandan_game(&["Island"], theirs);
        let d = g.card(0, DANDAN, Zone::Battlefield);
        g.drive_until(|g| g.kind() == Some(DecisionKind::DeclareAttackers) || g.turn().step == Step::Main2);
        let offered = g.kind() == Some(DecisionKind::DeclareAttackers) && g.has_option(Choice::Card(d));
        assert_eq!(offered, can, "defending player's lands {theirs:?}: {:?}", g.options_desc());
    }
}

/// Dandan: "When you control no Islands, sacrifice Dandan." (CR 603.8: a
/// state trigger, checked whenever a player would receive priority.) It goes
/// to the shared graveyard.
#[test]
fn dandan_is_sacrificed_without_an_island() {
    let mut g = dandan_game(&[], &["Island"]);
    let d = g.card(0, DANDAN, Zone::Battlefield);
    assert!(!g.stack().is_empty(), "the state trigger is on the stack at the first priority");
    g.drive_until(|g| g.obj(d).zone != Zone::Battlefield);
    assert_eq!(g.obj(d).zone, Zone::Graveyard);
    assert!(g.zones_of(1).graveyard.contains(&d), "into the shared graveyard");

    let g = dandan_game(&["Halimar Depths", "Island"], &[]);
    assert!(g.stack().is_empty(), "an Island: no trigger");
}

/// The Fish identity registry (`az/fish_cards.txt`, ENGINE.md 281) lists the Fish IR's cards in its order: a card
/// added to the IR needs its line appended (identities never move).
#[test]
fn the_fish_registry_holds_the_ir_cards() {
    let ir: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../data/cards/fish.ir.json")).unwrap()).unwrap();
    let names: Vec<&str> = ir["cards"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(engine::az::identity::fish_registry(), names);
    assert!(engine::az::identity::FISH_BASE + names.len() <= engine::az::identity::CUBE_CAP);
}

/// Accumulated Knowledge: "Draw a card, then draw cards equal to the number of cards named Accumulated Knowledge in
/// all graveyards." It counts as it resolves (CR 608.2h), itself on the stack and not counted; with shared zones the
/// one graveyard holds every player's.
#[test]
fn accumulated_knowledge_counts_the_shared_graveyard() {
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(1, &["Island", "Island"])
        .hand(1, &["Accumulated Knowledge"])
        .graveyard(0, &["Accumulated Knowledge", "Accumulated Knowledge", "Brainstorm"])
        .library(0, &["Island"; 8])
        .at(Step::Main1, 1)
        .start();
    let ak = g.card(1, "Accumulated Knowledge", Zone::Hand);
    g.choose(Choice::Cast(ak));
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert_eq!(g.player(1).hand.len(), 3, "one, then two (the two already in the graveyard): {:?}", g.options_desc());
    assert_eq!(g.zones_of(0).library.len(), 5);
    let n = g.zones_of(1).graveyard.iter().filter(|&&c| g.name(c) == "Accumulated Knowledge").count();
    assert_eq!(n, 3, "and it joins them");
}

/// Unsubstantiate: "Return target spell or creature to its owner's hand." A spell goes back to its caster (its owner
/// in Forgetful Fish), uncountered; a creature to the player who cast it.
#[test]
fn unsubstantiate_returns_a_spell_or_a_creature() {
    // A Dandan spell on the stack.
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &["Island", "Island"])
        .hand(0, &[DANDAN])
        .battlefield(1, &["Island", "Island"])
        .hand(1, &["Unsubstantiate"])
        .library(0, &["Island"; 4])
        .at(Step::Main1, 0)
        .start();
    let d = g.card(0, DANDAN, Zone::Hand);
    g.choose(Choice::Cast(d));
    g.drive_until(|g| at_priority(g) && g.to_move() == Some(1) || g.kind() == Some(DecisionKind::Target));
    g.drive_until(|g| at_priority(g) && g.to_move() == Some(1));
    let u = g.card(1, "Unsubstantiate", Zone::Hand);
    g.choose(Choice::Cast(u));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    let t = g.tgt(d);
    assert!(g.has_option(t), "{:?}", g.options_desc());
    g.choose(t);
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert_eq!(g.obj(d).zone, Zone::Hand);
    assert!(g.player(0).hand.contains(&d), "back to its caster");

    // A Dandan on the battlefield, the other player's.
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &[DANDAN, "Island"])
        .battlefield(1, &["Island", "Island"])
        .hand(1, &["Unsubstantiate"])
        .library(0, &["Island"; 4])
        .at(Step::Main1, 1)
        .start();
    let d = g.card(0, DANDAN, Zone::Battlefield);
    let u = g.card(1, "Unsubstantiate", Zone::Hand);
    g.choose(Choice::Cast(u));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    let t = g.tgt(d);
    assert!(g.has_option(t), "{:?}", g.options_desc());
    g.choose(t);
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert!(g.player(0).hand.contains(&d), "to its owner's hand");
}

/// Izzet Boilerworks: "Izzet Boilerworks enters tapped. When Izzet Boilerworks enters, return a land you control to its
/// owner's hand." Not targeted: its controller chooses as it resolves, itself included.
#[test]
fn izzet_boilerworks_returns_a_land() {
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &["Island"])
        .hand(0, &["Izzet Boilerworks"])
        .library(0, &["Island"; 4])
        .at(Step::Main1, 0)
        .start();
    let island = g.card(0, "Island", Zone::Battlefield);
    let karoo = g.card(0, "Izzet Boilerworks", Zone::Hand);
    g.choose(Choice::Play(karoo));
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChoosePermanent));
    assert!(g.obj(karoo).tapped, "it enters tapped");
    assert!(g.has_option(Choice::Card(island)) && g.has_option(Choice::Card(karoo)), "{:?}", g.options_desc());
    g.choose(Choice::Card(island));
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert!(g.player(0).hand.contains(&island), "the Island back in hand");
    assert_eq!(g.obj(karoo).zone, Zone::Battlefield);
}

/// Diminishing Returns: "Each player shuffles their hand and graveyard into their library. You exile the top ten cards
/// of your library. Then each player draws up to seven cards." With shared zones all of it is the one library; the
/// players choose how many in APNAP order and the active player draws first.
#[test]
fn diminishing_returns_refills_from_the_shared_library() {
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &["Island", "Island", "Island", "Island"])
        .hand(0, &["Diminishing Returns", "Memory Lapse", "Brainstorm"])
        .hand(1, &["Memory Lapse", "Memory Lapse", "Island"])
        .graveyard(0, &["Mystic Retrieval", "Accumulated Knowledge"])
        .library(0, &["Island"; 20])
        .at(Step::Main1, 0)
        .start();
    let dr = g.card(0, "Diminishing Returns", Zone::Hand);
    g.choose(Choice::Cast(dr));
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseMode));
    assert_eq!(g.zones_of(0).library.len(), 27 - 10, "hands and graveyard in, ten exiled");
    assert_eq!(g.exile_zone().len(), 10);
    assert_eq!(g.to_move(), Some(0), "the active player chooses first");
    assert!(g.has_option(Choice::Number(0)) && g.has_option(Choice::Number(7)) && !g.has_option(Choice::Number(8)));
    g.choose(Choice::Number(7));
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseMode));
    assert_eq!(g.to_move(), Some(1));
    g.choose(Choice::Number(3));
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert_eq!((g.player(0).hand.len(), g.player(1).hand.len()), (7, 3));
    assert_eq!(g.zones_of(0).library.len(), 7);
    assert_eq!(g.zones_of(0).graveyard.len(), 1, "the spell itself");
}

/// Portent: "Look at the top three cards of target player's library, then put them back in any order. You may have that
/// player shuffle. Draw a card at the beginning of the next turn's upkeep." With shared zones either target looks at the
/// one library; the caster orders the cards and the delayed draw is the caster's.
#[test]
fn portent_orders_the_shared_library_and_draws_next_upkeep() {
    let mut g = Scenario::new(CardDb::fish())
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &["Island"])
        .hand(0, &["Portent"])
        .library(0, &["Brainstorm", "Mystic Retrieval", "Memory Lapse", "Island", "Island", "Island"])
        .at(Step::Main1, 0)
        .start();
    let top3: Vec<_> = g.zones_of(0).library.iter().rev().take(3).copied().collect();
    let portent = g.card(0, "Portent", Zone::Hand);
    g.choose(Choice::Cast(portent));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    let t = Choice::Target(engine::Target::Player(1));
    assert!(g.has_option(t), "{:?}", g.options_desc());
    g.choose(t);
    g.drive_until(|g| g.kind() == Some(DecisionKind::PutOnTop));
    assert!(top3.iter().all(|&c| g.knows(0, c)), "the caster looked at the top three");
    // Put Memory Lapse (third from the top) back first, so it ends at the bottom of the three.
    for _ in 0..3 {
        let first = g.offered()[0];
        g.choose(first);
        g.drive_until(|g| g.kind() != Some(DecisionKind::PutOnTop) || g.offered().len() > 1);
        if g.kind() != Some(DecisionKind::PutOnTop) {
            break;
        }
    }
    g.drive_until(|g| g.kind() == Some(DecisionKind::YesNo) || g.stack().is_empty() && at_priority(g));
    if g.kind() == Some(DecisionKind::YesNo) {
        g.choose(Choice::Pass);
    }
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    let lib = &g.zones_of(0).library;
    let mut now: Vec<_> = lib.iter().rev().take(3).copied().collect();
    let mut was = top3.clone();
    now.sort_unstable();
    was.sort_unstable();
    assert_eq!(now, was, "the same three cards on top, in the caster's order");
    assert_eq!(g.player(0).hand.len(), 0);
    // The delayed draw: at the beginning of the next turn's upkeep (player 1's turn), the caster draws.
    g.drive_until(|g| g.turn().step == Step::Draw || g.player(0).hand.len() > 0);
    assert_eq!(g.player(0).hand.len(), 1, "the caster drew at the next upkeep");
}

/// Predict (ENGINE.md 281): as it resolves the caster names a card (the game's
/// card names, `NameCard`), the target player mills one card from the shared
/// library, and the caster draws two if the milled card has the name, one
/// otherwise.
#[test]
fn predict_names_a_card_then_draws_two_on_a_hit_and_one_on_a_miss() {
    let db = CardDb::fish();
    for (named, draws) in [("Brainstorm", 2usize), ("Memory Lapse", 1), ("Island", 1)] {
        let mut g = Scenario::new(db)
            .spec(|s| {
                s.shared_zones = true;
                s.auto_single = false;
            })
            .battlefield(0, &["Island", "Island"])
            .hand(0, &["Predict"])
            .library(0, &["Brainstorm", "Memory Lapse", "Island", "Island"])
            .at(Step::Main1, 0)
            .start();
        let top = *g.zones_of(0).library.last().unwrap();
        assert_eq!(g.name(top), "Brainstorm", "the scenario's top card");
        let predict = g.card(0, "Predict", Zone::Hand);
        g.choose(Choice::Cast(predict));
        g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
        g.choose(Choice::Target(engine::Target::Player(1)));
        g.drive_until(|g| g.kind() == Some(DecisionKind::NameCard) || g.stack().is_empty() && at_priority(g));
        assert_eq!(g.kind(), Some(DecisionKind::NameCard), "the caster names a card as Predict resolves");
        for n in ["Brainstorm", "Island", "Memory Lapse", "Predict"] {
            assert!(g.has_option(Choice::Def(db.id(n).unwrap())), "{n} can be named: {:?}", g.options_desc());
        }
        assert!(g.has_option(Choice::Pass), "a name no card of the game has");
        g.choose(Choice::Def(db.id(named).unwrap()));
        g.drive_until(|g| g.stack().is_empty() && at_priority(g));
        assert_eq!(g.zones_of(0).graveyard.iter().filter(|&&c| c == top).count(), 1, "naming {named}: the top card was milled");
        assert!(g.player(1).graveyard.is_empty(), "one shared graveyard: P1's own list stays empty");
        assert_eq!(g.player(0).hand.len(), draws, "naming {named}: {draws} card(s) drawn");
        assert_eq!(g.zones_of(0).library.len(), 4 - 1 - draws, "naming {named}");
    }
}

/// Dance of the Skywise: "Until end of turn, target creature you control becomes a blue Dragon Illusion with base
/// power and toughness 4/4, loses all abilities, and gains flying." Its creature types are replaced (CR 205.1b); the
/// flying it gains comes after the ability loss and stays (CR 613.7); Dandan loses its attack restriction. At the
/// cleanup step it is Dandan again (CR 514.2).
#[test]
fn dance_of_the_skywise_makes_a_4_4_flying_dragon_until_end_of_turn() {
    let db = CardDb::fish();
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &[DANDAN, "Island", "Island"])
        .hand(0, &["Dance of the Skywise"])
        .battlefield(1, &["Halimar Depths"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let d = g.card(0, DANDAN, Zone::Battlefield);
    let (fish_t, dragon, illusion) = (db.subtype_id("Fish").unwrap(), db.subtype_id("Dragon").unwrap(), db.subtype_id("Illusion").unwrap());
    assert_eq!((g.power(d), g.toughness(d)), (4, 1));
    let dance = g.card(0, "Dance of the Skywise", Zone::Hand);
    g.choose(Choice::Cast(dance));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    let other = g.card(1, "Halimar Depths", Zone::Battlefield);
    assert!(!g.has_option(g.tgt(other)), "a creature you control only");
    g.choose(g.tgt(d));
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    assert_eq!((g.power(d), g.toughness(d)), (4, 4));
    assert!(g.has_kw(d, engine::db::Kw::Flying), "flying stays: it comes after the loss");
    assert!(g.has_subtype(d, dragon) && g.has_subtype(d, illusion) && !g.has_subtype(d, fish_t), "creature types replaced");
    assert!(g.types_of(d) & engine::db::types::CREATURE != 0, "still a creature");
    assert_eq!(g.colors_of(d), 1 << engine::mana::letter_index("U").unwrap(), "blue");
    g.drive_until(|g| g.kind() == Some(DecisionKind::DeclareAttackers) || g.turn().step == Step::Main2);
    assert!(g.kind() == Some(DecisionKind::DeclareAttackers) && g.has_option(Choice::Card(d)), "no Island needed: {:?}", g.options_desc());
    g.choose(Choice::Pass);
    g.drive_until(|g| g.turn().active == 1);
    assert_eq!(g.turn().active, 1, "{:?}: {:?}", g.kind(), g.options_desc());
    assert_eq!((g.power(d), g.toughness(d)), (4, 1), "until end of turn");
    assert!(g.has_subtype(d, fish_t) && !g.has_kw(d, engine::db::Kw::Flying));
}

/// Metamorphose: "Put target permanent an opponent controls on top of its owner's library. That opponent may put an
/// artifact, creature, enchantment, or land card from their hand onto the battlefield." With shared zones the top of
/// the one library; the card put so is no land play (CR 305.4).
#[test]
fn metamorphose_tucks_a_permanent_and_its_controller_may_put_one_from_hand() {
    for put in [true, false] {
        let mut g = Scenario::new(CardDb::fish())
            .spec(|s| {
                s.shared_zones = true;
                s.auto_single = false;
            })
            .battlefield(0, &[DANDAN, "Island"])
            .hand(0, &["Halimar Depths", "Memory Lapse"])
            .battlefield(1, &["Island", "Island"])
            .hand(1, &["Metamorphose"])
            .library(0, &["Island"; 6])
            .at(Step::Main1, 1)
            .start();
        let d = g.card(0, DANDAN, Zone::Battlefield);
        let m = g.card(1, "Metamorphose", Zone::Hand);
        g.choose(Choice::Cast(m));
        g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
        let own = g.card(1, "Island", Zone::Battlefield);
        assert!(!g.has_option(g.tgt(own)), "a permanent an opponent controls only");
        g.choose(g.tgt(d));
        g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseHandCard) || g.stack().is_empty() && at_priority(g));
        assert_eq!(g.kind(), Some(DecisionKind::ChooseHandCard));
        assert_eq!(g.to_move(), Some(0), "that opponent chooses");
        assert_eq!(g.zones_of(0).library.last(), Some(&d), "Dandan on top of the shared library");
        let depths = g.card(0, "Halimar Depths", Zone::Hand);
        let lapse = g.card(0, "Memory Lapse", Zone::Hand);
        assert!(g.has_option(Choice::Card(depths)) && !g.has_option(Choice::Card(lapse)) && g.has_option(Choice::Pass));
        g.choose(if put { Choice::Card(depths) } else { Choice::Pass });
        g.drive_until(|g| g.stack().is_empty() && at_priority(g));
        assert_eq!(g.obj(depths).zone, if put { Zone::Battlefield } else { Zone::Hand });
        if put {
            assert_eq!(g.obj(depths).controller, 0);
            assert_eq!(g.player(0).lands_played, 0, "no land play");
        }
    }
}

/// Vision Charm: "Choose one - Target player mills four cards; or choose a land type and a basic land type. Each land
/// of the first chosen type becomes the second chosen type until end of turn; or target artifact phases out." Islands
/// made Mountains (CR 305.7): no longer Islands, so Dandan is sacrificed (its controller controls no Islands) and
/// can't attack; they have a Mountain's abilities ({T}: Add {R}); at the cleanup step they are Islands again. The
/// land type offered is one a land has (or `PASS`). No artifact in the Fish list: the third mode has no target.
#[test]
fn vision_charm_makes_islands_mountains_until_end_of_turn() {
    let db = CardDb::fish();
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &["Island", "Halimar Depths"])
        .hand(0, &["Vision Charm"])
        .battlefield(1, &[DANDAN, "Island", "Island"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let (island, mountain) = (db.subtype_id("Island").unwrap(), db.subtype_id("Mountain").unwrap());
    let d = g.card(1, DANDAN, Zone::Battlefield);
    let theirs: Vec<_> = g.battlefield().iter().copied().filter(|&c| g.name(c) == "Island" && g.obj(c).controller == 1).collect();
    let vc = g.card(0, "Vision Charm", Zone::Hand);
    g.choose(Choice::Cast(vc));
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseMode));
    assert!(g.has_option(Choice::Number(0)) && g.has_option(Choice::Number(1)), "{:?}", g.options_desc());
    assert!(!g.has_option(Choice::Number(2)), "no artifact to phase out: {:?}", g.options_desc());
    g.choose(Choice::Number(1));
    // (Its {U}: the Island, not Halimar Depths.)
    g.drive_until(|g| g.kind() == Some(DecisionKind::PayMana));
    assert!(g.options_desc()[0].contains("activate Island"), "{:?}", g.options_desc());
    let island_mana = g.offered()[0];
    g.choose(island_mana);
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseMode) || g.stack().is_empty() && at_priority(g));
    assert_eq!(g.kind(), Some(DecisionKind::ChooseMode), "the land type, as it resolves");
    // (LAND_TYPES: "Island" is index 5; Halimar Depths has no land type.)
    assert_eq!(g.offered(), vec![Choice::Pass, Choice::Number(5)], "{:?}", g.options_desc());
    g.choose(Choice::Number(5));
    assert_eq!(g.kind(), Some(DecisionKind::ChooseColor), "the basic land type");
    g.choose(Choice::Number(3));
    g.drive_until(|g| g.obj(d).zone != Zone::Battlefield || g.stack().is_empty() && at_priority(g));
    for &c in &theirs {
        assert!(g.has_subtype(c, mountain) && !g.has_subtype(c, island), "an Island is a Mountain");
        assert_eq!(db.def(g.activated_home_pub(c, engine::db::AbilitySlot::Activated(0))).name, "Mountain", "{{T}}: Add {{R}}");
    }
    g.drive_until(|g| g.obj(d).zone != Zone::Battlefield || g.turn().step == Step::End);
    assert_eq!(g.obj(d).zone, Zone::Graveyard, "Dandan: its controller controls no Islands");
    g.drive_until(|g| g.turn().active == 1);
    assert_eq!(g.turn().active, 1, "{:?}: {:?}", g.kind(), g.options_desc());
    for &c in &theirs {
        assert!(g.has_subtype(c, island) && !g.has_subtype(c, mountain), "until end of turn");
        assert_eq!(db.def(g.activated_home_pub(c, engine::db::AbilitySlot::Activated(0))).name, "Island");
    }
}

/// Drive until `stop`, paying mana with the first source offered.
fn drive_paying(g: &mut Game, stop: impl Fn(&Game) -> bool) {
    loop {
        g.drive_until(|g| stop(g) || g.kind() == Some(DecisionKind::PayMana));
        if stop(g) || g.kind() != Some(DecisionKind::PayMana) {
            return;
        }
        let o = g.offered().into_iter().find(|&c| c != Choice::Pass).expect("a mana source");
        g.choose(o);
    }
}

/// Supplant Form: "Return target creature to its owner's hand. You create a token that's a copy of that creature."
/// The token copies the creature as it last existed on the battlefield (CR 608.2h, 707.2).
#[test]
fn supplant_form_returns_a_creature_and_makes_a_token_copy_of_it() {
    let db = CardDb::fish();
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &[DANDAN, "Island"])
        .battlefield(1, &["Island"; 6])
        .hand(1, &["Supplant Form"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 1)
        .start();
    let d = g.card(0, DANDAN, Zone::Battlefield);
    let s = g.card(1, "Supplant Form", Zone::Hand);
    g.choose(Choice::Cast(s));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    g.choose(g.tgt(d));
    drive_paying(&mut g, |g| g.stack().is_empty() && at_priority(g));
    assert_eq!(g.obj(d).zone, Zone::Hand, "back to its owner's hand");
    assert!(g.player(0).hand.contains(&d));
    let copies: Vec<_> = g.permanents_of(1).filter(|&c| g.name(c) == DANDAN && g.is_token(c)).collect();
    assert_eq!(copies.len(), 1, "one token copy, the caster's");
    assert_eq!((g.power(copies[0]), g.toughness(copies[0])), (4, 1));
}

/// Ray of Command: "Untap target creature an opponent controls and gain control of it until end of turn. That
/// creature gains haste until end of turn. When you lose control of the creature, tap it." Cast in its owner's
/// turn: control ends in the cleanup step (CR 514.2), the delayed trigger taps it (603.7, 514.3a), and it stays
/// tapped through the caster's turn (it untaps in its controller's untap step only).
#[test]
fn ray_of_command_steals_a_creature_until_end_of_turn_and_taps_it_when_control_is_lost() {
    let db = CardDb::fish();
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.shared_zones = true;
            s.auto_single = false;
        })
        .battlefield(0, &[DANDAN, "Island"])
        .battlefield(1, &["Island"; 4])
        .hand(1, &["Ray of Command"])
        .library(0, &["Island"; 8])
        .at(Step::Main1, 0)
        .start();
    let d = g.card(0, DANDAN, Zone::Battlefield);
    g.set_tapped(d, true);
    let ray = g.card(1, "Ray of Command", Zone::Hand);
    g.pass_until(|g| g.has_option(Choice::Cast(ray)));
    g.choose(Choice::Cast(ray));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    let own = g.card(1, "Island", Zone::Battlefield);
    assert!(!g.has_option(g.tgt(own)), "a creature an opponent controls only");
    g.choose(g.tgt(d));
    drive_paying(&mut g, |g| g.stack().is_empty() && at_priority(g));
    assert_eq!(g.obj(d).controller, 1, "control gained");
    assert!(!g.obj(d).tapped, "untapped");
    assert!(g.has_kw(d, engine::db::Kw::Haste));
    g.drive_until(|g| g.turn().active == 1);
    assert_eq!(g.turn().active, 1, "{:?}: {:?}", g.kind(), g.options_desc());
    assert_eq!(g.obj(d).controller, 0, "until end of turn");
    assert!(g.obj(d).tapped, "tapped as control was lost: it stays tapped in the caster's turn");
    assert!(!g.has_kw(d, engine::db::Kw::Haste));
}

/// The heuristic's "draw up to seven" (Diminishing Returns): seven, not the first option (0, which it took before);
/// fewer when the shared library would run out, a card kept in it (CR 704.5b).
#[test]
fn the_heuristic_draws_up_to_seven_while_a_card_stays_in_the_library() {
    use engine::decision::act;
    for (library, want) in [(20usize, 7u16), (13, 2)] {
        let mut g = Scenario::new(CardDb::fish())
            .spec(|s| {
                s.shared_zones = true;
                s.auto_single = false;
            })
            .battlefield(0, &["Island"; 4])
            .hand(0, &["Diminishing Returns"])
            .library(0, &vec!["Island"; library])
            .at(Step::Main1, 0)
            .start();
        let dr = g.card(0, "Diminishing Returns", Zone::Hand);
        g.choose(Choice::Cast(dr));
        g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseMode));
        let left = g.zones_of(0).library.len();
        let legal: Vec<u16> = g.pending_decision().unwrap().options.iter().map(|o| o.action).collect();
        let a = engine::az::bots::Heuristic::new(1).choose(&g, &legal);
        assert_eq!(a, act::NUMBER + want, "{left} cards left in the shared library");
    }
}

/// The heuristic's answer to the pending decision, as its choice.
fn heuristic_choice(g: &Game) -> Choice {
    let d = g.pending_decision().unwrap();
    let legal: Vec<u16> = d.options.iter().map(|o| o.action).collect();
    let a = engine::az::bots::Heuristic::new(1).choose(g, &legal);
    d.options.iter().find(|o| o.action == a).map_or(Choice::Pass, |o| o.choice)
}

/// The heuristic in Forgetful Fish (H2 of the heuristic review): Dandan before any spell; card draw held for the
/// opponent's end step (mana up for Memory Lapse), unless its land drop needs it now (no land played this turn and
/// none in hand).
#[test]
fn the_fish_heuristic_casts_dandan_first_and_holds_card_draw_unless_it_needs_a_land() {
    let scen = |hand: &[&str], lands_played: u8, step: Step, active: u8| {
        Scenario::new(CardDb::fish())
            .spec(|s| {
                s.shared_zones = true;
                s.auto_single = false;
            })
            .battlefield(0, &["Island"; 6])
            .hand(0, hand)
            .lands_played(0, lands_played)
            .library(0, &["Island"; 20])
            .at(step, active)
            .start()
    };
    let g = scen(&[DANDAN, "Diminishing Returns", "Memory Lapse"], 1, Step::Main1, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, DANDAN, Zone::Hand)), "Dandan before the costlier spell");
    let g = scen(&["Accumulated Knowledge", "Memory Lapse"], 1, Step::Main1, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "card draw waits: land drop made, mana held up");
    let g = scen(&["Brainstorm", "Memory Lapse"], 0, Step::Main1, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Brainstorm", Zone::Hand)), "digs for the land drop");
    let mut g = scen(&["Accumulated Knowledge", "Memory Lapse"], 0, Step::End, 1);
    g.pass_until(|g| g.has_option(Choice::Cast(g.card(0, "Accumulated Knowledge", Zone::Hand))));
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Accumulated Knowledge", Zone::Hand)), "at the opponent's end step");
}

/// The heuristic's Izzet Boilerworks return in Forgetful Fish (L2 of heuristic review 2): a cycling land, then Halimar
/// Depths, before an Island; a tapped Island before an untapped one; never the last Island while it controls a Dandan
/// (it would be sacrificed): another land, else the Boilerworks itself; without a Dandan the last Island is fine.
#[test]
fn the_fish_heuristic_returns_a_cycling_land_to_boilerworks_but_never_dandans_last_island() {
    let scen = |board: &[&str]| {
        Scenario::new(CardDb::fish())
            .spec(|s| {
                s.shared_zones = true;
                s.auto_single = false;
            })
            .battlefield(0, board)
            .hand(0, &["Izzet Boilerworks"])
            .library(0, &["Island"; 20])
            .at(Step::Main1, 0)
            .start()
    };
    let ask = |g: &mut Game| {
        let b = g.card(0, "Izzet Boilerworks", Zone::Hand);
        g.choose(Choice::Play(b));
        g.drive_until(|g| g.kind() == Some(DecisionKind::ChoosePermanent));
        heuristic_choice(g)
    };
    let mut g = scen(&["Island", "Island", DANDAN]);
    let tapped = g.permanents_of(0).find(|&c| g.name(c) == "Island").unwrap();
    g.set_tapped(tapped, true);
    assert_eq!(ask(&mut g), Choice::Card(tapped), "the tapped Island");
    let mut g = scen(&["Island", "Halimar Depths", DANDAN]);
    let depths = g.card(0, "Halimar Depths", Zone::Battlefield);
    assert_eq!(ask(&mut g), Choice::Card(depths), "not Dandan's last Island");
    let mut g = scen(&["Island", "Halimar Depths"]);
    let depths = g.card(0, "Halimar Depths", Zone::Battlefield);
    assert_eq!(ask(&mut g), Choice::Card(depths), "Halimar Depths before an Island");
    let mut g = scen(&["Island", "Halimar Depths", "Lonely Sandbar"]);
    let sandbar = g.card(0, "Lonely Sandbar", Zone::Battlefield);
    assert_eq!(ask(&mut g), Choice::Card(sandbar), "a cycling land first");
    let mut g = scen(&["Island"]);
    let island = g.card(0, "Island", Zone::Battlefield);
    assert_eq!(ask(&mut g), Choice::Card(island), "no Dandan: the Island, not the Boilerworks itself");
    let mut g = scen(&["Island", DANDAN]);
    let b = g.card(0, "Izzet Boilerworks", Zone::Hand);
    assert_eq!(ask(&mut g), Choice::Card(b), "Dandan's last Island stays: the Boilerworks itself");
}

/// The heuristic attacks in Forgetful Fish only while winning the damage race - its life at least the opponent's,
/// removal in hand, or the faster clock (it strikes first) - else holds its Dandan back to block.
#[test]
fn the_fish_heuristic_attacks_only_while_winning_the_race() {
    // (Their Dandans, its life, its hand, attacks.)
    let cases: [(usize, i64, &[&str], bool); 4] =
        [(1, 20, &[], true), (1, 12, &[], false), (2, 20, &[], true), (2, 12, &["Unsubstantiate"], true)];
    for (theirs, life, hand, attack) in cases {
        let mut board1 = vec!["Island", "Island"];
        board1.extend(std::iter::repeat(DANDAN).take(theirs));
        let mut g = Scenario::new(CardDb::fish())
            .spec(|s| {
                s.shared_zones = true;
                s.auto_single = false;
            })
            .battlefield(0, &[DANDAN, "Island"])
            .hand(0, hand)
            .battlefield(1, &board1)
            .life(0, life)
            .library(0, &["Island"; 20])
            .at(Step::Main1, 0)
            .start();
        let d = g.card(0, DANDAN, Zone::Battlefield);
        g.drive_until(|g| g.kind() == Some(DecisionKind::DeclareAttackers));
        assert_eq!(g.kind(), Some(DecisionKind::DeclareAttackers));
        let want = if attack { Choice::Card(d) } else { Choice::Pass };
        assert_eq!(heuristic_choice(&g), want, "{theirs} Dandan(s) against its one, its life {life}, hand {hand:?}");
    }
}

/// Cast `card` from P`p`'s hand at `target` (paying with the first sources) and answer its text change: the word
/// Island (`LAND_TYPES` 5) reads Swamp (W U B R G: 2), not Island again. Returns the word question's options.
fn bend_island_to_swamp(g: &mut Game, p: u8, card: &str, target: engine::CardIdx) -> Vec<Choice> {
    let c = g.card(p, card, Zone::Hand);
    g.choose(Choice::Cast(c));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    g.choose(g.tgt(target));
    drive_paying(g, |g| g.kind() == Some(DecisionKind::ChooseMode) || g.stack().is_empty() && at_priority(g));
    assert_eq!(g.kind(), Some(DecisionKind::ChooseMode), "the word, as it resolves: {:?}", g.options_desc());
    let words = g.offered();
    g.choose(Choice::Number(5));
    assert_eq!(g.kind(), Some(DecisionKind::ChooseColor), "the new basic land type");
    assert_eq!(g.offered(), vec![Choice::Number(0), Choice::Number(2), Choice::Number(3), Choice::Number(4)], "another than Island");
    g.choose(Choice::Number(2));
    g.drive_until(|g| g.stack().is_empty() && at_priority(g));
    words
}

fn text_scenario() -> Scenario {
    Scenario::new(CardDb::fish()).spec(|s| {
        s.shared_zones = true;
        s.auto_single = false;
    })
}

/// Mind Bend (CR 612) on the other player's Dandan: its "Island"s read "Swamp" - "When you control no Swamps,
/// sacrifice Dandan" - and its controller, with Islands only, sacrifices it. The word offered is the one its text
/// has (or `PASS`: another word, no change).
#[test]
fn mind_bend_on_dandan_makes_it_need_swamps_and_it_is_sacrificed() {
    let mut g = text_scenario()
        .battlefield(0, &["Island", "Island"])
        .hand(0, &["Mind Bend"])
        .battlefield(1, &[DANDAN, "Island", "Island"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let d = g.card(1, DANDAN, Zone::Battlefield);
    let words = bend_island_to_swamp(&mut g, 0, "Mind Bend", d);
    assert_eq!(words, vec![Choice::Pass, Choice::Number(5)]);
    assert_eq!(g.obj(d).zone, Zone::Graveyard, "its controller controls no Swamps");
}

/// Mind Bend on a basic Island: its type line's "Island" reads "Swamp" for as long as it is on the battlefield - a
/// Swamp, {T}: Add {B} (CR 305.6) - and the other player's Dandan, its last Island gone, is sacrificed.
#[test]
fn mind_bend_on_an_island_makes_it_a_swamp_for_good() {
    let db = CardDb::fish();
    let mut g = text_scenario()
        .battlefield(0, &["Island", "Island"])
        .hand(0, &["Mind Bend"])
        .battlefield(1, &[DANDAN, "Island"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let (island, swamp) = (db.subtype_id("Island").unwrap(), db.subtype_id("Swamp").unwrap());
    let d = g.card(1, DANDAN, Zone::Battlefield);
    let land = g.card(1, "Island", Zone::Battlefield);
    let words = bend_island_to_swamp(&mut g, 0, "Mind Bend", land);
    assert_eq!(words, vec![Choice::Pass, Choice::Number(5)]);
    let check = |g: &Game| {
        assert!(g.has_subtype(land, swamp) && !g.has_subtype(land, island), "a Swamp");
        assert_eq!(db.def(g.activated_home_pub(land, engine::db::AbilitySlot::Activated(0))).name, "Swamp", "{{T}}: Add {{B}}");
    };
    check(&g);
    assert_eq!(g.obj(d).zone, Zone::Graveyard, "Dandan: its controller controls no Islands");
    g.drive_until(|g| g.turn().active == 1 && g.turn().step == Step::Main1);
    check(&g);
}

/// Two Mind Bends: an Island of its own made a Swamp, then its own Dandan's text: "can't attack unless defending
/// player controls a Swamp", "when you control no Swamps, sacrifice". It keeps it (a Swamp), and can't attack the
/// other player, who controls Islands only (CR 508.1c).
#[test]
fn a_text_changed_dandan_reads_its_new_land_type() {
    let mut g = text_scenario()
        .battlefield(0, &[DANDAN, "Island", "Island", "Island"])
        .hand(0, &["Mind Bend", "Mind Bend"])
        .battlefield(1, &["Island", "Island"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let d = g.card(0, DANDAN, Zone::Battlefield);
    let land = g.card(0, "Island", Zone::Battlefield);
    bend_island_to_swamp(&mut g, 0, "Mind Bend", land);
    bend_island_to_swamp(&mut g, 0, "Mind Bend", d);
    assert_eq!(g.obj(d).zone, Zone::Battlefield, "it controls a Swamp");
    g.drive_until(|g| g.kind() == Some(DecisionKind::DeclareAttackers) || g.turn().step == Step::End);
    assert!(!(g.kind() == Some(DecisionKind::DeclareAttackers) && g.has_option(Choice::Card(d))), "no Swamp to attack into");
}

/// Crystal Spray: the text change lasts until end of turn - an Island a Swamp this turn, an Island again in the next -
/// and its caster draws a card.
#[test]
fn crystal_spray_changes_a_text_until_end_of_turn_and_draws() {
    let db = CardDb::fish();
    let mut g = text_scenario()
        .battlefield(0, &["Island"; 3])
        .hand(0, &["Crystal Spray"])
        .battlefield(1, &["Island", "Island"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let swamp = db.subtype_id("Swamp").unwrap();
    let land = g.card(1, "Island", Zone::Battlefield);
    bend_island_to_swamp(&mut g, 0, "Crystal Spray", land);
    assert!(g.has_subtype(land, swamp), "a Swamp this turn");
    assert_eq!(g.player(0).hand.len(), 1, "it drew a card");
    g.drive_until(|g| g.turn().active == 1 && g.turn().step == Step::Main1);
    assert!(!g.has_subtype(land, swamp), "an Island again");
}

/// Crystal Spray on a spell: no basic land type word a spell's text change would keep (a permanent spell's would not
/// follow it onto the battlefield, CR 400.7; the list's one colour word changes nothing, docs/shortcuts.md): no
/// question, and its caster draws.
#[test]
fn crystal_spray_on_a_spell_just_draws() {
    let mut g = text_scenario()
        .battlefield(0, &["Island", "Island"])
        .hand(0, &[DANDAN])
        .battlefield(1, &["Island"; 3])
        .hand(1, &["Crystal Spray"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let d = g.card(0, DANDAN, Zone::Hand);
    g.choose(Choice::Cast(d));
    drive_paying(&mut g, |g| at_priority(g) && g.to_move() == Some(1));
    let cs = g.card(1, "Crystal Spray", Zone::Hand);
    g.choose(Choice::Cast(cs));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    g.choose(g.tgt(d));
    drive_paying(&mut g, |g| g.kind() == Some(DecisionKind::ChooseMode) || g.stack().is_empty() && at_priority(g));
    assert_ne!(g.kind(), Some(DecisionKind::ChooseMode), "no word to change");
    assert_eq!(g.obj(d).zone, Zone::Battlefield, "Dandan resolves");
    assert_eq!(g.player(1).hand.len(), 1, "it drew a card");
}

/// The heuristic's Mind Bend (Forgetful Fish): cast in its upkeep or draw step (T1 of heuristic review 2) or main
/// phase while the opponent has a Dandan, at that Dandan; not in the opponent's turn, nor without their Dandan.
#[test]
fn the_fish_heuristic_mind_bends_the_opponents_dandan_in_its_upkeep_or_main_phase() {
    let scen = |theirs: &[&str], step: Step, active: u8| {
        text_scenario()
            .battlefield(0, &["Island", "Island"])
            .hand(0, &["Mind Bend"])
            .battlefield(1, theirs)
            .library(0, &["Island"; 6])
            .at(step, active)
            .start()
    };
    let g = scen(&[DANDAN, "Island"], Step::Upkeep, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Mind Bend", Zone::Hand)), "in its upkeep");
    let g = scen(&["Island", "Island"], Step::Upkeep, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "no Dandan to kill");
    let mut g = scen(&[DANDAN, "Island"], Step::Upkeep, 1);
    let mb = g.card(0, "Mind Bend", Zone::Hand);
    g.pass_until(|g| g.has_option(Choice::Cast(mb)));
    assert_eq!(heuristic_choice(&g), Choice::Pass, "not in the opponent's upkeep");
}

/// The heuristic's Mind Bend target (Forgetful Fish): the opponent's Dandan.
#[test]
fn the_fish_heuristic_mind_bends_the_opponents_dandan() {
    let mut g = text_scenario()
        .battlefield(0, &[DANDAN, "Island", "Island"])
        .hand(0, &["Mind Bend"])
        .battlefield(1, &[DANDAN, "Island", "Island"])
        .library(0, &["Island"; 6])
        .at(Step::Main1, 0)
        .start();
    let mb = g.card(0, "Mind Bend", Zone::Hand);
    assert_eq!(heuristic_choice(&g), Choice::Cast(mb));
    g.choose(Choice::Cast(mb));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    let theirs = g.card(1, DANDAN, Zone::Battlefield);
    assert_eq!(heuristic_choice(&g), g.tgt(theirs), "{:?}", g.options_desc());
}

/// The heuristic's Unsubstantiate in Forgetful Fish (H3 of the heuristic review): the opponent's creature, in its own
/// upkeep (a Memory Lapse on it puts it back on top for its own draw) or at the opponent's end step; not in the
/// opponent's main phase, and not without a creature to bounce.
#[test]
fn the_fish_heuristic_unsubstantiates_in_its_upkeep_or_at_their_end_step() {
    let scen = |theirs: &[&str], step: Step, active: u8| {
        text_scenario()
            .battlefield(0, &["Island", "Island"])
            .hand(0, &["Unsubstantiate"])
            .battlefield(1, theirs)
            .library(0, &["Island"; 6])
            .at(step, active)
            .start()
    };
    let g = scen(&[DANDAN, "Island"], Step::Upkeep, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Unsubstantiate", Zone::Hand)), "in its upkeep");
    let g = scen(&["Island"], Step::Upkeep, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "no creature to bounce");
    for (step, want) in [(Step::Main1, false), (Step::End, true)] {
        let mut g = scen(&[DANDAN, "Island"], step, 1);
        let un = g.card(0, "Unsubstantiate", Zone::Hand);
        g.pass_until(|g| g.has_option(Choice::Cast(un)));
        assert_eq!(heuristic_choice(&g), if want { Choice::Cast(un) } else { Choice::Pass }, "{step:?} of the opponent");
    }
}

/// The heuristic's Memory Lapse in Forgetful Fish (H4): on the opponent's turn it counters any spell (it draws next);
/// on its own turn only a threat - a creature spell, or one aimed at its permanents or spells - not card draw, which
/// would go on top of the shared library for the opponent's draw.
#[test]
fn the_fish_heuristic_lapses_only_threats_on_its_own_turn() {
    let lapse = |active: u8, theirs: &str| {
        let mut g = text_scenario()
            .battlefield(0, &[DANDAN, "Island", "Island"])
            .hand(0, &["Memory Lapse"])
            .battlefield(1, &["Island", "Island"])
            .hand(1, &[theirs])
            .library(0, &["Island"; 10])
            .at(Step::Main1, active)
            .start();
        let (ml, c) = (g.card(0, "Memory Lapse", Zone::Hand), g.card(1, theirs, Zone::Hand));
        g.pass_until(|g| g.has_option(Choice::Cast(c)));
        g.choose(Choice::Cast(c));
        if theirs == "Unsubstantiate" {
            g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
            let d = g.card(0, DANDAN, Zone::Battlefield);
            g.choose(g.tgt(d));
        }
        drive_paying(&mut g, |g| !g.stack().is_empty() && at_priority(g));
        g.pass_until(|g| g.has_option(Choice::Cast(ml)));
        heuristic_choice(&g) == Choice::Cast(ml)
    };
    assert!(lapse(1, "Brainstorm"), "the opponent's turn: any spell");
    assert!(!lapse(0, "Brainstorm"), "its own turn: card draw is let through");
    assert!(lapse(0, "Unsubstantiate"), "its own turn: a spell aimed at its Dandan");
}

/// The heuristic's Vision Charm in Forgetful Fish (N1): a Dandan wipe - its second mode, Islands become Plains - while
/// the opponent controls more Dandans than it does; otherwise held (its mill hurts both players alike).
#[test]
fn the_fish_heuristic_vision_charms_away_more_dandans_than_it_loses() {
    let scen = |mine: &[&str]| {
        text_scenario()
            .battlefield(0, mine)
            .hand(0, &["Vision Charm"])
            .battlefield(1, &[DANDAN, DANDAN, "Island", "Island"])
            .library(0, &["Island"; 6])
            .at(Step::Main1, 0)
            .start()
    };
    let g = scen(&[DANDAN, DANDAN, "Island", "Island"]);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "as many Dandans as theirs: held");
    let mut g = scen(&[DANDAN, "Island", "Island"]);
    let vc = g.card(0, "Vision Charm", Zone::Hand);
    assert_eq!(heuristic_choice(&g), Choice::Cast(vc));
    g.choose(Choice::Cast(vc));
    g.drive_until(|g| g.kind() == Some(DecisionKind::ChooseMode));
    assert_eq!(heuristic_choice(&g), Choice::Number(1), "the land types: {:?}", g.options_desc());
    g.choose(Choice::Number(1));
    drive_paying(&mut g, |g| g.kind() == Some(DecisionKind::ChooseMode));
    assert_eq!(heuristic_choice(&g), Choice::Number(5), "Island: {:?}", g.options_desc());
    g.choose(Choice::Number(5));
    assert_eq!(g.kind(), Some(DecisionKind::ChooseColor));
    assert_eq!(heuristic_choice(&g), Choice::Number(0), "Plains, not Island");
    g.choose(Choice::Number(0));
    // (The heuristic answers the rest: both players' sacrifice triggers, their order, priority.)
    for _ in 0..50 {
        if !g.battlefield().iter().any(|&c| g.name(c) == DANDAN) || g.turn().step == Step::End {
            break;
        }
        let c = heuristic_choice(&g);
        g.choose(c);
    }
    assert!(!g.battlefield().iter().any(|&c| g.name(c) == DANDAN), "every Dandan sacrificed");
}

/// The heuristic's Metamorphose in Forgetful Fish (N2): the opponent's creature goes on top of the shared library, so
/// it casts it when it draws next - at the opponent's end step or in its own upkeep - not in its main phase, where the
/// opponent would draw the card back.
#[test]
fn the_fish_heuristic_metamorphoses_when_it_draws_next() {
    let scen = |step: Step, active: u8| {
        text_scenario()
            .battlefield(0, &["Island", "Island", "Island"])
            .hand(0, &["Metamorphose"])
            .battlefield(1, &[DANDAN, "Island", "Island"])
            .library(0, &["Island"; 6])
            .at(step, active)
            .start()
    };
    let g = scen(Step::Main1, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "not in its main phase");
    let g = scen(Step::Upkeep, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Metamorphose", Zone::Hand)), "in its upkeep");
    let mut g = scen(Step::End, 1);
    let m = g.card(0, "Metamorphose", Zone::Hand);
    g.pass_until(|g| g.has_option(Choice::Cast(m)));
    assert_eq!(heuristic_choice(&g), Choice::Cast(m), "at the opponent's end step");
}

/// The heuristic's Ray of Command in Forgetful Fish. It was never cast: its first op untaps the target, which the bot
/// read as help, and the card targets the opponent's creatures only. Now: in its own upkeep or first main phase while
/// the opponent has a creature, at an untapped one (a blocker taken, an attacker gained); in the opponent's
/// declare-attackers step at an attacker (out of combat, back tapped); held in its second main phase, at the
/// opponent's end step, and with nothing to steal.
#[test]
fn the_fish_heuristic_rays_a_blocker_on_its_turn_or_an_attacker_on_theirs() {
    let scen = |theirs: &[&str], step: Step, active: u8| {
        text_scenario()
            .battlefield(0, &["Island"; 4])
            .hand(0, &["Ray of Command"])
            .battlefield(1, theirs)
            .library(0, &["Island"; 10])
            .at(step, active)
            .start()
    };
    let ray = |g: &Game| g.card(0, "Ray of Command", Zone::Hand);
    for step in [Step::Upkeep, Step::Main1] {
        let mut g = scen(&[DANDAN, DANDAN, "Island"], step, 0);
        let tapped = g.card(1, DANDAN, Zone::Battlefield);
        g.set_tapped(tapped, true);
        let r = ray(&g);
        assert_eq!(heuristic_choice(&g), Choice::Cast(r), "{step:?}: {:?}", g.options_desc());
        g.choose(Choice::Cast(r));
        g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
        let blocker = g.permanents_of(1).find(|&c| g.name(c) == DANDAN && !g.obj(c).tapped).unwrap();
        assert_eq!(heuristic_choice(&g), g.tgt(blocker), "the untapped Dandan: {:?}", g.options_desc());
    }
    let g = scen(&["Island"], Step::Upkeep, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "nothing to steal");
    let g = scen(&[DANDAN, "Island"], Step::Main2, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "after combat");
    let mut g = scen(&[DANDAN, "Island"], Step::End, 1);
    let r = ray(&g);
    g.pass_until(|g| g.has_option(Choice::Cast(r)));
    assert_eq!(heuristic_choice(&g), Choice::Pass, "the opponent's end step");
    // The opponent attacks with one of its two Dandans: Ray of Command at the attacker.
    let mut g = scen(&[DANDAN, DANDAN, "Island"], Step::Main1, 1);
    let r = ray(&g);
    g.drive_until(|g| g.kind() == Some(DecisionKind::DeclareAttackers));
    let attacker = g.card(1, DANDAN, Zone::Battlefield);
    g.choose(Choice::Card(attacker));
    if g.kind() == Some(DecisionKind::DeclareAttackers) {
        g.choose(Choice::Pass);
    }
    assert!(g.obj(attacker).attacking);
    g.pass_until(|g| g.has_option(Choice::Cast(r)));
    assert_eq!((g.turn().step, g.to_move()), (Step::DeclareAttackers, Some(0)));
    assert_eq!(heuristic_choice(&g), Choice::Cast(r), "at the attacker: {:?}", g.options_desc());
    g.choose(Choice::Cast(r));
    g.drive_until(|g| g.kind() == Some(DecisionKind::Target));
    assert_eq!(heuristic_choice(&g), g.tgt(attacker), "the attacking Dandan: {:?}", g.options_desc());
}

/// The heuristic never draws from an empty shared library in Forgetful Fish (E1 of heuristic review 2; a draw from an
/// empty library loses, CR 704.5b): no card draw that takes more cards than the library holds, nor its last card when
/// it draws next itself - at the opponent's end step its own draw step comes first. Accumulated Knowledge counts the
/// copies in the shared graveyard; Brainstorm draws three; cycling one.
#[test]
fn the_fish_heuristic_never_draws_from_an_empty_library() {
    let scen = |hand: &[&str], library: usize, graveyard: &[&str], step: Step, active: u8| {
        text_scenario()
            .battlefield(0, &["Island"; 5])
            .hand(0, hand)
            .graveyard(0, graveyard)
            .library(0, &vec!["Island"; library])
            .at(step, active)
            .start()
    };
    let at_their_end = |hand: &[&str], library: usize, graveyard: &[&str]| {
        let mut g = scen(hand, library, graveyard, Step::End, 1);
        g.pass_until(|g| g.to_move() == Some(0) && at_priority(g));
        assert_eq!(g.turn().step, Step::End);
        heuristic_choice(&g)
    };
    for (library, graveyard, cast) in [(1, &[][..], false), (2, &[][..], true), (2, &["Accumulated Knowledge"][..], false), (3, &["Accumulated Knowledge"][..], true)] {
        let c = at_their_end(&["Accumulated Knowledge"], library, graveyard);
        assert_eq!(matches!(c, Choice::Cast(_)), cast, "Accumulated Knowledge, {library} in the library, graveyard {graveyard:?}: {c:?}");
    }
    for (library, cast) in [(2, false), (3, true)] {
        let c = at_their_end(&["Brainstorm"], library, &[]);
        assert_eq!(matches!(c, Choice::Cast(_)), cast, "Brainstorm, {library} in the library: {c:?}");
    }
    // Flooded (five lands, two in hand): it cycles Lonely Sandbar at the opponent's end step - not its last card.
    for (library, cycles) in [(1, false), (2, true)] {
        let c = at_their_end(&["Lonely Sandbar", "Island"], library, &[]);
        assert_eq!(matches!(c, Choice::Ability(..)), cycles, "cycling, {library} in the library: {c:?}");
    }
    // Its own main phase, no land to play: it digs with Brainstorm - not with fewer than three cards left. The
    // opponent draws next there: the last card may go.
    let g = scen(&["Brainstorm"], 2, &[], Step::Main1, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "two cards left");
    let g = scen(&["Brainstorm"], 3, &[], Step::Main1, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Brainstorm", Zone::Hand)), "three cards left");
}

/// The heuristic's Memory Lapse puts the countered card on top of the shared library for whoever draws next (E2 of
/// heuristic review 2). In the opponent's upkeep, where they draw next: a threat only, and nothing at all while the
/// library is empty - the card would save them from drawing from it (CR 704.5b) - unless their spell puts a card on
/// top itself (Metamorphose on its Dandan). In its own upkeep it draws next: any spell.
#[test]
fn the_fish_heuristic_lapses_nothing_into_the_opponents_draw() {
    let lapse = |active: u8, theirs: &str, library: usize| {
        let mut g = text_scenario()
            .battlefield(0, &[DANDAN, "Island", "Island"])
            .hand(0, &["Memory Lapse"])
            .battlefield(1, &["Island", "Island", "Island"])
            .hand(1, &[theirs])
            .library(0, &vec!["Island"; library])
            .at(Step::Upkeep, active)
            .start();
        let (ml, c) = (g.card(0, "Memory Lapse", Zone::Hand), g.card(1, theirs, Zone::Hand));
        g.pass_until(|g| g.has_option(Choice::Cast(c)));
        g.choose(Choice::Cast(c));
        if g.kind() == Some(DecisionKind::Target) {
            let d = g.card(0, DANDAN, Zone::Battlefield);
            g.choose(g.tgt(d));
        }
        drive_paying(&mut g, |g| !g.stack().is_empty() && at_priority(g));
        g.pass_until(|g| g.has_option(Choice::Cast(ml)));
        assert_eq!(g.turn().step, Step::Upkeep);
        heuristic_choice(&g) == Choice::Cast(ml)
    };
    assert!(!lapse(1, "Brainstorm", 10), "their upkeep: card draw is let through");
    assert!(lapse(1, "Unsubstantiate", 10), "their upkeep: a spell aimed at its Dandan");
    assert!(!lapse(1, "Unsubstantiate", 0), "their upkeep, the library empty: the card would save them");
    assert!(lapse(1, "Metamorphose", 0), "their upkeep, the library empty: their spell puts a card on top anyway");
    assert!(lapse(0, "Brainstorm", 10), "its own upkeep: any spell, it draws the card");
}

/// The heuristic survives its own draw from an empty shared library (E3 of heuristic review 2): in its upkeep it puts
/// a card on top - Metamorphose on the opponent's permanent, else its cheapest other instant and then Memory Lapse on
/// it (with the mana for both) - and draws that card.
#[test]
fn the_fish_heuristic_puts_a_card_on_top_before_drawing_from_an_empty_library() {
    let scen = |hand: &[&str], lands: usize, library: usize| {
        text_scenario()
            .battlefield(0, &vec!["Island"; lands])
            .hand(0, hand)
            .battlefield(1, &["Island", "Island"])
            .library(0, &vec!["Island"; library])
            .at(Step::Upkeep, 0)
            .start()
    };
    // (The heuristic plays player 0 through its upkeep, the opponent passes; then its draw.)
    let play_upkeep = |g: &mut Game| {
        for _ in 0..60 {
            if g.is_over() || g.turn().step != Step::Upkeep {
                break;
            }
            let offered = g.offered();
            let c = if g.to_move() == Some(0) {
                heuristic_choice(g)
            } else if offered.contains(&Choice::Pass) {
                Choice::Pass
            } else {
                offered[0]
            };
            g.choose(c);
        }
        g.drive_until(|g| g.turn().step == Step::Main1);
    };
    let mut g = scen(&["Metamorphose"], 3, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Metamorphose", Zone::Hand)));
    play_upkeep(&mut g);
    assert!(!g.is_over(), "{:?}", g.outcome());
    assert!(g.player(0).hand.iter().any(|&c| g.name(c) == "Island"), "it drew the opponent's Island");
    let mut g = scen(&["Mind Bend", "Memory Lapse"], 3, 0);
    assert_eq!(heuristic_choice(&g), Choice::Cast(g.card(0, "Mind Bend", Zone::Hand)));
    play_upkeep(&mut g);
    assert!(!g.is_over(), "{:?}", g.outcome());
    let hand: Vec<&str> = g.player(0).hand.iter().map(|&c| g.name(c)).collect();
    assert_eq!(hand, ["Mind Bend"], "Mind Bend countered onto the library, then drawn");
    let g = scen(&["Mind Bend", "Memory Lapse"], 2, 0);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "no mana for both");
    let g = scen(&["Mind Bend", "Memory Lapse"], 3, 4);
    assert_eq!(heuristic_choice(&g), Choice::Pass, "cards in the library: nothing to do");
}

/// The heuristic's land drop in Forgetful Fish (L1 of heuristic review 2): the lands that enter tapped and do something
/// before an Island - Izzet Boilerworks (with another land to return), then Temple of Epiphany - and Svyelunite Temple
/// after one; an Island first when its mana casts Dandan this turn.
#[test]
fn the_fish_heuristic_plays_a_tapped_land_first_unless_it_needs_the_mana() {
    let play = |board: &[&str], hand: &[&str]| {
        let g = text_scenario()
            .battlefield(0, board)
            .hand(0, hand)
            .library(0, &["Island"; 10])
            .at(Step::Main1, 0)
            .start();
        match heuristic_choice(&g) {
            Choice::Play(c) => g.name(c),
            c => panic!("no land played: {c:?}"),
        }
    };
    assert_eq!(play(&["Island"], &["Island", "Temple of Epiphany"]), "Temple of Epiphany");
    assert_eq!(play(&["Island"], &["Island", "Temple of Epiphany", "Izzet Boilerworks"]), "Izzet Boilerworks");
    assert_eq!(play(&[], &["Island", "Izzet Boilerworks"]), "Island", "no land for the Boilerworks to return");
    assert_eq!(play(&["Island"], &["Island", "Lonely Sandbar", DANDAN]), "Island", "Dandan needs its mana now");
    assert_eq!(play(&["Island", "Island"], &["Island", "Lonely Sandbar", DANDAN]), "Lonely Sandbar", "Dandan cast anyway");
    assert_eq!(play(&["Island"], &["Island", "Svyelunite Temple"]), "Island");
}
