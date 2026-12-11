//! Events and triggered abilities (CR 603; ENGINE.md 8).

use crate::db::{AbilityRef, AbilitySlot, EventKind, Filter, Slot, TrigPred};
use crate::decision::{act, Choice, DecisionKind};
use crate::flow::Task;
use crate::game::{Game, StackItem, StackKind};
use crate::ids::{opp, CardIdx, DefId, ObjRef, PlayerId, Target, Zone};

/// A subject of an event: an object (as it was when the event happened)
/// or a player.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Subj {
    None,
    Obj(ObjRef),
    Player(PlayerId),
    /// A spell or ability on the stack, by its item id (the one that
    /// targets, `BecomesTarget`); its controller is its player.
    Item(u32),
}

/// Something that happened (603.2), with its subjects (`EventKind`
/// documents them) and an amount (damage dealt: any amount within
/// `num::AMOUNT_MAX`, ENGINE.md 100.7; or a note's bits,
/// `Game::put_onto_battlefield`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Event {
    pub kind: EventKind,
    pub a: Subj,
    pub b: Subj,
    pub amount: u64,
}

impl Event {
    pub(crate) fn obj(kind: EventKind, r: ObjRef) -> Event {
        Event { kind, a: Subj::Obj(r), b: Subj::None, amount: 0 }
    }
    pub(crate) fn player(kind: EventKind, p: PlayerId) -> Event {
        Event { kind, a: Subj::Player(p), b: Subj::None, amount: 0 }
    }
    fn subject(&self, s: Slot) -> Subj {
        // "Becomes the target": the target is a player or a permanent
        // (`Target`), or a spell (`TargetSpell`, amount 1).
        if self.kind == EventKind::BecomesTarget && (s == Slot::Target) != (self.amount == 0) && s != Slot::Controller {
            return Subj::None;
        }
        match self.kind.slot_index(s) {
            Some(0) => self.a,
            Some(_) => self.b,
            None => Subj::None,
        }
    }
}

/// Last known information of an object that left the battlefield earlier
/// in the current simultaneous move: its leave-the-battlefield abilities
/// still see the others leave (CR 603.10a).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Lki {
    pub old: ObjRef,
    pub def: DefId,
    pub controller: PlayerId,
    /// It had "if a card would be put into an opponent's graveyard from
    /// anywhere, exile it instead" as it last existed on the battlefield
    /// (Leyline of the Void; `Game::opp_gy_exile_for`, ENGINE.md 124.3).
    pub opp_gy_exile: bool,
    /// Its "instead exile it with a <counter> on it" as it last existed on
    /// the battlefield (Dauthi Voidwalker; `Game::void_counter_for`): none if
    /// it had lost its abilities (ENGINE.md 124.3).
    pub void_exile: Option<crate::db::Counter>,
}

/// What a triggered ability remembers of its event for resolution: "that
/// player", "that creature", "that much" (CR 603.7c-like references).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct EvCtx {
    pub player: Option<PlayerId>,
    pub obj: Option<ObjRef>,
    /// The second object subject ("that creature" dealt damage).
    pub obj2: Option<ObjRef>,
    /// The event's amount (damage, life, counters: within
    /// `num::AMOUNT_MAX`) or note (`ENTER_BIG`, chapters).
    pub amount: u64,
    /// The spell or ability of the event, by stack item id (0 = none):
    /// the one that targets ("counter that spell or ability", ward).
    pub item: u32,
}

/// A triggered ability waiting to be put on the stack (603.3).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PendingTrigger {
    pub controller: PlayerId,
    /// The source object (possibly gone: last known information).
    pub source: ObjRef,
    pub source_def: DefId,
    pub slot: u8,
    /// The event's subjects and amount.
    pub ev: EvCtx,
}

/// A matched triggered ability with the bookkeeping its triggering does
/// (`Game::fire`): "whenever one or more" once per event group (`batch`),
/// "only once each turn" (`check_done`, `once`, keyed by `key`), "only twice
/// each turn" per granted object (`times`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Fire {
    pub t: PendingTrigger,
    pub key: (ObjRef, u8),
    pub batch: bool,
    pub check_done: bool,
    pub once: bool,
    pub times: Option<(ObjRef, DefId, u8, ObjRef)>,
}

/// A triggered ability whose triggering depends on a replacement choice not
/// made yet (CR 616.1: the card's controller chooses before the event): it
/// triggers if the card goes to one of `zones` (`db::left_to` bits; "dies or
/// is put into exile", or a granted "when it dies or is exiled"), matched
/// as the event happened (look-back, 603.10a) in event group `seq`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Held {
    pub card: CardIdx,
    pub zones: u8,
    pub seq: u32,
    pub f: Fire,
}

/// A simultaneous entry (CR 603.6a: "each time an event puts one or more
/// permanents onto the battlefield, all permanents on the battlefield
/// (including the newcomers) are checked"): the permanents of one event are
/// put onto the battlefield one by one, and their `Enters` events wait here
/// until the last of them is there and what applies as they enter is done
/// (their "as this enters" choices and copy choices, CR 614.12, 603.6d; the
/// order of their timestamps, 613.7m). Then the events are matched together,
/// so each newcomer sees the others enter (`Game::begin_entering`).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Entry {
    /// The permanents that entered, with their `Enters` events' notes, in
    /// the order they entered.
    pub held: Vec<(ObjRef, u32)>,
    /// The event group the entry happened in (CR 603.2c).
    pub seq: u32,
    /// The timestamp its first permanent got (`u32::MAX` until one entered):
    /// the permanents with this one or a later one are entering at the same
    /// time, not yet on the battlefield as replacement effects apply to
    /// each of them (CR 614.12a; `Game::entry_since`).
    pub since: u32,
    /// The agenda's length as it began: the tasks its permanents queued as
    /// they entered sit above, and `Task::EntersTogether` under them.
    pub base: u32,
    /// How many `begin_entering`s are open.
    pub open: u8,
    /// The entry is complete and waits for its choices: its
    /// `Task::EntersTogether` is queued.
    pub queued: bool,
}

