//! The agenda runner, the decision API, the turn structure, priority,
//! mulligans and cleanup (ENGINE.md 4, 5, 11).

use crate::decision::{act, Choice, Decision, DecisionKind, Opt};
use crate::game::{EndReason, Game, Pos, Step};
use crate::ids::{opp, CardIdx, PlayerId, Zone};
use crate::pay::{PayMana, Src};
use crate::resolve::Frame;
use crate::db::EventKind;
use crate::triggers::Event;

/// One unit of pending work (ENGINE.md 4). The agenda is a stack: the last
/// task runs next. Tasks that ask follow ask-or-consume.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Task {
    // setup (CR 103; ENGINE.md 35)
    /// CR 103.1: `p` chooses who takes the first turn.
    PlayDraw { p: PlayerId },
    /// CR 103.2b: `p` may reveal a companion from their sideboard.
    RevealCompanion { p: PlayerId },
    /// CR 103.3, 103.5: the libraries are shuffled and the opening hands
    /// drawn.
    DrawHands,
    /// CR 116.2g: `p` paid {3}: their companion is put into their hand.
    CompanionToHand { p: PlayerId },
    MulliganDeclare { p: PlayerId },
    MulliganRun,
    MulliganBottom { p: PlayerId, left: u8 },
    // turn structure (CR 500-514)
    BeginTurn,
    /// "You may skip that turn instead" (Time Vault): `p`'s turn is about
    /// to begin while `vault` is tapped (ENGINE.md 28).
    MaySkipTurn { p: PlayerId, vault: CardIdx },
    BeginStep,
    NextStep,
    /// Before priority: SBAs and triggers until stable (CR 117.5), then ask.
    Priority,
    SbaCheck { keep: Vec<CardIdx> },
    /// (`page`: the page of the order decision, ENGINE.md 100.2.)
    PutTriggers { page: crate::decision::Page },
    /// Miracle (CR 702.94a): may `p` reveal `card`, the first card they drew
    /// this turn? (Asked before the next priority.)
    MiracleReveal { p: PlayerId, card: CardIdx },
    /// The `n` draws of an instruction left after a miracle question (CR
    /// 702.94a), in event group `ev`; `step`: then the draw step's
    /// beginning event (`Game::queue_miracle`).
    DrawRest { p: PlayerId, n: u32, ev: u32, step: bool },
    /// CR 616.1: `p` orders an opponent's "create a token instead" and their
    /// own "draw that many plus `plus` instead" on one draw
    /// (`Game::draw_order`).
    DrawOrder { p: PlayerId, plus: u32, ev: u32, step: bool },
    /// CR 702.52a, 616.1: may `p` replace their next draw with a dredge
    /// ability of a card in their graveyard (`Game::dredge_choice`), in event
    /// group `ev`; the draws left and the draw step's event are a
    /// `Task::DrawRest` under it. `forced`: `p` chose to apply dredge first
    /// among a one-card instruction's replacements (`Task::DrawOrder`): which
    /// card's, then (`step`) the draw step's beginning event.
    Dredge { p: PlayerId, ev: u32, step: bool, forced: bool },
    /// CR 613.7m: the active player orders the timestamps of the objects
    /// given ones simultaneously since `first` (`Game::order_timestamps`).
    OrderTimestamps { first: u32, settled: bool, picked: Vec<CardIdx> },
    /// (`page`: the page of the priority decision, ENGINE.md 100.2.)
    PriorityAsk { page: crate::decision::Page },
    // combat (CR 508-510)
    /// (`next`: the first position among the attacking player's permanents
    /// still to offer; `i`, `att`: the potential blocker's and the attacker's
    /// places, any number: ENGINE.md 100.4.8.)
    DeclareAttackers { next: u32 },
    DeclareBlockers { i: u32 },
    CombatDamage { first: bool, att: u32 },
    /// (`step`: where the amount's digits stand, ENGINE.md 100.2.)
    AssignDamage { att: CardIdx, j: u32, left: u64, step: crate::decision::NumberStep },
    // cleanup (CR 514)
    CleanupDiscard,
    CleanupRest,
    // casting and the stack (CR 601, 608)
    /// (`page`: the page of the decision, ENGINE.md 100.2.)
    ChooseTargets { id: u32, req: u8, page: crate::decision::Page },
    CastPay { id: u32 },
    CastDone { id: u32 },
    PayMana(Box<PayMana>),
    Resolve,
    Run(Frame),
    FinishResolve { id: u32 },
    // activated abilities (CR 602, 605)
    ActPay { id: u32 },
    /// (`early`: `Game::pay_costs`' picks once its taps, counter, crew and
    /// early sacrifice are paid.)
    /// (`order`: a cost whose parts the player orders, CR 601.2h; ENGINE.md
    /// 100.4.9.)
    PayCosts { id: u32, picked: Vec<CardIdx>, early: Option<u32>, order: Option<Box<crate::cost_order::Order>> },
    /// The rest of the total cost of a spell whose mana can't be spent, paid
    /// by its convoke's creatures (and improvise's artifacts) tapped: the
    /// picks so far, in battlefield order (CR 113.6e, 601.2h, 702.51a;
    /// `Game::convoke_pay`, ENGINE.md 220.1).
    ConvokePay { id: u32, picked: Vec<CardIdx> },
    CastOption { id: u32 },
    CastAlt { id: u32 },
    Divide { id: u32, step: crate::decision::NumberStep },
    ChooseModes { id: u32 },
    ManaNow { src: Src, step: crate::decision::NumberStep },
    /// (`only`: the mana's spending restriction, kept in the pool, CR
    /// 106.6; ENGINE.md 99.12.)
    ManaNowPick { p: PlayerId, prods: Vec<[u8; 6]>, only: crate::db::Spend, page: crate::decision::Page },
    /// "As this enters, choose a creature type" (CR 614.12, 205.3m) for
    /// `card`, its number's `step` (`Game::ask_number`; ENGINE.md 124.2).
    ChooseCreatureType { card: CardIdx, step: crate::decision::NumberStep },
    /// Mana abilities activated with priority (`DecisionKind::ActivateMana`;
    /// `card`: the permanent whose ability is asked next; `again`: one was
    /// activated, so `PASS` ends it; ENGINE.md 100.4.3).
    ActivateMana { p: PlayerId, card: Option<CardIdx>, again: bool },
    /// CR 601.2g: mana abilities activated while spell `id` is cast, its total cost determined (601.2f) and not yet
    /// paid (601.2h) (`DecisionKind::CastMana`; `card`: the permanent whose ability is asked next; `again`: one was
    /// activated; `cast_mana.rs`, ENGINE.md 231).
    /// (`after`: in the payment search, the card of the feeding ability the step activated last, its raw index - the
    /// next ones in increasing card order, ENGINE.md 231.4; 0 otherwise. `sac`: then, the permanent that card's
    /// activations sacrificed last - its next ones sacrifice a later one, ENGINE.md 247.1; `None` otherwise.)
    CastMana { id: u32, card: Option<CardIdx>, again: bool, after: u32, sac: Option<CardIdx> },
    /// Devour land (CR 702.82a): the lands chosen so far, in battlefield
    /// order (ENGINE.md 99.12).
    Devour { card: CardIdx, picked: Vec<CardIdx> },
    /// The rest of a priority mana ability's cost (ENGINE.md 28).
    ManaNowCosts { src: Src, sac: Option<CardIdx>, x: u32, taps: Vec<CardIdx> },
    // entering the battlefield (CR 614.12)
    /// (`page`: the page of a paged choice, ENGINE.md 100.2.)
    AsEnters { card: CardIdx, page: crate::decision::Page },
    /// Exile graveyard cards for delve (CR 702.66).
    Delve { id: u32 },
    /// Discard a land for Mox Diamond to enter, or not.
    EnterByDiscard { id: u32 },
    /// Mox Diamond put onto the battlefield other than by resolving: discard
    /// a land card (it enters, under `controller`) or not (its owner's
    /// graveyard).
    EnterByDiscardAny { card: CardIdx, controller: PlayerId, tapped: bool },
    /// CR 303.4f: an Aura put onto the battlefield other than by resolving
    /// (Animate Dead returned from exile): `controller` chooses, as it
    /// enters, the creature card in a graveyard it enchants; it waits in its
    /// zone meanwhile.
    EnterAura { card: CardIdx, controller: PlayerId, tapped: bool, page: crate::decision::Page },
    /// CR 616.1: `chooser` orders the replacement effects of `card`'s move
    /// from `from` (exiled for now): `results` the reachable results.
    ChooseReplacement { card: crate::ids::ObjRef, from: Zone, results: u8, void: Option<crate::db::Counter>, chooser: PlayerId },
    /// Announce X (CR 601.2b, 107.3).
    ChooseX { id: u32, step: crate::decision::NumberStep },
    /// "As an additional cost, choose a creature you control or a warped
    /// creature card you own in exile" (CR 601.2h; ENGINE.md 99.14): an
    /// exiled card (`ChooseExiled`, `PASS` = a creature instead), then, with
    /// `perm`, a creature (`ChoosePermanent`).
    ChooseForCost { id: u32, perm: bool, page: crate::decision::Page },
    /// Which player or planeswalker an attacking creature attacks (CR
    /// 508.1b, 508.4).
    AttackTarget { card: CardIdx },
    /// Which face of a card to cast or play (CR 712.11b, 712.12, 715.3;
    /// `mask`: `decision::FACE_*` bits).
    ChooseFace { p: PlayerId, card: CardIdx, mask: u8 },
    /// Which activated ability of permanent `card` `p` activates, among its
    /// abilities from the fourth on (CR 602.2: one with more abilities than
    /// its `ACTIVATE` slots; EoE W3). Choice: `ChooseMode`, `LIBRARY` + place
    /// - 3 (the list block holds the definition with the ability and its
    /// index there), paged past 64 (`page`; ENGINE.md 100.2).
    ChooseAbility { p: PlayerId, card: CardIdx, page: crate::decision::Page },
    /// Which card of `p`'s graveyard Priority's `Choice::FromGraveyard`
    /// casts or plays (ENGINE.md 100.5). Choice: `ChooseGraveyardCard`,
    /// `LIBRARY` + the card's slot in the graveyard list, its cast or play
    /// as Priority offered it; answered as Priority's answer.
    GraveyardCast { p: PlayerId },
    /// Which colours the mana spent to cast `spell` was, among the sets its
    /// payment can spend (bit m of `sets`: the WUBRG set m; CR 106.1b, 601.2h;
    /// ENGINE.md 100.5.1). Choice: `ChooseColorsSpent`, `NUMBER` + the set.
    ColorsSpent { p: PlayerId, spell: crate::ids::ObjRef, sets: u32 },
    /// CR 601.2a-b: which permission casts graveyard card `card` (face
    /// `face`; `cast::route`).
    ChooseRoute { p: PlayerId, card: CardIdx, face: Option<crate::ids::DefId> },
    /// CR 603.6a: the innermost waiting entry's choices are made (the tasks
    /// above this one); its permanents' `Enters` events are matched together
    /// (`Game::enters_together`).
    EntersTogether,
    /// What a permanent that may enter as a copy copies (CR 707.5), then
    /// it enters (`note`: its `Enters` event's).
    EnterAsCopy { card: CardIdx, note: u32, since: u32, page: crate::decision::Page },
    /// New targets for a copy of a spell (`copy`, CR 707.10c) or a spell
    /// whose controller may choose new targets (115.7), from its target `k`
    /// on.
    CopyTargets { id: u32, k: u8, copy: bool, page: crate::decision::Page },
    /// Announce how many times an additional cost is paid (CR 601.2b:
    /// replicate, squad, offspring).
    ChooseTimes { id: u32, step: crate::decision::NumberStep },
    /// Splice cards from hand onto the spell (CR 702.47a, 601.2b): one card
    /// per decision, `PASS` = no more.
    Splice { id: u32 },
    /// A special action whose cost was just paid (CR 116.2; M7d).
    Special { p: PlayerId, card: CardIdx, sp: crate::db::Special },
    /// Opening-hand actions (CR 103.6): `p` may begin the game with a card
    /// on the battlefield; `exile` cards still to exile from hand for it.
    Opening { p: PlayerId, exile: u8 },
    /// Emerge (CR 702.119): choose the permanent to sacrifice (`sac`: false),
    /// or sacrifice it once the mana is paid (601.2h).
    Emerge { id: u32, sac: bool },
    /// A unit test's paged choice or big number (`decision::tests`, ENGINE.md
    /// 100.1): asks through `ask_paged_ranges` or `ask_number` and logs the
    /// answer. No game asks it.
    #[cfg(test)]
    Probe(Box<crate::decision::tests::Probe>),
}

