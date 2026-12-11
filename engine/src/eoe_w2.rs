//! W2 of the Edge of Eternities port (ENGINE.md 99.12): mana and lands.
//!
//! **Spending restrictions** (CR 106.6). A mana ability's `only` is the set
//! of purposes its mana may be spent on (`SPEND_*`, any one of them); a
//! payment satisfies a set of purposes (`pay::Keep::allow`): casting a spell
//! (`Game::spend_allow`: an artifact, legendary or colorless Eldrazi spell; a
//! spell cast from anywhere other than its caster's hand) or activating an
//! ability (`Game::ability_allow`: of an artifact, land or colorless Eldrazi
//! source). Mana may pay a cost when it has no restriction or one of its
//! purposes is the payment's (`spendable`).
//!
//! Restricted mana a payment leaves in a pool, or a mana ability activated
//! with priority adds, keeps its restriction there (CR 106.6: the
//! restriction goes with the mana). Mishra's Workshop's artifact-only {C} is
//! `ManaPool::art` (layout v5 encodes it); every other kind is
//! `Game::pool_restr` (type, purposes, amount), a part of `ManaPool::amt`
//! like `art`. The payment model reads both as one list of kinds
//! (`Game::pool_kinds`).

use crate::db::{types, CardDef, Spend, SPEND_ARTIFACT, SPEND_ARTIFACT_ABILITY, SPEND_ELDRAZI_ABILITY, SPEND_ELDRAZI_SPELL, SPEND_LAND_ABILITY, SPEND_OUTSIDE_HAND};
use crate::game::{CastFrom, Game};
use crate::ids::{CardIdx, PlayerId};
use crate::mana::{C, COLORS};
use crate::svec::SVec;

/// Restricted mana: (type, purposes `only`, amount).
pub(crate) type RKind = (u8, Spend, u8);

/// The purposes of activating an ability (`ability_allow`).
pub(crate) const SPEND_ABILITIES: Spend = SPEND_ARTIFACT_ABILITY | SPEND_ELDRAZI_ABILITY | SPEND_LAND_ABILITY;

/// May mana with purposes `only` pay a cost that satisfies `allow` (CR
/// 106.6: no restriction, or one of its purposes; a rider,
/// `db::MANA_UNCOUNTERABLE`, is no purpose)?
#[inline]
pub(crate) fn spendable(only: Spend, allow: crate::doomsday_b::Allow) -> bool {
    // (A creature spell of the type its source chose: the payment's spell
    // has it; ENGINE.md 124.2.)
    if only & crate::db::SPEND_CHOSEN_CREATURE_TYPE != 0 {
        return crate::doomsday_b::type_of(only).is_some_and(|t| allow.types.contains(t));
    }
    let only = only & !crate::db::MANA_UNCOUNTERABLE;
    only == 0 || only & allow.bits != 0
}

/// The purposes the table's mana abilities can restrict mana to
/// (`CardDb::spend_kinds`).
pub(crate) fn spend_kinds(defs: &[CardDef]) -> Spend {
    defs.iter()
        .flat_map(|d| d.activated.iter().chain(d.hand_abilities.iter()))
        .filter_map(|a| a.mana())
        .fold(0, |k, m| k | m.only)
}

/// `n` more of kind (`ty`, `only`) in a list of kinds (kept sorted, no
/// empty kind).
pub(crate) fn add_kind(v: &mut Vec<RKind>, ty: u8, only: Spend, n: u8) {
    if n == 0 {
        return;
    }
    match v.iter_mut().find(|k| k.0 == ty && k.1 == only) {
        // (Exact: the kinds are parts of the pool's mana of type `ty`, a
        // `u8` that `Game::add_mana` keeps exact; past it only once the game
        // ended aborted, the running task finishing with 255.)
        Some(k) => k.2 = k.2.checked_add(n).unwrap_or(u8::MAX),
        None => {
            v.push((ty, only, n));
            v.sort_unstable();
        }
    }
}