/// Does the predicate read where a leaving permanent went (`LeftTo`)?
fn reads_left_to(p: &TrigPred) -> bool {
    match p {
        TrigPred::LeftTo(_) => true,
        TrigPred::And(a, b) | TrigPred::Or(a, b) => reads_left_to(a) || reads_left_to(b),
        TrigPred::Not(a) => reads_left_to(a),
        _ => false,
    }
}

/// An object whose abilities may trigger on an event.
#[derive(Clone, Copy)]
struct Observer {
    r: ObjRef,
    def: DefId,
    controller: PlayerId,
    /// A card in a graveyard: only its abilities that function there.
    gy: bool,
    /// A spell being cast: only its "when you cast this spell" abilities
    /// function (CR 113.6: a permanent card's other abilities work on the
    /// battlefield).
    spell: bool,
}

/// Does the predicate say "one or more" (`Batch`)?
/// The ability functions in the graveyard (`TrigPred::InGraveyard` at the
/// top of the predicate).
pub(crate) fn in_graveyard(p: &TrigPred) -> bool {
    match p {
        TrigPred::InGraveyard => true,
        TrigPred::And(a, b) => in_graveyard(a) || in_graveyard(b),
        _ => false,
    }
}

/// The subject slot of an ability that permanents have because an effect
/// grants it ("other creatures you control have ward", `Granted`): that
/// permanent is the ability's source (CR 113.7: the object that has it).
fn granted_slot(p: &TrigPred) -> Option<Slot> {
    match p {
        TrigPred::Granted(s) => Some(*s),
        TrigPred::And(a, b) => granted_slot(a).or_else(|| granted_slot(b)),
        _ => None,
    }
}

fn has_batch(p: &TrigPred) -> bool {
    match p {
        TrigPred::Batch => true,
        TrigPred::And(a, b) | TrigPred::Or(a, b) => has_batch(a) || has_batch(b),
        _ => false,
    }
}

/// Does the predicate say "this ability triggers only once each turn"
/// (`Once`, at the top level)?
fn has_once(p: &TrigPred) -> bool {
    match p {
        TrigPred::Once => true,
        TrigPred::And(a, b) => has_once(a) || has_once(b),
        _ => false,
    }
}

/// The subject slot of a "triggers only n times each turn" limit, if the
/// predicate has one (at the top level).
fn times_slot(p: &TrigPred) -> Option<crate::db::Slot> {
    match p {
        TrigPred::TimesPerSubject(s, _) => Some(*s),
        TrigPred::And(a, b) => times_slot(a).or_else(|| times_slot(b)),
        _ => None,
    }
}

/// Does the predicate say "cast or copy" (`OrCopy`)?
fn has_or_copy(p: &TrigPred) -> bool {
    match p {
        TrigPred::OrCopy => true,
        TrigPred::And(a, b) | TrigPred::Or(a, b) => has_or_copy(a) || has_or_copy(b),
        _ => false,
    }
}

/// Does the predicate name "this spell" (`IsSelf(Spell)`)?
fn names_this_spell(p: &TrigPred) -> bool {
    match p {
        TrigPred::IsSelf(Slot::Spell) => true,
        TrigPred::And(a, b) | TrigPred::Or(a, b) => names_this_spell(a) || names_this_spell(b),
        TrigPred::Not(a) => names_this_spell(a),
        _ => false,
    }
}