/// Without a decision for this many tasks, the engine is looping.
const TASK_BUDGET: u32 = 2_000_000;

/// Free mulligans a player may take at most (Forgetful Fish, ENGINE.md 281;
/// an engine cap, not the format's).
pub(crate) const FREE_MULLIGANS_MAX: u8 = 8;

impl Game {
    // ---- the decision API (ENGINE.md 11) -----------------------------------

    pub fn pending_decision(&self) -> Option<&Decision> {
        self.pending.as_ref()
    }

    /// The player to decide; `None` iff the game is over.
    pub fn to_move(&self) -> Option<PlayerId> {
        // (Who decides: the controlling player during a controlled turn,
        // CR 722.4; the decision's ids stay the controlled player's.)
        self.pending.as_ref().map(|d| self.decider_of(d.player))
    }

    /// Legal action ids, ascending, no duplicates; empty iff the game is over.
    pub fn legal_actions(&self, out: &mut Vec<u16>) {
        out.clear();
        if let Some(d) = &self.pending {
            out.extend(d.options.iter().map(|o| o.action));
        }
    }

    /// Per-seat result for zero-core's `SearchGame::result`: 1 / 0 for a
    /// win, 0.5 each for a draw; all zero while the game runs.
    pub fn result_values(&self) -> [f32; 2] {
        match self.outcome {
            Some(o) => match o.winner {
                Some(w) => {
                    let mut r = [0.0; 2];
                    r[w as usize] = 1.0;
                    r
                }
                // (A draw; an aborted game has no result and is dropped by
                // self-play: 0.5 each is what a driver that doesn't drop it
                // would see.)
                None => [0.5, 0.5],
            },
            None => [0.0; 2],
        }
    }