impl Game {
    /// Is `card` a colorless Eldrazi (CR 105.2c, 205.3j)?
    pub(crate) fn colorless_eldrazi(&self, card: CardIdx) -> bool {
        self.db.eldrazi.is_some_and(|e| self.has_subtype(card, e)) && self.colors_of(card) & COLORS == 0
    }

    /// The spending restrictions casting `card` the way `from` says
    /// satisfies (`SPEND_*`, CR 106.6): an artifact spell, a legendary
    /// spell, a colorless Eldrazi spell, a spell cast from anywhere other
    /// than its caster's hand. (The purposes no mana of the table has are
    /// left out: the payment is the same.)
    pub(crate) fn spend_allow_from(&self, card: CardIdx, from: CastFrom) -> crate::doomsday_b::Allow {
        let mut a = 0;
        if self.is_type(card, types::ARTIFACT) {
            a |= SPEND_ARTIFACT;
        }
        if self.supertypes_of(card) & crate::db::supertypes::LEGENDARY != 0 {
            a |= crate::db::SPEND_LEGENDARY;
        }
        let kinds = self.db.spend_kinds;
        if kinds & SPEND_ELDRAZI_SPELL != 0 && self.colorless_eldrazi(card) {
            a |= SPEND_ELDRAZI_SPELL;
        }
        let from_hand = matches!(from, CastFrom::Hand | CastFrom::Miracle)
            || (from == crate::eoe_c::FREE_CAST && self.marks.contains(&(self.obj_ref(card), crate::game::Mark::FreeFromHand)));
        if kinds & SPEND_OUTSIDE_HAND != 0 && !from_hand {
            a |= SPEND_OUTSIDE_HAND;
        }
        // A creature spell of a chosen type (ENGINE.md 124.2). "You can't
        // spend mana to cast this spell": its own static ability, however it
        // is cast (CR 113.6e; Hogaak, ENGINE.md 220.1).
        crate::doomsday_b::Allow { bits: a, types: self.creature_type_allow(card), no_mana: self.def_of(card).casting.no_mana }
    }

    /// The spending restrictions activating an ability of `card` satisfies
    /// (CR 106.6, 602.2): of an artifact, a land or a colorless Eldrazi
    /// source, as it is when the ability is activated. (Only the purposes
    /// the table's mana has: nothing for the cube.)
    pub(crate) fn ability_allow(&self, card: CardIdx) -> crate::doomsday_b::Allow {
        let kinds = self.db.spend_kinds & SPEND_ABILITIES;
        if kinds == 0 {
            return crate::doomsday_b::Allow::default();
        }
        let mut a = 0;
        if kinds & SPEND_ARTIFACT_ABILITY != 0 && self.is_type(card, types::ARTIFACT) {
            a |= SPEND_ARTIFACT_ABILITY;
        }
        if kinds & SPEND_LAND_ABILITY != 0 && self.is_type(card, types::LAND) {
            a |= SPEND_LAND_ABILITY;
        }
        if kinds & SPEND_ELDRAZI_ABILITY != 0 && self.colorless_eldrazi(card) {
            a |= SPEND_ELDRAZI_ABILITY;
        }
        a.into()
    }

    /// The restricted parts of `p`'s pool: the Workshop's artifact-only {C}
    /// first, then the other kinds (module docs).
    pub(crate) fn pool_kinds(&self, p: PlayerId) -> SVec<RKind, 4> {
        let mut v = SVec::new();
        let art = self.players[p as usize].pool.art;
        if art > 0 {
            v.push((C as u8, SPEND_ARTIFACT, art));
        }
        for &(q, ty, only, n) in &self.pool_restr {
            if q == p {
                v.push((ty, only, n));
            }
        }
        v
    }

    /// Does `p`'s pool hold mana with a spending restriction?
    pub(crate) fn pool_restricted(&self, p: PlayerId) -> bool {
        self.players[p as usize].pool.art > 0 || self.pool_restr.iter().any(|k| k.0 == p)
    }

