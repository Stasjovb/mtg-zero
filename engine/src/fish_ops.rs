//! Forgetful Fish (ENGINE.md 281): the `Ext::Fish` instructions its cards
//! need. Same rules as `Op`: named after rules actions, never cards.

use crate::db::Filter;
use crate::decision::{act, Choice, DecisionKind, Opt, Page};
use crate::flow::Task;
use crate::game::{Game, Pos};
use crate::ids::{DefId, PlayerId, Zone};
use crate::resolve::{Flow, Frame};

/// The Forgetful Fish instructions, inside `Ext::Fish`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FishOp {
    /// The controller returns a permanent they control matching `filter` to
    /// its owner's hand, their choice, if they control one (not targeted:
    /// Izzet Boilerworks' "return a land you control to its owner's hand",
    /// CR 400.7). Choice: `ChoosePermanent`, one of the matching permanents.
    ReturnControlledToHand { filter: Filter },
    /// The controller exiles the top `n` cards of their library, face up
    /// (Diminishing Returns' "exile the top ten cards of your library").
    ExileTop { n: u8 },
    /// Each player draws up to `n` cards (Diminishing Returns' "each player
    /// draws up to seven cards"): in APNAP order each chooses a number, 0 to
    /// `n`, and draws that many (CR 101.4; the active player's draws come
    /// first, which matters with a shared library - ENGINE.md 281). Choice:
    /// `NUMBER` + k (`ChooseMode`).
    EachDrawsUpTo { n: u8 },
    /// The controller looks at the top `n` cards of `who`'s library (a
    /// target player's: Portent), as `Op::LookTop` of their own; the pile is
    /// the frame's. Only where that library is the controller's own zone:
    /// shared zones, or targeting themselves (ENGINE.md 281; another
    /// player's own library would need a cloud for its owner, refused
    /// loudly).
    LookTopOf { who: crate::program::Who, n: u8 },
    /// "Choose a card name, then target player mills `mill` cards. If a card
    /// with the chosen name was milled this way, you draw `hit` cards.
    /// Otherwise, you draw `miss` cards." (Predict.) The controller names a
    /// card as the spell resolves, before the mill (CR 608.2c: in printed
    /// order), as a permanent's "as this enters, choose a card name" offers
    /// names: `NameCard` over [`Game::nameable_defs`] (`LIBRARY` + k, the k-th
    /// name, paged past the 64 ids with the page's window in the frame's `i`,
    /// ENGINE.md 100.2) or `PASS`, a name no card of the game has. With
    /// shared zones every card of the list is an object of the game, so the
    /// names are the list's whatever is hidden (ENGINE.md 281). The milled
    /// cards are revealed (`mill(.., forced)`: the effect reads them).
    NameMillDraw { who: crate::program::Who, mill: u8, hit: u8, miss: u8 },
}

impl FishOp {
    /// Does the op read its triggered ability's event?
    pub fn uses_event(&self) -> bool {
        match self {
            FishOp::ReturnControlledToHand { .. } | FishOp::ExileTop { .. } | FishOp::EachDrawsUpTo { .. } => false,
            FishOp::LookTopOf { who, .. } | FishOp::NameMillDraw { who, .. } => *who == crate::program::Who::EventPlayer,
        }
    }
}

impl Game {
    /// Is the pending decision [`FishOp::NameMillDraw`]'s name (its options
    /// are names by [`nameable_defs`](Self::nameable_defs), as a "choose a
    /// card name" as a permanent enters: the encoding's names list and the
    /// heuristic read them so, ENGINE.md 281)?
    pub(crate) fn fish_naming(&self) -> bool {
        matches!(self.agenda.last(), Some(Task::Run(f))
            if matches!(self.db.ability(f.ability).program.get(f.pc as usize),
                Some(crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::NameMillDraw { .. })))))
    }

    /// Ask `p` for [`FishOp::NameMillDraw`]'s name: page `f.i` of the names
    /// ([`nameable_defs`](Self::nameable_defs)) and `PASS`.
    fn ask_fish_name(&mut self, f: &mut Frame, p: PlayerId) -> Flow {
        let items: Vec<(u32, Choice)> = self.nameable_defs().into_iter().enumerate().map(|(i, d)| (i as u32, Choice::Def(d))).collect();
        let pass = vec![Opt { action: act::PASS, choice: Choice::Pass }];
        let page = Page { range: 0, window: f.i };
        self.ask_paged(Task::Run(f.clone()), page, p, DecisionKind::NameCard, act::LIBRARY, act::LIBRARY_N, &items, pass);
        Flow::Suspend
    }
}

