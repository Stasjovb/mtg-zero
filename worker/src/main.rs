//! mtgz-worker: MTG Zero's native worker (zero-farm; zero-core's `zero_worker`, docs/az.md 44
//! there; docs/ENGINE.md 114 here). The games `py/src/lib.rs` registers for Python, without PyO3, and
//! the engine's fuzz loops (`fuzz`: engine::fuzz, ENGINE.md 114.1): `mtgz-worker serve` (the
//! agent<->worker protocol aw/1), `selfplay ...`, `eval ...`, `fuzz ...`, `fuzz-check ...`, `check-config
//! <config.json> [--eval]`, `driver-cfg`, `eval-batches`, `info` (zero_worker::proto).
//!
//! The release build runs self-play, eval (ENGINE.md 114.4) and fuzz jobs; the fuzz-profile build (release
//! + debug assertions + overflow checks) runs fuzz jobs only.
mod fuzz;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

static GAMES: &[zero_worker::GameEntry] = &[
    zero_worker::GameEntry::of::<zero_search::toy::ToyGame>("toy"),
    // `mtg` in layout v7: the compatibility game - settings and graphs naming `mtg` without a `game_layout` (made
    // before layout v8) play it (zero-core docs/az.md 73; ENGINE.md 236.9)
    zero_worker::GameEntry::of::<engine::az::MtgAz>("mtg_v7").before_of("mtg"),
    zero_worker::GameEntry::of::<engine::az::draft::TeamDraftAz>("team_draft"),
    // Edge of Eternities sealed: `mtg` on the EoE table, its own identity space (ENGINE.md 105)
    zero_worker::GameEntry::of::<engine::az::eoe::MtgEoeAz>("mtg_eoe"),
    // `mtg`: layout v8 (ENGINE.md 236), `game_layout` 8: v7's rows plus the payment, last-known-information and
    // find-group segments
    zero_worker::GameEntry::of::<engine::az::v8::MtgV8Az>("mtg").layout(8),
];

/// The game package's own run settings (`mtgz.az`'s `GamePackage.settings`: `mtgz.sealed.rolling.SETTINGS` and
/// `REAL_DECKS_SETTINGS`, ENGINE.md 112 / 113; `publish`, ENGINE.md 163; the matchup model's, 168; the forced find's
/// schedule, 180; the dealt share's schedule, 276) and how a worker treats them (check-config; tests/test_worker_farm.py
/// checks the list against the package's).
static PACKAGE_SETTINGS: zero_worker::classify::PackageSettings = &[
    ("evaluator_every", "trainer", "the deck evaluator retrained inside the run (ENGINE.md 112, 278): the selfplay_specs hook names each version in the self-play spec by its content address, which remote self-play follows per iteration (zero-core docs/az.md 52) with the file in the gen's reference set (docs/az.md 85); the worker plays the spec's evaluator"),
    ("evaluator_window", "trainer", "the retrain's window"),
    ("evaluator_min_window", "trainer", "the retrain's first window"),
    ("evaluator_val_iters", "trainer", "the retrain's validation iterations"),
    ("evaluator_kind", "trainer", "the retrained model"),
    ("evaluator_pair_base", "trainer", "a pair evaluator's strength model"),
    ("evaluator_threads", "trainer", "the retrain's threads"),
    ("evaluator_half_life", "trainer", "the retrain's recency weighting"),
    ("deckchoice_eval_games", "trainer", "the deck-choice evaluation of an evaluated iteration (on the desktop)"),
    ("real_decks_every", "trainer", "the extra evaluation against real decks (on the desktop)"),
    ("real_decks_pools", "trainer", "the extra evaluation against real decks"),
    ("real_decks_games", "trainer", "the extra evaluation against real decks"),
    ("real_decks_builder", "trainer", "the extra evaluation against real decks"),
    ("publish", "trainer", "the run-owned delverai publisher: a companion process of the run's supervisor on the desktop (ENGINE.md 163)"),
    ("yardsticks", "trainer", "the standing yardsticks (best-of-one h2h, blunder library): a companion of the run's supervisor on the desktop (ENGINE.md 164)"),
    ("matchup_every", "trainer", "the matchup model retrained inside the run (ENGINE.md 168): a background job on the desktop; its choice table reaches self-play through the spec, which remote self-play follows per iteration (zero-core docs/az.md 52)"),
    ("matchup_window", "trainer", "the matchup retrain's window"),
    ("matchup_min_window", "trainer", "the matchup retrain's first window"),
    ("matchup_val_iters", "trainer", "the matchup retrain's validation iterations"),
    ("matchup_half_life", "trainer", "the matchup retrain's recency weighting"),
    ("matchup_threads", "trainer", "the matchup retrain's threads"),
    ("matchup_worlds", "trainer", "the matchup choice table's belief worlds"),
    ("matchup_table_min_gain", "trainer", "the matchup model's held-out gain a table needs"),
    ("matchup_swap_z", "trainer", "the matchup table's swap evidence (standard errors)"),
    ("matchup_members", "trainer", "the matchup model's bootstrap members"),
    ("matchup_explore", "trainer", "the share of table-seat matches playing a Thompson-sampled member plan (ENGINE.md 274): the retrain writes the member plans into the table, which reaches self-play through the spec"),
    ("forced_find_schedule", "trainer", "the forced find's p per iteration (ENGINE.md 180): the selfplay_specs hook writes it into the self-play spec, which remote self-play follows per iteration (zero-core docs/az.md 52); the worker plays the spec's forced_find"),
    ("dealt_decks_schedule", "trainer", "the dealt share's p per iteration (ENGINE.md 276): the selfplay_specs hook writes it into the self-play spec, which remote self-play follows per iteration (zero-core docs/az.md 52); the worker plays the spec's dealt_decks"),
];

static WORKER: zero_worker::Worker = zero_worker::Worker {
    games: GAMES,
    repo: "mtg",
    // (a fuzz-profile build's debug assertions make self-play slow: it fuzzes only)
    selfplay: !matches!(fuzz::PROFILE.as_bytes(), b"fuzz"),
    fuzz: Some(&fuzz::MtgFuzz),
    package_settings: PACKAGE_SETTINGS,
};

fn main() {
    std::process::exit(zero_worker::main_with(&WORKER))
}