    /// Set the restricted parts of `p`'s pool (each a part of its `amt`).
    pub(crate) fn set_pool_kinds(&mut self, p: PlayerId, kinds: &[RKind]) {
        let art = kinds.iter().filter(|k| k.0 == C as u8 && k.1 == SPEND_ARTIFACT).map(|k| k.2).sum();
        self.players[p as usize].pool.art = art;
        self.pool_restr.retain(|k| k.0 != p);
        for &(ty, only, n) in kinds {
            if n > 0 && !(ty == C as u8 && only == SPEND_ARTIFACT) {
                self.pool_restr.push((p, ty, only, n));
            }
        }
    }

    /// Mana a mana ability activated with priority adds (CR 106.4), with
    /// its spending restriction and rider (CR 106.6: they stay with the
    /// mana), in every table (docs/shortcuts.md N19, N20; ENGINE.md 100.4:
    /// before it the cube's floated Workshop and Halfling mana lost them).
    pub(crate) fn add_restricted_mana(&mut self, p: PlayerId, mana: &[u8; 6], only: Spend) {
        self.add_mana(p, mana);
        if only == 0 {
            return;
        }
        let mut kinds: Vec<RKind> = self.pool_kinds(p).iter().copied().collect();
        for t in 0..6 {
            add_kind(&mut kinds, t as u8, only, mana[t]);
        }
        self.set_pool_kinds(p, &kinds);
    }
}

impl Game {
    /// `p`'s pool's mana with a spending restriction, by kind (type,
    /// purposes `SPEND_*`, amount; the Workshop's artifact-only {C} too):
    /// for tests and tools.
    pub fn restricted_mana(&self, p: PlayerId) -> Vec<(u8, Spend, u8)> {
        self.pool_kinds(p).iter().copied().collect()
    }
}

/// The instructions W2 added (ENGINE.md 99.12), inside `Ext::EoeW2`. Same
/// rules as `Op`: named after rules actions, never cards.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum EoeW2 {
    /// The controller of the triggered ability's event object gains control
    /// of the source (CR 613.1b, an effect without a duration; "that
    /// creature's controller gains control of this land").
    EventObjControllerGainsSource,
}

/// Does a card's program read a creature's last known controller
/// (`EoeW2::EventObjControllerGainsSource`)?
pub(crate) fn reads_lki_controller(d: &CardDef) -> bool {
    let reads = |ab: &crate::db::AbilityDef| ab.program.iter().any(|op| matches!(op, crate::program::Op::Ext(crate::program::Ext::EoeW2(EoeW2::EventObjControllerGainsSource))));
    d.triggers.iter().any(|t| reads(&t.ability))
}

impl EoeW2 {
    /// Does the op read its triggered ability's event?
    pub fn uses_event(&self) -> bool {
        match self {
            EoeW2::EventObjControllerGainsSource => true,
        }
    }
}

impl Game {
    /// The number of counters of kind `k` on object `s`: now, or as it last
    /// existed on the battlefield if it left (CR 608.2h).
    pub(crate) fn source_counters(&self, s: crate::ids::ObjRef, k: crate::db::Counter) -> crate::num::Wide {
        if self.live(s) && self.objs[s.idx.i()].zone == crate::ids::Zone::Battlefield {
            self.counters_on(s.idx, k) as crate::num::Wide
        } else {
            self.lki_counters.iter().filter(|x| x.0 == s && x.1 == k).map(|x| x.2 as crate::num::Wide).sum()
        }
    }

