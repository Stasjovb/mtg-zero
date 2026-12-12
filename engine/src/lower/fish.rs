//! Forgetful Fish (ENGINE.md 281): the effect classes of its cards that no
//! other lowering module covers.

use super::Lowerer;
use crate::db::{types, DelayedWhen, Filter, Kw, KwSet, Mod};
use crate::fish_ops::FishOp;
use crate::layers::Until;
use crate::program::{Amount, Builder, CopyOf, EoeD, Ext, On, Op, PileDest, Who};
use card_ir::{cats, nodes};

/// Lower an effect class of the Fish cards; `false` if the class is not one
/// of these.
pub(crate) fn lower_effect_fish(l: &mut Lowerer, b: &mut Builder, e: &cats::Effect) -> bool {
    use cats::Effect as E;
    match e {
        // "Return a <permanent> you control to its owner's hand" (Izzet
        // Boilerworks: a land; not targeted).
        E::ReturnPermanentYouControlToHand(nodes::ReturnPermanentYouControlToHand { permanent_filter, label: _ }) => {
            let filter = match permanent_filter.as_deref() {
                None => Filter::Type(types::PERMANENT),
                Some(p) => match super::filter::lower_pred(l, p) {
                    Some(f) => f,
                    None => return true,
                },
            };
            b.op(Op::Ext(Ext::Fish(FishOp::ReturnControlledToHand { filter })));
        }
        // "You exile the top n cards of your library" (Diminishing Returns).
        E::ExileTopCardsOfYourLibrary(nodes::ExileTopCardsOfYourLibrary { count }) => {
            let n = l.int("ExileTopCardsOfYourLibrary.count", *count, 1, 60) as u8;
            b.op(Op::Ext(Ext::Fish(FishOp::ExileTop { n })));
        }
        // "Look at the top n cards of target player's library, then put them
        // back in any order. You may have that player shuffle." (Portent; its
        // delayed draw is the sequence's next effect.)
        E::ReorderTargetPlayersTopCards(nodes::ReorderTargetPlayersTopCards { count, may_shuffle }) => {
            let n = l.int("ReorderTargetPlayersTopCards.count", *count, 1, 20) as u8;
            let t = b.target(Filter::Player, 1, 1);
            b.op(Op::Ext(Ext::Fish(FishOp::LookTopOf { who: Who::TargetPlayer(t), n })));
            b.op(Op::PileTo { who: Who::You, dest: PileDest::Top, filter: Filter::Any, min: 0, max: 0, rest: true, reveal: false });
            if *may_shuffle {
                let at = b.op(Op::May { who: Who::You, skip: 0 });
                b.op(Op::Shuffle { who: Who::TargetPlayer(t) });
                b.patch(at);
            }
        }
        // "Choose a card name, then target player mills n cards. If a card
        // with the chosen name was milled this way, you draw h cards.
        // Otherwise, you draw m cards." (Predict.)
        E::NameThenMillDrawOnHit(nodes::NameThenMillDrawOnHit { mill, hit, miss }) => {
            let mill = l.int("NameThenMillDrawOnHit.mill", *mill, 1, 60) as u8;
            let hit = l.int("NameThenMillDrawOnHit.hit", *hit, 0, 20) as u8;
            let miss = l.int("NameThenMillDrawOnHit.miss", *miss, 0, 20) as u8;
            let t = b.target(Filter::Player, 1, 1);
            b.op(Op::Ext(Ext::Fish(FishOp::NameMillDraw { who: Who::TargetPlayer(t), mill, hit, miss })));
        }
        // "Until end of turn, target creature you control becomes a <colour>
        // <subtypes> with base power and toughness p/t, loses all abilities,
        // and gains <keywords>." (Dance of the Skywise.) CR 205.1b: its
        // creature types become exactly these; its card types stay. One
        // modifier after the other, each with the next timestamp
        // (`Game::add_effect`): the keywords come after the ability loss and
        // stay (CR 613.7).
        E::TargetYouControlBecomesUEOT(nodes::TargetYouControlBecomesUEOT { colors, creature_subtypes, base_pt, lose_all_abilities, keywords }) => {
            const W: &str = "TargetYouControlBecomesUEOT";
            let t = b.target(Filter::And(Box::new(Filter::Type(types::CREATURE)), Box::new(Filter::Controller(true))), 1, 1);
            let subtypes = creature_subtypes.iter().filter_map(|s| l.set_subtype("TargetYouControlBecomesUEOT.creature_subtypes", s)).collect();
            let mut mods = vec![Mod::Types { add: 0, subtypes, replace: true }];
            if !colors.is_empty() {
                let mut m = 0;
                for c in colors {
                    match crate::mana::letter_index(c) {
                        Some(i) if i < 5 => m |= 1 << i,
                        _ => l.unsupported(format!("{W}.colors({c})")),
                    }
                }
                mods.push(Mod::Colors(m));
            }
            if *lose_all_abilities {
                mods.push(Mod::LoseAllAbilities);
            }
            let mut kws = KwSet::default();
            for k in keywords {
                match super::effect_ext::kw_by_name(k) {
                    Some(k) => kws.insert(k),
                    None => l.unsupported(format!("{W}.keywords({k})")),
                }
            }
            if !kws.is_empty() {
                mods.push(Mod::Keywords(kws));
            }
            match base_pt[..] {
                [p, q] => mods.push(Mod::set_pt(l.int("TargetYouControlBecomesUEOT.base_pt", p, 0, 99), l.int("TargetYouControlBecomesUEOT.base_pt", q, 0, 99))),
                _ => l.unsupported(format!("{W}.base_pt(shape)")),
            }
            b.op(Op::Ext(Ext::Apply { on: On::Target(t), mods, until: Until::EndOfTurn }));
        }
        // "Put target permanent an opponent controls on top of its owner's
        // library. That opponent may put <an artifact, creature, enchantment,
        // or land> card from their hand onto the battlefield." (Metamorphose.)
        // Two players: "that opponent" is the caster's opponent, who
        // controlled the target.
        E::TuckOpponentsPermanentTheyMayPutOne(nodes::TuckOpponentsPermanentTheyMayPutOne { card_types }) => {
            let mut bits = 0;
            for n in card_types {
                match types::from_name(n) {
                    Some(x) if x & types::PERMANENT == x => bits |= x,
                    _ => l.unsupported(format!("TuckOpponentsPermanentTheyMayPutOne.card_types({n})")),
                }
            }
            if bits == 0 {
                l.unsupported("TuckOpponentsPermanentTheyMayPutOne.card_types(none)");
                return true;
            }
            let t = b.target(Filter::And(Box::new(Filter::Type(types::PERMANENT)), Box::new(Filter::Controller(false))), 1, 1);
            b.op(Op::PutInLibrary { tgt: t, depth: 0 });
            b.op(Op::Ext(Ext::Fish(FishOp::MayPutFromHand { who: Who::Opponent, filter: Filter::Type(bits) })));
        }
        // "Choose a land type and a basic land type. Each land of the first
        // chosen type becomes the second chosen type until end of turn."
        // (Vision Charm.)
        E::LandsOfChosenTypeBecomeBasicTypeUEOT(nodes::LandsOfChosenTypeBecomeBasicTypeUEOT {}) => {
            b.op(Op::Ext(Ext::Fish(FishOp::LandTypeBecomesBasic)));
        }
        // "Change the text of target <spell or> permanent by replacing all
        // instances of one color word with another or one basic land type
        // with another <until end of turn>." (Mind Bend; Crystal Spray, CR
        // 612.)
        E::ChangeTextOfTarget(nodes::ChangeTextOfTarget { spells, until_end_of_turn }) => {
            let perm = Filter::Type(types::PERMANENT);
            let f = if *spells { Filter::Or(vec![Filter::Spell(Box::new(Filter::Any)), perm]) } else { perm };
            let tgt = b.target(f, 1, 1);
            b.op(Op::Ext(Ext::Fish(FishOp::ChangeText { tgt, until_eot: *until_end_of_turn })));
        }
        // "Target artifact phases out." (Vision Charm; CR 702.26b: and what
        // is attached to it, 702.26e.)
        E::TargetArtifactPhasesOut(nodes::TargetArtifactPhasesOut {}) => {
            let t = b.target(Filter::Type(types::ARTIFACT), 1, 1);
            b.op(Op::Ext(Ext::EoeW3(crate::eoe_w3::W3::PhaseOut { on: On::Target(t) })));
        }
        // "Each player draws up to n cards" (Diminishing Returns).
        E::EachPlayerDrawsUpTo(nodes::EachPlayerDrawsUpTo { amount }) => {
            let n = l.int("EachPlayerDrawsUpTo.amount", *amount, 1, 20) as u8;
            b.op(Op::Ext(Ext::Fish(FishOp::EachDrawsUpTo { n })));
        }
        // "Return target creature to its owner's hand. You create a token that's a copy of that
        // creature" (Supplant Form): a copy of it as it last existed on the battlefield (CR 608.2h,
        // 707.2).
        E::BounceTargetThenTokenCopy(nodes::BounceTargetThenTokenCopy {}) => {
            let t = b.target(Filter::Type(types::CREATURE), 1, 1);
            b.op(Op::ReturnToHand { tgt: t });
            let (of, exc) = (CopyOf::Target { i: t, lki: true }, crate::copies::Except::default());
            b.op(Op::Ext(Ext::CreateTokenCopy { of, who: Who::You, n: Amount::Fixed(1), exc }));
            b.op(Op::Ext(Ext::TokensCreated));
        }
        // "Untap target creature an opponent controls and gain control of it until end of turn.
        // That creature gains haste until end of turn. When you lose control of the creature, tap
        // it" (Ray of Command): a delayed triggered ability (CR 603.7) that triggers as its
        // controller changes (`DelayedWhen::ControlLost`).
        E::UntapGainControlHasteTapWhenLost(nodes::UntapGainControlHasteTapWhenLost {}) => {
            let theirs = Filter::And(Box::new(Filter::Type(types::CREATURE)), Box::new(Filter::Controller(false)));
            let t = b.target(theirs, 1, 1);
            b.op(Op::Untap { tgt: t });
            b.op(Op::Ext(Ext::EoeD(EoeD::GainControlUntilEndOfTurn { on: On::Target(t) })));
            let mut haste = KwSet::default();
            haste.insert(Kw::Haste);
            b.op(Op::Ext(Ext::Apply { on: On::Target(t), mods: vec![Mod::Keywords(haste)], until: Until::EndOfTurn }));
            let mut d = Builder::default();
            d.op(Op::Ext(Ext::Tap { on: On::EventObj }));
            let k = l.delayed_ability(d.finish());
            b.op(Op::Ext(Ext::EoeD(EoeD::DelayAboutTarget { k, when: DelayedWhen::ControlLost, tgt: t })));
        }
        _ => return false,
    }
    true
}
