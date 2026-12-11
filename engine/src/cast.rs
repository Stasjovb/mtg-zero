//! Casting spells, choosing targets, filters (CR 601, 115; ENGINE.md 6).

use crate::db::{types, AbilityDef, AbilityRef, AbilitySlot, Filter, Kw, TargetReq};
use crate::decision::{act, Choice, DecisionKind, Opt};
use crate::flow::Task;
use crate::game::{Game, Pos, StackItem, StackKind};
use crate::ids::{CardIdx, ObjRef, PlayerId, Target, Zone};
use crate::pay::PayMana;
use crate::svec::SVec;

/// `Game::priority_options`: the options that never page, the `EXILE`
/// range's items and the `GY_ABILITY` range's (by position).
pub(crate) type PriorityOptions = (Vec<Opt>, Vec<(u32, Choice)>, Vec<(u32, Choice)>);

/// Who is asking whether a filter matches: the spell or ability's
/// controller ("you") and source ("this", "another").
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ctx {
    pub controller: PlayerId,
    pub source: Option<ObjRef>,
}

/// `ChooseRoute`'s codes (`NUMBER`): the ways a card in its owner's
/// graveyard may be cast when several permissions allow it (CR 601.2a-b).
pub(crate) mod route {
    /// Its flashback (printed or granted, CR 702.34).
    pub const FLASHBACK: u8 = 0;
    /// "You may play lands and cast spells from your graveyard" (Yawgmoth's
    /// Will): for its mana cost.
    pub const WILL: u8 = 1;
    /// Escape (printed, or granted by Underworld Breach, CR 702.138).
    pub const ESCAPE: u8 = 2;
    /// Granted retrace (CR 702.81).
    pub const RETRACE: u8 = 3;
    /// Mayhem (CR 702.187).
    pub const MAYHEM: u8 = 4;
    /// A permanent's once-each-turn permission whose permanent gains a
    /// trigger (Serra Paragon).
    pub const PARAGON: u8 = 5;
    /// One that grants nothing (Lurrus of the Dream-Den).
    pub const LURRUS: u8 = 6;
    /// An effect's permission for this card (its only route).
    pub const EFFECT: u8 = 7;
    /// A granted flashback (its mana cost) besides the card's printed one
    /// (CR 702.34a: either flashback cost may be paid).
    pub const FLASHBACK_MANA: u8 = 8;
    /// Its own "you may cast this card from your graveyard using its warp
    /// ability" (ENGINE.md 99.4): for its warp cost only.
    pub const WARP: u8 = 9;
    /// Its own "you may cast this card from your graveyard" (CR 601.3,
    /// 113.6f; Hogaak, ENGINE.md 220.1): for its costs, as Yawgmoth's Will's
    /// permission (its alternative costs too, `alt_allowed`).
    pub const OWN: u8 = 10;
}

/// A way to cast a graveyard card (`route::*`), with the permanent whose
/// permission it uses, if one.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Route {
    pub code: u8,
    pub granter: Option<CardIdx>,
}

impl Game {
    /// The total mana cost of casting `card` (CR 601.2f): its mana cost
    /// plus the increases of static abilities ("noncreature spells cost {1}
    /// more").
    pub(crate) fn spell_cost(&self, card: CardIdx, p: PlayerId) -> crate::mana::ManaCost {
        self.cost_with(card, p, self.def_of(card).cost)
    }

    /// A cost to cast `card` (its mana cost, flashback cost, ...) with the
    /// increases and reductions that apply (CR 601.2f).
    pub(crate) fn cost_with(&self, card: CardIdx, p: PlayerId, base: crate::mana::ManaCost) -> crate::mana::ManaCost {
        let mut cost = base;
        let ctx = Ctx { controller: p, source: None };
        for &c in &self.battlefield {
            for (f, n) in &self.abilities(c).spell_tax {
                if self.card_matches(f, card, &ctx) {
                    cost.generic = cost.generic.saturating_add(*n as u64);
                }
            }
        }
        // "Spells your opponents cast with the chosen name cost {2} more to
        // cast" (Anointed Peacekeeper).
        if self.seen & crate::game::SEEN_NAMED_TAX != 0 {
            cost.generic = cost.generic.saturating_add(self.named_tax(card, Some(p)));
        }
        // "Each spell a player casts costs {1} more to cast for each other
        // spell that player has cast this turn" (Damping Sphere; ENGINE.md
        // 270.3): the spells `p` cast before this one (it becomes cast at
        // 601.2i, after its cost is paid).
        cost.generic = cost.generic.saturating_add(self.other_spells_tax(p));
        // Then reductions (CR 601.2f: increases, then reductions; generic
        // mana only, not below zero).
        for d in &self.def_of(card).discounts {
            let n = match d {
                crate::db::Discount::IfTargets(f, n) => self.target_discount(card, p, f, *n) as u64,
                d => self.discount(d, p),
            };
            cost.generic = cost.generic.saturating_sub(n);
        }
        // "The second spell you cast each turn costs {2} less", "spells you
        // cast have affinity for artifacts" (ENGINE.md 99.4).
        for c in self.permanents_of(p) {
            for d in &self.abilities(c).casting.spell_discounts {
                cost.generic = cost.generic.saturating_sub(self.discount(d, p));
            }
        }
        // "Spells you cast from your graveyard cost {n} less" (Green
        // Goblin): the card is in its owner's graveyard (castability) or a
        // spell cast from there.
        let from_gy = match self.objs[card.i()].zone {
            Zone::Graveyard => true,
            Zone::Stack => self.stack.iter().any(|s| s.kind == StackKind::Spell { card } && s.origin == Zone::Graveyard),
            _ => false,
        };
        if from_gy {
            for c in self.permanents_of(p) {
                cost.generic = cost.generic.saturating_sub(self.abilities(c).gy_spell_discount as u64);
            }
        }
        // "Spells you cast from anywhere other than your hand cost {1} less"
        // (Bilbo): castability from another zone, or a spell cast from one.
        let outside = || match self.objs[card.i()].zone {
            Zone::Hand => false,
            Zone::Stack => self.stack.iter().any(|s| s.kind == StackKind::Spell { card } && s.origin != Zone::Hand),
            _ => true,
        };
        if self.seen & crate::game::SEEN_OUTSIDE_DISCOUNT != 0 && cost.generic > 0 && outside() {
            for c in self.permanents_of(p) {
                cost.generic = cost.generic.saturating_sub(self.abilities(c).outside_hand_discount as u64);
            }
        }
        cost
    }

