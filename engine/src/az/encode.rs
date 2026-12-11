//! The network input of the `mtg` game (ENGINE.md 21.2, 22.2, 24): a fixed-width
//! f32 vector for a viewer, with no hidden information. **Layout v7**
//! (ENGINE.md 124.2, 125; `mtgz/az/layout_v7.json`) is a row: a fixed **head** of
//! [`NUM_FEATURES`] = 56,384 floats, a variable-length **tail** of tokens and the options'
//! pointer overrides (`tail_encode`; at most 4,096 tokens a row). The head is layout v6
//! with additions only: one block of globals appended (`globals_v7`, [`g7`]: the pool's
//! mana of a chosen creature type, 3,680 floats) and wider slots, the new floats at each
//! slot's end (permanent 281 = v6's 196 + 85, `perm::V7`; hand and list 64; stack 438,
//! `STACK_V7`; trigger 271); the tail holds the seven capped segments' objects past their
//! head slots and fourteen gated tail-only segments (opponent_triggers, delayed, links,
//! exile_offered, library_known, stack_relations, graveyard_order, face_down, my_revealed;
//! ENGINE.md 142.7: effects, counters, numbers - every continuous effect with its duration, every
//! counter kind with its exact number, the numbers past float16's exact range; 142.8:
//! opp_revealed, the other player's earlier reveals by game; 142.10: links' picks of an enclosing
//! task, with their depth; 142.12: found, the cards a library search found that the other player
//! still tells apart). Its semantic revision is [`LAYOUT_V7_REVISION`] (the layout file's
//! `revision`).
//! A v6 (or v5) network widens onto it ([`v6_projection`], [`v5_projection`]); the
//! block table below describes layouts v4-v6 and v7's globals, and the v7 offsets are
//! [`LAY7`]'s (ENGINE.md 125.1, 125.12). The `mtg_eoe` game keeps layout v6
//! ([`NUM_FEATURES_V6`], no tail). **Layout v6**
//! ([`NUM_FEATURES_V6`] = 44,212 floats; ENGINE.md 100.5, 100.5.1) is layout v5 (37,620
//! floats, ENGINE.md 60) with additions only, as v5 was v4's, so that a v5
//! token network widens onto it exactly (zero-core `net.widen` with this
//! layout; every v5 float keeps its meaning, [`v5_projection`]): four more
//! bags, wider permanent and stack slots (the new status floats at the
//! slots' ends) and a third block of globals after v5's. v5 (ENGINE.md 60)
//! was layout v4 (33,652 floats; frozen at the end of M8b, ENGINE.md 22.7,
//! with the spare floats of 55 and 58.8) with additions only
//! ([`v4_projection`]). Every block in order (v4's description, then what v5
//! and v6 added):
//!
//! | Block | Floats | What |
//! |---|---:|---|
//! | globals | 128 | turn, step, who is active / has priority, per player (viewer first) life, zone sizes, mana pool, board summary, lost life this turn, sorceries as though they had flash; M7b part 2: poison, cards on an adventure, temporary triggered abilities, no maximum hand size; day and night; part 3b: the initiative, the dungeon room, dungeons completed, experience counters |
//! | context | 256 | the pending decision: kind (64 kinds), decider, the asking task, its card (card code) and ability, the resolving op, the cost left to pay (a mana payment's; delve's picks: the spell's mana cost after the cards chosen so far, ENGINE.md 65), damage left, counters of the asking task; ENGINE.md 100.1: a page of a paged choice, a big number's digits; **ENGINE.md 100.5**: the frame flag (248: the decision is made for the other seat, CR 722) |
//! | bags | 23 x 1024 | per identity counts (0.25 per card): own hand, both battlefields, graveyards (a card chosen for a delve in progress is in its owner's exile bag, ENGINE.md 65), exiles, own library, the opponent's hidden pool, the opponent's hand known exactly and by clouds, own library cards known, the opponent's library known exactly or by clouds, own and the opponent's emblems (by the identity of the card that made them); M8b: the opponent's pool as the viewer knows it, the cards the opponent revealed in earlier games of the match; **v5**: the exiled cards the viewer may play, those the opponent may play (`bag::MY_EXILE_PLAY`, `OPP_EXILE_PLAY`; a face-down one only where the viewer knows it); **v6**: the exiled cards a stack item targets or noted, the viewer's and the opponent's phased-out permanents, the viewer's hand cards the opponent knows |
//! | tops | 2 x 3 x 54 | the top three library positions of each player: present, known to the viewer, the card code |
//! | permanents | 2 x 32 x 196 | `MY_PERM` / `OPP_PERM` slots 0..31: card code + status (tapped, damage, P/T, sickness, combat and what it attacks, keywords, loyalty, loyalty ability available, decision flags, options, lore counters, back face up; M7b part 3: a copy and the identity of what it copies, what it is attached to; part 3b: ward and its cost, lost all abilities, goaded, exiled if it would leave; 58.8: can't block, can't be blocked, other counters, cards exiled with it, protection; **v5** status 96-119: must attack, exiled if it would die, effects on its subtypes, evoked, escaped, the player chosen as it entered, monstrous, exhausted, the colour chosen as it entered, exerted, abilities resolved this turn, once-each-turn actions done (112-119 spare, never set); **v6** status 120-143: cast for its warp cost, regeneration shields, the mana spent to cast it, legendary as it is, granted triggered and activated abilities, the spells it gave an alternative cost, stack items that noted it, entered this turn; **100.5.1**: an ability its copy effect's exception kept, its control effects (until end of turn, lasting) and an Aura's control effect among them; **124.2**: the creature type chosen as it entered (133-141; 142-143 spare) |
//! | hand | 16 x 60 | `HAND` slots 0..15 (the viewer's hand sorted by definition): card code, count, options (which face its `HAND` id casts or plays), known to the opponent |
//! | stack | 8 x 204 | `STACK` slots 0..7 (top first): source card code, kind, controller, targets (a player, a permanent, a stack item); a copy of a spell, times an additional cost was paid, bestowed; part 3b: targeted by another stack item, can't be countered, the ability's index, a graveyard card's ability; 58.8: X; **v5** status 32-71: the modes chosen, the alternative cost, how and from where it was cast, cards delved, a trigger's event amount, exiled as it leaves, flashback, noted permanents, divided damage, a ninjutsu attack, splices (64-71 spare, never set); **v6** status 72-151: the exiled cards it targets and noted, its first exiled target and its first noted object (by identity or slot), an alternative cost a permanent granted it; **100.5.1**: the mana spent to cast it (149-151 spare) |
//! | triggers | 4 x 56 | `TRIGGER` slots 0..3 (the viewer's waiting triggers) |
//! | list | 64 x 60 | `LIBRARY` slots 0..63 of the viewer's own decision: the searched library, the looked-at pile or the seen hand, sorted by definition; M8b: sideboarding's pool list (`list::*`: copies in the pool, in the deck, in the deck at the start, a first pick, a basic land, already decided); a graveyard-card choice or target (ENGINE.md 65.10): the graveyards holding an offered card, in order, the viewer's first (`list::THEIRS`, `list::CHOSEN`: chosen for a delve in progress) |
//! | graveyard abilities | 4 x 56 | `GY_ABILITY` slots 0..3 (part 3b): the cards in the viewer's graveyard with an ability that works there, in graveyard order, and whether it may be activated now |
//! | companions | 2 x 56 | v4 (M8a): the viewer's then the opponent's revealed companion (CR 702.139): card code, revealed, its special action still available (outside the game, not taken), the special action is an option of the viewer's decision now (`act::COMPANION`, the viewer's slot), put into the hand |
//! | match | 32 | v4 (M8b, ENGINE.md 36.7; globals): the format, the game number, both players' game wins, draws, each game's result and who played first, sideboarding now and its order, deck sizes (`mtch::*`); 58.8: spells cast this turn, energy |
//! | globals v5 | 64 | **v5** (`g5::*`; globals): per player (viewer first, 24 each) cards drawn this turn and in the draw step, noncreature spells this turn, gained life this turn, can't gain life, creatures that attacked this turn, spells cast this game, Yawgmoth's Will, graveyard exile this turn, the city's blessing, protection from everything, the pool's artifact-only and haste mana, delayed triggers waiting, exiled cards they may play, cards discarded this turn, ENGINE.md 72: which of their library's top three cards they know and which the other player knows (2 spare); the last normal turn's player, additional combat phases; **151.4**: the declare blockers and combat damage steps follow though no creature is attacking (13 spare, never set) |
//! | globals v6 | 320 | **v6** (`g6::*`; globals): per player (viewer first, 128 each) an artifact entered under their control this turn, life gained this turn, their phased-out permanents and those phased out indirectly, their next turn controlled by the other player, controlled this turn; **100.5.1**: lands entered this turn, tokens created this turn; **123**: the next spell can't be countered; **154**: their decks in the match are dealt (float 31; 22 spare), their pool's restricted mana by type and kind (96); the game's 64: void, where the turn goes on after its combat phases; **100.5.1**: the card whose ability copies keep (27 spare) |
//! | globals v7 | 3,680 | **v7** (`g7::*`; globals; ENGINE.md 124.2): per player (viewer first, 1,840 each) the pool's mana that may be spent only to cast a creature spell of a chosen type (Cavern of Souls), by colour (W U B R G) and type (the 367 of CR 205.3m, then "no type chosen") |
//!
//! **The frame** (ENGINE.md 100.5, CR 722): "me" is the viewer, except
//! when the viewer decides a decision of the other player (it controls them
//! this turn: `Game::decider_of`). Then the encoding is framed in the seat
//! of the decision's player (its hand in the hand slots, its permanents as
//! `MY_PERM`, its list, its triggers: the seat its action ids are relative
//! to), with the viewer's knowledge (722.3: everything the controlled player
//! can see, the viewer sees), and `ctx::FRAME` (248) set: the value the
//! network estimates is still the viewer's (zero-core's `to_move`), the
//! opposite seat of the frame ([`Game::encoding_seat`]).
//!
//! v4's globals (ENGINE.md 35): `g[124]` the viewer chose who takes the first
//! turn (CR 103.1; `g[18]`: the viewer is the starting player); per player
//! (`g[24 + 40 * side..]`) `glob::SIDEBOARD`: the cards of their sideboard
//! still outside the game / 15, `glob::COMPANION`: a revealed companion
//! whose special action is available. After the freeze (ENGINE.md 55, in
//! spare globals, no width or offset changed): `g[125 + side]`
//! (`glob::MULLIGAN_DECLARED`), the player declared a mulligan not yet taken
//! (CR 103.5). The public-state gate's fixes (ENGINE.md 58.8, the last of
//! layout v4's spare floats but the context's 246-255 and the match's 31):
//! `g[127]` the monarch (`glob::MONARCH`, the viewer 1, the opponent -1); the
//! match block's 27-30 spells cast this turn and energy, per player (game
//! facts: `mtch::SPELLS`, `mtch::ENERGY`); a permanent's status 91-95 (can't
//! block, can't be blocked, other counters, cards exiled with it, protection:
//! `perm::CANT_BLOCK` ..); a stack item's status 31 (X: `stack::X`); and a
//! permanent's descriptor shows its card types and colours as they are
//! (layers 4 and 5), not its card's. Layout v5 (ENGINE.md 60) encodes the
//! gate's 42 gaps that v4 had no room for. `public_state.rs` is the gate that
//! checks every public field reaches this input.
//!
//! A card code (52 floats) is the card's stable identity (`identity.rs`: its
//! position in the cube's IR card list, tokens from a registry; capacity
//! 1024) as three one-hots (index / 64, index / 8 % 8, index % 8: 16 + 8 + 8)
//! plus a descriptor (card types, colours, mana value, printed power and
//! toughness, token, legendary; M7b: planeswalker, printed loyalty, emblem, a
//! face other than the front is up: then the descriptor is that face's).
//! M7b part 3 (copies, ENGINE.md 26): a permanent's identity is what it is
//! without copy effects (the physical card, or the card a token copy copies);
//! its descriptor shows the copiable values it has (the copied face), and
//! its status the identity of what it copies.
//! Layout v1 (M5a, 13,532 floats) used the
//! card table's index (capacity 256), which renumbers as support grows;
//! v2 (M5b, 23,324 floats) had a 192-float context block with room for 32
//! decision kinds.
//! Every value is finite and bounded (M6, ENGINE.md 46): a number the game
//! leaves unbounded (life, power, toughness, damage, counters, a zone's or a
//! list's size, the turn: CR 107.1, 122.1) goes through [`squash`], exact
//! within +-[`SQUASH_FROM`] (every normal state), then logarithmic; every
//! other value is bounded by its type or an engine cap (a `u8` / 4, a bag
//! by the 96-permanent cap); none exceeds [`FEATURE_BOUND`].
//! "Me" is the viewer. Options of the pending decision are encoded only
//! when the viewer decides (its own legal actions); the list block too.
//! Everything else is public or the viewer's own knowledge, so the vector is
//! the same in every world `determinize(viewer)` can produce (tested).

use crate::db::{types, AbilitySlot, CardDb, Kw, WardCost};
use crate::decision::{act, Choice, Stage, FACE_CAST, FACE_PLAY, OTHER_CAST, OTHER_PLAY};
use crate::flow::Task;
use crate::game::{Game, Mark, StackKind};
use crate::ids::{opp, CardIdx, DefId, PlayerId, Target, Zone};
use crate::program::Op;

use super::identity;
use super::tail_encode::Cx;
use zero_search::tail::TailBuf;

/// Identity width: the capacity of the stable card identities (`identity.rs`).
pub const D: usize = identity::D;
/// Card code: the identity's three one-hot digits, then the descriptor.
pub const CODE: usize = 52;
pub const GLOBALS: usize = 128;
pub const CONTEXT: usize = 256;
/// Layout v5: v4's 17 bags and the exiled cards each player may play
/// (`bag::MY_EXILE_PLAY`, `bag::OPP_EXILE_PLAY`); layout v6 (ENGINE.md
/// 100.5): the exiled cards stack items reference, the phased-out
/// permanents of each player, the viewer's hand cards the opponent knows.
pub const BAGS: usize = 23;
pub const TOPS: usize = 3;
pub const TOP_W: usize = CODE + 2;
pub const PERMS: usize = 32;
/// Layout v5: the permanent status floats v5 added at the slot's end
/// (status 96..119, `perm::MUST_ATTACK` ..; 8 spare).
pub const PERM_V5: usize = 24;
/// Layout v6 (ENGINE.md 100.5): the permanent status floats v6 added at the
/// slot's end (status 120..143, `perm::WARP_CAST` ..; 11 spare).
pub const PERM_V6: usize = 24;
/// Layout v7 (ENGINE.md 125): the permanent status floats v7 adds at the
/// slot's end (status 144.., `perm::PICK_RANK` ..).
pub const PERM_V7: usize = perm::V7_END - perm::V7;
pub const PERM_W: usize = CODE + 96 + PERM_V5 + PERM_V6 + PERM_V7;
pub const HANDS: usize = 16;
/// Layout v7 (ENGINE.md 125): four more floats (`hand::PICKED` ..).
pub const HAND_W: usize = CODE + 12;
pub const STACKS: usize = 8;
/// Layout v5: the stack status floats v5 added at the slot's end (status
/// 32..71, `stack::MODES` ..; 8 spare).
pub const STACK_V5: usize = 40;
/// Layout v6 (ENGINE.md 100.5): the stack status floats v6 added at the
/// slot's end (status 72..151, `stack::TARGETS_EXILED` ..; 3 spare).
pub const STACK_V6: usize = 80;
/// Layout v7 (ENGINE.md 125): the stack status floats v7 adds at the slot's
/// end (status 152.., `stack::SOURCE` ..).
pub const STACK_V7: usize = stack::V7_END - stack::V7;
pub const STACK_W: usize = CODE + 32 + STACK_V5 + STACK_V6 + STACK_V7;
pub const TRIGS: usize = 4;
/// Layout v7 (ENGINE.md 125): a waiting trigger's source and event after
/// v6's four floats (`trig::*`).
pub const TRIG_W: usize = CODE + trig::END;
/// M8b: 64 slots (every `LIBRARY` id; a sideboarding pool list has up to
/// 64 entries), four more floats (`list::*`); layout v7 (ENGINE.md 125):
/// four more (`list::PICKED` ..).
pub const LIST: usize = 64;
pub const LIST_W: usize = CODE + 12;
pub const GYAS: usize = 4;
pub const GYA_W: usize = CODE + 4;
/// Companions (layout v4): the viewer's, then the opponent's.
pub const COMPS: usize = 2;
pub const COMP_W: usize = CODE + 4;
/// The match block (layout v4, M8b; globals).
pub const MATCH: usize = 32;
/// Layout v5: the second block of globals (`g5::*`), after the match block.
pub const GLOBALS_V5: usize = 64;
/// Layout v6 (ENGINE.md 100.5): the third block of globals (`g6::*`), after
/// v5's: per player 128, the game's 64.
pub const GLOBALS_V6: usize = 2 * 128 + 64;

pub const O_GLOBALS: usize = 0;
pub const O_CONTEXT: usize = O_GLOBALS + GLOBALS;
pub const O_BAGS: usize = O_CONTEXT + CONTEXT;
pub const O_TOPS: usize = O_BAGS + BAGS * D;
pub const O_MY_PERM: usize = O_TOPS + 2 * TOPS * TOP_W;
pub const O_OPP_PERM: usize = O_MY_PERM + PERMS * PERM_W;
pub const O_HAND: usize = O_OPP_PERM + PERMS * PERM_W;
pub const O_STACK: usize = O_HAND + HANDS * HAND_W;
pub const O_TRIG: usize = O_STACK + STACKS * STACK_W;
pub const O_LIST: usize = O_TRIG + TRIGS * TRIG_W;
pub const O_GYA: usize = O_LIST + LIST * LIST_W;
pub const O_COMP: usize = O_GYA + GYAS * GYA_W;
pub const O_MATCH: usize = O_COMP + COMPS * COMP_W;
pub const O_GLOBALS_V5: usize = O_MATCH + MATCH;
pub const O_GLOBALS_V6: usize = O_GLOBALS_V5 + GLOBALS_V5;
/// Layout v7 (ENGINE.md 124.2): the fourth block of globals (`g7::*`), after
/// v6's: per player (viewer first) the pool's mana that may be spent only to
/// cast a creature spell of a chosen type, by colour and type.
pub const GLOBALS_V7: usize = 2 * g7::PLAYER;
pub const O_GLOBALS_V7: usize = O_GLOBALS_V6 + GLOBALS_V6;
/// Layout v7's features (ENGINE.md 125): the `mtg` game's encoding (the
/// cube's, constructed play's: `layout_v7.json`), its head; the tail tokens
/// are `tail_encode`'s.
pub const NUM_FEATURES: usize = O_GLOBALS_V7 + GLOBALS_V7;
const _: () = assert!(NUM_FEATURES == 56_384 && O_MY_PERM == 24_260 && O_STACK == 43_268 && O_MATCH == 52_288 && O_GLOBALS_V7 == 52_704);
/// Layout v7's semantic revision (`layout_json`'s `revision`; ENGINE.md 142.7).
pub const LAYOUT_V7_REVISION: u32 = 1;

/// Layout v8's semantic revision (ENGINE.md 236; the rule of 142.7's `LAYOUT_V7_REVISION`).
pub const LAYOUT_V8_REVISION: u32 = 1;

/// Layout v6's features (ENGINE.md 100.5): the `mtg_eoe` game's encoding
/// (`layout_eoe.json`); every one is a feature of layout v7 (`v6_projection`).
pub const NUM_FEATURES_V6: usize = v6::NUM_FEATURES;

/// Layout v6 (ENGINE.md 100.5, `mtgz/az/layout_v6.json`): the `mtg_eoe`
/// game's encoding, and what the widening to v7 needs: its slot widths and
/// every block's v6 offset.
pub mod v6 {
    use super::*;
    pub const PERM_W: usize = CODE + 96 + PERM_V5 + PERM_V6;
    pub const HAND_W: usize = CODE + 8;
    pub const STACK_W: usize = CODE + 32 + STACK_V5 + STACK_V6;
    pub const TRIG_W: usize = CODE + 4;
    pub const LIST_W: usize = CODE + 8;
    pub const O_MY_PERM: usize = O_TOPS + 2 * TOPS * TOP_W;
    pub const O_OPP_PERM: usize = O_MY_PERM + PERMS * PERM_W;
    pub const O_HAND: usize = O_OPP_PERM + PERMS * PERM_W;
    pub const O_STACK: usize = O_HAND + HANDS * HAND_W;
    pub const O_TRIG: usize = O_STACK + STACKS * STACK_W;
    pub const O_LIST: usize = O_TRIG + TRIGS * TRIG_W;
    pub const O_GYA: usize = O_LIST + LIST * LIST_W;
    pub const O_COMP: usize = O_GYA + GYAS * GYA_W;
    pub const O_MATCH: usize = O_COMP + COMPS * COMP_W;
    pub const O_GLOBALS_V5: usize = O_MATCH + MATCH;
    pub const O_GLOBALS_V6: usize = O_GLOBALS_V5 + GLOBALS_V5;
    pub const NUM_FEATURES: usize = O_GLOBALS_V6 + GLOBALS_V6;
    const _: () = assert!(NUM_FEATURES == 44_212 && O_MY_PERM == 24_260 && O_STACK == 37_764 && O_MATCH == 43_796);
}

/// A layout's offsets and slot widths, by segment index (`tail_encode::seg`):
/// the encoder writes layout v7 (`LAY7`, the `mtg` game) or v6 (`LAY6`,
/// `mtg_eoe`: no tail, the v7 floats left out, pages shown as v6 showed them).
pub struct Lay {
    pub v7: bool,
    /// Layout v8 (ENGINE.md 236, the game `mtg`): v7's head and tail plus `tail_v8`'s segments.
    pub v8: bool,
    pub features: usize,
    /// Each object segment's offset and slot width (tail-only segments: 0).
    pub off: [usize; super::tail_encode::seg::N],
    pub w: [usize; super::tail_encode::seg::N],
    pub o_match: usize,
    pub o_globals_v5: usize,
    pub o_globals_v6: usize,
}