impl Game {
    /// Record the triggers an event sets off (603.2): abilities of
    /// permanents on the battlefield, of objects that left in the same
    /// simultaneous move (look back, 603.10a), and of a spell being cast
    /// ("when you cast this spell"). Leave-the-battlefield events are
    /// recorded before the object moves, so they see the game as it was.
    pub(crate) fn event(&mut self, ev: Event) {
        // "Creatures entering don't cause abilities to trigger" (Torpor Orb;
        // ENGINE.md 270.3): an `Enters` event of such a permanent triggers
        // nothing, its own abilities and every other's (CR 603.6a: the
        // event that matches them; replacement effects and "as this enters"
        // applied already, 614.1c, 614.12).
        if self.entering_silenced(&ev) {
            return;
        }
        let bit = 1u64 << ev.kind as u32;
        let mut obs: Vec<Observer> = Vec::new();
        // Permanents (not one that lost all its abilities, CR 613.1f), then
        // emblems (their abilities function in the command zone, 114.4).
        for &c in &self.battlefield {
            let o = &self.objs[c.i()];
            if self.db.def(o.def).trig_mask & bit != 0 && !self.lost_abilities(c) && !(self.moon_game && self.moon_on(c)) && self.land_type_set(c).is_none() {
                obs.push(Observer { r: ObjRef { idx: c, inc: o.inc }, def: o.def, controller: o.controller, spell: false, gy: false });
            }
        }
        for &c in &self.command {
            let o = &self.objs[c.i()];
            if self.db.def(o.def).trig_mask & bit != 0 {
                obs.push(Observer { r: ObjRef { idx: c, inc: o.inc }, def: o.def, controller: o.controller, spell: false, gy: false });
            }
        }
        // Cards in graveyards with abilities that function there (Sword of
        // the Meek; their owner controls them).
        if self.seen & crate::game::SEEN_GY_TRIGGER != 0 {
            for p in self.zone_players() {
                for &c in &self.players[p].graveyard {
                    let o = &self.objs[c.i()];
                    let d = self.db.def(o.def);
                    if d.gy_triggers && d.trig_mask & bit != 0 {
                        obs.push(Observer { r: ObjRef { idx: c, inc: o.inc }, def: o.def, controller: o.owner, spell: false, gy: true });
                    }
                }
            }
        }
        if matches!(ev.kind, EventKind::Dies | EventKind::LeavesBattlefield | EventKind::IsSacrificed) {
            for l in &self.leaving {
                if self.db.def(l.def).trig_mask & bit != 0 {
                    obs.push(Observer { r: l.old, def: l.def, controller: l.controller, spell: false, gy: false });
                }
            }
        }
        // "When this is put into a graveyard from anywhere": the card itself,
        // its owner's ability.
        if ev.kind == EventKind::ToGraveyard {
            if let Subj::Obj(r) = ev.a {
                let o = &self.objs[r.idx.i()];
                obs.push(Observer { r, def: o.def, controller: o.owner, spell: false, gy: false });
            }
        }
        if ev.kind == EventKind::IsCast {
            if let Subj::Obj(r) = ev.a {
                let o = &self.objs[r.idx.i()];
                if self.db.def(o.def).trig_mask & bit != 0 {
                    obs.push(Observer { r, def: o.def, controller: o.controller, spell: true, gy: false });
                }
            }
        }
        // ("Triggers an additional time": EoE W6. A permanent entering at the
        // same time is on the battlefield as its entry's events are matched,
        // `enters_together`.)
        let w6_doubling = ev.kind == EventKind::Enters && self.w6.seen & crate::eoe_w6::SEEN_W6_TRIGGERS != 0;
        if obs.is_empty() && self.temp_triggers.is_empty() && !self.w3.granted {
            return;
        }
        // ("That player" of an event with a spell or ability is its
        // controller: "unless that player pays", ward.)
        let item = [ev.a, ev.b].iter().find_map(|s| match s {
            Subj::Item(id) => Some(*id),
            _ => None,
        });
        let ctx = EvCtx {
            player: match item.and_then(|id| self.stack_item(id)) {
                Some(s) => Some(s.controller),
                None => [ev.a, ev.b].iter().find_map(|s| match s {
                    Subj::Player(p) => Some(*p),
                    _ => None,
                }),
            },
            obj: [ev.a, ev.b].iter().find_map(|s| match s {
                Subj::Obj(r) => Some(*r),
                _ => None,
            }),
            obj2: match (ev.a, ev.b) {
                (Subj::Obj(_), Subj::Obj(r)) => Some(r),
                _ => None,
            },
            amount: ev.amount,
            item: item.unwrap_or(0),
        };
        // A copy of a spell isn't cast (CR 707.10): only "whenever you cast
        // or copy" abilities see its event.
        let copied = ev.kind == EventKind::IsCast && ev.amount == crate::copies::COPIED;
        for o in obs {
            let def = self.db.def(o.def);
            // (Delayed and temporary abilities, from `delayed_base` on,
            // trigger only as such.)
            for (i, t) in def.triggers.iter().enumerate().take(def.delayed_base as usize) {
                // ("All creatures have '<triggered ability>'": every
                // creature's, not the granting permanent's; below.)
                if !def.lc.granted_to_creatures.is_empty() && def.lc.granted_to_creatures.contains(&(i as u8)) {
                    if t.event == ev.kind && !o.spell && !o.gy {
                        self.fire_granted_to_creatures(o, i as u8, &ev, ctx);
                    }
                    continue;
                }
                if t.event != ev.kind
                    || def.gy_triggers && o.gy != in_graveyard(&t.pred)
                    || o.spell && !names_this_spell(&t.pred)
                    || copied && !has_or_copy(&t.pred)
                {
                    continue;
                }
                let dests = self.pred_dests(&t.pred, &ev, o);
                if dests == 0 {
                    continue;
                }
                // "Whenever one or more ...": once per event (CR 603.2c:
                // one instruction, one cost, one simultaneous move is one
                // event; separate events of one resolution trigger it
                // separately). "Whenever one or more cards are put into a
                // library" says so too. CR 603.2h: "Do this only once each
                // turn": it triggers only if its controller hasn't done it
                // this turn. "This ability triggers only once each turn": not
                // again this turn (the object's; a new object is new). "...
                // only twice each turn", per granted object (Nadu).
                let batch = has_batch(&t.pred) || ev.kind == crate::db::EventKind::CardsPutIntoLibrary;
                // (A granted ability's source is the permanent that has
                // it; the ability is the granting card's definition's.)
                let source = match granted_slot(&t.pred).map(|s| ev.subject(s)) {
                    Some(Subj::Obj(r)) => r,
                    _ => o.r,
                };
                let times = times_slot(&t.pred).and_then(|s| match ev.subject(s) {
                    Subj::Obj(r) => Some((r, o.def, i as u8, o.r)),
                    _ => None,
                });
                let f = Fire {
                    t: PendingTrigger { controller: o.controller, source, source_def: o.def, slot: i as u8, ev: ctx },
                    key: (o.r, i as u8),
                    batch,
                    check_done: true,
                    once: has_once(&t.pred),
                    times,
                };
                let before = self.waiting.len();
                self.fire_or_hold(f, dests);
                // ("Triggers an additional time": EoE W6.)
                if w6_doubling && self.waiting.len() > before {
                    self.w6_entry_triggered();
                }
            }
        }
        // Triggered abilities effects gave permanents ("<it> gains
        // '<triggered ability>'"; EoE W3, ENGINE.md 99.13): the permanent's
        // own (CR 113.7).
        if self.w3.granted {
            for (r, def, slot, controller) in self.granted_observers(&ev) {
                let t = &self.db.def(def).triggers[slot as usize];
                let o = Observer { r, def, controller, spell: false, gy: false };
                if t.event != ev.kind || copied && !has_or_copy(&t.pred) {
                    continue;
                }
                let dests = self.pred_dests(&t.pred, &ev, o);
                if dests != 0 {
                    let f = Fire {
                        t: PendingTrigger { controller, source: r, source_def: def, slot, ev: ctx },
                        key: (r, slot),
                        batch: has_batch(&t.pred),
                        check_done: false,
                        once: false,
                        times: None,
                    };
                    let before = self.waiting.len();
                    self.fire_or_hold(f, dests);
                    // ("Triggers an additional time": EoE W6.)
                    if w6_doubling && self.waiting.len() > before {
                        self.w6_entry_triggered();
                    }
                }
            }
        }
        // Triggered abilities a player has for a while ("until your next
        // turn, whenever ...").
        for k in 0..self.temp_triggers.len() {
            let tt = self.temp_triggers[k];
            let t = &self.db.def(tt.source_def).triggers[tt.slot as usize];
            let o = Observer { r: tt.source, def: tt.source_def, controller: tt.controller, spell: false, gy: false };
            if t.event != ev.kind || !tt.obj.is_none_or(|b| ev.a == Subj::Obj(b)) || copied && !has_or_copy(&t.pred) {
                continue;
            }
            let dests = self.pred_dests(&t.pred, &ev, o);
            if dests != 0 {
                // ("Whenever one or more ...": once per event.)
                let f = Fire {
                    t: PendingTrigger { controller: tt.controller, source: tt.source, source_def: tt.source_def, slot: tt.slot, ev: ctx },
                    key: (tt.source, tt.slot),
                    batch: has_batch(&t.pred),
                    check_done: true,
                    once: false,
                    times: None,
                };
                self.fire_or_hold(f, dests);
            }
        }
    }