    /// The colour mask of the basic land type chosen as `c` entered
    /// (Multiversal Passage).
    pub(crate) fn chosen_land_color(&self, c: CardIdx) -> crate::mana::ManaMask {
        let r = self.obj_ref(c);
        self.marks
            .iter()
            .find_map(|&(o, m)| match m {
                crate::game::Mark::ChosenColor(k) if o == r => Some(1 << k),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// How much a cost reduction takes off for `p` now (generic mana).
    /// (A count: per permanent, exact for any number of them; ENGINE.md
    /// 100.4.8, a u8 wrapped past 255.)
    pub(crate) fn discount(&self, d: &crate::db::Discount, p: PlayerId) -> u64 {
        let ctx = Ctx { controller: p, source: None };
        match d {
            crate::db::Discount::PerBasicLandType(n) => self.basic_land_types(p) as u64 * *n as u64,
            crate::db::Discount::PerControlled(f, n) => {
                self.permanents_of(p).filter(|&c| self.card_matches(f, c, &ctx)).count() as u64 * *n as u64
            }
            crate::db::Discount::PerDifferentlyNamedLand(n) => self.differently_named_lands(p) * *n as u64,
            crate::db::Discount::If(c, n) => {
                if self.cond_holds(c, p) {
                    *n as u64
                } else {
                    0
                }
            }
            // (A spell's own, read with its targets: `cost_with`.)
            crate::db::Discount::IfTargets(..) => 0,
            // (An activated ability's, read with its source: `act_mana_x`.)
            crate::db::Discount::SourcePower => 0,
        }
    }

    /// Mayhem (CR 702.187b): `card`, a nonland card `p` discarded this turn,
    /// in `p`'s graveyard, while `p` controls a permanent that gives the
    /// nonland cards in their graveyard mayhem for their mana cost.
    /// Mayhem granted to `card` (a nonland card discarded this turn): the
    /// face being cast is checked for "nonland" (`gy_routes_esc`).
    pub(crate) fn mayhem_ok(&self, p: PlayerId, card: CardIdx) -> bool {
        let r = self.obj_ref(card);
        self.discarded.contains(&r)
            && self.permanents_of(p).any(|c| self.abilities(c).grants_mayhem)
    }

    // ---- priority options (CR 117.1, 116.2a, 307.1, 602.2) ----------------

    /// `p`'s priority options (CR 117.1): the options that never page, and
    /// the `EXILE` and `GY_ABILITY` ranges' items by position (the k-th
    /// exiled card `p` may play, the k-th graveyard card with a graveyard
    /// ability: `Game::ask_paged_ranges`, ENGINE.md 100.2). The casts and
    /// plays from the graveyard are one option, `GRAVEYARD` + 0
    /// (`Choice::FromGraveyard`), then a `ChooseGraveyardCard` over the
    /// graveyard list asks which (`graveyard_cast_options`; ENGINE.md 100.5:
    /// no id depends on the graveyard's order, which the network sees in the
    /// list block).
    pub(crate) fn priority_options(&self, p: PlayerId) -> PriorityOptions {
        let (mut opts, exile, gy) = self.priority_options_split(p);
        if opts.iter().any(Self::is_graveyard_cast) {
            opts.retain(|o| !Self::is_graveyard_cast(o));
            opts.push(Opt { action: act::GRAVEYARD, choice: Choice::FromGraveyard });
        }
        (opts, exile, gy)
    }

    /// Priority's casts and plays from `p`'s graveyard (with their
    /// `GRAVEYARD` ids; the `ChooseGraveyardCard` after `Choice::FromGraveyard`
    /// renames them to the graveyard list's, ENGINE.md 65.10, 100.5).
    pub(crate) fn graveyard_cast_options(&self, p: PlayerId) -> Vec<Opt> {
        self.priority_options_split(p).0.into_iter().filter(Self::is_graveyard_cast).collect()
    }

    /// The first page of the Priority decision `p` had when each graveyard
    /// card's cast or play was a Priority option (ENGINE.md 100.5: the bots
    /// judge these, `priority_ask`'s ranges and paging).
    pub(crate) fn priority_decision_split(&self, p: PlayerId) -> crate::decision::Decision {
        use crate::decision::{Page, PagedRange, Stage};
        let (opts, exile, gy) = self.priority_options_split(p);
        let ranges = [PagedRange::new(act::EXILE, act::EXILE_N, &exile), PagedRange::new(act::GY_ABILITY, act::GY_ABILITY_N, &gy)];
        // (With the permanents' ranges past slot 95, ENGINE.md 100.4.8.)
        let (mut options, _, paged) = self.paged_decision(Page::FIRST, p, crate::decision::DecisionKind::Priority, &ranges, opts);
        options.sort_by_key(|o| o.action);
        let stage = if paged { Stage::Paged { window: 0 } } else { Stage::One };
        crate::decision::Decision { player: p, kind: crate::decision::DecisionKind::Priority, options, stage }
    }

    fn is_graveyard_cast(o: &Opt) -> bool {
        (act::GRAVEYARD..act::GRAVEYARD + 2 * act::GRAVEYARD_N).contains(&o.action)
    }

    /// Every option of Priority, one per graveyard card (the bots judge
    /// these, ENGINE.md 100.5), with the paged ranges' items as
    /// [`priority_options`](Self::priority_options) has them.
    pub(crate) fn priority_options_split(&self, p: PlayerId) -> PriorityOptions {
        let (mut opts, mut exile, gy) = self.priority_options_all(p);
        // "Each player can't cast more than one spell each turn" (Archon of
        // Emeria); "your opponents can't cast spells during your turn"
        // (Jennifer Walters): only lands and abilities are left. (Checked
        // only when a spell could be cast.)
        let casts = |c: Choice| matches!(c, Choice::Cast(_) | Choice::CastFace(_) | Choice::Faces(..));
        if (opts.iter().any(|o| casts(o.choice)) || exile.iter().any(|&(_, c)| casts(c))) && !self.may_cast_spells(p) {
            use crate::decision::{FACE_PLAY, OTHER_PLAY};
            let keep = |c: &mut Choice| match *c {
                Choice::Cast(_) | Choice::CastFace(_) => false,
                Choice::Faces(card, m) => match crate::faces::face_choice(card, m & (FACE_PLAY | OTHER_PLAY)) {
                    Some(ch) => {
                        *c = ch;
                        true
                    }
                    None => false,
                },
                _ => true,
            };
            opts.retain_mut(|o| keep(&mut o.choice));
            exile.retain_mut(|(_, c)| keep(c));
        }
        (opts, exile, gy)
    }

    /// May `p` cast spells now at all ("each player can't cast more than one
    /// spell each turn", "your opponents can't cast spells during your
    /// turn")?
    pub(crate) fn may_cast_spells(&self, p: PlayerId) -> bool {
        if self.players[p as usize].spells_cast >= 1 && self.battlefield.iter().any(|&c| self.abilities(c).one_spell_each_turn) {
            return false;
        }
        let ap = self.turn.active;
        !(ap != p && self.permanents_of(ap).any(|c| self.abilities(c).opp_no_spells_your_turn))
    }

    /// The spending restrictions casting `card` from hand satisfies
    /// (`SPEND_*`; CR 106.6; `spend_allow_from`, ENGINE.md 99.12).
    pub(crate) fn spend_allow(&self, card: CardIdx) -> crate::doomsday_b::Allow {
        self.spend_allow_from(card, crate::game::CastFrom::Hand)
    }

    fn priority_options_all(&self, p: PlayerId) -> PriorityOptions {
        use crate::decision::{FACE_CAST, FACE_PLAY};
        // (Room for the usual options without growing.)
        let mut opts = Vec::with_capacity(16);
        opts.push(Opt { action: act::PASS, choice: Choice::Pass });
        let sorcery_ok = self.turn.active == p && self.turn.step.is_main() && self.stack.is_empty();
        let drops = 1 + self.permanents_of(p).map(|c| self.abilities(c).extra_lands as u32).sum::<u32>();
        let land_ok = sorcery_ok && (self.players[p as usize].lands_played as u32) < drops;
        let classes = self.mana_classes(p, None);
        let mut plain = None;
        let slots = self.hand_slots_in(p);
        for &(action, c) in &slots {
            let def = self.def_of(c);
            let front = if def.halves.is_some() {
                self.split_left_options(p, c, sorcery_ok, &classes)
            } else if def.is(types::LAND) {
                if land_ok {
                    FACE_PLAY
                } else {
                    0
                }
            } else if self.hand_castable(p, c, sorcery_ok, &classes, &mut plain) {
                FACE_CAST
            } else {
                0
            };
            // An MDFC's back face or an Adventure (CR 712.11b, 712.12,
            // 715.3).
            let other = if def.other_face().is_some() { self.other_face_options(p, c, sorcery_ok, land_ok, &classes) } else { 0 };
            if let Some(choice) = crate::faces::face_choice(c, front | other) {
                opts.push(Opt { action, choice });
            }
        }
        let (mut exile, mut gy) = (Vec::new(), Vec::new());
        self.other_zone_options(p, &classes, sorcery_ok, land_ok, &mut opts, &mut exile);
        if self.seen & crate::game::SEEN_TOP != 0 {
            self.top_options(p, &classes, sorcery_ok, land_ok, &mut opts);
        }
        self.activation_options(p, &classes, &slots, sorcery_ok, &mut opts, &mut gy);
        // The companion special action (CR 116.2g; ENGINE.md 35).
        if let Some(o) = self.companion_option(p, sorcery_ok, &classes) {
            opts.push(o);
        }
        // Activate mana abilities (CR 605.3a, 117.1d: any time the player
        // has priority; ENGINE.md 100.4.3).
        if !self.mana_float_sources(p, &classes, sorcery_ok).is_empty() {
            opts.push(Opt { action: act::YES, choice: Choice::Yes });
        }
        (opts, exile, gy)
    }

    /// Can `p` cast card `c` from their hand now (timing, the cost with its
    /// options, targets), with the face it has?
    pub(crate) fn hand_castable(
        &self,
        p: PlayerId,
        c: CardIdx,
        sorcery_ok: bool,
        classes: &[crate::pay::Class],
        plain: &mut Option<crate::pay::Cands>,
    ) -> bool {
        let def = self.def_of(c);
        if !self.cast_timing_ok(p, c, sorcery_ok) {
            return false;
        }
        // Improvise (CR 702.126) and convoke (702.51a): the untapped
        // artifacts and creatures help pay (not with the shared plain
        // candidates, which have none); "you can't spend mana to cast this
        // spell": those only (ENGINE.md 220.1). `spell_classes`.
        let with_artifacts = self.spell_classes(p, c, classes);
        let cls = &with_artifacts[..];
        // Delve: its mana sources that sacrifice themselves too (ENGINE.md
        // 18).
        let delved = self.delve_classes(p, c, cls);
        let cls = &delved[..];
        let alt_ok = (0..def.alt_costs.len()).any(|k| self.alt_payable(p, c, k, cls, crate::game::CastFrom::Hand));
        // One another permanent gives it in hand (ENGINE.md 99.15).
        let granted_ok = self.granted_alt_castable(p, c, cls);
        // The first spell of a turn without paying its mana cost (ENGINE.md
        // 99.4).
        // (Or every spell from the hand: Omniscience, ENGINE.md 123.)
        let free = (self.first_spell_free(p, crate::game::CastFrom::Hand) || self.free_from_hand(p, crate::game::CastFrom::Hand, self.objs[c.i()].zone))
            && self.route_payable(p, c, crate::eoe_c::FREE_CAST, cls);
        // Spree (CR 702.172a): at least one mode's additional cost is paid.
        let extras = self.spree_extras(c, p);
        // `extra`: the mana of additional costs announced (CR 601.2f: added
        // before reductions).
        let mut payable = |extra: &crate::mana::ManaCost| -> bool {
            if !def.additional.is_empty() {
                // (Excluding the card itself: on the stack while it is paid.)
                return self.options_payable(p, c, crate::game::CastFrom::Hand, extra, 0, cls, Some(c));
            }
            let cost = self.delve_reduced(c, p, self.route_mana_plus(c, p, crate::game::CastFrom::Hand, extra), 0);
            // Escalate's discards (CR 702.120a): the cost with one mode is
            // checked below; with more, the discards are the rest of it
            // (`escalate_any`).
            if self.escalate_any(p, c, None, |rest| {
                rest.is_some_and(|r| {
                    let cost = self.delve_reduced_with(c, p, self.route_mana_plus(c, p, crate::game::CastFrom::Hand, extra), 0, Some(r));
                    self.cost_payable(p, c, r, &cost, cls, Some(c), crate::game::CastFrom::Hand)
                })
            }) {
                return true;
            }
            // Mana that can only be spent on some spells (Mishra's
            // Workshop, Delighted Halfling): with what this spell allows.
            let allow = self.spend_allow(c);
            // (A payment of no mana: `Allow::no_mana` keeps the pool out,
            // ENGINE.md 220.1.)
            if allow.no_mana || !allow.is_empty() && (cls.iter().any(|cl| cl.only != 0 && crate::eoe_w2::spendable(cl.only, allow)) || self.pool_restricted(p)) {
                let keep = crate::pay::Keep { allow, ..Default::default() };
                return self.can_pay_without(p, &cost, cls, &keep, Some(c));
            }
            if self.hand_mana_source(c) || def.improvise || def.casting.convoke || def.delve {
                // A card cast from hand is on the stack while its cost is
                // paid: its own mana ability (a Spirit Guide's) cannot help.
                self.can_pay_without(p, &cost, cls, &Default::default(), Some(c))
            } else {
                // (The cheap test first: the candidates are built only for
                // a cost that might be paid.)
                self.might_pay(p, &cost, cls, None) && {
                    let plain = plain.get_or_insert_with(|| self.plain_cands(p, cls));
                    self.can_pay_plain(p, &cost, cls, plain)
                }
            }
        };
        if alt_ok || granted_ok || free {
            // castable for an alternative cost (601.2b); the mana cost
            // may be payable too (asked on casting)
        } else if let Some(extras) = &extras {
            // (Or with mana abilities activated while it is cast that feed
            // its graveyard cost, CR 601.2g: `feed_castable`, ENGINE.md 231.4.)
            if !extras.iter().any(|x| payable(x)) && !self.feed_castable(p, c, crate::game::CastFrom::Hand, 0) {
                return false;
            }
        } else if !payable(&Default::default())
            && !self.target_discount_castable(p, c, crate::game::CastFrom::Hand, cls)
            && !self.feed_castable(p, c, crate::game::CastFrom::Hand, 0)
        {
            return false;
        }
        if let Some(ab) = &def.spell {
            // Its targets, chosen with it on the stack (`as_cast`); not
            // overloaded, its own target is needed.
            let ok = |g: &Game, r: ObjRef| {
                g.targets_available(ab, p, Some(r))
                    && (!def.overload || alt_ok || ab.modes.as_ref().is_some_and(|m| g.targets_available(&m.list[0], p, Some(r))))
            };
            if !(if ab.has_targets() { self.as_cast(c, p, ok) } else { ok(self, self.obj_ref(c)) }) {
                return false;
            }
        }
        true
    }

    /// May `p` cast `card` now as far as timing goes (CR 307.1, 702.8):
    /// instants and flash any time they have priority, the rest at sorcery
    /// speed; "you may cast sorcery spells as though they had flash" (Teferi,
    /// Time Raveler's +1); "each opponent can cast spells only any time they
    /// could cast a sorcery" (his static ability) wins over both.
    pub(crate) fn cast_timing_ok(&self, p: PlayerId, card: CardIdx, sorcery_ok: bool) -> bool {
        // "Each player can't cast more than one noncreature spell each
        // turn" (every cast's check passes here; ENGINE.md 99.4).
        if self.noncreature_spell_locked(p, card) {
            return false;
        }
        // An additional cost that chooses (ENGINE.md 99.14): something to
        // choose (CR 601.2h: a cost that can't be paid).
        if self.def_of(card).casting.choose_creature_or_warped && !self.chosen_for_cost_candidates(p) {
            return false;
        }
        if sorcery_ok {
            return true;
        }
        self.instant_speed(p, self.def_of(card)) && !self.permanents_of(crate::ids::opp(p)).any(|c| self.abilities(c).opp_sorcery_speed)
    }

    /// Could `p` cast a spell with definition `def` any time they could cast
    /// an instant (an instant, flash, a sorcery with Teferi's +1)?
    pub(crate) fn instant_speed(&self, p: PlayerId, def: &crate::db::CardDef) -> bool {
        def.is(types::INSTANT)
            || def.keywords.has(Kw::Flash)
            || def.flash_permission
            || (def.is(types::SORCERY) && self.players[p as usize].flash_sorceries)
    }

    /// Does permission `pm` let `p` play its card now?
    pub(crate) fn permission_ok(&self, pm: &crate::game::Permission, p: PlayerId) -> bool {
        if !self.live(pm.card) || !self.perm_turn_ok(pm.turn, pm.player) {
            return false;
        }
        // CR 722.3c: the prepared permanent's controller, while it stays
        // prepared.
        if let crate::game::PermKind::Prepared { source } = pm.kind {
            return self.prepare_copy_live(pm.card.idx) && self.objs[source.idx.i()].controller == p;
        }
        if pm.player != p {
            return false;
        }
        match pm.kind {
            // "If you control a <subtype>" (EoE W3).
            crate::game::PermKind::Play { only_if: crate::game::PlayIf::ControlSubtype(s), .. } => {
                self.permanents_of(p).any(|c| self.has_subtype(c, s))
            }
            crate::game::PermKind::Play { only_if: crate::game::PlayIf::AttackedWith(s), .. } => {
                // "During any turn you attacked with a <subtype>": the
                // attackers as they are now, or as they last were.
                self.players[p as usize].attacked_with.iter().any(|&r| {
                    if self.live(r) && self.objs[r.idx.i()].zone == Zone::Battlefield {
                        self.has_subtype(r.idx, s)
                    } else {
                        self.db.def(self.attacker_def(r)).subtypes.contains(&s)
                    }
                })
            }
            _ => true,
        }
    }

    /// The card a creature declared as an attacker this turn (`Player::attacked_with`) is, or was as it left the
    /// battlefield (`Game::ref_lki`: recorded at every departure, kept through the turn - the attackers and the
    /// records both go as the next turn begins). Never the card at its slot now: a gone attacker's card is a new
    /// object (CR 400.7), and once in a library or a hand a world deals that slot another card - "you attacked with
    /// a Rogue" then read the dealt card (ENGINE.md 248.6).
    pub(crate) fn attacker_def(&self, r: crate::ids::ObjRef) -> crate::ids::DefId {
        if self.live(r) {
            return self.objs[r.idx.i()].def;
        }
        self.ref_lki.iter().rev().find(|x| x.0 == r).map(|x| x.1).expect("an attacker that left the battlefield this turn has its departure recorded (Game::ref_lki)")
    }

    /// The permission that lets `p` play `card` from exile now, if any.
    pub(crate) fn exile_permission(&self, p: PlayerId, card: CardIdx) -> Option<crate::game::PermKind> {
        let r = self.obj_ref(card);
        // (A general permission first: it may allow the card's Adventure
        // too, CR 715.3d.)
        self.permissions
            .iter()
            .find(|pm| {
                pm.card == r
                    && self.permission_ok(pm, p)
                    && matches!(
                        pm.kind,
                        crate::game::PermKind::Play { .. } | crate::game::PermKind::Taxed(_) | crate::game::PermKind::Airbent(_) | crate::game::PermKind::TaxedLandsTapped(_)
                    )
            })
            .or_else(|| {
                self.permissions.iter().find(|pm| {
                    pm.card == r
                        && self.permission_ok(pm, p)
                        && matches!(pm.kind, crate::game::PermKind::Adventure | crate::game::PermKind::Prepared { .. })
                })
            })
            .map(|pm| pm.kind)
    }

    /// How `p` may cast `card` from where it is (CR 601.2a): from hand; from
    /// their graveyard with flashback (printed or granted) or escape; from
    /// exile with a permission.
    pub(crate) fn cast_route(&self, p: PlayerId, card: CardIdx) -> Option<crate::game::CastFrom> {
        self.cast_route_esc(p, card, &mut None, &mut None)
    }

    /// [`cast_route`](Self::cast_route) remembering in `esc` whether `p`
    /// controls a permanent that grants escape (one walk of `p`'s
    /// permanents for a whole graveyard).
    /// (`para` likewise remembers the mana value Serra Paragons allow.)
    fn cast_route_esc(&self, p: PlayerId, card: CardIdx, esc: &mut Option<bool>, para: &mut Option<u8>) -> Option<crate::game::CastFrom> {
        use crate::game::CastFrom;
        let def = self.def_of(card);
        match self.objs[card.i()].zone {
            // Bolas's Citadel: the top card of the caster's library.
            Zone::Library if self.top_play_ok(p, card) => Some(CastFrom::LibraryTop),
            // "You may cast artifact spells from the top of your library"
            // (EoE W6).
            Zone::Library if self.w6_top_cast_ok(p, card, None) => Some(CastFrom::LibraryTopMana),
            Zone::Hand if self.miracle_cast == Some(card) => Some(CastFrom::Miracle),
            Zone::Hand => Some(CastFrom::Hand),
            // (The first of its routes; the player chooses among those that
            // can be completed as it is cast, `begin_cast_face`.)
            Zone::Graveyard => {
                let _ = def;
                self.gy_routes_esc(p, card, None, esc, para).first().map(|r| self.route_from(card, p, *r))
            }
            Zone::Exile | Zone::FaceDown => match self.exile_permission(p, card)? {
                crate::game::PermKind::Play { free, any_mana, .. } => Some(CastFrom::Permission { free, any_mana }),
                // CR 715.3d: cast it (not as an Adventure) for its mana cost.
                crate::game::PermKind::Adventure => Some(CastFrom::Permission { free: false, any_mana: false }),
                crate::game::PermKind::Taxed(n) | crate::game::PermKind::TaxedLandsTapped(n) => Some(CastFrom::Taxed(n)),
                // CR 722.3c: a copy of a prepare spell, for its mana cost.
                crate::game::PermKind::Prepared { .. } => Some(CastFrom::Permission { free: false, any_mana: false }),
                crate::game::PermKind::Airbent(n) => Some(CastFrom::Airbent(n)),
                crate::game::PermKind::Flashback | crate::game::PermKind::CastThenExile => None,
            },
            _ => None,
        }
    }

    /// Every way `p` may cast `card` from their graveyard with face `face`
    /// up (`None`: as it is there), in `route::*` order: flashback (printed
    /// or granted), Yawgmoth's Will's permission, escape (printed or
    /// granted), granted retrace, mayhem, and each kind of once-each-turn
    /// permission of a permanent for a nonland permanent spell whose mana
    /// value it allows (Serra Paragon, whose permanent gains a trigger;
    /// Lurrus). CR 601.2a-b: the player chooses which (`Task::ChooseRoute`).
    /// An effect's permission for this card ("you may cast it" now, free or
    /// for its mana cost: Bilbo, Malcolm) is then its only route: the effect
    /// offered it that way (`can_cast_now`; a cheaper or free cast is never
    /// worse). `esc` and `para` remember `p`'s granters for a whole
    /// graveyard. A permission granted to "[quality] cards in your
    /// graveyard" (Wrenn and Six's emblem, Six, Underworld Breach, mayhem)
    /// is judged by the face being cast: the characteristics of the spell
    /// decide whether it can be cast that way (Lier, Disciple of the
    /// Drowned's ruling of 2025-10-02; CR 601.3e). The card's own routes
    /// are its card's (front's).
    pub(crate) fn gy_routes_esc(
        &self,
        p: PlayerId,
        card: CardIdx,
        face: Option<crate::ids::DefId>,
        esc: &mut Option<bool>,
        para: &mut Option<u8>,
    ) -> SVec<Route, 8> {
        let mut out: SVec<Route, 8> = SVec::new();
        // (Shared zones, ENGINE.md 281: the shared graveyard is every player's.)
        if (self.objs[card.i()].owner != p && !self.spec.shared_zones) || self.objs[card.i()].zone != Zone::Graveyard {
            return out;
        }
        let def = self.def_of(card);
        let r = self.obj_ref(card);
        let mut granted = false;
        let mut effect = false;
        for pm in &self.permissions {
            if pm.card != r || !self.permission_ok(pm, p) {
                continue;
            }
            match pm.kind {
                crate::game::PermKind::Flashback => granted = true,
                crate::game::PermKind::Play { .. } | crate::game::PermKind::CastThenExile => effect = true,
                _ => {}
            }
        }
        if effect {
            out.push(Route { code: route::EFFECT, granter: None });
            return out;
        }
        // The face that would be cast (a card with another face too: its
        // front, or `face`), and the card with that face up, for the
        // granted permissions' filters.
        let fd_id = face.unwrap_or(self.objs[card.i()].def);
        let fd = self.db.def(fd_id);
        let mut alt = None;
        if def.flashback.is_some() || granted {
            out.push(Route { code: route::FLASHBACK, granter: None });
        }
        if def.flashback.is_some() && granted && def.flashback != Some(def.cost) {
            out.push(Route { code: route::FLASHBACK_MANA, granter: None });
        }
        if self.gy_play_now(p) {
            out.push(Route { code: route::WILL, granter: None });
        }
        // (Granted escape with the card's own additional costs: both paid
        // as one cost, `CardDb::merged_cost`.)
        if def.escape.is_some()
            || (!fd.is(types::LAND) && *esc.get_or_insert_with(|| self.escape_granter(p).is_some()) && self.granted_options_ok(card, fd_id, None))
        {
            out.push(Route { code: route::ESCAPE, granter: None });
        }
        if self.retrace_granter_exists(p)
            && self.face_view(card, fd_id, &mut alt).retrace_granted(p, card)
            && self.granted_options_ok(card, fd_id, Some(crate::db::RETRACE_ROUTE))
        {
            out.push(Route { code: route::RETRACE, granter: None });
        }
        if !fd.is(types::LAND) && self.mayhem_ok(p, card) {
            out.push(Route { code: route::MAYHEM, granter: None });
        }
        // (With Yawgmoth's Will's permission, that route allows the warp
        // cost too: `alt_allowed`.)
        if def.casting.warp_from_graveyard && !out.iter().any(|x| x.code == route::WILL) {
            out.push(Route { code: route::WARP, granter: None });
        }
        // Its own "you may cast this card from your graveyard" (ENGINE.md
        // 220.1): for its costs, as Yawgmoth's Will's permission allows it
        // (the same cast: offered once).
        if def.casting.own_gy_cast && !out.iter().any(|x| x.code == route::WILL) {
            out.push(Route { code: route::OWN, granter: None });
        }
        if !fd.is(types::LAND) && fd.is_permanent_card() && { let m = *para.get_or_insert_with(|| self.paragon_mv(p)); m > 0 && fd.mana_value() <= m } {
            for g in self.paragons(p, fd.mana_value(), false) {
                let code = if self.abilities(g).gy_play_k != crate::db::NO_GRANT { route::PARAGON } else { route::LURRUS };
                if !out.iter().any(|x| x.code == code) {
                    out.push(Route { code, granter: Some(g) });
                }
            }
        }
        out
    }

    /// The game with graveyard card `card`'s face `fd` up (a clone, kept in
    /// `slot`, when it isn't the face up): what a filter of a granted
    /// permission sees of the spell that face would be (CR 601.3e).
    fn face_view<'a>(&'a self, card: CardIdx, fd: crate::ids::DefId, slot: &'a mut Option<Game>) -> &'a Game {
        if self.objs[card.i()].def == fd {
            return self;
        }
        slot.get_or_insert_with(|| {
            let mut g = self.clone();
            g.objs[card.i()].def = fd;
            g
        })
    }

    /// [`gy_routes_esc`](Self::gy_routes_esc) without remembering.
    pub(crate) fn gy_routes(&self, p: PlayerId, card: CardIdx, face: Option<crate::ids::DefId>) -> SVec<Route, 8> {
        self.gy_routes_esc(p, card, face, &mut None, &mut None)
    }

    /// The cast a route means.
    pub(crate) fn route_from(&self, card: CardIdx, p: PlayerId, r: Route) -> crate::game::CastFrom {
        use crate::game::CastFrom;
        match r.code {
            route::FLASHBACK => CastFrom::Flashback,
            route::FLASHBACK_MANA => CastFrom::FlashbackMana,
            route::WILL | route::OWN => CastFrom::Permission { free: false, any_mana: false },
            route::ESCAPE => CastFrom::Escape,
            route::RETRACE => CastFrom::Retrace,
            route::MAYHEM => CastFrom::Mayhem,
            route::PARAGON | route::LURRUS => CastFrom::Paragon,
            _ => {
                let o = self.obj_ref(card);
                self.permissions
                    .iter()
                    .find_map(|pm| match pm.kind {
                        crate::game::PermKind::Play { free, any_mana, .. } if pm.card == o && self.permission_ok(pm, p) => {
                            Some(CastFrom::Permission { free, any_mana })
                        }
                        _ => None,
                    })
                    .unwrap_or(CastFrom::Permission { free: false, any_mana: false })
            }
        }
    }

    /// The routes of graveyard card `card` (face `face`) whose cast `p` can
    /// complete now (CR 601.2a-b).
    pub(crate) fn castable_gy_routes(&self, p: PlayerId, card: CardIdx, face: Option<crate::ids::DefId>) -> SVec<Route, 8> {
        let routes = self.gy_routes(p, card, face);
        if routes.len() <= 1 {
            return routes;
        }
        let classes = self.mana_classes(p, None);
        let sorcery_ok = self.turn.active == p && self.turn.step.is_main() && self.stack.is_empty();
        let mut g = None;
        let view: &Game = match face {
            Some(f) if f != self.objs[card.i()].def => {
                let mut c = self.clone();
                c.objs[card.i()].def = f;
                g = Some(c);
                g.as_ref().unwrap()
            }
            _ => self,
        };
        let out = routes.iter().copied().filter(|r| view.castable_via(p, card, self.route_from(card, p, *r), &classes, sorcery_ok)).collect();
        drop(g);
        out
    }

    /// CR 601.2a-b: which permission `p` casts graveyard card `card` (face
    /// `face`) with (`NUMBER` = `route::*` code), when several can.
    pub(crate) fn choose_route(&mut self, p: PlayerId, card: CardIdx, face: Option<crate::ids::DefId>) {
        match self.answer.take() {
            Some(Choice::Number(code)) => {
                let r = self.gy_routes(p, card, face).iter().copied().find(|r| r.code == code).expect("a route offered");
                self.route_choice = Some(r);
                self.begin_cast_face(p, card, face);
            }
            Some(other) => unreachable!("route answer {other:?}"),
            None => {
                let opts: Vec<Opt> = self
                    .castable_gy_routes(p, card, face)
                    .iter()
                    .map(|r| Opt { action: act::NUMBER + r.code as u16, choice: Choice::Number(r.code) })
                    .collect();
                self.ask(Task::ChooseRoute { p, card, face }, p, DecisionKind::ChooseRoute, opts);
            }
        }
    }

    /// The mana to pay to cast `card` the way `from` says, with increases
    /// and reductions.
    pub(crate) fn route_mana(&self, card: CardIdx, p: PlayerId, from: crate::game::CastFrom) -> crate::mana::ManaCost {
        self.route_mana_plus(card, p, from, &Default::default())
    }

    /// [`route_mana`](Self::route_mana) with the mana of additional costs
    /// `extra` (spree modes, squad, offspring, replicate): CR 601.2f, the
    /// total cost is the mana cost (or alternative cost) plus additional
    /// costs and increases, less reductions, so a reduction can reduce the
    /// additional costs too.
    pub(crate) fn route_mana_plus(&self, card: CardIdx, p: PlayerId, from: crate::game::CastFrom, extra: &crate::mana::ManaCost) -> crate::mana::ManaCost {
        use crate::game::CastFrom;
        let def = self.def_of(card);
        let with = |base: crate::mana::ManaCost| self.cost_with(card, p, base.plus(extra));
        match from {
            CastFrom::Hand => with(def.cost),
            // "The flashback cost is equal to its mana cost" when granted.
            CastFrom::Flashback => with(def.flashback.unwrap_or(def.cost)),
            CastFrom::FlashbackMana => with(def.cost),
            CastFrom::Escape => with(def.escape.as_ref().map_or(def.cost, |e| e.0)),
            // "Without paying its mana cost" (an alternative cost of no
            // mana, CR 118.9; increases still apply, 601.2f).
            CastFrom::Permission { free: true, .. } => with(Default::default()),
            CastFrom::Permission { free: false, any_mana: true } => any_colour(with(def.cost)),
            CastFrom::Permission { .. } => with(def.cost),
            CastFrom::Retrace => with(def.cost),
            // "The mayhem cost is equal to its mana cost" (an alternative
            // cost, CR 702.187b; increases apply, 601.2f).
            CastFrom::Mayhem => with(def.cost),
            // "A spell cast this way costs {n} more" (CR 601.2f).
            CastFrom::Taxed(n) => with(def.cost.plus(&crate::mana::ManaCost { generic: n as u64, ..Default::default() })),
            CastFrom::Paragon => with(def.cost),
            CastFrom::Miracle => with(def.miracle.as_ref().map_or(def.cost, |m| m.0)),
            CastFrom::Airbent(n) => with(crate::mana::ManaCost { generic: n as u64, ..Default::default() }),
            // Life rather than its mana cost (increases still apply, 601.2f).
            CastFrom::LibraryTop => with(Default::default()),
            CastFrom::LibraryTopMana => with(def.cost),
        }
    }

    /// Could anything give `p`'s graveyard cards retrace now (an emblem, or
    /// a permanent during `p`'s turn)?
    fn retrace_granter_exists(&self, p: PlayerId) -> bool {
        self.command.iter().any(|&e| self.objs[e.i()].controller == p && self.def_of(e).grants_retrace.is_some())
            || self.seen & crate::game::SEEN_RETRACE != 0 && self.turn.active == p
    }

    /// An emblem of `p` gives `card` (in `p`'s graveyard) retrace (Wrenn and
    /// Six: "instant and sorcery cards in your graveyard have retrace").
    pub(crate) fn retrace_granted(&self, p: PlayerId, card: CardIdx) -> bool {
        let ctx = Ctx { controller: p, source: None };
        self.command.iter().any(|&e| {
            self.objs[e.i()].controller == p
                && self.def_of(e).grants_retrace.as_ref().is_some_and(|f| self.card_matches(f, card, &ctx))
        })
            // A permanent's: during its controller's turn (Six).
            || self.seen & crate::game::SEEN_RETRACE != 0
                && self.turn.active == p
                && self.permanents_of(p).any(|c| self.abilities(c).grants_retrace.as_ref().is_some_and(|f| self.card_matches(f, card, &ctx)))
    }

    /// The non-mana part of the cost for a cast `from` (escape's exiled
    /// cards; the additional cost chosen; a granted escape or retrace and
    /// the card's own additional cost option as one cost, CR 601.2b).
    pub(crate) fn route_extra(&self, card: CardIdx, from: crate::game::CastFrom, option: u8) -> Option<&'static crate::db::Cost> {
        let def = self.def_of(card);
        let db: &'static crate::db::CardDb = self.db;
        match from {
            crate::game::CastFrom::Retrace if def.additional.is_empty() => Some(retrace_cost()),
            crate::game::CastFrom::Retrace => db.merged_cost(self.objs[card.i()].def, crate::db::RETRACE_ROUTE, option),
            crate::game::CastFrom::Escape => match &def.escape {
                Some(e) => Some(&e.1),
                None => {
                    let p = self.objs[card.i()].owner;
                    let g = self.escape_granter(p)?;
                    if def.additional.is_empty() {
                        self.abilities(g).grants_escape.as_ref()
                    } else {
                        db.merged_cost(self.objs[card.i()].def, self.objs[g.i()].def, option)
                    }
                }
            },
            _ => def.additional.get(option as usize),
        }
    }

    /// A granted route (escape from `escape_granter`, or retrace with
    /// `Some(RETRACE_ROUTE)`) for `card` with its own additional costs: can
    /// some option be paid together with it (`CardDb::merged_cost`)?
    fn granted_options_ok(&self, card: CardIdx, me: crate::ids::DefId, retrace: Option<crate::ids::DefId>) -> bool {
        let def = self.db.def(me);
        if def.additional.is_empty() {
            return true;
        }
        let route = match retrace {
            Some(r) => r,
            None => match self.escape_granter(self.objs[card.i()].owner) {
                Some(g) => self.objs[g.i()].def,
                None => return false,
            },
        };
        (0..def.additional.len()).any(|k| self.db.merged_cost(me, route, k as u8).is_some())
    }

    /// May a spell cast the way `from` says be cast for one of its own
    /// alternative costs (CR 118.9, 118.9a: one alternative cost at most)?
    /// From hand, and with a permission to cast the card for its costs (an
    /// effect's "you may cast" or "play that card", Elite Spellbinder's,
    /// Lurrus's or Serra Paragon's permission, retrace, which adds a cost):
    /// yes (rulings eb35fd18, 9950a418). Flashback, escape, mayhem,
    /// miracle, airbending, Bolas's Citadel's life and "without paying its
    /// mana cost" are alternative costs themselves: no.
    pub(crate) fn alt_allowed(from: crate::game::CastFrom) -> bool {
        use crate::game::CastFrom;
        matches!(
            from,
            CastFrom::Hand | CastFrom::Permission { free: false, .. } | CastFrom::Taxed(_) | CastFrom::Paragon | CastFrom::Retrace
        )
    }

    /// Can `p` cast `card` (not in hand) the way `from` says now?
    pub(crate) fn castable_via(&self, p: PlayerId, card: CardIdx, from: crate::game::CastFrom, classes: &[crate::pay::Class], sorcery_ok: bool) -> bool {
        let def = self.def_of(card);
        if !self.cast_timing_ok(p, card, sorcery_ok) {
            return false;
        }
        // For one of its alternative costs (CR 118.9; the mana cost may be
        // payable too: asked on casting, `cast_alt`).
        let alt_ok = !def.alt_costs.is_empty()
            && Self::alt_allowed(from)
            && (0..def.alt_costs.len()).any(|k| self.alt_payable(p, card, k, classes, from));
        // The first spell of a turn without paying its mana cost (ENGINE.md
        // 99.4).
        // (From a graveyard by its own warp ability only: its warp cost, no
        // other cost, CR 118.9a.)
        let warp_only = self.warp_only(p, card, from);
        let free = !warp_only && self.first_spell_free(p, from) && self.route_payable(p, card, crate::eoe_c::FREE_CAST, classes);
        // (Or with mana abilities activated while it is cast that feed its
        // graveyard cost, CR 601.2g: `feed_castable`, ENGINE.md 231.4.)
        let plain = !warp_only
            && (self.route_payable(p, card, from, classes) || self.target_discount_castable(p, card, from, classes) || self.feed_castable(p, card, from, 0));
        if !(alt_ok || free || plain) {
            return false;
        }
        // Overloaded (an alternative cost), no target is needed; otherwise
        // an overload spell's own target is.
        let spell = match &def.spell {
            Some(ab) if def.overload && !alt_ok => ab.modes.as_ref().map(|m| &m.list[0]),
            Some(_) if def.overload => return true,
            other => other.as_ref(),
        };
        match spell {
            None => true,
            Some(ab) => self.spell_targets_available(ab, p, card),
        }
    }

    /// Can `p` pay the cost of casting `card` (not in hand) the way `from`
    /// says (its mana cost or the route's cost, not an alternative cost of
    /// the card's own)?
    pub(crate) fn route_payable(&self, p: PlayerId, card: CardIdx, from: crate::game::CastFrom, classes: &[crate::pay::Class]) -> bool {
        let def = self.def_of(card);
        // Improvise (CR 702.126), convoke (702.51a): `spell_classes`.
        let with_artifacts = self.spell_classes(p, card, classes);
        let delved = self.delve_classes(p, card, &with_artifacts);
        let classes = &delved[..];
        let keep = self.escape_exiles(card, from);
        // Bolas's Citadel: life equal to its mana value (CR 119.4), kept from
        // the mana payment.
        let top_life = if from == crate::game::CastFrom::LibraryTop { def.mana_value() } else { 0 };
        if top_life as i64 > self.players[p as usize].life {
            return false;
        }
        // `extra`: the mana of additional costs announced (CR 601.2f).
        // (Escalate's discards with the rest: `escalate_any`.)
        let paid = |extra: &crate::mana::ManaCost| {
            if !def.additional.is_empty() {
                return self.options_payable(p, card, from, extra, keep, classes, None);
            }
            let base = match from {
                crate::game::CastFrom::Escape | crate::game::CastFrom::Retrace => self.route_extra(card, from, 0),
                _ => None,
            };
            self.escalate_any(p, card, base, |rest| {
                let mana = self.delve_reduced_with(card, p, self.route_mana_plus(card, p, from, extra), keep, rest);
                match (from, rest) {
                    (crate::game::CastFrom::Escape | crate::game::CastFrom::Retrace, _) => {
                        self.cost_payable(p, card, rest.expect("an escape or retrace cost"), &mana, classes, None, from)
                    }
                    (_, Some(r)) => self.cost_payable(p, card, &Self::with_life(r, top_life as u32), &mana, classes, None, from),
                    (_, None) => self.can_pay_with(p, &mana, classes, &crate::pay::Keep { allow: self.spend_allow_from(card, from), life: top_life as u32, ..Default::default() }),
                }
            })
        };
        // Spree (CR 702.172a): at least one mode's additional cost is paid.
        match self.spree_extras(card, p) {
            Some(extras) => extras.iter().any(|x| paid(x)),
            None => paid(&Default::default()),
        }
    }

    /// CR 601.2b: announce X, from 0 to the most the caster can pay (0 when
    /// cast without paying its mana cost, 107.3b). Choice: `ChooseMode`,
    /// `Game::ask_amount` (`NUMBER` + X while every value fits, else digits;
    /// `step` where they stand, ENGINE.md 100.2).
    pub(crate) fn choose_x(&mut self, id: u32, step: crate::decision::NumberStep) {
        let Some(pos) = self.item_index(id) else { return };
        let p = self.stack[pos].controller;
        let Some((lo, hi)) = self.x_range(pos) else { return };
        match self.answer.take() {
            Some(Choice::Number(k)) => match step.answer_amount(lo, hi, k) {
                crate::decision::NumberAnswer::Next(s) => self.agenda.push(Task::ChooseX { id, step: s }),
                crate::decision::NumberAnswer::Value(x) => {
                    let x = x as u32;
                    self.stack[pos].x = x;
                    self.note(|_| format!("X = {x}"));
                }
            },
            Some(other) => unreachable!("X answer {other:?}"),
            None => self.ask_amount(Task::ChooseX { id, step }, step, p, DecisionKind::ChooseMode, lo, hi),
        }
    }

    /// The values X may take for stack item `pos` (CR 601.2b, 602.2b,
    /// 107.3): `None` when no X is announced (an unkicked kicker {X}). Any
    /// X a payment pays (the cost's parts are counts: ENGINE.md 100.4.8; a
    /// cost whose u8 generic part would pass 255 was not offered).
    fn x_range(&self, pos: usize) -> Option<(u64, u64)> {
        let p = self.stack[pos].controller;
        if let StackKind::Ability { ability, source } = self.stack[pos].kind {
            // An activated ability's {X} (CR 602.2b): as much as can be paid,
            // and no more than its "X targets" can have.
            let id = self.stack[pos].id;
            let ad = self.db.def(ability.def).activated_def(ability.slot);
            let ctx = Ctx { controller: p, source: Some(source) };
            let mut cap = u32::MAX as u64;
            if let crate::db::ActEffect::Stack(ab) = &ad.effect {
                for tr in ab.targets.iter().filter(|t| t.max == crate::db::X_TARGETS) {
                    cap = cap.min(self.target_candidates(tr, &ctx, &[Target::Stack(id)]).len() as u64);
                }
            }
            // "Tap X untapped artifacts you control" (EoE W3): as many as
            // can be tapped with the mana still payable.
            if ad.cost.tap_x.is_some() {
                cap = cap.min(self.tap_x_most(p, source.idx, ad));
            }
            // (Not with the source's own mana when the cost taps it: an
            // artifact Urza could tap for mana, ENGINE.md 31.)
            let exclude = Self::mana_exclude(source.idx, ad);
            let classes = self.mana_classes(p, exclude);
            let keep = crate::pay::Keep { allow: self.ability_allow(source.idx), ..Self::keep_for(source.idx, &ad.cost, exclude) };
            let most = crate::decision::most_allowed(0, cap, |x| {
                let m = self.act_mana_x(p, source.idx, ad, x as u32);
                self.can_pay_without(p, &m, &classes, &keep, exclude)
            });
            return Some((0, most));
        }
        let StackKind::Spell { card } = self.stack[pos].kind else { return None };
        let item = &self.stack[pos];
        // (Cast for a granted alternative cost, which has no {X}: X is 0 too,
        // CR 107.3b; ENGINE.md 99.15.)
        let free = matches!(item.from, crate::game::CastFrom::Permission { free: true, .. } | crate::game::CastFrom::LibraryTop)
            || self.cast_for_granted_alt(card, item);
        // A spell's X with its cost: payable (any amount, ENGINE.md
        // 100.4.8).
        // (Or with mana abilities activated while it is cast that feed its graveyard cost, CR 601.2g: the 601.2g
        // step searched with that X, as castability searches it with the least, `feed_completes`; ENGINE.md 249.2.)
        // (The additional cost option is announced after X: with some option, `feed_completes_ahead`, 254.4.)
        let pays = |x: u64| {
            let mut tmp = item.clone();
            tmp.x = x as u32;
            let cost = self.total_mana(card, &tmp);
            self.can_pay_spell(card, &tmp, &cost) || self.feed_completes_ahead(card, &tmp, false)
        };
        if self.def_of(card).times_cost.as_ref().is_some_and(|t| t.x) {
            // Kicker {X} (CR 601.2b): announced only if kicked, at least
            // `x_min`; as much as can be paid.
            if item.times == 0 {
                return None;
            }
            let lo = self.def_of(card).x_min as u64;
            return Some((lo, crate::decision::most_allowed(lo, u32::MAX as u64, pays)));
        }
        let most = if self.def_of(card).x_life {
            // "Pay X life" (CR 119.4: no more than one's life total; X isn't
            // in the mana cost, so a free cast doesn't fix it, 107.3b).
            // The life the mana payment may need is kept (a painland).
            // (Any amount up to the life total: `pay::Keep::life` is a u32.)
            let life = self.players[p as usize].life.max(0) as u64;
            let cost = self.total_mana(card, item);
            let allow = self.spend_allow_from(card, item.from);
            // (Its convoke's and improvise's sources too, as its payment's:
            // ENGINE.md 229.3.)
            let def = self.def_of(card);
            let classes = self.spell_pay_classes(p, None, if def.improvise { types::ARTIFACT } else { 0 }, def.casting.convoke, allow);
            crate::decision::most_allowed(0, life, |v| {
                let life = u32::try_from(v).expect("X life within the life total");
                self.can_pay_with(p, &cost, &classes, &crate::pay::Keep { life, allow, ..Default::default() }) || {
                    // (As a mana X above: ENGINE.md 249.2.)
                    let mut tmp = item.clone();
                    tmp.x = life;
                    self.feed_completes_ahead(card, &tmp, false)
                }
            })
        } else if !free {
            // CR 601.2f: X is part of the mana cost, before reductions. Cast
            // with a permission for a mana value n or less (Lurrus, Serra
            // Paragon), no more than keeps the spell's mana value n (202.3e:
            // X counts on the stack; ruling 90a8974d).
            let limit = self.x_limit(card, item);
            // The least X (CR 107.3, 601.2b, 601.2g): 0 - or, when the cast can't be paid at X = 0 and its total cost
            // there has no mana (so no 601.2g step and no feeding ability), the least X whose total cost has some:
            // the X castability counted (`feed_castable`, ENGINE.md 254.2). X = 0 is then no option.
            let mut lo = 0u64;
            if !pays(0) {
                if let Some(x) = self.first_x_with_mana(card, item).filter(|&x| pays(x as u64)) {
                    lo = x as u64;
                }
            }
            return Some((lo, crate::decision::most_allowed(lo, limit, pays)));
        } else {
            0
        };
        Some((0, most))
    }

    /// The most X spell `card` (on the stack as `item`) may announce in its mana cost besides what can be paid: cast
    /// with a permission for a mana value n or less (Lurrus, Serra Paragon), no more than keeps the spell's mana
    /// value n (CR 202.3e: X counts on the stack; ruling 90a8974d); 0 for a cast whose X is 0 (107.3b: without
    /// paying its mana cost, for a granted alternative cost).
    pub(crate) fn x_limit(&self, card: CardIdx, item: &StackItem) -> u64 {
        if matches!(item.from, crate::game::CastFrom::Permission { free: true, .. } | crate::game::CastFrom::LibraryTop) || self.cast_for_granted_alt(card, item) {
            return 0;
        }
        let r = self.obj_ref(card);
        match self.marks.iter().find_map(|&(o, m)| match m {
            crate::game::Mark::MvCap(n) if o == r => Some(n),
            _ => None,
        }) {
            Some(n) => {
                let d = self.def_of(card);
                (n.saturating_sub(d.mana_value()) / d.x_pips.max(1)) as u64
            }
            None => u32::MAX as u64,
        }
    }

    /// Mana value (CR 202.3), with X on the stack (202.3e): exact (a card's
    /// `u8` plus a `u32` X times its X pips fits a `u64`).
    pub(crate) fn mana_value_of(&self, c: CardIdx) -> u64 {
        let x = if self.objs[c.i()].zone == Zone::Stack {
            self.stack.iter().find(|s| s.kind == StackKind::Spell { card: c }).map_or(0, |s| s.x)
        } else {
            0
        };
        self.mana_value_with_x(c, x)
    }

    /// Object `c`'s mana value with `x` the value of its X (CR 202.3: the
    /// number chosen while it is a spell, 0 anywhere else, 202.3e): the one
    /// rule of mana value, read now (`mana_value_of`) and as the object
    /// leaves the battlefield or the stack, for its last known information
    /// (CR 608.2h: `Game::lki_copy`, `Game::spell_lki`; ENGINE.md 226).
    pub(crate) fn mana_value_with_x(&self, c: CardIdx, x: u32) -> u64 {
        // A copy "with no mana cost" (eternalize) has mana value 0.
        if self.exc(c).is_some_and(|e| e.no_cost) {
            return 0;
        }
        // A copy of the back face of a nonmodal double-faced object (a
        // permanent copying a transformed Delver of Secrets; a token copy with
        // its back face up, 707.8a; a copy of such a spell) has mana value 0,
        // not its front face's (CR 202.3b; ENGINE.md 220.2).
        if self.def_of(c).front_mv.is_some() && (self.is_copy(c) || self.is_copy_obj(c)) {
            return 0;
        }
        self.def_of(c).mana_value() as u64 + x as u64 * self.def_of(c).x_pips as u64
    }

    /// Can `p` pay one of the spell's additional-cost options (CR 601.2b),
    /// cast the way `from` says with the additional mana `extra` announced:
    /// the option's mana is part of the total cost before reductions
    /// (601.2f; `keep`: graveyard cards escape exiles, left out of delve).
    /// For kicker, only an option whose effect has its targets.
    #[allow(clippy::too_many_arguments)]
    fn options_payable(
        &self,
        p: PlayerId,
        card: CardIdx,
        from: crate::game::CastFrom,
        extra: &crate::mana::ManaCost,
        keep: u8,
        classes: &[crate::pay::Class],
        exclude: Option<CardIdx>,
    ) -> bool {
        let def = self.def_of(card);
        let delved = self.delve_classes(p, card, classes);
        let classes = &delved[..];
        // Bolas's Citadel's life, paid after the mana: kept (ENGINE.md 38).
        let top_life = if from == crate::game::CastFrom::LibraryTop { def.mana_value() } else { 0 };
        // (A granted escape or retrace with the option: their one cost.)
        def.additional.iter().enumerate().filter_map(|(k, _)| self.route_extra(card, from, k as u8).map(|o| (k, o))).any(|(k, o)| {
            (!def.kicker
                || def
                    .spell
                    .as_ref()
                    .and_then(|ab| ab.modes.as_ref())
                    .is_some_and(|m| self.spell_targets_available(&m.list[k], p, card)))
                && self.escalate_any(p, card, Some(o), |r| {
                    let r = r.expect("a cost");
                    let cost = self.delve_reduced_with(card, p, self.route_mana_plus(card, p, from, &extra.plus(&o.mana)), keep, Some(r));
                    self.cost_payable(p, card, &Self::with_life(r, top_life as u32), &cost, classes, exclude, from)
                })
        })
    }

    /// A delve spell's cost with as much generic mana as its caster's
    /// graveyard can pay (castability, CR 702.66).
    /// (`keep`: graveyard cards another part of the cost exiles, escape.)
    pub(crate) fn delve_reduced(&self, card: CardIdx, p: PlayerId, cost: crate::mana::ManaCost, keep: u8) -> crate::mana::ManaCost {
        self.delve_reduced_with(card, p, cost, keep, None)
    }

    /// `delve_reduced` with the cards `rest`, the cost's other parts, can
    /// put into the graveyard for delve to exile: its discards (CR 601.2h:
    /// the discard paid first; `delve_feed`, ENGINE.md 100.4.9).
    pub(crate) fn delve_reduced_with(&self, card: CardIdx, p: PlayerId, cost: crate::mana::ManaCost, keep: u8, rest: Option<&crate::db::Cost>) -> crate::mana::ManaCost {
        if !self.def_of(card).delve {
            return cost;
        }
        let n = self.graveyard_cards(p).filter(|&c| c != card).count().saturating_sub(keep as usize) + self.delve_feed(p, card, rest);
        cost.less_generic(n as u64)
    }

    /// `p`'s mana sources that sacrifice themselves and are cards (one mana,
    /// no mana cost: Lotus Petal), in canonical order: delve may exile them
    /// once their mana ability is activated (CR 601.2g-h). Only `p`'s own
    /// cards: another player's Lotus Petal that `p` controls goes to its
    /// owner's graveyard (CR 400.3; ENGINE.md 51).
    pub(crate) fn delve_sources(&self, p: PlayerId) -> Vec<CardIdx> {
        let classes = self.mana_classes(p, None);
        let mut out: Vec<CardIdx> = Vec::new();
        for cl in &classes {
            // (One mana or several, Black Lotus's: docs/shortcuts.md 13.16.)
            if crate::pay::delve_source(cl) {
                for s in cl.members.iter() {
                    // (Only a card that would reach the graveyard: not under
                    // Yawgmoth's Will or an opponent's Dauthi Voidwalker,
                    // CR 614.1a; ENGINE.md 38.)
                    if self.feeds_graveyard(p, s.card) && !out.contains(&s.card) {
                        out.push(s.card);
                    }
                }
            }
        }
        out.sort_by_key(|c| self.permanents_of(p).position(|x| x == *c));
        out
    }

    /// Is graveyard card `c` chosen for a delve, to be exiled as the cost is
    /// paid (`Mark::DelveExile`)?
    pub(crate) fn delve_exiling(&self, c: CardIdx) -> bool {
        !self.marks.is_empty() && self.marks.iter().any(|&(o, m)| o.idx == c && m == crate::game::Mark::DelveExile && self.live(o))
    }

    /// Exile the graveyard cards chosen for delve (in the order chosen) as
    /// the payment of their spell's cost ends (CR 601.2h, after the mana
    /// abilities of 601.2g; ENGINE.md 51).
    /// (`spell`: the spell being paid for, whose permanent may count the
    /// cards exiled with it, `record_exiled_to_pay`.)
    pub(crate) fn exile_delved(&mut self, p: PlayerId, spell: Option<CardIdx>) {
        if !self.marks.iter().any(|&(_, m)| m == crate::game::Mark::DelveExile) {
            return;
        }
        let picked: Vec<ObjRef> = self.marks.iter().filter(|&&(_, m)| m == crate::game::Mark::DelveExile).map(|&(o, _)| o).collect();
        self.marks.retain(|&(_, m)| m != crate::game::Mark::DelveExile);
        for r in picked {
            if self.live(r) && self.objs[r.idx.i()].zone == Zone::Graveyard {
                self.note(|g| format!("P{p} exiles {} (delve)", g.name(r.idx)));
                let e = self.move_card(r.idx, Zone::Exile, Pos::Top);
                self.record_exiled_to_pay(spell, e);
            }
        }
    }

    /// A card `e` (in exile) that delve exiled to pay the cost of `spell`:
    /// noted on the spell when its permanent counts the cards exiled with it
    /// (CR 607.2q: "exiled with it" are the cards exiled to pay the cost of
    /// the spell that became it; Murktide Regent, ENGINE.md 54). Nothing for
    /// any other spell.
    pub(crate) fn record_exiled_to_pay(&mut self, spell: Option<CardIdx>, e: ObjRef) {
        if let Some(s) = spell.filter(|&s| self.def_of(s).counters_per_exiled.is_some()) {
            if self.objs[e.idx.i()].zone == Zone::Exile && self.live(e) {
                let r = self.obj_ref(s);
                self.marks.push((r, crate::game::Mark::ExiledToPay(e)));
            }
        }
    }

    /// The cards a resolving permanent spell's permanent enters with a
    /// counter for (`CardDef::counters_per_exiled`): those its delve exiled
    /// that are still in exile (the same objects, CR 400.7) and match the
    /// filter by their own characteristics (CR 607.2q). 0 for a copy of the
    /// spell (it wasn't cast: no cost was paid, CR 707.10) or any other spell.
    pub(crate) fn exiled_to_pay_count(&self, spell: CardIdx) -> u8 {
        let Some(f) = &self.def_of(spell).counters_per_exiled else { return 0 };
        if self.marks.is_empty() || self.is_copy_obj(spell) {
            return 0;
        }
        let r = self.obj_ref(spell);
        let n = self
            .marks
            .iter()
            .filter(|&&(o, m)| match m {
                crate::game::Mark::ExiledToPay(e) => {
                    o == r
                        && self.live(e)
                        && self.objs[e.idx.i()].zone == Zone::Exile
                        && self.db.def_matches(f, self.objs[e.idx.i()].def) == Some(true)
                }
                _ => false,
            })
            .count();
        n.min(u8::MAX as usize) as u8
    }

    /// Was `c` chosen to be exiled for delve once activated?
    pub(crate) fn delve_late(&self, c: CardIdx) -> bool {
        let r = self.obj_ref(c);
        self.marks.iter().any(|&(o, m)| o == r && m == crate::game::Mark::DelveLate)
    }

    /// `classes` with delve's due (ENGINE.md 18): each mana source that
    /// sacrifices itself and is a card pays its mana and, exiled from the
    /// graveyard afterwards, one more generic mana of a delve spell.
    pub(crate) fn delve_classes<'a>(&self, p: PlayerId, card: CardIdx, classes: &'a [crate::pay::Class]) -> std::borrow::Cow<'a, [crate::pay::Class]> {
        use crate::pay::Yield;
        if !self.def_of(card).delve {
            return std::borrow::Cow::Borrowed(classes);
        }
        // Before the spell's 601.2g step ends (castability, its
        // announcements, the step: `before_cast_mana`), every mana ability the
        // step may activate whose card or sacrificed permanent goes to the
        // graveyard feeds delve too: one with a mana cost (Chromatic Star), a
        // sacrifice for another's ability (Squandered Resources' land, Rain of
        // Filth's); of a spell whose mana can't be spent, its card only (its
        // mana pays nothing): ENGINE.md 231.4.
        let step = self.before_cast_mana(card);
        let feeds = |cl: &crate::pay::Class| crate::pay::delve_source(cl) || step && (cl.sac_self || cl.members.first().is_some_and(|s| crate::pay::is_sac_slot(s.slot)));
        let no_mana = step && self.def_of(card).casting.no_mana;
        let more: Vec<crate::pay::Class> = if no_mana { self.no_mana_feeders(p) } else { Vec::new() };
        if more.is_empty() && !classes.iter().any(feeds) {
            return std::borrow::Cow::Borrowed(classes);
        }
        let mut out = classes.to_vec();
        out.extend(more);
        let mut kept = Vec::new();
        for cl in out.iter_mut() {
            if cl.delve || !feeds(cl) {
                continue;
            }
            // (Tokens cease to exist: no delve; nor a card exiled instead of
            // going to the graveyard, under Yawgmoth's Will or an opponent's
            // Dauthi Voidwalker: `delve_sources`, ENGINE.md 49; nor another
            // player's card, which goes to its owner's graveyard, CR 400.3,
            // ENGINE.md 51.)
            let mut cards = crate::pay::Members::new();
            for s in cl.members.iter() {
                if !self.feeds_graveyard(p, s.card) {
                    kept.push((cl.clone(), *s));
                } else {
                    cards.push(*s);
                }
            }
            if cards.is_empty() {
                continue;
            }
            cl.members = cards;
            match cl.yld {
                Yield::One(u) => {
                    let prods = (0..6).filter(|&t| u.mask & (1 << t) != 0).map(|t| std::array::from_fn(|i| (i == t) as u8)).collect();
                    cl.yld = Yield::Multi { prods, units: Some(vec![u, crate::mana::Unit::free(0u8)]) };
                }
                // (Several mana, Black Lotus's, or Wizard's Rockets: the
                // typeless unit with each production, `Class::delve`;
                // docs/shortcuts.md 13.16.)
                Yield::Multi { .. } => cl.delve = true,
            }
        }
        for (cl, s) in kept {
            let mut m = crate::pay::Members::new();
            m.push(s);
            out.push(crate::pay::Class { members: m, ..cl });
        }
        std::borrow::Cow::Owned(out)
    }