    pub(crate) fn exec_eoe_w2(&mut self, f: &mut crate::resolve::Frame, op: &EoeW2) -> crate::resolve::Flow {
        match op {
            EoeW2::EventObjControllerGainsSource => {
                // "That creature's controller": now if it is still on the
                // battlefield, else as it last existed there (CR 608.2h,
                // `lki_toughness`, kept for this: `CardDb::watch_lki_controller`).
                if let Some(r) = f.ev.obj {
                    let live = self.live(r) && self.objs[r.idx.i()].zone == crate::ids::Zone::Battlefield;
                    let lki = self.lki_toughness.iter().rev().find(|x| x.0 == r).map(|x| x.2);
                    let p = if live { self.objs[r.idx.i()].controller } else { lki.expect("its last known controller (kept for this ability)") };
                    if self.live(f.source) {
                        self.change_control(f.source.idx, p);
                    }
                }
                crate::resolve::Flow::Next
            }
        }
    }
}

/// The land types (CR 205.3i), for "its land types become ..." (CR 305.7).
pub(crate) const LAND_TYPES: [&str; 18] = [
    "Cave", "Cloud", "Desert", "Forest", "Gate", "Island", "Lair", "Locus", "Mine", "Mountain", "Plains", "Planet", "Power-Plant", "Sphere", "Swamp", "Tower", "Town", "Urza's",
];

/// The abilities of a nonbasic land that is a Mountain (CR 305.7): its rules
/// text's are gone, and it has "{T}: Add {R}" (305.6).
pub(crate) fn mountain_def() -> &'static CardDef {
    static M: std::sync::OnceLock<CardDef> = std::sync::OnceLock::new();
    M.get_or_init(|| basic_land_def(crate::mana::R))
}

/// A definition holding the intrinsic mana ability of a basic land type
/// that makes mana of type `t`: "{T}: Add <t>" (CR 305.6).
pub(crate) fn basic_land_def(t: usize) -> CardDef {
    use crate::db::{ActEffect, ActivatedDef, Cost, ManaAbility, ManaProd};
    CardDef {
        activated: vec![ActivatedDef {
            cost: Cost { tap: true, ..Cost::default() },
            effect: ActEffect::Mana(ManaAbility {
                prod: ManaProd::One(1 << t),
                damage_to_you: 0,
                sac_if_no: None,
                only: 0,
                uncounterable: false,
                haste: false,
                opp_life: 0,
            }),
            sorcery: false,
            instant_only: false,
            exhaust: false,
            only_if: None,
            your_turn: false,
            loyalty: None,
            discounts: Vec::new(),
            boast: false,
            x: false,
            special: None,
        }],
        ..CardDef::default()
    }
}

impl Game {
    /// A permanent says "nonbasic lands are Mountains" (CR 305.7). One that
    /// lost its abilities still does: its effect sets land types, layer 4,
    /// which applies before abilities are removed, layer 6 (CR 613.1d,
    /// 613.1f, 613.5; Magus of the Moon's ruling cd000dac, ENGINE.md 123).
    pub(crate) fn moon_source(&self) -> bool {
        self.moon_source_before(u32::MAX)
    }

    /// [`moon_source`](Self::moon_source) among the permanents with a
    /// timestamp before `since`.
    fn moon_source_before(&self, since: u32) -> bool {
        self.battlefield.iter().any(|&x| {
            self.db.def(self.objs[x.i()].def).nonbasic_lands_are_mountains && self.objs[x.i()].timestamp < since
        })
    }

    /// Is the nonbasic land `c` (a land by its card types and a copy's;
    /// not basic) a Mountain because of such a permanent (CR 305.7, layer
    /// 4: 613.1d) as it enters (CR 614.12)? Such a permanent already on the
    /// battlefield, not one entering at the same time (614.12a: its effect
    /// doesn't exist yet; `Game::entry_since`).
    pub(crate) fn moon_entering(&self, c: CardIdx) -> bool {
        self.moon_land(c, self.entry_since())
    }

    /// Is the nonbasic land `c` a Mountain because of such a permanent with a
    /// timestamp before `since`?
    fn moon_land(&self, c: CardIdx, since: u32) -> bool {
        let d = self.def_of(c);
        let types = d.types | self.exc(c).map_or(0, |e| e.types);
        types & types::LAND != 0 && d.supertypes & crate::db::supertypes::BASIC == 0 && self.moon_source_before(since)
    }