    /// The `db::left_to` destinations for which trigger predicate `p`
    /// matches the event (all, 0xFF, when it matches and nothing depends on
    /// a replacement choice; 0 when it doesn't). While a leave event whose
    /// destination waits for a 616.1 choice is matched (`leaving_choice`),
    /// a predicate that reads the destination is tried with each possible
    /// one.
    fn pred_dests(&mut self, p: &TrigPred, ev: &Event, o: Observer) -> u8 {
        let pending = self.leaving_choice;
        if pending == 0 || ev.kind != EventKind::LeavesBattlefield || !reads_left_to(p) {
            return if self.pred_matches(p, ev, o) { 0xFF } else { 0 };
        }
        let saved = self.leaving_to;
        let mut m = 0;
        for k in 0..8 {
            let bit = 1u8 << k;
            if pending & bit != 0 {
                self.leaving_to = bit;
                if self.pred_matches(p, ev, o) {
                    m |= bit;
                }
            }
        }
        self.leaving_to = saved;
        m
    }

    /// "All creatures have '<triggered ability>'" (The Tabernacle at
    /// Pendrell Vale; ENGINE.md 270.3): trigger `slot` of granting permanent
    /// `g`'s definition is an ability of every creature on the battlefield
    /// (CR 113.7, 604.1), unless the creature lost its abilities after the
    /// static ability's timestamp (613.1f, 613.7: a later "loses all
    /// abilities" removes it; an earlier one doesn't). Each creature that has
    /// it and whose event matches triggers it: the creature is its source,
    /// its controller the ability's ("your upkeep": the creature's
    /// controller's), in the battlefield's order (their order on the stack is
    /// the controller's choice, 603.3b).
    fn fire_granted_to_creatures(&mut self, g: Observer, slot: u8, ev: &Event, ctx: EvCtx) {
        let ts = self.objs[g.r.idx.i()].timestamp;
        let creatures: Vec<CardIdx> = self
            .battlefield
            .iter()
            .copied()
            .filter(|&c| self.is_creature(c) && self.loss_ts(c).is_none_or(|l| l < ts))
            .collect();
        for c in creatures {
            let o = &self.objs[c.i()];
            let r = ObjRef { idx: c, inc: o.inc };
            let controller = o.controller;
            let obs = Observer { r, def: g.def, controller, spell: false, gy: false };
            let t = &self.db.def(g.def).triggers[slot as usize];
            let dests = self.pred_dests(&t.pred, ev, obs);
            if dests == 0 {
                continue;
            }
            let f = Fire {
                t: PendingTrigger { controller, source: r, source_def: g.def, slot, ev: ctx },
                key: (r, slot),
                batch: has_batch(&t.pred),
                check_done: false,
                once: false,
                times: None,
            };
            self.fire_or_hold(f, dests);
        }
    }

    /// Trigger `f`, or hold it until the replacement choice it depends on
    /// is made (`Held`).
    fn fire_or_hold(&mut self, f: Fire, dests: u8) {
        let pending = self.leaving_choice;
        if pending != 0 && dests & pending != pending {
            self.held.push(Held { card: self.leaving_card, zones: dests & pending, seq: self.ev_seq, f });
        } else {
            self.fire(f);
        }
    }

    /// A matched triggered ability triggers (603.2), with its bookkeeping.
    pub(crate) fn fire(&mut self, f: Fire) {
        if f.batch && !self.batch_once(f.key.0, f.key.1) {
            return;
        }
        if f.check_done && !self.done_once.is_empty() && self.done_once.contains(&f.key) {
            return;
        }
        self.waiting.push(f.t);
        if f.once {
            self.done_once.push(f.key);
        }
        if let Some((r, def, slot, src)) = f.times {
            self.note_granted_trigger(r, def, slot, src);
        }
    }

    /// CR 616.1: the replacement choice for `card` is made and it went to
    /// the zone of `db::left_to` bit `zone`: the triggered abilities held
    /// for it trigger if they match that destination, in the event group
    /// they were matched in.
    pub(crate) fn release_held(&mut self, card: CardIdx, zone: u8) {
        if self.held.is_empty() {
            return;
        }
        let (mine, rest): (Vec<Held>, Vec<Held>) = std::mem::take(&mut self.held).into_iter().partition(|h| h.card == card);
        self.held = rest;
        let saved = self.ev_seq;
        for h in mine {
            if h.zones & zone != 0 {
                self.ev_seq = h.seq;
                self.fire(h.f);
            }
        }
        self.ev_seq = saved;
    }