    /// Graveyard cards an escape cost exiles (0 for other routes).
    pub(crate) fn escape_exiles(&self, card: CardIdx, from: crate::game::CastFrom) -> u8 {
        match from {
            crate::game::CastFrom::Escape => self.route_extra(card, from, 0).map_or(0, |c| c.exile_graveyard),
            _ => 0,
        }
    }

    /// CR 702.66a: exile cards from the graveyard, each paying {1}; one
    /// decision per card in increasing slot order, `PASS` when the rest of
    /// the cost can be paid.
    pub(crate) fn delve(&mut self, id: u32) {
        let Some(pos) = self.item_index(id) else { return };
        let StackKind::Spell { card } = self.stack[pos].kind else { return };
        let p = self.stack[pos].controller;
        match self.answer.take() {
            // A mana source that sacrifices itself: activated while paying,
            // then exiled (CR 601.2g-h; `Mark::DelveLate`).
            Some(Choice::Card(c)) if self.objs[c.i()].zone == Zone::Battlefield => {
                let r = self.obj_ref(c);
                self.marks.push((r, crate::game::Mark::DelveLate));
                self.stack[pos].delved += 1;
                self.agenda.push(Task::Delve { id });
                return;
            }
            // A hand card the cost will discard (retrace's land card): the
            // discard paid before the mana with delve (CR 601.2h: any order),
            // the card exiled once it is in the graveyard (`exile_promised`;
            // ENGINE.md 100.4.9). Revealed now: the cost discards it (it is
            // public from the promise on, no hidden card waits on a
            // decision).
            Some(Choice::Card(c)) if self.objs[c.i()].zone == Zone::Hand => {
                let r = self.obj_ref(c);
                self.reveal(c);
                self.marks.push((r, crate::game::Mark::DelvePromised));
                self.stack[pos].delved += 1;
                self.agenda.push(Task::Delve { id });
                return;
            }
            // A graveyard card: chosen now, exiled as the total cost is
            // paid (CR 601.2h, 702.66a), after the mana abilities (601.2g),
            // so a mana ability that reads the graveyard sees it whole:
            // Fanatic of Rhonas's {G}{G}{G}{G} with Dragon's Rage Channeler
            // grown by delirium (fuzz game 10013181: delve exiled a creature
            // card first, delirium was gone and Dig Through Time's
            // {3}{U}{U} had no payment; ENGINE.md 51). It stays where it is
            // until then (`Mark::DelveExile`; `exile_delved`).
            Some(Choice::Card(c)) => {
                let at = self.players[self.zp(p as usize)].graveyard.iter().position(|&x| x == c).unwrap_or(0);
                let r = self.obj_ref(c);
                self.marks.push((r, crate::game::Mark::DelveExile));
                let item = &mut self.stack[pos];
                item.delved += 1;
                item.delve_floor = (at + 1) as u8;
                self.agenda.push(Task::Delve { id });
                return;
            }
            Some(Choice::Pass) => return,
            Some(other) => unreachable!("delve answer {other:?}"),
            None => {}
        }
        let item = &self.stack[pos];
        let cost = self.total_mana(card, item).less_generic(item.delved as u64);
        if cost.generic == 0 {
            return;
        }
        // The fewest more cards that leave a payable cost (castability
        // made sure some number does).
        let allow = self.spend_allow_from(card, item.from);
        let gy_cards = self.graveyard_cards(p).count() as u64;
        // (Of a spell whose mana can't be spent: what its convoke can pay,
        // ENGINE.md 220.1.)
        // (A spell whose mana can't be spent: no mana source is activated for
        // it, a Lotus Petal neither; its mana floated first, the Petal is a
        // graveyard card like any, ENGINE.md 220.1.)
        let late = if allow.no_mana { Vec::new() } else { self.delve_sources(p) };
        let committed: Vec<CardIdx> = late.iter().copied().filter(|&c| self.delve_late(c)).collect();
        // (The sources committed to delve are activated by their own ability: no other use of their cards pays the
        // rest, `delve_rest_payable_using`; ENGINE.md 231.)
        let need = (0..=cost.generic.min(gy_cards)).find(|&d| self.delve_rest_payable_using(p, card, &cost.less_generic(d), allow, &committed)).unwrap_or(cost.generic) as usize;
        let floor = item.delve_floor as usize;
        let keep = self.escape_exiles(card, item.from) as usize;
        let gy = &self.players[self.zp(p as usize)].graveyard;
        // (Hand cards promised: not graveyard picks, ENGINE.md 100.4.9.)
        let promised = self.delve_promised(p);
        // Picks go up the graveyard (each set once), leaving enough cards
        // above for the picks still needed. (Cards only: a token there isn't
        // one, CR 108.2. The cards picked so far, below `floor`, are still
        // there: not counted.)
        let card_at = |i: usize| !self.is_token(gy[i]);
        let n_cards = (0..gy.len()).filter(|&i| card_at(i)).count().saturating_sub((item.delved as usize).saturating_sub(committed.len() + promised.len()));
        // (And leaving the cards an escape cost exiles, CR 702.138a, after the picks still needed, not after this
        // one alone: once a graveyard card is picked no source or hand card is delved any more, so a pick while the
        // graveyard can't give all of them is a dead end - Dig Through Time escaped with seven cards there, three
        // of them the escape's, and a Black Lotus to delve: four cards picked first left {2}{U}{U} and the Lotus's
        // three mana. ENGINE.md 247.5.)
        let mut opts: Vec<Opt> = gy
            .iter()
            .enumerate()
            .filter(|&(i, _)| card_at(i) && i >= floor && (i..gy.len()).filter(|&j| card_at(j)).count() >= need && n_cards >= keep + need.max(1))
            .map(|(_, &c)| Opt { action: self.graveyard_action(p, c), choice: Choice::Card(c) })
            .collect();
        // Mana sources that sacrifice themselves (Lotus Petal), first and
        // in canonical order: in the graveyard by the time delve's cards are
        // exiled (CR 601.2g before 601.2h), when the rest stays payable.
        if item.delved as usize == committed.len() {
            let gy_left = n_cards.saturating_sub(keep);
            let after = late.iter().rposition(|c| committed.contains(c)).map_or(0, |i| i + 1);
            for (j, &c) in late.iter().enumerate().skip(after) {
                let rest = cost.less_generic(1);
                // (The sources after it may be delved as well: castability
                // counted each, `delve_classes`; ENGINE.md 49.)
                let later = late.len() - j - 1;
                // (Each source delved is activated by its own ability: this one, the committed ones, and the later
                // ones a count past the graveyard's takes - each set of them, ENGINE.md 231.)
                let pays = |d: u64| {
                    let extra = (d as usize).saturating_sub(gy_left);
                    crate::cast_mana::subsets(&late[j + 1..], extra).into_iter().any(|more| {
                        let mut used = committed.clone();
                        used.push(c);
                        used.extend(more);
                        self.delve_rest_payable_using(p, card, &rest.less_generic(d), allow, &used)
                    })
                };
                if (0..=((gy_left + later) as u64).min(rest.generic)).any(pays) {
                    opts.push(Opt { action: self.perm_action(p, c), choice: Choice::Card(c) });
                }
            }
        }
        // Hand cards the cost discards (retrace's land card), after the
        // sources and before the graveyard's cards, in increasing hand order
        // (each set once): `promise_options`.
        if item.delved as usize == committed.len() + promised.len() {
            if let Some(rest_cost) = self.spell_rest(card, item) {
                let gy_left = n_cards.saturating_sub(keep);
                opts.extend(self.promise_options(p, card, &cost, &rest_cost, gy_left, allow));
            }
        }
        if need == 0 || opts.is_empty() {
            opts.push(Opt { action: act::PASS, choice: Choice::Pass });
        }
        self.ask(Task::Delve { id }, p, DecisionKind::ChooseGraveyardCard, opts);
    }