    /// The definition of a Mountain's abilities for `c` (`CardDb::moon_of`:
    /// its latent abilities kept).
    pub(crate) fn moon_def(&self, c: CardIdx) -> crate::ids::DefId {
        let d = self.objs[c.i()].def;
        self.db.moon_of.iter().find(|x| x.0 == d).map_or(self.db.moon_base, |x| x.1)
    }

    /// The timestamp of the latest permanent saying "nonbasic lands are
    /// Mountains" (CR 613.7: land types set by later effects apply after).
    pub(crate) fn moon_ts(&self) -> u32 {
        self.battlefield
            .iter()
            .filter(|&&x| self.db.def(self.objs[x.i()].def).nonbasic_lands_are_mountains)
            .map(|&x| self.objs[x.i()].timestamp)
            .max()
            .unwrap_or(0)
    }

    /// The places of permanent `c`'s own activated abilities, before those
    /// other permanents grant it (`Game::granted_activated`): its card's, or
    /// a Mountain's abilities if more (`moon_def`).
    pub(crate) fn own_ability_slots(&self, c: CardIdx) -> usize {
        let n = self.db.def(self.objs[c.i()].def).activated.len();
        if self.moon_game && self.moon_on(c) {
            n.max(self.db.def(self.moon_def(c)).activated.len())
        } else if let Some(d) = self.land_type_set(c) {
            // (A land set to a basic land type, CR 305.7: ENGINE.md 281.)
            n.max(self.db.def(d).activated.len())
        } else {
            n
        }
    }

    /// Is permanent `c` a nonbasic land that is a Mountain now (every such
    /// permanent on the battlefield)?
    pub(crate) fn moon_on(&self, c: CardIdx) -> bool {
        self.objs[c.i()].zone == crate::ids::Zone::Battlefield && self.moon_land(c, u32::MAX)
    }
}

impl Game {
    /// The definition whose activated abilities a mana source's slot names
    /// (`pay::Src`): its own, or a Mountain's abilities while it is one
    /// (`mountain_def`; ENGINE.md 99.12).
    pub(crate) fn source_def(&self, c: CardIdx) -> &'static CardDef {
        if self.moon_game && self.moon_on(c) {
            self.db.def(self.moon_def(c))
        } else if let Some(d) = self.land_type_set(c) {
            // (A land set to a basic land type, CR 305.7: ENGINE.md 281.)
            self.db.def(d)
        } else {
            self.def_of(c)
        }
    }
}

impl Game {
    /// The lands that entered the battlefield under `p`'s control this turn
    /// (`Game::lands_entered`).
    pub(crate) fn lands_entered_this_turn(&self, p: PlayerId) -> u32 {
        if self.lands_entered.0 == self.turn.number {
            self.lands_entered.1[p as usize]
        } else {
            0
        }
    }

    /// Permanent `c` is entering the battlefield (CR 614.1c, 614.12): a
    /// creature gets an additional +1/+1 counter per land that entered under
    /// its controller's control this turn for each of that player's
    /// permanents that says so (Bioengineered Future); then a land is
    /// counted. Not such a permanent entering at the same time, and not the
    /// lands entering at the same time: they haven't entered yet as the
    /// replacement applies (CR 614.12a; `Game::entry_since`).
    pub(crate) fn lands_entering(&mut self, c: CardIdx) {
        let p = self.objs[c.i()].controller;
        if self.is_creature(c) {
            let since = self.entry_since();
            let together = self.permanents_of(p).filter(|&x| x != c && self.objs[x.i()].timestamp >= since && self.is_type(x, types::LAND)).count();
            let n = (self.lands_entered_this_turn(p) as usize).saturating_sub(together);
            let k = self
                .permanents_of(p)
                .filter(|&x| x != c && self.objs[x.i()].timestamp < since && self.abilities(x).etb_counter_per_land_entered)
                .count();
            if n > 0 && k > 0 {
                self.add_counters(c, crate::db::Counter::P1P1, (n * k) as crate::num::Count);
            }
        }
        if self.is_type(c, types::LAND) {
            let t = self.turn.number;
            if self.lands_entered.0 != t {
                self.lands_entered = (t, [0; 2]);
            }
            let n = self.lands_entered.1[p as usize];
            self.lands_entered.1[p as usize] = self.exact_inc(n, "lands entered this turn");
        }
    }
}

