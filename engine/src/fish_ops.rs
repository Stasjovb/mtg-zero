//! Forgetful Fish (ENGINE.md 281): the `Ext::Fish` instructions its cards
//! need. Same rules as `Op`: named after rules actions, never cards.

use crate::db::{types, Filter};
use crate::decision::{act, Choice, DecisionKind, Opt, Page};
use crate::flow::Task;
use crate::game::{Game, Pos};
use crate::ids::{CardIdx, DefId, PlayerId, Zone};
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
    /// `who` may put a card matching `filter` from their hand onto the
    /// battlefield (Metamorphose's "that opponent may put an artifact,
    /// creature, enchantment, or land card from their hand onto the
    /// battlefield"; not cast, and a land put so is no land play, CR 305.4).
    /// Choice: `ChooseHandCard`, a matching card or `PASS`; asked whenever
    /// the hand holds a card (a hand with none of the kind is hidden: only
    /// `PASS` then), as Show and Tell's (ENGINE.md 123).
    MayPutFromHand { who: crate::program::Who, filter: Filter },
    /// "Choose a land type and a basic land type. Each land of the first
    /// chosen type becomes the second chosen type until end of turn."
    /// (Vision Charm.) As it resolves the controller chooses the land type
    /// (CR 205.3i): one a land on the battlefield has (`ChooseMode`, `NUMBER`
    /// + its index in `eoe_w2::LAND_TYPES`) or `PASS`, one no land has
    /// (nothing changes); then the basic land type (`ChooseColor`, `NUMBER` +
    /// k, W U B R G = Plains Island Swamp Mountain Forest, as "as this land
    /// enters, choose a basic land type"). Each land of the first type now
    /// (CR 611.2c) gets an until-end-of-turn `Mod::Types { subtypes: [the
    /// basic type], replace: true }`: its land types become that type, its
    /// rules text's abilities are gone and it has the type's mana ability
    /// (CR 305.7: [`Game::land_type_set`]). `f.i`: 0 while the land type is
    /// asked, then 1 + its index.
    LandTypeBecomesBasic,
    /// "Change the text of target <spell or> permanent by replacing all
    /// instances of one color word with another or one basic land type with
    /// another <until end of turn>." (Mind Bend; Crystal Spray, CR 612.) As
    /// it resolves the controller chooses the word (`ChooseMode`, `NUMBER` +
    /// its index in `eoe_w2::LAND_TYPES`, as Vision Charm's land type) among
    /// the basic land type words of the target's text now
    /// ([`Game::text_land_words`]: a basic land's type line, Dandan's
    /// Islands), or `PASS`: any other word, which changes nothing - a colour
    /// word too, as no card of the Fish list reads colour (docs/shortcuts.md);
    /// then the new basic land type (`ChooseColor`, `NUMBER` + k, W U B R G,
    /// not the word's own). The target gets `Mod::TextSwap` until end of turn
    /// (`until_eot`) or for as long as it is on the battlefield. A spell's
    /// text has no such word: a permanent spell's text change would not
    /// follow it onto the battlefield (CR 400.7). `f.i`: 0 while the word is
    /// asked, then 1 + its index.
    ChangeText { tgt: u8, until_eot: bool },
}

/// Does a spell ability set lands' land types ([`FishOp::LandTypeBecomesBasic`],
/// in its program or a mode's)? The table then keeps the basic land cards'
/// abilities for such lands (`CardDb::land_type_defs`).
pub(crate) fn sets_land_types(ab: &crate::db::AbilityDef) -> bool {
    let has = |p: &[crate::program::Op]| p.iter().any(|op| matches!(op, crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::LandTypeBecomesBasic))));
    let has = |p: &[crate::program::Op]| {
        has(p) || p.iter().any(|op| matches!(op, crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::ChangeText { .. }))))
    };
    has(&ab.program) || ab.modes.as_ref().is_some_and(|m| m.list.iter().any(|x| has(&x.program)))
}