    fn pred_matches(&self, p: &TrigPred, ev: &Event, src: Observer) -> bool {
        match p {
            TrigPred::Always => true,
            TrigPred::And(a, b) => self.pred_matches(a, ev, src) && self.pred_matches(b, ev, src),
            TrigPred::Or(a, b) => self.pred_matches(a, ev, src) || self.pred_matches(b, ev, src),
            TrigPred::Not(a) => !self.pred_matches(a, ev, src),
            TrigPred::IsSelf(s) => match ev.subject(*s) {
                Subj::Obj(r) => r == src.r,
                // "At the beginning of your upkeep": the source's own
                // event (the IR's IsSelf on a player event).
                Subj::Player(_) => *s == Slot::Default,
                Subj::None | Subj::Item(_) => false,
            },
            TrigPred::Subject(s, f) => {
                let ctx = crate::cast::Ctx { controller: src.controller, source: Some(src.r) };
                match ev.subject(*s) {
                    // (A card leaving a graveyard is seen there, before it
                    // moves: CR 603.10a; ENGINE.md 54.)
                    Subj::Obj(r) if ev.kind == EventKind::LeavesGraveyard => {
                        self.live(r) && self.objs[r.idx.i()].zone == Zone::Graveyard && self.card_matches(f, r.idx, &ctx)
                    }
                    // (A card put into a graveyard is seen there, as it is
                    // after the event: CR 603.10; ENGINE.md 220.3.)
                    Subj::Obj(r) if ev.kind == EventKind::PutIntoGraveyard => {
                        self.live(r) && self.objs[r.idx.i()].zone == Zone::Graveyard && self.card_matches(f, r.idx, &ctx)
                    }
                    Subj::Obj(r) => self.live(r) && self.subject_matches(f, r.idx, &ctx),
                    Subj::Player(q) => self.filter_ok(f, Target::Player(q), &ctx),
                    Subj::None | Subj::Item(_) => false,
                }
            }
            TrigPred::Controlled(s, you) => {
                let who = match ev.subject(*s) {
                    Subj::Obj(r) => self.objs[r.idx.i()].controller,
                    Subj::Player(q) => q,
                    Subj::Item(id) => match self.stack_item(id) {
                        Some(item) => item.controller,
                        None => return false,
                    },
                    Subj::None => return false,
                };
                (who == src.controller) == *you
            }
            TrigPred::If(c) | TrigPred::State(c) => self.cond_holds_from(c, src.controller, Some(src.r)),
            TrigPred::Source(f) => {
                let ctx = crate::cast::Ctx { controller: src.controller, source: Some(src.r) };
                self.live(src.r) && self.subject_matches(f, src.r.idx, &ctx)
            }
            TrigPred::IsHost(s) => match ev.subject(*s) {
                Subj::Obj(r) => self.objs[src.r.idx.i()].attached == Some(r) && self.live(r),
                _ => false,
            },
            TrigPred::HostAttacksWithAnother => {
                let host = self.objs[src.r.idx.i()].attached;
                host.is_some_and(|h| self.live(h) && self.objs[h.idx.i()].attacking) && self.attackers().len() >= 2
            }
            TrigPred::Chapter(n) => ev.a == Subj::Obj(src.r) && ev.amount == *n as u64,
            TrigPred::Level(n) => ev.kind == EventKind::ClassLevel && ev.a == Subj::Obj(src.r) && ev.amount == *n as u64,
            TrigPred::TimesPerSubject(s, n) => match ev.subject(*s) {
                Subj::Obj(r) => self.granted_triggered(r, src.def, src.r) < *n,
                _ => false,
            },
            TrigPred::Batch => true,
            // The `Enters` event's note (`Game::put_onto_battlefield`).
            TrigPred::EnteredCast => ev.kind == EventKind::Enters && ev.amount & 1 != 0,
            TrigPred::EnteredPaid => ev.kind == EventKind::Enters && self.entered_counts(ev.amount, match ev.a { Subj::Obj(r) => Some(r), _ => None }).0 != 0,
            TrigPred::EnteredXAtLeast(n) => ev.kind == EventKind::Enters && self.entered_counts(ev.amount, match ev.a { Subj::Obj(r) => Some(r), _ => None }).1 >= *n as u32,
            TrigPred::EnteredNotFromGyExile => ev.kind == EventKind::Enters && (ev.amount >> 15) & 1 == 0,
            TrigPred::InGraveyard => true,
            TrigPred::SpellMvParity => match (ev.a, self.parity_of(src.r)) {
                (Subj::Obj(r), Some(k)) => self.mana_value_of(r.idx) % 2 == k as u64,
                _ => false,
            },
            TrigPred::SpellPaid => match ev.a {
                Subj::Obj(r) => self.stack.iter().any(|s| s.kind == StackKind::Spell { card: r.idx } && s.times > 0),
                _ => false,
            },
            TrigPred::OrCopy => true,
            TrigPred::Once => true,
            TrigPred::LeftTo(mask) => ev.kind == EventKind::LeavesBattlefield && self.leaving_to & mask != 0,
            // (The `CountersAdded` event carries who put the counters in a
            // game with such a trigger: EoE W6.)
            TrigPred::CountersPutBy(you) => match ev.b {
                Subj::Player(p) => ev.kind == EventKind::CountersAdded && (p == src.controller) == *you,
                _ => false,
            },
            // CR 724, 508.1b: it attacks the player who is the monarch.
            TrigPred::AttacksMonarch => match ev.a {
                Subj::Obj(r) => {
                    let o = &self.objs[r.idx.i()];
                    o.attacks.is_none() && self.monarch == Some(opp(o.controller))
                }
                _ => false,
            },
            TrigPred::FirstAttack => match ev.a {
                Subj::Obj(r) => self.players.iter().map(|pl| pl.attacked_with.iter().filter(|&&x| x == r).count()).sum::<usize>() == 1,
                _ => false,
            },
            TrigPred::Granted(s) => match ev.subject(*s) {
                Subj::Obj(r) => {
                    let ts = self.objs[src.r.idx.i()].timestamp;
                    self.live(r) && self.loss_ts(r.idx).is_none_or(|l| l < ts)
                }
                _ => false,
            },
            TrigPred::FormerHost(s) => match ev.subject(*s) {
                // Evaluated as the host leaves (look back): the Equipment
                // is still attached to it.
                Subj::Obj(r) => self.objs[src.r.idx.i()].attached == Some(r),
                _ => false,
            },
        }
    }