    /// What `action` means for the pending decision (logs, debugging).
    pub fn describe_action(&self, action: u16) -> Option<String> {
        let d = self.pending.as_ref()?;
        d.choice_of(action).map(|c| format!("{:?} P{}: {}", d.kind, d.player, self.describe_choice(c)))
    }

    /// Take `action` for the pending decision and run to the next decision.
    /// Chance keys revealed on the way are appended to `chance`.
    pub fn apply(&mut self, action: u16, chance: &mut Vec<u64>) -> Result<(), String> {
        let d = self.pending.as_ref().ok_or_else(|| "no decision is pending".to_string())?;
        let choice = d.choice_of(action).ok_or_else(|| format!("illegal action {action} for {:?}", d.kind))?;
        self.pending = None;
        // (where this answer's play-by-play starts, for the spectator view: ENGINE.md 191; nothing in play reads it)
        self.log_mark = self.log.as_ref().map_or(0, |l| l.len());
        // (this answer's public looks at a hand, for the fuzz's private-key check: ENGINE.md 206; nothing in play reads them)
        self.hand_looks.clear();
        if self.loop_open.is_some() {
            self.loop_answer(action);
        }
        match (self.page, choice) {
            // "Next page" of a choice whose permanents page (ENGINE.md
            // 100.4.8): the asking task, on the agenda, asks that page.
            (Some(_), Choice::Page(p)) => self.page = Some(p),
            _ => {
                self.page = None;
                self.answer = Some(choice);
            }
        }
        self.decisions = self.exact_inc(self.decisions, "decisions");
        self.advance();
        chance.append(&mut self.keys);
        Ok(())
    }

    /// Run tasks until a decision is pending or the game is over.
    pub(crate) fn advance(&mut self) {
        let mut budget = TASK_BUDGET;
        while self.pending.is_none() && self.outcome.is_none() {
            let t = self.agenda.pop().expect("the agenda is never empty while the game runs");
            self.run_task(t);
            if self.loop_open.is_some() {
                self.loop_progress();
            }
            budget -= 1;
            assert!(budget > 0, "engine loop: {TASK_BUDGET} tasks without a decision");
        }
        if self.outcome.is_some() {
            self.pending = None;
            self.answer = None;
            self.page = None;
            self.agenda.clear();
        }
        // "You may look at the top card of your library any time" (Bolas's
        // Citadel): before any decision, its controller knows it. (Priority,
        // whose options name the top card, looks before computing them:
        // `priority_ask`. No other decision's options read a top card its
        // controller has not seen, so a queued outcome of this look changes
        // none; debug builds check it, ENGINE.md 74.)
        if self.seen & crate::game::SEEN_TOP != 0 && self.outcome.is_none() && self.look_tops() && cfg!(debug_assertions) {
            let mut c = self.clone();
            c.keys.clear();
            c.refresh_pending();
            assert_eq!(c.pending, self.pending, "a forced look at a top card changed the pending decision");
        }
        if self.turn_controller.is_some() {
            self.sync_controller_view(); // CR 722.3 (ENGINE.md 99.14)
        }
        self.canon_hand_knowledge();
    }

    /// Ask `player` (ENGINE.md 4): push the asker back and set the decision,
    /// or answer a single option directly (`auto_single`). A choice naming a
    /// permanent past slot 95 (`perm_action`'s last id) pages its permanents,
    /// the page kept by the engine (`Game::page`; ENGINE.md 100.4.8: every
    /// permanent reachable, docs/shortcuts.md 26.11.6): a "next page" answer
    /// runs the asking task again, which asks the same choice, showing that
    /// page.
    pub(crate) fn ask(&mut self, task: Task, player: PlayerId, kind: DecisionKind, options: Vec<Opt>) {
        // A payment whose options must leave it completable (a cost whose
        // parts the player orders, the mana before it: ENGINE.md 100.4.9).
        let options = self.completing(&task, options);
        if self.perms_past_slots(player, &options) {
            let page = self.page.unwrap_or(crate::decision::Page::FIRST);
            self.ask_ranges(task, page, player, kind, &[], options, true);
            return;
        }
        self.page = None;
        self.ask_options(task, player, kind, options);
    }

    /// [`ask`](Self::ask) of options already filtered by `completing` (the 601.2g step's, ENGINE.md 231).
    pub(crate) fn ask_completed(&mut self, task: Task, player: PlayerId, kind: DecisionKind, options: Vec<Opt>) {
        if self.perms_past_slots(player, &options) {
            let page = self.page.unwrap_or(crate::decision::Page::FIRST);
            self.ask_ranges(task, page, player, kind, &[], options, true);
            return;
        }
        self.page = None;
        self.ask_options(task, player, kind, options);
    }

    /// [`ask`](Self::ask) with the options' ids as they are.
    pub(crate) fn ask_options(&mut self, task: Task, player: PlayerId, kind: DecisionKind, mut options: Vec<Opt>) {
        // A mana ability past the pool's 255 of a type: the options may have
        // been built from it read as 255, so none is shown or answered - the
        // game ends aborted (ENGINE.md 147.1; `advance` clears the agenda).
        if let Some(why) = self.mana_past_bound() {
            self.abort(|| why);
            return;
        }
        assert!(!options.is_empty(), "{kind:?} with no options");
        // A graveyard card's option outside Priority: its slot in the
        // decision's graveyard list (ENGINE.md 65.10).
        self.name_graveyard_options(player, kind, &mut options);
        options.sort_by_key(|o| o.action);
        assert!(
            options.windows(2).all(|w| w[0].action < w[1].action),
            "{kind:?}: duplicate action ids {options:?}"
        );
        debug_assert!(options.iter().all(|o| (o.action as usize) < crate::decision::NUM_ACTIONS));
        // Within a loop action's activation: the decision recorded, and the
        // options whose every completion its taker took here withheld
        // (loops.rs, ENGINE.md 147.2).
        if self.loop_open.is_some() {
            self.loop_ask(player, &mut options);
        }
        self.agenda.push(task);
        if options.len() == 1 && self.spec.auto_single && !self.no_auto {
            self.loop_answer(options[0].action);
            // The decision is answered here, so no node of the search sees
            // it; that its decider had no alternative is a fact the next
            // signature would otherwise not show (it may depend on hidden
            // cards: no castable spell in hand), so it is keyed (ENGINE.md
            // 10).
            // In the worlds of an observer who is neither the player nor its
            // decider, the key is the answer as that observer sees it
            // (ENGINE.md 160, 161): `forced_answer_seen`.
            let payload = match self.observer {
                Some(o) if o != player && o != self.decider_of(player) => Self::forced_answer_seen(kind, options[0].action),
                _ => Some(((kind as u64) << 16) | options[0].action as u64),
            };
            if let Some(payload) = payload {
                self.emit_public(crate::hidden::KEY_AUTO, player, payload);
                if kind == DecisionKind::PayMana && options[0].action != act::PASS && self.observer.is_some_and(|o| o != player && o != self.decider_of(player)) {
                    self.order_forced_picks(player);
                }
            }
            self.answer = Some(options[0].choice);
            return;
        }
        self.pending = Some(Decision { player, kind, options, stage: crate::decision::Stage::One });
    }

