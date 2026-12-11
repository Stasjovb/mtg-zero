//! Resolution (CR 608) and the effect VM (ENGINE.md 7).

use crate::db::{AbilityRef, Kw};
use crate::decision::{act, Choice, DecisionKind, Opt};
use crate::flow::Task;
use crate::pay::PayMana;
use crate::game::{DamageSource, Game, Pos, StackKind};
use crate::ids::{CardIdx, DefId, ObjRef, PlayerId, Target, Zone};
use crate::program::{Amount, Op, PileDest, SearchDest, SpellDest, Who, PILE_ANY};

/// A running program (ENGINE.md 7). Plain data: cloning the game clones a
/// resolution suspended at `pc`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Frame {
    pub ability: AbilityRef,
    pub pc: u16,
    pub source: ObjRef,
    pub source_def: DefId,
    pub controller: PlayerId,
    /// (requirement index, target), as chosen.
    pub targets: Vec<(u8, Target)>,
    /// Bit i: `targets[i]` was legal when resolution started (608.2b).
    pub legal: u64,
    /// Per-op loop counter (reset when `pc` moves; any count, ENGINE.md
    /// 100.2: docs/shortcuts.md 46.4).
    pub i: u32,
    /// Last known information remembered by `Op::Remember`: (power,
    /// controller; an amount, ENGINE.md 100.7).
    pub lki: Option<(i64, PlayerId)>,
    /// The cards looked at by `Op::LookTop` not yet placed.
    pub pile: Vec<CardIdx>,
    /// Per-op floor (reset when `pc` moves): the smallest definition the
    /// next pick of a set may take (each set chosen once).
    pub floor: DefId,
    /// A triggered ability's event ("that player", "that much").
    pub ev: crate::triggers::EvCtx,
    /// A number an op remembered for later ops (a revealed card's mana
    /// value; an amount, ENGINE.md 100.7).
    pub x: i64,
    /// Permanents chosen so far by the current `Ext::Choose`.
    pub picked: Vec<CardIdx>,
    /// Definitions a search for several cards picked so far (by identity:
    /// the searcher's own worlds may deal the library's cards again before
    /// the search ends; the cards are taken at its end).
    pub picked_defs: Vec<DefId>,
    /// The token the last `CreateToken` made.
    pub made: Option<CardIdx>,
    /// The spell was cast for an alternative cost (CR 118.9).
    pub alt: bool,
    /// Divided damage per target of the divided requirement (CR 601.2d).
    pub division: Vec<u64>,
    /// The spell's X (CR 107.3).
    pub spell_x: u32,
    /// Every token the last `CreateToken` made ("they gain haste").
    pub made_all: Vec<CardIdx>,
    /// What a creature put onto the battlefield attacking attacks
    /// (ninjutsu, from the stack item).
    pub attack_as: Option<Option<ObjRef>>,
    /// The objects the stack item noted (`StackItem::noted`).
    pub noted: Vec<ObjRef>,
    /// The source's transformations when the ability was put on the stack
    /// (`StackItem::flips`, CR 701.27f).
    pub flips: u32,
    /// The page the current op's choice shows (`Game::ask_objects`,
    /// `Game::ask_paged`; ENGINE.md 100.2): set by a "next page" answer,
    /// back to the first page by any other answer and when `pc` moves.
    pub page: crate::decision::Page,
    /// Where the current op's big number stands (`Game::ask_number`;
    /// ENGINE.md 100.2), reset when `pc` moves.
    pub step: crate::decision::NumberStep,
}

pub(crate) enum Flow {
    Next,
    /// Control flow jumps forward.
    Jump(u16),
    /// The op pushed the frame back (and asked or pushed a sub-task).
    Suspend,
}

impl Game {
    /// Resolve the top object of the stack (CR 608.1).
    pub(crate) fn resolve_top(&mut self) {
        let item = self.stack.last().expect("resolve with an empty stack").clone();
        self.new_event();
        if let StackKind::Spell { card } = item.kind {
            if self.def_of(card).aura_spell {
                // An Aura spell (CR 608.3a): with an illegal target it doesn't
                // resolve (to its owner's graveyard); else it enters attached
                // to it (608.3c, below).
                let ctx = crate::cast::Ctx { controller: item.controller, source: Some(self.obj_ref(card)) };
                let legal = match (self.item_ability(&item), item.targets.first()) {
                    (Some(ar), Some(&(req, t))) => self.target_legal(self.db.ability(ar).reqs(&item.modes)[req as usize], t, &ctx),
                    _ => false,
                };
                if !legal {
                    self.note(|_| "fizzles".to_string());
                    self.move_card(card, Zone::Graveyard, Pos::Top);
                    self.turn.priority = self.turn.active;
                    self.turn.passes = 0;
                    return;
                }
                self.agenda.push(Task::FinishResolve { id: item.id });
                return;
            }
            if self.def_of(card).bestowed {
                // A bestowed Aura spell (CR 702.103e, 608.3b): with an illegal
                // target it ceases to be bestowed and resolves as a creature
                // spell; else it enters attached to its target (608.3c).
                let ctx = crate::cast::Ctx { controller: item.controller, source: Some(self.obj_ref(card)) };
                let legal = match (self.item_ability(&item), item.targets.first()) {
                    (Some(ar), Some(&(req, t))) => self.target_legal(self.db.ability(ar).reqs(&item.modes)[req as usize], t, &ctx),
                    _ => false,
                };
                if !legal {
                    let front = self.def_of(card).card_def(self.objs[card.i()].def);
                    self.objs[card.i()].def = front;
                    self.note(|g| format!("{} is no longer bestowed", g.name(card)));
                }
                self.agenda.push(Task::FinishResolve { id: item.id });
                return;
            }
        }
        let Some(ar) = self.item_ability(&item) else {
            // A permanent spell: it becomes a permanent (608.3).
            self.agenda.push(Task::FinishResolve { id: item.id });
            if let StackKind::Spell { card } = item.kind {
                if self.def_of(card).discard_land_to_enter {
                    self.agenda.push(Task::EnterByDiscard { id: item.id });
                }
            }
            return;
        };
        let ab = self.db.ability(ar);
        let reqs = crate::resolve_tail3::item_reqs(self.db, &item, ar);
        let ctx = crate::cast::Ctx { controller: item.controller, source: Some(self.item_source(&item)) };
        let mut legal = 0u64;
        for (i, &(req, t)) in item.targets.iter().enumerate() {
            if self.target_legal(reqs[req as usize], t, &ctx) {
                legal |= 1 << i;
            }
        }
        if !item.targets.is_empty() && legal == 0 {
            // CR 608.2b: every target is illegal; it doesn't resolve (a
            // spell goes to its owner's graveyard: an Adventure too, 715.3d
            // being about resolving).
            self.note(|_| "fizzles".to_string());
            if let StackKind::Spell { card } = item.kind {
                // (Leaving the stack removes its item.)
                self.move_card(card, Zone::Graveyard, Pos::Top);
                self.turn.priority = self.turn.active;
                self.turn.passes = 0;
            } else {
                self.agenda.push(Task::FinishResolve { id: item.id });
            }
            return;
        }
        self.agenda.push(Task::FinishResolve { id: item.id });
        if !self.intervening_holds(ar, item.controller, self.item_source(&item)) {
            self.note(|_| "intervening if: does nothing".to_string());
            return; // CR 603.4
        }
        let source = self.item_source(&item);
        let source_def = match item.kind {
            StackKind::Spell { card } => self.objs[card.i()].def,
            StackKind::Ability { ability, .. } => ability.def,
        };
        let frame = |ability: AbilityRef, targets: Vec<(u8, Target)>, legal: u64| Frame {
            ability,
            pc: 0,
            source,
            source_def,
            controller: item.controller,
            targets,
            legal,
            i: 0,
            lki: None,
            pile: Vec::new(),
            floor: 0,
            ev: item.ev,
            x: 0,
            picked: Vec::new(),
            picked_defs: Vec::new(),
            made: None,
            alt: item.alt > 0,
            division: item.division.clone(),
            spell_x: item.x,
            made_all: Vec::new(),
            attack_as: item.attack_as,
            noted: item.noted.clone(),
            flips: item.flips,
            page: crate::decision::Page::FIRST,
            step: crate::decision::NumberStep::FIRST,
        };
        // The targets of requirements `offset..offset + n`, renumbered from 0,
        // with their legality bits.
        let part = |offset: u8, n: u8| {
            let mut ts = Vec::new();
            let mut bits = 0u64;
            for (i, &(req, t)) in item.targets.iter().enumerate() {
                if (offset..offset + n).contains(&req) {
                    if legal & (1 << i) != 0 {
                        bits |= 1 << ts.len();
                    }
                    ts.push((req - offset, t));
                }
            }
            (ts, bits)
        };
        // Spliced cards' effects follow the spell's own, with their targets
        // (CR 702.47b; their programs are their cards', the source the spell).
        let mut spliced = Vec::with_capacity(item.spliced.len());
        if !item.spliced.is_empty() {
            let mut offset = reqs.len() as u8 - item.spliced.iter().map(|&d| self.db.def(d).spell.as_ref().map_or(0, |a| a.targets.len() as u8)).sum::<u8>();
            for &d in &item.spliced {
                let n = self.db.def(d).spell.as_ref().map_or(0, |a| a.targets.len() as u8);
                let (ts, bits) = part(offset, n);
                let mut fr = frame(AbilityRef { def: d, slot: crate::db::AbilitySlot::Spell, mode: None }, ts, bits);
                fr.source_def = d;
                spliced.push(fr);
                offset += n;
            }
        }
        let Some(modes) = &ab.modes else {
            for f in spliced.into_iter().rev() {
                self.agenda.push(Task::Run(f));
            }
            if item.spliced.is_empty() {
                self.agenda.push(Task::Run(frame(ar, item.targets.clone(), legal)));
            } else {
                let (ts, bits) = part(0, ab.targets.len() as u8);
                self.agenda.push(Task::Run(frame(ar, ts, bits)));
            }
            return;
        };
        for f in spliced.into_iter().rev() {
            self.agenda.push(Task::Run(f));
        }
        // A modal ability: each chosen mode instance runs in turn, in the
        // order chosen (non-decreasing, the order printed), with its own
        // targets (CR 700.2).
        let mut frames = Vec::with_capacity(item.modes.len());
        let mut offset = 0u8;
        for &m in &item.modes {
            let n = modes.list[m as usize].targets.len() as u8;
            let mut ts = Vec::new();
            let mut bits = 0u64;
            for (i, &(req, t)) in item.targets.iter().enumerate() {
                if (offset..offset + n).contains(&req) {
                    if legal & (1 << i) != 0 {
                        bits |= 1 << ts.len();
                    }
                    ts.push((req - offset, t));
                }
            }
            frames.push(frame(AbilityRef { mode: Some(m), ..ar }, ts, bits));
            offset += n;
        }
        for f in frames.into_iter().rev() {
            self.agenda.push(Task::Run(f));
        }
    }