    // ---- delve and a cost's discards (CR 601.2h; ENGINE.md 100.4.9) ---------

    /// The cost spell `card` (on the stack as `item`) pays besides its mana:
    /// its alternative cost's rest, or the additional cost chosen (retrace's
    /// land card merged in); with escalate's discards for the modes chosen
    /// beyond the first (CR 702.120a: an additional cost, paid with the
    /// others in any order, 601.2h; ENGINE.md 100.4.10).
    pub(crate) fn spell_rest(&self, card: CardIdx, item: &crate::game::StackItem) -> Option<std::borrow::Cow<'static, crate::db::Cost>> {
        let base = if item.alt > 0 { Some(self.item_alt_rest(card, item)) } else { self.route_extra(card, item.from, item.cost_option) };
        let n = self.escalated(card, item);
        if n == 0 {
            return base.map(std::borrow::Cow::Borrowed);
        }
        Some(std::borrow::Cow::Owned(Self::with_escalate(base, n)))
    }

    /// Can spell `card` (on the stack as `item`, with its alternative cost and
    /// option chosen, X not yet) be paid with `n` cards discarded for escalate
    /// besides the rest of its cost (CR 702.120a, 601.2f-h; ENGINE.md
    /// 100.4.10)?
    pub(crate) fn escalated_payable(&self, card: CardIdx, item: &crate::game::StackItem, n: usize) -> bool {
        let base = if item.alt > 0 { Some(self.item_alt_rest(card, item)) } else { self.route_extra(card, item.from, item.cost_option) };
        let rest = Self::with_escalate(base, u8::try_from(n).expect("escalate: at most 255 modes"));
        self.spell_payable(card, item, &self.total_mana(card, item), Some(&rest))
    }

    /// Castability with escalate (CR 702.120a, 601.2b; ENGINE.md 100.4.10):
    /// `pays` the cost with `rest` besides the mana, or with `rest` and `e`
    /// cards discarded for escalate for some `e` such that `e + 1` of
    /// `card`'s modes have their targets now (more discards can help: the
    /// cards they put into the graveyard exiled for escape).
    pub(crate) fn escalate_any(&self, p: PlayerId, card: CardIdx, rest: Option<&crate::db::Cost>, pays: impl Fn(Option<&crate::db::Cost>) -> bool) -> bool {
        if pays(rest) {
            return true;
        }
        let Some(m) = self.def_of(card).spell.as_ref().and_then(|ab| ab.modes.as_ref()).filter(|m| m.escalate_discard) else { return false };
        let with_targets = m.list.iter().filter(|ab| self.spell_targets_available(ab, p, card)).count().min(m.max as usize);
        (1..with_targets).any(|e| {
            let c = Self::with_escalate(rest, u8::try_from(e).expect("escalate: at most 255 modes"));
            pays(Some(&c))
        })
    }

    /// Escalate's discards (CR 702.120a): one for each mode of spell `card`
    /// chosen beyond the first.
    pub(crate) fn escalated(&self, card: CardIdx, item: &crate::game::StackItem) -> u8 {
        let esc = self.def_of(card).spell.as_ref().and_then(|ab| ab.modes.as_ref()).is_some_and(|m| m.escalate_discard);
        if !esc {
            return 0;
        }
        u8::try_from(item.modes.len().saturating_sub(1)).expect("escalate: at most 255 modes")
    }

    /// Cost `base` (none: nothing) with `n` more cards to discard, escalate's
    /// ("discard a card": the cost's discard without a filter, `merge_costs`).
    pub(crate) fn with_escalate(base: Option<&crate::db::Cost>, n: u8) -> crate::db::Cost {
        let e = crate::db::Cost { discard: n, ..crate::db::Cost::default() };
        match base {
            Some(b) => crate::db::merge_costs(b, &e).expect("escalate's discards merge into a spell's cost (one discard without a filter)"),
            None => e,
        }
    }

    /// May discard `k` of `cost` (0: `discard_also`, retrace's land card; 1:
    /// `discard`) take hand card `c`?
    fn discard_slot_fits(&self, p: PlayerId, card: CardIdx, cost: &crate::db::Cost, k: usize, c: CardIdx) -> bool {
        let (n, f) = match k {
            0 => (cost.discard_also.as_ref().map_or(0, |d| d.0), cost.discard_also.as_ref().map(|d| &d.1)),
            _ => (cost.discard, cost.discard_filter.as_ref()),
        };
        n > 0
            && c != card
            && f.is_none_or(|f| {
                let ctx = Ctx { controller: p, source: Some(self.obj_ref(card)) };
                self.card_matches(f, c, &ctx)
            })
    }

    /// The most cards of `set` the discards of `cost` take together, with
    /// `left` discards of each kind (`discard_also`, `discard`) still to
    /// make: each card one discard whose filter it matches. (Two kinds of
    /// discard: a matching's size is its least cut, min(a + b, a + |B|, |A|
    /// + b, |A or B|), A and B the cards each kind may take.)
    pub(crate) fn discards_take(&self, p: PlayerId, card: CardIdx, cost: &crate::db::Cost, set: &[CardIdx], left: (usize, usize)) -> usize {
        let fa = |c: CardIdx| left.0 > 0 && self.discard_slot_fits(p, card, cost, 0, c);
        let fb = |c: CardIdx| left.1 > 0 && self.discard_slot_fits(p, card, cost, 1, c);
        let a = set.iter().filter(|&&c| fa(c)).count();
        let b = set.iter().filter(|&&c| fb(c)).count();
        let u = set.iter().filter(|&&c| fa(c) || fb(c)).count();
        (left.0 + left.1).min(left.0 + b).min(a + left.1).min(u)
    }

    /// Would hand card `c` of `p`, discarded, be a card in `p`'s graveyard
    /// (delve may exile it then; not a card exiled instead, CR 614.1a, nor
    /// another player's, which goes to its owner's graveyard, CR 400.3)?
    fn discard_feeds_delve(&self, p: PlayerId, c: CardIdx) -> bool {
        self.objs[c.i()].owner == p && matches!(self.replaced_dest(c, Zone::Hand, Zone::Graveyard), crate::game::Dest::To(Zone::Graveyard))
    }

    /// The hand cards `p` has promised to delve once its cost discards them
    /// (`Mark::DelvePromised`), in the order promised.
    pub(crate) fn delve_promised(&self, p: PlayerId) -> Vec<CardIdx> {
        if self.marks.is_empty() {
            return Vec::new();
        }
        self.marks
            .iter()
            .filter(|&&(o, m)| m == crate::game::Mark::DelvePromised && self.live(o) && self.objs[o.idx.i()].owner == p)
            .map(|&(o, _)| o.idx)
            .collect()
    }

    /// How many cards `cost`'s discards can put into `p`'s graveyard for
    /// `card`'s delve to exile (castability: CR 601.2h, the discards paid
    /// before the mana; ENGINE.md 100.4.9).
    pub(crate) fn delve_feed(&self, p: PlayerId, card: CardIdx, cost: Option<&crate::db::Cost>) -> usize {
        let Some(cost) = cost else { return 0 };
        if !self.def_of(card).delve || (cost.discard == 0 && cost.discard_also.is_none()) {
            return 0;
        }
        let cands: Vec<CardIdx> = self.players[p as usize].hand.iter().copied().filter(|&c| c != card && self.discard_feeds_delve(p, c)).collect();
        let left = (cost.discard_also.as_ref().map_or(0, |d| d.0 as usize), cost.discard as usize);
        self.discards_take(p, card, cost, &cands, left)
    }

    /// Delve's choices of hand cards the cost will discard (each exiled once
    /// it is in the graveyard, `exile_promised`): the first card not promised
    /// of each definition from the last one promised on (each set once), that
    /// the cost's discards can take with those promised already, and whose
    /// promise leaves the payment payable (`gy_left`: the graveyard's cards
    /// left to delve).
    fn promise_options(&self, p: PlayerId, card: CardIdx, cost: &crate::mana::ManaCost, rest_cost: &crate::db::Cost, gy_left: usize, allow: crate::doomsday_b::Allow) -> Vec<Opt> {
        let promised = self.delve_promised(p);
        let left = (rest_cost.discard_also.as_ref().map_or(0, |d| d.0 as usize), rest_cost.discard as usize);
        if promised.len() >= left.0 + left.1 {
            return Vec::new();
        }
        // (The order hand slots take their cards in, ENGINE.md 128.)
        let hand = self.hand_slot_order_in(p);
        // (Per definition, from the run of the last one promised on.)
        let from = promised.last().map_or(0, |&c| {
            let d = self.objs[c.i()].def;
            hand.iter().position(|&x| self.objs[x.i()].def == d).expect("a promised card in hand")
        });
        let mut runs: Vec<(usize, CardIdx)> = Vec::new();
        let mut i = 0;
        while i < hand.len() {
            let def = self.objs[hand[i].i()].def;
            let mut j = i;
            while j < hand.len() && self.objs[hand[j].i()].def == def {
                j += 1;
            }
            if i >= from {
                if let Some(&c) = hand[i..j].iter().find(|&&c| c != card && !promised.contains(&c) && self.discard_feeds_delve(p, c)) {
                    runs.push((i, c));
                }
            }
            i = j;
        }
        let rest = cost.less_generic(1);
        let mut opts = Vec::new();
        for (k, &(i, c)) in runs.iter().enumerate() {
            let mut set = promised.clone();
            set.push(c);
            if self.discards_take(p, card, rest_cost, &set, left) < set.len() {
                continue;
            }
            // (The promises still possible after it.)
            let mut all = set.clone();
            all.extend(runs[k + 1..].iter().map(|r| r.1));
            let later = self.discards_take(p, card, rest_cost, &all, left) - set.len();
            if (0..=((gy_left + later) as u64).min(rest.generic)).any(|d| self.delve_rest_payable(p, card, &rest.less_generic(d), allow)) {
                opts.push(Opt { action: act::HAND + i as u16, choice: Choice::Card(c) });
            }
        }
        opts
    }

    /// Exile the hand cards promised to `spell`'s delve, discarded by its cost
    /// and now in `p`'s graveyard (CR 702.66a, 601.2h: the discard paid
    /// first, then the mana with delve).
    pub(crate) fn exile_promised(&mut self, p: PlayerId, spell: Option<CardIdx>) {
        if !self.marks.iter().any(|&(_, m)| m == crate::game::Mark::DelvePromised) {
            return;
        }
        let promised: Vec<ObjRef> = self.marks.iter().filter(|&&(_, m)| m == crate::game::Mark::DelvePromised).map(|&(o, _)| o).collect();
        self.marks.retain(|&(_, m)| m != crate::game::Mark::DelvePromised);
        for r in promised {
            let c = r.idx;
            assert!(
                self.objs[c.i()].zone == Zone::Graveyard,
                "a card promised to delve was not discarded: {}\n{}",
                self.name(c),
                self.log_lines().join("\n")
            );
            self.note(|g| format!("P{p} exiles {} (delve)", g.name(c)));
            let e = self.move_card(c, Zone::Exile, Pos::Top);
            self.record_exiled_to_pay(spell, e);
        }
    }

    /// The card a discard of definition `c` takes: a card of `c`'s
    /// definition promised to delve, if one is in hand (equal definitions in
    /// a hand are one choice, ENGINE.md 10), else `c`.
    pub(crate) fn promised_twin(&self, p: PlayerId, c: CardIdx) -> CardIdx {
        let d = self.objs[c.i()].def;
        self.delve_promised(p).into_iter().find(|&x| self.objs[x.i()].def == d && self.objs[x.i()].zone == Zone::Hand).unwrap_or(c)
    }

    /// May the discards of `cost` with `left` still to make (after this one)
    /// take every card promised to delve still in hand but `taken`?
    pub(crate) fn promises_kept(&self, p: PlayerId, card: CardIdx, cost: &crate::db::Cost, taken: CardIdx, left: (usize, usize)) -> bool {
        let pend: Vec<CardIdx> = self.delve_promised(p).into_iter().filter(|&c| c != taken && self.objs[c.i()].zone == Zone::Hand).collect();
        pend.is_empty() || self.discards_take(p, card, cost, &pend, left) == pend.len()
    }

    /// Is hand card `c` promised to a delve in progress (`Mark::DelvePromised`)?
    pub(crate) fn delve_promising(&self, c: CardIdx) -> bool {
        !self.marks.is_empty() && self.marks.iter().any(|&(o, m)| o.idx == c && m == crate::game::Mark::DelvePromised && self.live(o))
    }

    /// Mox Diamond as it resolves: discard a land card (it enters) or not
    /// (it goes to the graveyard).
    pub(crate) fn enter_by_discard(&mut self, id: u32) {
        let Some(pos) = self.item_index(id) else { return };
        let p = self.stack[pos].controller;
        match self.answer.take() {
            Some(Choice::Card(c)) => {
                self.discard(c);
                self.stack[pos].discarded_land = true;
            }
            Some(Choice::Pass) => {}
            Some(other) => unreachable!("discard answer {other:?}"),
            None => {
                let ctx = Ctx { controller: p, source: None };
                let land = Filter::Type(types::LAND);
                let mut opts: Vec<Opt> = self
                    .hand_options(p)
                    .into_iter()
                    .filter(|o| matches!(o.choice, Choice::Card(c) if self.card_matches(&land, c, &ctx)))
                    .collect();
                // (Asked even without a land card: the hand is hidden.)
                opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                self.ask(Task::EnterByDiscard { id }, p, DecisionKind::Discard, opts);
            }
        }
    }

    /// Mox Diamond put onto the battlefield by an effect (waiting in no
    /// zone, `put_onto_battlefield`): `p` may discard a land card; then it
    /// enters, else it goes to its owner's graveyard (CR 614.1a).
    pub(crate) fn enter_by_discard_any(&mut self, card: CardIdx, p: PlayerId, tapped: bool) {
        if self.objs[card.i()].zone != Zone::Nowhere {
            return;
        }
        match self.answer.take() {
            Some(Choice::Card(c)) => {
                self.discard(c);
                self.discard_entered = true;
                self.entering_tapped = tapped;
                self.put_onto_battlefield_joining(card, p, None);
            }
            Some(Choice::Pass) => {
                self.move_card(card, Zone::Graveyard, Pos::Top);
            }
            Some(other) => unreachable!("discard answer {other:?}"),
            None => {
                let ctx = Ctx { controller: p, source: None };
                let land = Filter::Type(types::LAND);
                let mut opts: Vec<Opt> = self
                    .hand_options(p)
                    .into_iter()
                    .filter(|o| matches!(o.choice, Choice::Card(c) if self.card_matches(&land, c, &ctx)))
                    .collect();
                opts.push(Opt { action: act::PASS, choice: Choice::Pass });
                self.ask(Task::EnterByDiscardAny { card, controller: p, tapped }, p, DecisionKind::Discard, opts);
            }
        }
    }

    /// A permanent of `p` giving the nonland cards in their graveyard
    /// escape (Underworld Breach).
    pub(crate) fn escape_granter(&self, p: PlayerId) -> Option<CardIdx> {
        self.permanents_of(p).find(|&c| self.abilities(c).grants_escape.is_some())
    }

    /// "You may play lands from your graveyard" (Crucible of Worlds).
    /// A Serra Paragon (or Lurrus) of `p` whose "once during each of your
    /// turns" is unused this turn and that allows mana value `mv` (a land
    /// with `land`; CR 601.2a, 305.1).
    pub(crate) fn paragon(&self, p: PlayerId, mv: u8, land: bool) -> Option<CardIdx> {
        self.paragons(p, mv, land).next()
    }

    /// Every such permanent (Serra Paragons and Lurruses alike).
    pub(crate) fn paragons(&self, p: PlayerId, mv: u8, land: bool) -> impl Iterator<Item = CardIdx> + '_ {
        let turn = self.turn.number as u16;
        let mine = self.turn.active == p;
        self.permanents_of(p).filter(move |&c| {
            let d = self.abilities(c);
            mine && d.gy_play_mv > 0 && mv <= d.gy_play_mv && (!land || d.gy_play_land) && {
                let r = self.obj_ref(c);
                !self.marks.iter().any(|&(o, m)| o == r && m == crate::game::Mark::UsedTurn(turn))
            }
        })
    }

    /// The most mana value an unused Serra Paragon of `p` allows this turn
    /// (0: none; a land needs only one).
    pub(crate) fn paragon_mv(&self, p: PlayerId) -> u8 {
        if self.turn.active != p {
            return 0;
        }
        let turn = self.turn.number as u16;
        self.permanents_of(p)
            .filter(|&c| self.abilities(c).gy_play_mv > 0)
            .filter(|&c| {
                let r = self.obj_ref(c);
                !self.marks.iter().any(|&(o, m)| o == r && m == crate::game::Mark::UsedTurn(turn))
            })
            .map(|c| self.abilities(c).gy_play_mv)
            .max()
            .unwrap_or(0)
    }

    /// Use Serra Paragon `c`'s permission this turn; the trigger the
    /// permanent will gain (none for Lurrus).
    pub(crate) fn use_paragon(&mut self, c: CardIdx) -> Option<(crate::ids::DefId, u8)> {
        let r = self.obj_ref(c);
        self.marks.push((r, crate::game::Mark::UsedTurn(self.turn.number as u16)));
        let def = self.objs[c.i()].def;
        let d = self.abilities(c);
        (d.gy_play_k != crate::db::NO_GRANT).then(|| (def, d.delayed_base + d.gy_play_k))
    }

    pub(crate) fn lands_from_graveyard(&self, p: PlayerId) -> bool {
        self.gy_play_now(p) || self.permanents_of(p).any(|c| self.abilities(c).lands_from_graveyard)
    }

    /// "Until end of turn, you may play lands and cast spells from your
    /// graveyard" holds for `p` (Yawgmoth's Will).
    #[inline]
    pub(crate) fn gy_play_now(&self, p: PlayerId) -> bool {
        self.players[p as usize].gy_play_turn == self.turn.number && self.turn.number > 0
    }

    /// Priority options for cards in exile with a permission (`exile`: the
    /// k-th such card's option at position k of the `EXILE` range, every
    /// one, paged past the 32 ids, ENGINE.md 100.2) and in the graveyard
    /// (`GRAVEYARD` slots): lands to play, spells to cast.
    fn other_zone_options(
        &self,
        p: PlayerId,
        classes: &[crate::pay::Class],
        sorcery_ok: bool,
        land_ok: bool,
        opts: &mut Vec<Opt>,
        exile: &mut Vec<(u32, Choice)>,
    ) {
        use crate::decision::{FACE_CAST, FACE_PLAY};
        let mut k = 0u32;
        // (Cards exiled face down that a permission lets `p` play follow the
        // face-up ones: Headliner Scarlett.)
        for &c in self.exile.iter().chain(self.face_down.iter()) {
            let cast_only = match self.exile_permission(p, c) {
                Some(crate::game::PermKind::Play { cast_only, .. }) => cast_only,
                // (Its owner may play it: a land too.)
                Some(crate::game::PermKind::Taxed(_) | crate::game::PermKind::TaxedLandsTapped(_)) => false,
                // (Airbent: cast.)
                Some(crate::game::PermKind::Airbent(_)) => true,
                // CR 715.3d: an adventurer card on an adventure (a creature
                // card: cast only).
                Some(crate::game::PermKind::Adventure) => true,
                // CR 722.3c: a copy of a prepare spell (cast only).
                Some(crate::game::PermKind::Prepared { .. }) => true,
                _ => continue,
            };
            let pos = k;
            k += 1;
            let front = if self.def_of(c).halves.is_some() {
                self.split_left_options(p, c, sorcery_ok, classes)
            } else if self.def_of(c).is(types::LAND) {
                if land_ok && !cast_only {
                    FACE_PLAY
                } else {
                    0
                }
            } else if self.cast_route(p, c).is_some_and(|from| self.castable_via(p, c, from, classes, sorcery_ok)) {
                FACE_CAST
            } else {
                0
            };
            let other = if self.def_of(c).other_face().is_some() { self.other_face_options(p, c, sorcery_ok, land_ok && !cast_only, classes) } else { 0 };
            if let Some(choice) = crate::faces::face_choice(c, front | other) {
                exile.push((pos, choice));
            }
        }
        let mut esc = None;
        let mut para = None;
        let lands_ok = land_ok
            && (self.lands_from_graveyard(p) || *para.get_or_insert_with(|| self.paragon_mv(p)) > 0 && self.paragon(p, 0, true).is_some());
        // (A token in a graveyard is not a card: nothing casts or plays it.)
        for c in self.graveyard_cards(p) {
            let front = if self.def_of(c).halves.is_some() {
                self.split_left_options(p, c, sorcery_ok, classes)
            } else if self.def_of(c).is(types::LAND) {
                if lands_ok {
                    FACE_PLAY
                } else {
                    0
                }
            } else if self.gy_routes_esc(p, c, None, &mut esc, &mut para).iter().any(|r| self.castable_via(p, c, self.route_from(c, p, *r), classes, sorcery_ok)) {
                FACE_CAST
            } else {
                0
            };
            let other = if self.def_of(c).other_face().is_some() { self.other_face_options(p, c, sorcery_ok, lands_ok, classes) } else { 0 };
            if let Some(choice) = crate::faces::face_choice(c, front | other) {
                opts.push(Opt { action: self.graveyard_action(p, c), choice });
            }
        }
    }

    /// Runs `f` on the game as it is once `p` has moved spell `card` to the
    /// stack to cast it (CR 601.2a), with the card's reference there: its
    /// targets are chosen then (601.2c), so a cast is offered only if they
    /// can be (ENGINE.md 6). On the stack the card is a spell (protection
    /// from spells with a quality, 702.16b: Emrakul's from coloured spells)
    /// and has left the zone it was in (the card types in a graveyard a
    /// goyf's power counts; the hand's size Carnage Interpreter's bonus
    /// reads). On a copy of the game with the card moved when that can
    /// change a target's legality (`cast_move_matters`), else in place (the
    /// same answer, without the copy).
    pub(crate) fn as_cast<R>(&self, card: CardIdx, p: PlayerId, f: impl FnOnce(&Game, ObjRef) -> R) -> R {
        if !self.cast_move_matters(card) {
            return f(self, self.obj_ref(card));
        }
        let mut g = self.clone();
        let r = g.move_card_to_stack(card, p);
        f(&g, r)
    }

    /// Can moving spell `card` from where it is to the stack (CR 601.2a)
    /// change which objects are legal targets ([`as_cast`](Self::as_cast))?
    /// Not for a card on the stack already (an announcement of the cast in
    /// progress). From a hand or exile only through what reads it: the card
    /// becomes a spell, so a coloured one where something has protection from
    /// spells that are one or more colors (702.16b, the only quality a spell
    /// has and its card hasn't: `protected_from`); a static ability in play
    /// whose condition reads that zone (`Cond::reads_zone`: the hand's size,
    /// the cards exiled with its source). From anywhere else, always: a
    /// graveyard's card types (a goyf's power, delirium), a library's size,
    /// and a source quality `source_quality` reads only in the zones above.
    pub(crate) fn cast_move_matters(&self, card: CardIdx) -> bool {
        let zone = self.objs[card.i()].zone;
        match zone {
            Zone::Stack => false,
            Zone::Hand | Zone::Exile => {
                (self.colors_of(card) != 0 && self.spell_protection_in_play())
                    || (self.n_static > 0
                        && self
                            .battlefield
                            .iter()
                            .chain(self.command.iter())
                            .any(|&c| self.abilities(c).statics.iter().any(|s| s.cond.as_ref().is_some_and(|k| k.reads_zone(zone)))))
            }
            _ => true,
        }
    }

    /// Might some permanent have protection from spells that are one or more
    /// colors (printed, from a static ability or from an effect: the sources
    /// `protection_of` reads)?
    fn spell_protection_in_play(&self) -> bool {
        let spells = |m: &crate::db::Mod| matches!(m, crate::db::Mod::Protection(x) if x.colored_spells);
        self.battlefield.iter().any(|&c| self.def_of(c).protection.colored_spells)
            || self.effects.iter().any(|e| spells(&e.m))
            || (self.n_static > 0
                && self
                    .battlefield
                    .iter()
                    .chain(self.command.iter())
                    .any(|&c| self.abilities(c).statics.iter().any(|s| s.mods.iter().any(spells))))
    }

    /// [`targets_available`](Self::targets_available) for `ab`, spell
    /// `card`'s effect or one of its modes, as `p` would cast it now
    /// ([`as_cast`](Self::as_cast); in place when it has no targets).
    pub(crate) fn spell_targets_available(&self, ab: &AbilityDef, p: PlayerId, card: CardIdx) -> bool {
        if !ab.has_targets() {
            return self.targets_available(ab, p, Some(self.obj_ref(card)));
        }
        self.as_cast(card, p, |g, r| g.targets_available(ab, p, Some(r)))
    }

    /// Every target requirement has at least `min` legal candidates; for a
    /// modal ability, enough modes can be chosen (a mode whose targets
    /// cannot be chosen cannot be, CR 700.2, 601.2c).
    pub(crate) fn targets_available(&self, ab: &AbilityDef, controller: PlayerId, source: Option<ObjRef>) -> bool {
        match &ab.modes {
            None => {
                let ctx = Ctx { controller, source };
                if let Some(r) = ab.targets.iter().position(|tr| tr.pair != 0) {
                    // (Goblin Welder: an artifact whose controller has an
                    // artifact card in their graveyard.)
                    let k = ab.targets[r].pair as usize - 1;
                    let firsts = self.target_candidates(&ab.targets[k], &ctx, &[]);
                    let seconds = self.target_candidates(&ab.targets[r], &ctx, &[]);
                    return firsts.iter().any(|&a| seconds.iter().any(|&b| self.paired(a, b)));
                }
                if ab.targets.iter().any(|tr| tr.distinct != 0) {
                    let reqs: Vec<&TargetReq> = ab.targets.iter().collect();
                    return self.distinct_choosable(&reqs, 0, &mut Vec::new(), &ctx);
                }
                ab.targets.iter().all(|tr| tr.min == 0 || self.has_candidates(tr, &ctx, tr.min as usize))
            }
            Some(m) => {
                let avail = m.list.iter().filter(|x| self.targets_available(x, controller, source)).count();
                m.min == 0 || if m.repeat { avail > 0 } else { avail >= m.min as usize }
            }
        }
    }

    /// 601.2b / 603.3c: choose the modes of stack item `id`, one decision
    /// per mode instance, in non-decreasing order (each choice of modes
    /// once); only modes whose targets can be chosen, and only while the
    /// rest can still reach the minimum.
    pub(crate) fn choose_modes(&mut self, id: u32) {
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let Some(ar) = self.item_ability(item) else { return };
        let Some(m) = &self.db.ability(ar).modes else { return };
        match self.answer.take() {
            Some(Choice::Number(k)) => {
                self.note(|_| format!("mode {k}"));
                self.stack[pos].modes.push(k);
                if m.once_each {
                    let src = self.item_source(&self.stack[pos]);
                    match self.marks.iter_mut().find(|(o, x)| *o == src && matches!(x, crate::game::Mark::ModesUsed(_))) {
                        Some((_, crate::game::Mark::ModesUsed(b))) => *b |= 1 << k,
                        _ => self.marks.push((src, crate::game::Mark::ModesUsed(1 << k))),
                    }
                }
                self.agenda.push(Task::ChooseModes { id });
                return;
            }
            Some(Choice::Pass) => {
                // 700.2b: a triggered ability with no mode chosen is
                // removed from the stack.
                if item.modes.is_empty() && matches!(ar.slot, crate::db::AbilitySlot::Trigger(_)) {
                    self.note(|_| "no mode: the trigger is removed".to_string());
                    self.stack.remove(pos);
                }
                return;
            }
            Some(other) => unreachable!("mode answer {other:?}"),
            None => {}
        }
        let chosen = item.modes.len();
        if chosen >= m.max as usize {
            return;
        }
        // Escalate (702.120a): each mode beyond the first is one more card to
        // discard, a part of the cost paid with its others (601.2h): with
        // `n` modes chosen, can the whole cost be paid (`escalate_ok`)?
        let escalate_ok = |g: &Game, n: usize| -> bool {
            let StackKind::Spell { card } = item.kind else { return true };
            if !m.escalate_discard {
                return true;
            }
            g.escalated_payable(card, item, n.saturating_sub(1)) || {
                // (Or with the 601.2g step's feeding abilities, `n` modes announced - which ones changes no cost:
                // the discards are one a mode beyond the first, CR 702.120a; ENGINE.md 254.3.)
                let mut tmp = item.clone();
                tmp.modes.resize(n.max(tmp.modes.len()), 0);
                n >= item.modes.len() && g.feed_completes_ahead(card, &tmp, true)
            }
        };
        let (p, source) = (item.controller, Some(self.item_source(item)));
        // (Not the ability itself, already on the stack: CR 115.5.)
        self.choosing_for = id;
        let mut avail: Vec<bool> = m.list.iter().map(|x| self.targets_available(x, p, source)).collect();
        self.choosing_for = 0;
        // Spree (CR 702.172a, 700.2h): a mode whose additional cost can't be
        // paid with the others chosen can't be chosen.
        if !m.costs.is_empty() {
            if let StackKind::Spell { card } = item.kind {
                for (k, a) in avail.iter_mut().enumerate() {
                    let cost = self.announced_cost(card, item, &m.costs[k]);
                    *a = *a
                        && (self.can_pay_spell(card, item, &cost) || {
                            // (Or with the 601.2g step's feeding abilities, the mode announced and some value of
                            // each announcement still to come; ENGINE.md 249.2, 254.4.)
                            let mut tmp = item.clone();
                            tmp.modes.push(k as u8);
                            self.feed_completes_ahead(card, &tmp, true)
                        });
                }
            }
        }
        // "Choose one that hasn't been chosen" (the source object's record).
        if m.once_each {
            let src = self.item_source(item);
            let used = self.marks.iter().find_map(|&(o, k)| match k {
                crate::game::Mark::ModesUsed(b) if o == src => Some(b),
                _ => None,
            });
            for (k, a) in avail.iter_mut().enumerate() {
                *a = *a && used.is_none_or(|b| b & (1 << k) == 0);
            }
        }
        let floor = item.modes.last().map_or(0, |&l| if m.repeat { l } else { l + 1 }) as usize;
        let need = (m.min as usize).saturating_sub(chosen + 1);
        let mut opts = Vec::new();
        for k in floor..m.list.len() {
            // After k, the later picks come from k on (k itself if modes
            // repeat): enough must be available.
            let later = if m.repeat { avail[k] as usize * need } else { avail[k + 1..].iter().filter(|&&a| a).count() };
            // (Escalate: some number of modes from this one on whose cost can
            // be paid; more discards can help, the cards they put into the
            // graveyard exiled for escape.)
            let reach = if m.repeat { usize::MAX } else { chosen + 1 + later };
            let esc = !m.escalate_discard || (chosen + 1..=reach.min(m.max as usize)).any(|n| n >= m.min as usize && escalate_ok(self, n));
            if avail[k] && later >= need && esc {
                opts.push(Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) });
            }
        }
        if chosen >= m.min as usize && escalate_ok(self, chosen) {
            opts.push(Opt { action: act::PASS, choice: Choice::Pass });
        }
        if opts.is_empty() && m.once_each && chosen == 0 {
            // Every mode was chosen before: no mode can be chosen, the
            // triggered ability is removed (CR 700.2b, 603.3c).
            self.note(|_| "no mode left: the trigger is removed".to_string());
            self.stack.remove(pos);
            return;
        }
        self.ask(Task::ChooseModes { id }, p, DecisionKind::ChooseMode, opts);
    }

    /// Can requirements `reqs[k..]` each get their `min` targets (at most
    /// one each where they must differ, the lowering checks), none being a
    /// target `chosen` for a requirement it must differ from (CR 115.3)?
    fn distinct_choosable(&self, reqs: &[&TargetReq], k: usize, chosen: &mut Vec<(u8, Target)>, ctx: &Ctx) -> bool {
        let Some(tr) = reqs.get(k) else { return true };
        if tr.min == 0 {
            return self.distinct_choosable(reqs, k + 1, chosen, ctx);
        }
        if tr.distinct == 0 && !reqs[k + 1..].iter().any(|r| r.distinct & (1 << k) != 0) {
            return self.has_candidates(tr, ctx, tr.min as usize) && self.distinct_choosable(reqs, k + 1, chosen, ctx);
        }
        let exclude: Vec<Target> = chosen.iter().filter(|(r, _)| tr.distinct & (1 << r) != 0).map(|&(_, t)| t).collect();
        for t in self.target_candidates(tr, ctx, &exclude) {
            chosen.push((k as u8, t));
            let ok = self.distinct_choosable(reqs, k + 1, chosen, ctx);
            chosen.pop();
            if ok {
                return true;
            }
        }
        false
    }

    /// With `t` chosen for requirement `req`, can the later requirements
    /// still be chosen (with the targets `chosen` so far)?
    fn later_distinct_ok(&self, reqs: &[&TargetReq], req: u8, t: Target, chosen: &[(u8, Target)], ctx: &Ctx) -> bool {
        let mut c: Vec<(u8, Target)> = chosen.to_vec();
        c.push((req, t));
        self.distinct_choosable(reqs, req as usize + 1, &mut c, ctx)
    }

    /// The mana of the additional costs a spell's announcements added
    /// (CR 601.2b, f): the times an additional cost is paid (replicate,
    /// squad, offspring) and spree's mode costs (702.172a).
    pub(crate) fn extra_costs(&self, item: &StackItem) -> crate::mana::ManaCost {
        let StackKind::Spell { card } = item.kind else { return Default::default() };
        let def = self.def_of(card);
        let mut c = crate::mana::ManaCost::default();
        for &d in &item.spliced {
            if let Some((_, m)) = &self.db.def(d).splice {
                c = c.plus(m);
            }
        }
        if let Some(tc) = &def.times_cost {
            // (The cost `times` times, kicker {X}'s X each time: counts,
            // ENGINE.md 100.4.8.)
            c = c.plus(&tc.mana.times(item.times as u64));
            if tc.x {
                c.generic = c.generic.saturating_add(item.x as u64 * item.times as u64);
            }
        }
        if let Some(m) = def.spell.as_ref().and_then(|ab| ab.modes.as_ref()) {
            for &k in &item.modes {
                if let Some(x) = m.costs.get(k as usize) {
                    c = c.plus(x);
                }
            }
        }
        c
    }

    /// The mana of spell `card`'s cost as announced so far (CR 601.2b) and
    /// `more`: its mana cost or alternative cost plus the additional costs,
    /// with increases and reductions (601.2f).
    pub(crate) fn announced_cost_pub(&self, card: CardIdx, item: &StackItem, more: &crate::mana::ManaCost) -> crate::mana::ManaCost {
        self.announced_cost(card, item, more)
    }

    /// The life the rest of spell `card`'s cost takes after its mana (CR
    /// 601.2h after 601.2g): "pay X life" and Bolas's Citadel's life equal
    /// to its mana value (118.9). A check that a mana cost announced while
    /// casting can be paid keeps it (ENGINE.md 38: Three Steps Ahead's spree
    /// costs from the Citadel at low life, Mana Confluence's life).
    pub(crate) fn life_later(&self, card: CardIdx, item: &StackItem) -> u32 {
        let x_life = if self.def_of(card).x_life { item.x } else { 0 };
        let citadel = if item.from == crate::game::CastFrom::LibraryTop { self.mana_value_of(card) as u32 } else { 0 };
        // (Exact: X life is at most a life total, and a spell cast from the
        // top of the library has X = 0, CR 107.3b, so one term is 0.)
        x_life.checked_add(citadel).expect("the life a cost takes later: at most a life total")
    }

    /// Cost `o` with `life` more life to pay after its mana (X life,
    /// Bolas's Citadel's: kept by its mana payment, CR 601.2h).
    fn with_life(o: &crate::db::Cost, life: u32) -> std::borrow::Cow<'_, crate::db::Cost> {
        if life == 0 {
            return std::borrow::Cow::Borrowed(o);
        }
        let mut c = o.clone();
        // (A printed life, at most 99, and at most a life total: a u32.)
        c.life = c.life.checked_add(life).expect("a cost's life: at most a life total and 99");
        std::borrow::Cow::Owned(c)
    }

    /// Does spell `card`'s castability (`spell_payable` of its total cost, `item` as cast) read the pool through the
    /// class model alone, once (`can_pay_with`'s candidates, `add_pool`)? When its total cost has no part besides its
    /// mana, or its other parts are not emerge's nor teamwork's (whose checks read the mana again) and their order is free
    /// with its mana (`cost_order_free`: else a search of the payment, reading the pool's types). The payment search's
    /// mana of no chosen type is then exactly a unit of its types (ENGINE.md 247.1, `Game::wild_any`).
    pub(crate) fn spell_rest_free(&self, card: CardIdx, item: &StackItem) -> bool {
        let Some(rest) = self.spell_rest(card, item) else { return true };
        if rest.crew > 0 || item.alt > 0 && self.item_alt(card, item).is_some_and(|(a, _)| a.emerge.is_some()) {
            return false;
        }
        let p = item.controller;
        let cost = Self::with_life(&rest, self.life_later(card, item));
        let reduced = self.delve_reduced_with(card, p, self.total_mana(card, item), self.escape_exiles(card, item.from), Some(&rest));
        self.cost_order_free(p, card, &cost, &reduced, None, self.spend_allow_from(card, item.from), 0, true, None)
    }

    /// Can the caster of `item` pay spell `card`'s total cost with `cost`
    /// its mana (an X, a mode's or the times' mana announced: CR 601.2b-f)?
    /// The whole cost as `cast_pay` pays it (`spell_payable`).
    pub(crate) fn can_pay_spell(&self, card: CardIdx, item: &StackItem, cost: &crate::mana::ManaCost) -> bool {
        self.spell_payable(card, item, cost, self.spell_rest(card, item).as_deref())
    }

    /// Can the caster of `item` pay spell `card`'s total cost, `mana` and
    /// `rest` (its parts besides the mana), as `cast_pay` pays it (CR
    /// 601.2f-h; ENGINE.md 100.4.11)? The payment's sources (improvise's
    /// artifacts, convoke's creatures, delve's: the graveyard's cards and
    /// the cards the rest puts there), its spending restrictions (cast the
    /// way it is, CR 106.6), the life the rest takes after the mana, and
    /// emerge's permanent (its mana value less, its sacrifice a part).
    pub(crate) fn spell_payable(&self, card: CardIdx, item: &StackItem, mana: &crate::mana::ManaCost, rest: Option<&crate::db::Cost>) -> bool {
        let p = item.controller;
        let def = self.def_of(card);
        // (A spell whose mana can't be spent: its convoke's and improvise's
        // taps only, ENGINE.md 220.1.)
        let classes = self.spell_pay_classes(p, None, if def.improvise { types::ARTIFACT } else { 0 }, def.casting.convoke, self.spend_allow_from(card, item.from));
        let classes = self.delve_classes(p, card, &classes).into_owned();
        let keep = self.escape_exiles(card, item.from);
        let life_later = self.life_later(card, item);
        let reduced = self.delve_reduced_with(card, p, *mana, keep, rest);
        let emerge_alt = if item.alt > 0 { self.item_alt(card, item).and_then(|(a, _)| a.emerge.as_ref()) } else { None };
        let emerge = emerge_alt.and(item.noted.first().copied()).filter(|r| self.live(*r)).map(|r| r.idx);
        if let (Some(filter), None) = (emerge_alt, emerge) {
            // (Emerge's permanent not chosen yet, CR 601.2f: some permanent
            // it may sacrifice pays the rest.)
            let s = crate::db::SacCost { filter: filter.clone(), n: 1, another: false };
            return self.sacrifice_candidates(p, card, &s).into_iter().any(|x| {
                let mut tmp = item.clone();
                tmp.noted = vec![self.obj_ref(x)];
                self.spell_payable(card, &tmp, mana, rest)
            });
        }
        match (emerge, rest) {
            (Some(x), Some(r)) => self.emerge_payable(p, card, &Self::with_life(r, life_later), x, !mana.is_zero(), &reduced, &classes, item.from),
            (_, Some(r)) => self.cost_payable(p, card, &Self::with_life(r, life_later), &reduced, &classes, None, item.from),
            (_, None) => self.can_pay_with(p, &reduced, &classes, &crate::pay::Keep { allow: self.spend_allow_from(card, item.from), life: life_later, ..Default::default() }),
        }
    }

    fn announced_cost(&self, card: CardIdx, item: &StackItem, more: &crate::mana::ManaCost) -> crate::mana::ManaCost {
        let p = item.controller;
        let extra = self.extra_costs(item).plus(more);
        match item.alt {
            0 => self.route_mana_plus(card, p, item.from, &extra),
            // (Its own, or the granted one noted on it: ENGINE.md 99.15.)
            _ => {
                let (a, _) = self.item_alt(card, item).expect("the alternative cost it is cast for");
                self.alt_mana_of(card, p, item.from, a, &extra)
            }
        }
    }

    /// The total mana cost of spell `card` as cast so far (CR 601.2f): its
    /// mana cost (with X) or the alternative cost it is cast for, plus the
    /// mana of every additional cost announced (the option chosen: kicker,
    /// buyback; spree modes; times paid) and the increases, less the
    /// reductions (which may reduce the additional costs too). Delve and
    /// improvise pay from it later (702.66b, 702.126b).
    pub(crate) fn total_mana(&self, card: CardIdx, item: &StackItem) -> crate::mana::ManaCost {
        // (Locked once a mana ability is activated during the cast, CR
        // 601.2f-g: `Game::cast_lock`, ENGINE.md 231.)
        if let Some(c) = self.locked_cost(item.id) {
            return c;
        }
        let def = self.def_of(card);
        let mut more = crate::mana::ManaCost::default();
        if item.alt == 0 {
            if let Some(c) = self.route_extra(card, item.from, item.cost_option) {
                more = more.plus(&c.mana);
            }
        }
        more.generic = more.generic.saturating_add(item.x as u64 * def.x_pips as u64);
        self.announced_cost(card, item, &more)
    }

    /// A spree spell's mode costs (CR 702.172a) for the modes whose targets
    /// `p` could choose now; `None` for other spells.
    fn spree_extras(&self, card: CardIdx, p: PlayerId) -> Option<Vec<crate::mana::ManaCost>> {
        let ab = self.def_of(card).spell.as_ref()?;
        let m = ab.modes.as_ref()?;
        if m.costs.is_empty() {
            return None;
        }
        // (Targets chosen with the spell on the stack: `as_cast`.)
        let pick = |g: &Game, r: ObjRef| -> Vec<crate::mana::ManaCost> {
            m.list.iter().zip(m.costs.iter()).filter(|(x, _)| g.targets_available(x, p, Some(r))).map(|(_, c)| *c).collect()
        };
        Some(if ab.has_targets() { self.as_cast(card, p, pick) } else { pick(self, self.obj_ref(card)) })
    }

    /// CR 601.2b: announce how many times an additional cost is paid
    /// (replicate, squad: any number; offspring: once or not), among the
    /// numbers that leave the cost payable (`ChooseMode`, `Game::ask_amount`:
    /// `NUMBER` + times while every value fits, else digits; ENGINE.md
    /// 100.2; any number its mana allows, 100.4.8).
    pub(crate) fn choose_times(&mut self, id: u32, step: crate::decision::NumberStep) {
        let Some(pos) = self.item_index(id) else { return };
        let StackKind::Spell { card } = self.stack[pos].kind else { return };
        let p = self.stack[pos].controller;
        let Some(tc) = self.def_of(card).times_cost.clone() else { return };
        let x_min = if tc.x { self.def_of(card).x_min as u64 } else { 0 };
        let pays = |n: u64| {
            // `n` times the cost (with kicker {X}'s least X each time; any
            // amount, ENGINE.md 100.4.8).
            let mut more = tc.mana.times(n);
            more.generic = more.generic.saturating_add(x_min.saturating_mul(n));
            let cost = self.announced_cost(card, &self.stack[pos], &more);
            self.can_pay_spell(card, &self.stack[pos], &cost) || {
                // (Or with the 601.2g step's feeding abilities, the times announced - kicker {X}'s least X with them
                // - and some value of each announcement still to come; ENGINE.md 249.2, 254.4.)
                let mut tmp = self.stack[pos].clone();
                tmp.times = u32::try_from(n).unwrap_or(u32::MAX);
                if tc.x {
                    tmp.x = x_min as u32;
                }
                self.feed_completes_ahead(card, &tmp, !tc.x)
            }
        };
        let most = crate::decision::most_allowed(0, tc.max as u64, pays);
        match self.answer.take() {
            Some(Choice::Number(k)) => match step.answer_amount(0, most, k) {
                crate::decision::NumberAnswer::Next(s) => self.agenda.push(Task::ChooseTimes { id, step: s }),
                crate::decision::NumberAnswer::Value(n) => {
                    let n = n as u32;
                    self.stack[pos].times = n;
                    self.note(|_| format!("additional cost paid {n} time(s)"));
                }
            },
            Some(other) => unreachable!("times answer {other:?}"),
            None => self.ask_amount(Task::ChooseTimes { id, step }, step, p, DecisionKind::ChooseMode, 0, most),
        }
    }

    /// At least `n` legal candidates for `tr` (the same order and rules as
    /// [`target_candidates`](Self::target_candidates), without building it).
    fn has_candidates(&self, tr: &TargetReq, ctx: &Ctx, n: usize) -> bool {
        let ok = |t: Target| self.filter_ok(&tr.filter, t, ctx) && self.targetable(t, ctx);
        let players = [ctx.controller, crate::ids::opp(ctx.controller)].into_iter().map(Target::Player);
        let perms = self.battlefield.iter().map(|&c| Target::Obj(self.obj_ref(c)));
        // Spells and abilities on the stack, top first (an ability only for a
        // filter that names abilities: a cheap test first).
        let abilities = wants_ability(&tr.filter);
        let spells = self.stack_in_reach().filter_map(move |s| match s.kind {
            StackKind::Spell { card } => Some(self.obj_ref(card)).filter(|&r| Some(r) != ctx.source).map(Target::Obj),
            // (Not the ability whose modes are being chosen, CR 115.5.)
            StackKind::Ability { .. } => (abilities && s.id != self.choosing_for).then_some(Target::Stack(s.id)),
        });
        let gy = wants_graveyard(&tr.filter);
        let graves = [ctx.controller, crate::ids::opp(ctx.controller)]
            .into_iter()
            .filter(move |_| gy)
            .flat_map(|q| self.players[self.zp(q as usize)].graveyard.iter().map(|&c| Target::Obj(self.obj_ref(c))))
            // (A card cast from a graveyard is on the stack when it targets.)
            .filter(|&t| Some(t) != ctx.source.map(Target::Obj));
        let ex = wants_exile(&tr.filter);
        let exiled = self.exile.iter().filter(move |_| ex).map(|&c| Target::Obj(self.obj_ref(c)));
        players.chain(perms).chain(spells).chain(graves).chain(exiled).filter(|&t| ok(t)).nth(n - 1).is_some()
    }

    // ---- casting (CR 601.2) ------------------------------------------------

    /// CR 601.2d: divide the amount among the chosen targets of the divided
    /// requirement, at least 1 each: one decision per target but the last
    /// (`DivideDamage`, `Game::ask_amount`: `NUMBER` + its amount while every
    /// amount fits, else digits; any amount that leaves 1 for each later
    /// target, ENGINE.md 100.2), the last gets the rest.
    pub(crate) fn divide(&mut self, id: u32, step: crate::decision::NumberStep) {
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let Some(ar) = self.item_ability(item) else { return };
        let Some((req, amount)) = self.db.ability(ar).divide else { return };
        let amount = amount.of(item.x);
        let n = item.targets.iter().filter(|(r, _)| *r == req).count();
        let given: u64 = item.division.iter().sum();
        let k = item.division.len();
        if n == 0 || k >= n {
            return;
        }
        let left = amount - given;
        if k + 1 == n {
            self.stack[pos].division.push(left);
            return;
        }
        // Leave at least 1 for each target after this one.
        let most = left - (n - k - 1) as u64;
        let p = item.controller;
        match self.answer.take() {
            Some(Choice::Number(a)) => match step.answer_amount(1, most, a) {
                crate::decision::NumberAnswer::Next(s) => self.agenda.push(Task::Divide { id, step: s }),
                crate::decision::NumberAnswer::Value(v) => {
                    self.stack[pos].division.push(v);
                    self.agenda.push(Task::Divide { id, step: crate::decision::NumberStep::FIRST });
                }
            },
            Some(other) => unreachable!("division answer {other:?}"),
            None => self.ask_amount(Task::Divide { id, step }, step, p, DecisionKind::DivideDamage, 1, most),
        }
    }

    /// Can `p` cast `card` for alternative cost `k` now, cast the way
    /// `from` says (its condition, its mana plus taxes, and the rest of it;
    /// with retrace, its land discard too)? Warp only from hand.
    pub(crate) fn alt_payable(&self, p: PlayerId, card: CardIdx, k: usize, classes: &[crate::pay::Class], from: crate::game::CastFrom) -> bool {
        // (Past its own: one another permanent gives it in its owner's hand,
        // cast from there; ENGINE.md 99.15.)
        if k >= self.def_of(card).alt_costs.len() && from != crate::game::CastFrom::Hand {
            return false;
        }
        // (Its convoke's creatures and improvise's artifacts too, and with
        // mana that can't be spent those only: `spell_classes`, ENGINE.md
        // 220.1, 229.3.)
        let own = self.spell_classes(p, card, classes);
        let classes = &own[..];
        let Some((a, _)) = self.alt_at(card, k) else { return false };
        if a.turn.is_some_and(|yours| (self.turn.active == p) != yours) {
            return false;
        }
        if a.warp && from != crate::game::CastFrom::Hand && !self.warp_from_graveyard_ok(card, from) {
            return false;
        }
        if a.bestow && !self.def_of(card).bestowed {
            // CR 702.103b, d: cast bestowed, it is an Aura spell, and only
            // those characteristics are evaluated: it needs a creature to
            // target, and cost increases for noncreature spells apply (on a
            // copy of the game with the face up: only cards with bestow).
            // Its timing is the card's (the face keeps its keywords).
            let Some(face) = self.def_of(card).bestow else { return false };
            let mut g = self.clone();
            g.objs[card.i()].def = face;
            if !g.db.def(face).spell.as_ref().is_some_and(|ab| g.spell_targets_available(ab, p, card)) {
                return false;
            }
            return g.alt_payable(p, card, k, classes, from);
        }
        if a.only_if.as_ref().is_some_and(|c| !self.cond_holds(c, p)) {
            return false;
        }
        let Some(rest) = self.alt_rest(card, from, k) else { return false };
        if a.emerge.is_some() {
            // A permanent to sacrifice that leaves the reduced mana and
            // `rest` (retrace's land discard) payable (`emerge_options`).
            return !self.emerge_options(p, card, k, classes, from).is_empty() || self.feed_castable(p, card, from, k as u8 + 1);
        }
        let mana = self.alt_mana_via(card, p, from, k, &Default::default());
        // (A card cast from hand is on the stack while its cost is paid.)
        // (Escalate's discards with it: `escalate_any`.)
        // (Or with mana abilities activated while it is cast that feed its
        // graveyard cost, CR 601.2g: `feed_castable`, ENGINE.md 231.4.)
        self.escalate_any(p, card, Some(rest), |r| self.cost_payable(p, card, r.expect("a cost"), &mana, classes, Some(card), from))
            || self.feed_castable(p, card, from, k as u8 + 1)
    }

    /// The non-mana part of alternative cost `k` of `card` cast the way
    /// `from` says: its own, with retrace's land discard as one cost
    /// (`CardDb::merged_cost`; `None`: the two can't be one cost).
    pub(crate) fn alt_rest(&self, card: CardIdx, from: crate::game::CastFrom, k: usize) -> Option<&'static crate::db::Cost> {
        let db: &'static crate::db::CardDb = self.db;
        if from == crate::game::CastFrom::Retrace {
            db.merged_cost(self.objs[card.i()].def, crate::db::RETRACE_ROUTE, crate::db::ALT_OPTION + k as u8)
        } else {
            self.alt_at(card, k).map(|(a, _)| &a.cost)
        }
    }

    /// The mana of alternative cost `k` (and `extra`, additional costs
    /// announced) with the cost increases and reductions (CR 601.2f, 118.9d:
    /// both apply to an alternative cost), cast the way `from` says: Elite
    /// Spellbinder's {2} more; Robber of the Rich's mana of any colour.
    pub(crate) fn alt_mana_via(
        &self,
        card: CardIdx,
        p: PlayerId,
        from: crate::game::CastFrom,
        k: usize,
        extra: &crate::mana::ManaCost,
    ) -> crate::mana::ManaCost {
        let (a, _) = self.alt_at(card, k).expect("an alternative cost of the card");
        self.alt_mana_of(card, p, from, a, extra)
    }

    /// [`alt_mana_via`](Self::alt_mana_via) for alternative cost `a` (its
    /// own or a granted one: CR 118.9d, the increases and reductions apply to
    /// either).
    pub(crate) fn alt_mana_of(
        &self,
        card: CardIdx,
        p: PlayerId,
        from: crate::game::CastFrom,
        a: &crate::db::AltCost,
        extra: &crate::mana::ManaCost,
    ) -> crate::mana::ManaCost {
        let mut base = a.mana.plus(extra);
        if let crate::game::CastFrom::Taxed(n) = from {
            base = base.plus(&crate::mana::ManaCost { generic: n as u64, ..Default::default() });
        }
        let c = self.cost_with(card, p, base);
        match from {
            crate::game::CastFrom::Permission { any_mana: true, .. } => any_colour(c),
            _ => c,
        }
    }

    /// The payment sources castability counts for spell `card` cast by `p`
    /// (CR 601.2g-h), as its payment has them (`pay_classes`): `classes`
    /// (its mana abilities', `mana_classes`) with its convoke's untapped
    /// creatures (702.51a) and its improvise's untapped artifacts (702.126a)
    /// - for every spell with either, whatever else pays (ENGINE.md 229.3:
    /// `normal_payable` and `alt_payable` left them out of a spell whose mana
    /// is spent); with "you can't spend mana to cast this spell" those alone
    /// (`no_mana_classes`, ENGINE.md 220.1). `classes` that hold them already
    /// (an `IMPROVISE` source: a caller's own `spell_classes`, delve's
    /// `delve_classes` of them) are kept.
    pub(crate) fn spell_classes<'a>(&self, p: PlayerId, card: CardIdx, classes: &'a [crate::pay::Class]) -> std::borrow::Cow<'a, [crate::pay::Class]> {
        let def = self.def_of(card);
        if def.casting.no_mana {
            return std::borrow::Cow::Owned(self.no_mana_classes(p, card));
        }
        let improvise = if def.improvise { types::ARTIFACT } else { 0 };
        if (improvise == 0 && !def.casting.convoke) || classes.iter().any(|cl| cl.members.first().is_some_and(|s| s.slot == crate::pay::IMPROVISE)) {
            return std::borrow::Cow::Borrowed(classes);
        }
        std::borrow::Cow::Owned(self.with_alternatives(p, None, classes.to_vec(), improvise, def.casting.convoke))
    }

    /// Can `p` cast `card` for its mana cost (with its additional cost, if
    /// any)?
    pub(crate) fn normal_payable(&self, p: PlayerId, card: CardIdx, classes: &[crate::pay::Class]) -> bool {
        let def = self.def_of(card);
        // (Its convoke's creatures and improvise's artifacts too, and with
        // mana that can't be spent those only: `spell_classes`, ENGINE.md
        // 220.1, 229.3.)
        let own = self.spell_classes(p, card, classes);
        let delved = self.delve_classes(p, card, &own);
        let classes = &delved[..];
        let cost = self.spell_cost(card, p);
        let cost = self.delve_reduced(card, p, cost, 0);
        if !def.additional.is_empty() {
            self.options_payable(p, card, crate::game::CastFrom::Hand, &Default::default(), 0, classes, Some(card))
        } else {
            self.can_pay_without(p, &cost, classes, &crate::pay::Keep { allow: self.spend_allow(card), ..Default::default() }, Some(card))
        }
    }

    /// 601.2b: choose to pay the mana cost (`NUMBER` 0) or alternative cost
    /// k (`NUMBER` k + 1), among those that can be paid.
    pub(crate) fn cast_alt(&mut self, id: u32) {
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let StackKind::Spell { card } = item.kind else { return };
        let p = item.controller;
        match self.answer.take() {
            Some(Choice::Number(crate::eoe_c::FREE_FIRST_SPELL)) => {
                // Without paying its mana cost (CR 118.9; ENGINE.md 99.4).
                // (Still cast from the hand, for spending restrictions.)
                if matches!(self.stack[pos].from, crate::game::CastFrom::Hand | crate::game::CastFrom::Miracle) {
                    let r = self.obj_ref(card);
                    self.marks.push((r, crate::game::Mark::FreeFromHand));
                }
                self.stack[pos].from = crate::eoe_c::FREE_CAST;
                self.note(|_| "without paying its mana cost".to_string());
            }
            Some(Choice::Card(g)) => {
                // The alternative cost permanent `g` gives it in hand (CR
                // 118.9, 601.2b; ENGINE.md 99.15): past its own.
                self.stack[pos].alt = self.def_of(card).alt_costs.len() as u8 + 1;
                self.note_granted_alt(card, g);
                self.note(|gm| format!("the alternative cost {} gives", gm.name(g)));
            }
            Some(Choice::Number(k)) => {
                self.stack[pos].alt = k;
                self.note(|_| format!("cost {k}"));
                if self.def_of(card).overload {
                    // CR 702.96a: overloaded, "target" becomes "each".
                    self.stack[pos].modes = vec![(k > 0) as u8];
                }
                if k > 0 && self.def_of(card).alt_costs[k as usize - 1].emerge.is_some() {
                    // CR 702.119a, 601.2f: the permanent to sacrifice is
                    // chosen as the total cost is determined, after the
                    // modes, X, targets and division (601.2b-d), before
                    // delve's cards and the payment (docs/shortcuts.md
                    // 31.7.3, ENGINE.md 100.4.11).
                    let at = self
                        .agenda
                        .iter()
                        .rposition(|t| matches!(t, Task::CastPay { id: i } | Task::Delve { id: i } | Task::ChooseForCost { id: i, .. } if *i == id))
                        .expect("the spell's payment on the agenda");
                    self.agenda.insert(at + 1, Task::Emerge { id, sac: false });
                }
                if k > 0 && self.def_of(card).alt_costs[k as usize - 1].bestow {
                    // CR 702.103b: cast bestowed, it becomes an Aura spell
                    // with enchant creature, which targets (601.2c).
                    if let Some(face) = self.def_of(card).bestow {
                        self.objs[card.i()].def = face;
                        self.agenda.push(Task::ChooseTargets { id, req: 0, page: crate::decision::Page::FIRST });
                    }
                }
            }
            Some(other) => unreachable!("cost answer {other:?}"),
            None => {
                let classes = self.mana_classes(p, None);
                let mut opts = Vec::new();
                let def = self.def_of(card);
                let from = item.from;
                let plain_targets = !def.overload
                    || def.spell.as_ref().and_then(|ab| ab.modes.as_ref()).is_some_and(|m| {
                        self.targets_available(&m.list[0], p, Some(self.obj_ref(card)))
                    });
                let plain = match from {
                    crate::game::CastFrom::Hand => self.normal_payable(p, card, &classes),
                    _ => self.route_payable(p, card, from, &classes),
                } || self.feed_castable(p, card, from, 0);
                if plain_targets && plain {
                    opts.push(Opt { action: act::NUMBER, choice: Choice::Number(0) });
                }
                for k in 0..self.def_of(card).alt_costs.len() {
                    if self.alt_payable(p, card, k, &classes, from) {
                        opts.push(Opt { action: act::NUMBER + 1 + k as u16, choice: Choice::Number(k as u8 + 1) });
                    }
                }
                // The ones other permanents give it in hand, each named by
                // its permanent (ENGINE.md 99.15: any number of granters,
                // each reachable; one grant a printing). Not overloaded: its
                // own target is needed, as for its mana cost.
                let own = self.def_of(card).alt_costs.len();
                for (j, &(g, _)) in self.granted_alts(card).iter().enumerate() {
                    if plain_targets && self.alt_payable(p, card, own + j, &classes, from) {
                        opts.push(Opt { action: self.perm_action(p, g), choice: Choice::Card(g) });
                    }
                }
                let free = crate::eoe_c::FREE_FIRST_SPELL;
                // (Either permission: one alternative cost, "without paying
                // its mana cost", CR 118.9; Omniscience's, ENGINE.md 123.)
                let origin = self.stack[pos].origin;
                if plain_targets
                    && (self.first_spell_free(p, from) || self.free_from_hand(p, from, origin))
                    && self.route_payable(p, card, crate::eoe_c::FREE_CAST, &classes)
                {
                    opts.push(Opt { action: act::NUMBER + free as u16, choice: Choice::Number(free) });
                }
                self.ask(Task::CastAlt { id }, p, DecisionKind::ChooseAltCost, opts);
            }
        }
    }

    /// 601.2a: the card moves to the stack; then targets (601.2c), cost
    /// (601.2f-h) and "becomes cast" (601.2i) run as tasks.
    pub(crate) fn begin_cast(&mut self, p: PlayerId, card: CardIdx) {
        self.begin_cast_face(p, card, None);
    }

    /// Cast `card` with face `face` up (an MDFC's back face, an Adventure:
    /// CR 712.11b, 715.3; `None` = its front): the face is chosen before
    /// the card goes on the stack, and only that face's characteristics
    /// exist there (712.8f, 715.3b).
    pub(crate) fn begin_cast_face(&mut self, p: PlayerId, card: CardIdx, face: Option<crate::ids::DefId>) {
        // A split card is cast as one of its halves (CR 709.3): the left one
        // unless the right one is chosen. (Before the permissions are
        // checked: whether a half can be cast from a graveyard is the half's
        // question, as the offer asked it; ENGINE.md 38.)
        let face = face.or(self.def_of(card).halves.map(|h| h.0));
        // From a graveyard, the player chooses among the permissions that
        // allow the cast (CR 601.2a-b; `Task::ChooseRoute`).
        let (from, granter) = match self.route_choice.take() {
            Some(r) => (self.route_from(card, p, r), r.granter),
            None if self.objs[card.i()].zone == Zone::Graveyard => {
                let routes = self.castable_gy_routes(p, card, face);
                match routes.first() {
                    Some(&r) if routes.len() == 1 => (self.route_from(card, p, r), r.granter),
                    Some(_) => {
                        self.agenda.push(Task::ChooseRoute { p, card, face });
                        return;
                    }
                    None => panic!("a castable card"),
                }
            }
            // (From a library: whether a permission allows the face cast is
            // the face's question, CR 601.3e; EoE W6.)
            None if self.objs[card.i()].zone == Zone::Library && face.is_some() && !self.top_play_ok(p, card) => {
                assert!(self.w6_top_cast_ok(p, card, face), "a castable face");
                (crate::game::CastFrom::LibraryTopMana, None)
            }
            None => (self.cast_route(p, card).expect("a castable card"), None),
        };
        self.miracle_cast = None;
        // Serra Paragon's (or Lurrus's) permission, found while the card is
        // in the graveyard (used as it is cast).
        let mv = face.map_or(self.def_of(card).mana_value(), |f| self.db.def(f).mana_value());
        let paragon = if from == crate::game::CastFrom::Paragon { granter.or_else(|| self.paragon(p, mv, false)) } else { None };
        // "If that spell would be put into your graveyard, exile it
        // instead": a permission from a graveyard that says so (unless
        // flashback, which exiles it anyway, is how it is cast).
        let r = self.obj_ref(card);
        let origin = self.objs[card.i()].zone;
        let exile_after = self.objs[card.i()].zone == Zone::Graveyard
            && !matches!(from, crate::game::CastFrom::Flashback | crate::game::CastFrom::FlashbackMana)
            && self.permissions.iter().any(|pm| pm.card == r && pm.kind == crate::game::PermKind::CastThenExile && self.permission_ok(pm, p));
        // Cast from a graveyard by its own warp ability: for its warp cost,
        // no other (no choice; ENGINE.md 99.4).
        let forced_warp = if self.warp_only(p, card, from) { self.def_of(card).alt_costs.iter().position(|a| a.warp) } else { None };
        self.move_card_to_stack(card, p);
        if exile_after {
            self.gy_exile.push(card);
        }
        if let Some(f) = face {
            self.objs[card.i()].def = f;
        }
        self.note(|g| format!("P{p} casts {} ({from:?})", g.name(card)));
        if let Some(src) = paragon.filter(|_| self.def_of(card).x_pips > 0) {
            // The permission's mana value limit holds for the spell with X
            // (CR 202.3e): the X announced keeps it (`choose_x`).
            let r = self.obj_ref(card);
            let cap = self.abilities(src).gy_play_mv;
            self.marks.push((r, crate::game::Mark::MvCap(cap)));
        }
        if let Some((def, slot)) = paragon.and_then(|src| self.use_paragon(src)) {
            // (The card is on the stack: the spell is marked.)
            let r = self.obj_ref(card);
            self.marks.push((r, crate::game::Mark::GrantOnEnter { def, slot }));
        }
        if matches!(from, crate::game::CastFrom::Flashback | crate::game::CastFrom::FlashbackMana) {
            self.objs[card.i()].flashback = true;
        }
        let id = self.new_stack_id();
        self.stack.push(StackItem {
            id,
            kind: StackKind::Spell { card },
            controller: p,
            targets: Vec::new(),
            cost_option: 0,
            modes: Vec::new(),
            ev: Default::default(),
            alt: forced_warp.map_or(0, |k| k as u8 + 1),
            from,
            delved: 0,
            delve_floor: 0,
            discarded_land: false,
            x: 0,
            division: Vec::new(),
            attack_as: None,
            noted: Vec::new(),
            flips: 0,
            origin,
            times: 0,
            spliced: Vec::new(),
        });
        self.agenda.push(Task::CastDone { id });
        self.agenda.push(Task::CastPay { id });
        if self.def_of(card).casting.choose_creature_or_warped {
            // The additional cost's choice, before the mana (CR 601.2h: the
            // costs in any order; ENGINE.md 99.14).
            self.agenda.push(Task::ChooseForCost { id, perm: false, page: crate::decision::Page::FIRST });
        }
        if self.def_of(card).delve {
            self.agenda.push(Task::Delve { id }); // CR 702.66a: while paying
        }
        // CR 601.2g: once the total cost is determined (601.2b-f, the tasks
        // pushed after this one), the caster may activate mana abilities
        // before it is paid (delve's cards, the cost's parts, the mana:
        // 601.2h); `cast_mana.rs`, ENGINE.md 231.
        self.agenda.push(Task::CastMana { id, card: None, again: false, after: 0, sac: None });

        if self.def_of(card).spell.as_ref().is_some_and(|ab| ab.divide.is_some()) {
            self.agenda.push(Task::Divide { id, step: crate::decision::NumberStep::FIRST }); // CR 601.2d
        }
        if self.def_of(card).cleanup_sac.is_some() {
            let sorcery_time = self.turn.active == p && self.turn.step.is_main() && self.stack.len() <= 1;
            if !sorcery_time {
                let r = self.obj_ref(card);
                self.marks.push((r, crate::game::Mark::NotSorceryTiming));
            }
        }
        let splice = self.splice_possible(p, card);
        if splice || self.def_of(card).spell.as_ref().is_some_and(|ab| ab.has_targets()) {
            self.agenda.push(Task::ChooseTargets { id, req: 0, page: crate::decision::Page::FIRST });
        }
        if splice {
            self.agenda.push(Task::Splice { id }); // CR 601.2b, 702.47a
        }
        if self.def_of(card).additional.len() > 1 {
            self.agenda.push(Task::CastOption { id });
        }
        if self.def_of(card).x_pips > 0 || self.def_of(card).x_life || self.def_of(card).times_cost.as_ref().is_some_and(|t| t.x) {
            self.agenda.push(Task::ChooseX { id, step: crate::decision::NumberStep::FIRST }); // CR 601.2b
        }
        if self.def_of(card).times_cost.is_some() {
            // CR 601.2b: replicate, squad, offspring (before X).
            self.agenda.push(Task::ChooseTimes { id, step: crate::decision::NumberStep::FIRST });
        }
        if self.def_of(card).overload {
            // Not overloaded unless the alternative cost is chosen.
            if let Some(pos) = self.item_index(id) {
                self.stack[pos].modes = vec![0];
            }
        }
        if self.def_of(card).spell.as_ref().is_some_and(|ab| ab.modes.is_some())
            && !self.def_of(card).kicker
            && !self.def_of(card).overload
        {
            self.agenda.push(Task::ChooseModes { id }); // CR 601.2b, 700.2a
        }
        // CR 118.9a: one alternative cost at most (flashback, escape and
        // "without paying its mana cost" are alternative costs; a
        // permission to cast a card for its costs allows one: `alt_allowed`).
        // (Or one another permanent gives it in hand: ENGINE.md 99.15.)
        if forced_warp.is_none()
            && (!self.def_of(card).alt_costs.is_empty() && Self::alt_allowed(from)
                || self.first_spell_free(p, from)
                || self.free_from_hand(p, from, origin)
                || from == crate::game::CastFrom::Hand && !self.granted_alts(card).is_empty())
        {
            self.agenda.push(Task::CastAlt { id }); // CR 601.2b
        }
    }

    /// 601.2b: choose which additional cost to pay (among those that can
    /// be paid along with the rest of the cost).
    pub(crate) fn cast_option(&mut self, id: u32) {
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let StackKind::Spell { card } = item.kind else { return };
        let p = item.controller;
        match self.answer.take() {
            Some(Choice::Number(k)) => {
                self.stack[pos].cost_option = k;
                if self.def_of(card).kicker {
                    // Kicked or not: the spell's effect follows (CR 702.33d).
                    self.stack[pos].modes = vec![k];
                    self.note(|_| format!("kicked: {}", k == 1));
                }
            }
            Some(other) => unreachable!("cost option answer {other:?}"),
            None => {
                let def = self.def_of(card);
                let src = Some(self.obj_ref(card));
                let kicker_ok = |k: usize| {
                    !def.kicker
                        || def.spell.as_ref().and_then(|ab| ab.modes.as_ref()).is_some_and(|m| self.targets_available(&m.list[k], p, src))
                };
                // CR 601.2f: the option's mana is added before reductions.
                // (The whole cost with it, as `cast_pay` pays it: the
                // payment's sources, improvise's and convoke's too, its
                // spending restrictions, emerge's permanent to choose;
                // ENGINE.md 100.4.11.)
                // (Or with mana abilities activated while it is cast that feed its graveyard cost, CR 601.2g: the
                // option castability counted, `feed_castable`; ENGINE.md 231.4, 247.3.)
                let mut base = item.clone();
                let opts: Vec<Opt> = (0..def.additional.len())
                    .filter(|&k| {
                        base.cost_option = k as u8;
                        kicker_ok(k)
                            && self.route_extra(card, item.from, k as u8).is_some()
                            && (self.can_pay_spell(card, &base, &self.total_mana(card, &base)) || self.feed_completes(card, &base))
                    })
                    .map(|k| Opt { action: act::NUMBER + k as u16, choice: Choice::Number(k as u8) })
                    .collect();
                self.ask(Task::CastOption { id }, p, DecisionKind::ChooseCost, opts);
            }
        }
    }

    pub(crate) fn new_stack_id(&mut self) -> u32 {
        let id = self.next_stack_id;
        self.next_stack_id = self.exact_inc(self.next_stack_id, "stack items");
        id
    }

    pub(crate) fn item_index(&self, id: u32) -> Option<usize> {
        self.stack.iter().position(|s| s.id == id)
    }

    /// The ability a stack item resolves (`None`: a permanent spell).
    pub(crate) fn item_ability(&self, item: &StackItem) -> Option<AbilityRef> {
        match item.kind {
            StackKind::Spell { card } => {
                let def = self.objs[card.i()].def;
                self.db.def(def).spell.as_ref().map(|_| AbilityRef { def, slot: AbilitySlot::Spell, mode: None })
            }
            StackKind::Ability { ability, .. } => Some(ability),
        }
    }

    /// The object a stack item's ability comes from (the spell itself, or
    /// the permanent of an ability).
    pub(crate) fn item_source(&self, item: &StackItem) -> ObjRef {
        match item.kind {
            StackKind::Spell { card } => self.obj_ref(card),
            StackKind::Ability { source, .. } => source,
        }
    }

    /// Choose targets for stack item `id`, requirement `req` onwards
    /// (CR 601.2c / 603.3d; one decision per target; `page`: its page,
    /// `Game::ask_objects`, ENGINE.md 100.2).
    pub(crate) fn choose_targets(&mut self, id: u32, req: u8, page: crate::decision::Page) {
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let Some(ar) = self.item_ability(item) else { return };
        let reqs = crate::resolve_tail3::item_reqs(self.db, item, ar);
        let Some(&tr) = reqs.get(req as usize) else { return };
        let ctx = Ctx { controller: item.controller, source: Some(self.item_source(item)) };
        let already: Vec<Target> =
            item.targets.iter().filter(|(r, _)| *r == req).map(|&(_, t)| t).collect();
        // "Another target" (CR 115.3): not one chosen for a requirement it
        // must differ from; never the ability itself (115.5).
        let mut exclude = already.clone();
        exclude.extend(item.targets.iter().filter(|(r, _)| tr.distinct & (1 << r) != 0).map(|&(_, t)| t));
        exclude.push(Target::Stack(id));
        match self.answer.take() {
            Some(Choice::Pass) => {
                self.agenda.push(Task::ChooseTargets { id, req: req + 1, page: crate::decision::Page::FIRST });
                return;
            }
            Some(Choice::Page(next)) => {
                self.agenda.push(Task::ChooseTargets { id, req, page: next });
                return;
            }
            Some(Choice::Target(t)) => {
                self.note(|g| format!("target {}", g.describe_target(t)));
                let fresh = !self.stack[pos].targets.iter().any(|&(_, x)| x == t);
                self.stack[pos].targets.push((req, t));
                if fresh {
                    self.became_target(id, t);
                }
                self.agenda.push(Task::ChooseTargets { id, req, page: crate::decision::Page::FIRST });
                return;
            }
            Some(other) => unreachable!("target answer {other:?}"),
            None => {}
        }
        // Divided damage: each target gets at least 1 (CR 601.2d), so no
        // more targets than the amount (an X spell's X is announced first).
        let max = match self.db.ability(ar).divide {
            Some((r, amount)) if r == req && ar.mode.is_none() => (tr.max as u64).min(amount.of(item.x)) as u32,
            // "X targets": exactly X (CR 601.2c).
            _ if tr.max == crate::db::X_TARGETS => item.x,
            // "Up to X targets".
            _ if tr.max == crate::db::X_UP_TO => item.x,
            // "Up to X targets, X the times it was kicked" (its Enters note).
            _ if tr.max == crate::db::KICKS_UP_TO => self.entered_counts(item.ev.amount, item.ev.obj).0,
            _ => tr.max as u32,
        };
        let min = if tr.max == crate::db::X_TARGETS { item.x } else { tr.min as u32 };
        if already.len() >= max as usize {
            self.agenda.push(Task::ChooseTargets { id, req: req + 1, page: crate::decision::Page::FIRST });
            return;
        }
        // (The item is on the stack: the stack items in reach are counted
        // from below it, ENGINE.md 58.1.)
        let mut cands = self.target_candidates(tr, &ctx, &exclude);
        if let Some(n) = tr.total_mv {
            // "With total mana value n or less" (CR 601.2c; ENGINE.md 99.14).
            self.retain_within_total_mv(n, &already, &mut cands);
        }
        if tr.pair != 0 {
            // A card of the player whose permanent was chosen.
            let k = tr.pair - 1;
            let first: Vec<Target> = item.targets.iter().filter(|(r, _)| *r == k).map(|&(_, t)| t).collect();
            cands.retain(|&b| first.iter().any(|&a| self.paired(a, b)));
        }
        if let Some(later) = reqs.iter().find(|r| r.pair == req + 1) {
            // Only a permanent a later linked target can pair with (a cast is
            // offered only if it can be completed).
            let seconds = self.target_candidates(later, &ctx, &[]);
            cands.retain(|&a| seconds.iter().any(|&b| self.paired(a, b)));
        }
        if reqs.iter().any(|r| r.distinct & (1 << req) != 0) {
            // Keep a later requirement that must differ from this one
            // choosable (a cast is offered only if it can be completed).
            let chosen = item.targets.clone();
            cands.retain(|&t| self.later_distinct_ok(&reqs, req, t, &chosen, &ctx));
        }
        // "This spell costs {n} less if it targets ...": only targets with
        // which its cost can still be paid (a cast is offered only if it can
        // be completed; ENGINE.md 99.4).
        if let StackKind::Spell { card } = self.stack[pos].kind {
            if self.def_of(card).discounts.iter().any(|d| matches!(d, crate::db::Discount::IfTargets(..))) {
                cands.retain(|&t| {
                    let mut item = self.stack[pos].clone();
                    item.targets.push((req, t));
                    let mut g = self.clone();
                    g.stack[pos] = item.clone();
                    g.can_pay_spell(card, &item, &g.total_mana(card, &item))
                });
            }
        }
        let mut opts: Vec<Opt> = Vec::new();
        if already.len() >= min as usize {
            opts.push(Opt { action: act::PASS, choice: Choice::Pass });
        }
        if opts.is_empty() && cands.is_empty() {
            // Only reachable if the offer's check and this choice disagree
            // (a cast is offered only if it can be completed: `as_cast`).
            panic!(
                "no legal target for a required target: {} requirement {req} ({:?}; {} chosen), turn {} {:?}, world of {:?}",
                self.describe_target(Target::Stack(id)),
                tr.filter,
                already.len(),
                self.turn.number,
                self.turn.step,
                self.observer
            );
        }
        let items: Vec<Choice> = cands.into_iter().map(Choice::Target).collect();
        self.ask_objects(Task::ChooseTargets { id, req, page }, page, ctx.controller, DecisionKind::Target, &items, opts);
    }

    /// 601.2f-h: determine the total cost and pay it.
    pub(crate) fn cast_pay(&mut self, id: u32) {
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let StackKind::Spell { card } = item.kind else { return };
        let def = self.def_of(card);
        let p = item.controller;
        // CR 601.2f: the total cost, then delve's exiled cards pay for some
        // of its generic mana (702.66b).
        let cost = self.total_mana(card, item).less_generic(item.delved as u64);
        // "As an additional cost, pay X life" (CR 601.2h; 119.4), and Bolas's
        // Citadel's life equal to its mana value rather than its mana cost
        // (118.9): paid after the mana abilities are activated (601.2g; a
        // painland's damage first), by the payment (`PayMana::life_after`).
        let life_later = self.life_later(card, item);
        // CR 601.2h: the parts of the cost besides its mana in any order,
        // when that can matter (ENGINE.md 100.4.9): the mana first (601.2g),
        // every option leaving the whole payment completable (down to the
        // agenda's `floor`), then the parts as the player orders them.
        // (Escalate's discards are parts of it: `spell_rest`.)
        let floor = self.agenda.len();
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let rest_cost = self.spell_rest(card, item);
        // (The mana, and what it may change, come first: ENGINE.md 100.4.10;
        // as castability decides it, `cost_payable_order`.)
        let delve = self.def_of(card).delve;
        // (Emerge's sacrifice is a part too: ENGINE.md 100.4.10.)
        let emerge_part = if item.alt > 0 {
            self.item_alt(card, item).and_then(|(a, _)| a.emerge.as_ref().and(item.noted.first().copied())).filter(|r| self.live(*r)).map(|r| r.idx)
        } else {
            None
        };
        let ordered = rest_cost
            .as_deref()
            .map(|c| crate::cost_order::Order::new(p, card, c, 0, 0, floor as u32).with_moves(emerge_part, None))
            .filter(|o| {
                let paying = !cost.is_zero() || !self.exile_sources(p, card, &o.cost, None, &self.total_mana(card, &self.stack[pos])).is_empty();
                !self.order_free_with(o, || {
                    if !(paying || delve) {
                        return Default::default();
                    }
                    let mut pm = PayMana::new(p, cost);
                    pm.improvise = self.def_of(card).improvise;
                    pm.convoke = self.def_of(card).casting.convoke;
                    pm.life_after = life_later;
                    self.mana_writes(&pm, delve)
                })
            })
            .map(Box::new);
        let item = &self.stack[pos];
        if item.alt > 0 {
            // (Its own alternative cost, or the granted one noted on it:
            // ENGINE.md 99.15.)
            let (a, _) = self.item_alt(card, item).expect("the alternative cost it is cast for");
            // Emerge: reduced by the chosen permanent's mana value; its mana
            // abilities that sacrifice it can't pay (it is sacrificed next).
            let emerge = a.emerge.as_ref().and(item.noted.first().copied()).filter(|r| self.live(*r));
            let cost = match emerge {
                Some(r) => cost.less_generic(self.mana_value_of(r.idx)),
                None => cost,
            };
            let mut pm = PayMana::new(p, cost);
            pm.improvise = def.improvise;
            pm.convoke = def.casting.convoke;
            let rest = rest_cost.as_deref().expect("an alternative cost's rest");
            pm.keep = Self::keep_for(card, rest, None);
            pm.keep.allow = self.spend_allow_from(card, item.from);
            pm.keep.spell = Some(card);
            if ordered.is_some() {
                pm.keep = crate::pay::Keep { allow: pm.keep.allow, spell: Some(card), ..Default::default() };
                pm.oracle = Some(floor as u32);
            }
            // (Hand cards promised to delve: the cost discards them, CR
            // 601.2h; no mana ability uses them.)
            pm.keep.committed.extend(self.delve_promised(p));
            if let Some(r) = emerge {
                pm.keep.exclude = self.sacrifices_itself_for_mana(r.idx).then_some(r.idx);
                // (Paid among the parts when their order can matter.)
                if ordered.is_none() {
                    self.agenda.push(Task::Emerge { id, sac: true });
                }
            }
            self.agenda.push(Task::PayCosts { id, picked: Vec::new(), early: None, order: ordered });
            if def.casting.no_mana {
                // Its mana can't be spent: its convoke pays the rest (CR
                // 113.6e, 601.2h; ENGINE.md 220.1).
                self.agenda.push(Task::ConvokePay { id, picked: Vec::new() });
            } else if !pm.cost.is_zero() {
                pm.keep.life = pm.keep.life.checked_add(life_later).expect("a cost's life: at most a life total and 99");
                pm.life_after = life_later;
                self.agenda.push(Task::PayMana(Box::new(pm)));
            } else {
                if life_later > 0 {
                    self.note(|_| format!("P{p} pays {life_later} life"));
                    self.lose_life(p, i32::try_from(life_later).expect("life within the life total"));
                }
                // (No mana to pay: delve's cards now, ENGINE.md 51.)
                self.exile_delved(p, Some(card));
            }
            return;
        }
        let mut pm = PayMana::new(p, cost);
        pm.improvise = def.improvise;
        pm.convoke = def.casting.convoke;
        // Delve's mana sources (`Mark::DelveLate`), activated first.
        if def.delve && self.marks.iter().any(|(_, m)| *m == crate::game::Mark::DelveLate) {
            let late: Vec<CardIdx> = self.delve_sources(p).into_iter().filter(|&c| self.delve_late(c)).collect();
            self.marks.retain(|(_, m)| *m != crate::game::Mark::DelveLate);
            let classes = self.mana_classes(p, None);
            for c in late {
                if let Some(cl) = classes.iter().find(|cl| cl.sac_self && cl.members.iter().any(|s| s.card == c)) {
                    let s = *cl.members.iter().find(|s| s.card == c).unwrap();
                    pm.forced.push((s, true));
                }
            }
        }
        if def.converge {
            // The payment records the colours spent (ENGINE.md 28).
            let r = self.obj_ref(card);
            self.marks.push((r, crate::game::Mark::ConvergePending(0)));
        }
        // Teamwork (a crew-like additional cost): its taps are paid before
        // the mana (CR 601.2h: any order), leaving the mana payable.
        let mut taps_first = false;
        let in_order = ordered.is_some();
        if let Some(extra) = rest_cost.as_deref() {
            if !in_order {
                pm.keep = Self::keep_for(card, extra, None);
            }
            pm.forced.extend(self.exile_sources(p, card, extra, None, &self.total_mana(card, &self.stack[pos])));
            if in_order {
                // (Below the mana: teamwork's taps too, by the rules after
                // the mana abilities, CR 601.2g-h.)
                self.agenda.push(Task::PayCosts { id, picked: Vec::new(), early: None, order: ordered });
            } else if extra.crew > 0 {
                taps_first = true;
            } else {
                self.agenda.push(Task::PayCosts { id, picked: Vec::new(), early: None, order: None });
            }
        }
        pm.keep.allow = self.spend_allow_from(card, item.from);
        pm.keep.spell = Some(card);
        // (Hand cards promised to delve: the cost discards them, CR 601.2h;
        // no mana ability uses them.)
        pm.keep.committed.extend(self.delve_promised(p));
        if in_order {
            pm.oracle = Some(floor as u32);
        }
        let _ = def;
        pm.keep.life = pm.keep.life.checked_add(life_later).expect("a cost's life: at most a life total and 99");
        pm.life_after = life_later;
        if self.def_of(card).casting.no_mana {
            // Its mana can't be spent: its convoke pays the rest, delve's cards
            // chosen (CR 113.6e, 601.2h; ENGINE.md 220.1). (No part of a
            // reachable rest takes a permanent: retrace's land card, escape's
            // graveyard cards, a granted warp's life; the lowering refuses
            // the card's own costs.)
            assert!(!taps_first && rest_cost.as_deref().is_none_or(|r| !crate::hogaak_a::rest_takes_permanents(r)), "a spell of no mana with a cost that takes permanents");
            self.agenda.push(Task::ConvokePay { id, picked: Vec::new() });
        } else {
            self.agenda.push(Task::PayMana(Box::new(pm)));
        }
        if taps_first {
            self.agenda.push(Task::PayCosts { id, picked: Vec::new(), early: None, order: None });
        }
    }

    /// 601.2i: the spell becomes cast; "whenever you cast" abilities
    /// trigger.
    pub(crate) fn cast_done(&mut self, id: u32) {
        // (Its total cost was locked for its mana abilities, CR 601.2f-g:
        // paid now, ENGINE.md 231.)
        if !self.cast_lock.is_empty() {
            self.cast_lock.retain(|x| x.0 != id);
        }
        let Some(pos) = self.item_index(id) else { return };
        let item = &self.stack[pos];
        let StackKind::Spell { card } = item.kind else { return };
        let p = item.controller;
        // Void: a spell was warped this turn (cast for its warp cost, CR
        // 702.185a; ENGINE.md 99.4).
        // (Its own warp or one another permanent gave it: ENGINE.md 99.15.)
        if self.item_alt(card, item).is_some_and(|(a, _)| a.warp) {
            self.void_turn = self.turn.number;
        }
        // (Counted exactly: past `u32::MAX` the game aborts.)
        let n = self.players[p as usize].spells_cast;
        self.players[p as usize].spells_cast = self.exact_inc(n, "spells cast this turn");
        let n = self.players[p as usize].spells_game;
        self.players[p as usize].spells_game = self.exact_inc(n, "spells cast this game");
        if !self.def_of(card).is(types::CREATURE) {
            let n = self.players[p as usize].noncreature_cast;
            self.players[p as usize].noncreature_cast = self.exact_inc(n, "noncreature spells cast this turn");
        }
        let r = self.obj_ref(card);
        // "The next spell you cast this turn can't be countered" (CR 101.2,
        // 601.2i: the spell becomes cast; every waiting effect is used up;
        // ENGINE.md 123).
        if self.players[p as usize].uncounterable_next > 0 {
            self.players[p as usize].uncounterable_next = 0;
            self.marks.push((r, crate::game::Mark::Uncounterable));
        }
        // CR 722.3c: casting the copy of its prepare spell unprepares the
        // permanent.
        if !self.prepared.is_empty() {
            self.prepared.retain(|x| x.1 != card);
        }
        // The event's amount: the spells cast before it this turn, by any
        // player (storm, CR 702.40a).
        let before = self.players.iter().map(|pl| pl.spells_cast as u64).sum::<u64>() - 1;
        self.event(crate::triggers::Event {
            kind: crate::db::EventKind::IsCast,
            a: crate::triggers::Subj::Obj(r),
            b: crate::triggers::Subj::Player(p),
            amount: before,
        });
    }

    // ---- targets (CR 115) --------------------------------------------------

    /// Legal candidates for a target requirement, in canonical order:
    /// players (controller first), permanents (battlefield order), spells
    /// (stack, top first). A spell or ability cannot target itself (115.5);
    /// `exclude` holds the targets already chosen for this requirement
    /// (the same object once per "target", 115.3).
    /// Is `b` (a card) owned by the controller of `a` (a permanent)?
    pub(crate) fn paired(&self, a: Target, b: Target) -> bool {
        match (a, b) {
            (Target::Obj(x), Target::Obj(y)) => self.objs[x.idx.i()].controller == self.objs[y.idx.i()].owner,
            _ => false,
        }
    }

    /// The stack items a spell or ability may target, top first: every
    /// item (CR 115.1, 601.2c: any legal target; ENGINE.md 100.2: a target
    /// past the 32 `STACK` ids is offered on a page of the decision,
    /// `Game::ask_objects`; before it, the 31 items below the targeting one,
    /// 58.1).
    pub(crate) fn stack_in_reach(&self) -> impl Iterator<Item = &StackItem> + '_ {
        self.stack.iter().rev()
    }

    pub(crate) fn target_candidates(&self, tr: &TargetReq, ctx: &Ctx, exclude: &[Target]) -> Vec<Target> {
        let mut out = Vec::new();
        let consider = |t: Target, out: &mut Vec<Target>| {
            if !exclude.contains(&t) && self.filter_ok(&tr.filter, t, ctx) && self.targetable(t, ctx) {
                out.push(t);
            }
        };
        for q in [ctx.controller, crate::ids::opp(ctx.controller)] {
            consider(Target::Player(q), &mut out);
        }
        for &c in &self.battlefield {
            consider(Target::Obj(self.obj_ref(c)), &mut out);
        }
        let abilities = wants_ability(&tr.filter);
        for s in self.stack_in_reach() {
            match s.kind {
                StackKind::Spell { card } => {
                    let r = self.obj_ref(card);
                    if Some(r) != ctx.source {
                        consider(Target::Obj(r), &mut out);
                    }
                }
                // (Not the ability itself, CR 115.5: `choose_targets`.)
                StackKind::Ability { .. } if abilities => consider(Target::Stack(s.id), &mut out),
                StackKind::Ability { .. } => {}
            }
        }
        if wants_graveyard(&tr.filter) {
            for q in self.zone_seats(ctx.controller) {
                for &c in &self.players[self.zp(q as usize)].graveyard {
                    let r = self.obj_ref(c);
                    if Some(r) != ctx.source {
                        consider(Target::Obj(r), &mut out);
                    }
                }
            }
        }
        // Cards in exile, in exile order (ENGINE.md 99.14).
        if wants_exile(&tr.filter) {
            for &c in &self.exile {
                consider(Target::Obj(self.obj_ref(c)), &mut out);
            }
        }
        out
    }

    /// Hexproof and shroud (CR 702.11, 702.18); protection (702.16b: not
    /// by spells with that quality, nor abilities from sources with it).
    pub(crate) fn targetable(&self, t: Target, ctx: &Ctx) -> bool {
        match t {
            // CR 702.16b, j: a player with protection from everything can't
            // be targeted.
            Target::Player(p) => !self.player_protected(p),
            Target::Stack(_) => true,
            Target::Obj(r) => {
                if self.objs[r.idx.i()].zone != Zone::Battlefield {
                    return true;
                }
                let k = self.keywords_of(r.idx);
                if k.has(Kw::Shroud) || (k.has(Kw::Hexproof) && self.objs[r.idx.i()].controller != ctx.controller) {
                    return false;
                }
                match self.source_quality(ctx) {
                    Some(q) => !self.protected_from(r.idx, &q),
                    None => true,
                }
            }
        }
    }

    /// The characteristics of the object a spell or ability comes from:
    /// the object itself while it exists, else its definition (last known
    /// information), found through the ability on the stack or waiting to
    /// be put there (never through the card, which may be hidden now).
    pub(crate) fn source_quality(&self, ctx: &Ctx) -> Option<crate::game::DamageSource> {
        let r = ctx.source?;
        // (A card being cast is its own source wherever it is cast from.)
        if self.live(r)
            && matches!(self.objs[r.idx.i()].zone, Zone::Battlefield | Zone::Stack | Zone::Hand | Zone::Graveyard | Zone::Exile)
        {
            return Some(crate::game::DamageSource { controller: ctx.controller, ..self.damage_source_of(r.idx) });
        }
        let def = self
            .stack
            .iter()
            .find_map(|s| match s.kind {
                StackKind::Ability { ability, source } if source == r => Some(ability.def),
                _ => None,
            })
            .or_else(|| self.waiting.iter().find(|w| w.source == r).map(|w| w.source_def))?;
        let d = self.db.def(def);
        Some(crate::game::DamageSource {
            controller: ctx.controller,
            deathtouch: false,
            lifelink: false,
            infect: false,
            spell: false,
            colors: d.colors,
            types: d.types,
            obj: None,
        })
    }

    /// Is `t` (still) a legal choice for `tr` (CR 608.2b)?
    pub(crate) fn target_legal(&self, tr: &TargetReq, t: Target, ctx: &Ctx) -> bool {
        match t {
            Target::Obj(r) if !self.live(r) => return false,
            // An ability that left the stack (resolved or countered) is
            // gone.
            Target::Stack(id) if self.item_index(id).is_none() => return false,
            _ => {}
        }
        self.filter_ok(&tr.filter, t, ctx) && self.targetable(t, ctx)
    }

    /// The stack item of an ability target (`Target::Stack`), if still on
    /// the stack.
    pub(crate) fn stack_item(&self, id: u32) -> Option<&StackItem> {
        self.stack.iter().find(|s| s.id == id)
    }

    /// Top-level filter. Players and permanents are one universe (a bare
    /// `Not(Creature)` matches players too, as in the IR); characteristic
    /// predicates mean permanents. Spells on the stack match only through
    /// `Spell(f)` (possibly inside `And` / `Or`).
    pub(crate) fn filter_ok(&self, f: &Filter, t: Target, ctx: &Ctx) -> bool {
        match t {
            Target::Player(p) => match f {
                Filter::Any | Filter::Player => true,
                Filter::Opponent => p != ctx.controller,
                Filter::DrewThisTurn(n) => self.players[p as usize].drawn == *n as u32,
                Filter::OathTarget => {
                    let ap = self.turn.active;
                    p != ap && self.creatures_of(p).count() > self.creatures_of(ap).count()
                }
                Filter::FirstDrawInDrawStep => {
                    self.turn.step == crate::game::Step::Draw
                        && self.turn.active == p
                        && self.players[p as usize].draw_step_draws == 1
                }
                Filter::And(a, b) => self.filter_ok(a, t, ctx) && self.filter_ok(b, t, ctx),
                Filter::Or(v) => v.iter().any(|x| self.filter_ok(x, t, ctx)),
                Filter::Not(x) => !self.filter_ok(x, t, ctx),
                _ => false,
            },
            Target::Obj(r) => {
                if !self.live(r) {
                    return false;
                }
                match self.objs[r.idx.i()].zone {
                    Zone::Battlefield => self.perm_ok(f, r.idx, ctx),
                    Zone::Stack => self.spell_ok(f, r.idx, ctx),
                    Zone::Graveyard => self.graveyard_ok(f, r.idx, ctx),
                    Zone::Exile => self.exile_ok(f, r.idx, ctx),
                    _ => false,
                }
            }
            Target::Stack(id) => match self.stack_item(id) {
                Some(s) => ability_ok(f, s),
                None => false,
            },
        }
    }

    fn perm_ok(&self, f: &Filter, c: CardIdx, ctx: &Ctx) -> bool {
        match f {
            Filter::Player
            | Filter::Spell(_)
            | Filter::Opponent
            | Filter::DrewThisTurn(_)
            | Filter::FirstDrawInDrawStep
            | Filter::OathTarget
            | Filter::InGraveyard(_)
            | Filter::InExile(_) => false,
            Filter::And(a, b) => self.perm_ok(a, c, ctx) && self.perm_ok(b, c, ctx),
            Filter::Or(v) => v.iter().any(|x| self.perm_ok(x, c, ctx)),
            Filter::Not(x) => !self.perm_ok(x, c, ctx),
            _ => self.card_matches(f, c, ctx),
        }
    }

    /// A card in a graveyard matches only through `InGraveyard(f)` (a token
    /// there is not a card, CR 108.2).
    fn graveyard_ok(&self, f: &Filter, c: CardIdx, ctx: &Ctx) -> bool {
        match f {
            Filter::InGraveyard(inner) => !self.is_token(c) && self.card_matches(inner, c, ctx),
            Filter::And(a, b) => self.graveyard_ok(a, c, ctx) && self.graveyard_ok(b, c, ctx),
            Filter::Or(v) => v.iter().any(|x| self.graveyard_ok(x, c, ctx)),
            _ => false,
        }
    }

    /// A card in exile matches only through `InExile(f)` (face up, a card:
    /// not a copy of one; ENGINE.md 99.14).
    fn exile_ok(&self, f: &Filter, c: CardIdx, ctx: &Ctx) -> bool {
        match f {
            Filter::InExile(inner) => !self.is_copy_obj(c) && self.card_matches(inner, c, ctx),
            Filter::And(a, b) => self.exile_ok(a, c, ctx) && self.exile_ok(b, c, ctx),
            Filter::Or(v) => v.iter().any(|x| self.exile_ok(x, c, ctx)),
            _ => false,
        }
    }

    fn spell_ok(&self, f: &Filter, c: CardIdx, ctx: &Ctx) -> bool {
        match f {
            Filter::Spell(inner) => self.card_matches(inner, c, ctx),
            Filter::And(a, b) => self.spell_ok(a, c, ctx) && self.spell_ok(b, c, ctx),
            Filter::Or(v) => v.iter().any(|x| self.spell_ok(x, c, ctx)),
            _ => false,
        }
    }

    /// A filter applied to an object's characteristics (and its controller
    /// and identity relative to `ctx`), whatever its zone.
    pub(crate) fn card_matches(&self, f: &Filter, c: CardIdx, ctx: &Ctx) -> bool {
        let def = self.def_of(c);
        match f {
            Filter::Any => true,
            Filter::Player | Filter::Spell(_) | Filter::Opponent => false,
            Filter::Type(bits) => self.types_of(c) & bits != 0,
            Filter::Color(m) => self.colors_of(c) & m != 0,
            Filter::TotalPtAtMost(n) => self.is_creature(c) && self.power(c) + self.toughness(c) <= *n as crate::num::Wide,
            Filter::Subtype(s) => self.has_subtype(c, *s),
            Filter::Supertype(bits) => self.supertypes_of(c) & bits != 0,
            Filter::ManaValueAtMost(n) => self.mana_value_of(c) <= *n as u64,
            Filter::MvAtMostConverge => self.mana_value_of(c) <= self.converge_of(ctx.source) as u64,
            Filter::PowerAtLeast(n) => self.is_creature(c) && self.power(c) >= *n as crate::num::Wide,
            Filter::PowerAtMost(n) => self.is_creature(c) && self.power(c) <= *n as crate::num::Wide,
            Filter::ToughnessAtMost(n) => self.is_creature(c) && self.toughness(c) <= *n as crate::num::Wide,
            Filter::Controller(you) => (self.objs[c.i()].controller == ctx.controller) == *you,
            Filter::Source => ctx.source.is_some_and(|s| s.idx == c && self.live(s)),
            Filter::MvAtMostManaSpent => ctx.source.is_some_and(|s| self.mana_value_of(c) <= self.mana_spent_of(s) as u64),
            Filter::HostOfSource => {
                ctx.source.is_some_and(|s| self.live(s) && self.objs[s.idx.i()].attached.is_some_and(|h| h.idx == c && self.live(h)))
            }
            Filter::Token => self.is_token(c),
            Filter::Attacking => self.objs[c.i()].attacking,
            Filter::Tapped => self.objs[c.i()].tapped,
            Filter::Blocking => self.objs[c.i()].blocking.is_some(),
            Filter::AttachedTo(inner) => self.objs[c.i()].attached.is_some_and(|h| {
                self.live(h) && self.objs[h.idx.i()].zone == Zone::Battlefield && self.card_matches(inner, h.idx, ctx)
            }),
            Filter::DrewThisTurn(_) | Filter::InGraveyard(_) => false,
            Filter::Evoked => self.objs[c.i()].evoked,
            Filter::Named(n) => self.db.def(self.objs[c.i()].def).name == *n,
            Filter::PtIs(p, t) => self.is_creature(c) && self.power(c) == *p as crate::num::Wide && self.toughness(c) == *t as crate::num::Wide,
            Filter::Saddled => {
                let r = self.obj_ref(c);
                let t = self.turn.number as u16;
                self.marks.iter().any(|&(o, m)| o == r && m == crate::game::Mark::Saddled(t))
            }
            Filter::MvAtMostSourceX => {
                let x = ctx.source.and_then(|s| {
                    self.marks.iter().find_map(|&(o, m)| match m {
                        crate::game::Mark::KickerX(x) if o == s => Some(x),
                        _ => None,
                    })
                });
                x.is_some_and(|x| self.mana_value_of(c) <= x as u64)
            }
            Filter::MvAtMostX => {
                let x = ctx.source.and_then(|s| self.stack.iter().find(|i| i.kind == StackKind::Spell { card: s.idx })).map_or(0, |i| i.x);
                self.mana_value_of(c) <= x as u64
            }
            Filter::Harnessed => {
                let r = self.obj_ref(c);
                self.marks.iter().any(|&(o, m)| o == r && m == crate::game::Mark::Harnessed)
            }
            // (Shared zones, ENGINE.md 281: the shared library and graveyard
            // are every player's - "your graveyard" and "an opponent's".)
            Filter::Owner(you) => {
                (self.spec.shared_zones && matches!(self.objs[c.i()].zone, Zone::Library | Zone::Graveyard))
                    || (self.objs[c.i()].owner == ctx.controller) == *you
            }
            Filter::FirstDrawInDrawStep | Filter::OathTarget => false,
            Filter::NoCounters(k) => self.counters_on(c, *k) == 0,
            Filter::HasCounter(k) => self.counters_on(c, *k) > 0,
            // CR 509.1h: an attacking creature becomes blocked or unblocked
            // once blockers are declared.
            Filter::Unblocked => {
                let o = &self.objs[c.i()];
                o.attacking
                    && !o.blocked
                    && matches!(
                        self.turn.step,
                        crate::game::Step::DeclareBlockers
                            | crate::game::Step::FirstStrikeDamage
                            | crate::game::Step::CombatDamage
                            | crate::game::Step::EndCombat
                    )
            }
            Filter::ManaValueAtLeast(n) => self.mana_value_of(c) >= *n as u64,
            Filter::ManaCostIn(v) => {
                // (Back faces have no mana cost, CR 712.8e; nor has an
                // eternalized copy.)
                !def.is(types::LAND)
                    && def.x_pips == 0
                    && def.front_mv.is_none()
                    && !self.exc(c).is_some_and(|e| e.no_cost)
                    && v.contains(&def.cost)
            }
            Filter::HasKeyword(k) => self.has_kw(c, *k),
            Filter::Colorless => self.colors_of(c) == 0,
            // A spell: one or more of its targets (as chosen, still the
            // same objects) matches.
            Filter::TargetsMatching(inner) => self
                .stack
                .iter()
                .find(|s| s.kind == StackKind::Spell { card: c })
                .is_some_and(|s| {
                    s.targets.iter().any(|&(_, t)| match t {
                        Target::Obj(r) => {
                            self.live(r)
                                && self.objs[r.idx.i()].zone == Zone::Battlefield
                                && self.card_matches(inner, r.idx, ctx)
                        }
                        Target::Player(_) | Target::Stack(_) => false,
                    })
                }),
            // CR 115.9a (ENGINE.md 124.2).
            Filter::SingleTarget => self.spell_with_single_target(c),
            // (Abilities on the stack match only at top level, `filter_ok`.)
            Filter::Ability(_) => false,
            Filter::And(a, b) => self.card_matches(a, c, ctx) && self.card_matches(b, c, ctx),
            Filter::Or(v) => v.iter().any(|x| self.card_matches(x, c, ctx)),
            Filter::Not(x) => !self.card_matches(x, c, ctx),
            // Its printed abilities, or none if it lost them (granted ones
            // aren't seen: the one use is a companion's deck condition,
            // ENGINE.md 35).
            Filter::HasActivatedAbility => self.abilities(c).has_activated_ability(),
            Filter::DealtDamageThisTurn => self.dealt_damage_this_turn(c),
            Filter::CastForWarp => {
                !self.marks.is_empty() && self.marks.contains(&(self.obj_ref(c), crate::game::Mark::WarpCast))
            }
            // (Exile matches only through `filter_ok`'s `exile_ok`.)
            Filter::InExile(_) => false,
            // (Or warp another permanent gives it: ENGINE.md 99.15.)
            Filter::HasWarp => self.abilities(c).alt_costs.iter().any(|a| a.warp) || self.has_granted_warp(c),
            Filter::MvAtMostLandsYouControl => {
                self.mana_value_of(c) <= self.count_controlled(ctx.controller, &Filter::Type(crate::db::types::LAND)) as u64
            }
            Filter::ControllerControlsNone(f) => self.count_controlled(ctx.controller, f) == 0,
            Filter::MvIsSourceCounters(k) => ctx.source.is_some_and(|s| self.mana_value_of(c) as crate::num::Wide == self.source_counters(s, *k)),
        }
    }
}

