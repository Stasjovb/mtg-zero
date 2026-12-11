//! Edge of Eternities, lane D (ENGINE.md 99.5): the `Ext::EoeD`
//! instructions, and the game facts they read ("dealt damage this turn").

use crate::db::{AbilityDef, CardDef, Filter};
use crate::decision::{act, Choice, DecisionKind, Opt};
use crate::flow::Task;
use crate::game::{Game, Mark};
use crate::layers::{Affected, Until};
use crate::ids::{CardIdx, ObjRef, Target, Zone};
use crate::program::{EoeD, Ext, Op};
use crate::resolve::{Flow, Frame};

/// Does a program read "dealt damage this turn" (`CardDb::watch_damage`)?
fn program_reads_damage(ab: &AbilityDef) -> bool {
    let op_reads = |op: &Op| match op {
        Op::JumpUnlessTarget { filter, .. } => filter_reads_damage(filter),
        _ => false,
    };
    ab.program.iter().any(op_reads)
        || ab.targets.iter().any(|t| filter_reads_damage(&t.filter))
        || ab.modes.as_ref().is_some_and(|m| m.list.iter().any(program_reads_damage))
}

fn filter_reads_damage(f: &Filter) -> bool {
    match f {
        Filter::DealtDamageThisTurn => true,
        Filter::And(a, b) => filter_reads_damage(a) || filter_reads_damage(b),
        Filter::Or(v) => v.iter().any(filter_reads_damage),
        Filter::Not(x) => filter_reads_damage(x),
        _ => false,
    }
}

/// Does a definition read "dealt damage this turn" (its triggered and
/// activated abilities, its spell)?
pub(crate) fn reads_dealt_damage(d: &CardDef) -> bool {
    d.triggers.iter().any(|t| program_reads_damage(&t.ability))
        || d.spell.as_ref().is_some_and(program_reads_damage)
        || d.activated.iter().any(|a| matches!(&a.effect, crate::db::ActEffect::Stack(ab) if program_reads_damage(ab)))
}

impl Game {
    /// Permanent `r` was dealt damage (`Mark::DealtDamage`, this turn).
    pub(crate) fn note_dealt_damage(&mut self, r: ObjRef) {
        let t = self.turn.number as u16;
        match self.marks.iter_mut().find(|(o, m)| *o == r && matches!(m, Mark::DealtDamage(_))) {
            Some(x) => x.1 = Mark::DealtDamage(t),
            None => self.marks.push((r, Mark::DealtDamage(t))),
        }
    }

    /// Was permanent `c` dealt damage this turn (as this object)?
    pub(crate) fn dealt_damage_this_turn(&self, c: CardIdx) -> bool {
        let r = self.obj_ref(c);
        let t = self.turn.number as u16;
        self.marks.iter().any(|&(o, m)| o == r && m == Mark::DealtDamage(t))
    }