    /// The key just emitted is another player's forced pick of a payment's source (`KEY_AUTO`, `PayMana`, not its
    /// `PASS`) in an observer's world: it takes its place among the forced picks keyed just before it, by value.
    /// Forced picks that follow each other with nothing keyed between them are one action to the observer - no
    /// decision of anyone falls between them, and the state after them shows the same sources picked - but their
    /// order is the order of the payer's classes of sources, which reads cards the observer doesn't see: two
    /// face-down permanents of one identity are twins (one class, `pay_twins`), of two identities two classes, so
    /// worlds dealing those identities differently forced the same picks in two orders and were keyed apart with
    /// nothing between them for the observer (ENGINE.md 248.7).
    pub(crate) fn order_forced_picks(&mut self, player: PlayerId) {
        use crate::hidden::{key_kind, key_payload, key_player, KEY_AUTO};
        let pick = |k: u64| {
            key_kind(k) == KEY_AUTO && key_player(k) == player && key_payload(k) >> 16 == DecisionKind::PayMana as u64 && key_payload(k) & 0xFFFF != act::PASS as u64
        };
        let mut i = self.keys.len() - 1;
        while i > 0 && pick(self.keys[i - 1]) && self.keys[i - 1] > self.keys[i] {
            self.keys.swap(i - 1, i);
            i -= 1;
        }
    }

    /// The `KEY_AUTO` payload of another player's forced answer (a decision
    /// with one option, `auto_single`) in the worlds of an observer who
    /// doesn't make that player's decisions (ENGINE.md 160, 161); `None`: no
    /// key. The observer sees what the answer makes public, never whether
    /// the player had a choice, nor which hidden card's slot held the card
    /// it took:
    /// * a mana activation with priority (`ActivateMana`, a mode the
    ///   observer doesn't see, 160): its end is no event (the player keeps
    ///   priority, CR 117.3c, as after a chosen `PASS`, which has no key),
    ///   and a lone source's activation is `HIDDEN` - the mode's kind and a
    ///   hand source's slot masked; the activation shows what it does;
    /// * an action naming a card the observer doesn't see by its place
    ///   (`names_unseen_place`: a hand slot, a hand card's ability, a slot
    ///   of a library, a pile looked at or a sideboard): the kind with the
    ///   action masked (`MASKED_ACTION`). The place reads the other hidden
    ///   cards (a hand slot's index counts the cards sorted before it); the
    ///   card itself, once it goes public (exiled, discarded, revealed),
    ///   reaches the observer by the move's own keys (`KEY_REVEAL`,
    ///   `KEY_TOLD`). A chosen answer naming such a place is an edge of the
    ///   player's node, never a key;
    /// * any other answer (a pass of priority, a permanent, a stack object,
    ///   a number, a player): public, keyed as it is - no node of the
    ///   observer's tree shows it, and two worlds whose forced answers
    ///   differ there must stay keyed apart.
    pub(crate) fn forced_answer_seen(kind: DecisionKind, action: u16) -> Option<u64> {
        if kind == DecisionKind::ActivateMana {
            return (action != act::PASS).then_some(crate::hidden::HIDDEN);
        }
        let action = if Self::names_unseen_place(kind, action) { crate::hidden::MASKED_ACTION } else { action as u64 };
        Some(((kind as u64) << 16) | action)
    }

    /// Whether `action` of a `kind` decision names a card by a place another
    /// player doesn't see (ENGINE.md 161): the decider's hand slots and hand
    /// cards' abilities, and the `LIBRARY` ids of the decisions whose list is
    /// a hidden one's - a library sorted by definition (a search, naming a
    /// card), a looked-at or revealed pile sorted by definition (masked even
    /// when revealed: equal keys there mean an equal pile, so the same forced
    /// answer), the sideboard. The other `LIBRARY` ids are public lists: a
    /// graveyard list's (65.10) and another player's revealed hand
    /// (`ChooseDiscard`).
    pub(crate) fn names_unseen_place(kind: DecisionKind, action: u16) -> bool {
        use DecisionKind as K;
        let within = |base: u16, n: u16| (base..base + n).contains(&action);
        within(act::HAND, act::HAND_N)
            || within(act::HAND_ABILITY, act::HAND_N)
            || within(act::LIBRARY, act::LIBRARY_N)
                && matches!(
                    kind,
                    K::SearchLibrary
                        | K::PutOnTop
                        | K::PutOnBottom
                        | K::PutInGraveyard
                        | K::PutInHand
                        | K::PutOntoBattlefield
                        | K::NameCard
                        | K::RevealCompanion
                        | K::Sideboard
                )
    }