    /// The last step of resolution (608.2n, 608.3): the item leaves the
    /// stack; then the active player receives priority (117.3b).
    pub(crate) fn finish_resolve(&mut self, id: u32) {
        if let Some(pos) = self.item_index(id) {
            let item = self.stack.remove(pos);
            if let StackKind::Spell { card } = item.kind {
                self.note_spell_lki(card, &item);
                if self.objs[card.i()].zone == Zone::Stack {
                    if self.def_of(card).discard_land_to_enter && !item.discarded_land {
                        self.move_card(card, Zone::Graveyard, Pos::Top);
                    } else if self.def_of(card).is_permanent_card() {
                        self.entering_cast = true;
                        // Its own alternative cost, or one another
                        // permanent granted it: the delayed ability (dash,
                        // warp) only if the spell still has that ability
                        // as it resolves (CR 608.3g, 400.7g; ENGINE.md
                        // 99.15); "cast for its warp cost" either way.
                        let alt = self.item_alt(card, &item);
                        let has = alt.is_some_and(|(_, home)| home.is_none() || self.alt_grant_applies(card));
                        self.entering_evoked = has && alt.is_some_and(|(a, _)| a.evoke);
                        self.entering_dash = alt.filter(|_| has).and_then(|(a, home)| a.dash.map(|k| (k, home)));
                        self.entering_warp = alt.is_some_and(|(a, _)| a.warp);
                        self.entering_escaped = item.from == crate::game::CastFrom::Escape;
                        self.entering_x = item.x;
                        if self.def_of(card).sunburst.is_some() {
                            self.entering_sunburst = self.converge_of(Some(self.obj_ref(card)));
                        }
                        // (The mana spent to cast it: EoE W3.)
                        if self.def_of(card).w3.mana_spent {
                            self.w3.entering_spent = Some(self.mana_spent_of(self.obj_ref(card)));
                        }
                        // "A +1/+1 counter for each instant and sorcery card
                        // exiled with it" (CR 607.2q; ENGINE.md 54).
                        if self.def_of(card).counters_per_exiled.is_some() {
                            self.entering_exiled = self.exiled_to_pay_count(card);
                        }
                        self.entering_times = item.times;
                        let bestowed = self.def_of(card).bestowed;
                        // Cast with Serra Paragon's permission: the permanent
                        // gains its trigger.
                        let grant = if self.marks.is_empty() {
                            None
                        } else {
                            let r = self.obj_ref(card);
                            self.marks.iter().find_map(|&(o, m)| match m {
                                crate::game::Mark::GrantOnEnter { def, slot } if o == r => Some((def, slot)),
                                _ => None,
                            })
                        };
                        // Necromancy cast when a sorcery couldn't have been:
                        // sacrificed at the beginning of the next cleanup step.
                        let cleanup_sac = self.def_of(card).cleanup_sac.filter(|_| {
                            let r = self.obj_ref(card);
                            self.marks.contains(&(r, crate::game::Mark::NotSorceryTiming))
                        });
                        // Mana that gives haste was spent on it (Arena of
                        // Glory): haste until end of turn.
                        let haste = !self.marks.is_empty() && {
                            let r = self.obj_ref(card);
                            self.marks.contains(&(r, crate::game::Mark::HasteMana))
                        };
                        let entered = self.put_onto_battlefield(card, item.controller);
                        if haste && self.objs[card.i()].zone == Zone::Battlefield {
                            let mut k = crate::db::KwSet::default();
                            k.insert(crate::db::Kw::Haste);
                            self.add_effect(crate::layers::Affected::Obj(entered), crate::db::Mod::Keywords(k), crate::layers::Until::EndOfTurn, item.controller);
                        }
                        if let (Some(k), true) = (cleanup_sac, self.objs[card.i()].zone == Zone::Battlefield) {
                            let def = self.objs[card.i()].def;
                            self.delayed.push(crate::game::Delayed {
                                when: crate::db::DelayedWhen::NextCleanup,
                                controller: item.controller,
                                source: entered,
                                source_def: def,
                                slot: self.db.def(def).delayed_base + k,
                                ev: crate::triggers::EvCtx { obj: Some(entered), ..Default::default() },
                                turn: self.turn.number,
                            });
                        }
                        if let Some((def, slot)) = grant {
                            if self.live(entered) && self.objs[card.i()].zone == Zone::Battlefield {
                                self.marks.push((entered, crate::game::Mark::LeaveTrigger { def, slot, exile: false }));
                            }
                        }
                        // CR 608.3c: a bestowed Aura enters attached to the
                        // creature it targeted (checked as it began
                        // resolving).
                        if (bestowed || self.def_of(card).aura_spell) && self.objs[card.i()].zone == Zone::Battlefield {
                            if let Some(&(_, Target::Obj(h))) = item.targets.first() {
                                self.objs[card.i()].attached = Some(h);
                            }
                        }
                    } else if self.def_of(card).buyback && item.cost_option == 1 {
                        // CR 702.27a: bought back.
                        self.move_card(card, Zone::Hand, Pos::Top);
                    } else if self.is_adventure(self.objs[card.i()].def) {
                        // CR 715.4: an Adventure resolving is exiled on an
                        // adventure instead of being put into its owner's
                        // graveyard: a replacement effect of the move,
                        // ordered with the others (Bilbo's "exile it
                        // instead", flashback's, Dauthi Voidwalker's) by its
                        // controller (616.1; `replaced_dest`).
                        self.resolving_adventure = true;
                        self.move_card(card, Zone::Graveyard, Pos::Top);
                        self.resolving_adventure = false;
                    } else {
                        self.move_card(card, Zone::Graveyard, Pos::Top);
                    }
                }
            }
        }
        self.turn.priority = self.turn.active;
        self.turn.passes = 0;
    }

