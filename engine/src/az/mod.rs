//! The zero-core game `mtg` (ENGINE.md 21): one match of Magic between two
//! players with 40-card decks of supported cards, as a
//! `zero_search::SearchGame`: one game (`"format": "bo1"`, the default) or
//! a best-of-three with sideboarding (`"bo3"`, ENGINE.md 36: `matches.rs`).
//!
//! * Decisions are the engine's (`pending_decision`); actions are its
//!   decision-relative ids (`NUM_ACTIONS` = 1024, ENGINE.md 11).
//! * `step` = `Game::apply` with its chance keys (ENGINE.md 10);
//!   `force_chance` replays a key in another world; `determinize` resamples
//!   what the viewer does not know.
//! * `result`: 1 / 0, a draw (including the turn cap) 0.5 each (a match:
//!   by game wins); `margin`: the life difference / 20 in [-1, 1] (a match:
//!   mostly the game wins, ENGINE.md 36.6).
//! * `encode`: `encode.rs` (layout v6, 44,212 floats, no hidden information).
//! * Decks: `decks.rs` (random two-colour decks per game, or the fixed
//!   evaluation set, or given lists).
//! * Bots: `random` (zero-core) and `heuristic` (`bots.rs`).
//!
//! The game `team_draft` (DESIGN.md 2.3, ENGINE.md 41, 47): `draft.rs` (the
//! event, deckbuilding, the deferred terminal), `draft_encode.rs` (layout
//! `draft_v2`), `draft_bots.rs` (`consensus`, heuristic-played matches).

pub mod belief;
pub mod bots;
pub mod build;
pub mod constructed;
pub mod fish;
pub mod decks;
pub mod draft;
pub mod draft_bots;
pub mod draft_encode;
pub mod encode;
pub mod eoe;
pub mod game_log;
pub mod hidden_decks;
pub mod identity;
pub mod lab;
pub mod matches;
pub mod merge_key;
pub mod metagame;
pub mod pools;
pub mod sample;
pub mod sbtable;
pub mod sealed;
pub mod tail_encode;
pub mod tail_v8;
pub mod v8;

/// The compatibility game: `mtg` in layout v7, the game every run, checkpoint and record made before layout v8 names
/// `mtg` without a layout record (zero-core's game alias, ENGINE.md 236.9).
pub const NAME_V7: &str = "mtg_v7";
pub mod view;

use crate::db::CardDb;
use crate::game::{Game, GameSpec};
use crate::ids::DefId;
use crate::rng::Rng;
use serde_json::Value;
use zero_search::game::{Bot, Next, SearchGame, MAX_SEATS};

pub use decks::DeckGen;
pub use encode::NUM_FEATURES;
pub use matches::{Format, MatchState, Seat};

/// Where a game's decks come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeckMode {
    /// Two new random decks per game (`decks::generate`, from the game seed).
    Random,
    /// A pair of the fixed evaluation set (`decks::eval_pair`), chosen by the
    /// game seed.
    Eval,
    /// The same two decklists every game (seat 0, seat 1), and their
    /// sideboards (ENGINE.md 35).
    Lists(Vec<DefId>, Vec<DefId>),
    ListsWithSideboards([(Vec<DefId>, Vec<DefId>); 2]),
    /// A match of a team draft (DESIGN.md 2.3.6, ENGINE.md 45): each
    /// player's drafted deck and sideboard (the rest of its pool), its real
    /// first picks (hidden from the other player in best-of-three, ENGINE.md
    /// 36.11) and the cards it knows are elsewhere (its team saw them in the
    /// draft: they narrow its prior of the opponent's unseen first picks).
    Drafted(Box<[Seat; 2]>),
    /// A metagame (ENGINE.md 176, `metagame.rs`): each game's (match's) ordered pair of the spec's named 75s, drawn
    /// from its seed.
    Metagame(std::sync::Arc<metagame::Metagame>),
}

/// A share in (0, 1] of a spec (`MtgSpec::deck_tilt_ess`), compared by its bits (the spec is `Eq`).
#[derive(Clone, Copy, Debug)]
pub struct Share(pub f64);

impl PartialEq for Share {
    fn eq(&self, o: &Share) -> bool {
        self.0.to_bits() == o.0.to_bits()
    }
}

impl Eq for Share {}

/// The spec of the `mtg` game (JSON; every key optional):
///
/// ```json
/// {"max_turns": 60, "mulligans": true, "decks": "random", "lands": [16, 17],
///  "eval_decks": 16, "eval_seed": 1}
/// ```
///
/// `decks`: `"random"` (new decks per game from the game seed), `"eval"`
/// (one of the `eval_decks` pairs of the evaluation set `eval_seed`, chosen
/// by the game seed) or `{"p0": [names], "p1": [names]}`, optionally with
/// `"p0_sideboard"` / `"p1_sideboard"` lists (ENGINE.md 35; random and
/// evaluation decks have generated sideboards). `max_turns`: the game is a
/// draw after this many turns (both players' turns count). `chooser`: the
/// seat that chooses who takes the first turn (CR 103.1; default: chosen at
/// random each game). M8b (ENGINE.md 36): `format`: `"bo1"` (one game, the
/// default) or `"bo3"` (a best-of-three match with sideboarding); `pools`:
/// random and evaluation decks come from generated card pools of 45 cards
/// built into decks by the heuristic deckbuilder, the rest of the pool the
/// sideboard (`pools.rs`; default: true for `"bo3"`, false for `"bo1"`).
///
/// Drafted matches (M6 part 3, DESIGN.md 2.3.6, ENGINE.md 45): `decks` may
/// also hold `"p0_first_picks"` / `"p1_first_picks"` (the player's real first
/// picks, cards of its pool: hidden from the other player in best-of-three
/// as generated pools' are, ENGINE.md 36.11) and `"p0_elsewhere"` /
/// `"p1_elsewhere"` (the cards the player knows are elsewhere: its team saw
/// them in the draft and they are not in this opponent's pool; they leave
/// its prior of the opponent's unseen first picks); `"seed"` (top level) is
/// the match's seed (default: the driver's game seed), so a spec built from
/// a `team_draft` payload plays exactly the event's match. Without these
/// keys every spec is what it was (the behaviour digests are unchanged).
///
/// Constructed (ENGINE.md 54): `"constructed": true` plays fixed
/// decklists (`decks` lists, CR 100.2a: at least 60 cards, at most four of a
/// card but basic lands, a sideboard of at most 15, 100.4a, the four-card
/// limit over deck and sideboard together) with the card table of constructed
/// play (`CardDb::constructed`: the cube's cards and the legacy ones, Murktide
/// Regent, Prismari Charm), and never random, evaluation or drafted decks
/// (those are limited's). With `"format": "bo3"` (ENGINE.md 120) each
/// player's pool is exactly their 75 (`pN` the registered main of N >= 60
/// cards, `pN_sideboard` at most 15; ENGINE.md 272), every deck after sideboarding
/// N of it (one-for-one swaps); game 1 plays the mains (open), each later game's deck is hidden
/// from the other player within the public 75 (`hidden_decks::ConstructedPrior`).
///
/// Hidden decklists (ENGINE.md 102): `"hidden_decklists": true` (default false; best-of-one,
/// not with constructed, drafted or `start`) hides each player's deck from the other entirely
/// (EoE sealed: nobody sees the opponent's pool): `determinize` deals the opponent's whole unseen
/// deck from a prior (`hidden_decks.rs`: on this branch the table's `TablePrior`) conditioned on
/// what the viewer has seen, and no encoding shows what of their decklist they have not shown.
/// Without it every spec is what it was.
///
/// One episode per game (ENGINE.md 121): `"game_episodes": true` (best-of-three
/// only; default false) makes each game of the match its own zero-core
/// episode (`SearchGame::chained`): a game's end is terminal for the search
/// and for the labels, `next_episode` continues the match. Without it every
/// spec is what it was.
///
/// Post-sideboard games only (ENGINE.md 130): `"start_game": 2` (default 1; a constructed
/// best-of-three with `game_episodes` only, not with `chooser`) starts every match at the
/// sideboarding before game 2, both decks the registered mains: game 1 is not played, its result
/// drawn from the match's seed (each seat wins it with probability 1/2, never a draw), and its
/// loser sideboards first and chooses play or draw for game 2 (CR 103.1) as in any match; game 3
/// follows when the game-1 loser wins game 2. `"keep_deck": [p, ...]` (a constructed
/// best-of-three only; default none): seat p keeps its deck at every sideboarding (`PASS`, its only
/// option there) - an evaluation yardstick, the other seat's knowledge and worlds unchanged (its
/// worlds deal p's sideboarding as any player's). `"keep_known": true` (with `keep_deck`; default
/// false; ENGINE.md 141): the other seat's worlds know the keepers keep - a keeper's deck there is
/// its real one, the registered main, never dealt, and it keeps in them too (the yardstick's informed
/// arm: its search plays against the deck the keeper plays). Without the keys every spec is what it was.
///
/// Dealt decks (ENGINE.md 154): `"dealt_decks": {"p": p, "swaps": [lo, hi]}` (a constructed best-of-three only,
/// not with `keep_deck`; p in (0, 1], 0 <= lo <= hi <= each seat's sideboard size): with probability p a match has
/// one dealt seat, each seat 1/2 (`matches::dealt_seat`, a stream of the match's seed of its own), whose 60 at each
/// of its sideboardings is dealt from its 75 - uniform over the swap counts lo..=hi, then uniform over the 60s with
/// that count (`ConstructedPrior::dealt`), each game's deal independent - with no sideboarding decision of its own.
/// Public (both players know which seat is dealt: `encode::g6::DEALT`); the other player's worlds deal that seat's
/// 60s from the same restricted prior, untilted. A self-play setting: the evaluation spec drops it (`eval_json`).
/// Without the key every spec is what it was. `"per_seat": true` (ENGINE.md 168.1; default false): each seat is
/// dealt independently with probability p (`matches::dealt_seats`), so a match has none, one or two dealt seats; with
/// two, nobody decides at a sideboarding and seat 1's deals come from a stream of their own. `"around": "table"`
/// (ENGINE.md 261; default `"main"`, the deal above): each deal's swaps are counted from the 60 the dealt seat's choice
/// table picks for the deal's context (the next game, whether it sideboards first, its game wins less the other's,
/// whether the other seat is dealt) instead of the main - the main for a seat without a table; any other value refused.
///
/// Sideboarding by a choice table (ENGINE.md 168.3): `"sideboard_table": {"version": name, "list": [[name, copies],
/// ...], "choices": [[game, first, lead, opp_dealt, [copies per list entry]], ...]}` (a constructed best-of-three
/// only): every seat whose 75 is the table's list sideboards, when it is not dealt, to the table's 60 for its context
/// - the next game (2 or 3), whether it sideboards first, its game wins less the other's (-1, 0, 1), whether the other
/// seat is dealt - as a teacher decision (zero-core `SearchGame::teacher_policy`): the canonical path's next action,
/// played without a search and recorded as the policy target. The table names all 24 contexts. A self-play setting:
/// the evaluation spec drops it.
///
/// One choice table per deck (ENGINE.md 240): `"decks": {..., "p0_table": table, "p1_table": table}` (a constructed
/// best-of-three; not with `"sideboard_table"` or `keep_deck`): seat p sideboards by its own table, whose list must be
/// exactly seat p's 75 - two different 75s each with its deck's table; in a metagame a deck entry's `"table"` (below).
/// A self-play setting: the evaluation spec drops them.
///
/// Thompson-sampled plans (ENGINE.md 274): any of these tables may carry `"explore": {"share": e, "members":
/// [choices, ...]}` - each seat of the table draws its plan for the match from the match's seed (a member with
/// probability e, uniform; else the table's own choices) and its teacher decisions play that plan (`sbtable.rs`).
///
/// A metagame (ENGINE.md 176, `metagame.rs`): `"metagame": {"decks": [{"name", "main", "sideboard"}, ...], "weights":
/// [[...], ...]}` (with `"constructed": true`, instead of `decks`) plays, in each game (a best-of-three: each match), the
/// ordered pair (p0's 75, p1's 75) drawn from that game's seed - uniform over the n x n pairs, or by the optional integer
/// weights (row p0's deck, column p1's) - exactly the game of the same seed whose `decks` are that pair's lists. Best-of-one
/// or constructed best-of-three; refused with `decks`, `seed`, `start`, `build`, `sealed`, `pools`, `hidden_decklists`,
/// `sideboard_table`, `keep_deck`, `keep_known`, and `start_game` 2 unless every pair of positive weight is a
/// mirror. `MatchState::pairing` names the game's pair (the game log, `record_setup`, the spectator view). Without the key
/// every spec is what it was. In best-of-three (ENGINE.md 240) `"dealt_decks"` deals each seat from its own 75 and a deck
/// entry's `"table"` is played by whichever seat plays that deck; `Metagame::pair_json` passes both through, so a
/// metagame game stays exactly its pairing's fixed game.
///
/// The forced find (ENGINE.md 180, `forced_find.rs`): `"forced_find": {"spell": "Doomsday", "card": "Thassa's Oracle",
/// "p": p, "unless_in_hand": true}` (constructed decklists or a metagame; some deck's main must hold both - in best-of-three
/// some deck's 75, ENGINE.md 240; the spell's resolution must search a library and graveyard for a pile): with probability
/// p per resolution - a draw from the game's seed and the resolution's index, the same in every world (each game of a
/// best-of-three match its own seed: its own draws) - the pile's last pick is the card when none was chosen, unless one is
/// in the caster's hand or none can be found. A self-play training aid, never encoded; the evaluation spec drops it
/// (`eval_json`). With p 0 it changes nothing; without the key every spec is what it was.
///
/// `"log": true` keeps each game's log (`GameSpec::log`) for the spectator view
/// (`view.rs`, the replay recorder); it changes nothing else.
///
/// The position lab (ENGINE.md 76): `"start"` starts every game at a spot of another game of
/// this spec (its seed and actions), the hidden cards dealt again, the decider's first moves
/// forced (`lab.rs`); best-of-one only, not with `"seed"`. Without it every game is what it was.
///
/// Sealed (ENGINE.md 101, `sealed/`): `"sealed": {"set": "eoe", "collation": "arena" | "paper",
/// "boosters": 6, "builder": {...}, "p0": ..., "p1": ...}` plays best-of-one on the Edge of
/// Eternities card table (`CardDb::eoe`): each game generates a pool per player from its seed
/// (the collation's six Play Boosters), builds both decks with the randomised builder (40 cards,
/// the rest of the pool the sideboard) and plays them with open decklists; `"decks": "eval"` takes
/// the pools and builds of evaluation pair `split64(seed) % eval_decks` of `eval_seed` instead.
/// `p0` / `p1` give a seat a pool (`{"pool": [names]}`, built every game) or a build (`{"deck":
/// [...], "sideboard": [...]}`, played as it is; with `"order": "given"` its library before the
/// setup shuffle is the list in that order, the paired deck comparison's slots, ENGINE.md 104).
/// Best-of-one only; not with `constructed`, `pools`, `lands` (the builder has its own) or
/// decklists. Without the key every spec is what it was.
///
/// A described position (ENGINE.md 95): `"build"` starts every game at the position it describes from
/// one seat's view (`build.rs`: the zones by card name, the stack, the turn, the decision), the
/// decklists partitioned over it and what that seat cannot see dealt from the deal seed; best-of-one
/// only, not with `"start"` or `"seed"`. `"describe": true` makes `export_state` carry `describe`, each
/// seat's description of the current position (`build::describe`; an `{"error": ...}` where the schema
/// does not reach). Without them every game is what it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MtgSpec {
    pub max_turns: u32,
    pub mulligans: bool,
    pub decks: DeckMode,
    pub gen: DeckGen,
    pub eval_decks: u32,
    pub eval_seed: u64,
    pub chooser: Option<u8>,
    pub format: Format,
    pub pools: bool,
    pub seed: Option<u64>,
    /// Constructed decklists and their card table (ENGINE.md 54).
    pub constructed: bool,
    /// Forgetful Fish (ENGINE.md 281): `"fish": true` plays the Fish card
    /// table (`CardDb::fish`) with one shared library and graveyard
    /// (`GameSpec::shared_zones`): `decks.p0` is the shared library's list,
    /// `decks.p1` empty. Best-of-one only; not with `constructed`, `sealed`,
    /// `pools`, `metagame`, `hidden_decklists`, `start` or `build`.
    pub fish: bool,
    /// The free mulligan's land bounds (`GameSpec::free_mulligan`): with
    /// `fish`, `[2, 5]` unless the spec says `"free_mulligan": [lo, hi]` or
    /// `null` (none).
    pub free_mulligan: Option<(u8, u8)>,
    /// Keep the games' log (`GameSpec::log`): the replay recorder's games, for the viewer's
    /// play-by-play (`view.rs`). Off in self-play and evaluation (it costs a clone per log line).
    pub log: bool,
    /// The position lab's start (ENGINE.md 76, `lab.rs`): games begin at this spot.
    pub start: Option<std::sync::Arc<lab::Start>>,
    /// Hidden decklists (ENGINE.md 102).
    pub hidden_decklists: bool,
    /// Hidden decklists' K-sample deal (ENGINE.md 102.8): the prior's K decks per request, one
    /// picked per deal (`"deal_samples"`, default 32; 0 = sample the prior at every deal).
    pub deal_samples: usize,
    /// The deck tilt's effective-sample-size floor, a share of the K decks in (0, 1] (ENGINE.md 106.1;
    /// `"deck_tilt_ess"`, default `hidden_decks::DECK_TILT_ESS` 0.5). Read only by a deck-tilted deal.
    pub deck_tilt_ess: Share,
    /// Sealed play (ENGINE.md 101): the pools, the builder and the seats; None for every other spec.
    pub sealed: Option<sealed::Shared>,
    /// One zero-core episode per game of a best-of-three match (ENGINE.md 121).
    pub game_episodes: bool,
    /// The first game played (ENGINE.md 130): 1, or 2 - a constructed best-of-three's matches start
    /// at the sideboarding before game 2, game 1's result drawn from the match's seed.
    pub start_game: u8,
    /// The seats that keep their deck at every sideboarding (ENGINE.md 130; an evaluation yardstick).
    pub keep_deck: [bool; 2],
    /// Dealt decks (ENGINE.md 154): the share of matches with a dealt seat and the dealt 60s' swap range.
    pub dealt_decks: Option<DealtDecks>,
    /// Sideboarding by a choice table (ENGINE.md 168.3): the 24 contexts' 60s of the table's 75.
    pub sideboard_table: Option<std::sync::Arc<sbtable::SideboardTable>>,
    /// Each seat's own choice table (ENGINE.md 240, `decks.p0_table` / `decks.p1_table`; its list the seat's 75). A
    /// metagame's tables are its decks' (`metagame::MetaDeck::table`).
    pub seat_tables: [Option<std::sync::Arc<sbtable::SideboardTable>>; 2],
    /// The other seat's worlds know the `keep_deck` seats keep (ENGINE.md 141): a keeper's deck is its
    /// real one there, never dealt.
    pub keep_known: bool,
    /// A described position (ENGINE.md 95, `build.rs`): games begin there.
    pub build: Option<std::sync::Arc<build::Build>>,
    /// `export_state` carries each seat's description of the position (`build::describe`).
    pub describe: bool,
    /// The forced find (ENGINE.md 180, `forced_find.rs`): a self-play training aid; every game's `GameSpec`.
    pub forced_find: Option<crate::forced_find::ForcedFind>,
}