    pub(crate) fn run_task(&mut self, t: Task) {
        match t {
            Task::PlayDraw { p } => self.play_draw(p),
            Task::RevealCompanion { p } => self.reveal_companion(p),
            Task::DrawHands => self.draw_hands(),
            Task::CompanionToHand { p } => self.companion_to_hand(p),
            Task::MulliganDeclare { p } => self.mulligan_declare(p),
            Task::MulliganRun => self.mulligan_run(),
            Task::MulliganBottom { p, left } => self.mulligan_bottom(p, left),
            Task::BeginTurn => self.begin_turn(),
            Task::MaySkipTurn { p, vault } => self.may_skip_turn(p, vault),
            Task::BeginStep => self.begin_step(),
            Task::NextStep => self.next_step(),
            Task::Priority => {
                self.agenda.push(Task::PriorityAsk { page: crate::decision::Page::FIRST });
                self.agenda.push(Task::SbaCheck { keep: Vec::new() });
            }
            Task::SbaCheck { keep } => self.sba_check(keep),
            Task::MiracleReveal { p, card } => self.miracle_reveal(p, card),
            Task::DrawRest { p, n, ev, step } => self.draw_rest(p, n, ev, step),
            Task::DrawOrder { p, plus, ev, step } => self.draw_order(p, plus, ev, step),
            Task::Dredge { p, ev, step, forced } => self.dredge_choice(p, ev, step, forced),
            Task::OrderTimestamps { first, settled, picked } => self.order_timestamps(first, settled, picked),
            Task::PutTriggers { page } => self.put_triggers(page),
            Task::PriorityAsk { page } => self.priority_ask(page),
            Task::DeclareAttackers { next } => self.declare_attackers(next),
            Task::DeclareBlockers { i } => self.declare_blockers(i),
            Task::CombatDamage { first, att } => self.combat_damage(first, att),
            Task::AssignDamage { att, j, left, step } => self.assign_damage(att, j, left, step),
            Task::CleanupDiscard => self.cleanup_discard(),
            Task::CleanupRest => self.cleanup_rest(),
            Task::ChooseTargets { id, req, page } => self.choose_targets(id, req, page),
            Task::CastPay { id } => self.cast_pay(id),
            Task::CastDone { id } => self.cast_done(id),
            Task::PayMana(pm) => self.pay_mana(pm),
            Task::Resolve => self.resolve_top(),
            Task::Run(f) => self.run_frame(f),
            Task::FinishResolve { id } => self.finish_resolve(id),
            Task::ActPay { id } => self.act_pay(id),
            Task::PayCosts { id, picked, early, order: None } => self.pay_costs(id, picked, early),
            Task::PayCosts { id, picked, order: Some(o), .. } => self.pay_order(id, picked, o),
            Task::ConvokePay { id, picked } => self.convoke_pay(id, picked),
            Task::CastOption { id } => self.cast_option(id),
            Task::CastAlt { id } => self.cast_alt(id),
            Task::Divide { id, step } => self.divide(id, step),
            Task::ChooseModes { id } => self.choose_modes(id),
            Task::ManaNow { src, step } => self.mana_now(src, step),
            Task::ManaNowPick { p, prods, only, page } => self.mana_now_pick(p, prods, only, page),
            Task::ActivateMana { p, card, again } => self.activate_mana(p, card, again),
            Task::CastMana { id, card, again, after, sac } => self.cast_mana(id, card, again, after, sac),
            Task::ManaNowCosts { src, sac, x, taps } => self.mana_now_costs(src, sac, x, taps),
            Task::AsEnters { card, page } => self.as_enters(card, page),
            Task::ChooseCreatureType { card, step } => self.choose_creature_type(card, step),
            Task::Devour { card, picked } => self.devour(card, picked),
            Task::Delve { id } => self.delve(id),
            Task::EnterByDiscard { id } => self.enter_by_discard(id),
            Task::EnterByDiscardAny { card, controller, tapped } => self.enter_by_discard_any(card, controller, tapped),
            Task::EnterAura { card, controller, tapped, page } => self.enter_aura(card, controller, tapped, page),
            Task::ChooseReplacement { card, from, results, void, chooser } => self.choose_replacement(card, from, results, void, chooser),
            Task::ChooseX { id, step } => self.choose_x(id, step),
            Task::ChooseForCost { id, perm, page } => self.choose_for_cost(id, perm, page),
            Task::AttackTarget { card } => self.choose_attack_target(card),
            Task::ChooseFace { p, card, mask } => self.choose_face(p, card, mask),
            Task::ChooseAbility { p, card, page } => self.choose_ability(p, card, page),
            Task::GraveyardCast { p } => self.graveyard_cast(p),
            Task::ColorsSpent { p, spell, sets } => self.colors_spent(p, spell, sets),
            Task::ChooseRoute { p, card, face } => self.choose_route(p, card, face),
            Task::EntersTogether => self.enters_together(),
            Task::EnterAsCopy { card, note, since, page } => self.enter_as_copy(card, note, since, page),
            Task::CopyTargets { id, k, copy, page } => self.copy_targets(id, k, copy, page),
            Task::ChooseTimes { id, step } => self.choose_times(id, step),
            Task::Splice { id } => self.choose_splice(id),
            Task::Special { p, card, sp } => self.special_action(p, card, sp),
            Task::Opening { p, exile } => self.opening_actions(p, exile),
            Task::Emerge { id, sac } => self.emerge(id, sac),
            #[cfg(test)]
            Task::Probe(p) => self.run_probe(*p),
        }
    }

    // ---- mulligans (CR 103.5) ----------------------------------------------

    fn mulligan_declare(&mut self, p: PlayerId) {
        let pl = &self.players[p as usize];
        if !pl.kept {
            match self.answer.take() {
                Some(Choice::Yes) => self.players[p as usize].mulligan_declared = true,
                Some(_) => self.players[p as usize].kept = true,
                None => {
                    if pl.mulligans >= self.spec.hand_size {
                        self.players[p as usize].kept = true;
                    } else {
                        let opts = vec![
                            Opt { action: act::PASS, choice: Choice::Pass },
                            Opt { action: act::YES, choice: Choice::Yes },
                        ];
                        self.ask(Task::MulliganDeclare { p }, p, crate::decision::DecisionKind::Mulligan, opts);
                        return;
                    }
                }
            }
        }
        if p == self.turn.starting {
            self.agenda.push(Task::MulliganDeclare { p: opp(p) });
        } else {
            self.agenda.push(Task::MulliganRun);
        }
    }

    fn mulligan_run(&mut self) {
        let order = [self.turn.starting, opp(self.turn.starting)];
        let takers: Vec<PlayerId> =
            order.iter().copied().filter(|&p| self.players[p as usize].mulligan_declared).collect();
        if takers.is_empty() {
            return; // everyone kept
        }
        for &p in &takers {
            let free = self.free_mulligan(p);
            let pl = &mut self.players[p as usize];
            pl.mulligan_declared = false;
            if free {
                pl.free_mulligans += 1;
            } else {
                pl.mulligans += 1;
            }
            let hand = pl.hand.clone();
            for c in hand {
                self.move_card(c, Zone::Library, Pos::Top);
            }
            self.shuffle_library(p);
            for _ in 0..self.spec.hand_size {
                self.draw(p);
            }
            self.note(|g| format!("P{p} takes mulligan {}", g.players[p as usize].mulligans));
        }
        // Next round after everyone has bottomed; bottoms in turn order.
        self.agenda.push(Task::MulliganDeclare { p: self.turn.starting });
        for &p in takers.iter().rev() {
            let n = self.players[p as usize].mulligans;
            self.agenda.push(Task::MulliganBottom { p, left: n });
        }
    }

    /// Is `p`'s mulligan of its current hand free (Forgetful Fish,
    /// `GameSpec::free_mulligan`, ENGINE.md 281)? A hand with fewer than `lo`
    /// or more than `hi` lands, before `p`'s first regular mulligan; at most
    /// [`FREE_MULLIGANS_MAX`] of them (an engine cap: the game's length stays
    /// bounded - after it, a mulligan is a regular one).
    fn free_mulligan(&self, p: PlayerId) -> bool {
        let Some((lo, hi)) = self.spec.free_mulligan else { return false };
        let pl = &self.players[p as usize];
        if pl.mulligans > 0 || pl.free_mulligans >= FREE_MULLIGANS_MAX {
            return false;
        }
        let lands = pl.hand.iter().filter(|&&c| self.def_of(c).is(crate::db::types::LAND)).count();
        lands < lo as usize || lands > hi as usize
    }