    pub(crate) fn run_frame(&mut self, mut f: Frame) {
        // A paged choice's "next page" (ENGINE.md 100.1-100.2): the op asks
        // again, showing that page; after any other answer the op's next
        // choice starts at the first page.
        match self.answer {
            Some(Choice::Page(p)) => {
                f.page = p;
                self.answer = None;
            }
            Some(_) => f.page = crate::decision::Page::FIRST,
            None => {}
        }
        let db = self.db;
        let prog = &db.ability(f.ability).program;
        while (f.pc as usize) < prog.len() {
            let op = &prog[f.pc as usize];
            let queued = self.agenda.len();
            // (A token replacement's question, before and after: EoE W6.)
            let snap = if self.w6.seen & crate::eoe_w6::SEEN_W6_TOKENS != 0 {
                if self.w6.token_asking.take().is_some() {
                    self.w6.token_answer = self.answer.take();
                }
                Some(f.clone())
            } else {
                None
            };
            // (Who carries out the instruction: EoE W6, `W6State::actor`.)
            let actor = std::mem::replace(&mut self.w6.actor, Some(f.controller));
            self.w6.token_frame = snap.is_some();
            let flow = self.exec(&mut f, op);
            self.w6.token_frame = false;
            self.w6.actor = actor;
            if let Some(snap) = snap {
                self.w6.token_answer = None;
                if self.w6_token_question(snap) {
                    return;
                }
            }
            if self.w6.seen & crate::eoe_w6::SEEN_W6_CONTROL != 0 {
                self.w6_sync_control();
            }
            match flow {
                Flow::Next => {
                    f.pc += 1;
                    f.i = 0;
                    f.floor = 0;
                    f.page = crate::decision::Page::FIRST;
                    f.step = crate::decision::NumberStep::FIRST;
                    self.pile_done(&f, prog);
                    self.new_event();
                }
                Flow::Jump(pc) => {
                    f.pc = pc;
                    f.i = 0;
                    f.floor = 0;
                    f.page = crate::decision::Page::FIRST;
                    f.step = crate::decision::NumberStep::FIRST;
                    self.pile_done(&f, prog);
                    self.new_event();
                }
                Flow::Suspend => return,
            }
            if self.agenda.len() > queued {
                // The op queued a task (an "as this enters" choice of a
                // permanent it put onto the battlefield, CR 614.12): it runs
                // before the rest of the program.
                let tasks = self.agenda.split_off(queued);
                self.agenda.push(Task::Run(f));
                self.agenda.extend(tasks);
                return;
            }
        }
    }

    /// After an op: once the looked-at pile is placed (empty, or the next
    /// op places none of it), the shuffles its replacements put off
    /// (`Game::pile_shuffles`, ENGINE.md 51).
    fn pile_done(&mut self, f: &Frame, prog: &[Op]) {
        if self.pile_shuffles != 0 && (f.pile.is_empty() || !matches!(prog.get(f.pc as usize), Some(Op::PileTo { .. }))) {
            self.flush_pile_shuffles();
        }
    }

    /// Targets of requirement `req` that are still legal (608.2b) and exist.
    pub(crate) fn targets_of(&self, f: &Frame, req: u8) -> Vec<Target> {
        f.targets
            .iter()
            .enumerate()
            .filter(|&(i, &(r, t))| {
                r == req
                    && f.legal & (1 << i) != 0
                    && match t {
                        Target::Obj(o) => self.live(o),
                        Target::Player(_) => true,
                        Target::Stack(id) => self.item_index(id).is_some(),
                    }
            })
            .map(|(_, &(_, t))| t)
            .collect()
    }

    /// The player `who` names, if any (an illegal target names nobody).
    pub(crate) fn who(&self, f: &Frame, who: Who) -> Option<PlayerId> {
        match who {
            Who::You => Some(f.controller),
            Who::TargetPlayer(i) => self.targets_of(f, i).into_iter().find_map(|t| match t {
                Target::Player(p) => Some(p),
                Target::Obj(_) | Target::Stack(_) => None,
            }),
            Who::ControllerOfTarget(i) => self.targets_of(f, i).into_iter().find_map(|t| match t {
                Target::Obj(o) => Some(self.objs[o.idx.i()].controller),
                Target::Stack(id) => self.stack_item(id).map(|s| s.controller),
                Target::Player(_) => None,
            }),
            Who::LkiController => f.lki.map(|l| l.1),
            Who::Active => Some(self.turn.active),
            Who::NonActive => Some(crate::ids::opp(self.turn.active)),
            Who::Opponent => Some(crate::ids::opp(f.controller)),
            Who::EventPlayer => f.ev.player,
            Who::TargetOrItsController(i) => self.targets_of(f, i).into_iter().next().and_then(|t| match t {
                Target::Player(p) => Some(p),
                Target::Obj(o) => Some(self.objs[o.idx.i()].controller),
                Target::Stack(id) => self.stack_item(id).map(|s| s.controller),
            }),
            Who::NotLkiController => f.lki.map(|l| crate::ids::opp(l.1)),
        }
    }

