//! Mana abilities while a spell is cast (CR 601.2g; ENGINE.md 231).
//!
//! "If the total cost includes a mana payment, the player then has a chance to activate mana abilities. Mana
//! abilities must be activated before costs are paid" (601.2g), and then "the player pays the total cost" in any
//! order (601.2h): delve's exiles, convoke's taps, the cost's other parts and the mana. The payment (`PayMana`)
//! activates the sources whose mana it spends; this step, `Task::CastMana`, asked once the total cost is determined
//! (601.2b-f: after the targets, modes, X and the alternative or additional cost are announced) and before delve's
//! cards are chosen, lets the caster activate any mana ability it may activate now (not an "activate only as an
//! instant" one: Lion's Eye Diamond's, which needs priority), its mana kept in the pool for the payment or
//! floating, its card or the permanent it sacrificed in the graveyard for delve and the cost's exile, its
//! triggered abilities waiting until the spell is cast (601.2i, 117.2, 603.3: on the stack with the spell's own
//! cast triggers, above the spell).
//!
//! * **The cost is locked** (601.2f) at the first activation (`Game::cast_lock`): a sacrificed artifact or creature no
//!   longer changes it.
//! * **Every option leaves the payment completable** (601.2h: a cost is paid whole; `cost_order::completing`): the
//!   step's options and every decision of an ability it activates are searched (`Game::payment_completes`) down to
//!   the step, where the search asks the payment's castability (`Game::can_pay_spell`) after any further abilities
//!   that may put cards into the caster's graveyard (the only ones that can make a payment completable that wasn't:
//!   delve's and the exile's cards; any other ability's mana the payment's own sources make, ENGINE.md 231.4).
//! * **One collapse** (ENGINE.md 231.3, the proof): a permanent's own "{T}: add <fixed mana>" ability, nothing else in
//!   its cost or effect, is not offered when activating it now and activating it with the priority the caster
//!   receives right after the cast reach the same states (`Game::cast_mana_collapsed`): nothing between reads or
//!   changes what it does.

use crate::db::{AbilityDef, AbilitySlot, ActivatedDef, EventKind, ManaProd, TrigPred};
use crate::decision::{act, Choice, DecisionKind, Opt};
use crate::flow::Task;
use crate::game::{Game, StackKind};
use crate::ids::{CardIdx, PlayerId, Zone};
use crate::mana::ManaCost;
use crate::pay::Src;