/// The spec's `"forced_find"` (ENGINE.md 180): `{"spell": name, "card": name, "p": share, "unless_in_hand": bool}` - with
/// probability p (in [0, 1]) a resolving `spell`'s pile search must find a `card` (its last pick, when none was chosen),
/// unless one is in the caster's hand (`unless_in_hand`, default true) or none can be found. Checked against the decks
/// after every key is read (`check_forced_find`).
fn parse_forced_find(x: &Value, db: &CardDb) -> Result<crate::forced_find::ForcedFind, String> {
    const WHY: &str = "(ENGINE.md 180: {\"spell\": name, \"card\": name, \"p\": share, \"unless_in_hand\": bool})";
    let o = x.as_object().ok_or_else(|| format!("mtg spec: forced_find must be an object {WHY}"))?;
    if let Some(k) = o.keys().find(|k| !matches!(k.as_str(), "spell" | "card" | "p" | "unless_in_hand")) {
        return Err(format!("mtg spec: unknown forced_find key {k:?} (spell, card, p, unless_in_hand)"));
    }
    let name = |k: &str| -> Result<DefId, String> {
        let n = o.get(k).and_then(|v| v.as_str()).ok_or_else(|| format!("mtg spec: forced_find.{k} must be a card name {WHY}"))?;
        db.expect_id(n).map_err(|e| format!("mtg spec: forced_find.{k}: {e}"))
    };
    let (spell, card) = (name("spell")?, name("card")?);
    let p = o
        .get("p")
        .and_then(|v| v.as_f64())
        .filter(|p| (0.0..=1.0).contains(p))
        .ok_or_else(|| format!("mtg spec: forced_find.p must be a number in [0, 1] (the share of the spell's resolutions forced) {WHY}"))?;
    let unless_in_hand = match o.get("unless_in_hand") {
        None => true,
        Some(v) => v.as_bool().ok_or("mtg spec: forced_find.unless_in_hand must be a boolean (ENGINE.md 180)")?,
    };
    // (The spell's resolution must search a library and graveyard for a pile - the only search the forced find
    // knows: `DdA::PileFromGraveyard` then `DdA::PileFromLibrary`, ENGINE.md 124.1.)
    if !crate::doomsday_a::searches_a_pile(db.def(spell)) {
        return Err(format!(
            "mtg spec: forced_find.spell {}: its resolution does not search a library and graveyard for a pile (the forced find's only search, Doomsday's; ENGINE.md 180)",
            db.def(spell).name
        ));
    }
    if spell == card {
        return Err("mtg spec: forced_find.spell and forced_find.card are the same card (ENGINE.md 180)".into());
    }
    Ok(crate::forced_find::ForcedFind::new(spell, card, p, unless_in_hand))
}

/// The spec's `"dealt_decks"` (ENGINE.md 154): `p`, the share of matches with one dealt seat (in (0, 1]), and
/// `swaps`, the dealt 60s' range of swaps against the registered main (inclusive; within each seat's sideboard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DealtDecks {
    pub p: Share,
    pub swaps: (u8, u8),
    /// Each seat dealt independently with probability `p` (ENGINE.md 168.1); false: one dealt seat with probability
    /// `p`, each seat 1/2 (ENGINE.md 154).
    pub per_seat: bool,
    /// What a dealt 60 is dealt around (ENGINE.md 261, `"around"`; default `Main`: ENGINE.md 154's deal, unchanged).
    pub around: DealtAround,
}

/// The base a dealt 60's swaps are counted from (ENGINE.md 261, the spec's `dealt_decks.around`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DealtAround {
    /// `"main"` (the default): the registered main (ENGINE.md 154, 168.1).
    #[default]
    Main,
    /// `"table"`: the 60 the seat's choice table picks for the deal's context (the next game, whether the dealt seat
    /// sideboards first, its game wins less the other's, whether the other seat is dealt - `table_action`'s context,
    /// ENGINE.md 168.3, 240); the main for a seat without a table.
    Table,
}

impl DealtDecks {
    /// `{"p": p, "swaps": [lo, hi]}`: p in (0, 1], 0 <= lo <= hi <= 15 (a constructed sideboard's most; the spec
    /// checks each seat's own sideboard), optional `"per_seat"` (a boolean) and `"around"` (`"main"` or `"table"`), no
    /// other key.
    fn parse(x: &Value) -> Result<DealtDecks, String> {
        let o = x.as_object().ok_or("mtg spec: dealt_decks must be {\"p\": share, \"swaps\": [lo, hi]} (ENGINE.md 154)")?;
        if let Some(k) = o.keys().find(|k| !matches!(k.as_str(), "p" | "swaps" | "per_seat" | "around")) {
            return Err(format!("mtg spec: unknown dealt_decks key {k:?} (p, swaps, per_seat, around)"));
        }
        let per_seat = match o.get("per_seat") {
            None => false,
            Some(v) => v.as_bool().ok_or("mtg spec: dealt_decks.per_seat must be a boolean (ENGINE.md 168.1)")?,
        };
        let around = match o.get("around") {
            None => DealtAround::Main,
            Some(v) => match v.as_str() {
                Some("main") => DealtAround::Main,
                Some("table") => DealtAround::Table,
                _ => return Err(format!("mtg spec: dealt_decks.around {v}: \"main\" (the registered main) or \"table\" (the seat's choice table's 60 for the context; ENGINE.md 261)")),
            },
        };
        let p = o
            .get("p")
            .and_then(|v| v.as_f64())
            .filter(|p| *p > 0.0 && *p <= 1.0)
            .ok_or("mtg spec: dealt_decks.p must be a number in (0, 1] (the share of matches with a dealt seat)")?;
        let a = o
            .get("swaps")
            .and_then(|v| v.as_array())
            .filter(|a| a.len() == 2)
            .ok_or("mtg spec: dealt_decks.swaps must be [lo, hi] (the dealt 60s' swaps, inclusive)")?;
        let most = constructed::MAX_SIDEBOARD as u64;
        let n = |v: &Value| v.as_u64().filter(|&n| n <= most);
        let (lo, hi) = match (n(&a[0]), n(&a[1])) {
            (Some(lo), Some(hi)) if lo <= hi => (lo as u8, hi as u8),
            _ => return Err(format!("mtg spec: dealt_decks.swaps {} must be [lo, hi] with 0 <= lo <= hi <= {most} (a sideboard's most)", Value::Array(a.clone()))),
        };
        Ok(DealtDecks { p: Share(p), swaps: (lo, hi), per_seat, around })
    }
}

impl Default for MtgSpec {
    fn default() -> Self {
        MtgSpec {
            max_turns: 60,
            mulligans: true,
            decks: DeckMode::Random,
            gen: DeckGen::default(),
            eval_decks: 16,
            eval_seed: 1,
            chooser: None,
            format: Format::Bo1,
            pools: false,
            seed: None,
            constructed: false,
            fish: false,
            free_mulligan: None,
            log: false,
            start: None,
            hidden_decklists: false,
            deal_samples: 32,
            deck_tilt_ess: Share(hidden_decks::DECK_TILT_ESS),
            sealed: None,
            game_episodes: false,
            start_game: 1,
            keep_deck: [false; 2],
            dealt_decks: None,
            sideboard_table: None,
            seat_tables: [None, None],
            keep_known: false,
            build: None,
            describe: false,
            forced_find: None,
        }
    }
}