    fn mulligan_bottom(&mut self, p: PlayerId, left: u8) {
        if let Some(Choice::Card(c)) = self.answer.take() {
            self.scramble(p, &[], true, false); // a private choice (ENGINE.md 10)
            self.move_card(c, Zone::Library, Pos::Bottom);
            if left > 1 {
                self.agenda.push(Task::MulliganBottom { p, left: left - 1 });
            }
            return;
        }
        if left == 0 || self.players[p as usize].hand.is_empty() {
            return;
        }
        let opts = self.hand_options(p);
        self.ask(Task::MulliganBottom { p, left }, p, DecisionKind::MulliganBottom, opts);
    }

    // ---- turns and steps (CR 500-514) --------------------------------------

    fn begin_turn(&mut self) {
        // CR 500.7: extra turns are inserted; the normal order goes on from
        // the last normal turn.
        let next = if self.turn.number == 0 {
            self.turn.normal = self.turn.starting;
            self.turn.starting
        } else if let Some(p) = self.extra_turns.pop() {
            p
        } else {
            self.turn.normal = opp(self.turn.normal);
            self.turn.normal
        };
        if self.turn.number >= self.spec.max_turns {
            self.end_game(None, EndReason::TurnLimit);
            return;
        }
        // "If you would begin your turn while this artifact is tapped, you
        // may skip that turn instead" (a replacement effect, CR 614.10: the
        // turn is skipped, the next one is computed as usual).
        let vault = self
            .permanents_of(next)
            .find(|&c| self.objs[c.i()].tapped && self.abilities(c).skip_turn_untap);
        match vault {
            Some(vault) => self.agenda.push(Task::MaySkipTurn { p: next, vault }),
            None => self.start_turn(next),
        }
    }

    /// Time Vault's choice (ENGINE.md 28): skip the turn and untap it, or
    /// begin the turn.
    fn may_skip_turn(&mut self, p: PlayerId, vault: CardIdx) {
        match self.answer.take() {
            Some(Choice::Yes) => {
                self.note(|g| format!("P{p} skips a turn to untap {}", g.name(vault)));
                self.untap(vault);
                self.agenda.push(Task::BeginTurn);
            }
            Some(_) => self.start_turn(p),
            None => {
                let opts = vec![Opt { action: act::PASS, choice: Choice::Pass }, Opt { action: act::YES, choice: Choice::Yes }];
                self.ask(Task::MaySkipTurn { p, vault }, p, DecisionKind::YesNo, opts);
            }
        }
    }

    /// `next`'s turn begins (CR 500.1).
    fn start_turn(&mut self, next: PlayerId) {
        // CR 731.2: the previous turn's active player's spells decide
        // whether day becomes night or night becomes day (checked as the
        // untap step's second part, below).
        let prev_spells = (self.turn.number > 0).then(|| self.players[self.turn.active as usize].spells_cast);
        self.turn.number += 1;
        self.turn.active = next;
        // CR 722.1: a player-controlling effect applies to the next turn the
        // player takes, all of it, until the next turn begins.
        self.turn_controller = self.next_turn_controller[next as usize].take().filter(|&q| q != next);
        self.turn.extra_combats = 0;
        self.turn.after_combat = Step::Main2;
        self.turn.step = Step::Untap;
        let n = self.turn.number;
        for pl in &mut self.players {
            pl.attacked_with.clear();
            pl.draw_step_draws = 0;
            pl.left_battlefield = false;
            pl.drawn = 0;
            pl.spells_cast = 0;
            pl.noncreature_cast = 0;
            pl.gained_life = false;
            pl.artifact_entered = false;
            pl.life_gained = 0;
            pl.lost_life = false;
        }
        // "Until your next turn" ends as that turn begins (CR 611.2b).
        self.players[next as usize].flash_sorceries = false;
        self.end_until_next_turn(next);
        // ("Until your next turn, whenever ..." ends as that turn begins;
        // "whenever ... this turn" ended in the cleanup step, 514.2.)
        if !self.temp_triggers.is_empty() {
            self.temp_triggers.retain(|t| t.controller != next);
        }
        self.resolved.clear();
        self.done_once.clear();
        if !self.marks.is_empty() {
            // Facts about objects that are gone (CR 400.7).
            let marks = std::mem::take(&mut self.marks);
            self.marks = marks.into_iter().filter(|&(r, _)| self.live(r)).collect();
        }
        self.discarded.clear();
        self.lki_counters.clear();
        self.lki_copy.clear();
        self.lki_attached.clear();
        self.lki_damage.clear();
        self.lki_qualities.clear();
        self.lki_toughness.clear();
        self.prune_lki_power();
        self.prune_ref_lki();
        self.w3.lki_host.clear();
        self.w3.lki_loss.clear();
        self.spell_lki.clear();
        self.loop_taken.clear();
        debug_assert!(self.loop_open.is_none(), "an activation open across turns");
        // Permissions end with their turn, or when the card moves.
        let perms = std::mem::take(&mut self.permissions);
        self.permissions = perms
            .into_iter()
            .filter(|p| {
                p.turn.is_none_or(|t| {
                    if t & crate::resolve_tail2::PERM_LATER != 0 {
                        true
                    } else if t & (crate::resolve_tail2::PERM_UNTIL_TURNS | crate::resolve_tail3::PERM_UNTIL_END_STEP) != 0 {
                        // (Through the end of the player's k-th turn: their
                        // count once this turn begins.)
                        let k = t & !(crate::resolve_tail2::PERM_UNTIL_TURNS | crate::resolve_tail3::PERM_UNTIL_END_STEP);
                        let turns = self.players[p.player as usize].turns + (p.player == next) as u32;
                        turns < k || turns == k && p.player == next
                    } else {
                        t >= n
                    }
                }) && self.live(p.card)
            })
            .collect();
        let pl = &mut self.players[next as usize];
        pl.last_turn = n;
        pl.turns += 1;
        pl.lands_played = 0;
        self.note(|_| format!("turn {n}: P{next}"));
        if let (Some(spells), Some(_)) = (prev_spells, self.day) {
            self.day_night_turn(spells);
        }
        self.agenda.push(Task::BeginStep);
    }