/// The basic land types in `CardDb::land_type_defs`' order (the choice's
/// `NUMBER` + k).
const BASIC_TYPES: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

impl FishOp {
    /// Does the op read its triggered ability's event?
    pub fn uses_event(&self) -> bool {
        match self {
            FishOp::ReturnControlledToHand { .. } | FishOp::ExileTop { .. } | FishOp::EachDrawsUpTo { .. } | FishOp::LandTypeBecomesBasic | FishOp::ChangeText { .. } => false,
            FishOp::LookTopOf { who, .. } | FishOp::NameMillDraw { who, .. } | FishOp::MayPutFromHand { who, .. } => {
                *who == crate::program::Who::EventPlayer
            }
        }
    }
}

impl Game {
    /// The definition whose abilities land `c` has when an effect set its
    /// land types to a basic land type (CR 305.7: the abilities of its rules
    /// text are gone, and it has that type's mana ability, 305.6): the
    /// table's basic land card of that type (`CardDb::land_type_defs`), by
    /// the latest such effect on it ([`FishOp::LandTypeBecomesBasic`]'s
    /// `Mod::Types { replace: true }` with a basic land type: no other
    /// lowering sets a basic land type, `Lowerer::set_subtype`). `None` in a
    /// table without such a card, or with no effects.
    #[inline]
    pub(crate) fn land_type_set(&self, c: CardIdx) -> Option<DefId> {
        if self.db.land_type_defs.is_empty() || self.effects.is_empty() || self.objs[c.i()].zone != Zone::Battlefield {
            return None;
        }
        let r = self.obj_ref(c);
        let set = self.effects.iter().rev().filter(|e| e.on == crate::layers::Affected::Obj(r)).find_map(|e| match &e.m {
            crate::db::Mod::Types { subtypes, replace: true, .. } => {
                subtypes.iter().find_map(|s| self.db.land_type_defs.iter().find(|x| x.0 == *s).map(|x| x.1))
            }
            _ => None,
        });
        if set.is_some() || !self.text_changed(c) {
            return set;
        }
        // A basic land whose type line's land type a text change made
        // another (layer 3, under the layer-4 effects above; CR 612, Mind
        // Bend): that type's basic land (its mana ability, CR 305.6).
        let d = self.db.def(self.objs[c.i()].def);
        if d.supertypes & crate::db::supertypes::BASIC == 0 {
            return None;
        }
        d.subtypes.iter().find_map(|&t| {
            let u = self.text_subtype(c, t);
            if u == t {
                return None;
            }
            self.db.land_type_defs.iter().find(|x| x.0 == u).map(|x| x.1)
        })
    }

    /// Has `c` (on the battlefield) a text-changing effect ([`FishOp::ChangeText`]'s `Mod::TextSwap`)?
    #[inline]
    pub(crate) fn text_changed(&self, c: CardIdx) -> bool {
        if self.effects.is_empty() || self.objs[c.i()].zone != Zone::Battlefield {
            return false;
        }
        let r = self.obj_ref(c);
        self.effects.iter().any(|e| e.on == crate::layers::Affected::Obj(r) && matches!(e.m, crate::db::Mod::TextSwap { .. }))
    }

    /// The basic land type word `s` of `c`'s text as the text changes on it
    /// left it (`Mod::TextSwap`, layer 3, by timestamp: each reads the text
    /// the earlier ones left, CR 613.7).
    pub(crate) fn text_subtype(&self, c: CardIdx, s: u16) -> u16 {
        if !self.text_changed(c) {
            return s;
        }
        let r = self.obj_ref(c);
        let mut v: Vec<&crate::layers::Effect> = self.effects.iter().filter(|e| e.on == crate::layers::Affected::Obj(r)).collect();
        v.sort_by_key(|e| e.ts);
        v.iter().fold(s, |s, e| match e.m {
            crate::db::Mod::TextSwap { from, to } if from == s => to,
            _ => s,
        })
    }