/// Where the forced find can apply (ENGINE.md 180), refused loudly elsewhere: constructed self-play (open decklists or a
/// metagame; best-of-one, or a constructed best-of-three - ENGINE.md 240: each game of a match carries the option, its
/// draws from that game's own seed), not a lab start or a described position (analysis), and some deck holds both the
/// spell and the card (else it could never apply): its main in best-of-one, its 75 (main and sideboard) in best-of-three,
/// where a 60 of the 75 can board them in.
fn check_forced_find(s: &MtgSpec, ff: &crate::forced_find::ForcedFind, db: &CardDb) -> Result<(), String> {
    if !s.constructed {
        return Err("mtg spec: forced_find is for constructed decklists (\"constructed\": true; ENGINE.md 180)".into());
    }
    if s.start.is_some() || s.build.is_some() {
        return Err("mtg spec: forced_find is a self-play setting, not with a lab start or a described position (ENGINE.md 180)".into());
    }
    let bo3 = s.format == Format::Bo3;
    let decks: Vec<Vec<DefId>> = match &s.decks {
        DeckMode::Lists(a, b) => vec![a.clone(), b.clone()],
        DeckMode::ListsWithSideboards(p) => p.iter().map(|x| if bo3 { x.0.iter().chain(&x.1).copied().collect() } else { x.0.clone() }).collect(),
        DeckMode::Metagame(m) => m.decks.iter().map(|d| if bo3 { d.main.iter().chain(&d.sideboard).copied().collect() } else { d.main.clone() }).collect(),
        _ => Vec::new(),
    };
    if !decks.iter().any(|d| d.contains(&ff.spell) && d.contains(&ff.card)) {
        return Err(format!(
            "mtg spec: forced_find: no deck's {} holds both {} and {}: it could never apply (ENGINE.md 180)",
            if bo3 { "75" } else { "main" },
            db.def(ff.spell).name,
            db.def(ff.card).name
        ));
    }
    Ok(())
}

/// The keys of a spec's `decks` object: the lists, then a drafted match's
/// knowledge (any of the last four makes the match a drafted one).
const DECKS_KEYS: [&str; 8] =
    ["p0", "p1", "p0_sideboard", "p1_sideboard", "p0_first_picks", "p1_first_picks", "p0_elsewhere", "p1_elsewhere"];

/// The keys of each seat's own choice table in a spec's `decks` object (ENGINE.md 240).
const SEAT_TABLE_KEYS: [&str; 2] = ["p0_table", "p1_table"];

/// A drafted match's seats are consistent (ENGINE.md 45): each player's first
/// picks are distinct cards of its pool (deck and sideboard; no basic land),
/// and what it knows is elsewhere is in no place of the other player's pool
/// (else it would know a first pick of theirs, or think a card of their pool
/// is not theirs: the real world would be outside its own information set).
fn check_drafted(db: &CardDb, seats: &[Seat; 2]) -> Result<(), String> {
    let basics = pools::basic_ids(db);
    for (p, s) in seats.iter().enumerate() {
        let mut pool: Vec<DefId> = s.deck.iter().chain(&s.sideboard).copied().filter(|d| !basics.contains(d)).collect();
        pool.sort_unstable();
        for w in s.first_picks.windows(2) {
            if w[0] == w[1] {
                return Err(format!("mtg spec: p{p}_first_picks names {} twice", db.def(w[0]).name));
            }
        }
        for &d in &s.first_picks {
            if pool.binary_search(&d).is_err() {
                return Err(format!("mtg spec: p{p}'s first pick {} is not in its pool (deck or sideboard)", db.def(d).name));
            }
        }
        if let Some(&d) = s.elsewhere.iter().find(|d| basics.contains(d)) {
            return Err(format!("mtg spec: p{p}_elsewhere names a basic land ({})", db.def(d).name));
        }
        let o = &seats[1 - p];
        if let Some(&d) = s.elsewhere.iter().find(|d| o.deck.contains(d) || o.sideboard.contains(d)) {
            let what = if o.first_picks.contains(&d) { "a first pick" } else { "a card" };
            return Err(format!("mtg spec: p{p}_elsewhere names {} ({what} of p{}'s pool)", db.def(d).name, 1 - p));
        }
    }
    Ok(())
}

/// The cards whose state layout v6 can't encode exactly: a pool's mana restricted to creature spells
/// of a chosen type (Cavern of Souls, ENGINE.md 124.2) and a card name chosen as a permanent enters
/// (Disruptor Flute, ENGINE.md 123). Layout v7 (the `mtg` game, ENGINE.md 125) encodes both (the gate's
/// `public_state::CHOSEN_TYPE_MANA_GAP` / `CHOSEN_NAME_GAP` are in `V7_FIXED`); the layout v6 game
/// `mtg_eoe` refuses a card table holding any (`eoe::MtgEoeAz::parse_spec`). One list, each entry with
/// its refusal. `Some(the refusal)`.
pub fn needs_layout_v7(d: &crate::db::CardDef) -> Option<String> {
    const V7_ONLY: [fn(&crate::db::CardDef) -> Option<String>; 2] = [
        |d| crate::doomsday_b::makes_chosen_type_mana(d).then(|| crate::doomsday_b::chosen_type_mana_needs_v7(&d.name)),
        crate::sneak_show::plain_name_needs_v7,
    ];
    V7_ONLY.iter().find_map(|f| f(d))
}

impl MtgSpec {
    /// Why replaying a game of this spec depends on the platform's libm (`SearchGame::libm_replay`, docs/ENGINE.md
    /// 197): a sealed seat built by the deck builder. Everything else the engine decides from a seed and the moves is
    /// integer or exactly rounded arithmetic (the search's libm - noise, the prior's softmax, the deck tilt's weights,
    /// the belief's powers - only steers which moves are played).
    pub fn libm_replay(&self) -> Option<String> {
        self.sealed.as_deref().and_then(|s| s.libm_replay())
    }

