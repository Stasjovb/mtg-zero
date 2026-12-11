//! MTG Zero rules engine. Architecture: `docs/ENGINE.md`.
//!
//! Entry points: [`db::CardDb`] (cards lowered from the IR),
//! [`game::Game::new`], then [`game::Game::pending_decision`] /
//! [`game::Game::legal_actions`] / [`game::Game::apply`] until
//! [`game::Game::outcome`] is set.

mod activate;
pub mod az;
mod cast;
mod cast_mana;
mod cost_order;
mod combat;
mod companion;
pub mod copies;
mod faces;
pub mod db;
pub mod decision;
mod flow;
pub mod game;
/// The fuzz loops (games, matches, draft events) as library code: the fuzz tests and zero-farm's
/// worker call them (docs/ENGINE.md 114.1).
pub mod fuzz;
pub mod hidden;
pub mod ids;
pub mod lower;
mod loops;
pub mod mana;
pub mod num;
mod pay;
mod pay_twins;
pub mod program;
mod resolve;
mod resolve_ext;
mod resolve_tail;
mod resolve_tail2;
mod resolve_tail3;
mod resolve_m7d;
mod resolve_eoe_a;
mod resolve_eoe_d;
mod fish_ops;
mod resolve_walkers;
mod resolve_eoe_b;
pub mod rules_check;
pub mod rng;
mod sba;
mod stack_ext;
mod svec;
pub mod dungeon;
pub mod eoe_c;
pub mod eoe_x;
pub mod eoe_w3;
pub mod eoe_w4;
pub mod eoe_w1;
pub mod eoe_w6;
pub mod doomsday_a;
pub mod forced_find;
pub mod eoe_w5;
pub mod doomsday_b;
pub mod doomsday_c;
pub mod sneak_show;
pub mod lands_c;
mod hogaak_a;
mod lands_a;
pub mod lands_b;
pub mod delver_sb;
mod eoe_w2;
pub mod public_state;
pub mod public_state_v8;
pub mod testkit;
pub mod layers;
mod triggers;

pub use cast_mana::set_payment_search_collapse;
pub use cost_order::take_payment_search_copies;
pub use decision::{act, Choice, Decision, DecisionKind, NUM_ACTIONS};
pub use game::{Game, GameSpec, Outcome, Step};
pub use ids::{CardIdx, ObjRef, PlayerId, Target, Zone};
pub use triggers::{EvCtx, PendingTrigger};
pub use layers::{Affected, Effect, Until};