/// Retrace's additional cost (CR 702.81a): discard a land card.
pub(crate) fn retrace_cost() -> &'static crate::db::Cost {
    static COST: std::sync::OnceLock<crate::db::Cost> = std::sync::OnceLock::new();
    COST.get_or_init(|| crate::db::Cost { discard: 1, discard_filter: Some(Filter::Type(types::LAND)), ..Default::default() })
}

/// Can a filter match a card in a graveyard (`InGraveyard`)?
fn wants_graveyard(f: &Filter) -> bool {
    match f {
        Filter::InGraveyard(_) => true,
        Filter::And(a, b) => wants_graveyard(a) || wants_graveyard(b),
        Filter::Or(v) => v.iter().any(wants_graveyard),
        _ => false,
    }
}

/// Can a filter match a card in exile (`InExile`)?
pub(crate) fn wants_exile(f: &Filter) -> bool {
    match f {
        Filter::InExile(_) => true,
        Filter::And(a, b) => wants_exile(a) || wants_exile(b),
        Filter::Or(v) => v.iter().any(wants_exile),
        _ => false,
    }
}

/// Can a filter match an ability on the stack (`Ability`)?
fn wants_ability(f: &Filter) -> bool {
    match f {
        Filter::Ability(_) => true,
        Filter::And(a, b) => wants_ability(a) || wants_ability(b),
        Filter::Or(v) => v.iter().any(wants_ability),
        _ => false,
    }
}