    pub fn parse(json: &str) -> Result<MtgSpec, String> {
        let mut s = MtgSpec::default();
        if json.trim().is_empty() {
            return Ok(s);
        }
        let v: Value = serde_json::from_str(json).map_err(|e| format!("mtg spec: {e}"))?;
        let obj = v.as_object().ok_or("mtg spec: not a JSON object")?;
        // (Read first: it picks the card table the names are looked up in.)
        if let Some(x) = obj.get("constructed") {
            s.constructed = x.as_bool().ok_or("mtg spec: constructed must be a boolean")?;
        }
        if let Some(x) = obj.get("fish") {
            s.fish = x.as_bool().ok_or("mtg spec: fish must be a boolean")?;
            if s.fish {
                // (ENGINE.md 281: the format's own deck and rules)
                for k in ["constructed", "sealed", "pools", "metagame", "hidden_decklists", "start", "build", "forced_find"] {
                    if obj.contains_key(k) {
                        return Err(format!("mtg spec: fish with {k:?}: not supported (ENGINE.md 281)"));
                    }
                }
                s.free_mulligan = Some((2, 5));
            }
        }
        if let Some(x) = obj.get("sealed") {
            s.sealed = Some(std::sync::Arc::new(sealed::SealedSpec::parse(x)?));
            // Sealed hides the decklists (ENGINE.md 102.6: nobody sees the opponent's pool), unless
            // the spec says `"hidden_decklists": false` (open decklists, ENGINE.md 101.3's game).
            s.hidden_decklists = true;
        }
        let db = s.db();
        let mut pools = None;
        let mut meta = None;
        // A metagame (ENGINE.md 176): its decks are each game's pairing of its 75s; the settings built for one pair of
        // decklists (or for the cube's) are refused, never silently ignored - before any of them is read.
        if obj.contains_key("metagame") {
            const REFUSED: [(&str, &str); 10] = [
                ("decks", "the metagame's decks are each game's pairing of its 75s"),
                ("seed", "one match seed would play one pairing in every game"),
                ("start", "a lab start replays one game's decks"),
                ("build", "a described position names its decklists"),
                ("sealed", "sealed pools are not constructed 75s"),
                ("pools", "constructed decks don't come from pools"),
                ("hidden_decklists", "the 75s are open decklists (no prior for a hidden constructed deck, ENGINE.md 102)"),
                ("sideboard_table", "a choice table is one 75's: a metagame deck carries its own as its entry's \"table\" (ENGINE.md 168.3, 223)"),
                ("keep_deck", "keep_deck is the one-pair yardstick's (ENGINE.md 130)"),
                ("keep_known", "keep_known is the one-pair yardstick's (ENGINE.md 141)"),
            ];
            if let Some((k, why)) = REFUSED.iter().find(|(k, _)| obj.contains_key(*k)) {
                return Err(format!("mtg spec: metagame with {k:?}: not supported - {why} (ENGINE.md 176)"));
            }
        }
        for (k, x) in obj {
            let int = || x.as_u64().ok_or_else(|| format!("mtg spec: {k} must be a non-negative integer"));
            match k.as_str() {
                "sealed" => {}
                "max_turns" => s.max_turns = int()? as u32,
                "format" => {
                    s.format = match x.as_str() {
                        Some("bo1") => Format::Bo1,
                        Some("bo3") => Format::Bo3,
                        _ => return Err(format!("mtg spec: format must be \"bo1\" or \"bo3\", not {x}")),
                    }
                }
                "pools" => pools = Some(x.as_bool().ok_or("mtg spec: pools must be a boolean")?),
                "mulligans" => s.mulligans = x.as_bool().ok_or("mtg spec: mulligans must be a boolean")?,
                "eval_decks" => s.eval_decks = (int()? as u32).max(1),
                "eval_seed" => s.eval_seed = int()?,
                "seed" => s.seed = Some(int()?),
                "constructed" | "fish" => {}
                "free_mulligan" => {
                    if !s.fish {
                        return Err("mtg spec: free_mulligan is Forgetful Fish's (\"fish\": true, ENGINE.md 281)".into());
                    }
                    s.free_mulligan = match x {
                        Value::Null => None,
                        Value::Array(a) if a.len() == 2 => {
                            let b = |v: &Value| v.as_u64().filter(|&n| n <= 7).map(|n| n as u8);
                            match (b(&a[0]), b(&a[1])) {
                                (Some(lo), Some(hi)) if lo <= hi => Some((lo, hi)),
                                _ => return Err("mtg spec: free_mulligan must be [lo, hi], 0 <= lo <= hi <= 7".into()),
                            }
                        }
                        _ => return Err("mtg spec: free_mulligan must be [lo, hi] or null".into()),
                    };
                }
                "metagame" => {
                    // (ENGINE.md 176: the names are constructed play's table's)
                    if !s.constructed {
                        return Err("mtg spec: metagame plays constructed 75s: it needs \"constructed\": true (ENGINE.md 176)".into());
                    }
                    meta = Some(metagame::Metagame::parse(x, db)?);
                }
                "log" => s.log = x.as_bool().ok_or("mtg spec: log must be a boolean")?,
                "hidden_decklists" => s.hidden_decklists = x.as_bool().ok_or("mtg spec: hidden_decklists must be a boolean")?,
                "game_episodes" => s.game_episodes = x.as_bool().ok_or("mtg spec: game_episodes must be a boolean")?,
                "start_game" => {
                    s.start_game = match x.as_u64() {
                        Some(n @ (1 | 2)) => n as u8,
                        _ => return Err(format!("mtg spec: start_game must be 1 or 2 (game 3 is played only when games 1 and 2 leave the match open), not {x}")),
                    }
                }
                "keep_deck" => {
                    let a = x.as_array().ok_or("mtg spec: keep_deck must be a list of seats (0, 1)")?;
                    for p in a {
                        let p = p.as_u64().filter(|&p| p < 2).ok_or("mtg spec: keep_deck must be a list of seats (0, 1)")? as usize;
                        if s.keep_deck[p] {
                            return Err(format!("mtg spec: keep_deck names seat {p} twice"));
                        }
                        s.keep_deck[p] = true;
                    }
                }
                "dealt_decks" => s.dealt_decks = Some(DealtDecks::parse(x)?),
                "sideboard_table" => s.sideboard_table = Some(std::sync::Arc::new(sbtable::SideboardTable::parse(x, db)?)),
                "keep_known" => s.keep_known = x.as_bool().ok_or("mtg spec: keep_known must be a boolean")?,
                "deal_samples" => s.deal_samples = int()? as usize,
                "deck_tilt_ess" => {
                    let e = x.as_f64().filter(|e| *e > 0.0 && *e <= 1.0).ok_or("mtg spec: deck_tilt_ess must be a number in (0, 1] (a share of the K decks)")?;
                    s.deck_tilt_ess = Share(e);
                }
                "start" => s.start = Some(std::sync::Arc::new(lab::Start::parse(x, db)?)),
                "build" => s.build = Some(std::sync::Arc::new(build::Build::parse(x)?)),
                "describe" => s.describe = x.as_bool().ok_or("mtg spec: describe must be a boolean")?,
                "forced_find" => {
                    // (ENGINE.md 180: the names are constructed play's table's)
                    if !s.constructed {
                        return Err("mtg spec: forced_find is for constructed decklists (\"constructed\": true; ENGINE.md 180)".into());
                    }
                    s.forced_find = Some(parse_forced_find(x, db)?)
                }
                "chooser" => {
                    let c = int()?;
                    if c > 1 {
                        return Err("mtg spec: chooser must be 0 or 1".into());
                    }
                    s.chooser = Some(c as u8);
                }
                "lands" => {
                    let a = x.as_array().filter(|a| a.len() == 2).ok_or("mtg spec: lands must be [min, max]")?;
                    let (lo, hi) = (a[0].as_u64().unwrap_or(0), a[1].as_u64().unwrap_or(0));
                    if lo < 10 || hi < lo || hi > 24 {
                        return Err(format!("mtg spec: lands {lo}..{hi} out of range"));
                    }
                    s.gen.min_lands = lo as u8;
                    s.gen.max_lands = hi as u8;
                }
                "decks" => {
                    s.decks = match x {
                        Value::String(m) if m == "random" => DeckMode::Random,
                        Value::String(m) if m == "eval" => DeckMode::Eval,
                        Value::Object(o) => {
                            let list = |key: &str| -> Result<Vec<DefId>, String> {
                                let a = o
                                    .get(key)
                                    .and_then(|v| v.as_array())
                                    .ok_or_else(|| format!("mtg spec: decks.{key} must be a list of card names"))?;
                                // (Every card the table does not know or support is named, not the
                                // first only: a decklist with several fails once, loudly, ENGINE.md 120.)
                                let mut ids = Vec::with_capacity(a.len());
                                let mut bad: Vec<String> = Vec::new();
                                for n in a {
                                    let n = n.as_str().ok_or("mtg spec: card names are strings")?;
                                    match db.expect_id(n) {
                                        Ok(id) if db.def(id).token => return Err(format!("mtg spec: {n} is a token")),
                                        Ok(id) => ids.push(id),
                                        Err(e) if !bad.contains(&e) => bad.push(e),
                                        Err(_) => {}
                                    }
                                }
                                match bad.len() {
                                    0 => Ok(ids),
                                    1 => Err(bad.remove(0)),
                                    k => Err(format!("mtg spec: decks.{key}: {k} cards the card table does not know or support: {}", bad.join("; "))),
                                }
                            };
                            for key in o.keys() {
                                if !DECKS_KEYS.contains(&key.as_str()) && !SEAT_TABLE_KEYS.contains(&key.as_str()) {
                                    return Err(format!("mtg spec: unknown decks key {key:?}"));
                                }
                            }
                            // (ENGINE.md 240: each seat's own choice table; where it applies is checked below)
                            for (p, key) in SEAT_TABLE_KEYS.iter().enumerate() {
                                if let Some(t) = o.get(*key) {
                                    s.seat_tables[p] = Some(std::sync::Arc::new(sbtable::SideboardTable::parse_as(t, db, &format!("decks.{key}"))?));
                                }
                            }
                            let side = |key: &str| if o.contains_key(key) { list(key) } else { Ok(Vec::new()) };
                            let (s0, s1) = (side("p0_sideboard")?, side("p1_sideboard")?);
                            let drafted = DECKS_KEYS[4..].iter().any(|k| o.contains_key(*k));
                            if drafted {
                                let seat = |p: usize, deck: Vec<DefId>, sideboard: Vec<DefId>| -> Result<Seat, String> {
                                    let mut first_picks = side(&format!("p{p}_first_picks"))?;
                                    first_picks.sort_unstable();
                                    let mut elsewhere = side(&format!("p{p}_elsewhere"))?;
                                    elsewhere.sort_unstable();
                                    elsewhere.dedup();
                                    Ok(Seat { deck, sideboard, first_picks, elsewhere })
                                };
                                let seats = [seat(0, list("p0")?, s0)?, seat(1, list("p1")?, s1)?];
                                check_drafted(db, &seats)?;
                                DeckMode::Drafted(Box::new(seats))
                            } else if s0.is_empty() && s1.is_empty() {
                                DeckMode::Lists(list("p0")?, list("p1")?)
                            } else {
                                DeckMode::ListsWithSideboards([(list("p0")?, s0), (list("p1")?, s1)])
                            }
                        }
                        _ => return Err(format!("mtg spec: unknown decks {x}")),
                    }
                }
                other => return Err(format!("mtg spec: unknown key {other:?}")),
            }
        }
        if s.max_turns == 0 {
            return Err("mtg spec: max_turns must be positive".into());
        }
        if s.fish {
            // (ENGINE.md 281: the one library is p0's list; best-of-one)
            if s.format != Format::Bo1 {
                return Err("mtg spec: fish is best-of-one".into());
            }
            // (No decks: the list's cards the engine supports, `fish::supported_library` - all of it once the port
            // is done.)
            if matches!(s.decks, DeckMode::Random) {
                s.decks = DeckMode::Lists(fish::supported_library(CardDb::fish()), Vec::new());
            }
            match &s.decks {
                DeckMode::Lists(a, b) if !a.is_empty() && b.is_empty() => {}
                _ => return Err("mtg spec: fish needs decks {\"p0\": [the shared library's list], \"p1\": []} (ENGINE.md 281)".into()),
            }
        }
        if s.start.is_some() && (s.seed.is_some() || s.format != Format::Bo1) {
            return Err("mtg spec: start is for best-of-one games without a match seed".into());
        }
        // A metagame (ENGINE.md 176): its decks are each game's pairing of its 75s (the settings it refuses were refused
        // before the keys were read).
        if let Some(mg) = meta {
            s.decks = DeckMode::Metagame(std::sync::Arc::new(mg));
        }
        // (constructed best-of-three plays its decklists, ENGINE.md 120: no pools by default)
        s.pools = pools.unwrap_or(s.format == Format::Bo3 && !s.constructed);
        if s.game_episodes && s.format != Format::Bo3 {
            return Err("mtg spec: game_episodes is for best-of-three (\"format\": \"bo3\"): a best-of-one episode is its game already (ENGINE.md 121)".into());
        }
        // Post-sideboard games only (ENGINE.md 130): game 1 is not played - with both 75s public and game 1
        // always the mains, nothing in it tells anyone about the decks - and its result is a coin flip of the
        // match's seed. Only with one episode per game: a match's label would count that coin flip.
        let constructed_bo3 = s.constructed && s.format == Format::Bo3;
        if s.start_game == 2 {
            if !constructed_bo3 {
                return Err("mtg spec: start_game 2 is for a constructed best-of-three (\"constructed\": true, \"format\": \"bo3\"): game 1 is skipped because both 75s are public and it plays the mains (ENGINE.md 130)".into());
            }
            if !s.game_episodes {
                return Err("mtg spec: start_game 2 needs game_episodes: a match's result would count game 1's drawn result, each game's own does not (ENGINE.md 130)".into());
            }
            if s.chooser.is_some() {
                return Err("mtg spec: chooser is game 1's (CR 103.1), and start_game 2 plays no game 1: game 2's chooser is game 1's loser (ENGINE.md 130)".into());
            }
            // (ENGINE.md 147.4: game 1's result is drawn as a fair coin, exact only when both seats' game-1 win
            // chance is 1/2 - the mirror's, by symmetry. Two different 75s have a game-1 edge nobody knows, and the
            // coin would train and evaluate on the wrong share of who chooses in game 2 and of matches reaching game
            // 3. Constructed decks that are not lists are refused below.)
            let same = |a: &[DefId], b: &[DefId]| {
                let (mut a, mut b) = (a.to_vec(), b.to_vec());
                a.sort_unstable();
                b.sort_unstable();
                a == b
            };
            let mirror = match &s.decks {
                DeckMode::Lists(a, b) => Some(same(a, b)),
                DeckMode::ListsWithSideboards([(a, sa), (b, sb)]) => Some(same(a, b) && same(sa, sb)),
                // (ENGINE.md 176: every pair a game can play)
                DeckMode::Metagame(m) => {
                    if let Some([i, j]) = m.played().find(|&[i, j]| {
                        let (a, b) = (&m.decks[i as usize], &m.decks[j as usize]);
                        !(same(&a.main, &b.main) && same(&a.sideboard, &b.sideboard))
                    }) {
                        return Err(format!(
                            "mtg spec: start_game 2 is for mirrors, and the metagame plays {} against {} (weight > 0): game 1's result is drawn as a fair coin, which only a mirror's game 1 is (ENGINE.md 130, 147.4, 176)",
                            m.decks[i as usize].name, m.decks[j as usize].name
                        ));
                    }
                    Some(true)
                }
                _ => None,
            };
            if mirror == Some(false) {
                return Err("mtg spec: start_game 2 is for a mirror (both seats the same main and sideboard): game 1's result is drawn as a fair coin, which only a mirror's game 1 is (ENGINE.md 130, 147.4)".into());
            }
        }
        if s.keep_deck.iter().any(|&k| k) && !constructed_bo3 {
            return Err("mtg spec: keep_deck is for a constructed best-of-three (\"constructed\": true, \"format\": \"bo3\"; ENGINE.md 130)".into());
        }
        if s.dealt_decks.is_some() {
            if !constructed_bo3 {
                return Err("mtg spec: dealt_decks is for a constructed best-of-three (\"constructed\": true, \"format\": \"bo3\"; ENGINE.md 154): it deals 60s of a 75".into());
            }
            if s.keep_deck.iter().any(|&k| k) {
                return Err("mtg spec: dealt_decks with keep_deck: keep_deck is the evaluation yardstick's, dealt decks a self-play setting (ENGINE.md 154)".into());
            }
        }
        if s.sideboard_table.is_some() {
            if !constructed_bo3 {
                return Err("mtg spec: sideboard_table is for a constructed best-of-three (\"constructed\": true, \"format\": \"bo3\"; ENGINE.md 168.3)".into());
            }
            if s.keep_deck.iter().any(|&k| k) {
                return Err("mtg spec: sideboard_table with keep_deck: keep_deck is the evaluation yardstick's, the table a self-play setting (ENGINE.md 168.3)".into());
            }
        }
        // One choice table per deck (ENGINE.md 240): a seat's own (`decks.pN_table`) or a metagame deck's (`table`).
        let meta_tables = matches!(&s.decks, DeckMode::Metagame(m) if m.has_tables());
        if s.seat_tables.iter().any(|t| t.is_some()) || meta_tables {
            let what = if meta_tables { "a metagame deck's table" } else { "decks.p0_table / decks.p1_table" };
            if !constructed_bo3 {
                return Err(format!("mtg spec: {what} is for a constructed best-of-three (\"constructed\": true, \"format\": \"bo3\"; ENGINE.md 168.3, 223)"));
            }
            if s.sideboard_table.is_some() {
                return Err(format!("mtg spec: sideboard_table with {what}: one table for every seat of its 75, or one per deck - not both (ENGINE.md 240)"));
            }
            if s.keep_deck.iter().any(|&k| k) {
                return Err(format!("mtg spec: {what} with keep_deck: keep_deck is the evaluation yardstick's, a table a self-play setting (ENGINE.md 168.3)"));
            }
            if s.seat_tables.iter().any(|t| t.is_some()) {
                let seats: Vec<(&[DefId], &[DefId])> = match &s.decks {
                    DeckMode::Lists(a, b) => vec![(a, &[]), (b, &[])],
                    DeckMode::ListsWithSideboards(p) => p.iter().map(|(d, sb)| (&d[..], &sb[..])).collect(),
                    _ => return Err("mtg spec: decks.p0_table / decks.p1_table need the seats' decklists (decks.p0, decks.p1; ENGINE.md 240)".into()),
                };
                for (p, t) in s.seat_tables.iter().enumerate() {
                    if let Some(t) = t {
                        if !t.fits(&matches::MatchPool::constructed(seats[p].0, seats[p].1).0) {
                            return Err(format!(
                                "mtg spec: decks.p{p}_table (version {:?}) is not of p{p}'s 75: a seat's table lists exactly that seat's main and sideboard, its decks the main's size (ENGINE.md 240, 272; {} cards here, the table's {})",
                                t.version,
                                seats[p].0.len(),
                                t.size
                            ));
                        }
                    }
                }
            }
        }
        if s.keep_known && !s.keep_deck.iter().any(|&k| k) {
            return Err("mtg spec: keep_known needs keep_deck: it says the other seat's worlds know the keepers keep (ENGINE.md 141)".into());
        }
        if s.hidden_decklists {
            // (ENGINE.md 102: best-of-three hides decks within known pools, 36.11; constructed
            // and drafted decks need priors of their own; a lab start deals its own spot.)
            if s.format != Format::Bo1 {
                return Err("mtg spec: hidden_decklists is for best-of-one (best-of-three hides decks within pools, ENGINE.md 36.11)".into());
            }
            if s.constructed || matches!(s.decks, DeckMode::Drafted(_)) || s.start.is_some() {
                return Err("mtg spec: hidden_decklists needs limited decks of the spec (not constructed, drafted or a lab start: no prior for them yet, ENGINE.md 102)".into());
            }
        }
        if s.sealed.is_some() {
            if s.format != Format::Bo1 {
                return Err("mtg spec: sealed best-of-three (sideboarding, hidden decklists) is not built yet: format must be \"bo1\"".into());
            }
            if s.constructed {
                return Err("mtg spec: sealed and constructed are different formats".into());
            }
            if s.pools {
                return Err("mtg spec: sealed pools come from the sealed key, not pools".into());
            }
            if obj.contains_key("lands") {
                return Err("mtg spec: sealed decks' lands are the builder's (sealed.builder.lands)".into());
            }
            if !matches!(s.decks, DeckMode::Random | DeckMode::Eval) {
                return Err("mtg spec: sealed seats are given as sealed.p0 / sealed.p1, not decks lists".into());
            }
            // (ENGINE.md 107.2: a seat's chosen deck is hidden from the other player)
            if s.sealed.as_ref().is_some_and(|x| x.deck_choice.is_some()) && !s.hidden_decklists {
                return Err("mtg spec: sealed.deck_choice needs hidden decklists (a seat's choice is hidden from the other player)".into());
            }
            if s.sealed.as_ref().is_some_and(|x| x.deck_choice.is_some()) && s.start.is_some() {
                return Err("mtg spec: sealed.deck_choice is the match's start, not with a lab start".into());
            }
        }
        if s.constructed {
            if s.pools {
                return Err("mtg spec: constructed decks don't come from pools".into());
            }
            match &s.decks {
                DeckMode::Lists(a, b) => {
                    for (p, d) in [a, b].into_iter().enumerate() {
                        constructed::check(db, d, &[]).map_err(|e| format!("mtg spec: p{p}'s constructed deck: {e}"))?;
                    }
                }
                DeckMode::ListsWithSideboards(p) => {
                    for (i, (d, sb)) in p.iter().enumerate() {
                        constructed::check(db, d, sb).map_err(|e| format!("mtg spec: p{i}'s constructed deck: {e}"))?;
                    }
                }
                DeckMode::Metagame(m) => {
                    for d in &m.decks {
                        // (ENGINE.md 272: in best-of-three too the main is any legal size, N >= 60, CR 100.2a)
                        constructed::check(db, &d.main, &d.sideboard).map_err(|e| format!("mtg spec: metagame deck {:?}: {e}", d.name))?;
                    }
                }
                _ => return Err("mtg spec: constructed needs decklists (decks: {\"p0\": [...], \"p1\": [...]}) or a metagame (ENGINE.md 176)".into()),
            }
            // Constructed best-of-three (ENGINE.md 120, 272): the pool is the 75 and the registered main any legal
            // size N >= 60 (CR 100.2a, `constructed::check` above; a sideboard of at most 15, 100.4a); sideboarding is
            // one-for-one swaps, so every deck after it keeps the main's N (`MatchPool::constructed`).
            if s.format == Format::Bo3 {
                // (ENGINE.md 154: a dealt 60 swaps at most the seat's whole sideboard; either seat may be dealt)
                if let Some(dd) = &s.dealt_decks {
                    // (ENGINE.md 240: a metagame deals each seat from its own 75 - every deck of a played pairing)
                    if let DeckMode::Metagame(m) = &s.decks {
                        let mut played: Vec<u8> = m.played().flatten().collect();
                        played.sort_unstable();
                        played.dedup();
                        for i in played {
                            let d = &m.decks[i as usize];
                            if dd.swaps.1 as usize > d.sideboard.len() {
                                return Err(format!(
                                    "mtg spec: dealt_decks.swaps [{}, {}]: metagame deck {:?}'s sideboard has {} cards, a deck of its 75 swaps at most {} (ENGINE.md 154, 223)",
                                    dd.swaps.0,
                                    dd.swaps.1,
                                    d.name,
                                    d.sideboard.len(),
                                    d.sideboard.len()
                                ));
                            }
                        }
                    }
                    let sides: Vec<usize> = match &s.decks {
                        DeckMode::Lists(..) => vec![0, 0],
                        DeckMode::ListsWithSideboards(p) => p.iter().map(|x| x.1.len()).collect(),
                        DeckMode::Metagame(_) => Vec::new(),
                        _ => unreachable!("refused above"),
                    };
                    for (p, &n) in sides.iter().enumerate() {
                        if dd.swaps.1 as usize > n {
                            return Err(format!(
                                "mtg spec: dealt_decks.swaps [{}, {}]: p{p}'s sideboard has {n} cards, a deck of its 75 swaps at most {n} (ENGINE.md 154)",
                                dd.swaps.0, dd.swaps.1
                            ));
                        }
                    }
                }
            }
        }
        // The engine's deck limit for every given list (ENGINE.md 58.3; the
        // random, evaluation and drafted decks have 40 cards).
        let lists: Vec<(&[DefId], &[DefId])> = match &s.decks {
            DeckMode::Lists(a, b) => vec![(a, &[]), (b, &[])],
            DeckMode::ListsWithSideboards(p) => p.iter().map(|(d, sb)| (&d[..], &sb[..])).collect(),
            DeckMode::Drafted(seats) => seats.iter().map(|x| (&x.deck[..], &x.sideboard[..])).collect(),
            _ => Vec::new(),
        };
        if let DeckMode::Metagame(m) = &s.decks {
            for d in &m.decks {
                constructed::check_size(db, &d.main, &d.sideboard).map_err(|e| format!("mtg spec: metagame deck {:?}: {e}", d.name))?;
            }
        }
        for (p, (d, sb)) in lists.into_iter().enumerate() {
            if s.fish {
                // (ENGINE.md 281: the shared list's limit is the shared graveyard's slots, `fish::MAX_LIBRARY`.)
                if d.len() > fish::MAX_LIBRARY {
                    return Err(format!("mtg spec: fish's shared list has {} cards: at most {} (ENGINE.md 281)", d.len(), fish::MAX_LIBRARY));
                }
                continue;
            }
            constructed::check_size(db, d, sb).map_err(|e| format!("mtg spec: p{p}'s deck: {e}"))?;
            // (ENGINE.md 124.2, 123: `needs_layout_v7`'s cards make state layout v6 can't encode; the
            // `mtg` game is layout v7, which does (ENGINE.md 125), and `mtg_eoe`, layout v6, refuses a
            // card table with any: `eoe::MtgEoeAz::parse_spec`.)
        }
        if let Some(ff) = &s.forced_find {
            check_forced_find(&s, ff, db)?;
        }
        if s.build.is_some() {
            if s.start.is_some() || s.seed.is_some() || s.format != Format::Bo1 {
                return Err("mtg spec: build is for best-of-one games without start or a match seed".into());
            }
            if !matches!(s.decks, DeckMode::Lists(..)) {
                return Err("mtg spec: build needs the decklists (decks: {\"p0\": [...], \"p1\": [...]}, no sideboards)".into());
            }
            // the description is checked now (a trial build), not at the first game
            MtgAz::from_build(&s, 0).map_err(|e| format!("mtg spec: {e}"))?;
        }
        Ok(s)
    }