    /// A subject filter on an object in any public zone (a spell being
    /// cast, a permanent): its characteristics.
    fn subject_matches(&self, f: &Filter, c: CardIdx, ctx: &crate::cast::Ctx) -> bool {
        match self.objs[c.i()].zone {
            Zone::Battlefield | Zone::Stack => self.card_matches(f, c, ctx),
            _ => false,
        }
    }

    /// Put waiting triggers on the stack in APNAP order (603.3b): the active
    /// player's first, each player ordering their own; targets are chosen as
    /// each goes on the stack (603.3d). The order decision offers every
    /// distinct waiting trigger: past the 16 `TRIGGER` ids on a page (`page`,
    /// `Game::ask_paged`, ENGINE.md 100.2).
    pub(crate) fn put_triggers(&mut self, page: crate::decision::Page) {
        if self.waiting.is_empty() {
            return;
        }
        let ap = self.turn.active;
        let p = if self.waiting.iter().any(|t| t.controller == ap) { ap } else { opp(ap) };
        let mine: Vec<usize> = (0..self.waiting.len()).filter(|&i| self.waiting[i].controller == p).collect();
        // Triggers of the same ability whose effects ignore the event's
        // subjects are interchangeable.
        let db = self.db;
        // (And, from different source objects, only if the effect reads
        // nothing of its source: CR 113.7, 603.3b.)
        let same = |a: &PendingTrigger, b: &PendingTrigger| {
            let t = &db.def(a.source_def).triggers[a.slot as usize];
            a.source_def == b.source_def
                && a.slot == b.slot
                && (a.ev == b.ev || !t.uses_event)
                && (a.source == b.source || !t.uses_source())
        };
        // More waiting triggers than `TRIGGER` slots (a board of tokens
        // dying): the first of each interchangeable group first, the copies
        // after (their order among themselves can't matter), so that the
        // groups' first page holds as many of the groups as it can.
        let mine = if mine.len() > act::TRIGGER_N as usize && self.answer.is_none() {
            let (mut firsts, mut rest) = (Vec::new(), Vec::new());
            for (k, &i) in mine.iter().enumerate() {
                if mine[..k].iter().any(|&j| same(&self.waiting[j], &self.waiting[i])) {
                    rest.push(self.waiting[i]);
                } else {
                    firsts.push(self.waiting[i]);
                }
            }
            firsts.extend(rest);
            for (&i, t) in mine.iter().zip(firsts) {
                self.waiting[i] = t;
            }
            mine
        } else {
            mine
        };
        let pick = match self.answer.take() {
            Some(Choice::Page(next)) => {
                self.agenda.push(Task::PutTriggers { page: next });
                return;
            }
            Some(Choice::Trigger(k)) => mine[k as usize],
            Some(other) => unreachable!("trigger answer {other:?}"),
            None => {
                let first = self.waiting[mine[0]];
                if mine.iter().all(|&i| same(&self.waiting[i], &first)) {
                    mine[0]
                } else {
                    // Identical triggers are offered once (their order cannot
                    // matter while their effects ignore the source's state);
                    // every distinct one is (CR 603.3b), the k-th waiting one
                    // at `TRIGGER` + k, paged past the 16 ids.
                    let mut items = Vec::new();
                    for (k, &i) in mine.iter().enumerate() {
                        if mine[..k].iter().any(|&j| same(&self.waiting[j], &self.waiting[i])) {
                            continue;
                        }
                        items.push((k as u32, Choice::Trigger(k as u32)));
                    }
                    self.ask_paged(Task::PutTriggers { page }, page, p, DecisionKind::OrderTriggers, act::TRIGGER, act::TRIGGER_N, &items, Vec::new());
                    return;
                }
            }
        };
        let t = self.waiting[pick];
        self.agenda.push(Task::PutTriggers { page: crate::decision::Page::FIRST });
        let ability = AbilityRef { def: t.source_def, slot: AbilitySlot::Trigger(t.slot), mode: None };
        let ab = self.db.ability(ability);
        // (Checked while the trigger still waits: its source's last known
        // information is found through it.)
        let ok = self.targets_available(ab, t.controller, Some(t.source));
        self.waiting.remove(pick);
        if !ok {
            self.note(|_| "trigger removed: no legal target".to_string());
            return; // 603.3d
        }
        // "Gain control of those permanents" (Dack Fayden's emblem): the
        // permanents the triggering spell targets now.
        let mut noted = Vec::new();
        if ab.program.iter().any(|op| matches!(op, crate::program::Op::Ext(crate::program::Ext::GainControlOfEventSpellTargets { .. }))) {
            if let Some(spell) = t.ev.obj.filter(|&r| self.live(r)) {
                if let Some(s) = self.stack.iter().find(|s| s.kind == StackKind::Spell { card: spell.idx }) {
                    for &(_, x) in &s.targets {
                        if let Target::Obj(r) = x {
                            if self.live(r) && self.objs[r.idx.i()].zone == crate::ids::Zone::Battlefield && !noted.contains(&r) {
                                noted.push(r);
                            }
                        }
                    }
                }
            }
        }
        let id = self.new_stack_id();
        self.stack.push(StackItem {
            id,
            kind: StackKind::Ability { ability, source: t.source },
            controller: t.controller,
            targets: Vec::new(),
            cost_option: 0,
            modes: Vec::new(),
            ev: t.ev,
            alt: 0,
            from: Default::default(),
            delved: 0,
            delve_floor: 0,
            discarded_land: false,
            x: 0,
            division: Vec::new(),
            attack_as: None,
            noted,
            flips: if self.live(t.source) { self.objs[t.source.idx.i()].flips } else { 0 },
            origin: Zone::Nowhere,
            times: 0,
            spliced: Vec::new(),
        });
        self.note(|g| format!("trigger of {} goes on the stack", g.db.def(t.source_def).name));
        if ab.divide.is_some() {
            self.agenda.push(Task::Divide { id, step: crate::decision::NumberStep::FIRST }); // CR 603.3d, 601.2d
        }
        if ab.has_targets() {
            self.agenda.push(Task::ChooseTargets { id, req: 0, page: crate::decision::Page::FIRST });
        }
        if ab.modes.is_some() {
            self.agenda.push(Task::ChooseModes { id }); // CR 700.2b, 603.3c
        }
    }