impl Game {
    /// The sources of the Pollinators' "{T}, Tap an untapped permanent you
    /// control: Add <mana>" (`pol`: each ready one's mana and filter): one per
    /// untapped permanent it may tap (CR 602.2b, 601.2g), of a pool
    /// (`Class::pool`) per group of Pollinators alike: the same mana and
    /// filter, and the same bonus their own tap adds (CR 106.12, 605.1b:
    /// Badgermole Cub's "whenever you tap a creature for mana" when the
    /// Pollinator is a creature, Nissa's "whenever you tap a Forest for mana"
    /// when it is a Forest; `Game::tap_bonus`). The Pollinator that activates
    /// is tapped as well: one of its pool's actors (`pay::PoolCtx`), the
    /// player's choice (`PayMana::actors`); a permanent that is an actor
    /// itself, tapped for one, leaves its own pool one fewer. Its id is the
    /// permanent's own (`MY_PERM`; which source asked when it stands for
    /// several, `PayMana::which`). A source with a bonus makes several mana
    /// (inserted among the several-mana classes, at `n_multi`; the number
    /// inserted returned). `pools`: the last pool number used.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pol_classes(
        &self,
        p: PlayerId,
        exclude: Option<CardIdx>,
        pol: &[(CardIdx, crate::mana::ManaMask, &crate::db::Filter)],
        bonus: &[(u16, u8)],
        creature_bonus: &[u8; 6],
        n_multi: usize,
        out: &mut Vec<crate::pay::Class>,
        pools: &mut u16,
    ) -> usize {
        use crate::pay::{Class, Src, Yield, POL_FOR, TAP};
        // (The groups, in the order of their first Pollinator.)
        #[allow(clippy::type_complexity)]
        let mut groups: Vec<(crate::mana::ManaMask, &crate::db::Filter, [u8; 6], Vec<CardIdx>)> = Vec::new();
        for &(a, mask, f) in pol {
            let extra = self.tap_bonus(a, true, bonus, creature_bonus);
            match groups.iter_mut().find(|g| g.0 == mask && g.1 == f && g.2 == extra) {
                Some(g) => {
                    if !g.3.contains(&a) {
                        g.3.push(a);
                    }
                }
                None => groups.push((mask, f, extra, vec![a])),
            }
        }
        let mut inserted = 0;
        let ctx = crate::cast::Ctx { controller: p, source: None };
        for (mask, filter, extra, actors) in groups {
            *pools += 1;
            let pool = *pools;
            let yld = if extra != [0; 6] {
                let prods: Vec<[u8; 6]> = (0..6)
                    .filter(|&t| mask & (1 << t) != 0)
                    .map(|t| {
                        let mut v = extra;
                        // (Saturating: past 255 the game has ended aborted before
                        // this is read, `Game::mana_past_bound`, ENGINE.md 147.11.)
                        v[t] = v[t].saturating_add(1);
                        v
                    })
                    .collect();
                let mut units = vec![crate::mana::Unit::free(mask)];
                for t in 0..6 {
                    units.extend(std::iter::repeat_n(crate::mana::Unit::free(1u8 << t), extra[t] as usize));
                }
                Yield::Multi { prods, units: Some(units) }
            } else {
                Yield::One(crate::mana::Unit::free(mask))
            };
            for x in self.permanents_of(p) {
                if Some(x) == exclude || self.objs[x.i()].tapped || !self.card_matches(filter, x, &ctx) {
                    continue;
                }
                // (A pool's only Pollinator can't tap itself for its cost.)
                if actors.len() == 1 && actors[0] == x {
                    continue;
                }
                let def = self.objs[x.i()].def;
                let src = Src { card: x, slot: POL_FOR, g: pool };
                match out.iter_mut().find(|cl| cl.def == def && cl.members[0].slot == POL_FOR && cl.pool == pool) {
                    Some(cl) => cl.members.push(src),
                    None => {
                        let cl = Class { res: TAP, pool, actors: actors.clone(), ..Class::of(def, src, yld.clone()) };
                        if matches!(cl.yld, Yield::Multi { .. }) {
                            out.insert(n_multi + inserted, cl);
                            inserted += 1;
                        } else {
                            out.push(cl);
                        }
                    }
                }
            }
        }
        inserted
    }
}