/// Every subset of `v` of `k` elements (in order; none when `k` > `v.len()`).
pub(crate) fn subsets(v: &[CardIdx], k: usize) -> Vec<Vec<CardIdx>> {
    if k == 0 {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for i in 0..v.len() {
        for mut rest in subsets(&v[i + 1..], k - 1) {
            rest.insert(0, v[i]);
            out.push(rest);
        }
    }
    out
}

/// The most values of X castability looks through for the least X whose total cost has mana (`feed_castable`,
/// `Game::first_x_with_mana`; ENGINE.md 254.2): each X is one more generic mana an {X}, so the scan ends as soon as X
/// passes what the cost's reductions take off - a count of objects. Past this it fails loudly.
const FEED_X_SCAN: u32 = 4096;

/// `Task::CastMana::after`'s mark of a decision of the payment search's step node (its answers' activations order
/// the next ones, ENGINE.md 231.4).
const SEARCH_ORDER: u32 = 1 << 31;

/// `Task::CastMana::after`'s mark of an activation the payment search made from one of its own step nodes (ordered or
/// not), not the option of the game's decision the search starts from: the sacrifice such an activation chooses may
/// activate the permanent's own mana ability first (`Game::search_pretaps`, ENGINE.md 249.1) - the game's own
/// sacrifice decision offers no such thing, so its player taps the permanent in the step before.
const SEARCH_NODE: u32 = 1 << 30;

/// The card index of `Task::CastMana::after` (its raw index + 1; 0: none).
const SEARCH_IDX: u32 = !(SEARCH_ORDER | SEARCH_NODE);

thread_local! {
    static SEARCH_COLLAPSE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// A test hook (ENGINE.md 247.1; per thread): with `false` the payment search's 601.2g step explores every order of the
/// feeding abilities it activates and chooses the types of their mana as each is made (no `Game::pool_wild`) - the
/// search without 231.4's order and 247.1's collapses, whose answers the collapsed search's are compared with.
#[doc(hidden)]
pub fn set_payment_search_collapse(on: bool) {
    SEARCH_COLLAPSE.with(|c| c.set(on));
}

/// The payment search's collapses on (`set_payment_search_collapse`; always, but in that comparison).
pub(crate) fn search_collapse() -> bool {
    SEARCH_COLLAPSE.with(|c| c.get())
}

/// What the collapse of a pure mana ability reads once per step (`Game::cast_mana_collapsed`).
struct Collapse {
    /// The checks that do not depend on the ability's permanent: the caster receives priority right after the cast,
    /// nothing reacts to a permanent becoming tapped, and no triggered ability that may be put on the stack before
    /// that priority reads whether a permanent is tapped.
    global: bool,
    /// What the rest of the cast may change (`Game::cast_rest_reach`), read once a permanent is asked about.
    reach: Option<crate::cost_order::RestReach>,
}

impl Game {
    /// The total cost locked for stack item `id` (CR 601.2f) while its mana abilities were activated (601.2g).
    pub(crate) fn locked_cost(&self, id: u32) -> Option<ManaCost> {
        if self.cast_lock.is_empty() {
            return None;
        }
        self.cast_lock.iter().find(|x| x.0 == id).map(|x| x.1)
    }

    /// The payment search's floor for a decision of the 601.2g step (`cost_order::completing_floor`): the step's own
    /// options (it is pushed at the agenda's length) and, while an ability it activates is paid and resolved, every
    /// decision above it (the step's task waiting under them). `None` for any other decision.
    pub(crate) fn cast_mana_floor(&self, task: &Task) -> Option<(usize, PlayerId)> {
        if let Task::CastMana { id, .. } = task {
            return self.item_index(*id).map(|i| (self.agenda.len(), self.stack[i].controller));
        }
        if self.cast_lock.is_empty() {
            return None;
        }
        let at = self.agenda.iter().rposition(|t| matches!(t, Task::CastMana { .. }))?;
        let Task::CastMana { id, .. } = self.agenda[at] else { unreachable!("the step's task") };
        self.item_index(id).map(|i| (at, self.stack[i].controller))
    }

    /// Is spell `card` (cast or about to be) still before its 601.2g step's end: not on the stack (castability, CR
    /// 601.2: the step comes), or on it with the step's task waiting (the announcements, the step's decisions)?
    /// Castability's delve then counts the cards abilities activated in the step may put into the graveyard
    /// (`Game::delve_classes`); after it, delve's own sources only (ENGINE.md 231.4).
    pub(crate) fn before_cast_mana(&self, card: CardIdx) -> bool {
        if self.objs[card.i()].zone != Zone::Stack {
            return true;
        }
        self.agenda.iter().any(|t| match t {
            Task::CastMana { id, .. } => self.item_index(*id).is_some_and(|i| self.stack[i].kind == StackKind::Spell { card }),
            _ => false,
        })
    }

    /// `Task::CastMana` (CR 601.2g): the caster of spell `id` activates mana abilities, one at a time, its total cost
    /// determined; `PASS` pays it. A permanent is picked by its own id (`MY_PERM`) and which of its abilities next when
    /// it has several (`ChooseMode`, `NUMBER` + k); a card in hand by its ability's id (`HAND_ABILITY`). Not asked when
    /// the total cost has no mana (601.2g: "if the total cost includes a mana payment") or nothing may be activated
    /// but `PASS`. In the payment search (`Game::oracle`) it asks only the abilities that may feed the graveyard a
    /// payment reads, and `PASS` asks the payment's castability.
    pub(crate) fn cast_mana(&mut self, id: u32, card: Option<CardIdx>, again: bool, after: u32, sac: Option<CardIdx>) {
        let Some(pos) = self.item_index(id) else { return };
        let StackKind::Spell { card: spell } = self.stack[pos].kind else { return };
        let p = self.stack[pos].controller;
        if !again && self.answer.is_none() && self.total_mana(spell, &self.stack[pos]).is_zero() {
            // (No step: in the search, whether the payment can be completed as it is - castability's question,
            // `feed_castable`, for a spell of no mana: an escape of X = 0.)
            if self.oracle && !self.cast_mana_pass_ok(id) {
                self.oracle_dead = true;
            }
            return;
        }
        // (In the payment search only the feeding abilities castability doesn't count are offered, beside "the rest
        // completes" (`YES`, `cast_mana_open_ok`); an answer, or the question of a permanent's ability, reads them all:
        // the option it searches from may be any.)
        let sources = self.cast_mana_sources(id, p, spell, self.oracle && self.answer.is_none() && card.is_none());
        let slots_of = |c: CardIdx| sources.iter().find(|(x, _)| *x == c).map(|(_, v)| v.clone()).unwrap_or_default();
        match self.answer.take() {
            Some(Choice::Pass) => {
                if self.oracle && !self.wild_any(p, id, &|g: &Game| g.cast_mana_pass_ok(id)) {
                    self.oracle_dead = true;
                }
            }
            // (The search's leaf: the step goes on with the abilities castability counts, then the payment.)
            Some(Choice::Yes) if self.oracle => {
                if !self.wild_any(p, id, &|g: &Game| g.cast_mana_open_ok(id)) {
                    self.oracle_dead = true;
                }
            }
            Some(Choice::Card(c)) => {
                let slots = slots_of(c);
                if slots.len() == 1 {
                    self.cast_mana_run(id, p, c, slots[0], after, sac);
                } else {
                    let opts = (0..slots.len()).map(|k| Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) }).collect();
                    self.ask(Task::CastMana { id, card: Some(c), again, after, sac }, p, DecisionKind::ChooseMode, opts);
                }
            }
            Some(Choice::Number(k)) => {
                let c = card.expect("the permanent picked");
                let slot = slots_of(c)[k as usize];
                self.cast_mana_run(id, p, c, slot, after, sac);
            }
            Some(Choice::Ability(c, slot)) => self.cast_mana_run(id, p, c, slot, after, sac),
            Some(other) => unreachable!("CastMana answer {other:?}"),
            // (A refreshed decision, ENGINE.md 10: the permanent's question again.)
            None if card.is_some() => {
                let slots = slots_of(card.expect("the permanent"));
                let opts = (0..slots.len()).map(|k| Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) }).collect();
                self.ask(Task::CastMana { id, card, again, after, sac }, p, DecisionKind::ChooseMode, opts);
            }
            None => {
                if self.oracle {
                    // The search (ENGINE.md 231.4): each feeding ability castability doesn't count, or the leaf.
                    if sources.is_empty() {
                        if !self.wild_any(p, id, &|g: &Game| g.cast_mana_open_ok(id)) {
                            self.oracle_dead = true;
                        }
                        return;
                    }
                    // (A feeding ability may pay its cost with the pool: the types of its mana chosen first, each
                    // combination once - when one offered has a mana cost to pay; else nothing before the leaf reads
                    // the pool's types, ENGINE.md 247.1.)
                    if self.wild_total(p) > 0 && (self.feeders_pay_mana(p, &sources) || !search_collapse()) {
                        let prods = self.wild_combos(p);
                        self.pool_wild[p as usize] = [0; 64];
                        self.agenda.push(Task::CastMana { id, card: None, again, after, sac });
                        self.agenda.push(Task::ManaNowPick { p, prods, only: 0, page: crate::decision::Page::FIRST });
                        return;
                    }
                    // The feeding abilities in increasing order of their card, then of the permanent each sacrifices (each
                    // set of them once, not each order) when their activations commute for the search's question
                    // (`feeders_commute`, ENGINE.md 231.4, 247.1); else every order, and no order carried on from this
                    // node (its activations mark nothing).
                    // (A permanent a feeding ability may sacrifice whose own mana ability does not make the same
                    // mana whenever it is activated: that ability at any time - the node's activations in every
                    // order; ENGINE.md 249.1.)
                    let loose = self.search_loose_taps(id, p, spell, &sources);
                    let ordered = loose.is_empty() && search_collapse() && self.feeders_commute(id, p, spell);
                    let (after, sac) = if ordered { (after, sac) } else { (0, None) };
                    let mut opts: Vec<Opt> = sources
                        .iter()
                        .filter(|(c, _)| !ordered || c.get() + 1 >= after & SEARCH_IDX)
                        .map(|(c, slots)| match slots[0] {
                            AbilitySlot::Hand(_) => Opt { action: self.ability_action(p, *c, slots[0]), choice: Choice::Ability(*c, slots[0]) },
                            _ => Opt { action: self.perm_action(p, *c), choice: Choice::Card(*c) },
                        })
                        .collect();
                    for &(c, slot) in &loose {
                        opts.push(Opt { action: self.ability_action(p, c, slot), choice: Choice::Ability(c, slot) });
                    }
                    opts.push(Opt { action: act::YES, choice: Choice::Yes });
                    let after = if ordered { (after & SEARCH_IDX) | SEARCH_ORDER | SEARCH_NODE } else { SEARCH_NODE };
                    self.ask_completed(Task::CastMana { id, card: None, again, after, sac }, p, DecisionKind::CastMana, opts);
                    return;
                }
                if sources.is_empty() {
                    // (Nothing to activate: the cost is paid.)
                    return;
                }
                let mut opts: Vec<Opt> = sources
                    .iter()
                    .map(|(c, slots)| match slots[0] {
                        AbilitySlot::Hand(_) => Opt { action: self.ability_action(p, *c, slots[0]), choice: Choice::Ability(*c, slots[0]) },
                        _ => Opt { action: self.perm_action(p, *c), choice: Choice::Card(*c) },
                    })
                    .collect();
                opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                let task = Task::CastMana { id, card: None, again, after, sac };
                // (The options that leave the payment completable, once; only `PASS`: no decision.)
                let opts = self.completing(&task, opts);
                if !self.oracle && opts.iter().all(|o| o.choice == Choice::Pass) {
                    return;
                }
                self.ask_completed(task, p, DecisionKind::CastMana, opts);
            }
        }
    }

    /// Activate source `slot` of `c` in spell `id`'s 601.2g step: its total cost locked first (601.2f), the step asked
    /// again after the ability's choices and costs (no state-based actions, no triggered ability put on the stack: no
    /// player receives priority while a spell is cast, CR 601.2, 117.5).
    fn cast_mana_run(&mut self, id: u32, p: PlayerId, c: CardIdx, slot: AbilitySlot, after: u32, sac: Option<CardIdx>) {
        if self.locked_cost(id).is_none() {
            let pos = self.item_index(id).expect("the spell being cast");
            let StackKind::Spell { card } = self.stack[pos].kind else { unreachable!("a spell") };
            let cost = self.total_mana(card, &self.stack[pos]);
            self.cast_lock.push((id, cost));
        }
        // (In the payment search: an ability that removes its own permanent when the spell's cost sacrifices
        // permanents and, without this one, has too few - a dead end before any of the ability's own cost is chosen,
        // ENGINE.md 254.1.)
        if self.oracle && self.takes_the_costs_sacrifice(id, p, c, slot) {
            self.oracle_dead = true;
            return;
        }
        // (Activated from an ordered node of the search: the next ones from this card on, ENGINE.md 231.4; this card's
        // next sacrifice after the last one its activations made, kept across those that sacrifice nothing, 247.1.)
        let ordered = after & SEARCH_ORDER != 0;
        let sac = if ordered && after & SEARCH_IDX == c.get() + 1 { sac } else { None };
        let after = if ordered { (c.get() + 1) | SEARCH_ORDER } else { 0 } | (after & SEARCH_NODE);
        self.agenda.push(Task::CastMana { id, card: None, again: true, after, sac });
        if slot == crate::pay::SAC_FOR {
            // A granted "sacrifice this: add <mana>" (Rain of Filth).
            let mask = self.sac_mana_of(c);
            self.activate_sac_for(Src::of(c, slot), None);
            let prods: Vec<[u8; 6]> = (0..6).filter(|&t| mask & (1 << t) != 0).map(|t| std::array::from_fn(|i| (i == t) as u8)).collect();
            self.agenda.push(Task::ManaNowPick { p, prods, only: 0, page: crate::decision::Page::FIRST });
        } else {
            self.begin_activate(p, c, slot);
        }
    }

    /// The mana abilities of permanent `c` the payment search may activate right before a feeding ability of the
    /// 601.2g step sacrifices `c` (ENGINE.md 249.1; CR 601.2g: the player activates mana abilities in any order, so a
    /// land may be tapped for mana and then sacrificed to Squandered Resources - two mana and a card, where the
    /// payment after the step has the card but no land to tap): those the step itself offers for `c`
    /// (`cast_mana_sources`: may be activated now, not left to the priority after the cast) that leave `c` on the
    /// battlefield. Asked while that feeding ability's sacrifice is chosen (the step's task waiting under it); none
    /// outside the search's step.
    pub(crate) fn search_pretaps(&self, c: CardIdx) -> Vec<AbilitySlot> {
        if !self.oracle {
            return Vec::new();
        }
        let Some(Task::CastMana { id, card: None, after, .. }) = self.agenda.last() else { return Vec::new() };
        if after & SEARCH_NODE == 0 {
            return Vec::new();
        }
        let Some(pos) = self.item_index(*id) else { return Vec::new() };
        let StackKind::Spell { card: spell } = self.stack[pos].kind else { return Vec::new() };
        let p = self.stack[pos].controller;
        self.pretaps_among(&self.cast_mana_sources(*id, p, spell, false), c)
    }

    /// `search_pretaps` from the step's sources `all` (every ability the step offers).
    fn pretaps_among(&self, all: &[(CardIdx, Vec<AbilitySlot>)], c: CardIdx) -> Vec<AbilitySlot> {
        let Some((_, slots)) = all.iter().find(|(x, _)| *x == c) else { return Vec::new() };
        slots
            .iter()
            .copied()
            .filter(|&s| match s {
                AbilitySlot::Activated(_) if s != crate::pay::SAC_FOR => {
                    let ad = self.src_ability(c, s);
                    let k = &ad.cost;
                    !(k.sac_self || k.exile_self) && k.bounce.is_none() && ad.mana().is_some_and(|m| m.sac_if_no.is_none())
                }
                _ => false,
            })
            .collect()
    }

    /// The mana abilities the payment search's step node offers on their own, at any time (ENGINE.md 249.1): those of a
    /// permanent a feeding ability the node offers may sacrifice (`search_pretaps`) which "right before the sacrifice"
    /// does not cover - an ability that is not a plain "{T}: add <fixed mana>" with nothing added by its tap
    /// (`plain_tap_mana`: what it makes, or whether it may be activated, can depend on when - Tolarian Academy's
    /// count before another artifact is sacrificed), or any of them when a mana ability's sacrifice or return cost
    /// reads whether a permanent is tapped (tapped earlier, it could be chosen or not). For a plain one the time
    /// changes nothing but that the permanent is tapped, which until its sacrifice only takes options away: activated
    /// right before the sacrifice it reaches every state an earlier activation reaches, or one with more left.
    fn search_loose_taps(&self, id: u32, p: PlayerId, spell: CardIdx, sources: &[(CardIdx, Vec<AbilitySlot>)]) -> Vec<(CardIdx, AbilitySlot)> {
        let mut cands: Vec<CardIdx> = Vec::new();
        for (fc, slots) in sources {
            for &s in slots {
                if !matches!(s, AbilitySlot::Activated(_) | AbilitySlot::Hand(_)) || s == crate::pay::SAC_FOR {
                    continue;
                }
                if let Some(sc) = &self.src_ability(*fc, s).cost.sacrifice {
                    for x in self.sacrifice_candidates(p, *fc, sc) {
                        if !cands.contains(&x) {
                            cands.push(x);
                        }
                    }
                }
            }
        }
        if cands.is_empty() {
            return Vec::new();
        }
        let reads_tapped = |ad: &ActivatedDef| ad.mana().is_some() && ad.cost.sacrifice.iter().chain(ad.cost.bounce.iter()).any(|s| crate::cost_order::filter_reads_tapped(&s.filter));
        let any_reads = self.permanents_of(p).any(|c| {
            self.abilities(c).activated.iter().any(reads_tapped) || self.granted_activated(c).iter().any(|g| reads_tapped(self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot))))
        }) || self.players[p as usize].hand.iter().any(|&c| self.def_of(c).hand_abilities.iter().any(reads_tapped));
        let all = self.cast_mana_sources(id, p, spell, false);
        let mut out = Vec::new();
        cands.sort_unstable();
        for x in cands {
            for s in self.pretaps_among(&all, x) {
                if any_reads || !self.plain_tap_mana(x, self.src_ability(x, s)) {
                    out.push((x, s));
                }
            }
        }
        out
    }

    /// Is permanent `c`'s mana ability `ad` a plain "{T}: add <fixed mana>": its cost {T} alone, a fixed production
    /// (what it makes reads nothing of the game), no damage, life, sacrifice or condition, and nothing added by its tap
    /// ("whenever you tap ... for mana")? (The collapse's checks 1 and 2 of the ability itself, `cast_mana_collapsed`.)
    fn plain_tap_mana(&self, c: CardIdx, ad: &ActivatedDef) -> bool {
        let Some(m) = ad.mana() else { return false };
        let k = &ad.cost;
        let tap_only = k.tap
            && k.mana.is_zero()
            && !ad.x
            && k.life == 0
            && !(k.sac_self || k.exile_self || k.discard_self || k.discard_hand || k.exert || k.waterbend)
            && k.sacrifice.is_none()
            && k.bounce.is_none()
            && k.discard == 0
            && k.discard_also.is_none()
            && k.exile_from_hand.is_none()
            && k.exile_graveyard == 0
            && k.remove_counters.is_none()
            && k.remove_counter_from.is_none()
            && k.tap_untapped.is_none()
            && k.tap_x.is_none()
            && k.crew == 0;
        let plain = ad.special.is_none() && ad.only_if.is_none() && !ad.your_turn && ad.loyalty.is_none() && !ad.sorcery && !ad.instant_only;
        let fixed = matches!(
            m.prod,
            ManaProd::One(_) | ManaProd::Fixed(_) | ManaProd::SameType { .. } | ManaProd::Combo { .. } | ManaProd::OneOf(_) | ManaProd::Chosen | ManaProd::ChosenN(_)
        );
        tap_only && plain && fixed && m.damage_to_you == 0 && m.sac_if_no.is_none() && m.opp_life == 0 && self.tap_bonus_wide(c, true) == [0; 6]
    }

    /// Would activating mana ability `slot` of permanent `c` in spell `id`'s 601.2g step leave the spell's cost fewer
    /// permanents than its "sacrifice n <permanents>" needs (ENGINE.md 254.1)? The ability's cost removes `c` itself
    /// (a sacrifice or exile of its source, Rain of Filth's granted slot), `c` is one the spell's cost may sacrifice,
    /// and the others are fewer than n. No mana ability puts a permanent onto the battlefield (a mana ability's
    /// effect adds mana, CR 605.1a; the IR's `ManaDef` has no such part), so from then on the payment can't be
    /// completed whatever the ability's mana cost is paid with: the search's copy is a dead end at once, where it
    /// used to walk every way to pay that cost first - Tinker with Wizard's Rockets its only artifact, every set of
    /// lands for each {X} (the fuzz steward's 988792dc2dde).
    fn takes_the_costs_sacrifice(&self, id: u32, p: PlayerId, c: CardIdx, slot: AbilitySlot) -> bool {
        let Some(pos) = self.item_index(id) else { return false };
        let StackKind::Spell { card: spell } = self.stack[pos].kind else { return false };
        let removes = slot == crate::pay::SAC_FOR || {
            let k = &self.src_ability(c, slot).cost;
            k.sac_self || k.exile_self
        };
        if !removes || self.objs[c.i()].zone != Zone::Battlefield {
            return false;
        }
        let Some(rest) = self.spell_rest(spell, &self.stack[pos]) else { return false };
        let Some(s) = &rest.sacrifice else { return false };
        let cands = self.sacrifice_candidates(p, spell, s);
        cands.contains(&c) && cands.len() <= s.n as usize
    }

    /// The payment search's bound on the permanent the next activation of card `c`'s ability in the 601.2g step
    /// sacrifices (ENGINE.md 247.1): when the step's node it was activated from is ordered (`SEARCH_ORDER`) and that
    /// node's last activations were `c`'s, the last permanent they sacrificed - the next one is a later card. Read from
    /// the step's task waiting under the activation (the topmost `Task::CastMana`).
    pub(crate) fn search_sac_floor(&self, c: CardIdx) -> Option<CardIdx> {
        match self.agenda.iter().rev().find(|t| matches!(t, Task::CastMana { .. }))? {
            Task::CastMana { card: None, again: true, after, sac, .. } if after & SEARCH_ORDER != 0 && after & SEARCH_IDX == c.get() + 1 => *sac,
            _ => None,
        }
    }

    /// Record in the step's task waiting under it that the activation of card `c`'s ability from an ordered node of the
    /// payment search sacrificed `x` (`search_sac_floor`; ENGINE.md 247.1).
    pub(crate) fn search_sac_record(&mut self, c: CardIdx, x: CardIdx) {
        if let Some(Task::CastMana { card: None, again: true, after, sac, .. }) = self.agenda.iter_mut().rev().find(|t| matches!(t, Task::CastMana { .. })) {
            if *after & SEARCH_ORDER != 0 && *after & SEARCH_IDX == c.get() + 1 {
                *sac = Some(x);
            }
        }
    }

    /// Do the activations of the feeding abilities a node of the payment search of spell `id`'s 601.2g step may make,
    /// now or later, commute for the search's question (ENGINE.md 231.4, 247.1)? Then the search activates them in
    /// increasing order of their card and, for one card's, of the permanent each sacrifices: each set once, not each
    /// order. They commute when no activation can change what another may do but by taking objects (a permanent
    /// tapped or sacrificed, a card discarded: each object one activation's), so in any order each has the same choices
    /// and they reach states equal but for the graveyard's order and the waiting triggers' order, which the question
    /// (can the payment be completed: delve's and the exile's cards are sets, the triggers wait) never reads. Over
    /// everything the rest of the cast may change (`cast_rest_reach`, a superset of every activation's writes, so the
    /// answer holds at every later node too):
    /// * no ability has a condition ("only if": another activation could make it true or false) or a life cost (a
    ///   payable life cost can become unpayable after another's life or damage, CR 119.4);
    /// * no permanent's types or abilities may change (`RestReach::chars`: a feeder's own abilities, what its
    ///   sacrifice's filter reads, what a sacrificed land could produce) and no lock on activating may leave;
    /// * each sacrifice, return or tap cost's filter reads nothing else that may change (`filter_settled`);
    /// * each production reads nothing that may change (`prod_settled`) - for "one mana of any type the sacrificed land
    ///   could produce" (Squandered Resources, CR 106.7) the productions of every land it may sacrifice - and an
    ///   ability with {T} adds no bonus a leaving permanent gives ("whenever you tap ... for mana").
    /// A mana cost one activation pays with another's mana is paid in the other order by activating that ability
    /// within its own payment (CR 605.3a), as 231.4 argues.
    fn feeders_commute(&self, id: u32, p: PlayerId, spell: CardIdx) -> bool {
        let Some(pos) = self.item_index(id) else { return false };
        // (Every feeding ability the search may activate from here on, whether it may be activated now or not - one whose
        // cost another's mana pays later, Chromatic Star's {1}: a superset of every later node's.)
        let exile = self.spell_rest(spell, &self.stack[pos]).is_some_and(|r| r.exile_graveyard > 0);
        let (delve, no_mana) = (self.def_of(spell).delve, self.def_of(spell).casting.no_mana);
        let gap = |ad: &ActivatedDef, slot: AbilitySlot| ad.mana().is_some() && !ad.instant_only && Self::gap_feeder(delve, no_mana, exile, ad, slot);
        let mut ads: Vec<(CardIdx, &ActivatedDef)> = Vec::new();
        for c in self.permanents_of(p) {
            for (i, ad) in self.abilities(c).activated.iter().enumerate() {
                if gap(ad, AbilitySlot::Activated(i as u8)) {
                    ads.push((c, ad));
                }
            }
            for g in self.granted_activated(c) {
                let ad = self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot));
                if gap(ad, AbilitySlot::Activated(g.slot)) {
                    ads.push((c, ad));
                }
            }
        }
        for &c in &self.players[p as usize].hand {
            for (i, ad) in self.def_of(c).hand_abilities.iter().enumerate() {
                if gap(ad, AbilitySlot::Hand(i as u8)) {
                    ads.push((c, ad));
                }
            }
        }
        if ads.iter().any(|(_, ad)| ad.only_if.is_some() || ad.cost.life > 0) {
            return false;
        }
        let reach = self.cast_rest_reach(p, spell, &self.stack[pos]);
        if reach.chars || reach.leave.iter().any(|&x| self.abilities(x).locks_activated != 0) {
            return false;
        }
        let bonus_leaves = || reach.leave.iter().any(|&x| !self.abilities(x).extra_mana_on_tap.is_empty() || self.abilities(x).extra_mana_creature != [0; 6]);
        for &(c, ad) in &ads {
            let k = &ad.cost;
            if k.sacrifice.iter().chain(k.bounce.iter()).chain(k.tap_untapped.iter()).any(|s| !crate::cost_order::filter_settled(&s.filter, reach.unsettled)) {
                return false;
            }
            if k.tap && bonus_leaves() {
                return false;
            }
            let Some(m) = ad.mana() else { continue };
            if matches!(m.prod, ManaProd::SacrificedLand) {
                // (What each land it may sacrifice could produce, read as it is sacrificed: CR 106.7.)
                let Some(s) = &k.sacrifice else { return false };
                if !self.sacrifice_candidates(p, c, s).into_iter().all(|x| self.mana_prods_settled(p, x, &reach)) {
                    return false;
                }
            } else if !self.prod_settled(p, &m.prod, c, &reach) {
                return false;
            }
        }
        true
    }

    /// Does every production of permanent `x`'s mana abilities (its own and those granted to it, as `could_produce`
    /// reads them) read nothing the rest of the cast may change (`prod_settled`)?
    fn mana_prods_settled(&self, p: PlayerId, x: CardIdx, reach: &crate::cost_order::RestReach) -> bool {
        let granted = if self.grants_activated_now() { self.granted_activated(x) } else { Vec::new() };
        self.abilities(x)
            .activated
            .iter()
            .chain(granted.iter().map(|g| self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot))))
            .filter_map(|a| a.mana())
            .all(|m| self.prod_settled(p, &m.prod, x, reach))
    }

    /// Does production `prod` of source `src` (`pay::productions`) read nothing the rest of the cast may change
    /// (`reach`)? Fixed types and amounts, or what the source alone keeps (its chosen colour or type, its linked cards,
    /// its counters unless something may remove some); a count of `p`'s permanents (Tolarian Academy's artifacts) when
    /// none that may leave matches its filter and the filter reads nothing else that may change. Not: the colours among
    /// permanents, what lands could produce (Reflecting Pool), a condition, another sacrificed land's (exhaustive: a new
    /// production says).
    fn prod_settled(&self, p: PlayerId, prod: &ManaProd, src: CardIdx, reach: &crate::cost_order::RestReach) -> bool {
        // (A land's production under a damping replacement that may leave: ENGINE.md 270.3.)
        if self.damping_may_leave(src, reach) {
            return false;
        }
        match prod {
            ManaProd::One(_)
            | ManaProd::Fixed(_)
            | ManaProd::SameType { .. }
            | ManaProd::Combo { .. }
            | ManaProd::ComboX { .. }
            | ManaProd::OneOf(_)
            | ManaProd::Chosen
            | ManaProd::ChosenN(_)
            | ManaProd::Linked => true,
            ManaProd::IfCounter { .. } | ManaProd::SameTypeCounters { .. } => !reach.counters.contains(&src),
            ManaProd::PerPermanent { filter, .. } => {
                let ctx = crate::cast::Ctx { controller: p, source: Some(self.obj_ref(src)) };
                crate::cost_order::filter_settled(filter, reach.unsettled) && !reach.leave.iter().any(|&x| self.card_matches(filter, x, &ctx))
            }
            ManaProd::ColorAmong(_) | ManaProd::LandsCouldProduce | ManaProd::IfElse { .. } | ManaProd::SacrificedLand => false,
        }
    }

    /// The mana abilities `p` may activate in spell `id`'s 601.2g step (CR 605.3a: "whenever they are asked to pay a
    /// cost that includes a mana payment"), as `ActivateMana`'s: for each permanent with some, in canonical order, its
    /// slots (its own abilities, those other permanents grant it, a granted "sacrifice this: add <mana>"); then each
    /// card in hand with one, one per definition (the card a hand slot takes, ENGINE.md 147.6). Not an "activate only
    /// as an instant" ability (Lion's Eye Diamond: no player has priority, ruling 2004-10-04), not one the collapse
    /// leaves to the priority after the cast (`cast_mana_collapsed`). In the payment search (`feed_only`) only those
    /// that may put a card into `p`'s graveyard which the payment reads and its castability doesn't count
    /// (`gap_feeder`, ENGINE.md 231.4).
    /// The abilities of permanent `c` the 601.2g step of spell item `id` asks about (`ChooseMode`,
    /// `NUMBER` + k: the k-th; layout v8's `pay_options` tokens, ENGINE.md 236).
    pub(crate) fn cast_mana_slots(&self, id: u32, c: CardIdx) -> Vec<AbilitySlot> {
        let Some(pos) = self.item_index(id) else { return Vec::new() };
        let StackKind::Spell { card: spell } = self.stack[pos].kind else { return Vec::new() };
        let p = self.stack[pos].controller;
        self.cast_mana_sources(id, p, spell, false).into_iter().find(|(x, _)| *x == c).map(|(_, v)| v).unwrap_or_default()
    }

    fn cast_mana_sources(&self, id: u32, p: PlayerId, spell: CardIdx, feed_only: bool) -> Vec<(CardIdx, Vec<AbilitySlot>)> {
        let mut out: Vec<(CardIdx, Vec<AbilitySlot>)> = Vec::new();
        let mut reads = (false, false, false);
        if feed_only {
            let Some(pos) = self.item_index(id) else { return out };
            if !self.payment_reads_graveyard(spell, &self.stack[pos]) {
                return out;
            }
            let exile = self.spell_rest(spell, &self.stack[pos]).is_some_and(|r| r.exile_graveyard > 0);
            reads = (self.def_of(spell).delve, self.def_of(spell).casting.no_mana, exile);
            // (The graveyard already holds the cards the cost exiles and nothing else of the payment reads it: no
            // feeding ability can make the payment completable that isn't - the leaf alone, ENGINE.md 247.1.)
            if search_collapse() && self.graveyard_fed(p, spell, &self.stack[pos]) {
                return out;
            }
        }
        let gap = |ad: &ActivatedDef, slot: AbilitySlot, _own: bool| Self::gap_feeder(reads.0, reads.1, reads.2, ad, slot);
        let classes = self.mana_classes(p, None);
        let locks = self.activation_locks();
        let rain = self.seen & crate::game::SEEN_SAC_MANA != 0 && self.effects.iter().any(|e| matches!(e.m, crate::db::Mod::GainSacMana(_)));
        let mut collapse: Option<Collapse> = None;
        for c in self.permanents_of(p) {
            let mut slots = Vec::new();
            let d = self.abilities(c);
            for (i, ad) in d.activated.iter().enumerate() {
                if ad.mana().is_none() || ad.instant_only {
                    continue;
                }
                if (d.latent > 0 && !self.has_activated(c, i)) || (ad.exhaust && self.exhausted(c, i as u8)) {
                    continue;
                }
                if feed_only && !gap(ad, AbilitySlot::Activated(i as u8), true) {
                    continue;
                }
                if !self.mana_ability_now(p, c, ad, &classes, false, locks) {
                    continue;
                }
                if !feed_only && self.cast_mana_collapsed(&mut collapse, id, p, spell, c, ad) {
                    continue;
                }
                slots.push(AbilitySlot::Activated(i as u8));
            }
            let own = self.own_ability_slots(c);
            for (j, g) in self.granted_activated(c).into_iter().enumerate() {
                let ad = self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot));
                if ad.mana().is_none() || ad.instant_only || (feed_only && !gap(ad, AbilitySlot::Activated(g.slot), false)) {
                    continue;
                }
                if self.mana_ability_now(p, c, ad, &classes, false, locks) {
                    slots.push(AbilitySlot::Activated((own + j) as u8));
                }
            }
            // (Castability counts it for delve, a sacrifice slot; not for an exile.)
            if rain && self.sac_mana_of(c) != 0 && !(locks != 0 && self.types_of(c) & locks != 0) && (!feed_only || reads.2) {
                slots.push(crate::pay::SAC_FOR);
            }
            if !slots.is_empty() {
                out.push((c, slots));
            }
        }
        if self.players[p as usize].hand.iter().any(|&c| self.hand_mana_source(c)) {
            let mut defs = Vec::new();
            for c in self.hand_slot_order_in(p) {
                let def = self.objs[c.i()].def;
                if defs.contains(&def) || !self.hand_mana_source(c) {
                    continue;
                }
                let slots: Vec<AbilitySlot> = self
                    .def_of(c)
                    .hand_abilities
                    .iter()
                    .enumerate()
                    .filter(|(i, ad)| {
                        ad.mana().is_some()
                            && !ad.instant_only
                            && (!feed_only || gap(ad, AbilitySlot::Hand(*i as u8), true))
                            && self.mana_ability_now(p, c, ad, &classes, false, locks)
                    })
                    .map(|(i, _)| AbilitySlot::Hand(i as u8))
                    .collect();
                if !slots.is_empty() {
                    defs.push(def);
                    out.push((c, slots));
                }
            }
        }
        out
    }

    /// May activating mana ability `ad` (at `slot`) put a card into its controller's graveyard (a sacrifice: of its
    /// source, of another permanent, Gemstone Mine's at its last counter, Rain of Filth's granted one; a discard)?
    /// Only such abilities can make a payment that reads the graveyard (delve, an exile from the graveyard)
    /// completable that wasn't (ENGINE.md 231.4).
    fn cast_mana_feeder(ad: &ActivatedDef, slot: AbilitySlot) -> bool {
        let k = &ad.cost;
        slot == crate::pay::SAC_FOR
            || k.sac_self
            || k.sacrifice.is_some()
            || k.discard > 0
            || k.discard_also.is_some()
            || k.discard_hand
            || k.discard_self
            || ad.mana().is_some_and(|m| m.sac_if_no.is_some())
    }

    /// Is mana ability `ad` (at `slot`) one that may put a card into its
    /// controller's graveyard (`cast_mana_feeder`) for a payment that reads it - `delve`, `exile` ("exile n cards from
    /// your graveyard"), of a spell of no mana (`no_mana`) or not - which that payment's castability does not count
    /// (ENGINE.md 231.4)? Castability counts (`delve_classes`, `no_mana_feeders`, `cost_payable_with`'s
    /// `delve_sources`): of a spell that spends mana, for delve an ability that sacrifices (its source or another
    /// permanent), for an exile one that sacrifices its source with no mana cost ("{X}" as 0); of a spell of no
    /// mana, for delve one that sacrifices with no mana cost, for an exile none. A feeder counted for neither part
    /// the payment reads is a gap.
    fn gap_feeder(delve: bool, no_mana: bool, exile: bool, ad: &ActivatedDef, slot: AbilitySlot) -> bool {
        if !Self::cast_mana_feeder(ad, slot) {
            return false;
        }
        let k = &ad.cost;
        let sacs = k.sac_self || k.sacrifice.is_some() || crate::pay::is_sac_slot(slot);
        let free = k.mana.is_zero();
        let for_delve = delve && if no_mana { sacs && free } else { sacs };
        let for_exile = exile && !no_mana && k.sac_self && free && !crate::pay::is_sac_slot(slot);
        // (Counted for every part the payment reads: no gap.)
        !((!delve || for_delve) && (!exile || for_exile))
    }

    /// Does spell `card`'s payment read its caster's graveyard: delve's cards (CR 702.66a), the cost's "exile n cards
    /// from your graveyard" (escape, 702.138a)?
    pub(crate) fn payment_reads_graveyard(&self, card: CardIdx, item: &crate::game::StackItem) -> bool {
        self.def_of(card).delve || self.spell_rest(card, item).is_some_and(|r| r.exile_graveyard > 0)
    }

    /// Can no card put into `p`'s graveyard from here on change whether the payment of spell `card` (`item`, in its
    /// 601.2g step) can be completed (ENGINE.md 247.1)? The payment reads the graveyard for delve's cards (CR 702.66a:
    /// each more card may pay one more generic mana - not settled here) and for its cost's "exile n cards from your
    /// graveyard" (702.138a), which reads only whether n cards the cost may exile are there: once they are
    /// (`exile_short` is 0; a card never leaves the graveyard in the step but as a mana ability's own cost), a further
    /// card changes nothing of it. And nothing else may read the graveyard: no mana ability `p` has (its permanents',
    /// those granted to them, its hand's) exiles cards from it as a cost, has a condition ("activate only if") or
    /// produces by a condition. A feeding ability's other effect, its mana, is the payment's own to make (the
    /// payment's castability counts every mana ability as a source: CR 601.2g-h, 605.3a; ENGINE.md 231.4), so the
    /// payment search's step node has nothing to activate: its answer is the payment's castability.
    pub(crate) fn graveyard_fed(&self, p: PlayerId, card: CardIdx, item: &crate::game::StackItem) -> bool {
        if self.def_of(card).delve {
            return false;
        }
        let Some(rest) = self.spell_rest(card, item) else { return false };
        if rest.exile_graveyard == 0 || self.exile_short(p, card, &rest) > 0 {
            return false;
        }
        let reads = |ad: &ActivatedDef| ad.mana().is_some_and(|m| ad.cost.exile_graveyard > 0 || ad.only_if.is_some() || matches!(m.prod, ManaProd::IfElse { .. }));
        let perms = self.permanents_of(p).any(|c| {
            self.abilities(c).activated.iter().any(reads) || self.granted_activated(c).iter().any(|g| reads(self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot))))
        });
        !perms && !self.players[p as usize].hand.iter().any(|&c| self.def_of(c).hand_abilities.iter().any(reads))
    }

    /// The delve fuel of a spell whose mana can't be spent (CR 113.6e) from the mana abilities its 601.2g step may
    /// activate (castability, `Game::delve_classes`; ENGINE.md 231.4): each `p`'s mana source that sacrifices its card
    /// (itself; a land for another's ability, Squandered Resources', Rain of Filth's) with no mana cost to pay (no
    /// mana is paid for such a spell's cost; "{X}" as 0), a class of the delve unit alone (`Class::delve`: no mana, the
    /// spell's cost takes none), its card's use whole (it can't then be tapped for convoke: sacrificed first, 601.2g
    /// before 601.2h). Only cards that reach `p`'s graveyard (`feeds_graveyard`).
    pub(crate) fn no_mana_feeders(&self, p: PlayerId) -> Vec<crate::pay::Class> {
        let mut out = Vec::new();
        for cl in self.mana_classes(p, None) {
            let sacs = cl.sac_self || cl.members.first().is_some_and(|s| crate::pay::is_sac_slot(s.slot));
            if !sacs || cl.need != 0 {
                continue;
            }
            let mut members = crate::pay::Members::new();
            for s in cl.members.iter() {
                if self.feeds_graveyard(p, s.card) {
                    members.push(*s);
                }
            }
            if members.is_empty() {
                continue;
            }
            out.push(crate::pay::Class {
                members,
                yld: crate::pay::Yield::Multi { prods: vec![[0; 6]], units: Some(Vec::new()) },
                delve: true,
                convert: false,
                only: 0,
                dmg: 0,
                res: crate::pay::TAP | crate::pay::SAC,
                ..cl
            });
        }
        out
    }

    /// Delve's question (CR 702.66a, 601.2h; `delve_rest_payable`) with the mana sources `used` delved (a Lotus Petal,
    /// Wizard's Rockets chosen in delve, `Mark::DelveLate`, or about to be): each is activated by its own ability as
    /// the payment begins (`PayMana::forced`) and its card exiled, so no other use of its card pays the rest - another
    /// permanent's ability tapping or sacrificing it (Urza, Lord High Artificer's "tap an untapped artifact you
    /// control"). The payment's sources (`mana_classes`, as `can_pay_for` reads them) less those other uses: its own
    /// ability stays a source (activated anyway, its mana is the payment's, used or floating). Before, the rest was
    /// asked with the other uses counted - castability and the payment disagreed (ENGINE.md 231: cube board 2213, Dig
    /// Through Time with Urza and Wizard's Rockets).
    pub(crate) fn delve_rest_payable_using(&self, p: PlayerId, card: CardIdx, cost: &ManaCost, allow: crate::doomsday_b::Allow, used: &[CardIdx]) -> bool {
        if used.is_empty() {
            return self.delve_rest_payable(p, card, cost, allow);
        }
        // (The payment's sources as `delve_rest_payable` reads them: a spell with convoke or improvise, its creatures and
        // artifacts too, ENGINE.md 229.5.)
        let def = self.def_of(card);
        let all = if def.improvise || def.casting.convoke {
            self.spell_pay_classes(p, None, if def.improvise { crate::db::types::ARTIFACT } else { 0 }, def.casting.convoke, allow)
        } else {
            self.mana_classes(p, None)
        };
        let classes: Vec<crate::pay::Class> = all
            .into_iter()
            .filter_map(|mut cl| {
                let own = crate::pay::delve_source(&cl);
                cl.members.retain(|m| own || !used.contains(&m.card));
                cl.actors.retain(|a| !used.contains(a));
                (!cl.members.is_empty() && !(cl.pool > 0 && cl.actors.is_empty())).then_some(cl)
            })
            .collect();
        self.can_pay_with(p, cost, &classes, &crate::pay::Keep { allow, ..Default::default() })
    }

    /// How much of the payment search's mana of no chosen type (`Game::pool_wild`) `p` has.
    pub(crate) fn wild_total(&self, p: PlayerId) -> u32 {
        self.pool_wild[p as usize].iter().map(|&n| n as u32).sum()
    }

    /// Does activating one of `sources` (the feeding abilities a node of the payment search offers) read the pool's
    /// mana by its types: a mana cost to pay, or an X announced as much as can be paid (ENGINE.md 247.1)? Nothing else of
    /// an activation does (its sacrifice, discard and tap costs and its production read no mana).
    fn feeders_pay_mana(&self, p: PlayerId, sources: &[(CardIdx, Vec<AbilitySlot>)]) -> bool {
        sources.iter().any(|(c, slots)| {
            slots.iter().any(|&s| match s {
                AbilitySlot::Activated(_) | AbilitySlot::Hand(_) => {
                    let ad = self.src_ability(*c, s);
                    ad.x || !self.act_mana(p, *c, ad).is_zero()
                }
                _ => false,
            })
        })
    }

    /// The combinations of the payment search's mana of no chosen type (`Game::pool_wild`) of `p`: each production of
    /// that much mana, each unit of a type of its mask, once.
    fn wild_combos(&self, p: PlayerId) -> Vec<[u8; 6]> {
        let mut combos: Vec<[u8; 6]> = vec![[0; 6]];
        for (mask, &n) in self.pool_wild[p as usize].iter().enumerate() {
            for _ in 0..n {
                let mut next: Vec<[u8; 6]> = Vec::new();
                for c in &combos {
                    for t in (0..6).filter(|&t| mask & (1 << t) != 0) {
                        let mut s = *c;
                        s[t] += 1;
                        if !next.contains(&s) {
                            next.push(s);
                        }
                    }
                }
                combos = next;
            }
        }
        combos
    }

    /// Does `check` (the payment's castability for spell `id`, a leaf of the search) hold for some choice of the types of
    /// the payment search's mana of no chosen type (`Game::pool_wild`)? A spell whose castability reads the pool once,
    /// through the class model (`can_pay_with`'s candidates, each such mana a unit of its mask's types, `add_pool`), is
    /// exact at once: a spell whose cost has no part besides its mana, or whose other parts' order is free with its mana
    /// (`Game::spell_rest_free`, ENGINE.md 247.1). Otherwise (a part whose order with the mana can matter, its
    /// castability a search of its own reading the pool's types; emerge's; teamwork's taps and mana) each combination is
    /// tried.
    fn wild_any(&self, p: PlayerId, id: u32, check: &dyn Fn(&Game) -> bool) -> bool {
        if self.wild_total(p) == 0 {
            return check(self);
        }
        let Some(pos) = self.item_index(id) else { return check(self) };
        let StackKind::Spell { card } = self.stack[pos].kind else { return check(self) };
        if self.spell_rest_free(card, &self.stack[pos]) {
            return check(self);
        }
        self.wild_combos(p).into_iter().any(|v| {
            let mut g = self.clone();
            g.pool_wild[p as usize] = [0; 64];
            g.add_mana(p, &v);
            check(&g)
        })
    }

    /// The search's leaf (ENGINE.md 231.4): can the payment of spell `id` be completed from here, the 601.2g step going
    /// on - its other mana abilities activated as the payment's castability counts them (`delve_classes` while the step
    /// is open, `before_cast_mana`), then the cost paid? (On a copy with the step's task waiting.)
    fn cast_mana_open_ok(&self, id: u32) -> bool {
        let mut g = self.clone();
        g.agenda.push(Task::CastMana { id, card: None, again: true, after: 0, sac: None });
        g.cast_mana_pass_ok(id)
    }

    /// The search's question at the end of the 601.2g step: can the payment of spell `id` from here (delve's cards,
    /// the cost's parts, the mana: CR 601.2h) be completed? The payment's castability (`can_pay_spell`, ENGINE.md
    /// 100.4.11) with the total cost locked; and emerge's permanent, chosen as that cost was determined (CR 702.119a,
    /// 601.2f), still on the battlefield to be sacrificed.
    fn cast_mana_pass_ok(&self, id: u32) -> bool {
        let Some(pos) = self.item_index(id) else { return true };
        let item = &self.stack[pos];
        let StackKind::Spell { card } = item.kind else { return true };
        if item.alt > 0 && self.item_alt(card, item).is_some_and(|(a, _)| a.emerge.is_some()) && !item.noted.first().is_some_and(|r| self.live(*r)) {
            return false;
        }
        let cost = self.total_mana(card, item);
        self.can_pay_spell(card, item, &cost)
    }

    /// The collapse (ENGINE.md 231.3): is permanent `c`'s own mana ability `ad` left out of spell `id`'s 601.2g step,
    /// activating it now and activating it with the priority `p` receives right after the cast reaching the same
    /// states? When:
    /// 1. its cost is {T} alone and it only adds mana of a fixed production (one of its types, fixed amounts: what it
    ///    makes reads nothing of the game), with no damage, no life, no sacrifice, no condition;
    /// 2. its tap adds nothing ("whenever you tap ... for mana") and no ability reacts to a permanent becoming tapped;
    /// 3. `p` receives priority right after the cast (CR 601.2i: it was cast with priority);
    /// 4. no triggered ability that may be put on the stack before that priority (the waiting ones, those of every
    ///    object that could trigger meanwhile) reads, as it is put on the stack, whether a permanent is tapped (its
    ///    trigger condition, its intervening "if", its targets and modes);
    /// 5. nothing the rest of the cast may do removes `c`, changes a permanent's types or abilities (a static ability's
    ///    source leaving, its condition), removes counters or changes a toughness (`cast_rest_reach`).
    fn cast_mana_collapsed(&self, ctx: &mut Option<Collapse>, id: u32, p: PlayerId, spell: CardIdx, c: CardIdx, ad: &ActivatedDef) -> bool {
        if !self.plain_tap_mana(c, ad) {
            return false;
        }
        let ctx = ctx.get_or_insert_with(|| Collapse { global: self.collapse_global(id, p, spell), reach: None });
        if !ctx.global {
            return false;
        }
        let pos = self.item_index(id).expect("the spell being cast");
        let reach = ctx.reach.get_or_insert_with(|| self.cast_rest_reach(p, spell, &self.stack[pos]));
        !reach.unsettled && !reach.chars && !reach.leave.contains(&c) && !self.damping_may_leave(c, reach)
    }

    /// Is `c` a land whose mana a damping replacement ("if a land is tapped for two or more mana, it produces {C}
    /// instead", ENGINE.md 270.3) may stop changing during the rest of the cast: a permanent with it may leave
    /// (`reach.leave`)? Then tapping it before or after that differs.
    fn damping_may_leave(&self, c: CardIdx, reach: &crate::cost_order::RestReach) -> bool {
        self.db.lc.damp_lands && self.is_type(c, crate::db::types::LAND) && reach.leave.iter().any(|&x| self.abilities(x).lc.damp_lands)
    }

    /// The collapse's checks 2-4 that do not depend on the permanent (`cast_mana_collapsed`).
    fn collapse_global(&self, id: u32, p: PlayerId, spell: CardIdx) -> bool {
        // 3: the caster receives priority after the cast (the priority task under the cast's last).
        let Some(done) = self.agenda.iter().rposition(|t| matches!(t, Task::CastDone { id: x } if *x == id)) else { return false };
        if done == 0 || !matches!(self.agenda[done - 1], Task::Priority) || self.turn.priority != p {
            return false;
        }
        // (EoE W3's granted triggered abilities: not looked at, so not collapsed.)
        if self.w3.granted {
            return false;
        }
        // Only the caster decides until that priority: the rest of the cast's decisions are its own but the order of
        // replacement effects for a permanent another player owns that it sacrifices (CR 616.1, the payment search's
        // other player). With such a permanent, no collapse (the other player could see the tap before deciding).
        if self.permanents_of(p).any(|c| self.objs[c.i()].owner != p) {
            return false;
        }
        // The objects whose triggered abilities may trigger before that priority: the permanents and emblems (also
        // the ones that leave meanwhile, which look back), the cards in graveyards (abilities that function there, "put
        // into a graveyard from anywhere"), the caster's hand (a card a cost discards), the spell itself; and the
        // waiting triggers and temporary ones.
        let bit = 1u64 << EventKind::BecomesTapped as u32;
        let mut defs: Vec<crate::ids::DefId> = Vec::new();
        for &c in self.battlefield.iter().chain(self.command.iter()) {
            defs.push(self.objs[c.i()].def);
        }
        for pl in self.zone_players() {
            for &c in &self.players[pl].graveyard {
                defs.push(self.objs[c.i()].def);
            }
        }
        // (A card in hand triggers only once it leaves it: no triggered ability functions from a hand, the IR has
        // no such condition (`TrigPred`: graveyard's, `InGraveyard`, alone). The rest of the cast moves a card from
        // the caster's hand only by a cost that discards or exiles it - then no collapse, whatever the hand holds - or
        // by a hand mana ability discarding or exiling its own card: a mana source in hand, which a payment in
        // progress pins (ENGINE.md 10). So nothing else of the caster's hidden hand is read: the other player's worlds
        // agree on the step.)
        if self.rest_moves_hand(p, spell, id) {
            return false;
        }
        for &c in self.players[p as usize].hand.iter().filter(|&&c| self.hand_mana_source(c)) {
            defs.push(self.objs[c.i()].def);
        }
        defs.push(self.objs[spell.i()].def);
        for t in &self.waiting {
            defs.push(t.source_def);
        }
        for t in &self.temp_triggers {
            defs.push(t.source_def);
        }
        defs.sort_unstable();
        defs.dedup();
        defs.iter().all(|&d| {
            let def = self.db.def(d);
            // 2: nothing reacts to a permanent becoming tapped.
            def.trig_mask & bit == 0 && def.triggers.iter().all(|t| t.event != EventKind::BecomesTapped && !self.pred_reads_tapped(&t.pred) && !Self::ability_reads_tapped(&t.ability))
        })
    }

    /// May the rest of spell `id`'s cast (`spell`, cast by `p`) move a card of `p`'s hand other than a mana source's own
    /// (collapse check 4): its cost's discard or exile from hand, a mana ability `p` may activate that discards
    /// (another card, the hand)?
    fn rest_moves_hand(&self, p: PlayerId, spell: CardIdx, id: u32) -> bool {
        let moves = |k: &crate::db::Cost| k.discard > 0 || k.discard_hand || k.discard_also.is_some() || k.exile_from_hand.is_some();
        let pos = self.item_index(id).expect("the spell being cast");
        if self.spell_rest(spell, &self.stack[pos]).is_some_and(|r| moves(&r)) {
            return true;
        }
        let hand = self.players[p as usize].hand.iter().copied().filter(|&c| self.hand_mana_source(c));
        self.permanents_of(p).any(|c| {
            self.abilities(c).activated.iter().any(|ad| ad.mana().is_some() && moves(&ad.cost))
                || self.granted_activated(c).iter().any(|g| moves(&self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot)).cost))
        }) || hand.into_iter().any(|c| self.def_of(c).hand_abilities.iter().any(|ad| ad.mana().is_some() && moves(&ad.cost)))
    }

    /// Does a trigger condition read, as its event happens, whether a permanent is tapped (exhaustive: a new condition
    /// says; collapse check 4)?
    fn pred_reads_tapped(&self, pr: &TrigPred) -> bool {
        match pr {
            TrigPred::And(a, b) | TrigPred::Or(a, b) => self.pred_reads_tapped(a) || self.pred_reads_tapped(b),
            TrigPred::Not(a) => self.pred_reads_tapped(a),
            TrigPred::Subject(_, f) | TrigPred::Source(f) => crate::cost_order::filter_reads_tapped(f),
            TrigPred::If(k) | TrigPred::State(k) => self.cond_reads_tapped(k),
            TrigPred::Always
            | TrigPred::IsSelf(_)
            | TrigPred::Controlled(..)
            | TrigPred::FormerHost(_)
            | TrigPred::HostAttacksWithAnother
            | TrigPred::IsHost(_)
            | TrigPred::Chapter(_)
            | TrigPred::Level(_)
            | TrigPred::TimesPerSubject(..)
            | TrigPred::Batch
            | TrigPred::EnteredCast
            | TrigPred::EnteredPaid
            | TrigPred::SpellPaid
            | TrigPred::OrCopy
            | TrigPred::Granted(_)
            | TrigPred::FirstAttack
            | TrigPred::EnteredXAtLeast(_)
            | TrigPred::Once
            | TrigPred::EnteredNotFromGyExile
            | TrigPred::InGraveyard
            | TrigPred::SpellMvParity
            | TrigPred::AttacksMonarch
            | TrigPred::LeftTo(_)
            | TrigPred::CountersPutBy(_) => false,
        }
    }

    /// Do the choices made as a triggered ability is put on the stack (its targets, its modes' targets: CR 603.3d,
    /// 700.2a) read whether a permanent is tapped?
    fn ability_reads_tapped(ab: &AbilityDef) -> bool {
        ab.targets.iter().any(|t| crate::cost_order::filter_reads_tapped(&t.filter)) || ab.modes.as_ref().is_some_and(|m| m.list.iter().any(Self::ability_reads_tapped))
    }

    /// Castability through the 601.2g step (ENGINE.md 231.4): can `p` cast spell `card` the way `from` says, for its
    /// mana cost (`alt` 0) or alternative cost `alt` - 1, with the help of mana abilities activated while it is cast
    /// that put cards into `p`'s graveyard for its delve or its cost's "exile n cards from your graveyard" and that the
    /// payment's own castability does not count: one with a mana cost of its own for a spell whose mana can't be spent
    /// (Chromatic Star's {1} paid by another mana ability, its mana floating: Hogaak), any for such a spell's exile
    /// (escape), one with a mana cost or a discard for another spell's exile, one that discards or whose last counter
    /// sacrifices it for delve. Asked after the castability of the payment alone says no, and only when such an
    /// ability exists (`feed_gap`).
    ///
    /// Exact by construction: the spell is put on the stack of a copy of the game the way casting it would (each
    /// announcement castability considers: each additional cost option, escalate's discards, a spree mode, emerge's
    /// permanent; X its least) and the cast's own 601.2g step is searched (`payment_completes`, as `Game::completing`
    /// searches it while casting): every subset and order of the feeding abilities (`cast_mana_feeder`) with every way
    /// to pay their costs (their payments' own decisions: which permanents pay a Star's {1}, a creature tapped for it
    /// then not convoking), down to the payment's castability after the step (`cast_mana_pass_ok`: the total cost locked
    /// as the first activation determined it, CR 601.2f). The same search the step makes when the spell is cast, so
    /// castability and the cast agree.
    pub(crate) fn feed_castable(&self, p: PlayerId, card: CardIdx, from: crate::game::CastFrom, alt: u8) -> bool {
        if from == crate::eoe_c::FREE_CAST || !self.feed_gap(p, card, from, alt) {
            return false;
        }
        let def = self.def_of(card);
        // The additional cost options castability considers (`options_payable`: a kicker option needs its mode's
        // targets); one cost for an alternative cost (`alt_payable`).
        let options: Vec<u8> = if alt > 0 || def.additional.is_empty() {
            vec![0]
        } else {
            (0..def.additional.len() as u8)
                .filter(|&k| self.route_extra(card, from, k).is_some())
                .filter(|&k| !def.kicker || def.spell.as_ref().and_then(|ab| ab.modes.as_ref()).is_some_and(|m| self.spell_targets_available(&m.list[k as usize], p, card)))
                .collect()
        };
        // The modes chosen as castability considers them: escalate's discards (`escalate_any`: e more modes with
        // targets), one spree mode with its targets (`spree_extras`); none otherwise.
        let mut modes: Vec<Vec<u8>> = vec![Vec::new()];
        if let Some(m) = def.spell.as_ref().and_then(|ab| ab.modes.as_ref()) {
            let with: Vec<u8> = (0..m.list.len() as u8).filter(|&i| self.spell_targets_available(&m.list[i as usize], p, card)).collect();
            if m.escalate_discard {
                let n = with.len().min(m.max as usize).max(1);
                modes = (1..=n).map(|k| with[..k.min(with.len())].to_vec()).collect();
            } else if !m.costs.is_empty() {
                modes = with.iter().map(|&i| vec![i]).collect();
            }
        }
        // Emerge's permanent, chosen as its cost is determined (CR 702.119a, 601.2f): each candidate.
        let mut noted: Vec<Vec<crate::ids::ObjRef>> = vec![Vec::new()];
        if alt > 0 {
            if let Some(f) = self.alt_at(card, alt as usize - 1).and_then(|(a, _)| a.emerge.clone()) {
                let s = crate::db::SacCost { filter: f, n: 1, another: false };
                noted = self.sacrifice_candidates(p, card, &s).into_iter().map(|x| vec![self.obj_ref(x)]).collect();
            }
        }
        // X (CR 601.2b, 107.3): its least; and, when the total cost at the least X has no mana - no 601.2g step then
        // ("if the total cost includes a mana payment"), so no feeding ability - the least X whose total cost has
        // some, if X may be that much (ENGINE.md 254.2: Walking Ballista escaped at X = 1 with a Chromatic Star the
        // third graveyard card). A larger X only costs more, so no other X can complete where these don't.
        let x_min = def.x_min as u32;
        let cap = self.feed_x_cap(p, card, from, alt);
        for &option in &options {
            for m in &modes {
                for n in &noted {
                    let (ok, mut zero) = self.feed_search(p, card, from, alt, option, m, n, x_min);
                    if ok {
                        return true;
                    }
                    let mut x = x_min;
                    while zero && (x as u64) < cap {
                        x += 1;
                        assert!(x - x_min <= FEED_X_SCAN, "no X up to {x} gives {} a total cost with mana", self.name(card));
                        let (ok, z) = self.feed_search(p, card, from, alt, option, m, n, x);
                        if ok {
                            return true;
                        }
                        zero = z;
                    }
                }
            }
        }
        false
    }

    /// The most X castability may announce beyond the least for spell `card` cast the way `from` and `alt` say
    /// (`feed_castable`; as `x_range` bounds the announced X): none beyond it for a card with no {X} in its mana
    /// cost, a cast without paying its mana cost or for a granted alternative cost (CR 107.3b: X is 0); what keeps
    /// the mana value within Serra Paragon's or Lurrus's permission (202.3e); else any.
    fn feed_x_cap(&self, p: PlayerId, card: CardIdx, from: crate::game::CastFrom, alt: u8) -> u64 {
        use crate::game::CastFrom;
        let def = self.def_of(card);
        let x_min = def.x_min as u64;
        if def.x_pips == 0 || alt as usize > def.alt_costs.len() || matches!(from, CastFrom::Permission { free: true, .. } | CastFrom::LibraryTop) {
            return x_min;
        }
        if from == CastFrom::Paragon {
            return match self.paragon(p, def.mana_value(), false) {
                Some(src) => (self.abilities(src).gy_play_mv.saturating_sub(def.mana_value()) / def.x_pips.max(1)) as u64,
                None => x_min,
            };
        }
        u32::MAX as u64
    }

    /// `feed_completes` for a decision of the cast asked before its later announcements (ENGINE.md 254.2-254.4; the
    /// order is alternative cost, modes, times, X, additional cost option: `begin_cast`): can the payment be
    /// completed through the 601.2g step's feeding abilities with `item` as announced so far and **some** value of
    /// each announcement still to come? The additional cost option: each the cast may choose (`cast_option`'s). X,
    /// when `x_open`: its least, and the least X whose total cost has mana when the least has none
    /// (`feed_castable`'s two). The times, when still open, are `item`'s (none): more only costs more.
    pub(crate) fn feed_completes_ahead(&self, card: CardIdx, item: &crate::game::StackItem, x_open: bool) -> bool {
        let p = item.controller;
        if item.from == crate::eoe_c::FREE_CAST || !self.feed_gap(p, card, item.from, item.alt) {
            return false;
        }
        let def = self.def_of(card);
        let src = Some(self.obj_ref(card));
        let options: Vec<u8> = if item.alt > 0 || def.additional.len() < 2 {
            vec![item.cost_option]
        } else {
            (0..def.additional.len() as u8)
                .filter(|&k| self.route_extra(card, item.from, k).is_some())
                .filter(|&k| !def.kicker || def.spell.as_ref().and_then(|ab| ab.modes.as_ref()).is_some_and(|m| self.targets_available(&m.list[k as usize], p, src)))
                .collect()
        };
        for k in options {
            let mut tmp = item.clone();
            tmp.cost_option = k;
            if def.kicker {
                tmp.modes = vec![k];
            }
            if self.feed_completes(card, &tmp) {
                return true;
            }
            if x_open && def.x_pips > 0 {
                if let Some(x) = self.first_x_with_mana(card, &tmp) {
                    tmp.x = x;
                    if self.feed_completes(card, &tmp) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The least X above `item`'s whose total cost for spell `card` (on the stack as `item`) has mana, when the total
    /// cost at `item`'s X has none and X may be that much (`Game::x_limit`); `None` otherwise (ENGINE.md 254.2).
    pub(crate) fn first_x_with_mana(&self, card: CardIdx, item: &crate::game::StackItem) -> Option<u32> {
        if !self.total_mana(card, item).is_zero() {
            return None;
        }
        let limit = self.x_limit(card, item);
        let mut tmp = item.clone();
        while (tmp.x as u64) < limit {
            tmp.x += 1;
            assert!(tmp.x - item.x <= FEED_X_SCAN, "no X up to {} gives {} a total cost with mana", tmp.x, self.name(card));
            if !self.total_mana(card, &tmp).is_zero() {
                return Some(tmp.x);
            }
        }
        None
    }

    /// `feed_castable`'s question of a spell being cast (ENGINE.md 247.3): can the payment of spell `card`, on the stack
    /// as `item` says (what is announced so far, with the announcement a decision of the cast is asking about: its
    /// additional cost option), be completed with the help of mana abilities activated in its 601.2g step that feed
    /// its graveyard cost? The step searched on a copy with the item so, as `feed_search` does for castability - so a
    /// decision of the cast offers what castability counted (CR 601.2b: the option is announced, then 601.2g-h pay it).
    pub(crate) fn feed_completes(&self, card: CardIdx, item: &crate::game::StackItem) -> bool {
        let p = item.controller;
        if item.from == crate::eoe_c::FREE_CAST || !self.feed_gap(p, card, item.from, item.alt) {
            return false;
        }
        let Some(pos) = self.item_index(item.id) else { return false };
        let mut g = self.clone();
        g.pending = None;
        g.answer = None;
        g.page = None;
        g.stack[pos] = item.clone();
        let floor = g.agenda.len();
        g.agenda.push(Task::CastMana { id: item.id, card: None, again: false, after: 0, sac: None });
        g.payment_completes(floor, p)
    }

    /// Is there a mana ability the 601.2g step may activate that puts a card into `p`'s graveyard which spell `card`'s
    /// payment (cast the way `from` and `alt` say) reads and its castability does not count (`feed_castable`)? Its
    /// cost reads the graveyard (delve, an exile from it); `p` has such an ability (whether it may be activated now is
    /// the search's).
    fn feed_gap(&self, p: PlayerId, card: CardIdx, from: crate::game::CastFrom, alt: u8) -> bool {
        let def = self.def_of(card);
        let exile = if alt > 0 {
            self.alt_rest(card, from, alt as usize - 1).is_some_and(|r| r.exile_graveyard > 0)
        } else {
            (0..def.additional.len().max(1) as u8).any(|k| self.route_extra(card, from, k).is_some_and(|r| r.exile_graveyard > 0))
        };
        if !def.delve && !exile {
            return false;
        }
        let no_mana = def.casting.no_mana;
        let gap = |ad: &ActivatedDef, slot: AbilitySlot, _own: bool| ad.mana().is_some() && !ad.instant_only && Self::gap_feeder(def.delve, no_mana, exile, ad, slot);
        let rain = self.seen & crate::game::SEEN_SAC_MANA != 0 && self.effects.iter().any(|e| matches!(e.m, crate::db::Mod::GainSacMana(_)));
        for c in self.permanents_of(p) {
            let d = self.abilities(c);
            if d.activated.iter().enumerate().any(|(i, ad)| gap(ad, AbilitySlot::Activated(i as u8), true)) {
                return true;
            }
            if self.granted_activated(c).into_iter().any(|g| gap(self.db.def(g.def).activated_def(AbilitySlot::Activated(g.slot)), AbilitySlot::Activated(g.slot), false)) {
                return true;
            }
            // (A granted "sacrifice this: add <mana>", Rain of Filth's: counted for delve as a sacrifice slot.)
            if rain && (exile || no_mana) && self.sac_mana_of(c) != 0 {
                return true;
            }
        }
        self.players[p as usize].hand.iter().any(|&c| self.def_of(c).hand_abilities.iter().enumerate().any(|(i, ad)| gap(ad, AbilitySlot::Hand(i as u8), true)))
    }

    /// One announcement of `feed_castable`: on a copy of the game, spell `card` on the stack (put there, or already
    /// there while its alternative cost is chosen) with alternative cost `alt`, additional cost option `option`,
    /// modes `modes`, emerge's permanent `noted` and its least X; its 601.2g step searched.
    #[allow(clippy::too_many_arguments)]
    fn feed_search(&self, p: PlayerId, card: CardIdx, from: crate::game::CastFrom, alt: u8, option: u8, modes: &[u8], noted: &[crate::ids::ObjRef], x: u32) -> (bool, bool) {
        let mut g = self.clone();
        g.pending = None;
        g.answer = None;
        g.page = None;
        let def = self.def_of(card);
        let granter = (alt as usize > def.alt_costs.len()).then(|| self.granted_alts(card)[alt as usize - 1 - def.alt_costs.len()].0);
        let id = match g.stack.iter().position(|s| s.kind == StackKind::Spell { card }) {
            Some(pos) => {
                let it = &mut g.stack[pos];
                (it.alt, it.cost_option, it.x) = (alt, option, x);
                it.modes = modes.to_vec();
                it.noted = noted.to_vec();
                it.id
            }
            None => {
                let origin = g.objs[card.i()].zone;
                g.move_card_to_stack(card, p);
                let id = g.new_stack_id();
                g.stack.push(crate::game::StackItem {
                    id,
                    kind: StackKind::Spell { card },
                    controller: p,
                    targets: Vec::new(),
                    cost_option: option,
                    modes: modes.to_vec(),
                    ev: Default::default(),
                    alt,
                    from,
                    delved: 0,
                    delve_floor: 0,
                    discarded_land: false,
                    x,
                    division: Vec::new(),
                    attack_as: None,
                    noted: noted.to_vec(),
                    flips: 0,
                    origin,
                    times: 0,
                    spliced: Vec::new(),
                });
                id
            }
        };
        if let Some(gr) = granter {
            g.note_granted_alt(card, gr);
        }
        let zero = g.item_index(id).is_some_and(|pos| g.total_mana(card, &g.stack[pos]).is_zero());
        let floor = g.agenda.len();
        g.agenda.push(Task::CastMana { id, card: None, again: false, after: 0, sac: None });
        (g.payment_completes(floor, p), zero)
    }
}

#[cfg(test)]
mod tests {
    use crate::db::{AbilitySlot, CardDb};
    use crate::decision::{Choice, DecisionKind};
    use crate::flow::Task;
    use crate::game::{Game, Step};
    use crate::ids::{CardIdx, Target, Zone};
    use crate::testkit::Scenario;

    /// Every state at the next priority from `g`, every decision answered every way but `skip`'s options; with
    /// `then`, each such state after `then` (a state it returns `None` for is left out).
    fn ends(g: &Game, skip: &dyn Fn(&Game, Choice) -> bool, out: &mut Vec<Game>) {
        if g.kind() == Some(DecisionKind::Priority) || g.is_over() {
            out.push(g.clone());
            return;
        }
        let d = g.pending_decision().expect("a decision");
        for o in d.options.iter().filter(|o| !skip(g, o.choice)) {
            let mut h = g.clone();
            h.choose(o.choice);
            ends(&h, skip, out);
        }
    }

    /// Both players' loop hashes of each state (ENGINE.md 231.3: the states compared as the game tells them apart),
    /// sorted, each once; the twin permanents `twins` (alike in every respect but which of them is tapped, one payment
    /// class: the payment taps the first free one) told apart only by how many are tapped.
    fn hashes(states: &[Game], twins: &[CardIdx]) -> Vec<(u64, u64)> {
        let canon = |g: &Game| {
            let mut c = g.clone();
            let k = twins.iter().filter(|t| c.objs[t.i()].tapped).count();
            for (i, t) in twins.iter().enumerate() {
                c.objs[t.i()].tapped = i < k;
            }
            c
        };
        let mut v: Vec<(u64, u64)> = states.iter().map(canon).map(|g| (g.loop_hash(0, None), g.loop_hash(1, None))).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// ENGINE.md 231.3 (the collapse): a Mountain's "{T}: add {R}" activated in Lightning Bolt's 601.2g step reaches
    /// exactly the states the cast without it reaches with a Mountain's ability activated by its payment or, with the
    /// priority right after it, by the player (the two Mountains are twins: which one is the payment's canonical
    /// choice). Chromatic Star makes the step ask (never chosen in the step).
    #[test]
    fn a_collapsed_land_activated_while_casting_reaches_the_states_of_activating_it_after() {
        let mut g = Scenario::new(CardDb::cube())
            .spec(|s| s.auto_single = false)
            .library(0, &["Island"; 8])
            .library(1, &["Island"; 8])
            .battlefield(0, &["Chromatic Star", "Mountain", "Mountain"])
            .hand(0, &["Lightning Bolt"])
            .at(Step::Main1, 0)
            .start();
        let bolt = g.card(0, "Lightning Bolt", Zone::Hand);
        let star = g.card(0, "Chromatic Star", Zone::Battlefield);
        let lands: Vec<CardIdx> = g.permanents_of(0).filter(|&c| g.name(c) == "Mountain").collect();
        g.choose(Choice::Cast(bolt));
        g.choose(Choice::Target(Target::Player(1)));
        assert_eq!(g.kind(), Some(DecisionKind::CastMana), "{:?}", g.options_desc());
        assert!(!g.offered().contains(&Choice::Card(lands[0])), "the Mountain is collapsed: {:?}", g.options_desc());
        let id = g.stack().last().expect("the Bolt").id;
        let no_star = |_: &Game, c: Choice| c == Choice::Card(star);
        for &m in &lands {
            // Path 1: the Mountain in the step, then everything else.
            let mut a = g.clone();
            a.pending = None;
            a.cast_mana_run(id, 0, m, AbilitySlot::Activated(0), 0, None);
            a.advance();
            let mut one = Vec::new();
            ends(&a, &no_star, &mut one);
            // Path 2: the step passed, the cast completed every way, then the Mountain at that priority if untapped.
            let mut b = g.clone();
            b.choose(Choice::Pass);
            let mut cast = Vec::new();
            ends(&b, &no_star, &mut cast);
            let mut two = Vec::new();
            for e in cast {
                if lands.iter().any(|l| e.objs[l.i()].tapped) {
                    two.push(e.clone());
                }
                for &l in lands.iter().filter(|l| !e.objs[l.i()].tapped) {
                    let mut f = e.clone();
                    f.pending = None;
                    f.agenda.push(Task::Priority);
                    f.begin_activate(0, l, AbilitySlot::Activated(0));
                    f.advance();
                    assert_eq!(f.kind(), Some(DecisionKind::Priority), "{}", f.log_lines().join("\n"));
                    two.push(f);
                }
            }
            assert!(!one.is_empty());
            let desc = |v: &[Game]| -> Vec<String> {
                v.iter().map(|g| format!("{:?} tapped {:?} pool {:?} {}", (g.loop_hash(0, None), g.loop_hash(1, None)), lands.iter().map(|&l| g.objs[l.i()].tapped).collect::<Vec<_>>(), g.players[0].pool.amt, g.log_lines().join(" / "))).collect()
            };
            assert_eq!(hashes(&one, &lands), hashes(&two, &lands), "the Mountain {m:?}: the states differ
{:#?}
{:#?}", desc(&one), desc(&two));
        }
    }

    #[test]
    fn sacrifices_commute_unless_a_count_they_change_is_read() {
        // ENGINE.md 247.1: Lightning Bolt escaped by Underworld Breach, Squandered Resources' sacrifices searched as sets
        // (`feeders_commute`) - unless what a land could produce counts permanents another feeding ability may remove:
        // Tolarian Academy's artifacts and Chromatic Star (an artifact it sacrifices), whose order then matters.
        let at_step = |extra: &[&str]| {
            let mut b = vec!["Underworld Breach", "Squandered Resources", "Mountain", "Island"];
            b.extend(extra);
            let mut g = Scenario::new(CardDb::cube())
                .spec(|s| s.auto_single = false)
                .library(0, &["Island"; 8])
                .library(1, &["Island"; 8])
                .battlefield(0, &b)
                .graveyard(0, &["Lightning Bolt", "Ponder", "Brainstorm"])
                .at(Step::Main1, 0)
                .start();
            let bolt = g.card(0, "Lightning Bolt", Zone::Graveyard);
            g.choose(Choice::Cast(bolt));
            for _ in 0..20 {
                match g.kind() {
                    Some(DecisionKind::CastMana) => break,
                    Some(DecisionKind::Target) => g.choose(Choice::Target(Target::Player(1))),
                    _ => g.choose(g.offered()[0]),
                };
            }
            assert_eq!(g.kind(), Some(DecisionKind::CastMana), "{:?}", g.options_desc());
            let id = g.stack().last().expect("the Bolt").id;
            let sources = g.cast_mana_sources(id, 0, bolt, true);
            assert!(!sources.is_empty(), "Squandered Resources feeds escape's exile");
            g.feeders_commute(id, 0, bolt)
        };
        assert!(at_step(&[]), "basic lands");
        assert!(at_step(&["Gaea's Cradle", "Llanowar Elves"]), "the Cradle's creatures: none may leave");
        assert!(at_step(&["Tolarian Academy", "Mind Stone"]), "the Academy's artifacts: none may leave");
        assert!(!at_step(&["Tolarian Academy", "Chromatic Star"]), "the Star may leave: the Academy's count changes");
    }

    /// ENGINE.md 254.5: no supported card has a mana ability whose cost returns a permanent to its owner's hand (the
    /// lowering refuses one), in any pool - so the payment search's "its own mana ability first, then taken by the
    /// feeding ability's cost" (249.1) has the sacrifice alone to serve, and `mana_now_costs` asserts it.
    #[test]
    fn no_mana_ability_returns_a_permanent_as_a_cost() {
        for (name, db) in [("cube", CardDb::cube()), ("constructed", CardDb::constructed()), ("eoe", CardDb::eoe()), ("fuzz", crate::fuzz::cards::db())] {
            let mut abilities = 0;
            for i in 0..db.len() {
                let def = db.def(i as crate::ids::DefId);
                for ad in def.activated.iter().chain(def.hand_abilities.iter()).filter(|ad| ad.mana().is_some()) {
                    abilities += 1;
                    assert!(ad.cost.bounce.is_none(), "{name}: {} has a mana ability with a return cost", def.name);
                }
            }
            assert!(abilities > 0, "{name}: no mana ability looked at");
        }
    }

    /// CR 601.2f-g (ENGINE.md 231): the total cost is locked as the step's first mana ability is activated, so a cost
    /// reducer the ability sacrifices (Emry's "costs {1} less for each artifact you control": Chromatic Star) doesn't
    /// raise it; the lock is gone once the spell is cast.
    #[test]
    fn the_total_cost_is_locked_at_the_steps_first_activation() {
        let mut g = Scenario::new(CardDb::cube())
            .spec(|s| s.auto_single = false)
            .library(0, &["Island"; 8])
            .library(1, &["Island"; 8])
            .battlefield(0, &["Chromatic Star", "Lotus Petal", "Island"])
            .hand(0, &["Emry, Lurker of the Loch"])
            .at(Step::Main1, 0)
            .start();
        let emry = g.card(0, "Emry, Lurker of the Loch", Zone::Hand);
        let star = g.card(0, "Chromatic Star", Zone::Battlefield);
        g.choose(Choice::Cast(emry));
        assert_eq!(g.kind(), Some(DecisionKind::CastMana), "{:?}", g.options_desc());
        let id = g.stack().last().expect("Emry").id;
        let before = g.total_mana(emry, g.stack().last().unwrap());
        assert_eq!(before.total(), 1, "{{2}}{{U}} less two artifacts");
        g.choose(Choice::Card(star));
        // (The Star's {1}: the Island; its mana: blue.)
        for _ in 0..20 {
            if g.objs[star.i()].zone == Zone::Graveyard && g.players[0].pool.total() > 0 {
                break;
            }
            let c = match g.kind() {
                Some(DecisionKind::ChooseMana) => g.offered().into_iter().find(|c| matches!(c, Choice::Number(1))).unwrap_or(g.offered()[0]),
                _ => g.offered().into_iter().find(|c| *c == Choice::Card(g.card(0, "Island", Zone::Battlefield))).unwrap_or(g.offered()[0]),
            };
            g.choose(c);
        }
        assert_eq!(g.objs[star.i()].zone, Zone::Graveyard, "{}", g.log_lines().join("\n"));
        assert_eq!(g.locked_cost(id), Some(before), "locked as the Star was activated");
        assert_eq!(g.total_mana(emry, g.stack().last().unwrap()), before, "one artifact left, the cost unchanged");
        let mut h = g.clone();
        h.cast_lock.clear();
        assert!(h.total_mana(emry, h.stack().last().unwrap()).total() > before.total(), "unlocked it would be more");
        for _ in 0..20 {
            if g.kind() == Some(DecisionKind::Priority) {
                break;
            }
            let c = g.offered().into_iter().find(|c| *c == Choice::Pass).unwrap_or(g.offered()[0]);
            g.choose(c);
        }
        assert_eq!(g.objs[emry.i()].zone, Zone::Stack, "{}", g.log_lines().join("\n"));
        assert!(g.cast_lock.is_empty(), "cleared at 601.2i");
    }
}