    /// Turn-based actions of the current step, then priority (CR 117.3a).
    fn begin_step(&mut self) {
        let ap = self.turn.active;
        self.turn.priority = ap;
        self.turn.passes = 0;
        match self.turn.step {
            Step::Setup => unreachable!("setup is not a step"),
            Step::Untap => {
                // CR 502.1: first, phasing (EoE W3).
                if !self.w3.phased.is_empty() {
                    self.phase_in_untap(ap);
                }
                // CR 502.3; no player gets priority (502.4). "Doesn't untap
                // during your untap step"; a stun counter is removed instead
                // of untapping (122.1d).
                let mine: Vec<CardIdx> = self.permanents_of(ap).collect();
                for c in mine {
                    // CR 701.39b: an exerted permanent doesn't untap during
                    // its controller's next untap step.
                    if !self.marks.is_empty() {
                        let r = self.obj_ref(c);
                        if let Some(i) = self.marks.iter().position(|&m| m == (r, crate::game::Mark::Exerted)) {
                            self.marks.remove(i);
                            continue;
                        }
                    }
                    // ("<Permanents> don't untap during their controllers'
                    // untap steps", Choke: ENGINE.md 270.3.)
                    if self.objs[c.i()].tapped
                        && !self.abilities(c).no_untap
                        && !(self.w6.seen & crate::eoe_w6::SEEN_W6_NO_UNTAP != 0 && self.w6_no_untap(c))
                        && !self.untap_prevented(c)
                    {
                        self.untap(c);
                    }
                }
                self.agenda.push(Task::NextStep);
            }
            Step::Draw => {
                // CR 504.1; the starting player skips their first draw (103.8a).
                let queued = self.agenda.len();
                let cut = if self.turn.number > 1 { self.draw_instruction(ap, 1, true) } else { crate::game::Drew::Done };
                match cut {
                    // (Interrupted by a miracle question with draws left, a
                    // replacement's, or by a question about the order of
                    // replacements: the step's event after them.)
                    crate::game::Drew::Miracle(card, left) if left > 0 => self.queue_miracle(ap, card, left, true),
                    crate::game::Drew::Asked => {}
                    crate::game::Drew::Miracle(card, _) => {
                        self.event(Event::player(EventKind::BeginningOfDrawStep, ap));
                        self.queue_miracle(ap, card, 0, false);
                    }
                    crate::game::Drew::Done => self.event(Event::player(EventKind::BeginningOfDrawStep, ap)),
                }
                let tasks = self.agenda.split_off(queued);
                self.agenda.push(Task::Priority);
                self.agenda.extend(tasks);
            }
            Step::DeclareAttackers => {
                self.agenda.push(Task::Priority);
                self.agenda.push(Task::DeclareAttackers { next: 0 });
            }
            Step::DeclareBlockers => {
                self.agenda.push(Task::Priority);
                self.agenda.push(Task::DeclareBlockers { i: 0 });
            }
            Step::FirstStrikeDamage => {
                self.agenda.push(Task::Priority);
                self.agenda.push(Task::CombatDamage { first: true, att: 0 });
            }
            Step::CombatDamage => {
                self.agenda.push(Task::Priority);
                self.agenda.push(Task::CombatDamage { first: false, att: 0 });
            }
            Step::Cleanup => {
                self.turn.cleanup_again = false;
                // "At the beginning of the next cleanup step" (514.3a: a
                // trigger then gives priority, and another cleanup follows).
                if !self.delayed.is_empty() {
                    self.fire_delayed();
                }
                self.agenda.push(Task::CleanupRest);
                self.agenda.push(Task::CleanupDiscard);
            }
            Step::Upkeep | Step::Main1 | Step::BeginCombat | Step::EndCombat | Step::Main2 | Step::End => {
                // "At the beginning of ..." triggers (CR 503.1a, 505.1,
                // 507.1, 513.1a): the active player is the subject.
                let kind = match self.turn.step {
                    Step::Upkeep => Some(EventKind::BeginningOfUpkeep),
                    Step::Main1 => Some(EventKind::BeginningOfPrecombatMain),
                    Step::BeginCombat => Some(EventKind::BeginningOfCombat),
                    Step::End => Some(EventKind::BeginningOfEndStep),
                    _ => None,
                };
                // CR 714.3c: as the precombat main phase begins, its player
                // puts a lore counter on each Saga they control (a
                // turn-based action).
                if self.turn.step == Step::Main1 {
                    self.lore_turn_action(ap);
                }
                if let Some(k) = kind {
                    self.event(Event::player(k, ap));
                }
                // CR 725.2: "at the beginning of the upkeep of the player who
                // has the initiative, that player ventures into Undercity".
                if self.turn.step == Step::Upkeep && self.initiative == Some(ap) {
                    let ev = crate::triggers::EvCtx { player: Some(ap), ..Default::default() };
                    self.initiative_trigger(ap, crate::dungeon::UPKEEP, ev);
                }
                // CR 724.2: "at the beginning of the monarch's end step, that
                // player draws a card" (the monarch's inherent triggered
                // ability).
                if self.turn.step == Step::End && self.monarch == Some(ap) {
                    let ev = crate::triggers::EvCtx { player: Some(ap), ..Default::default() };
                    self.monarch_trigger(ap, crate::dungeon::MONARCH_END_STEP, ev);
                }
                // Delayed triggered abilities whose moment it is (603.7).
                if !self.delayed.is_empty() {
                    self.fire_delayed();
                }
                self.agenda.push(Task::Priority);
            }
        }
    }

    /// End the current step (mana empties, CR 500.4) and begin the next.
    fn next_step(&mut self) {
        for p in &mut self.players {
            p.pool.clear();
        }
        self.pool_restr.clear();
        let next = match self.turn.step {
            Step::Setup => unreachable!(),
            Step::Untap => Step::Upkeep,
            Step::Upkeep => Step::Draw,
            // CR 500.8: combat phases added after the beginning phase or
            // the postcombat main phase come directly after it; the turn
            // goes on with the phase that came next there.
            Step::Draw if self.turn.extra_combats > 0 => {
                self.turn.extra_combats -= 1;
                self.turn.after_combat = Step::Main1;
                Step::BeginCombat
            }
            Step::Draw => Step::Main1,
            // (Combat phases added after the precombat main phase follow
            // its combat phase: they are combat phases one after another.)
            Step::Main1 => Step::BeginCombat,
            Step::BeginCombat => Step::DeclareAttackers,
            Step::DeclareAttackers => {
                // CR 508.8: if no creature was declared as an attacker or put
                // onto the battlefield attacking, skip blockers and damage;
                // one that has left combat since still counts (ENGINE.md
                // 151.4). (A creature attacking now was one or the other.)
                let had = std::mem::take(&mut self.turn.had_attackers);
                if had || self.battlefield.iter().any(|&c| self.objs[c.i()].attacking) {
                    Step::DeclareBlockers
                } else {
                    Step::EndCombat
                }
            }
            Step::DeclareBlockers => {
                if self.first_strike_step_needed() {
                    Step::FirstStrikeDamage
                } else {
                    Step::CombatDamage
                }
            }
            Step::FirstStrikeDamage => Step::CombatDamage,
            Step::CombatDamage => Step::EndCombat,
            Step::EndCombat => {
                self.remove_from_combat(); // CR 511.3
                if self.turn.extra_combats > 0 {
                    // CR 500.8: an additional combat phase follows.
                    self.turn.extra_combats -= 1;
                    Step::BeginCombat
                } else {
                    match std::mem::replace(&mut self.turn.after_combat, Step::Main2) {
                        Step::Untap => {
                            self.agenda.push(Task::BeginTurn);
                            return;
                        }
                        s => s,
                    }
                }
            }
            Step::Main2 if self.turn.extra_combats > 0 => {
                self.turn.extra_combats -= 1;
                self.turn.after_combat = Step::End;
                Step::BeginCombat
            }
            Step::Main2 => Step::End,
            Step::End => Step::Cleanup,
            Step::Cleanup => {
                if self.turn.cleanup_again {
                    Step::Cleanup
                } else if self.turn.extra_combats > 0 {
                    // (After the ending phase: the turn ends after them.)
                    self.turn.extra_combats -= 1;
                    self.turn.after_combat = Step::Untap;
                    Step::BeginCombat
                } else {
                    self.agenda.push(Task::BeginTurn);
                    return;
                }
            }
        };
        self.turn.step = next;
        self.agenda.push(Task::BeginStep);
    }