pub const LAY7: Lay = Lay {
    v7: true,
    v8: false,
    features: NUM_FEATURES,
    off: [O_CONTEXT, O_TOPS, O_MY_PERM, O_OPP_PERM, O_HAND, O_STACK, O_TRIG, O_LIST, O_GYA, O_COMP, O_COMP + COMP_W, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    w: super::tail_encode::SEG_W,
    o_match: O_MATCH,
    o_globals_v5: O_GLOBALS_V5,
    o_globals_v6: O_GLOBALS_V6,
};

pub const LAY6: Lay = Lay {
    v7: false,
    v8: false,
    features: v6::NUM_FEATURES,
    off: [O_CONTEXT, O_TOPS, v6::O_MY_PERM, v6::O_OPP_PERM, v6::O_HAND, v6::O_STACK, v6::O_TRIG, v6::O_LIST, v6::O_GYA, v6::O_COMP, v6::O_COMP + COMP_W, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    w: [CONTEXT, TOP_W, v6::PERM_W, v6::PERM_W, v6::HAND_W, v6::STACK_W, v6::TRIG_W, v6::LIST_W, GYA_W, COMP_W, COMP_W, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    o_match: v6::O_MATCH,
    o_globals_v5: v6::O_GLOBALS_V5,
    o_globals_v6: v6::O_GLOBALS_V6,
};

/// Layout v8 (ENGINE.md 236): layout v7's head (the same features, offsets and widths) and tail,
/// plus the tail-only gated segments of `tail_v8`.
pub const LAY8: Lay = Lay { v8: true, ..LAY7 };

impl Lay {
    /// The layout of an encoding of `n` floats: v7's or v6's (a loud failure otherwise).
    pub fn of(n: usize) -> &'static Lay {
        match n {
            NUM_FEATURES => &LAY7,
            v6::NUM_FEATURES => &LAY6,
            _ => panic!("an encoding of {n} floats: layout v7's {NUM_FEATURES} or v6's {}", v6::NUM_FEATURES),
        }
    }
}

/// Layout v5 (ENGINE.md 60, `mtgz/az/layout_v5.json`), as far as the
/// widening to v6 needs it: its features, its bags and the widths of the
/// slots v6 widened, and every block's v5 offset.
pub mod v5 {
    use super::*;
    pub const BAGS: usize = 19;
    pub const PERM_W: usize = CODE + 96 + PERM_V5;
    pub const STACK_W: usize = CODE + 32 + STACK_V5;
    pub const O_BAGS: usize = O_CONTEXT + CONTEXT;
    pub const O_TOPS: usize = O_BAGS + BAGS * D;
    pub const O_MY_PERM: usize = O_TOPS + 2 * TOPS * TOP_W;
    pub const O_OPP_PERM: usize = O_MY_PERM + PERMS * PERM_W;
    pub const O_HAND: usize = O_OPP_PERM + PERMS * PERM_W;
    pub const O_STACK: usize = O_HAND + HANDS * super::v6::HAND_W;
    pub const O_TRIG: usize = O_STACK + STACKS * STACK_W;
    pub const O_LIST: usize = O_TRIG + TRIGS * super::v6::TRIG_W;
    pub const O_GYA: usize = O_LIST + LIST * super::v6::LIST_W;
    pub const O_COMP: usize = O_GYA + GYAS * GYA_W;
    pub const O_MATCH: usize = O_COMP + COMPS * COMP_W;
    pub const O_GLOBALS_V5: usize = O_MATCH + MATCH;
    pub const NUM_FEATURES: usize = O_GLOBALS_V5 + GLOBALS_V5;
    const _: () = assert!(NUM_FEATURES == 37_620 && O_TOPS == 19_840 && O_MY_PERM == 20_164 && O_STACK == 32_132 && O_MATCH == 37_524);
}

/// Layout v4 (ENGINE.md 22.7, `mtgz/az/layout_v4.json`), as far as the
/// widening to v5 needs it: its features, its bags and the widths of the
/// slots v5 widened, and every block's v4 offset.
pub mod v4 {
    use super::*;
    pub const BAGS: usize = 17;
    pub const PERM_W: usize = CODE + 96;
    pub const STACK_W: usize = CODE + 32;
    pub const O_BAGS: usize = O_CONTEXT + CONTEXT;
    pub const O_TOPS: usize = O_BAGS + BAGS * D;
    pub const O_MY_PERM: usize = O_TOPS + 2 * TOPS * TOP_W;
    pub const O_OPP_PERM: usize = O_MY_PERM + PERMS * PERM_W;
    pub const O_HAND: usize = O_OPP_PERM + PERMS * PERM_W;
    pub const O_STACK: usize = O_HAND + HANDS * super::v6::HAND_W;
    pub const O_TRIG: usize = O_STACK + STACKS * STACK_W;
    pub const O_LIST: usize = O_TRIG + TRIGS * super::v6::TRIG_W;
    pub const O_GYA: usize = O_LIST + LIST * super::v6::LIST_W;
    pub const O_COMP: usize = O_GYA + GYAS * GYA_W;
    pub const O_MATCH: usize = O_COMP + COMPS * COMP_W;
    pub const NUM_FEATURES: usize = O_MATCH + MATCH;
    const _: () = assert!(NUM_FEATURES == 33_652 && O_TOPS == 17_792 && O_STACK == 28_548 && O_MATCH == 33_620);
}

/// Map a layout's features block by block onto a wider layout: each block
/// `(old offset, new offset, slots, old slot width, new slot width)`, an old
/// slot's floats the first ones of the new slot.
fn project(old_features: usize, new_features: usize, blocks: &[(usize, usize, usize, usize, usize)]) -> Vec<usize> {
    let mut p = vec![usize::MAX; old_features];
    for &(o4, o5, n, w4, w5) in blocks {
        assert!(w4 <= w5);
        for s in 0..n {
            for j in 0..w4 {
                p[o4 + s * w4 + j] = o5 + s * w5 + j;
            }
        }
    }
    assert!(p.iter().all(|&i| i < new_features), "every feature is in a block");
    p
}

/// Where each layout v4 feature is in layout v5 (ENGINE.md 60.2): `p[i]` is
/// the v5 index of v4 feature `i`, which means what v4's meant. Every block
/// keeps its order; a v4 slot's floats are the first ones of the v5 slot
/// (the permanents' 148 of 172, the stack's 84 of 124), v4's bags the first
/// 17 of v5's 19, and v4's globals (the 128 and the match block) the first
/// globals of v5 in feature order (v5's own come after the match block).
/// So the v5 encoding at these indices IS the v4 encoding, and zero-core's
/// `net.widen` with `layout_v5.json` maps a v4 network's input columns the
/// same way.
pub fn v4_to_v5() -> Vec<usize> {
    project(
        v4::NUM_FEATURES,
        v5::NUM_FEATURES,
        &[
            (O_GLOBALS, O_GLOBALS, 1, GLOBALS, GLOBALS),
            (O_CONTEXT, O_CONTEXT, 1, CONTEXT, CONTEXT),
            (v4::O_BAGS, v5::O_BAGS, 1, v4::BAGS * D, v5::BAGS * D),
            (v4::O_TOPS, v5::O_TOPS, 2 * TOPS, TOP_W, TOP_W),
            (v4::O_MY_PERM, v5::O_MY_PERM, PERMS, v4::PERM_W, v5::PERM_W),
            (v4::O_OPP_PERM, v5::O_OPP_PERM, PERMS, v4::PERM_W, v5::PERM_W),
            (v4::O_HAND, v5::O_HAND, HANDS, HAND_W, HAND_W),
            (v4::O_STACK, v5::O_STACK, STACKS, v4::STACK_W, v5::STACK_W),
            (v4::O_TRIG, v5::O_TRIG, TRIGS, TRIG_W, TRIG_W),
            (v4::O_LIST, v5::O_LIST, LIST, LIST_W, LIST_W),
            (v4::O_GYA, v5::O_GYA, GYAS, GYA_W, GYA_W),
            (v4::O_COMP, v5::O_COMP, COMPS, COMP_W, COMP_W),
            (v4::O_MATCH, v5::O_MATCH, 1, MATCH, MATCH),
        ],
    )
}

//// Where each layout v5 feature is in layout v6 (ENGINE.md 100.5), as
/// [`v4_to_v5`] for v4: every block keeps its order; a v5 slot's floats are
/// the first ones of the v6 slot (the permanents' 172 of 196, the stack's
/// 124 of 204), v5's bags the first 19 of v6's 23, and v5's three global
/// blocks the same blocks of v6 (v6's own block comes after them). So the
/// v6 encoding at these indices IS the v5 encoding, and zero-core's
/// `net.widen` with `layout_v6.json` maps a v5 network's input columns the
/// same way (`layout_v6_widens_layout_v5_exactly`).
pub fn v5_to_v6() -> Vec<usize> {
    project(
        v5::NUM_FEATURES,
        v6::NUM_FEATURES,
        &[
            (O_GLOBALS, O_GLOBALS, 1, GLOBALS, GLOBALS),
            (O_CONTEXT, O_CONTEXT, 1, CONTEXT, CONTEXT),
            (v5::O_BAGS, O_BAGS, 1, v5::BAGS * D, BAGS * D),
            (v5::O_TOPS, O_TOPS, 2 * TOPS, TOP_W, TOP_W),
            (v5::O_MY_PERM, v6::O_MY_PERM, PERMS, v5::PERM_W, v6::PERM_W),
            (v5::O_OPP_PERM, v6::O_OPP_PERM, PERMS, v5::PERM_W, v6::PERM_W),
            (v5::O_HAND, v6::O_HAND, HANDS, v6::HAND_W, v6::HAND_W),
            (v5::O_STACK, v6::O_STACK, STACKS, v5::STACK_W, v6::STACK_W),
            (v5::O_TRIG, v6::O_TRIG, TRIGS, v6::TRIG_W, v6::TRIG_W),
            (v5::O_LIST, v6::O_LIST, LIST, v6::LIST_W, v6::LIST_W),
            (v5::O_GYA, v6::O_GYA, GYAS, GYA_W, GYA_W),
            (v5::O_COMP, v6::O_COMP, COMPS, COMP_W, COMP_W),
            (v5::O_MATCH, v6::O_MATCH, 1, MATCH, MATCH),
            (v5::O_GLOBALS_V5, v6::O_GLOBALS_V5, 1, GLOBALS_V5, GLOBALS_V5),
        ],
    )
}

/// Where each layout v6 feature is in layout v7 (ENGINE.md 125): every
/// block keeps its order; a v6 slot's floats are the first ones of the v7
/// slot (permanents, hand, stack, triggers and list are wider: v7's floats
/// at their ends), the globals the same blocks (v7's Cavern block after
/// them, ENGINE.md 124.2). So the v7 head at these indices IS the v6
/// encoding on every state v6 encodes alike (not a range page, where v6
/// showed the page's window and v7 absolute positions: `DIGEST_ENCODING=v6`
/// counts those), and zero-core's `net.widen` with `layout_v7.json` maps a
/// v6 network's input columns the same way
/// (`layout_v7_widens_layout_v6_exactly`).
pub fn v6_projection() -> Vec<usize> {
    project(
        v6::NUM_FEATURES,
        NUM_FEATURES,
        &[
            (O_GLOBALS, O_GLOBALS, 1, GLOBALS, GLOBALS),
            (O_CONTEXT, O_CONTEXT, 1, CONTEXT, CONTEXT),
            (O_BAGS, O_BAGS, 1, BAGS * D, BAGS * D),
            (O_TOPS, O_TOPS, 2 * TOPS, TOP_W, TOP_W),
            (v6::O_MY_PERM, O_MY_PERM, PERMS, v6::PERM_W, PERM_W),
            (v6::O_OPP_PERM, O_OPP_PERM, PERMS, v6::PERM_W, PERM_W),
            (v6::O_HAND, O_HAND, HANDS, v6::HAND_W, HAND_W),
            (v6::O_STACK, O_STACK, STACKS, v6::STACK_W, STACK_W),
            (v6::O_TRIG, O_TRIG, TRIGS, v6::TRIG_W, TRIG_W),
            (v6::O_LIST, O_LIST, LIST, v6::LIST_W, LIST_W),
            (v6::O_GYA, O_GYA, GYAS, GYA_W, GYA_W),
            (v6::O_COMP, O_COMP, COMPS, COMP_W, COMP_W),
            (v6::O_MATCH, O_MATCH, 1, MATCH, MATCH),
            (v6::O_GLOBALS_V5, O_GLOBALS_V5, 1, GLOBALS_V5, GLOBALS_V5),
            (v6::O_GLOBALS_V6, O_GLOBALS_V6, 1, GLOBALS_V6, GLOBALS_V6),
        ],
    )
}

/// Where each layout v5 feature is in layout v7: [`v5_to_v6`] then
/// [`v6_projection`] (`DIGEST_ENCODING=v5` hashes it: layout v5's recorded
/// digest while no game plays differently).
pub fn v5_projection() -> Vec<usize> {
    let (a, b) = (v5_to_v6(), v6_projection());
    a.into_iter().map(|i| b[i]).collect()
}

/// Where each layout v4 feature is in layout v7: [`v4_to_v5`] then
/// [`v5_projection`] (`DIGEST_ENCODING=v4` hashes it: layout v4's recorded
/// digest while no game plays differently).
pub fn v4_projection() -> Vec<usize> {
    let (a, b) = (v4_to_v5(), v5_projection());
    a.into_iter().map(|i| b[i]).collect()
}

// Features are exact within +-`SQUASH_FROM` (ENGINE.md 46): a 1,024-power
/// creature (P/T / 8), 2,560 total power or life (/ 20), any bag. The
/// behaviour digests' largest value is 68.1 (a 545/545 creature of random
/// play), so none of their states changes.
pub const SQUASH_FROM: f32 = 128.0;
/// No feature exceeds this magnitude: beyond `SQUASH_FROM` the log adds at
/// most ln(f32::MAX) = 88.7 (and about 24 for the engine's largest sums), and
/// the unsquashed values are at most 255 (a `u8` as it is: lands played
/// this turn) (the zero-core shards store features as float16, whose largest
/// finite value is 65,504).
pub const FEATURE_BOUND: f32 = 256.0;

/// The feature transform (ENGINE.md 46): `v` within +-[`SQUASH_FROM`]; beyond,
/// `sign(v) (SQUASH_FROM + ln(1 + |v| - SQUASH_FROM))` (continuous, slope 1
/// at the threshold, monotone): 2^31 power / 8 is 147.4, every power summed
/// (192 x 2^31 / 20) 151.7, f32::MAX 216.7; an infinity (never written)
/// [`FEATURE_BOUND`]. A NaN stays NaN (a bug, never hidden: the fuzzer and
/// zero-core's guard refuse it).
#[inline]
pub fn squash(v: f32) -> f32 {
    let a = v.abs();
    if !(a > SQUASH_FROM) {
        return v;
    }
    (SQUASH_FROM + (a - SQUASH_FROM).ln_1p()).min(FEATURE_BOUND).copysign(v)
}


/// Offsets inside a list slot (after its card code). A decision's list:
/// `PRESENT`, `OPTION`, `COPIES` (copies in the list / 4). Sideboarding's
/// pool list (M8b, ENGINE.md 36.7): `COPIES` = copies in the pool / 4 (0 for
/// a basic land: any number), the rest below. A graveyard list (ENGINE.md
/// 65.10: a graveyard-card choice or target), the graveyards in order, the
/// viewer's first: `THEIRS`, `CHOSEN` in the floats a pool list's
/// `IN_DECK` and `AT_START` use (a list is one or the other).
pub mod list {
    pub const PRESENT: usize = 0;
    /// Its `LIBRARY` id is an option of the viewer's decision.
    pub const OPTION: usize = 1;
    pub const COPIES: usize = 2;
    /// A graveyard list: the card is in the opponent's graveyard (else the
    /// viewer's).
    pub const THEIRS: usize = 3;
    /// A graveyard list: the card is chosen for a delve in progress
    /// (`Mark::DelveExile`: exiled as the payment ends, ENGINE.md 65.3).
    pub const CHOSEN: usize = 4;
    /// The fourth slot's ability choice: the option's ability's index in the
    /// definition that has it, (+ 1) / 4 (ENGINE.md 100.2).
    pub const ABILITY: usize = 3;
    /// Copies in the deck being built / 4.
    pub const IN_DECK: usize = 3;
    /// Copies in the deck of the last game / 4.
    pub const AT_START: usize = 4;
    /// One of the viewer's first picks (part b: hidden from the opponent).
    pub const FIRST_PICK: usize = 5;
    /// A basic land (any number may be in a deck, CR 100.2b).
    pub const BASIC: usize = 6;
    /// Decided: at or before the last entry changed (entries change in
    /// increasing order).
    pub const DECIDED: usize = 7;
    /// Layout v7 (ENGINE.md 125), floats 8-11 (the slot's new end): a pick in
    /// progress of the pending decision's frame (`tail_encode::Picks`): the
    /// times this card was picked / 4, its rank (its first pick, 1-based) / 8.
    pub const PICKED: usize = 8;
    pub const PICK_RANK: usize = 9;
}

/// Offsets inside a hand slot (after its card code; layout v4's floats 0-7, layout v7's 8-11).
pub mod hand {
    pub const PRESENT: usize = 0;
    /// Copies of its definition in the hand / 4.
    pub const COPIES: usize = 1;
    /// Its `HAND` / `HAND_ABILITY` id is an option of the viewer's decision.
    pub const LEGAL: usize = 2;
    pub const ABILITY_LEGAL: usize = 3;
    /// The opponent knows it.
    pub const OPP_KNOWS: usize = 4;
    pub const LAND: usize = 5;
    /// What its `HAND` id casts or plays: its front face, its other face.
    pub const FRONT: usize = 6;
    pub const OTHER: usize = 7;
    /// Layout v7 (ENGINE.md 125): picked by the pending decision's frame (`list::PICKED`).
    pub const PICKED: usize = 8;
    pub const PICK_RANK: usize = 9;
}

/// Offsets inside a waiting trigger's slot (after its card code; both players' triggers,
/// `triggers` and `opponent_triggers`).
pub mod trig {
    use super::super::tail_encode::{ev, rf};
    pub const PRESENT: usize = 0;
    /// Its slot in its definition's triggers, (k + 1) / 4.
    pub const SLOT: usize = 1;
    /// Its `TRIGGER` id is an option of the viewer's decision.
    pub const LEGAL: usize = 2;
    /// Layout v7 (ENGINE.md 125), after v6's four floats: its source object
    /// (`tail_encode::rf`) and its event (`tail_encode::ev`: "that player",
    /// "that creature", "that much").
    pub const SOURCE: usize = 4;
    pub const EV: usize = SOURCE + rf::W;
    pub const END: usize = EV + ev::W;
}

/// Offsets inside the match block (layout v4, M8b, ENGINE.md 36.7). "Me" is
/// the viewer.
pub mod mtch {
    /// A best-of-three match (else one game).
    pub const BO3: usize = 0;
    /// The current (or last) game's number / 3.
    pub const GAME: usize = 1;
    /// Game wins / 2: mine, the opponent's; drawn games / 3.
    pub const MY_WINS: usize = 2;
    pub const OPP_WINS: usize = 3;
    pub const DRAWS: usize = 4;
    /// Sideboarding now; I sideboard first (I choose who takes the first
    /// turn of the next game, CR 103.1); I have chosen my deck.
    pub const SIDEBOARDING: usize = 5;
    pub const SB_FIRST: usize = 6;
    pub const SB_DONE: usize = 7;
    /// My deck's size / 40 (being built, while I sideboard), the
    /// opponent's last deck's size / 40 (open decklists).
    pub const MY_DECK: usize = 8;
    pub const OPP_DECK: usize = 9;
    /// Per game 0..2: 3 floats, I won, I lost, drawn (games played).
    pub const RESULTS: usize = 10;
    /// Per game 0..2 played: I took the first turn; I chose who did (not a
    /// constructed best-of-three's game 1: ENGINE.md 130).
    pub const STARTED: usize = 19;
    pub const CHOSE: usize = 22;
    /// The entry (k + 1) / 64 the pending `SideboardCount` is about (mine),
    /// and the last entry changed (k + 1) / 64.
    pub const COUNT_ENTRY: usize = 25;
    pub const LAST_ENTRY: usize = 26;
    pub const END: usize = 27;
    /// The public-state gate's fixes (ENGINE.md 58.8) in the match block's
    /// spare floats 27-30, game facts written by `Game::encode_features` (the
    /// token network reads the globals and the match block as one input,
    /// `TokenNet.g`): spells cast this turn / 4 by the viewer, by the opponent
    /// (squashed; storm, prowess, Cori-Steel Cutter's flurry, CR 702.40); their
    /// energy counters / 4 (squashed, CR 122.1). Float 31 stays the match's.
    pub const SPELLS: usize = 27;
    pub const ENERGY: usize = 29;
    pub const GAME_END: usize = 31;
}
const _: () = assert!(mtch::END <= mtch::SPELLS && mtch::ENERGY + 2 == mtch::GAME_END && mtch::GAME_END <= MATCH);

/// Offsets inside a companion slot (after its card code; layout v4).
pub mod comp {
    /// A revealed companion (CR 103.2b).
    pub const PRESENT: usize = 0;
    /// Still outside the game with its special action not taken (116.2g).
    pub const AVAILABLE: usize = 1;
    /// The special action is an option of the viewer's pending decision.
    pub const LEGAL: usize = 2;
    /// Put into its owner's hand (it is in the game: 702.139c).
    pub const IN_GAME: usize = 3;
}

/// Bags (each `D` wide, 0.25 per card).
pub mod bag {
    pub const MY_HAND: usize = 0;
    pub const MY_BATTLEFIELD: usize = 1;
    pub const OPP_BATTLEFIELD: usize = 2;
    pub const MY_GRAVEYARD: usize = 3;
    pub const OPP_GRAVEYARD: usize = 4;
    pub const MY_EXILE: usize = 5;
    pub const OPP_EXILE: usize = 6;
    pub const MY_LIBRARY: usize = 7;
    /// The opponent's hand and library cards the viewer does not know
    /// exactly (open decklists: their identities as a multiset). With hidden
    /// decks (a best-of-three match, ENGINE.md 36.11): the candidates, the
    /// cards of their pool the viewer knows of (but basic lands) less those
    /// the viewer knows are elsewhere (their cards it knows in the game,
    /// its clouds' identities, a revealed companion).
    pub const OPP_HIDDEN: usize = 8;
    pub const OPP_HAND_KNOWN: usize = 9;
    /// Identities the viewer's clouds place in the opponent's hand.
    pub const OPP_HAND_CLOUD: usize = 10;
    pub const MY_LIBRARY_KNOWN: usize = 11;
    /// The opponent's library cards known exactly, plus the identities the
    /// viewer's clouds place in it.
    pub const OPP_LIBRARY_KNOWN: usize = 12;
    /// Emblems (CR 114), by the identity of the card that made them.
    pub const MY_EMBLEMS: usize = 13;
    pub const OPP_EMBLEMS: usize = 14;
    /// M8b (ENGINE.md 36.7): the opponent's pool as the viewer knows it
    /// (best-of-one, open decklists: all of it; best-of-three: but their
    /// first picks not revealed in an earlier game, ENGINE.md 36.11).
    pub const OPP_POOL: usize = 15;
    /// The identities the opponent revealed (made public) in earlier games
    /// of the match; in a constructed best-of-three the earlier post-sideboard
    /// games' only (ENGINE.md 130: game 1's are cards of the public main).
    pub const OPP_REVEALED: usize = 16;
    /// Layout v5 (ENGINE.md 60): the cards in exile the viewer may play (a
    /// permission: impulse draw, Fallen Shinobi, Dauthi Voidwalker, an
    /// adventure, Elite Spellbinder's; `Game::exile_permission`), and those
    /// the opponent may play; a face-down one only where the viewer knows it
    /// (the count of each player's is `g5::EXILE_PLAY`).
    pub const MY_EXILE_PLAY: usize = 17;
    pub const OPP_EXILE_PLAY: usize = 18;
    /// Layout v6 (ENGINE.md 100.5): the exiled cards a stack item targets or
    /// noted, both players' items, 0.25 per reference (Blade of the Swarm's
    /// target, Close Encounter's chosen card: CR 115.1, 607.2a); a face-down
    /// one only where the viewer knows it. Each item's count and its first
    /// exiled target and noted object are its stack status
    /// (`stack::TARGETS_EXILED` ..).
    pub const EXILE_REFS: usize = 19;
    /// The phased-out permanents (CR 702.26b: treated as though they don't
    /// exist; they phase in at their controller's next untap step) the
    /// viewer controls, those the opponent controls (a face-down one by
    /// identity only where the viewer knows it); their counts are
    /// `g6::PHASED`.
    pub const MY_PHASED: usize = 20;
    pub const OPP_PHASED: usize = 21;
    /// The viewer's hand cards the opponent knows (every one, past the 16
    /// hand slots too, whose `HAND` status 4 says it per slot; workstream
    /// C's gap, ENGINE.md 100.3).
    pub const MY_HAND_KNOWN: usize = 22;
}
const _: () = assert!(bag::MY_HAND_KNOWN + 1 == BAGS && bag::OPP_EXILE_PLAY + 1 == v5::BAGS);

/// Offsets inside a permanent's status (after its card code).
pub mod perm {
    pub const PRESENT: usize = 0;
    pub const TAPPED: usize = 1;
    pub const DAMAGE: usize = 2;
    pub const POWER: usize = 3;
    pub const TOUGHNESS: usize = 4;
    pub const SICK: usize = 5;
    pub const ATTACKING: usize = 6;
    pub const BLOCKED: usize = 7;
    pub const BLOCKING: usize = 8;
    /// (slot + 1) / 32 of the attacker it blocks.
    pub const BLOCKING_SLOT: usize = 9;
    /// It had first strike or double strike as this combat's first combat
    /// damage step began (CR 510.4; before ENGINE.md 151.5: it dealt
    /// first-strike combat damage).
    pub const STRUCK_FIRST: usize = 10;
    /// The potential blocker the pending `DeclareBlockers` decision is about.
    pub const ASKED_BLOCKER: usize = 11;
    /// The attacker / the blocker of the pending `AssignDamage` decision.
    pub const DAMAGE_ATTACKER: usize = 12;
    pub const DAMAGE_BLOCKER: usize = 13;
    /// Its slot id (`MY_PERM` / `OPP_PERM`) is an option of the viewer's decision.
    pub const OPTION: usize = 14;
    /// `ACTIVATE` options of abilities 0..3 (the viewer's permanents).
    pub const ACTIVATE: usize = 15;
    pub const TARGETED: usize = 19;
    pub const BLOCKERS: usize = 20;
    pub const KEYWORDS: usize = 21;
    pub const TOKEN: usize = 36;
    pub const NEW: usize = 37;
    pub const STOLEN: usize = 38;
    /// Loyalty counters / 8 (CR 306.5c).
    pub const LOYALTY: usize = 39;
    /// A planeswalker whose loyalty ability may still be activated this
    /// turn (CR 606.3).
    pub const LOYALTY_READY: usize = 40;
    /// An attacking creature attacking a planeswalker (not the player), and
    /// that planeswalker's slot (slot + 1) / 32 (CR 506.3, 508.1b).
    pub const ATTACKS_WALKER: usize = 41;
    pub const ATTACKS_SLOT: usize = 42;
    /// Creatures attacking this planeswalker / 4.
    pub const ATTACKED_BY: usize = 43;
    /// The attacker the pending `AttackTarget` decision is about.
    pub const ASKED_ATTACKER: usize = 44;
    /// Lore counters / 4 (a Saga, CR 714.3).
    pub const LORE: usize = 45;
    /// Its back face is up (transformed, CR 701.27g; an MDFC's back face).
    pub const BACK_FACE: usize = 46;
    /// M7b part 3: a copy effect applies to it (CR 707): its descriptor is
    /// the copied face's; `COPY_OF` (32 floats) is the identity of what it
    /// copies, as the card code's digits.
    pub const COPY: usize = 47;
    pub const COPY_OF: usize = 48;
    /// Attached to a permanent (an Equipment, a bestowed Aura: CR 301.5,
    /// 702.103), that permanent's slot ((slot + 1) / 32), and whether the
    /// viewer's opponent controls it.
    pub const ATTACHED: usize = 80;
    pub const ATTACHED_SLOT: usize = 81;
    pub const ATTACHED_OPP: usize = 82;
    /// Prepared (CR 722.3a): a copy of its prepare spell in exile may be
    /// cast.
    pub const PREPARED: usize = 83;
    /// M7b part 3b (ENGINE.md 27): its ward abilities / 2 (its own and
    /// those a permanent its controller controls gives it, CR 702.21), the
    /// largest ward mana cost's mana value / 4, the largest ward life cost
    /// / 4, a ward cost of discarding a card.
    pub const WARD: usize = 84;
    pub const WARD_MANA: usize = 85;
    pub const WARD_LIFE: usize = 86;
    pub const WARD_DISCARD: usize = 87;
    /// It lost all abilities (CR 613.1f; Tishana's Tidebinder).
    pub const LOST_ABILITIES: usize = 88;
    /// Goaded (CR 701.38: it attacks each combat if able).
    pub const GOADED: usize = 89;
    /// It is exiled if it would leave the battlefield (From the Catacombs).
    pub const EXILE_IF_LEAVES: usize = 90;
    /// The public-state gate's fixes (ENGINE.md 58.8), in layout v4's spare
    /// status floats 91-95 (no width or offset changed): it can't block, it
    /// can't be blocked (rules effects, CR 509.1b; `Game::flags_of`); its
    /// counters other than +1/+1, -1/-1, loyalty and lore / 4 (stun, keyword
    /// and named counters: charge, oil, ...; CR 122); the cards exiled with
    /// it / 4 (`Game::links`: they return when it leaves, CR 610.3, 607.2a);
    /// it has protection from something (printed or from an effect, CR
    /// 702.16). Also (58.8) the descriptor's card types and colours are the
    /// permanent's as they are (layers 4 and 5: an animated land is a
    /// creature, Painter's Servant's colour), not its card's.
    pub const CANT_BLOCK: usize = 91;
    pub const CANT_BE_BLOCKED: usize = 92;
    pub const OTHER_COUNTERS: usize = 93;
    pub const EXILED_WITH: usize = 94;
    pub const PROTECTED: usize = 95;
    /// Layout v5 (ENGINE.md 60), status 96-119 (the slot's new end): the
    /// rules effects "it attacks each combat if able" (not goad, `GOADED`)
    /// and "if it would die, exile it instead" on it / 2 (squashed counts:
    /// one more always shows); the effects that change its subtypes / 2
    /// (layer 4: "it's a Zombie in addition", "becomes a 3/3 Elemental"; its
    /// card's subtypes are its identity's).
    pub const MUST_ATTACK: usize = 96;
    pub const EXILE_IF_DIES: usize = 97;
    pub const SUBTYPES: usize = 98;
    /// It entered evoked (CR 702.74a), it escaped (702.138c), it is
    /// monstrous (701.37b).
    pub const EVOKED: usize = 99;
    pub const ESCAPED: usize = 100;
    pub const MONSTROUS: usize = 101;
    /// The player chosen as it entered (CR 614.12; True-Name Nemesis,
    /// Dauthi Voidwalker): 1 the viewer, -1 the opponent.
    pub const CHOSEN_PLAYER: usize = 102;
    /// Its exhaust abilities activated / 2 (CR 702.177a).
    pub const EXHAUSTED: usize = 103;
    /// The colour chosen as it entered (W U B R G, one-hot; CR 614.12).
    pub const CHOSEN_COLOR: usize = 104;
    /// Exerted (CR 701.39: it won't untap during its controller's next
    /// untap step).
    pub const EXERTED: usize = 109;
    /// Times its abilities resolved this turn / 4 ("the second time this
    /// ability has resolved this turn"); its optional "only once each turn"
    /// actions done this turn / 2.
    pub const RESOLVED: usize = 110;
    pub const DONE_ONCE: usize = 111;
    /// The first spare status float of layout v5 (112..119 spare, never set:
    /// layout v6's floats are at the slot's new end).
    pub const V5_END: usize = 112;
    /// Layout v6 (ENGINE.md 100.5), status 120-143 (the slot's new end): it
    /// entered as a spell cast for its warp cost (CR 702.185a,
    /// `Mark::WarpCast`); its regeneration shields / 2 (701.19a); the mana
    /// spent to cast it / 8 (601.2h, `Mark::ManaSpent`; squashed).
    pub const WARP_CAST: usize = 120;
    pub const REGEN: usize = 121;
    pub const MANA_SPENT: usize = 122;
    /// Legendary as it is (CR 205.4: its definition's supertypes and a copy's
    /// "except it's legendary", 707.9b); the code's float 47 is its copiable
    /// definition's, as its name is.
    pub const LEGENDARY: usize = 123;
    /// Triggered abilities an effect gave it / 2 (`Mark::Granted`, CR
    /// 613.1f); activated abilities it has from another permanent / 2 (an
    /// Equipment's, a static ability's: `Game::granted_activated`, 301.5).
    pub const GRANTED_TRIGGERS: usize = 124;
    pub const GRANTED_ACTIVATED: usize = 125;
    /// The spells on the stack cast for an alternative cost its static
    /// ability gave them / 2 (`Mark::AltGranted`; Tannuk's warp, CR 118.9,
    /// 400.7g).
    pub const GRANTS_ALT: usize = 126;
    /// The stack items that noted it / 2 (Close Encounter's chosen creature,
    /// emerge's sacrifice, station's tapped creature: CR 607.2a).
    pub const NOTED: usize = 127;
    /// It entered the battlefield this turn (`Obj::entered`; `NEW` is
    /// "under its controller's control since this turn", CR 302.6).
    pub const ENTERED: usize = 128;
    /// ENGINE.md 100.5.1: an activated ability its copiable values have by a
    /// copy effect's exception ("becomes a copy of ..., except it has this
    /// ability", CR 707.9b; Thespian's Stage), not its identity's: (the
    /// ability's place in its list + 1) / 8 (its `ACTIVATE` slot); whose
    /// ability it is is `g6::KEPT_FROM` (one such ability a table,
    /// `add_kept_ability_defs`).
    pub const KEPT_ABILITY: usize = 129;
    /// ENGINE.md 100.5.1: its control-changing effects (CR 613.1b, 613.7)
    /// beyond the controller they give it now: `CONTROL_EOT`, the player of
    /// an "until end of turn" one that decides its controller until the turn
    /// ends (514.2; 1 the viewer, -1 the opponent, 0 none); `CONTROL_LASTING`,
    /// the player that decides it once those end (its owner, whoever it
    /// entered under, the latest lasting effect: 1 / -1, 0 when no control
    /// effect applies to it). On an Aura that says "you control enchanted
    /// permanent", `AURA_CONTROL` places its effect among those of the
    /// permanent it enchants: 0.5 later than the lasting one, 1 later than an
    /// "until end of turn" one too (0: a later lasting effect overrides it
    /// for good).
    pub const CONTROL_EOT: usize = 130;
    pub const CONTROL_LASTING: usize = 131;
    pub const AURA_CONTROL: usize = 132;
    /// ENGINE.md 124.2: the creature type chosen as it entered (CR 614.12,
    /// 205.3m; Cavern of Souls): its `doomsday_b::CREATURE_TYPES_CR` index
    /// + 1 in `TYPE_BITS` binary digits, least significant first (0: none).
    pub const CHOSEN_CREATURE_TYPE: usize = 133;
    /// The first spare status float of layout v6 (142..143 spare).
    pub const V6_END: usize = CHOSEN_CREATURE_TYPE + super::TYPE_BITS;
    /// Layout v7 (ENGINE.md 125), status 144.. (the slot's new end). Lane A's
    /// picks in progress (`tail_encode::Picks`): its rank (its first pick,
    /// 1-based) / 8 (squashed), the times the frame player and the other
    /// picked it / 2 (votes count).
    pub const V7: usize = 144;
    pub const PICK_RANK: usize = V7;
    pub const PICKS_ME: usize = V7 + 1;
    pub const PICKS_OPP: usize = V7 + 2;
    /// The keywords outside `KWS` (Infect, Shadow, Plainswalk, Islandwalk,
    /// Swampwalk, Mountainwalk, Forestwalk: `kw_float`, an exhaustive match).
    pub const KW_V7: usize = V7 + 3;
    pub const KW_V7_N: usize = 7;
    /// `Mark::ChosenName` (Anointed Peacekeeper, Disruptor Flute; ENGINE.md 123,
    /// 125.11): a name was chosen; it is a name no object of the game can have
    /// (`NO_NAME`, one shared value: ENGINE.md 123.4); else the face named - its
    /// card's identity (32 digits) and which face of it (`name_face`: the card or
    /// a token, a back face, an Adventure, a prepare spell, a split card's left or
    /// right half, a bestowed face; 3 bits), so a split card's two halves are two
    /// names.
    pub const CHOSEN_NAME: usize = KW_V7 + KW_V7_N;
    pub const CHOSEN_NAME_NONE: usize = CHOSEN_NAME + 1;
    pub const CHOSEN_NAME_DIGITS: usize = CHOSEN_NAME + 2;
    pub const CHOSEN_NAME_FACE: usize = CHOSEN_NAME_DIGITS + 32;
    /// `Mark::Entered`: it entered with an additional cost paid more than 255
    /// times or an X above 63 (its enters note's `ENTER_BIG`): the times / 8
    /// and X / 8 (squashed).
    pub const ENTERED_BIG: usize = CHOSEN_NAME_FACE + 3;
    pub const ENTERED_TIMES: usize = ENTERED_BIG + 1;
    pub const ENTERED_X: usize = ENTERED_BIG + 2;
    /// `Mark::UsedTurn` of this turn (Serra Paragon's "once during each of
    /// your turns" used), `Mark::Harnessed`, `Mark::Boasted` this turn.
    pub const USED_TURN: usize = ENTERED_BIG + 3;
    pub const HARNESSED: usize = USED_TURN + 1;
    pub const BOASTED: usize = USED_TURN + 2;
    /// `Mark::KickerX`: kicked with this X (present, X / 8 squashed).
    pub const KICKER_X: usize = USED_TURN + 3;
    pub const KICKER_X_VAL: usize = KICKER_X + 1;
    /// `Mark::Saddled` this turn.
    pub const SADDLED: usize = KICKER_X + 2;
    /// `Mark::ModesUsed`: the modes chosen so far (8 bits).
    pub const MODES_USED: usize = SADDLED + 1;
    /// `Mark::Parity`: chosen, and odd.
    pub const PARITY: usize = MODES_USED + 8;
    pub const PARITY_ODD: usize = PARITY + 1;
    /// `Mark::LookedHand`, `Mark::DelveLate`, `Mark::DealtDamage` this turn,
    /// `Mark::PriestPending`, `Mark::NotSorceryTiming`.
    pub const LOOKED_HAND: usize = PARITY + 2;
    pub const DELVE_LATE: usize = LOOKED_HAND + 1;
    pub const DEALT_DAMAGE: usize = LOOKED_HAND + 2;
    pub const PRIEST_PENDING: usize = LOOKED_HAND + 3;
    pub const NOT_SORCERY: usize = LOOKED_HAND + 4;
    /// `Mark::Converge`: present, the colours of mana spent (W U B R G).
    pub const CONVERGE: usize = LOOKED_HAND + 5;
    pub const CONVERGE_COLORS: usize = CONVERGE + 1;
    /// `Mark::Exhausted(k)` per exhaust ability k (8 bits; `perm::EXHAUSTED`
    /// is their count).
    pub const EXHAUSTED_K: usize = CONVERGE_COLORS + 5;
    pub const EXHAUSTED_K_N: usize = 8;
    pub const V7_END: usize = EXHAUSTED_K + EXHAUSTED_K_N;
}
const _: () = assert!(
    CODE + perm::PROTECTED + 1 == v4::PERM_W
        && perm::MUST_ATTACK == 96
        && CODE + perm::WARP_CAST == v5::PERM_W
        && CODE + perm::V6_END <= v6::PERM_W
        && CODE + perm::V7 == v6::PERM_W
);

/// Offsets inside a stack slot's status (after its card code).
pub mod stack {
    /// M7b part 3: a copy of a spell (CR 707.10), the times an additional
    /// cost was paid / 4 (replicate, squad, offspring), a bestowed Aura
    /// spell (702.103b).
    pub const COPY: usize = 24;
    pub const TIMES: usize = 25;
    pub const BESTOWED: usize = 26;
    /// M7b part 3b: another stack item targets it (CR 115.7); a spell that
    /// can't be countered (101.2); an ability's index in its card's list
    /// ((index + 1) / 8: which triggered or activated ability; a ward
    /// trigger is one of its card's triggers); an ability of a card in a
    /// graveyard (ENGINE.md 27.5).
    pub const TARGETED: usize = 27;
    pub const UNCOUNTERABLE: usize = 28;
    pub const SLOT: usize = 29;
    pub const GRAVEYARD: usize = 30;
    /// The public-state gate's fix (ENGINE.md 58.8), layout v4's spare float
    /// 31: the value of X / 8 (squashed; CR 107.3a: announced as it was cast or
    /// activated).
    pub const X: usize = 31;
    /// Layout v5 (ENGINE.md 60), status 32-71 (the slot's new end): the
    /// times mode k was chosen / 2, k = 0..7 (CR 700.2; Prismari Charm,
    /// Kolaghan's Command; "the same mode more than once": the Confluences).
    pub const MODES: usize = 32;
    pub const MODES_N: usize = 8;
    /// Cast for an alternative cost (CR 118.9: Force of Will's and Daze's
    /// pitch, evoke, dash, ...), and which one ((k + 1) / 4).
    pub const ALT: usize = 40;
    pub const ALT_INDEX: usize = 41;
    /// How it was cast (`CastFrom`, one-hot; from hand: none): flashback
    /// (its flashback cost), flashback with the choice of its mana cost too
    /// (Snapcaster Mage on a card with flashback), escape, with a permission
    /// from exile (impulse draw, Elite Spellbinder's tax, airbending), another
    /// graveyard route (retrace, mayhem, Serra Paragon), miracle, the top of
    /// its library (Bolas's Citadel); without paying its mana cost.
    pub const FROM: usize = 42;
    pub const FROM_N: usize = 7;
    pub const FREE: usize = 49;
    /// The zone it was cast from (one-hot: a graveyard, exile, a library,
    /// another zone but a hand; from hand: none).
    pub const ORIGIN: usize = 50;
    /// Cards exiled for delve / 4 (CR 702.66; Murktide Regent's counters).
    pub const DELVED: usize = 54;
    /// A triggered ability's event amount / 8 ("that much"; squashed).
    pub const AMOUNT: usize = 55;
    /// It is exiled instead of being put into a graveyard as it leaves (a
    /// permission's or an effect's); it was cast with flashback (CR
    /// 702.34a: exiled too).
    pub const EXILED_AFTER: usize = 56;
    pub const FLASHBACK: usize = 57;
    /// Permanents a trigger noted / 4 (Dack Fayden's emblem).
    pub const NOTED: usize = 58;
    /// Divided damage (CR 601.2d): the amounts for its first two targets / 8.
    pub const DIVISION: usize = 59;
    /// Ninjutsu (CR 702.49c): the creature it puts onto the battlefield
    /// attacking, and attacking a planeswalker.
    pub const ATTACK_AS: usize = 61;
    pub const ATTACK_WALKER: usize = 62;
    /// Cards spliced onto it / 4 (CR 702.47).
    pub const SPLICED: usize = 63;
    /// The first spare status float of layout v5 (64..71 spare, never set:
    /// layout v6's floats are at the slot's new end).
    pub const V5_END: usize = 64;
    /// Layout v6 (ENGINE.md 100.5), status 72-151 (the slot's new end): its
    /// targets that are exiled cards / 4 (Blade of the Swarm's "target
    /// exiled card with warp", CR 115.1), the exiled cards it noted / 4
    /// (Close Encounter's warped card); all of them are in the bag
    /// `bag::EXILE_REFS` by identity.
    pub const TARGETS_EXILED: usize = 72;
    pub const NOTED_EXILED: usize = 73;
    /// Its first target that is an exiled card: present, the viewer's
    /// opponent owns it, its identity (the card code's 32 one-hot digits).
    pub const EXILE_TARGET: usize = 74;
    /// Its first noted object (`StackItem::noted`, CR 607.2a): a permanent
    /// (the viewer's, the opponent's: 2 floats) and its slot ((slot + 1) /
    /// 32; 0 past the 32 slots), or a card elsewhere (exile, a graveyard, a
    /// hidden zone where the viewer knows it), its owner the viewer's
    /// opponent, and its identity (32 digits).
    pub const NOTED_PERM: usize = 108;
    pub const NOTED_SLOT: usize = 110;
    pub const NOTED_CARD: usize = 111;
    pub const NOTED_THEIRS: usize = 112;
    pub const NOTED_DIGITS: usize = 113;
    /// Cast for an alternative cost a permanent's static ability gave it
    /// (`Mark::AltGranted`, CR 118.9; Tannuk's warp): that permanent's
    /// slot ((slot + 1) / 32), and the viewer's opponent controls it.
    pub const ALT_GRANTED: usize = 145;
    pub const ALT_GRANTER_SLOT: usize = 146;
    pub const ALT_GRANTER_OPP: usize = 147;
    /// ENGINE.md 100.5.1: the mana spent to cast it / 8 (a spell; CR 601.2h,
    /// `Mark::ManaSpent`; squashed: Unravel's "less than its mana value").
    pub const MANA_SPENT: usize = 148;
    /// The first spare status float of layout v6 (149..151 spare).
    pub const V6_END: usize = 149;
    /// Layout v7 (ENGINE.md 125), status 152.. (the slot's new end): an
    /// ability's source object (`tail_encode::rf`), a triggered ability's
    /// event (`tail_encode::ev`), the target requirement of its first two
    /// targets ((r + 1) / 8; the rest are `stack_relations` tokens), and the
    /// marks of a spell: converge's colours spent so far (`ConvergePending`)
    /// and spent (`Converge`), the mana value cap of a permission's X
    /// (`MvCap`, / 8), mana that gives haste spent on it, cast when a
    /// sorcery couldn't have been, cast from its caster's hand free.
    pub const V7: usize = 152;
    pub const SOURCE: usize = V7;
    pub const EV: usize = SOURCE + super::super::tail_encode::rf::W;
    pub const TARGET_REQ: usize = EV + super::super::tail_encode::ev::W;
    pub const CONVERGE_PENDING: usize = TARGET_REQ + 2;
    pub const CONVERGE_PENDING_COLORS: usize = CONVERGE_PENDING + 1;
    pub const CONVERGE: usize = CONVERGE_PENDING + 6;
    pub const CONVERGE_COLORS: usize = CONVERGE + 1;
    pub const MV_CAP: usize = CONVERGE + 6;
    pub const MV_CAP_VAL: usize = MV_CAP + 1;
    pub const HASTE_MANA: usize = MV_CAP + 2;
    pub const NOT_SORCERY: usize = HASTE_MANA + 1;
    pub const FREE_FROM_HAND: usize = HASTE_MANA + 2;
    pub const V7_END: usize = FREE_FROM_HAND + 1;
}
const _: () = assert!(
    CODE + stack::X + 1 == v4::STACK_W
        && stack::MODES == 32
        && CODE + stack::TARGETS_EXILED == v5::STACK_W
        && stack::EXILE_TARGET + 34 == stack::NOTED_PERM
        && stack::NOTED_DIGITS + 32 == stack::ALT_GRANTED
        && CODE + stack::V6_END <= v6::STACK_W
        && CODE + stack::V7 == v6::STACK_W
);

/// Offsets inside the globals of layout v5 (ENGINE.md 60; the block at
/// [`O_GLOBALS_V5`], after the match block): per player, viewer first
/// (`g5[PLAYER * side + ..]`), then the game's (`g5[GAME + ..]`).
pub mod g5 {
    /// Floats per player (22 used, 2 spare).
    pub const PLAYER: usize = 24;
    /// Cards drawn this turn / 4, in the draw step / 2 (Orcish Bowmasters,
    /// Sylvan Library); noncreature spells cast this turn / 4 (prowess,
    /// Monastery Mentor); spells cast this game / 16 (all squashed).
    pub const DRAWN: usize = 0;
    pub const DRAW_STEP: usize = 1;
    pub const NONCREATURE: usize = 2;
    pub const SPELLS_GAME: usize = 3;
    /// Gained life this turn; can't gain life (Screaming Nemesis).
    pub const GAINED_LIFE: usize = 4;
    pub const CANT_GAIN: usize = 5;
    /// Creatures declared as attackers this turn / 4 (raid; "a turn you
    /// attacked with a Ninja").
    pub const ATTACKED: usize = 6;
    /// May play from their graveyard this turn (Yawgmoth's Will); cards
    /// going to their graveyard this turn are exiled instead.
    pub const GY_PLAY: usize = 7;
    pub const GY_EXILE: usize = 8;
    /// The city's blessing (CR 702.131b); protection from everything
    /// (702.16j: The One Ring).
    pub const CITY: usize = 9;
    pub const PROTECTED: usize = 10;
    /// The pool's colorless mana that pays only for artifacts / 4
    /// (Mishra's Workshop), its red mana that gives haste / 4 (Arena of
    /// Glory).
    pub const POOL_ART: usize = 11;
    pub const POOL_HASTE: usize = 12;
    /// Their delayed triggered abilities waiting / 4 (CR 603.7: Mana
    /// Drain's mana, Sneak Attack's sacrifice, a Bauble's draw).
    pub const DELAYED: usize = 13;
    /// The cards in exile they may play / 4 (face down included: the
    /// identities are `bag::*_EXILE_PLAY`).
    pub const EXILE_PLAY: usize = 14;
    /// Their graveyard's cards discarded this turn / 4 (mayhem, CR
    /// 702.187b).
    pub const DISCARDED: usize = 15;
    /// ENGINE.md 72: per position k of the top three of their library
    /// (`TOPS`, top first), whether they (its owner) know the card there
    /// and whether the other player does. Who knows is public (a look, a
    /// put-back, a surveil kept on top, a shuffle are seen), what it is is
    /// not: the tops block shows the card only to a viewer who knows it.
    pub const TOP_OWNER: usize = 16;
    pub const TOP_OTHER: usize = TOP_OWNER + super::TOPS;
    pub const PLAYER_END: usize = TOP_OTHER + super::TOPS;
    /// The game's: the last normal turn was the viewer's (CR 500.7: the
    /// extra-turn order), additional combat phases to follow / 2 (500.8).
    pub const GAME: usize = 2 * PLAYER;
    pub const NORMAL: usize = GAME;
    pub const EXTRA_COMBATS: usize = GAME + 1;
    /// ENGINE.md 151.4 (a spare float of v5's): the declare blockers and
    /// combat damage steps follow though no creature is attacking - one was
    /// declared as an attacker or put onto the battlefield attacking in this
    /// declare attackers step and has left combat (CR 508.8; while one is
    /// attacking, its attacking flag says so).
    pub const COMBAT_GOES_ON: usize = GAME + 2;
    /// The first spare game float (51..63 spare).
    pub const GAME_END: usize = GAME + 3;
}
const _: () = assert!(g5::PLAYER_END <= g5::PLAYER && g5::GAME_END <= GLOBALS_V5);

/// Offsets inside the globals of layout v6 (ENGINE.md 100.5; the block at
/// [`O_GLOBALS_V6`], after v5's): per player, viewer first
/// (`g6[PLAYER * side + ..]`), then the game's (`g6[GAME + ..]`).
pub mod g6 {
    /// Floats per player (10 used: 0-8 and `DEALT` 31; 22 spare, then `POOL_KINDS`).
    pub const PLAYER: usize = 128;
    /// An artifact entered the battlefield under their control this turn
    /// (`Player::artifact_entered`; Mechan Shieldmate).
    pub const ARTIFACT_ENTERED: usize = 0;
    /// The life they gained this turn / 4 (squashed; Haliya, Guided by
    /// Light's "3 or more life this turn"; `g5::GAINED_LIFE` is whether).
    pub const LIFE_GAINED: usize = 1;
    /// Their phased-out permanents / 4, and those of them that phased out
    /// indirectly / 4 (with what they are attached to: they phase in with
    /// it, CR 702.26e, h); the identities are `bag::*_PHASED` (squashed).
    pub const PHASED: usize = 2;
    pub const PHASED_INDIRECT: usize = 3;
    /// Their next turn will be controlled by the other player (CR 722.1:
    /// The Dominion Bracelet; `Game::next_turn_controller`).
    pub const NEXT_TURN_CONTROLLED: usize = 4;
    /// They are controlled this turn (the active player, CR 722.1, 722.4:
    /// the other player makes their decisions).
    pub const CONTROLLED: usize = 5;
    /// ENGINE.md 100.5.1: the lands that entered the battlefield under their
    /// control this turn / 4 (squashed; `Game::lands_entered`, Bioengineered
    /// Future); they created tokens this turn (`W6State::tokens_turn`:
    /// Moonlit Meditation's "the first time ... each turn").
    pub const LANDS_ENTERED: usize = 6;
    pub const TOKENS_CREATED: usize = 7;
    /// ENGINE.md 123 (Mistrise Village; the first of the 24 per-player
    /// spares): the "the next spell you cast this turn can't be countered"
    /// effects waiting for their next spell / 4 (`Player::uncounterable_next`,
    /// squashed; CR 101.2: every one applies to the same next spell, so
    /// whether one waits is what the rules read; they end in the cleanup
    /// step, 514.2). The spell that uses them up is `stack::UNCOUNTERABLE`.
    pub const UNCOUNTERABLE_NEXT: usize = 8;
    /// ENGINE.md 154 (the last of the per-player spares, so the first-free floats 9.. stay
    /// for game facts): this player's decks in this match are dealt (the spec's `"dealt_decks"`:
    /// `MatchState::dealt`, a rule of the match both players know; written by `encode_match`, in
    /// a game's rows and in sideboarding's). 0 in every match without the option.
    pub const DEALT: usize = 31;
    /// ENGINE.md 100.5.1: their pool's mana with a spending restriction
    /// other than the Workshop's (`g5::POOL_ART`; CR 106.6,
    /// `Game::pool_restr`): per type t (W U B R G C) and kind k, the amount
    /// / 4 (squashed) at `POOL_KINDS + 16 t + k`. The kind is the
    /// restriction (`pool_kind`: the purposes a mana ability's "spend this
    /// mana only to ..." can give, the lowering's whole list) and, + 8, the
    /// rider "that spell can't be countered".
    pub const POOL_KINDS: usize = 32;
    pub const POOL_KINDS_N: usize = 6 * 16;
    pub const PLAYER_END: usize = POOL_KINDS + POOL_KINDS_N;
    /// The game's: void holds (a nonland permanent left the battlefield
    /// this turn, Edge of Eternities' ability word); where the turn goes on
    /// after its combat phases when not the postcombat main phase (CR
    /// 500.8; `Turn::after_combat`, one-hot: a new turn's untap step, the
    /// precombat main phase, the ending phase, another step).
    pub const GAME: usize = 2 * PLAYER;
    pub const VOID: usize = GAME;
    pub const AFTER_COMBAT: usize = GAME + 1;
    pub const AFTER_COMBAT_N: usize = 4;
    /// ENGINE.md 100.5.1: the identity (the card code's 32 digits) of the
    /// card whose activated ability permanents have by a copy effect's
    /// exception (`perm::KEPT_ABILITY`), while one does.
    pub const KEPT_FROM: usize = AFTER_COMBAT + AFTER_COMBAT_N;
    /// The first spare game float (37 used, 27 spare).
    pub const GAME_END: usize = KEPT_FROM + 32;
}
const _: () = assert!(g6::PLAYER_END <= g6::PLAYER && g6::GAME_END <= GLOBALS_V6 && g6::DEALT < g6::POOL_KINDS);

/// Offsets inside the globals of layout v7 (ENGINE.md 124.2; the block at
/// [`O_GLOBALS_V7`], after v6's): per player, viewer first
/// (`g7[PLAYER * side + ..]`), their pool's mana that may be spent only to
/// cast a creature spell of a chosen type (CR 106.6: Cavern of Souls, whose
/// mana also says "that spell can't be countered"; the lowering takes the
/// restriction only on one mana of any colour with that rider): the amount /
/// 4 (squashed) of colour c (W U B R G) and type t at `TYPES * c + t`, t the
/// `doomsday_b::CREATURE_TYPES_CR` index, `NO_TYPE` (367) for mana whose
/// source chose no type. Exact: any number of types at once (a Cavern that
/// leaves and enters again chooses again, CR 400.7, 614.12, and the mana
/// stays until the step ends, 106.4).
pub mod g7 {
    pub const TYPES: usize = crate::doomsday_b::CREATURE_TYPES_CR.len() + 1;
    pub const NO_TYPE: usize = TYPES - 1;
    pub const COLOURS: usize = 5;
    pub const PLAYER: usize = COLOURS * TYPES;
}
const _: () = assert!(g7::PLAYER == 1_840);

/// The binary digits of a chosen creature type (`perm::CHOSEN_CREATURE_TYPE`;
/// ENGINE.md 124.2): 367 types + none < 2^9.
pub const TYPE_BITS: usize = 9;
const _: () = assert!(crate::doomsday_b::CREATURE_TYPES_CR.len() < 1 << TYPE_BITS);

/// Write creature type index `t` (`None`: no type) as `TYPE_BITS` binary
/// digits of t + 1, least significant first.
fn type_bits(out: &mut [f32], t: Option<u16>) {
    let v = t.map_or(0, |t| t as usize + 1);
    for (b, x) in out[..TYPE_BITS].iter_mut().enumerate() {
        *x = (v >> b & 1) as f32;
    }
}

/// Offsets inside the per-player globals (`g[24 + 40 * side..]`, viewer
/// first) added in M7b part 3b, and the room one-hots.
pub mod glob {
    /// Has the initiative (CR 725).
    pub const INITIATIVE: usize = 34;
    /// Has a dungeon in the command zone (its venture marker is in a room,
    /// CR 309.4).
    pub const IN_DUNGEON: usize = 35;
    /// Dungeons completed / 2 (CR 309.7).
    pub const COMPLETED: usize = 36;
    /// Experience counters / 4 (CR 122.1).
    pub const EXPERIENCE: usize = 37;
    /// The venture marker's room (`dungeon::ROOMS` index), one-hot:
    /// `g[ROOM + 9 * side + room]`.
    pub const ROOM: usize = 106;
    /// Layout v4 (M8a, ENGINE.md 35): the cards of the player's sideboard
    /// still outside the game / 15 (CR 400.11a), and a revealed companion
    /// whose special action is available (702.139a, 116.2g).
    pub const SIDEBOARD: usize = 38;
    pub const COMPANION: usize = 39;
    /// `g[CHOOSER]`: the viewer chose who takes the first turn (CR 103.1).
    pub const CHOOSER: usize = 124;
    /// `g[MULLIGAN_DECLARED + side]` (viewer first): the player declared a
    /// mulligan in this round of declarations and has not taken it yet (CR
    /// 103.5: the declarations are public; ENGINE.md 55). Set only while the
    /// second player declares after the starting player declared a mulligan
    /// (once every player has declared, the mulligans are taken). In layout
    /// v4's spare globals 125-126.
    pub const MULLIGAN_DECLARED: usize = 125;
    /// `g[MONARCH]`: 1 if the viewer is the monarch, -1 if the opponent is
    /// (CR 724; ENGINE.md 58.8: layout v4's last spare global).
    pub const MONARCH: usize = 127;
}
const _: () = assert!(
    glob::ROOM + 2 * crate::dungeon::ROOMS.len() <= glob::CHOOSER
        && glob::CHOOSER < glob::MULLIGAN_DECLARED
        && glob::MULLIGAN_DECLARED + 2 == glob::MONARCH
        && glob::MONARCH + 1 == GLOBALS
);

/// The kind of a pool's restricted mana (`g6::POOL_KINDS`, ENGINE.md
/// 100.5.1): its purposes `only` (`SPEND_*`, CR 106.6) as one of the
/// restrictions a mana ability can have (lower/activated.rs refuses every
/// other: a game holds no other), 1..7, plus 8 with the rider "that spell
/// can't be countered" (`MANA_UNCOUNTERABLE`; 8 alone: the rider on mana of
/// no restriction).
fn pool_kind(only: crate::db::Spend) -> usize {
    use crate::db::{
        MANA_UNCOUNTERABLE, SPEND_ARTIFACT, SPEND_ARTIFACT_ABILITY, SPEND_ELDRAZI_ABILITY, SPEND_ELDRAZI_SPELL, SPEND_LAND_ABILITY,
        SPEND_LEGENDARY, SPEND_OUTSIDE_HAND,
    };
    let purposes = only & !MANA_UNCOUNTERABLE;
    let k = match purposes {
        0 => 0,
        SPEND_ARTIFACT => 1,
        SPEND_LEGENDARY => 2,
        SPEND_ARTIFACT_ABILITY => 3,
        x if x == SPEND_ARTIFACT | SPEND_ARTIFACT_ABILITY => 4,
        x if x == SPEND_ELDRAZI_SPELL | SPEND_ELDRAZI_ABILITY => 5,
        SPEND_LAND_ABILITY => 6,
        SPEND_OUTSIDE_HAND => 7,
        other => panic!("pool mana restricted to purposes {other:#x}: no mana ability has them (lower/activated.rs), no encoding kind"),
    };
    let k = k + 8 * (only & MANA_UNCOUNTERABLE != 0) as usize;
    assert!(k != 0, "a pool kind with no restriction and no rider");
    k
}

/// The face a chosen name names (`Mark::ChosenName`; ENGINE.md 125.11) -> (its card's definition, which face:
/// 0 the card itself, a token, or a face with the card's own name - a Class level, a bestowed face, an
/// Equipment's granted-abilities face; 1 a back face, 2 an Adventure, 3 a prepare spell, 4 a split card's
/// left half, 5 its right half). Exhaustive over the table's face definitions (a face with another name
/// that is none of these is a loud failure), so distinct names encode apart: a card's identity and the
/// face kind name one face (CR 201.2, 709.4, 712, 715, 722).
pub fn name_face(db: &CardDb, d: DefId) -> (DefId, u8) {
    // (A definition "becomes a copy of ..., except it has this ability" made of a face names that
    // face: Thespian's Stage's in constructed play's table, ENGINE.md 270.1.)
    if let Some(o) = db.kept_original(d) {
        return name_face(db, o);
    }
    let def = db.def(d);
    let Some(c) = def.front else { return (d, 0) };
    let card = db.def(c);
    let face = if card.back == Some(d) {
        1
    } else if card.adventure == Some(d) {
        2
    } else if card.prepare == Some(d) {
        3
    } else if card.halves.is_some_and(|h| h.0 == d) {
        4
    } else if card.halves.is_some_and(|h| h.1 == d) {
        5
    } else if def.name == card.name || def.name == crate::sneak_show::face_name(card) {
        0
    } else {
        panic!("{}: a face of {} with a name of its own that is none of its back face, Adventure, prepare spell or halves (ENGINE.md 125.11)", def.name, card.name)
    };
    (c, face)
}

pub(crate) fn code(out: &mut [f32], db: &CardDb, ids: &[u16], def: DefId) {
    code_of(out, db, ids, def, def);
}

/// The identity digits (16, 8, 8) of definition `def`'s identity.
pub(crate) fn digits(out: &mut [f32], ids: &[u16], def: DefId) {
    let i = ids[def as usize] as usize;
    out[(i >> 6) & 15] = 1.0;
    out[16 + ((i >> 3) & 7)] = 1.0;
    out[24 + (i & 7)] = 1.0;
}

/// A card code with the identity of `who` and the descriptor of `def` (a
/// copy: what it is, and the copiable values it has; ENGINE.md 26).
impl Game {
    /// A permanent's identity for viewer `me` (ENGINE.md 26, 31): what it is
    /// without copy effects; a face-down permanent's card only for a viewer
    /// who knows it (else the face-down definition: an unknown 2/2).
    pub(crate) fn perm_identity(&self, me: PlayerId, c: CardIdx) -> DefId {
        match self.face_down_id(c) {
            Some(d) if self.knows(me, c) => d,
            Some(_) => self.objs[c.i()].def,
            None => self.own_def(c),
        }
    }
}

pub(crate) fn code_of(out: &mut [f32], db: &CardDb, ids: &[u16], who: DefId, def: DefId) {
    digits(out, ids, who);
    let d = db.def(def);
    for (k, t) in [types::ARTIFACT, types::CREATURE, types::ENCHANTMENT, types::INSTANT, types::LAND, types::SORCERY]
        .iter()
        .enumerate()
    {
        if d.types & t != 0 {
            out[32 + k] = 1.0;
        }
    }
    for c in 0..5 {
        if d.colors & (1 << c) != 0 {
            out[38 + c] = 1.0;
        }
    }
    out[43] = d.mana_value() as f32 / 8.0;
    out[44] = d.power.unwrap_or(0) as f32 / 8.0;
    out[45] = d.toughness.unwrap_or(0) as f32 / 8.0;
    out[46] = d.token as u8 as f32;
    out[47] = (d.supertypes & crate::db::supertypes::LEGENDARY != 0) as u8 as f32;
    out[48] = d.is(types::PLANESWALKER) as u8 as f32;
    out[49] = d.loyalty.unwrap_or(0) as f32 / 8.0;
    out[50] = d.emblem as u8 as f32;
    // M7b part 2: a face other than the card's front is up (a transformed
    // permanent, an MDFC's back face, an Adventure on the stack; ENGINE.md
    // 25). The identity is the card's; the descriptor is the face's.
    out[51] = d.front.is_some() as u8 as f32;
}

fn bag_add(out: &mut [f32], ids: &[u16], b: usize, def: DefId) {
    out[O_BAGS + b * D + ids[def as usize] as usize] += 0.25;
}

/// A mana cost in the context's cost floats (`ctx::COST`, 9): generic / 8,
/// the six pips / 4, hybrid and Phyrexian pips / 4.
fn cost_floats(x: &mut [f32], c: &crate::mana::ManaCost) {
    x[ctx::COST] = c.generic as f32 / 8.0;
    for k in 0..6 {
        x[ctx::COST + 1 + k] = c.pips[k] as f32 / 4.0;
    }
    x[ctx::COST + 7] = c.hybrid.iter().map(|&n| n as f32).sum::<f32>() / 4.0;
    x[ctx::COST + 8] = c.phyrexian.iter().map(|&n| n as f32).sum::<f32>() / 4.0;
}

/// Kinds of the asking task (context block).
fn task_code(t: &Task) -> usize {
    match t {
        Task::PriorityAsk { .. } => 0,
        Task::MulliganDeclare { .. } => 1,
        Task::MulliganBottom { .. } => 2,
        Task::DeclareAttackers { .. } => 3,
        Task::DeclareBlockers { .. } => 4,
        Task::AssignDamage { .. } => 5,
        Task::CleanupDiscard => 6,
        Task::ChooseTargets { .. } => 7,
        Task::PayMana(_) => 8,
        Task::Run(_) => 9,
        Task::PutTriggers { .. } => 10,
        Task::SbaCheck { .. } => 11,
        // (A spell whose mana can't be spent, paid by convoke's taps: a
        // cost's picks, ENGINE.md 220.1.)
        Task::PayCosts { .. } | Task::ManaNowCosts { .. } | Task::Emerge { .. } | Task::ConvokePay { .. } => 12,
        Task::CastOption { .. } => 13,
        Task::ChooseModes { .. } => 14,
        Task::ManaNowPick { .. } => 15,
        Task::AsEnters { .. }
        | Task::Devour { .. }
        | Task::MaySkipTurn { .. }
        | Task::MiracleReveal { .. }
        | Task::Opening { .. }
        // (A creature type chosen as it enters: ENGINE.md 124.2.)
        | Task::ChooseCreatureType { .. } => 16,
        // (A cast's mana abilities before its cost is paid, CR 601.2g: its
        // payment's, ENGINE.md 231.)
        Task::CastPay { .. } | Task::ActPay { .. } | Task::CastMana { .. } => 17,
        Task::AttackTarget { .. } => 19,
        Task::ChooseFace { .. } => 20,
        Task::EnterAsCopy { .. } => 21,
        Task::CopyTargets { .. } => 22,
        Task::ChooseTimes { .. } | Task::Splice { .. } => 23,
        // M8a (ENGINE.md 35).
        Task::PlayDraw { .. } => 24,
        Task::RevealCompanion { .. } => 25,
        // ENGINE.md 100.5: which graveyard card Priority's "cast or play
        // from the graveyard" casts or plays.
        Task::GraveyardCast { .. } => 27,
        // ENGINE.md 100.5.1: which colours the mana spent on a spell was.
        Task::ColorsSpent { .. } => 28,
        _ => 18,
    }
}

/// The asking-task code of sideboarding (no game task asks it; ENGINE.md
/// 36.7).
const TASK_SIDEBOARD: usize = 26;
const _: () = assert!(TASK_SIDEBOARD + 2 <= ctx::TASKS);

/// The effect op a frame is at (context block); exhaustive, so a new op is
/// a compile error here.
fn op_code(op: &Op) -> usize {
    match op {
        Op::DealDamage { .. } => 0,
        Op::DamageAll { .. } => 1,
        Op::DamagePlayer { .. } => 2,
        Op::Draw { .. } => 3,
        Op::GainLife { .. } => 4,
        Op::AddMana { .. } => 5,
        Op::Counter { .. } => 6,
        Op::OfferPay { .. } => 7,
        Op::PutFromHandOnTop { .. } => 8,
        Op::DiscardRandom { .. } => 9,
        Op::Destroy { .. } => 10,
        Op::Exile { .. } => 11,
        Op::ExtraTurn { .. } => 12,
        Op::ReturnToHand { .. } => 13,
        Op::Untap { .. } => 14,
        Op::Discard { .. } => 15,
        Op::DiscardHand { .. } => 16,
        Op::LoseLife { .. } => 17,
        Op::Remember { .. } => 18,
        Op::DestroyAll { .. } => 19,
        Op::PutInLibrary { .. } => 20,
        Op::AddManaChoice { .. } => 21,
        Op::Jump { .. } => 22,
        Op::JumpUnless { .. } => 23,
        Op::JumpUnlessTarget { .. } => 24,
        Op::May { .. } => 25,
        Op::Search { .. } => 26,
        Op::LookTop { .. } => 27,
        Op::PileTo { .. } => 28,
        Op::Shuffle { .. } => 29,
        Op::SourceToLibraryTop => 30,
        Op::CreateToken { .. } => 31,
        Op::Sacrifice { .. } => 32,
        Op::ShuffleIntoLibrary { .. } => 33,
        Op::PutFromHand { .. } => 34,
        Op::RevealHand { .. } => 35,
        Op::ChooseDiscard { .. } => 36,
        Op::Ext(_) => 37,
    }
}

/// The context of the pending decision.
pub mod ctx {
    /// Decision kinds (one-hot; `DecisionKind as usize` must stay below `KINDS`).
    pub const KINDS: usize = 64;
    /// Asking-task codes (`task_code`).
    pub const TASKS: usize = 32;
    /// Effect-op codes (`op_code`).
    pub const OPS: usize = 64;
    pub const KIND: usize = 0;
    pub const DECIDER_IS_VIEWER: usize = KIND + KINDS;
    pub const PENDING: usize = DECIDER_IS_VIEWER + 1;
    pub const TASK: usize = PENDING + 1;
    pub const CARD: usize = TASK + TASKS; // a card code
    pub const HAS_CARD: usize = CARD + super::CODE;
    pub const SLOT_KIND: usize = HAS_CARD + 1; // 5
    pub const SLOT_INDEX: usize = SLOT_KIND + 5;
    pub const MODE: usize = SLOT_INDEX + 1;
    pub const OP: usize = MODE + 1;
    pub const PC: usize = OP + OPS;
    pub const OP_I: usize = PC + 1;
    pub const COST: usize = OP_I + 1; // 9
    pub const DAMAGE_LEFT: usize = COST + 9;
    pub const REQ: usize = DAMAGE_LEFT + 1;
    pub const NEXT_ATTACKER: usize = REQ + 1;
    pub const BLOCKER_INDEX: usize = NEXT_ATTACKER + 1;
    pub const BOTTOMS_LEFT: usize = BLOCKER_INDEX + 1;
    pub const PILE: usize = BOTTOMS_LEFT + 1;
    pub const OPTIONS: usize = PILE + 1;
    pub const MODES_CHOSEN: usize = OPTIONS + 1;
    pub const PICKED: usize = MODES_CHOSEN + 1;
    /// A `ChooseFace` decision: the front face is cast / played, the other
    /// face is cast / played (ENGINE.md 25).
    pub const FACES: usize = PICKED + 1;
    /// A choice made in several decisions (ENGINE.md 100.1), the decider's
    /// only (whether a choice pages can depend on cards hidden from the
    /// other player, as its option count can): 1 when the decision is a
    /// page of a paged choice (a paged range's last id is "next page") or a
    /// big number's first decision (`NUMBER` + 31 = "31 or more"; layout
    /// v5's spare floats, 55.2, 60.1).
    pub const PAGED: usize = FACES + 4;
    /// The page's window / 4 (0 on the first page).
    pub const PAGE: usize = PAGED + 1;
    /// The frame flag (ENGINE.md 100.5, the faithfulness audit's 5.8): the
    /// viewer decides this decision for the other player (it controls them
    /// this turn, CR 722.4), so the encoding is framed in that player's seat
    /// (`Game::encoding_seat`: its hand, permanents, list and triggers are
    /// "mine", the seat its action ids are relative to) with the viewer's
    /// knowledge (722.3), and the value is the viewer's: the frame's
    /// opponent's.
    pub const FRAME: usize = PAGE + 1;
    /// A big number's digit decision: the digits left, this one included,
    /// / 8 (the digit's place value is 32^(left - 1)).
    pub const DIGIT: usize = PAGE + 2;
    /// The digits chosen so far, as a number, / 32 (squashed).
    pub const PREFIX: usize = DIGIT + 1;
    /// The draw instruction in progress (ENGINE.md 270.4, the user's decision of 2026-11-24: v5's spare
    /// context floats 251-252, both viewers, layouts v7 and v8): the draws of it still to come after the
    /// pending question (a dredge question, CR 702.52a, or a miracle question, 702.94a: the topmost
    /// `Task::DrawRest`'s `n`) / 4, squashed; 0 when no `Task::DrawRest` is on the agenda. Public: both
    /// players saw the instruction and every draw so far.
    pub const DRAWS_LEFT: usize = PREFIX + 1;
    /// 1 when the draw step's beginning event follows those draws (the topmost `Task::DrawRest`'s `step`:
    /// the instruction is the draw step's turn-based draw, CR 504.1).
    pub const DRAW_STEP_FOLLOWS: usize = DRAWS_LEFT + 1;
    pub const END: usize = DRAW_STEP_FOLLOWS + 1;
}
const _: () = assert!(ctx::END <= CONTEXT);
// The faithfulness audit's assignment (5.1, 5.2, 5.8) of v5's spare context
// floats 246-255.
const _: () = assert!(ctx::PAGED == 246 && ctx::PAGE == 247 && ctx::FRAME == 248 && ctx::DIGIT == 249 && ctx::PREFIX == 250);
// The draw instruction in progress (ENGINE.md 270.4): spare floats 251-252.
const _: () = assert!(ctx::DRAWS_LEFT == 251 && ctx::DRAW_STEP_FOLLOWS == 252);

impl Game {
    /// The seat the encoding for `viewer` is framed in (ENGINE.md 100.5, CR
    /// 722): the decision's player when `viewer` makes that player's
    /// decision (it controls them this turn: `decider_of`), else `viewer`.
    /// A controlled decision's action ids are its player's (their hand,
    /// their permanents, their list, CR 722.4a), so its decider sees them
    /// in that seat, with its own knowledge (722.3), and `ctx::FRAME` set.
    pub fn encoding_seat(&self, viewer: PlayerId) -> PlayerId {
        match &self.pending {
            Some(d) if d.player != viewer && self.decider_of(d.player) == viewer => d.player,
            _ => viewer,
        }
    }

    /// The network input for `viewer` (module docs), the head of its row:
    /// `out` has [`NUM_FEATURES`] floats (layout v7, the `mtg` game) or
    /// [`NUM_FEATURES_V6`] (layout v6, `mtg_eoe`'s: no tail, ENGINE.md
    /// 124.2), zeroed by the caller. Framed in
    /// [`encoding_seat`](Self::encoding_seat)'s seat ("me" below), with
    /// `viewer`'s knowledge (`knower`). A head-only reader: layout v7's row
    /// of a state with tail tokens (an object past a segment's head slots, a
    /// delayed trigger, ...) is a loud failure (zero-core R1; ENGINE.md
    /// 125): [`encode_features_row`](Self::encode_features_row) has it whole.
    pub fn encode_features(&self, viewer: PlayerId, out: &mut [f32]) {
        let lay = Lay::of(out.len());
        if !lay.v7 {
            assert!(self.db.spend_kinds & crate::db::SPEND_CHOSEN_CREATURE_TYPE == 0, "a layout v6 encoding of a table with mana of a chosen creature type");
            // (Layout v6 has the innermost holder's picks only: an enclosing task's are layout v7's
            // `links` tokens, ENGINE.md 142.10.)
            assert!(
                super::tail_encode::agenda_picks(self, viewer).outer.is_empty(),
                "a layout v6 encoding of a state with picks in progress in two tasks of the agenda (layout v7's links tokens have an enclosing task's: ENGINE.md 142.10)"
            );
            self.encode_lay(viewer, out, lay, None);
            return;
        }
        let mut t = TailBuf::new(&super::tail_encode::TAILS);
        self.encode_lay(viewer, out, lay, Some(&mut t));
        assert!(
            t.is_empty(),
            "a head-only encoding of a state with {} tail tokens (layout v7: use encode_features_row / encode_row; zero-core R1, ENGINE.md 125)",
            t.len()
        );
    }

    /// Layout v6's encoding for `viewer` whatever the table (the fuzz's
    /// check of `v6_projection`, ENGINE.md 125: a table with Cavern of Souls
    /// too, whose floating mana layout v6 leaves out; `encode_features`
    /// refuses that table a v6 encoding).
    pub fn encode_features_v6_check(&self, viewer: PlayerId, out: &mut [f32]) {
        assert_eq!(out.len(), NUM_FEATURES_V6);
        self.encode_lay(viewer, out, &LAY6, None);
    }

    /// Layout v7's whole row for `viewer` (ENGINE.md 125): the head into
    /// `head` ([`NUM_FEATURES`] floats, zeroed by the caller) and the tail
    /// tokens into `tail` (empty on entry; any order, zero-core's driver
    /// seals them).
    pub fn encode_features_row(&self, viewer: PlayerId, head: &mut [f32], tail: &mut TailBuf) {
        assert_eq!(head.len(), NUM_FEATURES, "layout v7's row");
        self.encode_lay(viewer, head, &LAY7, Some(tail));
    }

    /// Layout v8's whole row for `viewer` (ENGINE.md 236): layout v7's row (head and tail, the
    /// same floats) and the tokens of v8's own segments, into a buffer of `tail_encode::TAILS_V8`.
    pub fn encode_features_row_v8(&self, viewer: PlayerId, head: &mut [f32], tail: &mut TailBuf) {
        assert_eq!(head.len(), NUM_FEATURES, "layout v8's row");
        self.encode_lay(viewer, head, &LAY8, Some(tail));
    }

    /// The encoding in layout `lay` (`tail`: layout v7's tail; None for v6).
    fn encode_lay(&self, viewer: PlayerId, out: &mut [f32], lay: &Lay, mut tail: Option<&mut TailBuf>) {
        use super::tail_encode::{put, seg};
        let cx = Cx::new(self, viewer);
        let ids = cx.ids;
        let knower = viewer;
        let (me, op_) = (cx.me, cx.op_);
        let mut scratch: Vec<f32> = Vec::new();
        self.encode_globals(me, knower, &mut out[O_GLOBALS..O_GLOBALS + GLOBALS]);
        self.encode_globals_v5(me, &mut out[lay.o_globals_v5..lay.o_globals_v5 + GLOBALS_V5]);
        self.encode_globals_v6(me, ids, &mut out[lay.o_globals_v6..lay.o_globals_v6 + GLOBALS_V6]);
        if lay.v7 {
            self.encode_globals_v7(me, &mut out[O_GLOBALS_V7..O_GLOBALS_V7 + GLOBALS_V7]);
        }
        self.encode_bags(me, knower, ids, out);
        // Tops of the libraries.
        for (side, p) in [me, op_].into_iter().enumerate() {
            let lib = &self.players[self.zp(p as usize)].library;
            for k in 0..TOPS.min(lib.len()) {
                let c = lib[lib.len() - 1 - k];
                let o = O_TOPS + (side * TOPS + k) * TOP_W;
                out[o] = 1.0;
                if self.knows(knower, c) {
                    out[o + 1] = 1.0;
                    code(&mut out[o + 2..o + 2 + CODE], self.db, ids, self.objs[c.i()].def);
                }
            }
        }
        // Permanents: every one at its position (layout v7: past slot 31 a
        // tail token; v6: a range page's window, ENGINE.md 100.4.8).
        let pc = self.perm_cx(&cx);
        for (side, list) in [&cx.mine, &cx.theirs].into_iter().enumerate() {
            let sg = if side == 0 { seg::MY_PERM } else { seg::OPP_PERM };
            let first = cx.first_perms(side);
            let shown = if lay.v7 { 0..list.len() } else { first.min(list.len())..(first + PERMS).min(list.len()) };
            for p in shown {
                let s = if lay.v7 { p } else { p - first };
                put(out, lay, &mut tail, &mut scratch, sg, s, |x| self.write_perm(&cx, &pc, side, list[p], p, first, x));
            }
        }
        // The frame's hand, sorted (in a controlled turn the controlled
        // player's, which its controller sees, CR 722.3).
        debug_assert!(me == knower || cx.hand.iter().all(|&c| self.knows(knower, c)), "a controlled hand card its controller doesn't see (CR 722.3)");
        let hand_n = if lay.v7 { cx.hand.len() } else { cx.hand.len().min(HANDS) };
        for s in 0..hand_n {
            put(out, lay, &mut tail, &mut scratch, seg::HAND, s, |x| self.write_hand(&cx, s, x));
        }
        // The stack, top first (v6: a range page's window, ENGINE.md
        // 100.5.1).
        let stack_targets: Vec<Target> = self.stack.iter().flat_map(|s| s.targets.iter().map(|&(_, t)| t)).collect();
        let first = cx.first(act::STACK, act::STACK_N);
        let n = self.stack.len();
        let shown = if lay.v7 { 0..n } else { first.min(n)..(first + STACKS).min(n) };
        for p in shown {
            let s = if lay.v7 { p } else { p - first };
            put(out, lay, &mut tail, &mut scratch, seg::STACK, s, |x| self.write_stack(&cx, &stack_targets, p, first, x));
        }
        // The frame's waiting triggers (the `TRIGGER` slots when it orders
        // them).
        let mine_waiting: Vec<&crate::triggers::PendingTrigger> = self.waiting.iter().filter(|t| t.controller == me).collect();
        let first = cx.first(act::TRIGGER, act::TRIGGER_N);
        let n = mine_waiting.len();
        let shown = if lay.v7 { 0..n } else { first.min(n)..(first + TRIGS).min(n) };
        for p in shown {
            let s = if lay.v7 { p } else { p - first };
            let t = mine_waiting[p];
            put(out, lay, &mut tail, &mut scratch, seg::TRIGGERS, s, |x| {
                code(&mut x[..CODE], self.db, ids, t.source_def);
                let st = &mut x[CODE..];
                st[trig::PRESENT] = 1.0;
                st[trig::SLOT] = (t.slot as f32 + 1.0) / 4.0;
                st[trig::LEGAL] = cx.opt_legal(act::TRIGGER, act::TRIGGER_N, first, p) as u8 as f32;
                cx.write_trigger_v7(st, t);
            });
        }
        // The `LIBRARY` list of the knower's own decision.
        let list = self.list_block(&cx, lay.v7);
        for (k, e) in list.entries.iter().enumerate() {
            let Some(e) = e else { continue };
            put(out, lay, &mut tail, &mut scratch, seg::LIST, k, |x| self.write_list_entry(&cx, &list, k, e, lay.v7, x));
        }
        // Layout v6: the fourth slot's ability choice's floats at each
        // option's id (ENGINE.md 100.2), as v6 wrote them.
        if let (false, Some(d)) = (lay.v7, cx.d) {
            if d.kind == crate::decision::DecisionKind::ChooseMode && matches!(self.agenda.last(), Some(Task::ChooseAbility { .. })) {
                for o in &d.options {
                    if let (true, Choice::Ability(c, slot)) = (o.action >= act::LIBRARY, o.choice) {
                        let k = (o.action - act::LIBRARY) as usize;
                        if let (crate::db::AbilitySlot::Activated(i), true) = (self.activated_home(c, slot).1, k < LIST) {
                            out[lay.off[seg::LIST as usize] + k * lay.w[seg::LIST as usize] + CODE + list::ABILITY] = (i as f32 + 1.0) / 4.0;
                        }
                    }
                }
            }
        }
        // The cards in the frame's graveyard with a graveyard ability (the
        // `GY_ABILITY` ids, graveyard order: `Game::activation_options`).
        let gya: Vec<CardIdx> = self.graveyard_cards(me).filter(|&c| !self.def_of(c).gy_abilities.is_empty()).collect();
        let first = cx.first(act::GY_ABILITY, act::GY_ABILITY_N);
        let n = gya.len();
        let shown = if lay.v7 { 0..n } else { first.min(n)..(first + GYAS).min(n) };
        for p in shown {
            let s = if lay.v7 { p } else { p - first };
            let c = gya[p];
            put(out, lay, &mut tail, &mut scratch, seg::GYA, s, |x| {
                code(&mut x[..CODE], self.db, ids, self.objs[c.i()].def);
                x[CODE] = 1.0;
                x[CODE + 1] = cx.opt_legal(act::GY_ABILITY, act::GY_ABILITY_N, first, p) as u8 as f32;
            });
        }
        // Revealed companions (public; layout v4, ENGINE.md 35).
        for (side, p) in [me, op_].into_iter().enumerate() {
            let pl = &self.players[p as usize];
            // (Its identity as revealed: once in the game the card may be
            // hidden again, a library card.)
            let Some(def) = pl.companion_def else { continue };
            let o = lay.off[seg::MY_COMP as usize + side];
            code(&mut out[o..o + CODE], self.db, ids, def);
            out[o + CODE + comp::PRESENT] = 1.0;
            out[o + CODE + comp::AVAILABLE] = self.companion_outside(p).is_some() as u8 as f32;
            let at_priority = cx.d.is_some_and(|d| d.kind == crate::decision::DecisionKind::Priority);
            out[o + CODE + comp::LEGAL] = (p == me && at_priority && cx.legal(act::COMPANION)) as u8 as f32;
            out[o + CODE + comp::IN_GAME] = pl.companion_used as u8 as f32;
        }
        self.encode_context(me, knower, ids, &mut out[O_CONTEXT..O_CONTEXT + CONTEXT]);
        // Game facts in the match block's spare floats (ENGINE.md 58.8; the
        // match's own floats are `encode_match`'s).
        for (side, p) in [me, op_].into_iter().enumerate() {
            let pl = &self.players[p as usize];
            out[lay.o_match + mtch::SPELLS + side] = squash(pl.spells_cast as f32 / 4.0);
            out[lay.o_match + mtch::ENERGY + side] = squash(pl.energy as f32 / 4.0);
        }
        // Layout v7's tail-only segments (ENGINE.md 125).
        if let Some(t) = tail {
            let objs: Vec<Option<CardIdx>> = list.entries.iter().map(|e| e.and_then(|e| e.card)).collect();
            super::tail_encode::write_tail_segments(&cx, &objs, t);
            // Layout v8's segments (ENGINE.md 236), after every v7 token: the stale references'
            // keys of v7's tokens are as before, and the last known information is written last.
            if lay.v8 {
                super::tail_v8::write_v8_segments(&cx, t);
            }
        }
    }

    /// What every permanent's slot reads of the game, once per encoding.
    fn perm_cx(&self, cx: &Cx) -> PermCx {
        let targeted: Vec<CardIdx> = self
            .stack
            .iter()
            .flat_map(|s| s.targets.iter())
            .filter_map(|&(_, t)| match t {
                Target::Obj(r) if self.live(r) => Some(r.idx),
                _ => None,
            })
            .collect();
        let (asked_blocker, dmg_att, dmg_blk) = self.combat_context();
        let asked_attacker = match (self.pending.is_some(), self.agenda.last()) {
            (true, Some(Task::AttackTarget { card })) => Some(*card),
            _ => None,
        };
        let _ = cx;
        PermCx {
            targeted,
            asked_blocker,
            dmg_att,
            dmg_blk,
            asked_attacker,
            // (Layout v6: the activated abilities granted by an attached
            // permanent or a static ability; `granted_activated` only where
            // one can be.)
            grants: self.w3.seen & crate::eoe_w3::SEEN_W3_GRANT_ACT != 0 || self.battlefield.iter().any(|&g| self.objs[g.i()].attached.is_some()),
            // (Control effects beyond the controller: recorded ones, or "until
            // end of turn" ones, ENGINE.md 100.5.1.)
            control_fx: self.w6.seen & crate::eoe_w6::SEEN_W6_CONTROL != 0
                || self.effects.iter().any(|e| matches!(e.m, crate::db::Mod::ControlFrom(_))),
        }
    }

    /// Permanent `c` (side 0: the frame's, at absolute position `pos` among
    /// them; the page's first position of its range `first`) into its slot
    /// `x` (layout v7's width).
    #[allow(clippy::too_many_arguments)]
    fn write_perm(&self, cx: &Cx, pc: &PermCx, side: usize, c: CardIdx, pos: usize, first: usize, x: &mut [f32]) {
        let ids = cx.ids;
        let (me, op_, knower) = (cx.me, cx.op_, cx.knower);
        let range = if side == 0 { act::MY_PERM } else { act::OPP_PERM };
        let side_of = |p: PlayerId| if p == me { 1.0 } else { -1.0 };
        let slot_of = |c: CardIdx| -> Option<usize> { cx.perm_pos(c).map(|x| x.1) };
        let ob = &self.objs[c.i()];
        // What it is (its identity) and the copiable values it has
        // (the descriptor; a copy's copied face, CR 707.2).
        code_of(&mut x[..CODE], self.db, ids, self.perm_identity(knower, c), ob.def);
        x[46] = self.is_token(c) as u8 as f32;
        // A copy's exceptions to the copiable values (CR 707.9b:
        // eternalize's black 4/4 with no mana cost).
        if let Some(e) = self.exc(c) {
            for (k, t) in [types::ARTIFACT, types::CREATURE, types::ENCHANTMENT, types::INSTANT, types::LAND, types::SORCERY]
                .iter()
                .enumerate()
            {
                if e.types & t != 0 {
                    x[32 + k] = 1.0;
                }
            }
            if let Some(m) = e.colors {
                for k in 0..5 {
                    x[38 + k] = (m & (1 << k) != 0) as u8 as f32;
                }
            }
            if e.no_cost {
                x[43] = 0.0;
            }
            if let Some((pw, th)) = e.pt {
                x[44] = pw as f32 / 8.0;
                x[45] = th as f32 / 8.0;
            }
        }
        // ENGINE.md 58.8: its card types and colours as they are (layers
        // 4 and 5, with a copy's exceptions above: an animated land is a
        // creature, Painter's Servant's colour), not its card's.
        let (ty, col) = (self.types_of(c), self.colors_of(c));
        for (k, t) in [types::ARTIFACT, types::CREATURE, types::ENCHANTMENT, types::INSTANT, types::LAND, types::SORCERY]
            .iter()
            .enumerate()
        {
            x[32 + k] = (ty & t != 0) as u8 as f32;
        }
        for k in 0..5 {
            x[38 + k] = (col & (1 << k) != 0) as u8 as f32;
        }
        let st = &mut x[CODE..];
        st[perm::PRESENT] = 1.0;
        st[perm::TAPPED] = ob.tapped as u8 as f32;
        st[perm::DAMAGE] = squash(ob.damage as f32 / 8.0);
        let (pw, th) = self.pt(c);
        st[perm::POWER] = squash(pw as f32 / 8.0);
        st[perm::TOUGHNESS] = squash(th as f32 / 8.0);
        st[perm::SICK] = (self.is_creature(c) && self.is_sick(c) && !self.has_kw(c, Kw::Haste)) as u8 as f32;
        st[perm::ATTACKING] = ob.attacking as u8 as f32;
        st[perm::BLOCKED] = ob.blocked as u8 as f32;
        if let Some(a) = ob.blocking {
            st[perm::BLOCKING] = 1.0;
            st[perm::BLOCKING_SLOT] = slot_of(a).map_or(0.0, |x| (x + 1) as f32 / 32.0);
        }
        st[perm::STRUCK_FIRST] = ob.struck_first as u8 as f32;
        st[perm::ASKED_BLOCKER] = (pc.asked_blocker == Some(c)) as u8 as f32;
        st[perm::DAMAGE_ATTACKER] = (pc.dmg_att == Some(c)) as u8 as f32;
        st[perm::DAMAGE_BLOCKER] = (pc.dmg_blk == Some(c)) as u8 as f32;
        st[perm::OPTION] = cx.opt_legal(range, act::PERM_N, first, pos) as u8 as f32;
        if side == 0 && pos >= first && pos - first < act::PERM_N as usize {
            let j = (pos - first) as u16;
            for i in 0..4u16 {
                st[perm::ACTIVATE + i as usize] = cx.legal(act::ACTIVATE + j * 4 + i) as u8 as f32;
            }
        }
        st[perm::TARGETED] = pc.targeted.contains(&c) as u8 as f32;
        st[perm::BLOCKERS] = squash(self.battlefield.iter().filter(|&&x| self.objs[x.i()].blocking == Some(c)).count() as f32 / 4.0);
        let kws = self.keywords_of(c);
        for kw in KWS.iter().chain(KWS_V7.iter()) {
            st[kw_float(*kw)] = kws.has(*kw) as u8 as f32;
        }
        st[perm::TOKEN] = self.is_token(c) as u8 as f32;
        st[perm::NEW] = (ob.control_since == self.turn.number) as u8 as f32;
        st[perm::STOLEN] = (ob.controller != ob.owner) as u8 as f32;
        let walker = self.is_type(c, types::PLANESWALKER);
        st[perm::LOYALTY] = squash(self.counters_on(c, crate::db::Counter::Loyalty) as f32 / 8.0);
        st[perm::LOYALTY_READY] = (walker && self.loyalty_ready(c)) as u8 as f32;
        if let Some(Target::Obj(r)) = self.attack_dest(c) {
            st[perm::ATTACKS_WALKER] = 1.0;
            st[perm::ATTACKS_SLOT] = slot_of(r.idx).map_or(0.0, |x| (x + 1) as f32 / 32.0);
        }
        if walker {
            let by = self.battlefield.iter().filter(|&&x| self.attack_dest(x) == Some(Target::Obj(self.obj_ref(c)))).count();
            st[perm::ATTACKED_BY] = squash(by as f32 / 4.0);
        }
        st[perm::ASKED_ATTACKER] = (pc.asked_attacker == Some(c)) as u8 as f32;
        st[perm::LORE] = squash(self.counters_on(c, crate::db::Counter::Lore) as f32 / 4.0);
        st[perm::BACK_FACE] = self.db.is_face(ob.def) as u8 as f32;
        if self.is_copy(c) {
            st[perm::COPY] = 1.0;
            digits(&mut st[perm::COPY_OF..perm::COPY_OF + 32], ids, ob.def);
        }
        if let Some(h) = ob.attached.filter(|&h| self.live(h) && self.objs[h.idx.i()].zone == Zone::Battlefield) {
            st[perm::ATTACHED] = 1.0;
            st[perm::ATTACHED_SLOT] = slot_of(h.idx).map_or(0.0, |x| (x + 1) as f32 / 32.0);
            st[perm::ATTACHED_OPP] = (self.objs[h.idx.i()].controller != me) as u8 as f32;
        }
        st[perm::PREPARED] = self.is_prepared(c) as u8 as f32;
        let wards = self.wards_of(c);
        st[perm::WARD] = wards.len() as f32 / 2.0;
        for w in wards {
            match w {
                WardCost::Mana(m) => st[perm::WARD_MANA] = st[perm::WARD_MANA].max(m.total() as f32 / 4.0),
                WardCost::Life(n) => st[perm::WARD_LIFE] = st[perm::WARD_LIFE].max(n as f32 / 4.0),
                // (A random discard: the same float, ENGINE.md 99.14.)
                WardCost::Discard | WardCost::DiscardRandom => st[perm::WARD_DISCARD] = 1.0,
            }
        }
        st[perm::LOST_ABILITIES] = self.lost_abilities(c) as u8 as f32;
        st[perm::GOADED] = [me, op_].iter().any(|&p| self.goaded_by(c, p)) as u8 as f32;
        let flags = self.flags_of(c);
        st[perm::EXILE_IF_LEAVES] = flags.exile_if_leaves as u8 as f32;
        // ENGINE.md 58.8 (spare floats 91-95).
        st[perm::CANT_BLOCK] = flags.cant_block as u8 as f32;
        st[perm::CANT_BE_BLOCKED] = flags.cant_be_blocked as u8 as f32;
        if !self.counters.is_empty() {
            use crate::db::Counter as K;
            let n: u64 = self
                .counters
                .iter()
                .filter(|x| x.0 == c && !matches!(x.1, K::P1P1 | K::M1M1 | K::Loyalty | K::Lore))
                .map(|x| x.2 as u64)
                .sum();
            st[perm::OTHER_COUNTERS] = squash(n as f32 / 4.0);
        }
        if !self.links.is_empty() {
            let r = self.obj_ref(c);
            let n = self.links.iter().filter(|l| l.source == r && self.live(l.card) && self.objs[l.card.idx.i()].zone == Zone::Exile).count();
            st[perm::EXILED_WITH] = squash(n as f32 / 4.0);
        }
        st[perm::PROTECTED] = !self.protection_of(c).is_empty() as u8 as f32;
        // Layout v5 (ENGINE.md 60): status 96-119.
        let (must, exile_dies, subtypes) = self.effect_counts(c);
        st[perm::MUST_ATTACK] = squash(must as f32 / 2.0);
        st[perm::EXILE_IF_DIES] = squash(exile_dies as f32 / 2.0);
        st[perm::SUBTYPES] = squash(subtypes as f32 / 2.0);
        st[perm::EVOKED] = ob.evoked as u8 as f32;
        st[perm::ESCAPED] = ob.escaped as u8 as f32;
        st[perm::MONSTROUS] = ob.monstrous as u8 as f32;
        st[perm::CHOSEN_PLAYER] = match ob.chosen_player {
            Some(p) if p == me => 1.0,
            Some(_) => -1.0,
            None => 0.0,
        };
        if !self.marks.is_empty() {
            let r = self.obj_ref(c);
            let turn = self.turn.number as u16;
            let (mut exhausted, mut regen, mut granted, mut grants_alt) = (0u32, 0u32, 0u32, 0u32);
            let loss = self.loss_ts(c);
            for &(o, m) in self.marks.iter() {
                if o != r {
                    // (A spell cast for an alternative cost this
                    // permanent gave it, CR 118.9; ENGINE.md 99.15.)
                    if let Mark::AltGranted { granter, .. } = m {
                        if granter == r && self.live(o) && self.objs[o.idx.i()].zone == Zone::Stack {
                            grants_alt += 1;
                        }
                    }
                    continue;
                }
                match m {
                    Mark::Exhausted(k) => {
                        exhausted += 1;
                        // Layout v7 (ENGINE.md 125): which exhaust ability.
                        assert!((k as usize) < perm::EXHAUSTED_K_N, "{}: exhaust ability {k} past the encoding's {}", self.name(c), perm::EXHAUSTED_K_N);
                        st[perm::EXHAUSTED_K + k as usize] = 1.0;
                    }
                    Mark::ChosenColor(k) if (k as usize) < 5 => st[perm::CHOSEN_COLOR + k as usize] = 1.0,
                    // ENGINE.md 124.2.
                    Mark::ChosenCreatureType(t) => type_bits(&mut st[perm::CHOSEN_CREATURE_TYPE..], Some(t)),
                    Mark::Exerted => st[perm::EXERTED] = 1.0,
                    // Layout v6 (ENGINE.md 100.5).
                    Mark::WarpCast => st[perm::WARP_CAST] = 1.0,
                    Mark::RegenShield => regen += 1,
                    Mark::ManaSpent(n) => st[perm::MANA_SPENT] = squash(n as f32 / 8.0),
                    // (A grant a later "loses all abilities" removed
                    // doesn't count, CR 613.7: `granted_observers`.)
                    Mark::Granted { ts, .. } if loss.is_none_or(|l| ts > l) => granted += 1,
                    // Layout v7 (ENGINE.md 125, the public-state gate's G1).
                    Mark::ChosenName(d) => {
                        st[perm::CHOSEN_NAME] = 1.0;
                        if d == crate::game::NO_NAME {
                            st[perm::CHOSEN_NAME_NONE] = 1.0;
                        } else {
                            // (A card outside every identity space - a test card of the rules tests and the
                            // fuzzer - is `UNKNOWN` here as in its card code everywhere; a network's games hold
                            // none: the registries' tests, identity.rs.)
                            let (card, face) = name_face(self.db, d);
                            digits(&mut st[perm::CHOSEN_NAME_DIGITS..perm::CHOSEN_NAME_DIGITS + 32], ids, card);
                            for b in 0..3 {
                                st[perm::CHOSEN_NAME_FACE + b] = (face >> b & 1) as f32;
                            }
                        }
                    }
                    Mark::Entered { times, x } => {
                        st[perm::ENTERED_BIG] = 1.0;
                        st[perm::ENTERED_TIMES] = squash(times as f32 / 8.0);
                        st[perm::ENTERED_X] = squash(x as f32 / 8.0);
                    }
                    Mark::UsedTurn(t) if t == turn => st[perm::USED_TURN] = 1.0,
                    Mark::Harnessed => st[perm::HARNESSED] = 1.0,
                    Mark::Boasted(t) if t == turn => st[perm::BOASTED] = 1.0,
                    Mark::KickerX(v) => {
                        st[perm::KICKER_X] = 1.0;
                        st[perm::KICKER_X_VAL] = squash(v as f32 / 8.0);
                    }
                    Mark::Saddled(t) if t == turn => st[perm::SADDLED] = 1.0,
                    Mark::ModesUsed(b) => {
                        for i in 0..8 {
                            st[perm::MODES_USED + i] = (b >> i & 1) as f32;
                        }
                    }
                    Mark::Parity(k) => {
                        st[perm::PARITY] = 1.0;
                        st[perm::PARITY_ODD] = (k == 1) as u8 as f32;
                    }
                    Mark::LookedHand => st[perm::LOOKED_HAND] = 1.0,
                    Mark::DelveLate => st[perm::DELVE_LATE] = 1.0,
                    Mark::DealtDamage(t) if t == turn => st[perm::DEALT_DAMAGE] = 1.0,
                    Mark::PriestPending => st[perm::PRIEST_PENDING] = 1.0,
                    Mark::NotSorceryTiming => st[perm::NOT_SORCERY] = 1.0,
                    Mark::Converge(m) => {
                        st[perm::CONVERGE] = 1.0;
                        for i in 0..5 {
                            st[perm::CONVERGE_COLORS + i] = (m >> i & 1) as f32;
                        }
                    }
                    _ => {}
                }
            }
            st[perm::EXHAUSTED] = squash(exhausted as f32 / 2.0);
            st[perm::REGEN] = squash(regen as f32 / 2.0);
            st[perm::GRANTED_TRIGGERS] = squash(granted as f32 / 2.0);
            st[perm::GRANTS_ALT] = squash(grants_alt as f32 / 2.0);
        }
        // Layout v6 (ENGINE.md 100.5): status 120-143 (the marks' above).
        st[perm::LEGENDARY] = self.is_legendary(c) as u8 as f32;
        if pc.grants {
            st[perm::GRANTED_ACTIVATED] = squash(self.granted_activated(c).len() as f32 / 2.0);
        }
        if !self.stack.is_empty() {
            let r = self.obj_ref(c);
            st[perm::NOTED] = squash(self.stack.iter().filter(|s| s.noted.contains(&r)).count() as f32 / 2.0);
        }
        st[perm::ENTERED] = (ob.entered as u32 == self.turn.number) as u8 as f32;
        // ENGINE.md 100.5.1: status 129-132.
        let w6d = &self.db.def(ob.def).w6;
        if w6d.kept_from.is_some() {
            st[perm::KEPT_ABILITY] = (w6d.kept_index as f32 + 1.0) / 8.0;
        }
        if pc.control_fx {
            if let Some((eot, lasting)) = self.w6_control_layers(c) {
                st[perm::CONTROL_EOT] = eot.map_or(0.0, side_of);
                st[perm::CONTROL_LASTING] = side_of(lasting);
            }
            if let Some(v) = self.w6_aura_control_place(c) {
                st[perm::AURA_CONTROL] = v;
            }
        }
        if !self.resolved.is_empty() || !self.done_once.is_empty() {
            let r = self.obj_ref(c);
            let n: u32 = self.resolved.iter().filter(|x| x.0 == r).map(|x| x.1 as u32).sum();
            st[perm::RESOLVED] = squash(n as f32 / 4.0);
            st[perm::DONE_ONCE] = squash(self.done_once.iter().filter(|x| x.0 == r).count() as f32 / 2.0);
        }
        // Layout v7 (ENGINE.md 125): picks in progress.
        if let Some((rank, by_me, by_opp)) = cx.picks.of(c) {
            st[perm::PICK_RANK] = squash(rank as f32 / 8.0);
            st[perm::PICKS_ME] = squash(by_me as f32 / 2.0);
            st[perm::PICKS_OPP] = squash(by_opp as f32 / 2.0);
        }
    }

    /// The frame's hand card at sorted position `s` into its slot `x`.
    fn write_hand(&self, cx: &Cx, s: usize, x: &mut [f32]) {
        let hand = &cx.hand;
        let c = hand[s];
        let def = self.objs[c.i()].def;
        code(&mut x[..CODE], self.db, cx.ids, def);
        let st = &mut x[CODE..];
        st[hand::PRESENT] = 1.0;
        st[hand::COPIES] = hand.iter().filter(|&&x| self.objs[x.i()].def == def).count() as f32 / 4.0;
        // (No paging: a hand's ids are its 64 positions, the deck limit.)
        st[hand::LEGAL] = (s < act::HAND_N as usize && cx.legal(act::HAND + s as u16)) as u8 as f32;
        st[hand::ABILITY_LEGAL] = (s < act::HAND_N as usize && cx.legal(act::HAND_ABILITY + s as u16)) as u8 as f32;
        st[hand::OPP_KNOWS] = (self.objs[c.i()].known & (1 << cx.op_) != 0) as u8 as f32;
        st[hand::LAND] = self.def_of(c).is(types::LAND) as u8 as f32;
        // What its `HAND` id does: cast or play its front face, its other
        // face (an MDFC's back face, an Adventure), or both (a face choice
        // follows, ENGINE.md 25).
        if let Some(d) = cx.d.filter(|_| s < act::HAND_N as usize) {
            let (front, other) = match d.choice_of(act::HAND + s as u16) {
                Some(Choice::Cast(_)) | Some(Choice::Play(_)) => (true, false),
                Some(Choice::CastFace(_)) | Some(Choice::PlayFace(_)) => (false, true),
                Some(Choice::Faces(_, m)) => (m & (FACE_CAST | FACE_PLAY) != 0, m & (OTHER_CAST | OTHER_PLAY) != 0),
                _ => (false, false),
            };
            st[hand::FRONT] = front as u8 as f32;
            st[hand::OTHER] = other as u8 as f32;
        }
        // Layout v7 (ENGINE.md 125): picks in progress.
        if let Some((rank, me, opp)) = cx.picks.of(c) {
            st[hand::PICKED] = (me + opp) as f32 / 4.0;
            st[hand::PICK_RANK] = squash(rank as f32 / 8.0);
        }
    }

    /// The stack item at position `pos` from the top (the page's first
    /// position of the `STACK` range `first`) into its slot `x`.
    fn write_stack(&self, cx: &Cx, stack_targets: &[Target], pos: usize, first: usize, x: &mut [f32]) {
        let item = &self.stack[self.stack.len() - 1 - pos];
        let def = match item.kind {
            StackKind::Spell { card } => self.objs[card.i()].def,
            StackKind::Ability { ability, .. } => ability.def,
        };
        self.write_stack_item(cx, stack_targets, item, def, false, x);
        let _ = first;
    }

    /// A gone spell's item (`Game::spell_lki`: CR 608.2h, "copy it") as a stack slot shows an item
    /// (layout v8's `lki_spells` tokens, ENGINE.md 236): its definition as it last existed there,
    /// and none of the facts its card now has (marks, "exile it instead", flashback, can't be
    /// countered, targeted: the card is a new object, CR 400.7).
    pub(crate) fn write_departed_item(&self, cx: &Cx, def: DefId, item: &crate::game::StackItem, x: &mut [f32]) {
        self.write_stack_item(cx, &[], item, def, true, x);
    }

    /// A stack slot's floats of `item` (definition `def`): on the stack, or gone (`departed`).
    fn write_stack_item(&self, cx: &Cx, stack_targets: &[Target], item: &crate::game::StackItem, def: DefId, departed: bool, x: &mut [f32]) {
        let ids = cx.ids;
        let (me, knower) = (cx.me, cx.knower);
        let slot_of = |c: CardIdx| -> Option<usize> { cx.perm_pos(c).map(|x| x.1) };
        let kind = match item.kind {
            StackKind::Spell { .. } => 1,
            StackKind::Ability { ability, .. } => if matches!(ability.slot, AbilitySlot::Trigger(_)) { 3 } else { 2 },
        };
        code(&mut x[..CODE], self.db, ids, def);
        let st = &mut x[CODE..];
        st[0] = 1.0;
        st[kind] = 1.0;
        st[4] = (item.controller == me) as u8 as f32;
        st[5] = item.modes.len() as f32 / 4.0;
        st[6] = item.cost_option as f32 / 4.0;
        st[7] = item.targets.len() as f32 / 4.0;
        // ENGINE.md 58.8 (spare float 31).
        st[stack::X] = squash(item.x as f32 / 8.0);
        // Layout v5 (ENGINE.md 60): status 32-71.
        for &m in &item.modes {
            if (m as usize) < stack::MODES_N {
                st[stack::MODES + m as usize] += 0.5;
            }
        }
        if item.alt != 0 {
            st[stack::ALT] = 1.0;
            st[stack::ALT_INDEX] = item.alt as f32 / 4.0;
        }
        {
            use crate::game::CastFrom as F;
            let from = match item.from {
                F::Hand => None,
                F::Flashback => Some(0),
                F::FlashbackMana => Some(1),
                F::Escape => Some(2),
                F::Permission { .. } | F::Taxed(_) | F::Airbent(_) => Some(3),
                F::Retrace | F::Mayhem | F::Paragon => Some(4),
                F::Miracle => Some(5),
                F::LibraryTop | F::LibraryTopMana => Some(6),
            };
            if let Some(k) = from {
                st[stack::FROM + k] = 1.0;
            }
            st[stack::FREE] = matches!(item.from, F::Permission { free: true, .. }) as u8 as f32;
        }
        let origin = match item.origin {
            Zone::Hand | Zone::Nowhere => None,
            Zone::Graveyard => Some(0),
            Zone::Exile | Zone::FaceDown => Some(1),
            Zone::Library => Some(2),
            Zone::Battlefield | Zone::Stack | Zone::Command | Zone::PhasedOut => Some(3),
        };
        if let Some(k) = origin {
            st[stack::ORIGIN + k] = 1.0;
        }
        st[stack::DELVED] = squash(item.delved as f32 / 4.0);
        st[stack::AMOUNT] = squash(item.ev.amount as f32 / 8.0);
        st[stack::NOTED] = squash(item.noted.len() as f32 / 4.0);
        for (k, &n) in item.division.iter().take(2).enumerate() {
            st[stack::DIVISION + k] = squash(n as f32 / 8.0);
        }
        st[stack::ATTACK_AS] = item.attack_as.is_some() as u8 as f32;
        st[stack::ATTACK_WALKER] = matches!(item.attack_as, Some(Some(_))) as u8 as f32;
        st[stack::SPLICED] = squash(item.spliced.len() as f32 / 4.0);
        // Layout v6 (ENGINE.md 100.5): status 72-151. The exiled cards it
        // targets and noted (all of them in `bag::EXILE_REFS`), its first
        // exiled target and its first noted object.
        {
            let exiled = |r: crate::ids::ObjRef| self.live(r) && matches!(self.objs[r.idx.i()].zone, Zone::Exile | Zone::FaceDown);
            let seen = |c: CardIdx| !self.hidden_obj(c) || self.knows(knower, c);
            let ex_t: Vec<crate::ids::ObjRef> = item
                .targets
                .iter()
                .filter_map(|&(_, t)| match t {
                    Target::Obj(r) if exiled(r) => Some(r),
                    _ => None,
                })
                .collect();
            st[stack::TARGETS_EXILED] = squash(ex_t.len() as f32 / 4.0);
            st[stack::NOTED_EXILED] = squash(item.noted.iter().filter(|&&r| exiled(r)).count() as f32 / 4.0);
            if let Some(&r) = ex_t.first() {
                st[stack::EXILE_TARGET] = 1.0;
                st[stack::EXILE_TARGET + 1] = (self.objs[r.idx.i()].owner != me) as u8 as f32;
                if seen(r.idx) {
                    digits(&mut st[stack::EXILE_TARGET + 2..stack::EXILE_TARGET + 34], ids, self.objs[r.idx.i()].def);
                }
            }
            // (A noted library card the knower lost track of: as a gone one, ENGINE.md 235.)
            if let Some(&r) = item.noted.first().filter(|&&r| self.ref_seen_live(knower, r)) {
                let ob = &self.objs[r.idx.i()];
                if ob.zone == Zone::Battlefield {
                    st[stack::NOTED_PERM + (ob.controller != me) as usize] = 1.0;
                    st[stack::NOTED_SLOT] = slot_of(r.idx).map_or(0.0, |x| (x + 1) as f32 / 32.0);
                } else if ob.zone != Zone::Nowhere {
                    st[stack::NOTED_CARD] = 1.0;
                    st[stack::NOTED_THEIRS] = (ob.owner != me) as u8 as f32;
                    if seen(r.idx) {
                        digits(&mut st[stack::NOTED_DIGITS..stack::NOTED_DIGITS + 32], ids, ob.def);
                    }
                }
            }
            if let (StackKind::Spell { card }, false) = (item.kind, departed) {
                let r = self.obj_ref(card);
                let granter = self.marks.iter().find_map(|&(o, m)| match m {
                    Mark::AltGranted { granter, .. } if o == r => Some(granter),
                    _ => None,
                });
                // ENGINE.md 100.5.1: the mana spent to cast it.
                if let Some(n) = self.marks.iter().find_map(|&(o, m)| match m {
                    Mark::ManaSpent(n) if o == r => Some(n),
                    _ => None,
                }) {
                    st[stack::MANA_SPENT] = squash(n as f32 / 8.0);
                }
                if let Some(g) = granter {
                    st[stack::ALT_GRANTED] = 1.0;
                    if self.live(g) && self.objs[g.idx.i()].zone == Zone::Battlefield {
                        st[stack::ALT_GRANTER_SLOT] = slot_of(g.idx).map_or(0.0, |x| (x + 1) as f32 / 32.0);
                        st[stack::ALT_GRANTER_OPP] = (self.objs[g.idx.i()].controller != me) as u8 as f32;
                    }
                }
                // Layout v7 (ENGINE.md 125, the gate's G1): the spell's marks.
                for &(o, m) in self.marks.iter() {
                    if o != r {
                        continue;
                    }
                    match m {
                        Mark::ConvergePending(b) => {
                            st[stack::CONVERGE_PENDING] = 1.0;
                            for i in 0..5 {
                                st[stack::CONVERGE_PENDING_COLORS + i] = (b >> i & 1) as f32;
                            }
                        }
                        Mark::Converge(b) => {
                            st[stack::CONVERGE] = 1.0;
                            for i in 0..5 {
                                st[stack::CONVERGE_COLORS + i] = (b >> i & 1) as f32;
                            }
                        }
                        Mark::MvCap(n) => {
                            st[stack::MV_CAP] = 1.0;
                            st[stack::MV_CAP_VAL] = n as f32 / 8.0;
                        }
                        Mark::HasteMana => st[stack::HASTE_MANA] = 1.0,
                        Mark::NotSorceryTiming => st[stack::NOT_SORCERY] = 1.0,
                        Mark::FreeFromHand => st[stack::FREE_FROM_HAND] = 1.0,
                        _ => {}
                    }
                }
            }
        }
        if let (StackKind::Spell { card }, false) = (item.kind, departed) {
            st[stack::EXILED_AFTER] = self.gy_exile.contains(&card) as u8 as f32;
            st[stack::FLASHBACK] = self.objs[card.i()].flashback as u8 as f32;
        }
        match item.kind {
            StackKind::Spell { card } => {
                st[stack::COPY] = self.is_copy_obj(card) as u8 as f32;
                // (Squashed: a u32 the row limit doesn't bound, ENGINE.md 142.4; exact as before below 512.)
                st[stack::TIMES] = squash(item.times as f32 / 4.0);
                if departed {
                    st[stack::BESTOWED] = self.db.def(def).bestowed as u8 as f32;
                } else {
                    st[stack::BESTOWED] = self.def_of(card).bestowed as u8 as f32;
                    st[stack::UNCOUNTERABLE] = self.spell_uncounterable(card) as u8 as f32;
                    st[stack::TARGETED] = stack_targets.iter().any(|t| matches!(t, Target::Obj(r) if r.idx == card && self.live(*r))) as u8 as f32;
                }
            }
            StackKind::Ability { ability, source } => {
                st[stack::TARGETED] = stack_targets.contains(&Target::Stack(item.id)) as u8 as f32;
                let i = match ability.slot {
                    AbilitySlot::Spell => None,
                    AbilitySlot::Trigger(i) | AbilitySlot::Activated(i) | AbilitySlot::Hand(i) => Some(i),
                    AbilitySlot::Graveyard(i) => {
                        st[stack::GRAVEYARD] = 1.0;
                        Some(i)
                    }
                };
                st[stack::SLOT] = i.map_or(0.0, |i| (i as f32 + 1.0) / 8.0);
                // Layout v7 (ENGINE.md 125): which object it is from.
                cx.write_ref(&mut st[stack::SOURCE..stack::SOURCE + super::tail_encode::rf::W], source);
            }
        }
        for (k, &(req, t)) in item.targets.iter().take(2).enumerate() {
            let tb = &mut st[8 + 8 * k..16 + 8 * k];
            match t {
                Target::Player(p) => tb[(p != me) as usize] = 1.0,
                Target::Obj(r) if self.live(r) => match self.objs[r.idx.i()].zone {
                    Zone::Battlefield => {
                        let side = (self.objs[r.idx.i()].controller != me) as usize;
                        tb[2 + 2 * side] = 1.0;
                        tb[3 + 2 * side] = slot_of(r.idx).map_or(0.0, |x| x as f32 / 32.0);
                    }
                    Zone::Stack => {
                        tb[6] = 1.0;
                        let pos = self.stack.iter().rev().position(|x| x.kind == StackKind::Spell { card: r.idx }).unwrap_or(0);
                        tb[7] = squash(pos as f32 / 8.0);
                    }
                    _ => {}
                },
                Target::Obj(_) => {}
                // An ability on the stack: its stack slot.
                Target::Stack(id) => {
                    if let Some(pos) = self.stack.iter().rev().position(|x| x.id == id) {
                        tb[6] = 1.0;
                        tb[7] = squash(pos as f32 / 8.0);
                    }
                }
            }
            // Layout v7 (ENGINE.md 125): its requirement.
            st[stack::TARGET_REQ + k] = (req as f32 + 1.0) / 8.0;
        }
        // Layout v7 (ENGINE.md 125): a triggered ability's event.
        cx.write_ev(&mut st[stack::EV..stack::EV + super::tail_encode::ev::W], &item.ev);
    }

    /// The list block of the knower's decision (ENGINE.md 11, 65.10, 100.2;
    /// layout v7 125): its entries by absolute position (`whole`: v7; a
    /// paged list's other pages' positions empty for a graveyard list, the
    /// whole pile for a looked-at pile), or as layout v6 shows them (a
    /// page's window at slots 0..).
    fn list_block(&self, cx: &Cx, whole: bool) -> ListBlock {
        let Some(d) = cx.d else { return ListBlock::default() };
        let gy = self.decision_graveyard_list(cx.me, d);
        if !gy.is_empty() {
            let first = if whole { d.range_first(act::LIBRARY, act::LIBRARY_N) as usize } else { 0 };
            let mut entries: Vec<Option<ListEntry>> = vec![None; first];
            let defs: Vec<DefId> = gy.iter().flatten().map(|&c| self.objs[c.i()].def).collect();
            entries.extend(gy.iter().map(|&c| {
                c.map(|c| {
                    let def = self.objs[c.i()].def;
                    ListEntry { def, card: Some(c), copies: defs.iter().filter(|&&x| x == def).count() }
                })
            }));
            if !whole {
                entries.truncate(LIST);
            }
            return ListBlock { graveyard: true, first, entries };
        }
        let first = if whole { d.range_first(act::LIBRARY, act::LIBRARY_N) as usize } else { 0 };
        if whole {
            if let Some(v) = self.decision_list_by_ids(d) {
                let entries = v
                    .iter()
                    .map(|e| e.map(|(def, card)| ListEntry { def, card, copies: v.iter().flatten().filter(|x| x.0 == def).count() }))
                    .collect();
                return ListBlock { graveyard: false, first, entries };
            }
        }
        let list = self.decision_list(cx.me, whole);
        let mut entries: Vec<Option<ListEntry>> = list
            .iter()
            .map(|&(def, card)| Some(ListEntry { def, card, copies: list.iter().filter(|x| x.0 == def).count() }))
            .collect();
        if !whole {
            entries.truncate(LIST);
        }
        ListBlock { graveyard: false, first, entries }
    }

    /// List entry `k` (an absolute position in layout v7) into its slot `x`.
    fn write_list_entry(&self, cx: &Cx, list: &ListBlock, k: usize, e: &ListEntry, v7: bool, x: &mut [f32]) {
        let d = cx.d.expect("a list of the knower's decision");
        code(&mut x[..CODE], self.db, cx.ids, e.def);
        let s = &mut x[CODE..];
        s[list::PRESENT] = 1.0;
        s[list::OPTION] = cx.opt_legal(act::LIBRARY, act::LIBRARY_N, list.first, k) as u8 as f32;
        s[list::COPIES] = e.copies as f32 / 4.0;
        if list.graveyard {
            let c = e.card.expect("a graveyard list's card");
            s[list::THEIRS] = (self.objs[c.i()].owner != cx.me) as u8 as f32;
            s[list::CHOSEN] = self.delve_exiling(c) as u8 as f32;
        } else if v7 && d.kind == crate::decision::DecisionKind::ChooseMode && matches!(self.agenda.last(), Some(Task::ChooseAbility { .. })) {
            // The fourth slot's ability choice: each option's ability's
            // index in the definition that has it (+ 1) / 4 (ENGINE.md
            // 100.2; the audit's gap #16, inside layout v5).
            if let Some(a) = cx.opt_id(act::LIBRARY, act::LIBRARY_N, list.first, k) {
                if let Some(crate::decision::Choice::Ability(c, slot)) = d.choice_of(a) {
                    if let crate::db::AbilitySlot::Activated(i) = self.activated_home(c, slot).1 {
                        s[list::ABILITY] = (i as f32 + 1.0) / 4.0;
                    }
                }
            }
        }
        // Layout v7 (ENGINE.md 125): picks in progress.
        if let Some((rank, me, opp)) = e.card.and_then(|c| cx.picks.of(c)) {
            s[list::PICKED] = (me + opp) as f32 / 4.0;
            s[list::PICK_RANK] = squash(rank as f32 / 8.0);
        }
    }

    /// The ward abilities permanent `c` has (CR 702.21): its own and those a
    /// permanent its controller controls gives it ("other creatures you
    /// control have ward"), unless it lost them (613.7: a later "loses all
    /// abilities"; the `TrigPred::Granted` test).
    fn wards_of(&self, c: CardIdx) -> Vec<WardCost> {
        let mut v: Vec<WardCost> = self.abilities(c).ward.into_iter().collect();
        if self.is_creature(c) {
            let loss = self.loss_ts(c);
            for q in self.permanents_of(self.objs[c.i()].controller) {
                if q == c {
                    continue;
                }
                if let Some(w) = self.abilities(q).grants_ward {
                    if loss.is_none_or(|l| l < self.objs[q.i()].timestamp) {
                        v.push(w);
                    }
                }
            }
        }
        v
    }

    /// Per-identity counts, in the frame of seat `me` with `knower`'s
    /// knowledge (ENGINE.md 100.5: `knower` is `me` but while it decides
    /// for the other seat, CR 722).
    fn encode_bags(&self, me: PlayerId, knower: PlayerId, ids: &[u16], out: &mut [f32]) {
        let op_ = opp(me);
        // (In a controlled turn the controller sees the controlled player's
        // hand, CR 722.3: `encode_features` checks it.)
        for &c in &self.players[me as usize].hand {
            // (A card promised to a delve in progress, `Mark::DelvePromised`:
            // committed, as a graveyard card chosen for it is; ENGINE.md
            // 100.4.9.)
            let b = if self.delve_promising(c) { bag::MY_EXILE } else { bag::MY_HAND };
            bag_add(out, ids, b, self.objs[c.i()].def);
        }
        for &c in &self.battlefield {
            // (By what it is: a copy by its own identity, ENGINE.md 26.)
            let o = &self.objs[c.i()];
            bag_add(out, ids, if o.controller == me { bag::MY_BATTLEFIELD } else { bag::OPP_BATTLEFIELD }, self.perm_identity(knower, c));
        }
        // (Shared zones, ENGINE.md 281: the one graveyard, once, as the frame's.)
        let gy_seats = [me, op_];
        for &p in &gy_seats[..if self.spec.shared_zones { 1 } else { 2 }] {
            for &c in &self.players[self.zp(p as usize)].graveyard {
                // A card chosen for a delve in progress (`Mark::DelveExile`)
                // stays in the graveyard until the payment ends (CR 601.2h;
                // ENGINE.md 51.6) but is committed: it is in its owner's
                // exile bag, so the picks so far are seen by identity
                // (ENGINE.md 65).
                let b = match (p == me, self.delve_exiling(c)) {
                    (true, false) => bag::MY_GRAVEYARD,
                    (false, false) => bag::OPP_GRAVEYARD,
                    (true, true) => bag::MY_EXILE,
                    (false, true) => bag::OPP_EXILE,
                };
                bag_add(out, ids, b, self.objs[c.i()].def);
            }
        }
        for &c in &self.exile {
            let o = &self.objs[c.i()];
            bag_add(out, ids, if o.owner == me { bag::MY_EXILE } else { bag::OPP_EXILE }, o.def);
        }
        // Cards exiled face down (ENGINE.md 30): by identity where the viewer
        // knows it (its owner saw it go there); the others are in the
        // opponent's hidden pool below.
        for &c in &self.face_down {
            let o = &self.objs[c.i()];
            if self.knows(knower, c) {
                bag_add(out, ids, if o.owner == me { bag::MY_EXILE } else { bag::OPP_EXILE }, o.def);
            }
        }
        for &c in &self.command {
            // (Dungeons are in the globals, ENGINE.md 27.7.)
            if self.is_dungeon(c) {
                continue;
            }
            let o = &self.objs[c.i()];
            bag_add(out, ids, if o.controller == me { bag::MY_EMBLEMS } else { bag::OPP_EMBLEMS }, o.def);
        }
        // The frame's library: its owner knows its contents (the decklist,
        // less what is elsewhere). A controller framed in the controlled
        // seat (ENGINE.md 100.5) knows them with open decklists (its hand
        // is seen, CR 722.3, and every other card of theirs is public or
        // known); with hidden decks, the cards it knows exactly and by its
        // clouds (the rest of what it knows of their pool is the match's,
        // `encode_match`).
        let flipped = me != knower;
        // (Shared zones, ENGINE.md 281: the library is no player's own - its
        // cards are in the hidden pool below, from either seat.)
        let my_lib: &[CardIdx] = if self.spec.shared_zones { &[] } else { &self.players[me as usize].library };
        for &c in my_lib {
            let known = self.knows(knower, c);
            if !flipped || !self.spec.hidden_decks || known {
                bag_add(out, ids, bag::MY_LIBRARY, self.objs[c.i()].def);
            }
            if known {
                bag_add(out, ids, bag::MY_LIBRARY_KNOWN, self.objs[c.i()].def);
            }
        }
        if flipped && self.spec.hidden_decks {
            for k in self.clouds.iter().filter(|k| k.viewer == knower && k.owner == me) {
                for &d in &k.defs {
                    bag_add(out, ids, bag::MY_LIBRARY, d);
                }
            }
        }
        let opl = &self.players[op_ as usize];
        let opp_face_down = self.face_down.iter().copied().filter(|&c| self.objs[c.i()].owner == op_ && !self.knows(knower, c));
        // (Their face-down permanents the viewer doesn't know: in the
        // hidden pool; ENGINE.md 31.)
        let opp_fd_perms = self.face_down_ids.iter().map(|x| x.0).filter(|&c| self.objs[c.i()].owner == op_ && !self.knows(knower, c));
        // (With hidden decks the opponent's unknown cards are not read: the
        // match writes `OPP_HIDDEN` from what the viewer knows of their
        // pool, ENGINE.md 36.11. Framed in the other seat, the frame's
        // opponent is the knower itself, who knows its own deck and hand.)
        let open = !self.spec.hidden_decks || flipped;
        let opp_lib = &self.players[self.zp(op_ as usize)].library;
        for c in opl.hand.iter().copied().chain(opp_lib.iter().copied()).chain(opp_face_down).chain(opp_fd_perms) {
            let d = self.ident(c);
            let zone = self.objs[c.i()].zone;
            if !(self.knows(knower, c) || (flipped && zone == Zone::Hand)) {
                if open {
                    bag_add(out, ids, bag::OPP_HIDDEN, d);
                }
            } else if zone == Zone::Hand {
                bag_add(out, ids, bag::OPP_HAND_KNOWN, d);
            } else {
                bag_add(out, ids, bag::OPP_LIBRARY_KNOWN, d);
            }
        }
        for k in self.clouds.iter().filter(|k| k.viewer == knower && k.owner == op_) {
            let b = if k.hand { bag::OPP_HAND_CLOUD } else { bag::OPP_LIBRARY_KNOWN };
            for &d in &k.defs {
                bag_add(out, ids, b, d);
            }
        }
        // Layout v5 (ENGINE.md 60): the exiled cards each player may play
        // (a face-down one where the viewer knows it; their number is
        // `g5::EXILE_PLAY`).
        if !self.permissions.is_empty() {
            for &c in self.exile.iter().chain(self.face_down.iter()) {
                if self.objs[c.i()].zone == Zone::FaceDown && !self.knows(knower, c) {
                    continue;
                }
                for (b, p) in [(bag::MY_EXILE_PLAY, me), (bag::OPP_EXILE_PLAY, op_)] {
                    if self.exile_permission(p, c).is_some() {
                        bag_add(out, ids, b, self.objs[c.i()].def);
                    }
                }
            }
        }
        // Layout v6 (ENGINE.md 100.5): the exiled cards stack items target
        // or noted (a face-down one where the knower knows it), the
        // phased-out permanents by controller (by what they are, as on the
        // battlefield), the frame's hand cards its opponent knows.
        for item in &self.stack {
            let targets = item.targets.iter().filter_map(|&(_, t)| match t {
                Target::Obj(r) => Some(r),
                _ => None,
            });
            for r in targets.chain(item.noted.iter().copied()) {
                if !self.live(r) {
                    continue;
                }
                let z = self.objs[r.idx.i()].zone;
                if z == Zone::Exile || (z == Zone::FaceDown && self.knows(knower, r.idx)) {
                    bag_add(out, ids, bag::EXILE_REFS, self.objs[r.idx.i()].def);
                }
            }
        }
        for &c in &self.w3.phased {
            let o = &self.objs[c.i()];
            bag_add(out, ids, if o.controller == me { bag::MY_PHASED } else { bag::OPP_PHASED }, self.perm_identity(knower, c));
        }
        for &c in &self.players[me as usize].hand {
            if self.objs[c.i()].known & (1 << op_) != 0 {
                bag_add(out, ids, bag::MY_HAND_KNOWN, self.objs[c.i()].def);
            }
        }
        // A count goes through the feature transform like every other one (ENGINE.md 46): exact up to
        // 512 cards of an identity, logarithmic past them. With no cap on permanents (26.11.6) a bag
        // could grow without bound (ENGINE.md 152.5: exponential fuzz seeds, feature 3248 = 6760.5).
        // (Each entry counts at most one 0.25 per object, or per stack reference for EXILE_REFS: with
        // fewer than 512 of those together no entry passes `SQUASH_FROM`, where `squash` is the
        // identity, so the pass is skipped.)
        let refs: usize = self.stack.iter().map(|s| s.targets.len() + s.noted.len()).sum();
        if self.objs.len() + refs > 4 * SQUASH_FROM as usize {
            for v in &mut out[O_BAGS..O_BAGS + BAGS * D] {
                *v = squash(*v);
            }
        }
    }

    /// The globals of layout v7 (ENGINE.md 124.2, `g7::*`).
    fn encode_globals_v7(&self, me: PlayerId, g: &mut [f32]) {
        if self.pool_restr.is_empty() {
            return;
        }
        for (side, p) in [me, opp(me)].into_iter().enumerate() {
            let o = &mut g[g7::PLAYER * side..g7::PLAYER * (side + 1)];
            let mut n = [0u32; g7::PLAYER];
            for &(q, ty, only, k) in &self.pool_restr {
                if q == p && only & crate::db::SPEND_CHOSEN_CREATURE_TYPE != 0 {
                    assert!((ty as usize) < g7::COLOURS, "mana of a chosen creature type is coloured (the lowering)");
                    let t = crate::doomsday_b::type_of(only).map_or(g7::NO_TYPE, |t| t as usize);
                    n[g7::TYPES * ty as usize + t] += k as u32;
                }
            }
            for (x, &k) in o.iter_mut().zip(n.iter()) {
                if k > 0 {
                    *x = squash(k as f32 / 4.0);
                }
            }
        }
    }

    /// The globals of layout v6 (ENGINE.md 100.5, `g6::*`).
    fn encode_globals_v6(&self, me: PlayerId, ids: &[u16], g: &mut [f32]) {
        let t = &self.turn;
        for (side, p) in [me, opp(me)].into_iter().enumerate() {
            let pl = &self.players[p as usize];
            let o = &mut g[g6::PLAYER * side..g6::PLAYER * (side + 1)];
            o[g6::ARTIFACT_ENTERED] = pl.artifact_entered as u8 as f32;
            o[g6::LIFE_GAINED] = squash(pl.life_gained as f32 / 4.0);
            if !self.w3.phased.is_empty() {
                let ctl = |c: &&CardIdx| self.objs[c.i()].controller == p;
                o[g6::PHASED] = squash(self.w3.phased.iter().filter(ctl).count() as f32 / 4.0);
                o[g6::PHASED_INDIRECT] = squash(self.w3.indirect.iter().filter(ctl).count() as f32 / 4.0);
            }
            o[g6::NEXT_TURN_CONTROLLED] = self.next_turn_controller(p).is_some_and(|q| q != p) as u8 as f32;
            o[g6::CONTROLLED] = (t.active == p && self.turn_controller().is_some_and(|q| q != p)) as u8 as f32;
            // ENGINE.md 100.5.1.
            o[g6::LANDS_ENTERED] = squash(self.lands_entered_this_turn(p) as f32 / 4.0);
            o[g6::TOKENS_CREATED] = (self.w6.tokens_turn[p as usize] == t.number as u16) as u8 as f32;
            // ENGINE.md 123.
            o[g6::UNCOUNTERABLE_NEXT] = squash(pl.uncounterable_next as f32 / 4.0);
            if !self.pool_restr.is_empty() {
                let mut kinds = [0u32; g6::POOL_KINDS_N];
                for &(q, ty, only, n) in &self.pool_restr {
                    // (Mana restricted to creature spells of a chosen type,
                    // CR 106.6, Cavern of Souls: layout v7's block,
                    // `encode_globals_v7`, not v6's kinds: ENGINE.md 124.2.)
                    if q == p && only & crate::db::SPEND_CHOSEN_CREATURE_TYPE == 0 {
                        kinds[16 * ty as usize + pool_kind(only)] += n as u32;
                    }
                }
                for (k, &n) in kinds.iter().enumerate() {
                    o[g6::POOL_KINDS + k] = squash(n as f32 / 4.0);
                }
            }
        }
        // The card whose ability copies keep (ENGINE.md 100.5.1).
        if let Some((kd, _)) = self.battlefield.iter().find_map(|&c| self.db.def(self.objs[c.i()].def).w6.kept_from) {
            digits(&mut g[g6::KEPT_FROM..g6::KEPT_FROM + 32], ids, kd);
        }
        g[g6::VOID] = self.void_active() as u8 as f32;
        use crate::game::Step as S;
        let k = match t.after_combat {
            S::Main2 => None,
            S::Untap => Some(0),
            S::Main1 => Some(1),
            S::End => Some(2),
            _ => Some(3),
        };
        if let Some(k) = k {
            g[g6::AFTER_COMBAT + k] = 1.0;
        }
    }

    /// The globals of layout v5 (ENGINE.md 60, `g5::*`).
    fn encode_globals_v5(&self, me: PlayerId, g: &mut [f32]) {
        let t = &self.turn;
        for (side, p) in [me, opp(me)].into_iter().enumerate() {
            let pl = &self.players[p as usize];
            let o = &mut g[g5::PLAYER * side..g5::PLAYER * (side + 1)];
            o[g5::DRAWN] = squash(pl.drawn as f32 / 4.0);
            o[g5::DRAW_STEP] = squash(pl.draw_step_draws as f32 / 2.0);
            o[g5::NONCREATURE] = squash(pl.noncreature_cast as f32 / 4.0);
            o[g5::SPELLS_GAME] = squash(pl.spells_game as f32 / 16.0);
            o[g5::GAINED_LIFE] = pl.gained_life as u8 as f32;
            o[g5::CANT_GAIN] = pl.cant_gain_life as u8 as f32;
            o[g5::ATTACKED] = squash(pl.attacked_with.len() as f32 / 4.0);
            o[g5::GY_PLAY] = self.gy_play_now(p) as u8 as f32;
            o[g5::GY_EXILE] = (pl.gy_exile_turn == t.number && t.number > 0) as u8 as f32;
            o[g5::CITY] = pl.city_blessing as u8 as f32;
            o[g5::PROTECTED] = self.player_protected(p) as u8 as f32;
            o[g5::POOL_ART] = pl.pool.art as f32 / 4.0;
            o[g5::POOL_HASTE] = pl.pool.haste as f32 / 4.0;
            o[g5::DELAYED] = squash(self.delayed.iter().filter(|d| d.controller == p).count() as f32 / 4.0);
            if !self.permissions.is_empty() {
                let n = self.exile.iter().chain(self.face_down.iter()).filter(|&&c| self.exile_permission(p, c).is_some()).count();
                o[g5::EXILE_PLAY] = squash(n as f32 / 4.0);
            }
            if !self.discarded.is_empty() {
                let n = self
                    .discarded
                    .iter()
                    .filter(|&&r| self.live(r) && self.objs[r.idx.i()].zone == Zone::Graveyard && self.objs[r.idx.i()].owner == p)
                    .count();
                o[g5::DISCARDED] = squash(n as f32 / 4.0);
            }
            // Who knows their library's top cards (ENGINE.md 72).
            let lib = &self.zones_of(p).library;
            for k in 0..TOPS.min(lib.len()) {
                let known = self.objs[lib[lib.len() - 1 - k].i()].known;
                o[g5::TOP_OWNER + k] = (known >> p & 1) as f32;
                o[g5::TOP_OTHER + k] = (known >> opp(p) & 1) as f32;
            }
        }
        g[g5::NORMAL] = (t.normal == me) as u8 as f32;
        g[g5::EXTRA_COMBATS] = squash(t.extra_combats as f32 / 2.0);
        g[g5::COMBAT_GOES_ON] = (t.had_attackers && !self.battlefield.iter().any(|&c| self.objs[c.i()].attacking)) as u8 as f32;
    }

    fn encode_globals(&self, me: PlayerId, knower: PlayerId, g: &mut [f32]) {
        let t = &self.turn;
        g[0] = squash(t.number as f32 / 50.0);
        g[1 + t.step as usize] = 1.0; // 14 steps: 1..15
        g[15] = (t.active == me) as u8 as f32;
        g[16] = (t.priority == me) as u8 as f32;
        g[17] = t.passes as f32 / 2.0;
        g[18] = (t.starting == me) as u8 as f32;
        g[19] = squash(self.spec.max_turns.saturating_sub(t.number) as f32 / 50.0);
        g[20] = squash(self.stack.len() as f32 / 8.0);
        g[21] = squash(self.waiting.len() as f32 / 4.0);
        g[22] = squash(self.extra_turns.len() as f32);
        g[23] = self.outcome.is_some() as u8 as f32;
        for (side, p) in [me, opp(me)].into_iter().enumerate() {
            let pl = &self.players[p as usize];
            let o = &mut g[24 + 40 * side..64 + 40 * side];
            o[0] = squash(pl.life as f32 / 20.0);
            o[1] = squash(pl.hand.len() as f32 / 10.0);
            o[2] = squash(self.zones_of(p).library.len() as f32 / 40.0);
            o[3] = squash(self.zones_of(p).graveyard.len() as f32 / 20.0);
            o[4] = squash(self.exile.iter().chain(self.face_down.iter()).filter(|&&c| self.objs[c.i()].owner == p).count() as f32 / 10.0);
            o[5] = pl.lands_played as f32;
            for k in 0..6 {
                o[6 + k] = pl.pool.amt[k] as f32 / 4.0;
            }
            // (Forgetful Fish's free mulligans, ENGINE.md 281, in the same float below a regular mulligan's step:
            // at most `FREE_MULLIGANS_MAX` = 8, 8/64 < 1/4, so two counts never encode alike; 0 in every other game,
            // whose rows are unchanged.)
            o[12] = pl.mulligans as f32 / 4.0 + pl.free_mulligans as f32 / 64.0;
            o[13] = pl.kept as u8 as f32;
            o[14] = pl.drew_from_empty as u8 as f32;
            o[15] = pl.lost as u8 as f32;
            o[16] = squash(pl.turns as f32 / 25.0);
            o[17] = pl.left_battlefield as u8 as f32;
            // (Power and toughness summed in `Wide`: exact, ENGINE.md 46, 100.7.)
            let (mut perms, mut creatures, mut lands, mut untapped_lands, mut power, mut tough) = (0, 0, 0, 0, 0 as crate::num::Wide, 0 as crate::num::Wide);
            let (mut ready, mut artifacts, mut tokens) = (0, 0, 0);
            for c in self.permanents_of(p) {
                perms += 1;
                let ob = &self.objs[c.i()];
                if self.is_creature(c) {
                    creatures += 1;
                    let (pw, th) = self.pt(c);
                    power += pw.max(0);
                    tough += th.max(0);
                    if !ob.tapped && (!self.is_sick(c) || self.has_kw(c, Kw::Haste)) {
                        ready += 1;
                    }
                }
                if self.is_type(c, types::LAND) {
                    lands += 1;
                    if !ob.tapped {
                        untapped_lands += 1;
                    }
                }
                if self.is_type(c, types::ARTIFACT) {
                    artifacts += 1;
                }
                if self.is_token(c) {
                    tokens += 1;
                }
            }
            o[18] = squash(perms as f32 / 20.0);
            o[19] = squash(creatures as f32 / 10.0);
            o[20] = squash(lands as f32 / 10.0);
            o[21] = squash(untapped_lands as f32 / 10.0);
            o[22] = squash(power as f32 / 20.0);
            o[23] = squash(tough as f32 / 20.0);
            o[24] = squash(ready as f32 / 10.0);
            o[25] = squash(artifacts as f32 / 10.0);
            o[26] = squash(tokens as f32 / 10.0);
            o[27] = squash(self.extra_turns.iter().filter(|&&x| x == p).count() as f32);
            o[28] = pl.lost_life as u8 as f32;
            o[29] = pl.flash_sorceries as u8 as f32;
            // M7b part 2 (ENGINE.md 25).
            o[30] = squash(pl.poison as f32 / 10.0);
            o[31] = squash(
                self.permissions
                    .iter()
                    .filter(|pm| pm.player == p && pm.kind == crate::game::PermKind::Adventure && self.live(pm.card))
                    .count() as f32
                    / 4.0,
            );
            o[32] = squash(self.temp_triggers.iter().filter(|t| t.controller == p).count() as f32 / 2.0);
            o[33] = self.no_max_hand(p) as u8 as f32;
            // M7b part 3b (ENGINE.md 27.4).
            let (room, completed) = self.dungeon(p);
            o[glob::INITIATIVE] = self.has_initiative(p) as u8 as f32;
            o[glob::IN_DUNGEON] = room.is_some() as u8 as f32;
            // (Squashed: the identity for every count a u8 held, ENGINE.md
            // 100.7.)
            o[glob::COMPLETED] = squash(completed as f32 / 2.0);
            o[glob::EXPERIENCE] = squash(pl.experience as f32 / 4.0);
            // Layout v4 (ENGINE.md 35). With hidden decklists the other
            // player's sideboard size is hidden (it tells their basic lands:
            // left at 0, ENGINE.md 102.1).
            if !(self.spec.hidden_decklists && p != knower) {
                o[glob::SIDEBOARD] = self.sideboard_size(p) as f32 / 15.0;
            }
            o[glob::COMPANION] = self.companion_outside(p).is_some() as u8 as f32;
        }
        g[glob::CHOOSER] = (t.chooser == me) as u8 as f32;
        for (side, p) in [me, opp(me)].into_iter().enumerate() {
            if let (Some(r), _) = self.dungeon(p) {
                g[glob::ROOM + crate::dungeon::ROOMS.len() * side + r as usize] = 1.0;
            }
            // ENGINE.md 55: a declared mulligan not yet taken (public).
            g[glob::MULLIGAN_DECLARED + side] = self.players[p as usize].mulligan_declared as u8 as f32;
        }
        // ENGINE.md 58.8: the monarch (CR 724), the viewer 1, the opponent -1.
        g[glob::MONARCH] = match self.monarch {
            Some(p) if p == me => 1.0,
            Some(_) => -1.0,
            None => 0.0,
        };
        // Day and night (CR 731).
        g[104] = (self.day == Some(true)) as u8 as f32;
        g[105] = (self.day == Some(false)) as u8 as f32;
    }

    /// The potential blocker being asked (DeclareBlockers), and the attacker
    /// and blocker of a damage assignment (AssignDamage).
    fn combat_context(&self) -> (Option<CardIdx>, Option<CardIdx>, Option<CardIdx>) {
        if self.pending.is_none() {
            return (None, None, None);
        }
        match self.agenda.last() {
            Some(Task::DeclareBlockers { i }) => (self.potential_blockers().get(*i as usize).copied(), None, None),
            Some(Task::AssignDamage { att, j, .. }) => {
                let blk = self.blockers_of(*att);
                (None, Some(*att), blk.get(*j as usize).copied())
            }
            _ => (None, None, None),
        }
    }

    /// The definitions behind the `LIBRARY` slots of `p`'s pending decision:
    /// a searched library, a looked-at pile, a seen hand (sorted by
    /// definition, ENGINE.md 11).
    fn decision_list(&self, p: PlayerId, whole: bool) -> Vec<(DefId, Option<CardIdx>)> {
        use crate::decision::DecisionKind as K;
        let Some(d) = &self.pending else { return Vec::new() };
        // A companion to reveal (ENGINE.md 35): `LIBRARY` + k is the k-th
        // candidate, by definition.
        if d.kind == K::RevealCompanion {
            return self.companion_candidates(p).into_iter().map(|x| (x, None)).collect();
        }
        // (Layout v7, `whole`: an option's entry at its id's absolute
        // position, ENGINE.md 125; v6: the options' in id order.)
        let at_ids = |f: &dyn Fn(crate::decision::Choice) -> Option<DefId>| -> Vec<(DefId, Option<CardIdx>)> {
            d.options.iter().filter(|o| o.action >= act::LIBRARY).filter_map(|o| f(o.choice).map(|x| (x, None))).collect()
        };
        // "As this enters, [look at an opponent's hand, then] choose a card
        // name" (`Game::choose_name_as_enters`): `LIBRARY` + k is the k-th
        // name of `Game::nameable_defs` (by definition; on a later page, the
        // page's k-th), not a library slot (ENGINE.md 65.10: the list was the
        // namer's library; 127: the list). A Fish name as a spell resolves
        // (Predict, `FishOp::NameMillDraw`) is the same list (ENGINE.md 281).
        let names = d.kind == K::NameCard && (matches!(self.agenda.last(), Some(Task::AsEnters { .. })) || self.fish_naming());
        // The fourth slot's ability choice (ENGINE.md 100.2): `LIBRARY` + k is
        // an ability, by the definition that has it (`Game::activated_home`).
        let abilities = d.kind == K::ChooseMode && matches!(self.agenda.last(), Some(Task::ChooseAbility { .. }));
        let of_choice = |c: crate::decision::Choice| -> Option<DefId> {
            match c {
                crate::decision::Choice::Def(x) if names => Some(x),
                crate::decision::Choice::Ability(c, slot) if abilities => Some(self.activated_home(c, slot).0),
                _ => None,
            }
        };
        if names || abilities {
            if !whole {
                return at_ids(&of_choice);
            }
            panic!("decision_list: option-derived lists by position are `list_block`'s");
        }
        let cards: Vec<CardIdx> = match d.kind {
            K::SearchLibrary | K::NameCard => self.library_sorted(p),
            K::PutOnTop | K::PutOnBottom | K::PutInGraveyard | K::PutInHand | K::PutOntoBattlefield => match self.agenda.last() {
                Some(Task::Run(f)) => {
                    let mut v = self.pile_sorted(&f.pile);
                    // A paged pile (more cards than the 64 list slots,
                    // ENGINE.md 100.1): the page's cards at their slots
                    // (63 a page, the last slot "next page"), as a paged
                    // graveyard list shows its page (100.2); layout v7
                    // (`whole`), the pile at its absolute positions.
                    if let (Stage::Paged { window }, false) = (d.stage, whole) {
                        let w = act::LIBRARY_N as usize - 1;
                        v = v.into_iter().skip(window as usize * w).take(w).collect();
                    }
                    v
                }
                _ => Vec::new(),
            },
            K::ChooseDiscard => {
                // (Whose hand: an option's card there. A permanent may be
                // offered too, before them in id order: "exile a card from
                // their hand or target permanent", ENGINE.md 65.10.)
                let owner = d
                    .options
                    .iter()
                    .find_map(|o| match o.choice {
                        crate::decision::Choice::Card(c) if self.objs[c.i()].zone == Zone::Hand => Some(self.objs[c.i()].owner),
                        _ => None,
                    })
                    .unwrap_or(opp(p));
                self.hand_sorted(owner)
            }
            // Bolas's Citadel (ENGINE.md 31): the top card of the decider's
            // library, which they may look at any time, cast or played at
            // `LIBRARY` + 0 (either face: ENGINE.md 65.10).
            K::Priority => d
                .options
                .iter()
                .find_map(|o| match o.choice {
                    crate::decision::Choice::Cast(c)
                    | crate::decision::Choice::Play(c)
                    | crate::decision::Choice::CastFace(c)
                    | crate::decision::Choice::PlayFace(c)
                    | crate::decision::Choice::Faces(c, _)
                        if o.action == act::LIBRARY =>
                    {
                        Some(vec![c])
                    }
                    _ => None,
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        cards.iter().map(|&c| (self.objs[c.i()].def, Some(c))).collect()
    }

    /// The names and abilities lists (a `NameCard` as a permanent enters, the
    /// fourth slot's ability choice) by their options' ids: `LIBRARY` + j at
    /// absolute position `first` + j (layout v7, ENGINE.md 125).
    fn decision_list_by_ids(&self, d: &crate::decision::Decision) -> Option<Vec<Option<(DefId, Option<CardIdx>)>>> {
        use crate::decision::DecisionKind as K;
        let names = d.kind == K::NameCard && (matches!(self.agenda.last(), Some(Task::AsEnters { .. })) || self.fish_naming());
        let abilities = d.kind == K::ChooseMode && matches!(self.agenda.last(), Some(Task::ChooseAbility { .. }));
        if !(names || abilities) {
            return None;
        }
        let first = d.range_first(act::LIBRARY, act::LIBRARY_N) as usize;
        let mut v: Vec<Option<(DefId, Option<CardIdx>)>> = Vec::new();
        for o in d.options.iter().filter(|o| (act::LIBRARY..act::LIBRARY + act::LIBRARY_N).contains(&o.action)) {
            let def = match o.choice {
                crate::decision::Choice::Def(x) if names => x,
                crate::decision::Choice::Ability(c, slot) if abilities => self.activated_home(c, slot).0,
                _ => continue,
            };
            let k = first + (o.action - act::LIBRARY) as usize;
            v.resize(v.len().max(k + 1), None);
            v[k] = Some((def, None));
        }
        Some(v)
    }

    fn encode_context(&self, me: PlayerId, knower: PlayerId, ids: &[u16], x: &mut [f32]) {
        let Some(d) = &self.pending else { return };
        assert!((d.kind as usize) < ctx::KINDS, "decision kind {:?} beyond the context block", d.kind);
        // Another player's mana activations with priority are that player
        // holding priority for the knower (ENGINE.md 160): its kind and asking
        // task are `Priority`'s (no card behind either).
        let hidden_mode = self.activating_mana_hidden_from(knower);
        let kind = if hidden_mode { crate::decision::DecisionKind::Priority } else { d.kind };
        x[ctx::KIND + kind as usize] = 1.0;
        // (Who makes it, CR 722.4: a controlled player's decision is its
        // controller's, framed in the controlled seat, ENGINE.md 100.5.)
        let mine = self.decider_of(d.player) == knower;
        x[ctx::DECIDER_IS_VIEWER] = mine as u8 as f32;
        x[ctx::PENDING] = 1.0;
        x[ctx::FRAME] = (me != knower) as u8 as f32;
        // The draw instruction in progress under the pending question (public: ENGINE.md 270.4).
        if let Some((left, step)) = self.draw_instruction_rest() {
            x[ctx::DRAWS_LEFT] = squash(left as f32 / 4.0);
            x[ctx::DRAW_STEP_FOLLOWS] = step as u8 as f32;
        }
        if mine && d.player == me {
            x[ctx::OPTIONS] = d.options.len() as f32 / 32.0;
            match d.stage {
                Stage::One => {}
                Stage::Paged { window } => {
                    x[ctx::PAGED] = 1.0;
                    x[ctx::PAGE] = squash(window as f32 / 4.0);
                }
                Stage::Digit { left, prefix } => {
                    x[ctx::DIGIT] = left as f32 / 8.0;
                    x[ctx::PREFIX] = squash(prefix as f32 / 32.0);
                }
            }
        }
        let Some(task) = self.agenda.last() else { return };
        let t = if hidden_mode { task_code(&Task::PriorityAsk { page: crate::decision::Page::FIRST }) } else { task_code(task) };
        assert!(t < ctx::TASKS);
        x[ctx::TASK + t] = 1.0;
        // The card behind the decision: the resolving or paid-for ability,
        // the spell being cast, the land entering, the attacker.
        let mut card: Option<(DefId, Option<AbilitySlot>, Option<u8>)> = None;
        let stack_item = |id: u32| -> Option<(DefId, Option<AbilitySlot>, Option<u8>)> {
            let i = self.item_index(id)?;
            Some(match self.stack[i].kind {
                StackKind::Spell { card } => (self.objs[card.i()].def, Some(AbilitySlot::Spell), None),
                StackKind::Ability { ability, .. } => (ability.def, Some(ability.slot), ability.mode),
            })
        };
        let frame_card = |t: &Task| -> Option<(DefId, Option<AbilitySlot>, Option<u8>)> {
            match t {
                Task::Run(f) => Some((f.ability.def, Some(f.ability.slot), f.ability.mode)),
                Task::ChooseTargets { id, .. }
                | Task::CastOption { id }
                | Task::ChooseModes { id }
                | Task::PayCosts { id, .. }
                | Task::ConvokePay { id, .. }
                | Task::CastPay { id }
                | Task::ActPay { id }
                | Task::CopyTargets { id, .. }
                | Task::ChooseTimes { id, .. }
                | Task::Splice { id }
                // Delve's picks: the spell being cast (ENGINE.md 65).
                | Task::Delve { id }
                // Its mana abilities before its cost is paid (ENGINE.md 231).
                | Task::CastMana { id, .. } => stack_item(*id),
                _ => None,
            }
        };
        match task {
            Task::Run(f) => {
                card = frame_card(task);
                let prog = &self.db.ability(f.ability).program;
                if let Some(op) = prog.get(f.pc as usize) {
                    let o = op_code(op);
                    assert!(o < ctx::OPS);
                    x[ctx::OP + o] = 1.0;
                }
                x[ctx::PC] = squash(f.pc as f32 / 32.0);
                x[ctx::OP_I] = f.i as f32 / 8.0;
                x[ctx::PILE] = squash(f.pile.len() as f32 / 8.0);
            }
            Task::PayMana(pm) => {
                // The cost being paid: the nearest task below that names it.
                card = self.agenda.iter().rev().skip(1).find_map(&frame_card);
                cost_floats(x, &pm.cost);
            }
            // Delve's picks (CR 702.66a): the spell, and its mana cost left
            // after the cards chosen so far, in PayMana's cost floats (each
            // pick lowers the generic part by one; ENGINE.md 65).
            // (A cast's mana abilities before its cost is paid, CR 601.2g: the
            // spell and its total cost, ENGINE.md 231.)
            Task::Delve { id } | Task::CastMana { id, .. } => {
                card = frame_card(task);
                if let Some(i) = self.item_index(*id) {
                    let item = &self.stack[i];
                    // (An alternative cost the card has: always while casting;
                    // not in a state the public-state gate perturbed by hand.)
                    // (Or one another permanent granted it, noted on the
                    // spell: ENGINE.md 99.15.)
                    if let StackKind::Spell { card: c } = item.kind {
                        if item.alt == 0 || self.item_alt(c, item).is_some() {
                            cost_floats(x, &self.total_mana(c, item).less_generic(item.delved as u64));
                        }
                    }
                }
            }
            Task::AsEnters { card: c, .. } | Task::ChooseCreatureType { card: c, .. } => card = Some((self.objs[c.i()].def, None, None)),
            // The spell whose mana's colours are chosen (ENGINE.md 100.5.1).
            Task::ColorsSpent { spell, .. } => card = Some((self.objs[spell.idx.i()].def, Some(AbilitySlot::Spell), None)),
            Task::AssignDamage { att, left, .. } => {
                card = Some((self.objs[att.i()].def, None, None));
                x[ctx::DAMAGE_LEFT] = squash(*left as f32 / 16.0);
            }
            Task::ChooseTargets { req, .. } => {
                card = frame_card(task);
                x[ctx::REQ] = *req as f32 / 4.0;
            }
            Task::ChooseModes { id } => {
                card = frame_card(task);
                if let Some(i) = self.item_index(*id) {
                    x[ctx::MODES_CHOSEN] = self.stack[i].modes.len() as f32 / 4.0;
                }
            }
            Task::PayCosts { picked, .. } => {
                card = frame_card(task);
                x[ctx::PICKED] = picked.len() as f32 / 4.0;
            }
            // Convoke's taps for a spell whose mana can't be spent (ENGINE.md
            // 220.1): the spell, the creatures picked so far (each a pick, its
            // permanent's pick floats) and the cost they pay (its total cost
            // less delve's cards), as a delve's.
            Task::ConvokePay { id, picked } => {
                card = frame_card(task);
                x[ctx::PICKED] = picked.len() as f32 / 4.0;
                if let Some(i) = self.item_index(*id) {
                    let item = &self.stack[i];
                    if let StackKind::Spell { card: c } = item.kind {
                        if item.alt == 0 || self.item_alt(c, item).is_some() {
                            cost_floats(x, &self.total_mana(c, item).less_generic(item.delved as u64));
                        }
                    }
                }
            }
            Task::DeclareAttackers { next } => x[ctx::NEXT_ATTACKER] = *next as f32 / 32.0,
            Task::AttackTarget { card: c } => card = Some((self.objs[c.i()].def, None, None)),
            // The permanent whose abilities past its slots are offered (EoE
            // W3).
            Task::ChooseAbility { card: c, .. } => card = Some((self.objs[c.i()].def, None, None)),
            // The card entering as a copy (by what it is), the copy whose
            // targets may change (its target position).
            Task::EnterAsCopy { card: c, .. } => card = Some((self.own_def(*c), None, None)),
            Task::CopyTargets { k, .. } => {
                card = frame_card(task);
                x[ctx::REQ] = *k as f32 / 4.0;
            }
            Task::ChooseFace { card: c, mask, .. } => {
                card = Some((self.objs[c.i()].def, None, None));
                for (k, bit) in [FACE_CAST, FACE_PLAY, OTHER_CAST, OTHER_PLAY].into_iter().enumerate() {
                    x[ctx::FACES + k] = (mask & bit != 0) as u8 as f32;
                }
            }
            Task::DeclareBlockers { i } => x[ctx::BLOCKER_INDEX] = *i as f32 / 16.0,
            Task::MulliganBottom { left, .. } => x[ctx::BOTTOMS_LEFT] = *left as f32 / 7.0,
            Task::ManaNow { src, .. } => card = Some((self.objs[src.card.i()].def, Some(src.slot), None)),
            _ => card = frame_card(task),
        }
        if let Some((def, slot, mode)) = card {
            code(&mut x[ctx::CARD..ctx::CARD + CODE], self.db, ids, def);
            x[ctx::HAS_CARD] = 1.0;
            if let Some(s) = slot {
                let (k, i) = match s {
                    AbilitySlot::Spell => (0, 0),
                    AbilitySlot::Trigger(i) => (1, i),
                    AbilitySlot::Activated(i) => (2, i),
                    AbilitySlot::Hand(i) => (3, i),
                    AbilitySlot::Graveyard(i) => (4, i),
                };
                x[ctx::SLOT_KIND + k] = 1.0;
                x[ctx::SLOT_INDEX] = i as f32 / 4.0;
            }
            if let Some(m) = mode {
                x[ctx::MODE] = (m as f32 + 1.0) / 8.0;
            }
        }
    }
}

/// The match block and the match bags of `a` for `viewer` (ENGINE.md 36.7);
/// the rest of `out` is the game's (`Game::encode_features`) or
/// sideboarding's.
pub fn encode_match(a: &super::MtgAz, viewer: PlayerId, out: &mut [f32]) {
    let m = &a.m;
    // (Framed as the game's encoding: `Game::encoding_seat`, ENGINE.md
    // 100.5; the knowledge is the viewer's.)
    let knower = viewer;
    let me = if m.sb.is_some() { viewer } else { a.g.encoding_seat(viewer) };
    let op_ = opp(me);
    let db = a.g.db();
    let ids = identity::identities(db);
    let lay = Lay::of(out.len());
    let x = &mut out[lay.o_match..lay.o_match + MATCH];
    x[mtch::BO3] = (m.format == super::Format::Bo3) as u8 as f32;
    x[mtch::GAME] = m.game_no as f32 / 3.0;
    x[mtch::MY_WINS] = m.wins[me as usize] as f32 / 2.0;
    x[mtch::OPP_WINS] = m.wins[op_ as usize] as f32 / 2.0;
    x[mtch::DRAWS] = m.draws as f32 / 3.0;
    for i in 0..3 {
        let r = m.results[i];
        if r == 0 {
            continue;
        }
        let k = match r {
            3 => 2,
            w if w - 1 == me => 0,
            _ => 1,
        };
        x[mtch::RESULTS + 3 * i + k] = 1.0;
        // A constructed best-of-three's game 1 (ENGINE.md 130): who chose and who took the first turn
        // are not encoded - with both 75s public, game 1 the mains and each game its own label they
        // carry no information, and a match started at game 2 has none: a real game 2 encodes as a
        // synthetic one. Its result is (the score).
        if m.constructed_bo3 && i == 0 {
            continue;
        }
        x[mtch::STARTED + i] = (m.starters[i] == me) as u8 as f32;
        x[mtch::CHOSE + i] = (m.choosers[i] == me) as u8 as f32;
    }
    // Dealt decks (ENGINE.md 154): which player's 60s this match deals - public, the same in every world; per
    // player in `globals_v6` (frame seat first), in every row of the match (sideboarding's too: the other
    // player's beliefs about the next 60 depend on it).
    // (ENGINE.md 168.1: both seats may be dealt)
    for d in 0..2u8 {
        if m.is_dealt(d) {
            let side = (d != me) as usize;
            out[lay.o_globals_v6 + g6::PLAYER * side + g6::DEALT] = 1.0;
        }
    }
    let x = &mut out[lay.o_match..lay.o_match + MATCH];
    let size = |c: &[u8]| c.iter().map(|&n| n as f32).sum::<f32>() / 40.0;
    x[mtch::MY_DECK] = size(&m.decks[me as usize]);
    x[mtch::OPP_DECK] = size(&m.decks[op_ as usize]);
    if let Some(sb) = &m.sb {
        x[mtch::SIDEBOARDING] = 1.0;
        x[mtch::SB_FIRST] = (sb.order[0] == me) as u8 as f32;
        x[mtch::SB_DONE] = sb.done[me as usize].is_some() as u8 as f32;
        if sb.decider() == me {
            x[mtch::MY_DECK] = size(&sb.counts);
            x[mtch::LAST_ENTRY] = sb.last.map_or(0.0, |l| (l as f32 + 1.0) / 64.0);
            x[mtch::COUNT_ENTRY] = sb.asking.map_or(0.0, |k| (k as f32 + 1.0) / 64.0);
        } else if let Some(d) = &sb.done[me as usize] {
            x[mtch::MY_DECK] = size(d);
        }
    }
    // The opponent's pool as the viewer knows it (best-of-one, open
    // decklists: all of it; best-of-three: but the first picks not revealed
    // in an earlier game, ENGINE.md 36.11) and what they revealed before.
    // (Framed in the other seat, the frame's opponent is the knower, who
    // knows its own pool and deck; the controlled player's unknown cards
    // are the candidates of what the knower knows of their pool, in the
    // frame's library bag.)
    let flipped = me != knower;
    let pool = &m.pools[op_ as usize];
    // (A constructed best-of-three's game 1 plays the registered mains with open decklists - the game
    // writes `OPP_HIDDEN` itself -, its later games hide the decks within the public 75s: ENGINE.md 120.)
    let hidden = m.format == super::Format::Bo3 && (!m.constructed_bo3 || a.g.spec().hidden_decks);
    // (Hidden decklists, ENGINE.md 102: nothing of the knower's opponent's
    // pool is known; framed in their seat, the frame's opponent is the
    // knower, whose own pool it is.)
    let unknown_pool = a.g.spec().hidden_decklists && !flipped;
    for &(def, n) in &pool.list[..pool.n_cards] {
        if unknown_pool {
            break;
        }
        if !hidden || flipped || super::sample::known_before(m, op_, ids, def) {
            out[O_BAGS + bag::OPP_POOL * D + ids[def as usize] as usize] += 0.25 * n as f32;
        }
    }
    if hidden && m.sb.is_none() {
        if flipped {
            candidates(a, knower, me, bag::MY_LIBRARY, ids, out);
        } else {
            candidates(a, me, op_, bag::OPP_HIDDEN, ids, out);
        }
    }
    for (w, &bits) in m.earlier[op_ as usize].iter().enumerate() {
        let mut b = bits;
        while b != 0 {
            let i = w * 64 + b.trailing_zeros() as usize;
            out[O_BAGS + bag::OPP_REVEALED * D + i] += 0.25;
            b &= b - 1;
        }
    }
}

/// `bag::OPP_HIDDEN` with hidden decks (ENGINE.md 36.11): the cards of the
/// opponent's pool the viewer knows of (`OPP_POOL`), less those of their
/// cards it knows are in the game (exactly, or by its clouds) and a revealed
/// companion; basic lands are left out. What the viewer knows only: the same
/// in every world of its. (`me` the viewer, `op_` the owner, into bag `b`:
/// the controlled player's are in the frame's library bag, ENGINE.md 100.5.)
fn candidates(a: &super::MtgAz, me: PlayerId, op_: PlayerId, b: usize, ids: &[u16], out: &mut [f32]) {
    let g = &a.g;
    let m = &a.m;
    let pool = &m.pools[op_ as usize];
    let mut left: Vec<(DefId, i32)> = pool.list[..pool.n_cards]
        .iter()
        .filter(|e| super::sample::known_before(m, op_, ids, e.0))
        .map(|e| (e.0, e.1 as i32))
        .collect();
    let mut drop = |d: DefId| {
        if let Ok(i) = left.binary_search_by_key(&d, |e| e.0) {
            left[i].1 -= 1;
        }
    };
    for i in 0..g.objs.len() {
        let c = crate::ids::CardIdx::new(i as u32);
        let o = &g.objs[i];
        if o.owner == op_ && o.zone != Zone::Nowhere && !g.is_token(c) && !g.is_copy_obj(c) && g.knows(me, c) {
            drop(super::sample::card_of(g, c));
        }
    }
    for k in g.clouds.iter().filter(|k| k.viewer == me && k.owner == op_) {
        for &d in &k.defs {
            drop(g.db().def(d).card_def(d));
        }
    }
    if let Some(d) = g.players[op_ as usize].companion_def {
        if g.players[op_ as usize].companion.is_some_and(|c| g.objs[c.i()].zone == Zone::Nowhere) {
            drop(d);
        }
    }
    for (d, n) in left {
        if n > 0 {
            out[O_BAGS + b * D + ids[d as usize] as usize] += 0.25 * n as f32;
        }
    }
}

/// The encoding while sideboarding (ENGINE.md 36.7): the match block and
/// bags, the context (the decision kind, the decider, the entry a
/// `SideboardCount` is about) and, for the decider, the pool list in the
/// list block. The game blocks are empty (the last game is over). The
/// other player's deck being built is not shown (a simultaneous choice).
pub fn encode_sideboarding(a: &super::MtgAz, viewer: PlayerId, out: &mut [f32]) {
    let lay = Lay::of(out.len());
    encode_match(a, viewer, out);
    let sb = a.sideboarding().expect("sideboarding");
    let db = a.g.db();
    let ids = identity::identities(db);
    let d = &sb.decision;
    let mine = d.player == viewer;
    let x = &mut out[O_CONTEXT..O_CONTEXT + CONTEXT];
    // (The other player sees that sideboarding goes on, not which of its
    // decisions: a count says a basic land or a card with copies was
    // chosen, ENGINE.md 36.11.)
    let kind = if mine { d.kind } else { crate::decision::DecisionKind::Sideboard };
    x[ctx::KIND + kind as usize] = 1.0;
    x[ctx::DECIDER_IS_VIEWER] = mine as u8 as f32;
    x[ctx::PENDING] = 1.0;
    x[ctx::TASK + TASK_SIDEBOARD] = 1.0;
    if !mine {
        return;
    }
    x[ctx::OPTIONS] = d.options.len() as f32 / 32.0;
    let pool = &a.m.pools[viewer as usize];
    if let Some(k) = sb.asking {
        code(&mut x[ctx::CARD..ctx::CARD + CODE], db, ids, pool.list[k as usize].0);
        x[ctx::HAS_CARD] = 1.0;
    }
    let legal = |id: u16| d.options.binary_search_by_key(&id, |o| o.action).is_ok();
    // (A pool list's entries are `LIBRARY` ids: at most the list's 64 head
    // slots, a loud failure past them.)
    assert!(pool.list.len() <= LIST, "a sideboarding pool list of {} entries", pool.list.len());
    let (lo, lw) = (lay.off[super::tail_encode::seg::LIST as usize], lay.w[super::tail_encode::seg::LIST as usize]);
    for (k, &(def, n)) in pool.list.iter().enumerate() {
        let o = lo + k * lw;
        code(&mut out[o..o + CODE], db, ids, def);
        let s = &mut out[o + CODE..o + lw];
        let basic = k >= pool.n_cards;
        s[list::PRESENT] = 1.0;
        s[list::OPTION] = (d.kind == crate::decision::DecisionKind::Sideboard && legal(act::LIBRARY + k as u16)) as u8 as f32;
        s[list::COPIES] = if basic { 0.0 } else { n as f32 / 4.0 };
        s[list::IN_DECK] = sb.counts[k] as f32 / 4.0;
        s[list::AT_START] = sb.start[k] as f32 / 4.0;
        s[list::FIRST_PICK] = pool.first_picks.binary_search(&def).is_ok() as u8 as f32;
        s[list::BASIC] = basic as u8 as f32;
        s[list::DECIDED] = sb.last.is_some_and(|l| k <= l as usize) as u8 as f32;
    }
}

/// The encoding during the sealed deck choice before the game (ENGINE.md 107.2): the match block and
/// bags (both decks' sizes: 40; under hidden decklists nothing of the other pool) and the context - the
/// decision kind (`ChooseDeck`), whether the viewer decides, its number of candidates when it does. The
/// game blocks are empty (the game has not begun), and nothing tells which deck a seat chose or holds:
/// the candidates are not shown (the choice is a value choice, valued by the decks' games, never
/// recorded: zero-core docs/search.md 3.17).
pub fn encode_deck_choice(a: &super::MtgAz, viewer: PlayerId, out: &mut [f32]) {
    let _ = Lay::of(out.len());
    encode_match(a, viewer, out);
    let c = a.deck_choice().expect("a deck choice");
    let d = &c.decision;
    let mine = d.player == viewer;
    let x = &mut out[O_CONTEXT..O_CONTEXT + CONTEXT];
    x[ctx::KIND + crate::decision::DecisionKind::ChooseDeck as usize] = 1.0;
    x[ctx::DECIDER_IS_VIEWER] = mine as u8 as f32;
    x[ctx::PENDING] = 1.0;
    if mine {
        x[ctx::OPTIONS] = d.options.len() as f32 / 32.0;
    }
}

/// The deck reader's declared inputs (ENGINE.md 102.4; zero-core `feat/deck-reader`, its docs/az.md
/// 36: a game package's `readers` entry `{target: 'deck', inputs: [[offset, count], ...]}`, flat
/// features of the bags and global blocks only, in feature order, each once): what the viewer has
/// seen of its opponent's cards, by identity, and the public counts. (name, offset, count) in
/// layout `lay` (v7: the `mtg` game's, ENGINE.md 125; v6: `mtg_eoe`'s). Framed as the encoding
/// (ENGINE.md 100.5): "the opponent" is the frame's.
pub fn deck_reader_inputs(lay: &Lay) -> Vec<(&'static str, usize, usize)> {
    let b = |i: usize| O_BAGS + i * D;
    vec![
        ("globals: the game (turn, step, who is active and has priority, the stack's size, ...)", O_GLOBALS, 24),
        ("globals: the opponent (life, hand, library, graveyard and exile sizes, lands played, mana, mulligans, the board's summary, ...)", O_GLOBALS + 64, 40),
        ("bag OPP_BATTLEFIELD: their permanents", b(bag::OPP_BATTLEFIELD), D),
        ("bag OPP_GRAVEYARD", b(bag::OPP_GRAVEYARD), D),
        ("bag OPP_EXILE: their exiled cards (face down where the viewer knows them)", b(bag::OPP_EXILE), D),
        ("bag OPP_HAND_KNOWN: their hand cards the viewer knows", b(bag::OPP_HAND_KNOWN), D),
        ("bag OPP_HAND_CLOUD: cards the viewer saw and knows are in their hand (or their library, under hidden decklists)", b(bag::OPP_HAND_CLOUD), D),
        ("bag OPP_LIBRARY_KNOWN: their library cards the viewer knows, or knows are in some cards of it", b(bag::OPP_LIBRARY_KNOWN), D),
        ("bag OPP_REVEALED: their reveals in earlier games of a match", b(bag::OPP_REVEALED), D),
        ("bag OPP_PHASED: their phased-out permanents", b(bag::OPP_PHASED), D),
        ("match: the opponent's deck size", lay.o_match + mtch::OPP_DECK, 1),
        ("globals v5: the opponent (cards drawn, spells cast this turn and this game, ...)", lay.o_globals_v5 + g5::PLAYER, g5::PLAYER),
    ]
}

/// `deck_reader_inputs` as JSON (checked in as `mtgz/az/deck_reader_v6.json`, layout v6's,
/// `mtg_eoe`'s, and `deck_reader_v7.json`, layout v7's, `mtg`'s; a test keeps them equal):
/// `{"target": "deck", "layout": 6 | 7, "inputs": [[offset, count], ...], "names": [...]}`.
pub fn deck_reader_json(lay: &Lay) -> String {
    let ins = deck_reader_inputs(lay);
    let v = serde_json::json!({
        "target": "deck",
        "layout": if lay.v7 { 7 } else { 6 },
        "features": lay.features,
        "inputs": ins.iter().map(|&(_, o, n)| [o, n]).collect::<Vec<_>>(),
        "names": ins.iter().map(|&(name, _, _)| name).collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

/// The object layout of this encoding for zero-core's token network (arch `tokens`, zero-core
/// `python/zero/net.py` `TokenNet`; ENGINE.md 22, 60): JSON with the identity capacity as the
/// vocabulary, the object segments (slot offsets and widths, the present flag, the identity as
/// one-hot digits of 16, 8 and 8, the action ids each slot scores), the bags (23 multisets of
/// 1024 identities) and the global blocks (every other feature: the 128 globals, the match block,
/// v5's globals, v6's globals; the global token's input).
/// Checked in as `mtgz/az/layout_v6.json` (a test keeps the two equal; v5's and v4's files stay,
/// for the widen of v5 and v4 networks, ENGINE.md 60.2, 100.5). `cards` (the name behind each
/// identity of `db`, for analysis; null where none) is not read by the network.
pub fn layout_json(db: &'static CardDb) -> String {
    layout_json_lay(db, false)
}

/// Layout v8 (ENGINE.md 236, the game `mtg`): layout v7's JSON with `tail_v8`'s six tail-only
/// gated segments appended (`pay_options` with a pointer column), version 8. Checked in as
/// `mtgz/az/layout_v8.json`.
pub fn layout_json_v8(db: &'static CardDb) -> String {
    layout_json_lay(db, true)
}

fn layout_json_lay(db: &'static CardDb, v8: bool) -> String {
    use super::tail_encode::{self as te, seg as sg};
    use serde_json::json;
    let id = json!({"at": 0, "radix": [16, 8, 8]});
    // (The EoE table's game, `mtg_eoe`, keeps layout v6: ENGINE.md 124.2.)
    let eoe = identity::space_of(db) == identity::Space::Eoe;
    let lay = if eoe { &LAY6 } else { &LAY7 };
    let seg = |k: u16, name: &str, present: usize, actions: serde_json::Value| {
        let i = k as usize;
        let mut v = json!({"name": name, "offset": lay.off[i], "count": te::SEG_HEAD[i], "width": lay.w[i], "present": present,
               "id": id.clone(), "actions": actions});
        // Layout v7 (ENGINE.md 125): the capped segments' objects past their head slots are tail
        // tokens (zero-core docs/search.md 1.4).
        if lay.v7 {
            v["tail"] = json!(true);
        }
        v
    };
    let a = |base: u16, stride: u16| json!([base, stride]);
    let ids = identity::identities(db);
    let mut cards: Vec<Option<String>> = vec![None; D];
    for (def, &i) in ids.iter().enumerate() {
        // An emblem shares the identity of the card that makes it, a face
        // its card's.
        if i != identity::UNKNOWN && !db.def(def as DefId).emblem && !db.is_face(def as DefId) {
            cards[i as usize] = Some(db.def(def as DefId).name.clone());
        }
    }
    let mut segments = vec![
        json!({"name": "context", "offset": O_CONTEXT, "count": 1, "width": CONTEXT, "present": null,
         "id": {"at": ctx::CARD, "radix": [16, 8, 8]}}),
        json!({"name": "tops", "offset": O_TOPS, "count": 2 * TOPS, "width": TOP_W, "present": 1,
         "id": {"at": 2, "radix": [16, 8, 8]}}),
        seg(sg::MY_PERM, "my_permanents", CODE + perm::PRESENT,
            json!([a(act::MY_PERM, 1), a(act::ACTIVATE, 4), a(act::ACTIVATE + 1, 4), a(act::ACTIVATE + 2, 4),
                   a(act::ACTIVATE + 3, 4)])),
        seg(sg::OPP_PERM, "opponent_permanents", CODE + perm::PRESENT, json!([a(act::OPP_PERM, 1)])),
        seg(sg::HAND, "hand", CODE, json!([a(act::HAND, 1), a(act::HAND_ABILITY, 1)])),
        seg(sg::STACK, "stack", CODE, json!([a(act::STACK, 1)])),
        seg(sg::TRIGGERS, "triggers", CODE, json!([a(act::TRIGGER, 1)])),
        seg(sg::LIST, "list", CODE, json!([a(act::LIBRARY, 1)])),
        seg(sg::GYA, "graveyard_abilities", CODE, json!([a(act::GY_ABILITY, 1)])),
        // Layout v4 (ENGINE.md 35): the companion special action is the
        // viewer's companion's.
        json!({"name": "my_companion", "offset": lay.off[sg::MY_COMP as usize], "count": 1, "width": COMP_W, "present": CODE + comp::PRESENT,
               "id": id.clone(), "actions": [a(act::COMPANION, 1)]}),
        json!({"name": "opponent_companion", "offset": lay.off[sg::OPP_COMP as usize], "count": 1, "width": COMP_W, "present": CODE + comp::PRESENT,
               "id": id.clone(), "actions": []}),
    ];
    if lay.v7 {
        // Layout v7's tail-only segments (ENGINE.md 125): no head slot, gated (a widen adds them at
        // gate 0), their objects' card code first; `exile_offered`'s options point at their tokens
        // (a pointer column, no static action).
        let tail_only = |k: u16, name: &str, present: usize| {
            json!({"name": name, "offset": null, "count": 0, "width": te::SEG_W[k as usize], "present": present,
                   "id": id.clone(), "actions": [], "tail": true, "gate": true})
        };
        segments.push(tail_only(sg::OPP_TRIGGERS, "opponent_triggers", CODE + trig::PRESENT));
        segments.push(tail_only(sg::DELAYED, "delayed", CODE + te::dl::PRESENT));
        segments.push(tail_only(sg::LINKS, "links", CODE + te::lk::PRESENT));
        let mut xo = tail_only(sg::EXILE_OFFERED, "exile_offered", CODE + te::xo::PRESENT);
        xo["columns"] = json!(1);
        segments.push(xo);
        segments.push(tail_only(sg::LIBRARY_KNOWN, "library_known", CODE + te::lb::PRESENT));
        segments.push(tail_only(sg::STACK_RELATIONS, "stack_relations", CODE + te::sr::PRESENT));
        segments.push(tail_only(sg::GRAVEYARD_ORDER, "graveyard_order", CODE + te::go::PRESENT));
        segments.push(tail_only(sg::FACE_DOWN, "face_down", CODE + te::fd::PRESENT));
        segments.push(tail_only(sg::MY_REVEALED, "my_revealed", CODE + te::mr::PRESENT));
        // ENGINE.md 142.7: continuous effects, counters, numbers past float16's exact range.
        segments.push(tail_only(sg::EFFECTS, "effects", CODE + te::ef::PRESENT));
        segments.push(tail_only(sg::COUNTERS, "counters", CODE + te::ct::PRESENT));
        segments.push(tail_only(sg::NUMBERS, "numbers", CODE + te::nb::PRESENT));
        // ENGINE.md 142.8: the other player's earlier reveals, by game (`my_revealed`'s token).
        segments.push(tail_only(sg::OPP_REVEALED, "opp_revealed", CODE + te::mr::PRESENT));
        // ENGINE.md 142.12: the cards found by a library search the other player tells apart.
        segments.push(tail_only(sg::FOUND, "found", CODE + te::fs::PRESENT));
        if v8 {
            // Layout v8 (ENGINE.md 236): a payment's state, its decisions' option meanings (pointed at),
            // a gone object's last known information, a gone spell's item and relations, the find groups.
            use super::tail_v8 as t8;
            let seg8 = |k: u16, name: &str, present: usize| {
                json!({"name": name, "offset": null, "count": 0, "width": te::seg_w(k), "present": present,
                       "id": id.clone(), "actions": [], "tail": true, "gate": true})
            };
            segments.push(seg8(sg::PAYMENT, "payment", CODE + t8::pm::PRESENT));
            let mut po = seg8(sg::PAY_OPTIONS, "pay_options", CODE + t8::po::PRESENT);
            po["columns"] = json!(1);
            segments.push(po);
            segments.push(seg8(sg::LKI, "lki", CODE + t8::lk8::PRESENT));
            segments.push(seg8(sg::LKI_SPELLS, "lki_spells", CODE));
            segments.push(seg8(sg::LKI_RELATIONS, "lki_relations", CODE + te::sr::PRESENT));
            segments.push(seg8(sg::FIND_GROUPS, "find_groups", CODE + t8::fg::PRESENT));
        }
    }
    let mut v = json!({
        "version": if eoe { 6 } else if v8 { 8 } else { 7 },
        "features": lay.features,
        "vocab": D,
        "segments": segments,
        "bags": [{"name": "bags", "offset": O_BAGS, "count": BAGS, "width": D}],
        // Layout v5 (ENGINE.md 60): the global blocks, so a widen maps a v5
        // network's globals by name (zero-core `net.tokens_layout`): v4's
        // globals and its match block, then v5's; layout v6 (ENGINE.md
        // 100.5) adds its block after them.
        "globals": [{"name": "globals", "offset": O_GLOBALS, "count": GLOBALS},
                    {"name": "match", "offset": lay.o_match, "count": MATCH},
                    {"name": "globals_v5", "offset": lay.o_globals_v5, "count": GLOBALS_V5},
                    {"name": "globals_v6", "offset": lay.o_globals_v6, "count": GLOBALS_V6}],
        "cards": cards,
    });
    if lay.v7 {
        // Layout v7 (ENGINE.md 124.2): its block of globals after v6's.
        v["globals"].as_array_mut().unwrap().push(json!({"name": "globals_v7", "offset": O_GLOBALS_V7, "count": GLOBALS_V7}));
        // ENGINE.md 125: the rows' pointer overrides and the resource limit; final (`draft: false`,
        // ENGINE.md 125.12: it freezes at its first run).
        v["option_pointers"] = json!(true);
        v["max_row_tokens"] = json!(te::MAX_ROW_TOKENS);
        v["draft"] = json!(false);
        // The layout's semantic revision (ENGINE.md 142.7, the Fable review's I7): bumped whenever the
        // meaning of a float or a token's field changes without the shape changing (a float starting
        // to be written inside the layout), so that such a change is in the file a checkpoint is made
        // with. Revision 1: 142.7's `effects`, `counters` and `numbers` (the shape changed too).
        v["revision"] = json!(if v8 { LAYOUT_V8_REVISION } else { LAYOUT_V7_REVISION });
    }
    // The EoE table's identity space (ENGINE.md 105): the same layout under the name `eoe`, so
    // zero-core's guard tells an EoE network from a cube one (the cube's layout has no name).
    if eoe {
        v["name"] = json!("eoe");
    }
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}
/// What every permanent's slot reads of the game, once per encoding
/// (`Game::perm_cx`).
struct PermCx {
    targeted: Vec<CardIdx>,
    asked_blocker: Option<CardIdx>,
    dmg_att: Option<CardIdx>,
    dmg_blk: Option<CardIdx>,
    asked_attacker: Option<CardIdx>,
    grants: bool,
    control_fx: bool,
}

/// One entry of the list block: a definition, its card where the list holds
/// cards, and the copies of its definition in the list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListEntry {
    pub def: DefId,
    pub card: Option<CardIdx>,
    pub copies: usize,
}

/// The list block of the knower's decision (`Game::list_block`): its entries
/// by position, the page's first position, a graveyard list or not.
#[derive(Default)]
pub(crate) struct ListBlock {
    pub graveyard: bool,
    pub first: usize,
    pub entries: Vec<Option<ListEntry>>,
}

impl Game {
    /// The list block's entries of `viewer`'s row (layout v7: absolute
    /// positions; ENGINE.md 125): what the pointer overrides check a static
    /// list slot against.
    pub(crate) fn list_entries_v7(&self, cx: &Cx) -> Vec<Option<ListEntry>> {
        self.list_block(cx, true).entries
    }
}

/// Every keyword's float in a permanent's status: v4's 15 (`KWS`, at
/// `perm::KEYWORDS`) and layout v7's 7 (`KWS_V7`, at `perm::KW_V7`; ENGINE.md
/// 125). Exhaustive: a new keyword is a compile error here until it has a
/// float (a new layout).
pub fn kw_float(kw: Kw) -> usize {
    match kw {
        Kw::Flying => perm::KEYWORDS,
        Kw::Reach => perm::KEYWORDS + 1,
        Kw::FirstStrike => perm::KEYWORDS + 2,
        Kw::DoubleStrike => perm::KEYWORDS + 3,
        Kw::Deathtouch => perm::KEYWORDS + 4,
        Kw::Trample => perm::KEYWORDS + 5,
        Kw::Lifelink => perm::KEYWORDS + 6,
        Kw::Vigilance => perm::KEYWORDS + 7,
        Kw::Haste => perm::KEYWORDS + 8,
        Kw::Defender => perm::KEYWORDS + 9,
        Kw::Menace => perm::KEYWORDS + 10,
        Kw::Flash => perm::KEYWORDS + 11,
        Kw::Hexproof => perm::KEYWORDS + 12,
        Kw::Shroud => perm::KEYWORDS + 13,
        Kw::Indestructible => perm::KEYWORDS + 14,
        Kw::Infect => perm::KW_V7,
        Kw::Shadow => perm::KW_V7 + 1,
        Kw::Plainswalk => perm::KW_V7 + 2,
        Kw::Islandwalk => perm::KW_V7 + 3,
        Kw::Swampwalk => perm::KW_V7 + 4,
        Kw::Mountainwalk => perm::KW_V7 + 5,
        Kw::Forestwalk => perm::KW_V7 + 6,
    }
}

/// Layout v7's keywords outside `KWS` (ENGINE.md 125), in `perm::KW_V7`'s order.
pub const KWS_V7: [Kw; perm::KW_V7_N] = [Kw::Infect, Kw::Shadow, Kw::Plainswalk, Kw::Islandwalk, Kw::Swampwalk, Kw::Mountainwalk, Kw::Forestwalk];

/// Keywords in the permanent status, in this order.
pub const KWS: [Kw; 15] = [
    Kw::Flying,
    Kw::Reach,
    Kw::FirstStrike,
    Kw::DoubleStrike,
    Kw::Deathtouch,
    Kw::Trample,
    Kw::Lifelink,
    Kw::Vigilance,
    Kw::Haste,
    Kw::Defender,
    Kw::Menace,
    Kw::Flash,
    Kw::Hexproof,
    Kw::Shroud,
    Kw::Indestructible,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Scenario;
    use crate::{Choice, DecisionKind, Step};

    /// The head of `v`'s layout v7 row (these tests read head floats; the tail is `tail_encode`'s).
    fn features(g: &Game, v: PlayerId) -> Vec<f32> {
        let mut x = vec![0.0; NUM_FEATURES];
        let mut t = TailBuf::new(&super::super::tail_encode::TAILS);
        g.encode_features_row(v, &mut x, &mut t);
        x
    }

    /// Layout v5's floats of the facts the public-state gate's random
    /// positions never have (its rare perturbations, ENGINE.md 60.3), set by
    /// hand on a spell on the stack and a pool and read back for both
    /// viewers: divided damage, a ninjutsu attack (a planeswalker or not),
    /// splices, noted permanents, the haste part of the pool's red mana.
    #[test]
    fn v5_rare_stack_and_pool_facts_are_encoded() {
        let mut g = Scenario::new(CardDb::cube())
            .spec(|s| s.auto_single = false)
            .library(0, &["Mountain"; 10])
            .library(1, &["Island"; 10])
            .battlefield(0, &["Mountain"])
            .hand(0, &["Lightning Bolt"])
            .at(Step::Main1, 0)
            .start();
        let bolt = g.card(0, "Lightning Bolt", Zone::Hand);
        g.choose(Choice::Cast(bolt));
        for _ in 0..20 {
            match g.kind() {
                Some(DecisionKind::Priority) => break,
                Some(DecisionKind::Target) => g.choose(Choice::Target(Target::Player(1))),
                _ => {
                    let c = g.pending_decision().unwrap().options[0].choice;
                    g.choose(c)
                }
            };
        }
        assert_eq!(g.stack.len(), 1);
        let top = O_STACK + CODE;
        let base = [features(&g, 0), features(&g, 1)];
        for x in &base {
            assert_eq!((x[top + stack::DIVISION], x[top + stack::ATTACK_AS], x[top + stack::SPLICED], x[top + stack::NOTED]), (0.0, 0.0, 0.0, 0.0));
        }
        let land = g.permanents_of(0).next().unwrap();
        let r = g.obj_ref(land);
        let item = &mut g.stack[0];
        item.division = vec![3, 1];
        item.attack_as = Some(Some(r));
        item.spliced.push(item.spliced.first().copied().unwrap_or(0));
        item.noted.push(r);
        g.players[0].pool.amt[3] = 2;
        g.players[0].pool.haste = 1;
        for v in 0..2u8 {
            let x = features(&g, v);
            assert_eq!((x[top + stack::DIVISION], x[top + stack::DIVISION + 1]), (0.375, 0.125), "P{v}: divided 3 / 1");
            assert_eq!((x[top + stack::ATTACK_AS], x[top + stack::ATTACK_WALKER]), (1.0, 1.0), "P{v}: attacking a planeswalker");
            assert_eq!((x[top + stack::SPLICED], x[top + stack::NOTED]), (0.25, 0.25), "P{v}");
            let side = v as usize;
            assert_eq!(x[O_GLOBALS_V5 + g5::PLAYER * side + g5::POOL_HASTE], 0.25, "P{v}: P0's haste mana");
            assert_eq!(x[O_GLOBALS_V5 + g5::PLAYER * (1 - side) + g5::POOL_HASTE], 0.0);
            // (every other float as before but the pool's red mana)
            let red = O_GLOBALS + 24 + 40 * side + 6 + 3;
            let diff: Vec<usize> = (0..NUM_FEATURES).filter(|&i| x[i] != base[v as usize][i]).collect();
            let want = [red, top + stack::DIVISION, top + stack::DIVISION + 1, top + stack::NOTED, top + stack::ATTACK_AS,
                        top + stack::ATTACK_WALKER, top + stack::SPLICED, O_GLOBALS_V5 + g5::PLAYER * side + g5::POOL_HASTE];
            let mut want = want.to_vec();
            // (Layout v6, ENGINE.md 100.5: the noted land, P0's slot 0, is the
            // stack item's first noted object, and noted by one item.)
            let land_st = if v == 0 { O_MY_PERM } else { O_OPP_PERM } + CODE;
            want.extend([top + stack::NOTED_PERM + side, top + stack::NOTED_SLOT, land_st + perm::NOTED]);
            assert_eq!((x[top + stack::NOTED_SLOT], x[land_st + perm::NOTED]), (1.0 / 32.0, 0.5), "P{v}");
            want.sort_unstable();
            assert_eq!(diff, want, "P{v}");
        }
        g.stack[0].attack_as = Some(None);
        for v in 0..2u8 {
            let x = features(&g, v);
            assert_eq!((x[top + stack::ATTACK_AS], x[top + stack::ATTACK_WALKER]), (1.0, 0.0), "P{v}: attacking the player");
        }
    }

    /// ENGINE.md 100.5.1, read back for both viewers by hand, every other
    /// float unchanged: the mana spent to cast a spell on the stack (CR
    /// 601.2h; Unravel), the lands that entered under P1's control this turn
    /// (Bioengineered Future), P0 created tokens this turn (Moonlit
    /// Meditation), and P0's pool's restricted mana (CR 106.6): two {R} only
    /// for land abilities, one {W} only for legendary spells that can't be
    /// countered (Delighted Halfling), one {C} only for artifact spells or
    /// abilities (Power Depot).
    #[test]
    fn cr_601_2h_cr_106_6_v6_turn_and_pool_facts_are_encoded() {
        use crate::db::{MANA_UNCOUNTERABLE, SPEND_ARTIFACT, SPEND_ARTIFACT_ABILITY, SPEND_LAND_ABILITY, SPEND_LEGENDARY};
        let mut g = Scenario::new(CardDb::cube())
            .spec(|s| s.auto_single = false)
            .library(0, &["Mountain"; 10])
            .library(1, &["Island"; 10])
            .battlefield(0, &["Mountain"])
            .hand(0, &["Lightning Bolt"])
            .at(Step::Main1, 0)
            .start();
        let bolt = g.card(0, "Lightning Bolt", Zone::Hand);
        g.choose(Choice::Cast(bolt));
        for _ in 0..20 {
            match g.kind() {
                Some(DecisionKind::Priority) => break,
                Some(DecisionKind::Target) => g.choose(Choice::Target(Target::Player(1))),
                _ => {
                    let c = g.pending_decision().unwrap().options[0].choice;
                    g.choose(c)
                }
            };
        }
        assert_eq!(g.stack.len(), 1);
        g.marks.retain(|m| !matches!(m.1, Mark::ManaSpent(_)));
        let base = [features(&g, 0), features(&g, 1)];
        let rs = g.obj_ref(bolt);
        g.marks.push((rs, Mark::ManaSpent(3)));
        g.lands_entered = (g.turn.number, [0, 2]);
        g.w6.tokens_turn[0] = g.turn.number as u16;
        let r = crate::mana::R;
        g.players[0].pool.amt[r] += 2;
        g.players[0].pool.amt[crate::mana::W] += 1;
        g.players[0].pool.amt[crate::mana::C] += 1;
        g.pool_restr.push((0, r as u8, SPEND_LAND_ABILITY, 2));
        g.pool_restr.push((0, crate::mana::W as u8, SPEND_LEGENDARY | MANA_UNCOUNTERABLE, 1));
        g.pool_restr.push((0, crate::mana::C as u8, SPEND_ARTIFACT | SPEND_ARTIFACT_ABILITY, 1));
        let top = O_STACK + CODE;
        for v in 0..2u8 {
            let x = features(&g, v);
            let (p0, p1) = if v == 0 { (0, 1) } else { (1, 0) };
            let o0 = O_GLOBALS_V6 + g6::PLAYER * p0;
            let o1 = O_GLOBALS_V6 + g6::PLAYER * p1;
            let kind = |t: usize, k: usize| o0 + g6::POOL_KINDS + 16 * t + k;
            let want_vals = [
                (top + stack::MANA_SPENT, squash(3.0 / 8.0)),
                (o1 + g6::LANDS_ENTERED, squash(2.0 / 4.0)),
                (o0 + g6::TOKENS_CREATED, 1.0),
                (kind(r, 6), squash(2.0 / 4.0)),
                (kind(crate::mana::W, 2 + 8), squash(1.0 / 4.0)),
                (kind(crate::mana::C, 4), squash(1.0 / 4.0)),
            ];
            for &(i, val) in &want_vals {
                assert_eq!(x[i], val, "P{v}: feature {i}");
            }
            // (The pool's amounts themselves, layout v4's globals, change too.)
            let mut want: Vec<usize> = want_vals.iter().map(|w| w.0).collect();
            want.extend((0..GLOBALS).filter(|&i| x[i] != base[v as usize][i]));
            want.sort_unstable();
            want.dedup();
            let diff: Vec<usize> = (0..NUM_FEATURES).filter(|&i| x[i] != base[v as usize][i]).collect();
            assert_eq!(diff, want, "P{v}");
            assert!(diff.iter().filter(|&&i| i < GLOBALS).count() >= 1, "P{v}: the pool's amounts");
        }
    }

    /// Layout v6's floats of the facts the public-state gate's random
    /// positions never have (its rare perturbations, ENGINE.md 100.5), set
    /// by hand on a spell on the stack and read back for both viewers: an
    /// exiled card it targets (Blade of the Swarm's kind of target), an
    /// exiled card it noted (Close Encounter's), the permanent that gave it
    /// its alternative cost (Tannuk's), a phased-out permanent, an opponent's
    /// knowledge of a hand card; every other float unchanged.
    #[test]
    fn v6_rare_facts_are_encoded() {
        let mut g = Scenario::new(CardDb::cube())
            .spec(|s| s.auto_single = false)
            .library(0, &["Mountain"; 10])
            .library(1, &["Island"; 10])
            .battlefield(0, &["Mountain"])
            .battlefield(1, &["Island"])
            .hand(0, &["Lightning Bolt", "Counterspell"])
            .graveyard(1, &["Brainstorm", "Ponder"])
            .at(Step::Main1, 0)
            .start();
        let bolt = g.card(0, "Lightning Bolt", Zone::Hand);
        g.choose(Choice::Cast(bolt));
        for _ in 0..20 {
            match g.kind() {
                Some(DecisionKind::Priority) => break,
                Some(DecisionKind::Target) => g.choose(Choice::Target(Target::Player(1))),
                _ => {
                    let c = g.pending_decision().unwrap().options[0].choice;
                    g.choose(c)
                }
            };
        }
        assert_eq!(g.stack.len(), 1);
        // Two of P1's cards exiled by hand (public, face up).
        let (bs, po) = (g.card(1, "Brainstorm", Zone::Graveyard), g.card(1, "Ponder", Zone::Graveyard));
        g.move_card(bs, Zone::Exile, crate::game::Pos::Top);
        g.move_card(po, Zone::Exile, crate::game::Pos::Top);
        let base = [features(&g, 0), features(&g, 1)];
        let top = O_STACK + CODE;
        let ids = identity::identities(g.db);
        let island = g.permanents_of(1).next().unwrap();
        let (rb, rp, ri) = (g.obj_ref(bs), g.obj_ref(po), g.obj_ref(island));
        let card = match g.stack[0].kind {
            StackKind::Spell { card } => card,
            _ => unreachable!(),
        };
        let rs = g.obj_ref(card);
        g.stack[0].targets.push((1, Target::Obj(rb)));
        g.stack[0].noted.push(rp);
        g.marks.push((rs, Mark::AltGranted { granter: ri, def: g.objs[card.i()].def, grant: 0 }));
        let cs = g.card(0, "Counterspell", Zone::Hand);
        g.objs[cs.i()].known |= 1 << 1;
        let digit_floats = |def: DefId| {
            let i = ids[def as usize] as usize;
            [(i >> 6) & 15, 16 + ((i >> 3) & 7), 24 + (i & 7)]
        };
        for v in 0..2u8 {
            let x = features(&g, v);
            let side = v as usize;
            assert_eq!((x[top + stack::TARGETS_EXILED], x[top + stack::NOTED_EXILED]), (0.25, 0.25), "P{v}");
            assert_eq!((x[top + stack::EXILE_TARGET], x[top + stack::EXILE_TARGET + 1]), (1.0, (v == 0) as u8 as f32), "P{v}: P1 owns it");
            assert_eq!((x[top + stack::NOTED_CARD], x[top + stack::NOTED_THEIRS]), (1.0, (v == 0) as u8 as f32), "P{v}");
            assert_eq!(x[top + stack::ALT_GRANTED], 1.0, "P{v}");
            assert_eq!((x[top + stack::ALT_GRANTER_SLOT], x[top + stack::ALT_GRANTER_OPP]), (1.0 / 32.0, (v == 0) as u8 as f32), "P{v}: P1's Island");
            let island_st = if v == 1 { O_MY_PERM } else { O_OPP_PERM } + CODE;
            assert_eq!(x[island_st + perm::GRANTS_ALT], 0.5, "P{v}: the Island gave one spell its cost");
            let mut want: Vec<usize> = vec![
                top + stack::TARGETS_EXILED,
                top + stack::NOTED_EXILED,
                top + stack::EXILE_TARGET,
                top + stack::NOTED_CARD,
                top + stack::ALT_GRANTED,
                top + stack::ALT_GRANTER_SLOT,
                island_st + perm::GRANTS_ALT,
                // (the targets' count, v4's float 7; the noted objects' count, v5's)
                top + 7,
                top + stack::NOTED,
                // (layout v7, ENGINE.md 125: the new target's requirement; the exiled target and the
                // exiled noted card are `stack_relations` tokens)
                top + stack::TARGET_REQ + 1,
            ];
            if v == 0 {
                want.extend([top + stack::EXILE_TARGET + 1, top + stack::NOTED_THEIRS, top + stack::ALT_GRANTER_OPP]);
                // P0's Counterspell known to P1: the viewer's hand cards the opponent knows
                let id = ids[g.objs[cs.i()].def as usize] as usize;
                let k = O_BAGS + bag::MY_HAND_KNOWN * D + id;
                assert_eq!(x[k], 0.25);
                want.push(k);
                // (and its hand slot's "known to the opponent", v4's status 4)
                let s = g.hand_sorted(0).iter().position(|&c| c == cs).unwrap();
                want.push(O_HAND + s * HAND_W + CODE + 4);
            } else {
                // P1 knows it: in its bag of the opponent's hand known exactly (v4's)
                let id = ids[g.objs[cs.i()].def as usize] as usize;
                want.extend([O_BAGS + bag::OPP_HAND_KNOWN * D + id, O_BAGS + bag::OPP_HIDDEN * D + id]);
            }
            for (o, d) in [(stack::EXILE_TARGET + 2, g.objs[bs.i()].def), (stack::NOTED_DIGITS, g.objs[po.i()].def)] {
                for f in digit_floats(d) {
                    assert_eq!(x[top + o + f], 1.0, "P{v}");
                    want.push(top + o + f);
                }
            }
            for d in [g.objs[bs.i()].def, g.objs[po.i()].def] {
                let k = O_BAGS + bag::EXILE_REFS * D + ids[d as usize] as usize;
                assert_eq!(x[k], 0.25, "P{v}: referenced once");
                want.push(k);
            }
            let _ = side;
            want.sort_unstable();
            want.dedup();
            let diff: Vec<usize> = (0..NUM_FEATURES).filter(|&i| x[i] != base[v as usize][i]).collect();
            assert_eq!(diff, want, "P{v}");
        }
        // A phased-out permanent of P1's (CR 702.26b), phased out with what
        // it was attached to.
        let base = [features(&g, 0), features(&g, 1)];
        let x = g.add_card(g.objs[island.i()].def, 1, Zone::PhasedOut);
        g.objs[x.i()].zone = Zone::PhasedOut;
        g.w3.phased.push(x);
        g.w3.indirect.push(x);
        for v in 0..2u8 {
            let f = features(&g, v);
            let side = (v == 0) as usize;
            let b = if v == 1 { bag::MY_PHASED } else { bag::OPP_PHASED };
            let k = O_BAGS + b * D + ids[g.objs[x.i()].def as usize] as usize;
            let o = O_GLOBALS_V6 + g6::PLAYER * side;
            let want = vec![k, o + g6::PHASED, o + g6::PHASED_INDIRECT];
            let mut want = want;
            want.sort_unstable();
            let diff: Vec<usize> = (0..NUM_FEATURES).filter(|&i| f[i] != base[v as usize][i]).collect();
            assert_eq!(diff, want, "P{v}");
            assert_eq!((f[k], f[o + g6::PHASED], f[o + g6::PHASED_INDIRECT]), (0.25, 0.25, 0.25));
        }
    }

    /// The modes floats hold every mode of every card of both card tables
    /// (at most `stack::MODES_N` modes a modal ability).
    #[test]
    fn every_mode_has_a_float() {
        use crate::db::{ActEffect, ActivatedDef, CardDb};
        let mut most = 0;
        for db in [CardDb::cube(), CardDb::constructed()] {
            for d in 0..db.len() as DefId {
                let def = db.def(d);
                let acts = def.activated.iter().chain(&def.hand_abilities).chain(&def.gy_abilities);
                let stack = acts.filter_map(|a: &ActivatedDef| match &a.effect {
                    ActEffect::Stack(ab) => Some(ab),
                    ActEffect::Mana(_) => None,
                });
                for ab in def.spell.iter().chain(def.triggers.iter().map(|t| &t.ability)).chain(stack) {
                    most = most.max(ab.modes.as_ref().map_or(0, |m| m.list.len()));
                }
            }
        }
        println!("the most modes of an ability: {most}");
        assert!((3..=stack::MODES_N).contains(&most), "{most} modes");
    }

    /// Every layout v4 feature has one v5 index, and the v5 floats nothing
    /// maps to are exactly v5's additions (the bags 17-18, the permanents'
    /// status 96-119, the stack's 32-71, the second globals block).
    #[test]
    fn the_v4_projection_leaves_exactly_the_v5_additions() {
        let p = v4_to_v5();
        let n = v5::NUM_FEATURES;
        let mut hit = vec![false; n];
        for &i in &p {
            assert!(!hit[i]);
            hit[i] = true;
        }
        let mut new = vec![false; n];
        new[v5::O_BAGS + v4::BAGS * D..v5::O_BAGS + v5::BAGS * D].iter_mut().for_each(|x| *x = true);
        for base in [v5::O_MY_PERM, v5::O_OPP_PERM] {
            for s in 0..PERMS {
                new[base + s * v5::PERM_W + v4::PERM_W..base + (s + 1) * v5::PERM_W].iter_mut().for_each(|x| *x = true);
            }
        }
        for s in 0..STACKS {
            new[v5::O_STACK + s * v5::STACK_W + v4::STACK_W..v5::O_STACK + (s + 1) * v5::STACK_W].iter_mut().for_each(|x| *x = true);
        }
        new[v5::O_GLOBALS_V5..].iter_mut().for_each(|x| *x = true);
        for i in 0..n {
            assert_eq!(hit[i], !new[i], "feature {i}");
        }
        assert_eq!(new.iter().filter(|&&x| x).count(), n - v4::NUM_FEATURES);
        // (and v4 -> v6 is v4 -> v5 -> v6)
        let (q, r) = (v4_projection(), v5_projection());
        assert!(p.iter().zip(&q).all(|(&a, &b)| r[a] == b));
    }

    /// Every layout v5 feature has one v6 index, and the v6 floats nothing
    /// maps to are exactly v6's additions (ENGINE.md 100.5: the bags 19-22,
    /// the permanents' status 120-143, the stack's 72-151, the third globals
    /// block).
    #[test]
    fn the_v5_projection_leaves_exactly_the_v6_additions() {
        let p = v5_to_v6();
        let n = v6::NUM_FEATURES;
        let mut hit = vec![false; n];
        for &i in &p {
            assert!(!hit[i]);
            hit[i] = true;
        }
        let mut new = vec![false; n];
        new[O_BAGS + v5::BAGS * D..O_BAGS + BAGS * D].iter_mut().for_each(|x| *x = true);
        for base in [v6::O_MY_PERM, v6::O_OPP_PERM] {
            for s in 0..PERMS {
                new[base + s * v6::PERM_W + v5::PERM_W..base + (s + 1) * v6::PERM_W].iter_mut().for_each(|x| *x = true);
            }
        }
        for s in 0..STACKS {
            new[v6::O_STACK + s * v6::STACK_W + v5::STACK_W..v6::O_STACK + (s + 1) * v6::STACK_W].iter_mut().for_each(|x| *x = true);
        }
        new[v6::O_GLOBALS_V6..].iter_mut().for_each(|x| *x = true);
        for i in 0..n {
            assert_eq!(hit[i], !new[i], "feature {i}");
        }
        assert_eq!(new.iter().filter(|&&x| x).count(), n - v5::NUM_FEATURES);
        assert_eq!(n - v5::NUM_FEATURES, 4 * D + 2 * PERMS * PERM_V6 + STACKS * STACK_V6 + GLOBALS_V6);
        // (and v5 -> v7 is v5 -> v6 -> v7)
        let (q, r) = (v5_projection(), v6_projection());
        assert!(p.iter().zip(&q).all(|(&a, &b)| r[a] == b));
    }

    /// Every layout v6 feature has one v7 index (ENGINE.md 125), and the v7
    /// floats nothing maps to are exactly v7's additions: the permanents',
    /// hand's, stack's, triggers' and list's new floats at their slots' ends
    /// and the Cavern block (124.2).
    #[test]
    fn the_v6_projection_leaves_exactly_the_v7_additions() {
        let p = v6_projection();
        assert_eq!(p.len(), NUM_FEATURES_V6);
        let mut hit = vec![false; NUM_FEATURES];
        for &i in &p {
            assert!(!hit[i]);
            hit[i] = true;
        }
        let mut new = vec![false; NUM_FEATURES];
        let mut wider = |base: usize, n: usize, w6: usize, w7: usize| {
            for s in 0..n {
                new[base + s * w7 + w6..base + (s + 1) * w7].iter_mut().for_each(|x| *x = true);
            }
        };
        wider(O_MY_PERM, PERMS, v6::PERM_W, PERM_W);
        wider(O_OPP_PERM, PERMS, v6::PERM_W, PERM_W);
        wider(O_HAND, HANDS, v6::HAND_W, HAND_W);
        wider(O_STACK, STACKS, v6::STACK_W, STACK_W);
        wider(O_TRIG, TRIGS, v6::TRIG_W, TRIG_W);
        wider(O_LIST, LIST, v6::LIST_W, LIST_W);
        new[O_GLOBALS_V7..].iter_mut().for_each(|x| *x = true);
        for i in 0..NUM_FEATURES {
            assert_eq!(hit[i], !new[i], "feature {i}");
        }
        assert_eq!(new.iter().filter(|&&x| x).count(), NUM_FEATURES - NUM_FEATURES_V6);
        assert_eq!(
            NUM_FEATURES - NUM_FEATURES_V6,
            2 * PERMS * PERM_V7 + HANDS * (HAND_W - v6::HAND_W) + STACKS * STACK_V7 + TRIGS * (TRIG_W - v6::TRIG_W) + LIST * (LIST_W - v6::LIST_W) + GLOBALS_V7
        );
    }
}