/// Does an ability on the stack match the filter ("target activated or
/// triggered ability")? An activated ability is one of a permanent or of a
/// card in hand (CR 602); a triggered ability any other (603; delayed,
/// reflexive and sourceless ones included).
fn ability_ok(f: &Filter, s: &StackItem) -> bool {
    let StackKind::Ability { ability, .. } = s.kind else { return false };
    let kind = match ability.slot {
        AbilitySlot::Activated(_) | AbilitySlot::Hand(_) | AbilitySlot::Graveyard(_) => crate::db::ABILITY_ACTIVATED,
        AbilitySlot::Trigger(_) | AbilitySlot::Spell => crate::db::ABILITY_TRIGGERED,
    };
    match f {
        Filter::Ability(k) => k & kind != 0,
        Filter::And(a, b) => ability_ok(a, s) && ability_ok(b, s),
        Filter::Or(v) => v.iter().any(|x| ability_ok(x, s)),
        _ => false,
    }
}

/// "Spend mana as though it were mana of any color" (CR 609.4b): every
/// coloured, hybrid and Phyrexian symbol of `c` is paid by any mana ({C}
/// stays {C}).
pub(crate) fn any_colour(mut c: crate::mana::ManaCost) -> crate::mana::ManaCost {
    // (Counts: a u8 sum wrapped past 255, ENGINE.md 100.4.8.)
    let colored = c.pips[..5].iter().chain(&c.hybrid).chain(&c.phyrexian).fold(0u64, |a, &n| a.saturating_add(n));
    c.generic = c.generic.saturating_add(colored);
    c.pips[..5].fill(0);
    c.hybrid = Default::default();
    c.phyrexian = Default::default();
    c
}