    pub(crate) fn amount(&self, f: &Frame, a: Amount) -> crate::num::Wide {
        // A derived value (`num::Wide`, ENGINE.md 100.7): every term below is
        // a card constant, a stored amount or count (at most `i64::MAX`), a
        // count of objects or a `u32` X, and a product of two of them fits an
        // `i128`: exact.
        type W = crate::num::Wide;
        match a {
            Amount::Fixed(n) => n as W,
            Amount::LkiPower => f.lki.map_or(0, |l| l.0 as W),
            Amount::EventAmount => f.ev.amount as W,
            Amount::SourcePower => {
                if self.live(f.source) && self.objs[f.source.idx.i()].zone == Zone::Battlefield {
                    self.power(f.source.idx)
                } else {
                    // Gone: its power as it last existed on the battlefield
                    // (CR 608.2h; Jacked Rabbit, Ouroboroid: rulings
                    // ef3a8866, b3653e3c).
                    match self.lki_power_of(f.source) {
                        Some(p) => p as W,
                        _ => self.db.def(f.source_def).power.unwrap_or(0) as W,
                    }
                }
            }
            Amount::LkiManaValue => f.x as W,
            Amount::Devotion(color) => self.devotion(f.controller, color) as W,
            Amount::X => f.spell_x as W,
            Amount::XTimes(k) => f.spell_x as W * k as W,
            Amount::CountTypesOpp(bits) => {
                let q = crate::ids::opp(f.controller);
                self.permanents_of(q).filter(|&c| self.types_of(c) & bits != 0).count() as W
            }
            Amount::CountTypes(bits) => {
                self.permanents_of(f.controller).filter(|&c| self.types_of(c) & bits != 0).count() as W
            }
            Amount::CountTypesTimes(bits, k) => {
                k as W * self.permanents_of(f.controller).filter(|&c| self.types_of(c) & bits != 0).count() as W
            }
            Amount::EventObjPower => match f.ev.obj {
                Some(r) if self.live(r) && self.objs[r.idx.i()].zone == Zone::Battlefield => self.power(r.idx),
                Some(r) => match self.lki_power_of(r) {
                    Some(p) => p as W,
                    _ => 0,
                },
                None => 0,
            },
            Amount::SourceCounters(k) => {
                if self.live(f.source) && self.objs[f.source.idx.i()].zone == Zone::Battlefield {
                    self.counters_on(f.source.idx, k) as W
                } else {
                    self.lki_counters.iter().filter(|x| x.0 == f.source && x.1 == k).map(|x| x.2 as W).sum()
                }
            }
            Amount::OpponentsLostLife => {
                self.players[crate::ids::opp(f.controller) as usize].lost_life as W
            }
            Amount::Remembered => f.x as W,
            Amount::HalfLibraryUp => (self.players[self.zp(f.controller as usize)].library.len() as W + 1) / 2,
            Amount::EventTimes => self.entered_counts(f.ev.amount, f.ev.obj).0 as W,
            Amount::EventSpellTimes => self.event_spell_times(f) as W,
            Amount::Attacking => self.battlefield.iter().filter(|&&c| self.objs[c.i()].attacking).count() as W,
            Amount::Experience => self.players[f.controller as usize].experience as W,
            Amount::CostMvPlus(n) => n as W + f.ev.amount as W,
            Amount::ChosenPower => self.chosen_power(f),
            Amount::CostPower => match f.ev.obj {
                Some(r) => match self.lki_power_of(r) {
                    Some(p) => p as W,
                    _ => 0,
                },
                None => 0,
            },
            Amount::TappedPower => self.tapped_power(f),
            // (As it last existed on the stack: the mana value recorded as it
            // left, by the rule that reads it now; ENGINE.md 226.)
            Amount::EventSpellMv => f.ev.obj.map_or(0, |r| self.spell_mana_value_lki(r) as W),
            Amount::ControllerLife => self.players[f.controller as usize].life.max(0) as W,
            Amount::MulticoloredPermanents => {
                self.permanents_of(f.controller).filter(|&c| self.colors_of(c).count_ones() >= 2).count() as W
            }
            Amount::DifferentlyNamedLands => {
                let mut names: Vec<&str> = self.lands_of(f.controller).map(|c| self.name(c)).filter(|n| !n.is_empty()).collect();
                names.sort_unstable();
                names.dedup();
                names.len() as W
            }
            Amount::GraveyardCardsNamedAsSource => {
                let name = self.name(f.source.idx);
                self.zone_players().flat_map(|p| self.players[p].graveyard.iter()).filter(|&&c| self.name(c) == name).count() as W
            }
        }
    }

    /// The damage source of a resolving spell or ability: the spell itself,
    /// or the ability's source (last known information).
    pub(crate) fn frame_damage_source(&self, f: &Frame) -> DamageSource {
        if self.live(f.source) && self.objs[f.source.idx.i()].zone == Zone::Battlefield {
            // An ability of a permanent: its current characteristics.
            return DamageSource { controller: f.controller, ..self.damage_source_of(f.source.idx) };
        }
        // A spell, or a source that left (last known information: printed).
        let d = self.db.def(f.source_def);
        DamageSource {
            controller: f.controller,
            deathtouch: d.keywords.has(Kw::Deathtouch),
            lifelink: d.keywords.has(Kw::Lifelink),
            infect: d.keywords.has(Kw::Infect),
            spell: f.ability.slot == crate::db::AbilitySlot::Spell,
            colors: d.colors | if self.marks.is_empty() { 0 } else { self.painted() },
            types: d.types,
            obj: Some(f.source),
        }
    }