    // ---- priority (CR 117) -------------------------------------------------

    fn priority_ask(&mut self, page: crate::decision::Page) {
        let p = self.turn.priority;
        match self.answer.take() {
            None => {
                // Bolas's Citadel: the options name the top card of the
                // library by what it is (cast it, play it, its faces), so its
                // controller looks at a new top card before they are
                // computed, not after (`advance`'s look): a look's queued
                // outcome (`force_chance`) may give the card another identity,
                // and the options must be that card's (ENGINE.md 74).
                if self.seen & crate::game::SEEN_TOP != 0 {
                    let _ = self.look_tops();
                }
                // (Exiled cards to play and graveyard abilities: every one,
                // paged past their ids, ENGINE.md 100.2.)
                let (opts, exile, gy) = self.priority_options(p);
                let ranges = [
                    crate::decision::PagedRange::new(act::EXILE, act::EXILE_N, &exile),
                    crate::decision::PagedRange::new(act::GY_ABILITY, act::GY_ABILITY_N, &gy),
                ];
                self.ask_paged_ranges(Task::PriorityAsk { page }, page, p, DecisionKind::Priority, &ranges, opts);
            }
            Some(Choice::Page(next)) => self.agenda.push(Task::PriorityAsk { page: next }),
            Some(Choice::Pass) => {
                self.turn.passes += 1;
                if self.turn.passes >= 2 {
                    // CR 117.4: all players passed in succession.
                    self.turn.passes = 0;
                    if self.stack.is_empty() {
                        self.agenda.push(Task::NextStep);
                    } else {
                        self.agenda.push(Task::Priority);
                        self.agenda.push(Task::Resolve);
                    }
                } else {
                    // CR 117.3d
                    self.turn.priority = opp(p);
                    self.agenda.push(Task::Priority);
                }
            }
            Some(Choice::Play(c)) => {
                // Special action (CR 116.2a, 305.1); the player keeps priority.
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                self.play_land(p, c, None);
            }
            Some(Choice::Cast(c)) => {
                // CR 117.3c: after casting, the caster receives priority.
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                self.begin_cast(p, c);
            }
            Some(Choice::CastFace(c)) => {
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                let face = self.other_face(c).expect("a card with another face");
                self.begin_cast_face(p, c, Some(face));
            }
            Some(Choice::PlayFace(c)) => {
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                self.play_face(p, c);
            }
            Some(Choice::Faces(c, mask)) => {
                // Both faces can be cast or played: which one is the next
                // decision (CR 712.11b, 712.12, 715.3). The card will be
                // public either way, so it is revealed now (a refreshed
                // decision must find the same card, ENGINE.md 10).
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                self.reveal(c);
                self.agenda.push(Task::ChooseFace { p, card: c, mask });
            }
            Some(Choice::Ability(c, slot)) => {
                // CR 117.3c also after activating (and 605.3a: a mana
                // ability leaves priority where it is).
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                // (The fourth slot of a permanent with more abilities than
                // slots: which of the fourth and later ones, EoE W3.)
                if self.paged_slot(c, slot) {
                    self.agenda.push(Task::ChooseAbility { p, card: c, page: crate::decision::Page::FIRST });
                } else {
                    self.begin_activate(p, c, slot);
                }
            }
            Some(Choice::Yes) => {
                // Activate mana abilities (CR 605.3a, 117.1d; ENGINE.md
                // 100.4.3): an action, after which the player keeps
                // priority (605.3b; the first asked offers no `PASS`, so an
                // activation follows).
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                self.agenda.push(Task::ActivateMana { p, card: None, again: false });
            }
            Some(Choice::Companion) => {
                // A special action (CR 116.2g); the player keeps priority
                // (116.3).
                self.turn.passes = 0;
                self.agenda.push(Task::Priority);
                self.begin_companion(p);
            }
            // A cast or play from the graveyard: which card is the next
            // decision (ENGINE.md 100.5), answered as Priority's.
            Some(Choice::FromGraveyard) => self.graveyard_cast(p),
            Some(other) => unreachable!("priority answer {other:?}"),
        }
    }

    /// `Task::GraveyardCast`: ask `p` which graveyard card Priority's
    /// `Choice::FromGraveyard` casts or plays (the options Priority had for
    /// them, renamed to the graveyard list's ids: ENGINE.md 65.10, 100.5);
    /// the answer is Priority's (`priority_ask`).
    fn graveyard_cast(&mut self, p: PlayerId) {
        match self.answer.take() {
            None | Some(Choice::FromGraveyard) => {
                let opts = self.graveyard_cast_options(p);
                self.ask(Task::GraveyardCast { p }, p, DecisionKind::ChooseGraveyardCard, opts);
            }
            Some(c) => {
                self.answer = Some(c);
                self.priority_ask(crate::decision::Page::FIRST);
            }
        }
    }

    // ---- cleanup (CR 514) --------------------------------------------------

    fn cleanup_discard(&mut self) {
        let ap = self.turn.active;
        if let Some(Choice::Card(c)) = self.answer.take() {
            self.discard(c);
        }
        if self.players[ap as usize].hand.len() > self.spec.max_hand as usize && !self.no_max_hand(ap) {
            let opts = self.hand_options(ap);
            self.ask(Task::CleanupDiscard, ap, DecisionKind::Discard, opts);
        }
    }

    fn cleanup_rest(&mut self) {
        // CR 514.2: damage wears off and "until end of turn" effects end,
        // simultaneously. (Damage marked, not 704.5h's record of deathtouch
        // damage dealt since the last check: the check below reads it and
        // ends it, ENGINE.md 151.1.)
        for &c in &self.battlefield {
            self.objs[c.i()].damage = 0;
        }
        self.end_turn_effects();
        // CR 514.3a: an SBA or a trigger -> priority, then another cleanup.
        if self.sba_needed() || !self.waiting.is_empty() || self.state_triggers_due() {
            self.turn.cleanup_again = true;
            self.agenda.push(Task::Priority);
        } else {
            // (The check found nothing to perform: still a check, 704.3.)
            self.clear_deathtouch_records();
            self.agenda.push(Task::NextStep);
        }
    }
}