    /// The zero-core game this spec's games are (ENGINE.md 105): a sealed spec plays the EoE
    /// table, whose encodings carry the EoE identity space, so it is `mtg_eoe`'s (`eoe.rs`);
    /// every other spec is `mtg`'s.
    pub fn game(&self) -> &'static str {
        if self.sealed.is_some() {
            "mtg_eoe"
        } else {
            "mtg"
        }
    }

    /// An error unless this spec is game `game`'s (`game`): a network of one identity space is
    /// never fed another's encodings through the wrong game's name.
    pub fn check_game(&self, game: &str) -> Result<(), String> {
        let mine = self.game();
        // (`mtg` is layout v8 and `mtg_v7` layout v7, ENGINE.md 236.9: the same specs.)
        if mine == game || (mine == v8::NAME && game == NAME_V7) {
            return Ok(());
        }
        Err(if mine == "mtg_eoe" {
            format!("{game} spec: a sealed spec (Edge of Eternities) is game mtg_eoe: its encodings carry the EoE identities (ENGINE.md 105)")
        } else {
            format!("{game} spec: game {game} plays Edge of Eternities sealed (the \"sealed\" key); this spec is game {mine}'s (ENGINE.md 105)")
        })
    }

    /// The card table this spec's games use: the cube's, or with
    /// `constructed` the cube's and the legacy cards (ENGINE.md 54).
    pub fn db(&self) -> &'static CardDb {
        if self.fish {
            CardDb::fish()
        } else if self.sealed.is_some() {
            sealed::db()
        } else if self.constructed {
            CardDb::constructed()
        } else {
            CardDb::cube()
        }
    }

    /// The seed whose pools and builds a sealed game with seed `seed` plays: `seed`, or with
    /// `"decks": "eval"` evaluation pair `split64(seed) % eval_decks`'s (ENGINE.md 101.3).
    pub fn sealed_seed(&self, seed: u64) -> u64 {
        match self.decks {
            DeckMode::Eval => {
                let i = (zero_search::rng::split64(seed) % self.eval_decks as u64) as u32;
                sealed::eval_game_seed(self.eval_seed, i)
            }
            _ => seed,
        }
    }

    /// The seats' choice tables of the game (match) with seed `seed` (ENGINE.md 168.3, 223): one table for every seat
    /// whose 75 is its list (`"sideboard_table"`, `pools` the match's), each seat its own (`decks.pN_table`), or in a
    /// metagame each seat its pairing deck's (`MetaDeck::table`).
    pub fn seat_tables_of(&self, seed: u64, pools: &[matches::MatchPool; 2]) -> [Option<std::sync::Arc<sbtable::SideboardTable>>; 2] {
        if let Some(t) = &self.sideboard_table {
            return [0usize, 1].map(|p| t.fits(&pools[p]).then(|| t.clone()));
        }
        match &self.decks {
            DeckMode::Metagame(m) => m.tables(m.pairing(seed)),
            _ => self.seat_tables.clone(),
        }
    }

    /// A metagame's pairing of the game (match) with seed `seed` (ENGINE.md 176); None for every other spec.
    pub fn pairing(&self, seed: u64) -> Option<metagame::Pairing> {
        match &self.decks {
            DeckMode::Metagame(m) => Some(m.named(m.pairing(seed))),
            _ => None,
        }
    }

    /// The two decks of a game with this seed (the decks of [`pools`](Self::pools)).
    pub fn decks(&self, seed: u64) -> [Vec<DefId>; 2] {
        let [(a, _), (b, _)] = self.pools(seed);
        [a, b]
    }

    /// The two decks of a game with this seed and their sideboards
    /// (ENGINE.md 35; with `pools`, the deckbuilder's decks and the rest of
    /// the pools, ENGINE.md 36.4).
    pub fn pools(&self, seed: u64) -> [(Vec<DefId>, Vec<DefId>); 2] {
        self.seats(seed).map(|s| (s.deck, s.sideboard))
    }

    /// The first game's decks, sideboards and first picks of a match with
    /// this seed (ENGINE.md 36.4). Panics where [`try_seats`](Self::try_seats)
    /// fails (a sealed pool holding a card the engine doesn't support).
    pub fn seats(&self, seed: u64) -> [Seat; 2] {
        self.try_seats(seed).unwrap_or_else(|e| panic!("{e}"))
    }

    /// [`seats`](Self::seats), or why there are none: a sealed game's
    /// generated pool can hold a card the engine doesn't support (ENGINE.md
    /// 101.3: a loud failure, never a dropped card). Every other spec has seats.
    pub fn try_seats(&self, seed: u64) -> Result<[Seat; 2], String> {
        if let Some(s) = &self.sealed {
            return s.seats(self.sealed_seed(seed)).map_err(|e| format!("mtg spec: sealed game {seed}: {e}"));
        }
        Ok(self.cube_seats(seed))
    }

    fn cube_seats(&self, seed: u64) -> [Seat; 2] {
        let db = CardDb::cube();
        let built = |p: pools::Pool| -> Seat {
            let (deck, sideboard) = pools::build_deck(db, &p.cards, &self.gen);
            Seat { deck, sideboard, first_picks: p.first_picks, elsewhere: Vec::new() }
        };
        if self.pools {
            match &self.decks {
                DeckMode::Random => {
                    let mut rng = Rng::new(seed ^ 0x9001_5EED_0B03);
                    return pools::random_pools(db, &mut rng).map(built);
                }
                DeckMode::Eval => {
                    let i = (zero_search::rng::split64(seed) % self.eval_decks as u64) as u32;
                    return pools::eval_pools(db, self.eval_seed, i).map(built);
                }
                _ => {}
            }
        }
        if let DeckMode::Drafted(seats) = &self.decks {
            return (**seats).clone();
        }
        let seat = |(deck, sideboard): (Vec<DefId>, Vec<DefId>)| Seat { deck, sideboard, first_picks: Vec::new(), elsewhere: Vec::new() };
        let p: [(Vec<DefId>, Vec<DefId>); 2] = match &self.decks {
            DeckMode::Random => {
                let mut rng = Rng::new(seed ^ 0x00DE_C50F_2A11);
                let mut side = Rng::new(seed ^ 0x51DE_B0A2_D5EE);
                [decks::generate_pool(db, &mut rng, &mut side, &self.gen), decks::generate_pool(db, &mut rng, &mut side, &self.gen)]
            }
            DeckMode::Eval => {
                let i = (zero_search::rng::split64(seed) % self.eval_decks as u64) as u32;
                decks::eval_pools(db, &self.gen, self.eval_seed, i)
            }
            DeckMode::Lists(a, b) => [(a.clone(), Vec::new()), (b.clone(), Vec::new())],
            DeckMode::ListsWithSideboards(p) => p.clone(),
            DeckMode::Drafted(_) => unreachable!("returned above"),
            // (ENGINE.md 176: the pairing of this game's seed)
            DeckMode::Metagame(m) => m.seats(m.pairing(seed)),
        };
        p.map(seat)
    }

    /// The same spec with the fixed evaluation decks (zero-core uses one
    /// spec for self-play and evaluation; `mtgz.az.run` switches evaluation
    /// matches to this) and without dealt decks (ENGINE.md 154: a self-play setting), a choice table (168.3; a seat's or a
    /// metagame deck's own, 223) or the forced find (180).
    /// `mtgz.az.evaldecks.eval_spec` is the same rule.
    pub fn eval_json(json: &str) -> Result<String, String> {
        let mut v: Value = if json.trim().is_empty() { Value::Object(Default::default()) } else {
            serde_json::from_str(json).map_err(|e| format!("mtg spec: {e}"))?
        };
        let o = v.as_object_mut().ok_or("mtg spec: not a JSON object")?;
        // (a metagame, ENGINE.md 176, has no `decks`: its 75s are fixed, evaluation plays them as self-play does)
        // (nor Forgetful Fish, ENGINE.md 281: its one list is fixed, the spec's or the format's)
        if o.get("decks").is_none_or(|d| d == "random") && !o.contains_key("metagame") && o.get("fish") != Some(&Value::Bool(true)) {
            o.insert("decks".into(), Value::String("eval".into()));
        }
        // (dealt decks are a self-play setting, ENGINE.md 154: evaluation plays every seat's own sideboarding; so is
        // sideboarding by a choice table, ENGINE.md 168.3)
        o.remove("dealt_decks");
        o.remove("sideboard_table");
        // (ENGINE.md 240: the per-deck tables - a seat's own, a metagame deck's)
        if let Some(d) = o.get_mut("decks").and_then(|d| d.as_object_mut()) {
            for k in SEAT_TABLE_KEYS {
                d.remove(k);
            }
        }
        if let Some(ds) = o.get_mut("metagame").and_then(|m| m.get_mut("decks")).and_then(|d| d.as_array_mut()) {
            for d in ds.iter_mut().filter_map(|d| d.as_object_mut()) {
                d.remove("table");
            }
        }
        // (the forced find is a self-play training aid, ENGINE.md 180: evaluation plays every pick of the network's own)
        o.remove("forced_find");
        Ok(v.to_string())
    }
}