    /// Filter `f` of `c`'s rules text (Dandan's "defending player controls an
    /// Island", "you control no Islands") with its land type words as the
    /// text changes on `c` left them (CR 612).
    pub(crate) fn text_filter<'a>(&self, c: CardIdx, f: &'a Filter) -> std::borrow::Cow<'a, Filter> {
        if !self.text_changed(c) {
            return std::borrow::Cow::Borrowed(f);
        }
        fn remap(g: &Game, c: CardIdx, f: &Filter) -> Filter {
            match f {
                Filter::Subtype(s) => Filter::Subtype(g.text_subtype(c, *s)),
                Filter::And(a, b) => Filter::And(Box::new(remap(g, c, a)), Box::new(remap(g, c, b))),
                Filter::Or(v) => Filter::Or(v.iter().map(|x| remap(g, c, x)).collect()),
                Filter::ControllerControlsNone(a) => Filter::ControllerControlsNone(Box::new(remap(g, c, a))),
                other => other.clone(),
            }
        }
        std::borrow::Cow::Owned(remap(self, c, f))
    }

    /// The basic land type words of permanent `c`'s text now ([`FishOp::ChangeText`]'s choice): a basic land's
    /// type line's, its rules text's (Dandan's attack restriction and state trigger: "Island"), as the text changes
    /// on it left them. None off the battlefield; not a landcycling keyword's (Remote Isle, Lonely Sandbar: it
    /// works only from a hand, where the card is a new object, CR 400.7).
    pub(crate) fn text_land_words(&self, c: CardIdx) -> Vec<u16> {
        if self.objs[c.i()].zone != Zone::Battlefield {
            return Vec::new();
        }
        fn walk(f: &Filter, out: &mut Vec<u16>) {
            match f {
                Filter::Subtype(s) => out.push(*s),
                Filter::And(a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                Filter::Or(v) => v.iter().for_each(|x| walk(x, out)),
                Filter::ControllerControlsNone(a) => walk(a, out),
                _ => {}
            }
        }
        let d = self.db.def(self.objs[c.i()].def);
        let mut printed: Vec<u16> = Vec::new();
        if d.supertypes & crate::db::supertypes::BASIC != 0 {
            printed.extend(d.subtypes.iter().copied());
        }
        if let Some(f) = &d.lc.attack_unless {
            walk(f, &mut printed);
        }
        for t in &d.triggers[..d.delayed_base as usize] {
            if let (crate::db::EventKind::State, crate::db::TrigPred::Source(f)) = (t.event, &t.pred) {
                walk(f, &mut printed);
            }
        }
        let basic = |s: u16| self.db.land_type_defs.iter().any(|x| x.0 == s);
        let mut out: Vec<u16> = printed.into_iter().filter(|&s| basic(s)).map(|s| self.text_subtype(c, s)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Ask `p` for [`FishOp::ChangeText`]'s new basic land type (`ChooseColor`, `NUMBER` + k, W U B R G): another
    /// than the word's (`LAND_TYPES[f.i - 1]`).
    fn ask_other_basic_land_type(&mut self, f: &mut Frame, p: PlayerId) -> Flow {
        let from = crate::eoe_w2::LAND_TYPES[f.i as usize - 1];
        let opts = (0..5u16)
            .filter(|&k| BASIC_TYPES[k as usize] != from)
            .map(|k| Opt { action: act::NUMBER + k, choice: Choice::Number(k as u8) })
            .collect();
        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseColor, opts);
        Flow::Suspend
    }

    /// Ask `p` for [`FishOp::LandTypeBecomesBasic`]'s basic land type
    /// (`ChooseColor`, `NUMBER` + k, W U B R G).
    fn ask_basic_land_type(&mut self, f: &mut Frame, p: PlayerId) -> Flow {
        let opts = (0..5u16).map(|k| Opt { action: act::NUMBER + k, choice: Choice::Number(k as u8) }).collect();
        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseColor, opts);
        Flow::Suspend
    }

    /// Is the pending decision [`FishOp::NameMillDraw`]'s name (its options
    /// are names by [`nameable_defs`](Self::nameable_defs), as a "choose a
    /// card name" as a permanent enters: the encoding's names list and the
    /// heuristic read them so, ENGINE.md 281)?
    pub(crate) fn fish_naming(&self) -> bool {
        matches!(self.agenda.last(), Some(Task::Run(f))
            if matches!(self.db.ability(f.ability).program.get(f.pc as usize),
                Some(crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::NameMillDraw { .. })))))
    }

    /// Is the pending decision [`FishOp::ReturnControlledToHand`]'s land (Izzet
    /// Boilerworks; the heuristic's answer, `az::bots`)?
    pub(crate) fn fish_returning_land(&self) -> bool {
        matches!(self.agenda.last(), Some(Task::Run(f))
            if matches!(self.db.ability(f.ability).program.get(f.pc as usize),
                Some(crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::ReturnControlledToHand { .. })))))
    }

    /// Is the pending decision [`FishOp::EachDrawsUpTo`]'s amount (the
    /// heuristic's answer, `az::bots`)?
    pub(crate) fn fish_drawing_up_to(&self) -> bool {
        matches!(self.agenda.last(), Some(Task::Run(f))
            if matches!(self.db.ability(f.ability).program.get(f.pc as usize),
                Some(crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::EachDrawsUpTo { .. })))))
    }

    /// Is the pending decision [`FishOp::LandTypeBecomesBasic`]'s land type
    /// or basic land type (Vision Charm; the heuristic's answer, `az::bots`)?
    pub(crate) fn fish_choosing_land_types(&self) -> bool {
        matches!(self.agenda.last(), Some(Task::Run(f))
            if matches!(self.db.ability(f.ability).program.get(f.pc as usize),
                Some(crate::program::Op::Ext(crate::program::Ext::Fish(FishOp::LandTypeBecomesBasic)))))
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
            FishOp::MayPutFromHand { who, filter } => {
                let Some(p) = self.who(f, *who) else { return Flow::Next };
                let ctx = crate::cast::Ctx { controller: p, source: Some(f.source) };
                match self.answer.take() {
                    Some(Choice::Card(c)) => {
                        // (Loud: a world dealt the hand keeps the card offered.)
                        assert!(
                            self.objs[c.i()].zone == Zone::Hand && self.card_matches(filter, c, &ctx),
                            "a card put onto the battlefield from P{p}'s hand is not a card of the kind there (ENGINE.md 281)"
                        );
                        self.note(|g| format!("P{p} puts {} onto the battlefield", g.name(c)));
                        self.begin_entering(false);
                        self.put_onto_battlefield(c, p);
                        self.end_entering();
                        Flow::Next
                    }
                    Some(Choice::Pass) => Flow::Next,
                    Some(other) => unreachable!("put-from-hand answer {other:?}"),
                    // (An empty hand is public: nothing to choose.)
                    None if self.players[p as usize].hand.is_empty() => Flow::Next,
                    None => {
                        let mut opts: Vec<Opt> = self
                            .hand_options(p)
                            .into_iter()
                            .filter(|o| matches!(o.choice, Choice::Card(c) if self.card_matches(filter, c, &ctx)))
                            .collect();
                        opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseHandCard, opts);
                        Flow::Suspend
                    }
                }
            }
            FishOp::LandTypeBecomesBasic => {
                let p = f.controller;
                let land_types = &crate::eoe_w2::LAND_TYPES;
                match self.answer.take() {
                    Some(Choice::Number(k)) if f.i == 0 => {
                        f.i = 1 + k as u32;
                        self.note(|_| format!("P{p} chooses the land type {}", land_types[k as usize]));
                        self.ask_basic_land_type(f, p)
                    }
                    // (The land type chosen: the basic land type's question again, as a world dealt
                    // while it is pending asks it, ENGINE.md 281.)
                    None if f.i > 0 => self.ask_basic_land_type(f, p),
                    Some(Choice::Pass) => {
                        self.note(|_| format!("P{p} chooses a land type no land has"));
                        Flow::Next
                    }
                    Some(Choice::Number(k)) => {
                        let from = land_types[f.i as usize - 1];
                        let (to, _) = self.db.land_type_defs[k as usize];
                        self.note(|_| format!("each {from} becomes a {} until end of turn", BASIC_TYPES[k as usize]));
                        let Some(from) = self.db.subtype_id(from) else { return Flow::Next };
                        let lands: Vec<CardIdx> =
                            self.battlefield.iter().copied().filter(|&c| self.is_type(c, types::LAND) && self.has_subtype(c, from)).collect();
                        for c in lands {
                            let r = self.obj_ref(c);
                            let m = crate::db::Mod::Types { add: 0, subtypes: vec![to], replace: true };
                            self.add_effect(crate::layers::Affected::Obj(r), m, crate::layers::Until::EndOfTurn, p);
                        }
                        Flow::Next
                    }
                    Some(other) => unreachable!("land type answer {other:?}"),
                    None => {
                        let mut opts: Vec<Opt> = Vec::new();
                        for (k, n) in land_types.iter().enumerate() {
                            let Some(s) = self.db.subtype_id(n) else { continue };
                            if self.battlefield.iter().any(|&c| self.is_type(c, types::LAND) && self.has_subtype(c, s)) {
                                opts.push(Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) });
                            }
                        }
                        opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseMode, opts);
                        Flow::Suspend
                    }
                }
            }
            FishOp::ChangeText { tgt, until_eot } => {
                let p = f.controller;
                let land_types = &crate::eoe_w2::LAND_TYPES;
                let c = self.targets_of(f, *tgt).into_iter().find_map(|t| match t {
                    crate::ids::Target::Obj(o) => Some(o.idx),
                    _ => None,
                });
                let Some(c) = c else { return Flow::Next };
                match self.answer.take() {
                    Some(Choice::Number(k)) if f.i == 0 => {
                        f.i = 1 + k as u32;
                        self.note(|_| format!("P{p} chooses the word {}", land_types[k as usize]));
                        self.ask_other_basic_land_type(f, p)
                    }
                    // (The word chosen: the new type's question again, as a world dealt while it is pending asks
                    // it, ENGINE.md 281.)
                    None if f.i > 0 => self.ask_other_basic_land_type(f, p),
                    Some(Choice::Pass) => {
                        self.note(|_| format!("P{p} changes a word its text doesn't have"));
                        Flow::Next
                    }
                    Some(Choice::Number(k)) => {
                        let Some(from) = self.db.subtype_id(land_types[f.i as usize - 1]) else { return Flow::Next };
                        let (to, _) = self.db.land_type_defs[k as usize];
                        self.note(|g| format!("{}'s text: {} reads {}", g.name(c), land_types[f.i as usize - 1], BASIC_TYPES[k as usize]));
                        let r = self.obj_ref(c);
                        let until = if *until_eot { crate::layers::Until::EndOfTurn } else { crate::layers::Until::Forever };
                        self.add_effect(crate::layers::Affected::Obj(r), crate::db::Mod::TextSwap { from, to }, until, p);
                        Flow::Next
                    }
                    Some(other) => unreachable!("text change answer {other:?}"),
                    None => {
                        let words = self.text_land_words(c);
                        let opts: Vec<Opt> = land_types
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| self.db.subtype_id(n).is_some_and(|s| words.contains(&s)))
                            .map(|(k, _)| Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) })
                            .collect();
                        if opts.is_empty() {
                            self.note(|g| format!("{}'s text has no basic land type word", g.name(c)));
                            return Flow::Next;
                        }
                        let mut opts = opts;
                        opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                        self.ask(Task::Run(f.clone()), p, DecisionKind::ChooseMode, opts);
                        Flow::Suspend
                    }
                }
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