impl Game {
    pub(crate) fn exec_fish(&mut self, f: &mut Frame, op: &FishOp) -> Flow {
        match op {
            FishOp::ReturnControlledToHand { filter } => {
                let p = f.controller;
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        self.note(|g| format!("P{p} returns {} to its owner's hand", g.name(c)));
                        self.move_card(c, Zone::Hand, Pos::Top);
                        Flow::Next
                    }
                    Some(other) => unreachable!("return-to-hand answer {other:?}"),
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
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChoosePermanent, opts);
                        Flow::Suspend
                    }
                }
            }
            FishOp::ExileTop { n } => {
                let z = self.zp(f.controller as usize);
                for _ in 0..*n {
                    // (Top first; each card is revealed as it moves.)
                    let Some(&top) = self.players[z].library.last() else { break };
                    self.move_card(top, Zone::Exile, Pos::Top);
                }
                Flow::Next
            }
            FishOp::LookTopOf { who, n } => {
                let Some(q) = self.who(f, *who) else { return Flow::Next };
                let p = f.controller;
                assert!(
                    self.zp(q as usize) == self.zp(p as usize),
                    "LookTopOf: P{p} looking at P{q}'s own library is not supported (ENGINE.md 281)"
                );
                self.look_top(f, p, *n as usize, false);
                Flow::Next
            }
            FishOp::NameMillDraw { who, mill, hit, miss } => {
                let p = f.controller;
                let named: Option<DefId> = match self.answer.take() {
                    Some(Choice::Def(d)) => Some(d),
                    Some(Choice::Pass) => None,
                    Some(Choice::Page(next)) => {
                        f.i = next.window;
                        return self.ask_fish_name(f, p);
                    }
                    Some(other) => unreachable!("name answer {other:?}"),
                    None => return self.ask_fish_name(f, p),
                };
                let name = named.map(|d| crate::sneak_show::face_name(self.db.def(d)).to_string());
                self.note(|_| format!("P{p} names {}", name.as_deref().unwrap_or("a card no card of the game is")));
                let Some(q) = self.who(f, *who) else { return Flow::Next };
                let milled = self.mill(q, *mill as usize, true);
                let hit_it = name.as_deref().is_some_and(|n| milled.iter().any(|&c| self.has_name(c, n)));
                for _ in 0..if hit_it { *hit } else { *miss } {
                    self.draw(p);
                }
                Flow::Next
            }
            FishOp::EachDrawsUpTo { n } => {
                // (`f.i`: the players who chose, in APNAP order.)
                let seat = |g: &Game, i: u32| if i == 0 { g.turn.active } else { crate::ids::opp(g.turn.active) };
                match self.answer.take() {
                    Some(Choice::Number(k)) => {
                        let p = seat(self, f.i);
                        self.note(|_| format!("P{p} draws {k}"));
                        for _ in 0..k {
                            self.draw(p);
                        }
                        f.i += 1;
                        if f.i >= 2 {
                            return Flow::Next;
                        }
                    }
                    Some(other) => unreachable!("draw-up-to answer {other:?}"),
                    None => {}
                }
                let p = seat(self, f.i);
                self.ask_amount(Task::Run(f.clone()), crate::decision::NumberStep::default(), p, DecisionKind::ChooseMode, 0, *n as u64);
                Flow::Suspend
            }
        }
    }
}