/// One match of Magic for zero-core: its current (or last) game and the
/// rest of the match (ENGINE.md 36).
#[derive(Clone)]
pub struct MtgAz {
    pub g: Game,
    pub m: MatchState,
    /// A position-lab game's forced line and follow rule (ENGINE.md 76, `lab.rs`); None in every
    /// other game.
    pub lab: Option<Box<lab::Lab>>,
    /// The spec's `describe`: `export_state` carries each seat's description (ENGINE.md 95).
    pub describe: bool,
}

impl MtgAz {
    /// The choice table's action at the pending decision (ENGINE.md 168.3): Some when it is a sideboarding decision of
    /// a seat of the table (`MatchState::table`; a dealt seat never decides there) - the canonical path's next action
    /// toward the 60 of the decider's context (the next game, whether it sideboards first, its game wins less the
    /// other's, whether the other seat is dealt). None at every other decision.
    pub fn table_action(&self) -> Option<u16> {
        let sb = self.m.sb.as_ref()?;
        let p = sb.decider();
        let t = self.m.table[p as usize].as_ref()?;
        let o = 1 - p;
        let lead = self.m.wins[p as usize] as i8 - self.m.wins[o as usize] as i8;
        // (ENGINE.md 274: the seat's drawn plan - the table's own without Thompson-sampled plans)
        let target = t.plan(self.m.table_member[p as usize], self.m.game_no + 1, sb.turn == 0, lead, self.m.is_dealt(o));
        let from = sb.last.map_or(0, |l| l as usize + 1);
        Some(sbtable::SideboardTable::next_action(&self.m.pools[p as usize], &sb.counts, from, sb.asking, target))
    }

    /// The seat a row of `viewer` is framed in (`encode::encode_match`'s: the game's
    /// `encoding_seat` during a game, the viewer's own during sideboarding and the deck choice).
    pub(crate) fn frame_seat(&self, viewer: crate::ids::PlayerId) -> crate::ids::PlayerId {
        if self.m.sb.is_some() || self.m.choice.is_some() {
            viewer
        } else {
            self.g.encoding_seat(viewer)
        }
    }

    pub fn new(spec: &MtgSpec, seed: u64) -> Result<MtgAz, String> {
        // (A sealed game: each seat's deck and how it was made, ENGINE.md 107; with a deck choice the
        // choosing seats' candidates, the game started with their first candidate until they choose.)
        let (seats, how, choice) = match spec.sealed.as_deref() {
            Some(sl) => Self::sealed_seats(sl, spec.sealed_seed(seed)).map_err(|e| format!("mtg spec: sealed game {seed}: {e}"))?,
            None => (spec.try_seats(seed)?, [None, None], None),
        };
        // Best-of-three: the decks are hidden within the pools (ENGINE.md
        // 36.11); best-of-one keeps open decklists (M5a-M8a's game). A
        // constructed best-of-three's game 1 plays the registered mains, open
        // (its later games hide the decks: ENGINE.md 120, `MatchState::constructed`).
        let gspec = GameSpec {
            max_turns: spec.max_turns,
            mulligans: spec.mulligans,
            chooser: spec.chooser,
            hidden_decks: (spec.format == Format::Bo3 && !spec.constructed) || spec.hidden_decklists,
            hidden_decklists: spec.hidden_decklists,
            log: spec.log,
            // (ENGINE.md 180: the forced find, constructed best-of-one self-play only)
            forced_find: spec.forced_find,
            // (ENGINE.md 281: Forgetful Fish)
            shared_zones: spec.fish,
            free_mulligan: spec.free_mulligan,
            ..GameSpec::default()
        };
        if spec.constructed && spec.format == Format::Bo3 {
            let mut az = MtgAz::constructed_bo3(spec.db(), gspec, &seats, seed)?;
            // (ENGINE.md 176: a metagame match's pairing, the match's for its every game)
            az.m.pairing = spec.pairing(seed);
            az.m.deal.k = spec.deal_samples;
            az.m.deal.ess = spec.deck_tilt_ess.0;
            // (one episode per game, ENGINE.md 121, for a constructed best-of-three too)
            az.m.game_episodes = spec.game_episodes;
            // (ENGINE.md 130: the seats that keep their decks; post-sideboard games only)
            az.m.keep = spec.keep_deck;
            // (ENGINE.md 154: the match's dealt seat, before the first sideboarding - which deals it)
            if let Some(dd) = &spec.dealt_decks {
                if dd.per_seat {
                    // (ENGINE.md 168.1: each seat independently)
                    let ds = matches::dealt_seats(seed, dd.p.0);
                    for d in 0..2u8 {
                        if ds[d as usize] {
                            az.set_dealt(d, dd.swaps, &seats[d as usize], seed, dd.around);
                        }
                    }
                } else if let Some(d) = matches::dealt_seat(seed, dd.p.0) {
                    az.set_dealt(d, dd.swaps, &seats[d as usize], seed, dd.around);
                }
            }
            // (ENGINE.md 168.3: the seats that sideboard by the choice table - its list is their 75; ENGINE.md 240: or each
            // seat by its own deck's table)
            az.m.table = spec.seat_tables_of(seed, &az.m.pools);
            // (ENGINE.md 274: each table seat's plan for the match, drawn from its seed - None without `explore`)
            az.m.table_member = [0u8, 1].map(|p| az.m.table[p as usize].as_ref().and_then(|t| t.draw(seed, p)));
            // (ENGINE.md 141: the other seat's worlds know the keepers keep - the yardstick's informed arm)
            az.m.keep_known = spec.keep_known;
            if spec.start_game == 2 {
                az.skip_game_one(matches::game_one_winner(seed))?;
            }
            return Ok(az);
        }
        // (The prior of each deck, ENGINE.md 102: a sealed spec's seats the sealed prior of its
        // collation, boosters and builder; any other spec the stub over its table. With the deck choice by an
        // evaluator, ENGINE.md 112, each seat's own: a choosing seat's prior chooses as the seat does.)
        let priors: Option<std::sync::Arc<dyn hidden_decks::DeckPrior>> = spec.hidden_decklists.then(|| match &spec.sealed {
            Some(sl) => std::sync::Arc::new(hidden_decks::SealedPrior::of_spec(sl)) as std::sync::Arc<dyn hidden_decks::DeckPrior>,
            None => hidden_decks::TablePrior::of(spec.db()) as std::sync::Arc<dyn hidden_decks::DeckPrior>,
        });
        let by_evaluator = spec.sealed.as_deref().is_some_and(|sl| sl.deck_choice.as_ref().is_some_and(|c| c.evaluator().is_some()));
        let priors = match spec.sealed.as_deref() {
            Some(sl) if by_evaluator && spec.hidden_decklists => {
                [0u8, 1].map(|p| Some(std::sync::Arc::new(hidden_decks::SealedPrior::of_seat(sl, p)) as std::sync::Arc<dyn hidden_decks::DeckPrior>))
            }
            _ => [priors.clone(), priors],
        };
        let mut az = MtgAz::from_seats(spec.db(), gspec, spec.format, &seats, seed, priors)?;
        az.m.pairing = spec.pairing(seed);
        az.m.deal.k = spec.deal_samples;
        az.m.deal.ess = spec.deck_tilt_ess.0;
        az.m.how = how;
        az.m.choice = choice;
        az.m.game_episodes = spec.game_episodes;
        az.describe = spec.describe;
        Ok(az)
    }

    /// A sealed game's seats (the game whose pools come from `seed`), how each deck was made, and the
    /// deck choice (ENGINE.md 107.2) if a seat chooses: a choosing seat's seat is its candidate 0 until
    /// it chooses; an exploring one plays its explore pick; a seat without candidates (a given deck, or
    /// no deck choice) the spec's seat (`SealedSpec::seat`, 107.1's modes).
    #[allow(clippy::type_complexity)]
    fn sealed_seats(sl: &sealed::SealedSpec, seed: u64) -> Result<([Seat; 2], [Option<matches::SeatHow>; 2], Option<Box<matches::DeckChoice>>), String> {
        use matches::{Candidate, DeckChoice, SeatHow};
        let mut seats: Vec<Seat> = Vec::with_capacity(2);
        let mut how = [None, None];
        let mut choosers: Vec<crate::ids::PlayerId> = Vec::new();
        let mut cands: [Option<std::sync::Arc<[Candidate]>>; 2] = [None, None];
        for p in 0..2u8 {
            let seat = |deck: &[DefId], sideboard: &[DefId]| Seat { deck: deck.to_vec(), sideboard: sideboard.to_vec(), first_picks: Vec::new(), elsewhere: Vec::new() };
            match (sl.deck_choice.as_ref(), sl.candidates(seed, p)?) {
                (Some(dc), Some((builds, ps))) => {
                    let cs: Vec<Candidate> = builds
                        .into_iter()
                        .enumerate()
                        .map(|(j, b)| {
                            let mode = if j == 0 { sealed::Mode::Best } else { sealed::Mode::Explore };
                            let how = SeatHow { mode, candidate: Some(j as u8), pool_seed: ps, colors: b.colors, splash: b.splash, evaluator: None, score: None };
                            Candidate { deck: b.deck, sideboard: b.sideboard, how }
                        })
                        .collect();
                    let pick = sealed::explore_pick(seed, p, dc.explore.0, dc.k);
                    match (pick, dc.evaluator()) {
                        (Some(j), _) => {
                            let c = &cs[j as usize];
                            seats.push(seat(&c.deck, &c.sideboard));
                            how[p as usize] = Some(SeatHow { mode: sealed::Mode::Explore, ..c.how });
                        }
                        // (ENGINE.md 112: chosen by the evaluator from the seat's own candidates, no decision)
                        (None, Some(e)) => {
                            let decks: Vec<&[DefId]> = cs.iter().map(|c| &c.deck[..]).collect();
                            let (j, scores) = e.choose(&decks, seed, p)?;
                            let c = &cs[j as usize];
                            seats.push(seat(&c.deck, &c.sideboard));
                            let (evaluator, score) = (Some(e.scorer.sha256), Some(scores[j as usize].to_bits()));
                            how[p as usize] = Some(SeatHow { mode: sealed::Mode::Chosen, evaluator, score, ..c.how });
                        }
                        (None, None) => {
                            seats.push(seat(&cs[0].deck, &cs[0].sideboard));
                            choosers.push(p);
                            cands[p as usize] = Some(std::sync::Arc::from(cs));
                        }
                    }
                }
                _ => {
                    let (s, info) = sl.seat(seed, p)?;
                    let (colors, splash) = info.build.as_ref().map_or((0, 0), |b| (b.colors, b.splash));
                    how[p as usize] =
                        Some(SeatHow { mode: info.mode, candidate: None, pool_seed: info.pool_seed, colors, splash, evaluator: None, score: None });
                    seats.push(s);
                }
            }
        }
        let choice = (!choosers.is_empty()).then(|| Box::new(DeckChoice::new(&choosers, cands)));
        let s1 = seats.pop().expect("two seats");
        let s0 = seats.pop().expect("two seats");
        Ok(([s0, s1], how, choice))
    }

    /// `determinize` during the deck choice (ENGINE.md 107.2): the other seat's deck dealt from its prior
    /// (nothing of it is known: hidden decklists), as the match's pool and deck of theirs and their cards
    /// of the game in waiting; in the deciding viewer's world the other seat has chosen (its deck the
    /// dealt one, its candidates gone: the choice ends with the viewer's); for another viewer the
    /// decider's candidates are K copies of its dealt deck (whatever it chooses, its deck is unknown).
    fn determinize_deck_choice(&mut self, viewer: crate::ids::PlayerId, rng: &mut Rng) {
        let o = crate::ids::opp(viewer);
        self.sample_hidden_deck(viewer, rng, None, None);
        self.m.how[o as usize] = None;
        let dealt = matches::Candidate {
            deck: self.m.deck(o),
            sideboard: self.m.pools[o as usize].sideboard(&self.m.decks[o as usize]),
            how: matches::SeatHow { mode: sealed::Mode::Explore, candidate: None, pool_seed: None, colors: 0, splash: 0, evaluator: None, score: None },
        };
        let c = self.m.choice.as_mut().expect("a deck choice");
        if c.decider() == viewer {
            c.cands[o as usize] = None;
            c.n = c.turn + 1;
        } else if let Some(k) = c.cands[o as usize].as_ref().map(|v| v.len()) {
            c.cands[o as usize] = Some(std::sync::Arc::from(vec![dealt; k]));
        }
    }