    fn exec(&mut self, f: &mut Frame, op: &Op) -> Flow {
        match *op {
            Op::Ext(ref e) => self.exec_ext(f, e),
            Op::DealDamage { amount, to } => {
                let n = self.amount(f, amount);
                let src = self.frame_damage_source(f);
                for t in self.targets_of(f, to) {
                    self.deal_damage(src, t, n);
                }
                Flow::Next
            }
            Op::DamageAll { amount, ref filter } => {
                let n = self.amount(f, amount);
                let src = self.frame_damage_source(f);
                let ctx = crate::cast::Ctx { controller: f.controller, source: Some(f.source) };
                let all: Vec<CardIdx> =
                    self.battlefield.iter().copied().filter(|&c| self.card_matches(filter, c, &ctx)).collect();
                for c in all {
                    let t = Target::Obj(self.obj_ref(c));
                    self.deal_damage(src, t, n);
                }
                Flow::Next
            }
            Op::DamagePlayer { amount, who } => {
                if let Some(p) = self.who(f, who) {
                    let n = self.amount(f, amount);
                    let src = self.frame_damage_source(f);
                    self.deal_damage(src, Target::Player(p), n);
                }
                Flow::Next
            }
            Op::Draw { who, n } => {
                if let Some(p) = self.who(f, who) {
                    // (A negative number draws none, CR 107.1b; past
                    // `u32::MAX` cards the game aborts.)
                    let n = self.amount(f, n).max(0);
                    let n = self.exact_u32(n, "cards to draw");
                    self.draw_cards(p, n);
                }
                Flow::Next
            }
            Op::GainLife { who, n } => {
                if let Some(p) = self.who(f, who) {
                    let n = self.amount(f, n);
                    self.gain_life(p, n);
                }
                Flow::Next
            }
            Op::AddMana { who, mana } => {
                if let Some(p) = self.who(f, who) {
                    self.add_mana(p, &mana);
                }
                Flow::Next
            }
            Op::Counter { tgt, dest } => {
                for t in self.targets_of(f, tgt) {
                    self.counter(t, dest);
                }
                Flow::Next
            }
            Op::OfferPay { who, cost, if_paid } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                match self.answer.take() {
                    Some(Choice::Yes) => {
                        self.note(|_| format!("P{p} pays {cost}"));
                        let mut back = f.clone();
                        back.pc = if_paid;
                        back.i = 0;
                        back.floor = 0;
                        self.agenda.push(Task::Run(back));
                        self.agenda.push(Task::PayMana(Box::new(PayMana::new(p, cost))));
                        Flow::Suspend
                    }
                    Some(_) => Flow::Next,
                    None => {
                        let mut opts = vec![Opt { action: act::PASS, choice: Choice::Pass }];
                        if self.can_pay(p, &cost) {
                            opts.push(Opt { action: act::YES, choice: Choice::Yes });
                        }
                        self.ask(Task::Run(f.clone()), p, DecisionKind::YesNo, opts);
                        Flow::Suspend
                    }
                }
            }
            Op::PutFromHandOnTop { who, n } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                if let Some(ch) = self.answer.take() {
                    let Choice::Card(c) = ch else { unreachable!("hand card answer {ch:?}") };
                    // Which hand card goes back is private (ENGINE.md 10).
                    self.scramble(p, &[], true, false);
                    self.move_card(c, Zone::Library, Pos::Top);
                    f.i += 1;
                }
                if f.i >= n as u32 || self.players[p as usize].hand.is_empty() {
                    return Flow::Next;
                }
                let opts = self.hand_options(p);
                self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseHandCard, opts);
                Flow::Suspend
            }
            Op::DiscardRandom { who, n } => {
                // (Tamiyo, Collector of Tales: an opponent's effect can't
                // make this player discard.)
                if let Some(p) = self.who(f, who).filter(|&p| !self.shielded_from(p, f.controller)) {
                    for _ in 0..self.amount(f, n) {
                        let hand = &self.players[p as usize].hand;
                        if hand.is_empty() {
                            break;
                        }
                        // The hand's canonical order makes the pick independent
                        // of insertion order; the reveal key names the card.
                        let sorted = self.hand_sorted(p);
                        let c = self.random_hand_card(p, &sorted);
                        self.discard(c);
                    }
                }
                Flow::Next
            }
            Op::Destroy { tgt } => {
                // (Several targets are destroyed at once: one simultaneous
                // move, each one's leave abilities seeing the others leave,
                // CR 603.10a.)
                let ts = self.targets_of(f, tgt);
                let batch = ts.len() > 1 && !self.batching;
                if batch {
                    self.begin_batch();
                }
                for t in ts {
                    if let Target::Obj(o) = t {
                        if self.objs[o.idx.i()].zone == Zone::Battlefield {
                            self.destroy(o.idx);
                        }
                    }
                }
                if batch {
                    self.end_batch();
                }
                Flow::Next
            }
            Op::Exile { tgt } => {
                // (At once, CR 603.10a.)
                let ts = self.targets_of(f, tgt);
                let batch = ts.len() > 1 && !self.batching;
                if batch {
                    self.begin_batch();
                }
                for t in ts {
                    if let Target::Obj(o) = t {
                        self.move_card(o.idx, Zone::Exile, Pos::Top);
                    }
                }
                if batch {
                    self.end_batch();
                }
                Flow::Next
            }
            Op::ExtraTurn { who } => {
                if let Some(p) = self.who(f, who) {
                    self.extra_turns.push(p);
                }
                Flow::Next
            }
            Op::ReturnToHand { tgt } => {
                // (At once, CR 603.10a.)
                let ts = self.targets_of(f, tgt);
                let batch = ts.len() > 1 && !self.batching;
                if batch {
                    self.begin_batch();
                }
                for t in ts {
                    if let Target::Obj(o) = t {
                        if matches!(self.objs[o.idx.i()].zone, Zone::Battlefield | Zone::Stack | Zone::Graveyard) {
                            self.move_card(o.idx, Zone::Hand, Pos::Top);
                        }
                    }
                }
                if batch {
                    self.end_batch();
                }
                Flow::Next
            }
            Op::Untap { tgt } => {
                for t in self.targets_of(f, tgt) {
                    if let Target::Obj(o) = t {
                        self.untap(o.idx);
                    }
                }
                Flow::Next
            }
            Op::Discard { who, n } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                if self.shielded_from(p, f.controller) {
                    return Flow::Next;
                }
                if let Some(ch) = self.answer.take() {
                    let Choice::Card(c) = ch else { unreachable!("discard answer {ch:?}") };
                    self.discard(c);
                    f.i += 1;
                }
                if f.i >= n as u32 || self.players[p as usize].hand.is_empty() {
                    return Flow::Next;
                }
                let opts = self.hand_options(p);
                self.ask(Task::Run(f.clone()), p, DecisionKind::Discard, opts);
                Flow::Suspend
            }
            Op::DiscardHand { who } => {
                if let Some(p) = self.who(f, who).filter(|&p| !self.shielded_from(p, f.controller)) {
                    for c in self.hand_sorted(p) {
                        self.discard(c);
                    }
                }
                Flow::Next
            }
            Op::LoseLife { who, n } => {
                if let Some(p) = self.who(f, who) {
                    let n = self.amount(f, n);
                    self.lose_life(p, n);
                }
                Flow::Next
            }
            Op::Remember { tgt } => {
                let lki = self.targets_of(f, tgt).into_iter().find_map(|t| match t {
                    Target::Obj(o) => Some((self.power(o.idx), self.objs[o.idx.i()].controller)),
                    // An ability: its controller ("its controller draws a
                    // card", after it is countered).
                    Target::Stack(id) => self.stack_item(id).map(|s| (0, s.controller)),
                    Target::Player(_) => None,
                });
                // (Remembered: a stored amount, ENGINE.md 100.7.)
                f.lki = lki.map(|(p, c)| (self.exact(p, "a remembered power"), c));
                Flow::Next
            }
            Op::DestroyAll { ref filter } => {
                let ctx = crate::cast::Ctx { controller: f.controller, source: Some(f.source) };
                let all: Vec<crate::ids::CardIdx> =
                    self.battlefield.iter().copied().filter(|&c| self.card_matches(filter, c, &ctx)).collect();
                self.begin_batch();
                for c in all {
                    self.destroy(c);
                }
                self.end_batch();
                Flow::Next
            }
            Op::PutInLibrary { tgt, depth } => {
                for t in self.targets_of(f, tgt) {
                    if let Target::Obj(o) = t {
                        if self.objs[o.idx.i()].zone == Zone::Battlefield {
                            self.move_card(o.idx, Zone::Library, Pos::FromTop(depth as u32));
                        }
                    }
                }
                Flow::Next
            }
            Op::AddManaChoice { who, ref prod } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                // (An instruction, not a land's mana ability tapping it: CR 106.12.)
                let prods = crate::pay::productions(self, p, prod, Some(f.source.idx), false);
                match self.answer.take() {
                    Some(Choice::Number(k)) => {
                        self.add_mana(p, &prods[k as usize]);
                        Flow::Next
                    }
                    Some(other) => unreachable!("mana answer {other:?}"),
                    None => {
                        let opts = (0..prods.len())
                            .map(|k| Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) })
                            .collect();
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseMana, opts);
                        Flow::Suspend
                    }
                }
            }
            Op::Jump { to } => Flow::Jump(to),
            Op::JumpUnless { ref cond, to } => {
                if self.cond_holds_from(cond, f.controller, Some(f.source)) {
                    Flow::Next
                } else {
                    Flow::Jump(to)
                }
            }
            Op::JumpUnlessTarget { tgt, ref filter, to } => {
                let ctx = crate::cast::Ctx { controller: f.controller, source: Some(f.source) };
                let ts = self.targets_of(f, tgt);
                if !ts.is_empty() && ts.iter().all(|&t| self.filter_ok(filter, t, &ctx)) {
                    Flow::Next
                } else {
                    Flow::Jump(to)
                }
            }
            Op::Search { who, ref filter, dest, reveal, may_fail } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                match self.answer.take() {
                    Some(Choice::Def(d)) => self.finish_search(p, d, dest, reveal),
                    Some(Choice::Pass) => {
                        self.note(|_| format!("P{p} finds nothing"));
                        self.shuffle_library(p);
                    }
                    Some(other) => unreachable!("search answer {other:?}"),
                    None => {
                        // "You" in the filter is the searcher.
                        let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                        let opts = self.search_options(p, filter, may_fail, &ctx);
                        self.ask(Task::Run(f.clone()), p, DecisionKind::SearchLibrary, opts);
                        return Flow::Suspend;
                    }
                }
                Flow::Next
            }
            Op::LookTop { who, n, reveal } => {
                if let Some(p) = self.who(f, who) {
                    self.look_top(f, p, n as usize, reveal);
                }
                Flow::Next
            }
            Op::PileTo { who, dest, ref filter, min, max, rest, reveal } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                let set = matches!(dest, PileDest::Graveyard | PileDest::Hand | PileDest::BattlefieldTapped);
                // Cards put onto the battlefield are chosen first and put
                // there together once the choice ends: one entry (CR 603.6a;
                // `f.picked`, `pile_to_battlefield`).
                let onto = dest == PileDest::BattlefieldTapped;
                if onto && f.i == 0 && self.answer.is_none() {
                    f.picked.clear();
                }
                match self.answer.take() {
                    Some(Choice::Card(c)) if onto => {
                        f.pile.retain(|&x| x != c);
                        f.i += 1;
                        f.floor = self.objs[c.i()].def;
                        f.picked.push(c);
                    }
                    Some(Choice::Card(c)) => {
                        f.pile.retain(|&x| x != c);
                        f.i += 1;
                        if set {
                            f.floor = self.objs[c.i()].def;
                        }
                        self.pile_moving = true;
                        self.put_from_pile(p, c, dest, reveal);
                        self.pile_moving = false;
                        if dest == PileDest::FaceDown {
                            // Linked to the source (CR 607.2a: "the exiled
                            // card").
                            let card = self.obj_ref(c);
                            self.links.push(crate::game::Link { source: f.source, card, until: false, back: Zone::Library, until_monarch: None });
                        }
                    }
                    Some(Choice::Pass) => return self.pile_to_battlefield(f, p, onto, reveal),
                    Some(other) => unreachable!("pile answer {other:?}"),
                    None => {}
                }
                if rest && f.pile.is_empty() || !rest && max != PILE_ANY && f.i >= max as u32 {
                    return self.pile_to_battlefield(f, p, onto, reveal);
                }
                if rest && set {
                    // "The rest into your graveyard": no choice, canonical order.
                    let all = self.pile_sorted(&std::mem::take(&mut f.pile));
                    if onto {
                        f.picked.extend(all);
                        return self.pile_to_battlefield(f, p, onto, reveal);
                    }
                    self.pile_moving = true;
                    for c in all {
                        self.put_from_pile(p, c, dest, reveal);
                    }
                    self.pile_moving = false;
                    return Flow::Next;
                }
                let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                let sorted = self.pile_sorted(&f.pile);
                // The cards that may be picked now (a set is picked in
                // non-decreasing definition order, so each set once).
                let eligible: Vec<DefId> = sorted
                    .iter()
                    .filter(|&&c| rest || (self.objs[c.i()].def >= f.floor && self.card_matches(filter, c, &ctx)))
                    .map(|c| self.objs[c.i()].def)
                    .collect();
                // Picks still required: as many as possible up to `min`.
                let need = if rest { 0 } else { (min as usize).saturating_sub(f.i as usize).min(eligible.len()) };
                // Each card by its position in the sorted pile (`LIBRARY` +
                // it while the pile fits the 64 list slots; past them the
                // choice pages, ENGINE.md 100.1: any number of cards looked
                // at, each reachable).
                let mut items: Vec<(u32, Choice)> = Vec::new();
                for (k, &c) in sorted.iter().enumerate() {
                    let d = self.objs[c.i()].def;
                    if k > 0 && self.objs[sorted[k - 1].i()].def == d {
                        continue;
                    }
                    let Some(first) = eligible.iter().position(|&x| x == d) else { continue };
                    // A set pick must leave enough later picks for `need`.
                    if set && eligible.len() - first < need {
                        continue;
                    }
                    items.push((k as u32, Choice::Card(c)));
                }
                let mut extra = Vec::new();
                if !rest && need == 0 {
                    if f.pile.is_empty() {
                        return self.pile_to_battlefield(f, p, onto, reveal);
                    }
                    // Even with no card to pick, ask (pass only): whether a
                    // card matches is hidden from the other player, whose
                    // determinize must find the same decision pending.
                    extra.push(Opt { action: act::PASS, choice: Choice::Pass });
                }
                let kind = match dest {
                    PileDest::Top => DecisionKind::PutOnTop,
                    PileDest::Bottom => DecisionKind::PutOnBottom,
                    PileDest::Graveyard => DecisionKind::PutInGraveyard,
                    // (Hideaway's "exile one face down": a card taken.)
                    // (Onto the battlefield: a card taken, as to a hand.)
                    PileDest::Hand | PileDest::FaceDown | PileDest::BattlefieldTapped => DecisionKind::PutInHand,
                };
                self.ask_paged(Task::Run(f.clone()), f.page, p, kind, act::LIBRARY, act::LIBRARY_N, &items, extra);
                Flow::Suspend
            }
            Op::Shuffle { who } => {
                if let Some(p) = self.who(f, who) {
                    self.shuffle_library(p);
                }
                Flow::Next
            }
            Op::CreateToken { token, n, tapped } => {
                let def = self.db.token_def(token);
                let made = self.create_tokens(def, f.controller, n as u32, tapped);
                f.made = made.first().copied();
                f.made_all = made;
                Flow::Next
            }
            Op::Sacrifice { who, ref filter } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                if self.shielded_from(p, f.controller) {
                    return Flow::Next;
                }
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        self.note(|g| format!("P{p} sacrifices {}", g.name(c)));
                        self.sacrifice(c);
                        Flow::Next
                    }
                    Some(other) => unreachable!("sacrifice answer {other:?}"),
                    None => {
                        let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                        let opts: Vec<Opt> = self
                            .permanents_of(p)
                            .filter(|&c| self.card_matches(filter, c, &ctx))
                            .map(|c| Opt { action: self.perm_action(p, c), choice: Choice::Card(c) })
                            .collect();
                        if opts.is_empty() {
                            return Flow::Next;
                        }
                        self.ask(Task::Run(f.clone()), p, DecisionKind::Sacrifice, opts);
                        Flow::Suspend
                    }
                }
            }
            Op::ShuffleIntoLibrary { who, hand, graveyard } => {
                if let Some(p) = self.who(f, who) {
                    let mut cards: Vec<CardIdx> = Vec::new();
                    if hand {
                        cards.extend(self.hand_sorted(p));
                    }
                    if graveyard {
                        cards.extend(self.zones_of(p).graveyard.iter().copied());
                    }
                    for c in cards {
                        self.move_card(c, Zone::Library, Pos::Top);
                    }
                    self.shuffle_library(p);
                }
                Flow::Next
            }
            Op::PutFromHand { who, ref filter, tapped, optional } => {
                let Some(p) = self.who(f, who) else { return Flow::Next };
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        self.put_onto_battlefield(c, p);
                        if tapped {
                            self.tap(c);
                        }
                        f.made = Some(c);
                        Flow::Next
                    }
                    Some(Choice::Pass) => {
                        f.made = None;
                        Flow::Next
                    }
                    Some(other) => unreachable!("put-from-hand answer {other:?}"),
                    None => {
                        let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                        let mut opts: Vec<Opt> = self
                            .hand_options(p)
                            .into_iter()
                            .filter(|o| matches!(o.choice, Choice::Card(c) if self.card_matches(filter, c, &ctx)))
                            .collect();
                        if self.players[p as usize].hand.is_empty() {
                            return Flow::Next;
                        }
                        // With no matching card, ask anyway (pass only): the
                        // hand is hidden from the other player.
                        if optional || opts.is_empty() {
                            opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                        }
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseHandCard, opts);
                        Flow::Suspend
                    }
                }
            }
            Op::SourceToLibraryTop => {
                if self.live(f.source) && self.objs[f.source.idx.i()].zone == Zone::Battlefield {
                    self.move_card(f.source.idx, Zone::Library, Pos::Top);
                }
                Flow::Next
            }
            Op::RevealHand { whose, to } => {
                let Some(owner) = self.who(f, whose) else { return Flow::Next };
                let looker = match to {
                    Some(w) => match self.who(f, w) {
                        Some(p) => Some(p),
                        None => return Flow::Next,
                    },
                    None => None,
                };
                self.reveal_hand(owner, looker);
                Flow::Next
            }
            Op::ChooseDiscard { chooser, whose, ref filter, optional } => {
                // (`Frame::x`: whether a card was discarded, for "if you do".)
                f.x = 0;
                let (Some(p), Some(owner)) = (self.who(f, chooser), self.who(f, whose)) else { return Flow::Next };
                if self.shielded_from(owner, f.controller) {
                    return Flow::Next;
                }
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        self.note(|g| format!("P{owner} discards {}", g.name(c)));
                        self.discard(c);
                        f.x = 1;
                        Flow::Next
                    }
                    Some(Choice::Pass) => Flow::Next,
                    Some(other) => unreachable!("discard choice {other:?}"),
                    None => {
                        let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                        let hand = self.hand_sorted(owner);
                        let mut opts = Vec::new();
                        for (k, &c) in hand.iter().enumerate() {
                            let d = self.objs[c.i()].def;
                            if k > 0 && self.objs[hand[k - 1].i()].def == d {
                                continue;
                            }
                            debug_assert!(self.knows(p, c), "the chooser has seen the hand");
                            if self.card_matches(filter, c, &ctx) {
                                assert!((k as u16) < act::LIBRARY_N, "hand slot {k} out of range");
                                opts.push(Opt { action: act::LIBRARY + k as u16, choice: Choice::Card(c) });
                            }
                        }
                        if opts.is_empty() {
                            return Flow::Next;
                        }
                        if optional {
                            opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                        }
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseDiscard, opts);
                        Flow::Suspend
                    }
                }
            }
            Op::May { who, skip } => {
                let Some(p) = self.who(f, who) else { return Flow::Jump(skip) };
                match self.answer.take() {
                    Some(Choice::Yes) => Flow::Next,
                    Some(_) => Flow::Jump(skip),
                    None => {
                        let opts = vec![
                            Opt { action: act::PASS, choice: Choice::Pass },
                            Opt { action: act::YES, choice: Choice::Yes },
                        ];
                        self.ask(Task::Run(f.clone()), p, DecisionKind::YesNo, opts);
                        Flow::Suspend
                    }
                }
            }
        }
    }

    /// `p` looks at the top `n` cards of their library (CR 701.18a,
    /// 701.42a): each is keyed for the looker (or revealed to all); the
    /// other player loses track of which is which as `p` holds them
    /// (ENGINE.md 10). They become the frame's pile. (Any `n`: the whole
    /// library when it holds fewer.)
    pub(crate) fn look_top(&mut self, f: &mut Frame, p: PlayerId, n: usize, reveal: bool) {
        let lib = &self.players[self.zp(p as usize)].library;
        let pile: Vec<CardIdx> = lib.iter().rev().take(n).copied().collect();
        for &c in &pile {
            // A forced outcome (zero-core chance_k) swaps the identity in
            // before the card is seen (ENGINE.md 10).
            if reveal {
                self.force_library_card(c, crate::hidden::KEY_REVEAL, p);
            } else {
                self.force_library_card(c, crate::hidden::KEY_LOOK, p);
            }
            if reveal {
                self.reveal(c);
            } else {
                self.learn(p, c);
                let d = self.objs[c.i()].def;
                self.emit_private(crate::hidden::KEY_LOOK, p, d as u64);
            }
        }
        if !reveal {
            self.scramble(p, &pile, false, false);
        }
        self.note(|_| format!("P{p} looks at {} card(s)", pile.len()));
        f.pile = pile;
    }

    /// `owner`'s hand is revealed to everyone (`looker: None`) or looked at
    /// by `looker`: keys per card in definition order (CR 701.16).
    pub(crate) fn reveal_hand(&mut self, owner: PlayerId, looker: Option<PlayerId>) {
        for c in self.hand_sorted(owner) {
            match looker {
                None => self.reveal(c),
                Some(q) => {
                    self.learn(q, c);
                    let d = self.objs[c.i()].def;
                    self.emit_private(crate::hidden::KEY_LOOK, q, d as u64);
                }
            }
        }
        self.note(|_| format!("P{owner}'s hand is seen by {looker:?}"));
    }

    /// The end of a pile's choice of the cards put onto the battlefield
    /// (`onto`): the cards chosen (`f.picked`, in the order chosen) enter
    /// together, tapped (one entry, CR 603.6a: each sees the others enter).
    fn pile_to_battlefield(&mut self, f: &mut Frame, p: PlayerId, onto: bool, reveal: bool) -> Flow {
        if onto {
            let picked = std::mem::take(&mut f.picked);
            self.begin_entering(false);
            self.pile_moving = true;
            for c in picked {
                if self.objs[c.i()].zone == Zone::Library {
                    self.put_from_pile(p, c, PileDest::BattlefieldTapped, reveal);
                }
            }
            self.pile_moving = false;
            self.end_entering();
        }
        Flow::Next
    }

    /// Move a card of the pile to `dest` (it is known to its owner).
    fn put_from_pile(&mut self, p: PlayerId, c: CardIdx, dest: PileDest, reveal: bool) {
        if reveal {
            self.reveal(c);
        }
        match dest {
            PileDest::Top => self.move_card(c, Zone::Library, Pos::Top),
            PileDest::Bottom => self.move_card(c, Zone::Library, Pos::Bottom),
            PileDest::Graveyard => self.move_card(c, Zone::Graveyard, Pos::Top),
            PileDest::Hand => self.move_card(c, Zone::Hand, Pos::Top),
            PileDest::FaceDown => self.move_card(c, Zone::FaceDown, Pos::Top),
            PileDest::BattlefieldTapped => {
                self.entering_tapped = true;
                self.put_onto_battlefield(c, p)
            }
        };
        // A card a replacement shuffles into its library instead (Blightsteel
        // Colossus, CR 614.1a) stays there, revealed, until the pile is placed
        // and the library shuffled (`Game::pile_shuffles`, ENGINE.md 51.4) -
        // at the bottom: where it waits is no place the rules give it (the
        // pile's placement is one action, CR 701.25a), and its slot among the
        // looked-at cards is their order, which only the player placing them
        // knows (`look_top` scrambles it for the others). Left there, every
        // player would see the revealed card at its depth in the pile: the
        // order of the cards still to be placed (ENGINE.md 208).
        if dest == PileDest::Graveyard && self.objs[c.i()].zone == Zone::Library {
            let z = self.zp(self.objs[c.i()].owner as usize);
            let lib = &mut self.players[z].library;
            let i = lib.iter().position(|&x| x == c).expect("a library card is in its owner's library");
            lib.remove(i);
            lib.insert(0, c);
        }
        // (Not a card a replacement shuffled into the library instead:
        // Blightsteel Colossus.)
        let shuffled = dest == PileDest::Graveyard;
        if self.objs[c.i()].zone.is_hidden() && !shuffled {
            self.objs[c.i()].known |= 1 << p;
            self.controller_sees(p, c); // CR 722.3 (ENGINE.md 100.5)
        }
    }

    /// Options of a library search by `p` (CR 701.19): one per definition
    /// among the matching cards, at the slot of its first card in the
    /// library sorted by definition (so the options depend only on the
    /// library's contents, which its owner always knows); `PASS` when the
    /// search may fail or nothing matches.
    pub(crate) fn search_options(&self, p: PlayerId, filter: &crate::db::Filter, may_fail: bool, ctx: &crate::cast::Ctx) -> Vec<Opt> {
        let lib = self.library_sorted(p);
        let mut opts = Vec::new();
        for (i, &c) in lib.iter().enumerate() {
            let d = self.objs[c.i()].def;
            if i > 0 && self.objs[lib[i - 1].i()].def == d {
                continue;
            }
            if self.card_matches(filter, c, ctx) {
                assert!((i as u16) < act::LIBRARY_N, "library slot {i} out of range");
                opts.push(Opt { action: act::LIBRARY + i as u16, choice: Choice::Def(d) });
            }
        }
        if may_fail || opts.is_empty() {
            opts.push(Opt { action: act::PASS, choice: Choice::Pass });
        }
        opts
    }

    /// Put the found card (a card of definition `d` in `p`'s library) where
    /// the search says, then shuffle (CR 701.19, 701.20).
    fn finish_search(&mut self, p: PlayerId, d: DefId, dest: SearchDest, reveal: bool) {
        let c = self.library_sorted(p).into_iter().find(|&c| self.objs[c.i()].def == d).expect("found card");
        // Which card was taken is private (unless revealed): the other
        // player loses track of the library (ENGINE.md 10).
        self.scramble(p, &[], false, true);
        self.note(|g| format!("P{p} finds {}", g.name(c)));
        match dest {
            SearchDest::Hand => {
                self.move_card(c, Zone::Hand, Pos::Top);
                self.objs[c.i()].known |= 1 << p;
                self.controller_sees(p, c); // CR 722.3 (ENGINE.md 100.5)
                if reveal {
                    // (Seen as the search's find, ENGINE.md 140.9; then one of the hand's cards.)
                    self.found_by_search(c);
                    self.reveal(c);
                    self.untrack_found(c);
                }
                self.shuffle_library(p);
            }
            SearchDest::Top => {
                // "Reveal it, then shuffle and put that card on top."
                self.shuffle_library(p);
                self.move_card(c, Zone::Library, Pos::Top);
                self.objs[c.i()].known |= 1 << p;
                self.controller_sees(p, c); // CR 722.3 (ENGINE.md 100.5)
                // (On top, the find is told apart until it is seen, drawn or shuffled: ENGINE.md 140.9.)
                self.found_by_search(c);
                if reveal {
                    self.reveal(c);
                }
            }
            SearchDest::Graveyard => {
                self.found_by_search(c);
                self.move_card(c, Zone::Graveyard, Pos::Top);
                self.shuffle_library(p);
            }
            SearchDest::Battlefield { tapped } => {
                self.found_by_search(c);
                self.put_onto_battlefield(c, p);
                if tapped {
                    self.tap(c);
                }
                self.shuffle_library(p);
            }
        }
    }

    /// Counter a spell or an ability on the stack (CR 701.5a: it is removed
    /// from the stack and doesn't resolve): a spell goes to `dest` (its
    /// owner's graveyard unless the effect says otherwise), an ability
    /// ceases to exist. A spell that can't be countered stays (101.2).
    /// Returns whether it was countered.
    pub(crate) fn counter(&mut self, t: Target, dest: SpellDest) -> bool {
        match t {
            Target::Obj(o) if self.live(o) && self.objs[o.idx.i()].zone == Zone::Stack => {
                if self.spell_uncounterable(o.idx) {
                    self.note(|g| format!("{} can't be countered", g.name(o.idx)));
                    return false;
                }
                self.note(|g| format!("counters {}", g.name(o.idx)));
                match dest {
                    SpellDest::Graveyard => self.move_card(o.idx, Zone::Graveyard, Pos::Top),
                    SpellDest::LibraryTop => self.move_card(o.idx, Zone::Library, Pos::Top),
                    SpellDest::Exile => self.move_card(o.idx, Zone::Exile, Pos::Top),
                    SpellDest::Hand => self.move_card(o.idx, Zone::Hand, Pos::Top),
                };
                true
            }
            Target::Stack(id) => match self.item_index(id) {
                Some(pos) if matches!(self.stack[pos].kind, StackKind::Ability { .. }) => {
                    self.note(|g| format!("counters {}", g.describe_target(t)));
                    self.stack.remove(pos);
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Can't spell `card` be countered: "this spell can't be countered"
    /// (CR 101.2), or its controller controls a permanent saying "spells you
    /// control can't be countered"?
    pub(crate) fn spell_uncounterable(&self, card: CardIdx) -> bool {
        if self.def_of(card).uncounterable {
            return true;
        }
        if !self.marks.is_empty() {
            let r = self.obj_ref(card);
            if self.marks.iter().any(|&(o, m)| o == r && m == crate::game::Mark::Uncounterable) {
                return true;
            }
        }
        let p = self.objs[card.i()].controller;
        // ("Creature spells you control can't be countered": EoE W3.)
        let creature = self.is_creature(card);
        self.permanents_of(p).any(|c| {
            let d = self.abilities(c);
            d.spells_uncounterable || creature && d.w3.creature_spells_uncounterable
        })
    }

    /// Destroy a permanent (CR 701.7): to its owner's graveyard
    /// (indestructible and regeneration hook in here later).
    pub(crate) fn destroy(&mut self, c: crate::ids::CardIdx) {
        if self.indestructible(c) {
            return; // CR 702.12b
        }
        if !self.marks.is_empty() && self.regenerated(c) {
            return; // CR 701.19a
        }
        self.move_card(c, Zone::Graveyard, Pos::Top);
    }
}