    pub(crate) fn exec_eoe_d(&mut self, f: &mut Frame, op: &EoeD) -> Flow {
        match op {
            EoeD::PowerDamageByTarget { by, to, twice_if } => {
                let Some(src) = self.targets_of(f, *by).into_iter().find_map(|t| match t {
                    Target::Obj(o) if self.objs[o.idx.i()].zone == Zone::Battlefield => Some(o),
                    _ => None,
                }) else {
                    return Flow::Next;
                };
                let ctx = crate::cast::Ctx { controller: f.controller, source: Some(f.source) };
                let k = if twice_if.as_ref().is_some_and(|x| self.card_matches(x, src.idx, &ctx)) { 2 } else { 1 };
                // (Twice a power: a derived value, exact in `Wide`.)
                let n = self.power(src.idx).max(0) * k;
                let dmg = self.damage_source_of(src.idx);
                let victims = match to {
                    None => vec![Target::Obj(src)],
                    Some(t) => self.targets_of(f, *t),
                };
                for v in victims {
                    self.deal_damage(dmg, v, n);
                }
                Flow::Next
            }
            EoeD::CountControlled { filter, plus } => {
                // (A card constant plus a count of permanents: exact in i64.)
                f.x = *plus as i64 + self.count_controlled(f.controller, filter) as i64;
                Flow::Next
            }
            EoeD::ApplyPtTimes { on, p, t, n, until } => {
                let n = self.amount(f, *n);
                let (dp, dt) = (*p as crate::num::Wide * n, *t as crate::num::Wide * n);
                if dp != 0 || dt != 0 {
                    // (An effect's numbers: stored amounts, ENGINE.md 100.7.)
                    let (dp, dt) = (self.exact(dp, "an effect's power"), self.exact(dt, "an effect's toughness"));
                    let m = crate::db::Mod::Pt(dp, dt);
                    self.exec_ext(f, &Ext::Apply { on: on.clone(), mods: vec![m], until: *until });
                }
                Flow::Next
            }
            EoeD::ReturnEventCardTapped => {
                f.made = None;
                if let Some(r) = f.ev.obj {
                    let o = &self.objs[r.idx.i()];
                    // The card where it went, or, for "when this dies"
                    // (the event's object as it last existed), the card it
                    // became in the graveyard (one move later; EoE W3).
                    let here = self.live(r) && matches!(o.zone, Zone::Exile | Zone::Graveyard)
                        || o.zone == Zone::Graveyard && r.inc.checked_add(1) == Some(o.inc);
                    if here && !self.is_token(r.idx) {
                        let owner = self.objs[r.idx.i()].owner;
                        self.entering_tapped = true;
                        self.put_onto_battlefield(r.idx, owner);
                        self.entering_tapped = false;
                        f.made = Some(r.idx);
                    }
                }
                Flow::Next
            }
            EoeD::LifeBecomesHalfStarting { who } => {
                if let Some(p) = self.who(f, *who) {
                    // (In `Wide`: exact.)
                    let half = (self.spec.starting_life as crate::num::Wide + 1).div_euclid(2);
                    let diff = half - self.players[p as usize].life as crate::num::Wide;
                    if diff > 0 {
                        self.gain_life(p, diff);
                    } else if diff < 0 {
                        self.lose_life(p, -diff);
                    }
                }
                Flow::Next
            }
            EoeD::MillHalfLibrary { tgt } => {
                for t in self.targets_of(f, *tgt) {
                    if let Target::Player(p) = t {
                        let n = self.players[self.zp(p as usize)].library.len() / 2;
                        self.mill(p, n, false);
                    }
                }
                Flow::Next
            }
            EoeD::LoseHalfLife { who } => {
                if let Some(p) = self.who(f, *who) {
                    // ("Half, rounded up": in `Wide`, exact.)
                    let life = self.players[p as usize].life.max(0) as crate::num::Wide;
                    self.lose_life(p, (life + 1) / 2);
                }
                Flow::Next
            }
            EoeD::DestroyCreaturesToughnessAtMostX => {
                let x = f.spell_x as crate::num::Wide;
                let all: Vec<CardIdx> =
                    self.battlefield.iter().copied().filter(|&c| self.is_creature(c) && self.toughness(c) <= x).collect();
                self.begin_batch();
                for &c in &all {
                    self.destroy(c);
                }
                self.end_batch();
                // (A token ceases to exist there, CR 111.7: not a card.)
                f.picked = all.into_iter().filter(|&c| self.objs[c.i()].zone == Zone::Graveyard && !self.is_token(c)).collect();
                Flow::Next
            }
            EoeD::ReturnOneDestroyedIfXAtLeast { n } => {
                let p = f.controller;
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        if self.objs[c.i()].zone == Zone::Graveyard {
                            self.put_onto_battlefield(c, p);
                        }
                        return Flow::Next;
                    }
                    Some(other) => unreachable!("graveyard choice {other:?}"),
                    None => {}
                }
                if f.spell_x < *n as u32 {
                    return Flow::Next;
                }
                let opts: Vec<Opt> = f
                    .picked
                    .iter()
                    .copied()
                    .filter(|&c| self.objs[c.i()].zone == Zone::Graveyard)
                    .map(|c| Opt { action: self.graveyard_action(p, c), choice: Choice::Card(c) })
                    .collect();
                if opts.is_empty() {
                    return Flow::Next;
                }
                let mut opts = opts;
                opts.sort_by_key(|o| o.action);
                self.ask_object_opts(Task::Run(f.clone()), f.page, p, DecisionKind::ChooseGraveyardCard, opts);
                Flow::Suspend
            }
            EoeD::GainControlUntilEndOfTurn { on } => {
                let p = f.controller;
                for c in self.objs_on(f, on) {
                    let prev = self.objs[c.i()].controller;
                    if prev == p {
                        continue;
                    }
                    if self.w6.seen & crate::eoe_w6::SEEN_W6_CONTROL != 0 {
                        // (Recorded with its duration: EoE W6.)
                        self.w6_control_effect(c, p, true);
                    } else {
                        self.change_control(c, p);
                    }
                    if self.objs[c.i()].controller == p {
                        let r = self.obj_ref(c);
                        self.add_effect(Affected::Obj(r), crate::db::Mod::ControlFrom(prev), Until::EndOfTurn, p);
                        self.note(|g| format!("P{p} gains control of {} until end of turn", g.name(c)));
                    }
                }
                Flow::Next
            }
            EoeD::DestroyCreaturesOfChosenParity => {
                let k = match self.answer.take() {
                    Some(Choice::Number(k)) => k,
                    Some(other) => unreachable!("parity answer {other:?}"),
                    None => {
                        let opts = (0..2u16).map(|k| Opt { action: act::NUMBER + k, choice: Choice::Number(k as u8) }).collect();
                        self.ask(Task::Run(f.clone()), f.controller, DecisionKind::ChooseMode, opts);
                        return Flow::Suspend;
                    }
                };
                self.note(|_| format!("chosen: {}", if k == 1 { "odd" } else { "even" }));
                let all: Vec<CardIdx> = self
                    .battlefield
                    .iter()
                    .copied()
                    .filter(|&c| self.is_creature(c) && self.mana_value_of(c) % 2 == k as u64)
                    .collect();
                self.begin_batch();
                for c in all {
                    self.destroy(c);
                }
                self.end_batch();
                Flow::Next
            }
            EoeD::DelayAboutTarget { k, when, tgt } => {
                if let Some(Target::Obj(o)) = self.targets_of(f, *tgt).into_iter().next() {
                    let ev = crate::triggers::EvCtx { obj: Some(o), ..Default::default() };
                    self.add_delayed(f, *k, *when, ev);
                }
                Flow::Next
            }
            EoeD::SacrificeSourceUnlessTap { filter } => {
                let p = f.controller;
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        self.tap(c);
                        return Flow::Next;
                    }
                    Some(Choice::Pass) => {
                        self.sacrifice_frame_source(f);
                        return Flow::Next;
                    }
                    Some(other) => unreachable!("sacrifice-unless-tap answer {other:?}"),
                    None => {}
                }
                let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                let cands: Vec<CardIdx> = self
                    .permanents_of(p)
                    .filter(|&c| !self.objs[c.i()].tapped && self.card_matches(filter, c, &ctx))
                    .collect();
                if cands.is_empty() {
                    self.sacrifice_frame_source(f);
                    return Flow::Next;
                }
                let mut opts: Vec<Opt> = cands.iter().map(|&c| Opt { action: self.perm_action(p, c), choice: Choice::Card(c) }).collect();
                opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                opts.sort_by_key(|o| o.action);
                self.ask(Task::Run(f.clone()), p, DecisionKind::ChoosePermanent, opts);
                Flow::Suspend
            }
        }
    }

    /// The "until end of turn" control-changing effects about to end
    /// (`Mod::ControlFrom`), the latest first: (object, its controller by
    /// the effect, the controller before it).
    pub(crate) fn control_ending_this_turn(&self) -> Vec<(ObjRef, crate::ids::PlayerId, crate::ids::PlayerId)> {
        let mut v: Vec<(u32, ObjRef, crate::ids::PlayerId, crate::ids::PlayerId)> = self
            .effects
            .iter()
            .filter(|e| e.until == Until::EndOfTurn)
            .filter_map(|e| match (&e.on, &e.m) {
                (Affected::Obj(r), crate::db::Mod::ControlFrom(prev)) => Some((e.ts, *r, e.controller, *prev)),
                _ => None,
            })
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|(_, r, to, prev)| (r, to, prev)).collect()
    }

    /// The control-changing effects ended (CR 514.2): each permanent still
    /// controlled by an effect's player returns to the controller before it
    /// (the latest effect first: an earlier one then sees what the later one
    /// left, CR 613.7). A later control change by another effect stays.
    pub(crate) fn return_control(&mut self, ended: Vec<(ObjRef, crate::ids::PlayerId, crate::ids::PlayerId)>) {
        // (With an Aura's control effect in the game, the "until end of
        // turn" effects are recorded and end together: EoE W6.)
        if self.w6.seen & crate::eoe_w6::SEEN_W6_CONTROL != 0 {
            self.w6_end_eot_control();
            return;
        }
        for (r, to, prev) in ended {
            if self.live(r) && self.objs[r.idx.i()].zone == Zone::Battlefield && self.objs[r.idx.i()].controller == to {
                self.set_control(r.idx, prev);
                self.note(|g| format!("control of {} returns to P{prev}", g.name(r.idx)));
            }
        }
    }

    /// Combat damage from `src` is prevented ("prevent all combat damage
    /// that would be dealt this turn", `Mod::PreventCombatDamage`, CR
    /// 615.1a) unless it can't be ("can't be prevented": Questing
    /// Beast's `combat_unpreventable`).
    pub(crate) fn combat_damage_prevented(&self, src: &crate::game::DamageSource) -> bool {
        let Some(o) = src.obj else { return false };
        self.live(o)
            && self.objs[o.idx.i()].zone == Zone::Battlefield
            && self.flags_of(o.idx).prevent_combat_damage
            && !self.combat_unpreventable(src.controller)
    }

    /// Sacrifice the resolving ability's source if it is still that
    /// permanent under the ability's controller's control (CR 701.21a).
    fn sacrifice_frame_source(&mut self, f: &Frame) {
        let s = f.source;
        if self.live(s) && self.objs[s.idx.i()].zone == Zone::Battlefield && self.objs[s.idx.i()].controller == f.controller {
            self.sacrifice(s.idx);
        }
    }
}