    /// A match whose first game has these seats (`MtgAz::new`'s, and the fuzz's own decks):
    /// `deck_priors` the hidden decklists' prior of each seat's deck (ENGINE.md 102; both or
    /// neither, with `gspec.hidden_decklists`). Every real deck must be inside its prior's
    /// support, or the real game would lie outside the other player's information.
    pub fn from_seats(
        db: &'static CardDb,
        gspec: GameSpec,
        format: Format,
        seats: &[Seat; 2],
        seed: u64,
        deck_priors: [Option<std::sync::Arc<dyn hidden_decks::DeckPrior>>; 2],
    ) -> Result<MtgAz, String> {
        if deck_priors.iter().any(|p| p.is_some() != gspec.hidden_decklists) {
            return Err("mtg: hidden decklists need a deck prior for each seat, and only they take one (ENGINE.md 102)".into());
        }
        for (p, prior) in deck_priors.iter().enumerate() {
            if let Some(pr) = prior {
                if let Some(&d) = seats[p].deck.iter().find(|&&d| pr.support().binary_search(&db.def(d).card_def(d)).is_err()) {
                    return Err(format!("mtg: p{p}'s {} is outside the support of its deck prior {} (ENGINE.md 102)", db.def(d).name, pr.name()));
                }
            }
        }
        let [a, b] = seats;
        let g = Game::with_sideboards(db, gspec, [&a.deck, &b.deck], [&a.sideboard, &b.sideboard], seed)?;
        let mut m = MatchState::new(db, format, gspec, seats, seed)?;
        m.deck_priors = deck_priors;
        let mut az = MtgAz { g, m, lab: None, describe: false };
        az.set_known_pools();
        Ok(az)
    }

    /// A constructed best-of-three whose first game has these seats (ENGINE.md 120; `MtgAz::new`'s
    /// and the fuzz's): each seat's deck its registered main (N >= 60 cards, ENGINE.md 272) and its sideboard, the pools
    /// their 75s (`MatchState::constructed`), each seat's deck prior a `ConstructedPrior` of its 75
    /// (the prior of its later decks as the other player deals them). `gspec` is game 1's: open
    /// decks (`hidden_decks` false); the later games hide them.
    pub fn constructed_bo3(db: &'static CardDb, gspec: GameSpec, seats: &[Seat; 2], seed: u64) -> Result<MtgAz, String> {
        if gspec.hidden_decks || gspec.hidden_decklists || gspec.deck_clouds {
            return Err("mtg: a constructed best-of-three's game 1 plays the registered mains with open decklists (ENGINE.md 120)".into());
        }
        let [a, b] = seats;
        let g = Game::with_sideboards(db, gspec, [&a.deck, &b.deck], [&a.sideboard, &b.sideboard], seed)?;
        let mut m = MatchState::constructed(db, gspec, seats, seed)?;
        m.deck_priors = seats.clone().map(|s| {
            Some(std::sync::Arc::new(hidden_decks::ConstructedPrior::new(&s.deck, &s.sideboard)) as std::sync::Arc<dyn hidden_decks::DeckPrior>)
        });
        let mut az = MtgAz { g, m, lab: None, describe: false };
        az.set_known_pools();
        Ok(az)
    }
}

/// The `heuristic` bot as a zero-core `Bot`.
struct HeuristicBot(bots::Heuristic);

impl Bot<MtgAz> for HeuristicBot {
    fn choose(&mut self, g: &MtgAz, legal: &[u16]) -> u16 {
        // (the deck choice, ENGINE.md 107.2: candidate 0, the builder's best guess)
        if g.m.choice.is_some() {
            return legal[0];
        }
        match g.sideboarding() {
            Some(sb) => bots::sideboard(sb, legal),
            None => self.0.choose(&g.g, legal),
        }
    }
}

impl MtgAz {
    /// The row of `viewer` in layout v8 (`v8`: the game `mtg`, ENGINE.md 236) or v7 (the game
    /// `mtg_v7`): the deck choice's and sideboarding's encodings have no tail (their lists fit the
    /// head) and are the same in both.
    pub fn encode_row_layout(&self, viewer: usize, head: &mut [f32], tail: &mut zero_search::tail::TailBuf, v8: bool) {
        if self.m.choice.is_some() {
            encode::encode_deck_choice(self, viewer as u8, head);
        } else if self.m.sb.is_some() {
            encode::encode_sideboarding(self, viewer as u8, head);
        } else {
            if v8 {
                self.g.encode_features_row_v8(viewer as u8, head, tail);
            } else {
                self.g.encode_features_row(viewer as u8, head, tail);
            }
            encode::encode_match(self, viewer as u8, head);
        }
        // What the other player knows of the frame's pool: its earlier games' reveals (ENGINE.md 125.7).
        tail_encode::write_my_revealed(&self.m, self.frame_seat(viewer as u8), tail);
    }

    /// The pointer overrides of `viewer`'s row in layout v8 (`v8`) or v7: none during the deck
    /// choice and sideboarding (their options keep the static table).
    pub fn option_overrides_layout(&self, viewer: usize, legal: &[u16], out: &mut Vec<(u32, i64)>, v8: bool) {
        if self.m.choice.is_some() || self.m.sb.is_some() {
            return;
        }
        tail_encode::option_overrides_layout(&self.g, viewer as u8, legal, out, v8);
    }
}

impl SearchGame for MtgAz {
    type Spec = MtgSpec;
    const NAME: &'static str = NAME_V7;
    const NUM_ACTIONS: usize = crate::decision::NUM_ACTIONS;
    const NUM_FEATURES: usize = encode::NUM_FEATURES;
    const MIN_PLAYERS: usize = 2;
    const MAX_PLAYERS: usize = 2;

    /// A sealed spec is refused: it is game `mtg_eoe`'s (ENGINE.md 105).
    fn parse_spec(json: &str) -> Result<MtgSpec, String> {
        let s = MtgSpec::parse(json)?;
        s.check_game(Self::NAME)?;
        Ok(s)
    }

    fn new_game(spec: &MtgSpec, players: usize, seed: u64) -> Result<Self, String> {
        if players != 2 {
            return Err(format!("mtg: {players} players (two only)"));
        }
        // (A drafted match's spec carries the event's match seed; a lab game's start, its spot.)
        if spec.start.is_some() {
            return MtgAz::from_start(spec, seed);
        }
        if spec.build.is_some() {
            return MtgAz::from_build(spec, seed);
        }
        let fault = matches::test_panic_of(seed);
        let seed = spec.seed.unwrap_or(seed);
        let mut az = MtgAz::new(spec, seed)?;
        // (ENGINE.md 168.2: a constructed best-of-three's game log record, when the log is on)
        az.m.glog = game_log::Bo3Log::start(spec, seed);
        // (a test fault only, ENGINE.md 172: None unless MTGZ_TEST_PANIC names this game's seed)
        az.m.test_panic = fault;
        Ok(az)
    }

    fn num_players(&self) -> usize {
        2
    }

    fn to_move(&self) -> Option<usize> {
        // (one episode per game, ENGINE.md 121: the episode ended with the game)
        if self.m.between {
            return None;
        }
        if let Some(c) = &self.m.choice {
            return Some(c.decider() as usize);
        }
        match &self.m.sb {
            Some(sb) => Some(sb.decider() as usize),
            None => self.g.to_move().map(|p| p as usize),
        }
    }

    /// An aborted game (ENGINE.md 100.7: a number past the exact range, or
    /// past the object limit) has no result: zero-core's driver drops it (no
    /// samples) and its search values it by the network (the opt-in
    /// `SearchGame::aborted`). A best-of-three match ends with it.
    fn aborted(&self) -> bool {
        self.m.sb.is_none() && self.g.aborted()
    }

    fn legal_actions(&self, out: &mut Vec<u16>) {
        if let Some(c) = &self.m.choice {
            out.clear();
            out.extend(c.decision.options.iter().map(|o| o.action));
            return;
        }
        match &self.m.sb {
            Some(sb) => {
                out.clear();
                out.extend(sb.decision.options.iter().map(|o| o.action));
            }
            None => {
                self.g.legal_actions(out);
                if let Some(l) = &self.lab {
                    l.filter(&self.g, out);
                }
            }
        }
    }

    fn step(&mut self, a: u16, chance: &mut Vec<u64>) -> Result<(), String> {
        if self.lab.is_none() {
            return self.match_step(a, chance);
        }
        // a position-lab game (ENGINE.md 76): its line and rule follow the step (an ambiguous label is
        // an error, never a guess)
        if let Some(l) = self.lab.as_mut() {
            if let Some(e) = l.ambiguity(&self.g) {
                return Err(e);
            }
            l.before_step(&self.g, a);
        }
        self.match_step(a, chance)?;
        if let Some(l) = self.lab.as_mut() {
            l.after_step(&self.g);
        }
        Ok(())
    }

    fn force_chance(&mut self, forced: &[u64]) {
        self.g.force_chance(forced);
    }

    /// Best-of-one, and best-of-three with one episode per game (ENGINE.md
    /// 121): the game's; best-of-three otherwise: the match's (36.1).
    fn result(&self) -> [f32; MAX_SEATS] {
        let mut r = [0.0; MAX_SEATS];
        let v = match self.m.format {
            Format::Bo1 if self.g.is_over() => self.g.result_values(),
            Format::Bo3 if self.m.game_episodes => {
                if self.g.is_over() && self.m.sb.is_none() {
                    self.g.result_values()
                } else {
                    [0.5, 0.5]
                }
            }
            Format::Bo3 if self.m.over => self.m.result(),
            _ => [0.5, 0.5],
        };
        r[0] = v[0];
        r[1] = v[1];
        r
    }

    /// Best-of-one, and best-of-three with one episode per game (ENGINE.md
    /// 121): the game's life difference / 20. Best-of-three (ENGINE.md
    /// 36.6): 0.75 x the game-win difference / 2 + 0.25 x the current (at
    /// the end: the last) game's life margin.
    fn margin(&self, seat: usize) -> f32 {
        let me = self.g.life(seat as u8).max(0) as f32;
        let them = self.g.life(1 - seat as u8).max(0) as f32;
        let life = ((me - them) / 20.0).clamp(-1.0, 1.0);
        match self.m.format {
            Format::Bo1 => life,
            Format::Bo3 if self.m.game_episodes => life,
            Format::Bo3 => {
                let w = (self.m.wins[seat] as f32 - self.m.wins[1 - seat] as f32) / 2.0;
                0.75 * w.clamp(-1.0, 1.0) + 0.25 * life
            }
        }
    }

    /// Life (best-of-one), game wins (best-of-three).
    fn score(&self, seat: usize) -> f32 {
        match self.m.format {
            Format::Bo1 => self.g.life(seat as u8) as f32,
            Format::Bo3 => self.m.wins[seat] as f32,
        }
    }

    /// The game's hidden information (not while sideboarding: the last
    /// game is over), and the match's RNG that seeds the later games.
    /// Best-of-three (ENGINE.md 36.11): first the opponent's unknown first
    /// picks, deck and sideboard (and between games their chosen deck),
    /// sampled from what the viewer knows (`sample.rs`). A constructed
    /// best-of-three (ENGINE.md 120): from game 2 on the opponent's 60 dealt
    /// from their public 75 by `ConstructedPrior`, between games their hidden
    /// decks (`hidden_decks.rs`); game 1's decks are open.
    fn determinize(&mut self, viewer: usize, rng: &mut zero_search::rng::Rng) {
        let mut r = Rng::new(rng.next_u64());
        // (the deck choice before the game, ENGINE.md 107.2: the other seat's deck dealt, nothing else)
        if self.m.choice.is_some() {
            self.determinize_deck_choice(viewer as u8, &mut r);
            // (no game card is dealt - the game in waiting is replaced -, but the world is the viewer's: the game
            // the choice starts keeps the observer, `start_chosen_game`, ENGINE.md 141)
            self.g.observer = Some(viewer as u8);
            self.m.rng = Rng::new(r.next_u64());
            return;
        }
        if self.m.format == Format::Bo3 && !self.m.over {
            self.sample_hidden_pool(viewer as u8, &mut r);
        }
        // Hidden decklists (ENGINE.md 102): the opponent's whole unseen deck from its prior; a
        // constructed best-of-three's hidden decks (from game 2 on, and between games: ENGINE.md 120).
        if self.deals_hidden_decks() {
            self.sample_hidden_deck(viewer as u8, &mut r, None, None);
        }
        if self.m.sb.is_none() {
            self.g.determinize(viewer as u8, &mut r);
        } else {
            // Between games no game card is dealt (the last game is over), but the world is the viewer's: the next
            // game keeps the observer (`next_game`), so the other player's private draws and looks in it are keyed
            // as hidden (ENGINE.md 141; at 267ae603 they carried the cards' identities in the viewer's tree), and a
            // dealt seat's deal in it (ENGINE.md 154, `MtgAz::deal_dealt_deck`) is keyed hidden for another viewer.
            self.g.observer = Some(viewer as u8);
        }
        self.m.rng = Rng::new(r.next_u64());
        // (ENGINE.md 154: a dealt seat's later deals are chance not yet happened, in every world)
        self.reseed_dealt(&mut r);
    }