    /// Delayed triggered abilities that trigger at the beginning of the
    /// current step (CR 603.7): each triggers once and is gone.
    pub(crate) fn fire_delayed(&mut self) {
        use crate::db::DelayedWhen as W;
        let (step, ap) = (self.turn.step, self.turn.active);
        let fires = |d: &crate::game::Delayed| match d.when {
            W::NextEndStep => step == crate::game::Step::End,
            W::NextCleanup => step == crate::game::Step::Cleanup,
            W::NextUpkeep => step == crate::game::Step::Upkeep,
            W::YourNextMainPhase => step.is_main() && ap == d.controller,
            W::YourNextTurnEndStep => step == crate::game::Step::End && ap == d.controller && self.turn.number != d.turn,
            W::EndOfCombat => step == crate::game::Step::EndCombat,
            // (Checked only as a step begins: one created during its
            // controller's upkeep waits for their next one.)
            W::YourNextUpkeep => step == crate::game::Step::Upkeep && ap == d.controller,
            // (As control changes: `control_lost`.)
            W::ControlLost => false,
        };
        // "When you lose control of" a permanent that has left the battlefield
        // or isn't yours: it can't trigger any more.
        let gone = |d: &crate::game::Delayed| {
            d.when == W::ControlLost
                && !d.ev.obj.is_some_and(|r| {
                    self.live(r) && self.objs[r.idx.i()].zone == Zone::Battlefield && self.objs[r.idx.i()].controller == d.controller
                })
        };
        let (now, later): (Vec<_>, Vec<_>) = self.delayed.iter().copied().filter(|d| !gone(d)).partition(|d| fires(d));
        self.delayed = later;
        for d in now {
            self.waiting.push(PendingTrigger {
                controller: d.controller,
                source: d.source,
                source_def: d.source_def,
                slot: d.slot,
                ev: d.ev,
            });
        }
    }

    /// Delayed triggered abilities "when you lose control of" permanent `c`
    /// (`DelayedWhen::ControlLost`, CR 603.7): its controller is about to
    /// change from theirs (`Game::apply_control`). Each triggers once and is
    /// gone.
    pub(crate) fn control_lost(&mut self, c: CardIdx) {
        use crate::db::DelayedWhen as W;
        let (r, from) = (self.obj_ref(c), self.objs[c.i()].controller);
        let fires = |d: &crate::game::Delayed| d.when == W::ControlLost && d.ev.obj == Some(r) && d.controller == from;
        if !self.delayed.iter().any(fires) {
            return;
        }
        let (now, later): (Vec<_>, Vec<_>) = self.delayed.iter().copied().partition(|d| fires(d));
        self.delayed = later;
        for d in now {
            self.waiting.push(PendingTrigger { controller: d.controller, source: d.source, source_def: d.source_def, slot: d.slot, ev: d.ev });
        }
    }

    /// CR 603.4: a triggered ability with an intervening "if" does nothing
    /// on resolution unless the condition still holds (for its source: "a
    /// red permanent other than Ajani").
    pub(crate) fn intervening_holds(&self, ability: AbilityRef, controller: PlayerId, source: crate::ids::ObjRef) -> bool {
        let AbilitySlot::Trigger(i) = ability.slot else { return true };
        let t = &self.db.def(ability.def).triggers[i as usize];
        t.pred.intervening().into_iter().all(|c| self.cond_holds_from(c, controller, Some(source)))
    }

    /// `t` became the target of the spell or ability of stack item `id`
    /// (its targets were chosen or changed): a "becomes the target" event
    /// for a player, a permanent or a spell (ward, CR 702.21a; Leovold).
    /// Graveyard cards and abilities have no such trigger in the cube.
    pub(crate) fn became_target(&mut self, id: u32, t: Target) {
        let (a, amount) = match t {
            Target::Player(q) => (Subj::Player(q), 0),
            Target::Obj(r) if self.live(r) => match self.objs[r.idx.i()].zone {
                Zone::Battlefield => (Subj::Obj(r), 0),
                Zone::Stack => (Subj::Obj(r), 1),
                _ => return,
            },
            _ => return,
        };
        self.event(Event { kind: EventKind::BecomesTarget, a, b: Subj::Item(id), amount });
    }

    /// Every distinct target of stack item `id` becomes its target (a copy
    /// of a spell put onto the stack with its targets, CR 707.10c).
    pub(crate) fn all_became_targets(&mut self, id: u32) {
        let Some(item) = self.stack_item(id) else { return };
        let mut ts: Vec<Target> = Vec::new();
        for &(_, t) in &item.targets {
            if !ts.contains(&t) {
                ts.push(t);
            }
        }
        for t in ts {
            self.became_target(id, t);
        }
    }

    /// Start a simultaneous move of several objects off the battlefield
    /// (SBAs, "destroy all", a cost that sacrifices several): each one's
    /// leave abilities also see the others leave (603.10a).
    pub(crate) fn begin_batch(&mut self) {
        self.leaving.clear();
        self.batching = true;
        self.new_event();
    }