impl Game {
    /// Devour land n (CR 702.82a): as `card` enters, its controller chooses
    /// lands to sacrifice, one decision each (`Sacrifice`: a land after the
    /// last one chosen, in battlefield order, so each set once; `PASS`
    /// stops). Nothing happens until the choice ends (re-entrant: ENGINE.md
    /// 99.8): then they are sacrificed together, and it gets n +1/+1
    /// counters for each.
    pub(crate) fn devour(&mut self, card: CardIdx, mut picked: Vec<CardIdx>) {
        use crate::decision::{act, Choice, DecisionKind, Opt};
        let p = self.objs[card.i()].controller;
        match self.answer.take() {
            Some(Choice::Card(c)) => picked.push(c),
            Some(Choice::Pass) => return self.devour_done(card, &picked),
            Some(other) => unreachable!("devour answer {other:?}"),
            None => {}
        }
        let after = picked.last().and_then(|l| self.battlefield.iter().position(|x| x == l));
        // (Lands already there, not ones entering at the same time: CR
        // 614.12a, `entry_since`; this task runs while its entry waits.)
        let since = self.entry_since();
        let cands: Vec<CardIdx> = self
            .battlefield
            .iter()
            .enumerate()
            .filter(|&(i, &c)| {
                after.is_none_or(|a| i > a)
                    && c != card
                    && self.objs[c.i()].timestamp < since
                    && self.objs[c.i()].controller == p
                    && self.is_type(c, types::LAND)
            })
            .map(|(_, &c)| c)
            .collect();
        if cands.is_empty() || self.objs[card.i()].zone != crate::ids::Zone::Battlefield {
            return self.devour_done(card, &picked);
        }
        let mut opts: Vec<Opt> = cands.iter().map(|&c| Opt { action: self.perm_action(p, c), choice: Choice::Card(c) }).collect();
        opts.push(Opt { action: act::PASS, choice: Choice::Pass });
        self.ask(crate::flow::Task::Devour { card, picked }, p, DecisionKind::Sacrifice, opts);
    }

    fn devour_done(&mut self, card: CardIdx, picked: &[CardIdx]) {
        // (The counters it enters with, put by its controller: EoE W6.)
        let since = match self.w6.deferred_since.iter().position(|x| x.0 == card) {
            Some(k) => self.w6.deferred_since.remove(k),
            None => (card, self.objs[card.i()].timestamp),
        };
        if picked.is_empty() {
            return;
        }
        let n = self.def_of(card).devour_land as usize * picked.len();
        self.note(|g| format!("{} devours {} land(s)", g.name(card), picked.len()));
        self.begin_batch();
        for &c in picked {
            if self.objs[c.i()].zone == crate::ids::Zone::Battlefield {
                self.sacrifice(c);
            }
        }
        self.end_batch();
        if self.objs[card.i()].zone == crate::ids::Zone::Battlefield {
            let before = self.w6.entering.replace(since);
            self.add_counters(card, crate::db::Counter::P1P1, n as crate::num::Count);
            self.w6.entering = before;
        }
    }
}