    /// The head of `encode_row` (layout v7, ENGINE.md 125; a loud failure on a state with tail
    /// tokens: zero-core R1), or with a layout v6 buffer the `mtg_eoe` game's encoding (no tail).
    fn encode(&self, viewer: usize, out: &mut [f32]) {
        // (R1, ENGINE.md 125: the identities the frame's player revealed in earlier games are tail
        // tokens, `my_revealed`; a head-only encoding of a row with any would drop them.)
        if out.len() == encode::NUM_FEATURES {
            let n = tail_encode::my_revealed_count(&self.m, self.frame_seat(viewer as u8));
            assert!(n == 0, "a head-only encoding of a match row with {n} my_revealed tokens (layout v7: use encode_row; zero-core R1, ENGINE.md 125)");
        }
        if self.m.choice.is_some() {
            encode::encode_deck_choice(self, viewer as u8, out);
        } else if self.m.sb.is_some() {
            encode::encode_sideboarding(self, viewer as u8, out);
        } else {
            self.g.encode_features(viewer as u8, out);
            encode::encode_match(self, viewer as u8, out);
        }
    }

    // Layout v7's variable-length rows (ENGINE.md 125; zero-core docs/search.md 1.4, 2.15).
    const TAILS: &'static [zero_search::tail::TailSeg] = &tail_encode::TAILS;
    const OPTION_POINTERS: bool = true;
    const MAX_ROW_TOKENS: usize = tail_encode::MAX_ROW_TOKENS;
    const HEAD_TOKENS: usize = tail_encode::HEAD_TOKENS;

    /// Layout v7's row: the head and the tail tokens (`tail_encode`). The deck choice's and
    /// sideboarding's encodings have no tail (their lists fit the head).
    fn encode_row(&self, viewer: usize, head: &mut [f32], tail: &mut zero_search::tail::TailBuf) {
        self.encode_row_layout(viewer, head, tail, false);
    }

    /// The pointer overrides (`tail_encode::option_overrides`): none during the deck choice and
    /// sideboarding (their options keep the static table).
    fn option_overrides(&self, viewer: usize, legal: &[u16], out: &mut Vec<(u32, i64)>) {
        self.option_overrides_layout(viewer, legal, out, false);
    }

    /// The turns of the match's games.
    fn rounds(&self) -> u32 {
        self.m.turns_before + if self.m.format == Format::Bo3 && (self.m.over || self.m.sb.is_some() || self.m.between) { 0 } else { self.g.turn().number }
    }

    /// Minor: which mana source to tap next while paying (ENGINE.md 22; zero-core searches it
    /// with the seat's `sims_minor` and never records it).
    fn minor_decision(&self) -> bool {
        self.m.choice.is_none()
            && self
                .g
            .pending_decision()
            .is_some_and(|d| matches!(d.kind, crate::decision::DecisionKind::PayMana | crate::decision::DecisionKind::PayPool))
    }

    /// The forced find's drawn resolutions (ENGINE.md 180.12, `Game::ff_value_only`): every pile and order decision of
    /// a resolution the training wheel forces is recorded without its policy target (zero-core's value-only decision,
    /// its docs/search.md 3.20) - its searches know the forcing. Never outside a game, and never without the option.
    fn value_only_decision(&self) -> bool {
        self.m.choice.is_none() && self.m.sb.is_none() && self.g.ff_value_only()
    }

    /// The spectator view (`view.rs`): what the replay recorder stores at every step.
    fn export_state(&self) -> String {
        self.spectator_json()
    }

    /// The active player (zero-core's lookahead horizon 'next_turn', docs/ENGINE.md 80; the
    /// exported state's `active`); None while sideboarding (between the games of a match).
    fn active_seat(&self) -> Option<usize> {
        match self.m.sb {
            Some(_) => None,
            None => Some(self.g.turn().active as usize),
        }
    }

    /// Each seat's deck as the match holds it (sorted card ids; the chosen one after a deck choice): what a game
    /// record carries and its replay compares (zero-core docs/search.md 2.17, ENGINE.md 114.7) - a sealed deck is
    /// built from the seed by a builder that calls the platform's libm, so a record of a deck another machine
    /// built differently is refused, never trained on.
    fn libm_replay(spec: &MtgSpec) -> Option<String> {
        spec.libm_replay()
    }

    fn record_setup(&self) -> String {
        let decks: Vec<Vec<DefId>> = (0..2).map(|p| self.m.deck(p as crate::ids::PlayerId)).collect();
        // (a metagame's pairing, ENGINE.md 176: the record says which cell the game was; no key for any other spec)
        match &self.m.pairing {
            Some(p) => serde_json::json!({"decks": decks, "pairing": p.json()}).to_string(),
            None => serde_json::json!({"decks": decks}).to_string(),
        }
    }

    fn bot_names() -> &'static [&'static str] {
        &["heuristic"]
    }

    fn make_bot(_spec: &MtgSpec, name: &str, seed: u64) -> Option<Box<dyn Bot<Self>>> {
        match name {
            "heuristic" => Some(Box::new(HeuristicBot(bots::Heuristic::new(seed)))),
            _ => None,
        }
    }

    /// Two auxiliary targets (ENGINE.md 66, 102.4, zero-core docs/az.md 15), each counts per card
    /// identity (the `identity::D` identities of the encoding, ENGINE.md 22.2: the cube's, the
    /// legacy cards', the tokens'): `belief`, the decider's opponent's hand (the encoding frame's
    /// opponent's, ENGINE.md 100.5); `deck`, that player's unseen cards - their hand, library and
    /// face-down cards the decider does not know exactly (what `determinize` deals, and with hidden
    /// decklists the deck reader's target: a multinomial whose total is public). TRUE states -
    /// training labels that zero-core records with a sample when a run's `aux_belief_w` or
    /// `aux_deck_w` is on, never inputs: `encode` shows the viewer only what it knows (ENGINE.md
    /// 10). Empty (no target) while sideboarding, between the games of a match; `deck` empty for a viewer whose
    /// frame opponent's 60 was dealt (ENGINE.md 154).
    const AUX: &'static [(&'static str, usize)] = &[("belief", identity::D), ("deck", identity::D)];

    fn aux_target(&self, viewer: usize, out: &mut [f32]) {
        if self.m.sb.is_some() || self.m.choice.is_some() {
            return;
        }
        let ids = identity::identities(self.g.db());
        // (The frame's opponent's hand: the decider's own while it decides
        // for the player it controls, ENGINE.md 100.5.)
        let seat = self.g.encoding_seat(viewer as u8);
        for &c in &self.g.player(1 - seat).hand {
            out[ids[self.g.obj(c).def as usize] as usize] += 1.0;
        }
        // `deck` (ENGINE.md 102.4): the frame opponent's cards the decider does not know exactly,
        // each by the card it is (a face-down permanent's card: `Game::ident`). None for a dealt frame
        // opponent's dealt 60 (ENGINE.md 154: a game after the first of the dealt seat): the segment stays all
        // zero - no target (zero-core's auxtarget) - so the deck head predicts only the decks a policy chose.
        if self.deck_dealt(1 - seat) && self.m.game_no >= 2 {
            return;
        }
        let deck = &mut out[identity::D..2 * identity::D];
        for c in self.g.unknown_to(viewer as u8, 1 - seat) {
            deck[ids[self.g.ident(c) as usize] as usize] += 1.0;
        }
    }

    /// `determinize` dealt by the root's belief (ENGINE.md 69, 106; zero-core docs/search.md 3.8): the
    /// same constraints, the best-of-three hidden pool first; with hidden decklists and the `deck`
    /// target's tilt (`belief_tilts`, ENGINE.md 106) the opponent's deck drawn among the K cached decks
    /// by the deck prediction; then, with the hand's tilt, the opponent's hand's unknown slots drawn by
    /// the weights of `belief::deal_weights` (the head's distribution over their hand's cards against
    /// the dealt world's uniform deal, tilted and clipped). Between the games of a match (no hand to
    /// deal): `determinize`.
    fn determinize_with(&mut self, viewer: usize, rng: &mut zero_search::rng::Rng, belief: &zero_search::game::Belief) {
        self.determinize_belief(viewer, rng, belief);
    }

    /// The sealed deck choice before the game (ENGINE.md 107.2) is a value choice (zero-core
    /// docs/search.md 3.17): a seat with `value_choice_worlds` values each candidate by the network's value,
    /// from its own view, of the game started with it.
    fn value_choice(&self) -> bool {
        self.m.choice.is_some()
    }

    /// Sideboarding by a choice table (ENGINE.md 168.3, zero-core docs/search.md 3.19): a seat of the table at its
    /// sideboarding plays the canonical path's next action toward its context's 60 - one-hot over `legal`.
    fn teacher_policy(&self, legal: &[u16], out: &mut Vec<f32>) -> bool {
        match self.table_action() {
            Some(a) => {
                out.extend(legal.iter().map(|&x| (x == a) as u8 as f32));
                assert!(out.iter().any(|&w| w > 0.0), "the choice table's action {a} is not legal at {legal:?} (ENGINE.md 168.3)");
                true
            }
            None => false,
        }
    }

    /// One zero-core episode per game of a best-of-three match (ENGINE.md 121: the spec's `"game_episodes"`).
    fn chained(&self) -> bool {
        self.m.game_episodes
    }

    /// The match after the episode's game (ENGINE.md 121, `matches.rs`): its result once over, else the
    /// sideboarding for the next game begun; a concession (zero-core's resign rule) first ends the game in
    /// progress (CR 104.3a).
    fn next_episode(&self, conceded: Option<usize>) -> Result<Next<Self>, String> {
        self.next_match_episode(conceded.map(|p| p as u8))
    }

    /// With one episode per game (ENGINE.md 121): only in a game (not while sideboarding or choosing a deck:
    /// no game is in progress to concede). Every other spec: every decision (as before).
    fn can_concede(&self) -> bool {
        !self.m.game_episodes || (self.m.sb.is_none() && self.m.choice.is_none() && !self.g.is_over())
    }

    /// Observable answers (ENGINE.md 149, zero-core docs/search.md 3.18): `auto_single` answers a
    /// single-option decision in the engine and keys it (`KEY_AUTO`, section 10), and a pass of
    /// priority is observed by the other player alike whether it was forced or chosen. Tree reuse
    /// then follows the real line by that observation instead of the live key alone.
    const ANSWERS: bool = true;

    /// The pending decision's kind (`1 + DecisionKind`); one of a controlled turn (CR 722, the
    /// decider is not the decision's player: its `KEY_AUTO` names the player, not the decider)
    /// in a class of its own; the deck choice and sideboarding in theirs.
    fn decision_tag(&self) -> u16 {
        if self.m.choice.is_some() {
            return TAG_DECK_CHOICE;
        }
        if self.m.sb.is_some() {
            return TAG_SIDEBOARD;
        }
        // (The kind as the world's observer sees it - the tree's viewer, whose
        // worlds these are: another player's mana activations with priority
        // are that player holding priority, ENGINE.md 160; the live game's,
        // with no observer, as it is.)
        let Some(d) = self.g.pending_decision() else { return 0 };
        let kind = match self.g.observer {
            Some(o) => self.g.kind_seen_by(o).expect("a decision"),
            None => d.kind,
        };
        if self.g.decider_of(d.player) != d.player {
            TAG_CONTROLLED | (1 + kind as u16)
        } else {
            1 + kind as u16
        }
    }

    /// A pass of priority (CR 117.3d) is the one answer every world observes alike: the key
    /// `auto_single` gives it when `PASS` is the seat's only option (`flow.rs` `ask_options`).
    fn answer_obs(seat: usize, tag: u16, a: u16) -> Option<u64> {
        (tag == TAG_PRIORITY && a == crate::decision::act::PASS).then(|| crate::hidden::key(crate::hidden::KEY_AUTO, seat as u8, AUTO_PASS))
    }

    /// The other player's `KEY_AUTO`: its pass of priority is an `Answer`; any other single option
    /// it was given (a choice naming a hidden card's slot, a page turn, ...) is `Opaque`: the
    /// observation cannot place its chosen counterpart (section 149).
    fn key_obs(key: u64, viewer: usize) -> zero_search::game::KeyObs {
        use crate::hidden::{key_kind, key_payload, key_player, KEY_AUTO};
        use zero_search::game::KeyObs;
        if key_kind(key) != KEY_AUTO || key_player(key) as usize == viewer {
            KeyObs::Plain
        } else if key_payload(key) == AUTO_PASS {
            KeyObs::Answer
        } else {
            KeyObs::Opaque
        }
    }

    /// Near-tie branches' merge key (`merge_key.rs`, ENGINE.md 233; zero-core docs/search.md 2.11): equal only for
    /// equivalent states, None where the state cannot be keyed safely. Read only by the near-tie branch rule.
    fn merge_key(&self) -> Option<u128> {
        merge_key::merge_key(self)
    }

    /// Whether `alt` is worth a near-tie branch next to `played` (`merge_key::branch_alt_ok`, ENGINE.md 233).
    fn branch_alt_ok(&self, played: u16, alt: u16) -> bool {
        merge_key::branch_alt_ok(self, played, alt)
    }
}

/// `decision_tag` classes beyond `1 + DecisionKind` (ENGINE.md 149).
const TAG_CONTROLLED: u16 = 0x4000;
const TAG_SIDEBOARD: u16 = 0x7FFE;
const TAG_DECK_CHOICE: u16 = 0x7FFF;
/// The class of a priority decision of its own player.
const TAG_PRIORITY: u16 = 1 + crate::decision::DecisionKind::Priority as u16;
/// `KEY_AUTO`'s payload for a forced pass of priority (`flow.rs` `ask_options`: kind << 16 | action).
const AUTO_PASS: u64 = ((crate::decision::DecisionKind::Priority as u64) << 16) | crate::decision::act::PASS as u64;