    pub(crate) fn end_batch(&mut self) {
        self.leaving.clear();
        self.batching = false;
        // The cards the move put into graveyards, matched now, in its event
        // group, with the objects that exist immediately after it (CR 603.6c,
        // 603.10: "from anywhere" doesn't look back; ENGINE.md 220.3).
        if !self.gy_arrivals.is_empty() {
            for ev in std::mem::take(&mut self.gy_arrivals) {
                self.event(ev);
            }
        }
        self.new_event();
        // The cards exiled until one of them left return now, after the
        // event (CR 610.3), together: those returning to the battlefield
        // are one entry (603.6a).
        if !self.releasing.is_empty() {
            let sources = std::mem::take(&mut self.releasing);
            self.begin_entering(false);
            for s in sources {
                self.release_links(s);
            }
            self.end_entering();
        }
    }

    /// Begin putting permanents onto the battlefield as one event (CR
    /// 603.6a): their `Enters` events wait until the matching
    /// [`end_entering`](Self::end_entering) and the choices made as they
    /// enter (`Entry`). Nests: inside an open entry, it joins it; inside a
    /// task that a waiting entry's permanent queued as it entered, `join`
    /// joins that entry (an Aura choosing what it enchants, CR 303.4f; Mox
    /// Diamond's discard, 614.1a: the permanent enters with the others). Any
    /// other entry while one waits (a land sacrificed to devour returning a
    /// card exiled until it leaves, 610.3a) is an event of its own.
    pub(crate) fn begin_entering(&mut self, join: bool) {
        if let Some(e) = self.entries.last_mut() {
            if e.open > 0 || join {
                e.open += 1;
                return;
            }
        }
        self.entries.push(Entry { held: Vec::new(), seq: self.ev_seq, since: u32::MAX, base: self.agenda.len() as u32, open: 1, queued: false });
    }

    /// End [`begin_entering`](Self::begin_entering). Once the entry is
    /// complete its `Enters` events are matched together now, or, when its
    /// permanents queued choices as they entered (CR 614.12, 613.7m), after
    /// them (`Task::EntersTogether`, under those tasks).
    pub(crate) fn end_entering(&mut self) {
        let e = self.entries.last_mut().expect("an entry in progress");
        e.open -= 1;
        // (A join: its entry waits for its `Task::EntersTogether` already.)
        if e.open > 0 || e.queued {
            return;
        }
        let base = e.base as usize;
        if self.agenda.len() > base {
            e.queued = true;
            self.agenda.insert(base, Task::EntersTogether);
        } else {
            self.enters_together();
        }
    }

    /// The first timestamp of the entry in progress (`Entry::since`;
    /// `u32::MAX` outside one, or before its first permanent entered): what
    /// applies as a permanent enters is what was there before its entry, not
    /// a permanent entering at the same time (CR 614.12a: Containment
    /// Priest's, a fast land's "other lands", Blood Moon's, an "enter as a
    /// copy" choice; their rulings), so permanents with this timestamp or a
    /// later one are left out.
    pub(crate) fn entry_since(&self) -> u32 {
        self.entries.last().map_or(u32::MAX, |e| e.since)
    }

    /// The `Enters` event of permanent `r` (its note: cast, times paid, ...;
    /// `Game::put_onto_battlefield`): held for its entry, or matched now
    /// outside one.
    pub(crate) fn entered_event(&mut self, r: ObjRef, note: u32) {
        match self.entries.last_mut() {
            Some(e) => e.held.push((r, note)),
            None => {
                self.note_entered(r.idx);
                self.event(Event { kind: crate::db::EventKind::Enters, a: Subj::Obj(r), b: Subj::None, amount: note as u64 });
                self.day_night_entered(r.idx);
            }
        }
    }

    /// The last entry is complete (`Task::EntersTogether`, or its end with
    /// nothing queued): its permanents' `Enters` events are matched in its
    /// event group, each against every permanent on the battlefield,
    /// newcomers included (CR 603.6a, 603.10: the game as it is after the
    /// event); then day and night look at the newcomers (CR 702.145c-g,
    /// after the event: a double-faced token entered front face up).
    pub(crate) fn enters_together(&mut self) {
        let e = self.entries.pop().expect("an entry to match");
        debug_assert_eq!(e.open, 0, "an entry matched while open");
        // (Each still the permanent that entered: nothing between its entry
        // and the end of its entry's choices moves a newcomer: what devour
        // sacrifices and what a copy copies were there before, CR 614.12a.
        // Loud, never a silently lost event.)
        let held = e.held;
        assert!(
            held.iter().all(|&(r, _)| self.live(r) && self.objs[r.idx.i()].zone == Zone::Battlefield),
            "a permanent left the battlefield before its entry's events were matched"
        );
        if held.is_empty() {
            return;
        }
        let saved = self.ev_seq;
        self.ev_seq = e.seq;
        for &(r, _) in &held {
            self.note_entered(r.idx);
        }
        for &(r, note) in &held {
            self.event(Event { kind: crate::db::EventKind::Enters, a: Subj::Obj(r), b: Subj::None, amount: note as u64 });
        }
        self.ev_seq = saved;
        for &(r, _) in &held {
            if self.live(r) {
                self.day_night_entered(r.idx);
            }
        }
    }

    /// A new event group begins (CR 603.2c: an instruction ended, a
    /// resolution or a simultaneous move began).
    #[inline]
    pub(crate) fn new_event(&mut self) {
        self.ev_seq = self.exact_inc(self.ev_seq, "event groups");
    }

    /// A "whenever one or more ..." ability of `source` (slot `slot`)
    /// triggers once per event group: true the first time in the current
    /// group (recorded), false after.
    fn batch_once(&mut self, source: ObjRef, slot: u8) -> bool {
        let q = self.ev_seq;
        if self.batch_fired.iter().any(|&(s, k, g)| s == source && k == slot && g == q) {
            return false;
        }
        // (Older groups are done; a later one stays: an entry's events and a
        // replacement choice's held triggers are matched in their own,
        // earlier group, `enters_together`, `release_held`.)
        self.batch_fired.retain(|&(_, _, g)| (g.wrapping_sub(q) as i32) >= 0);
        self.batch_fired.push((source, slot, q));
        true
    }
}
