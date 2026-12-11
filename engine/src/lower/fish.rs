//! Forgetful Fish (ENGINE.md 281): the effect classes of its cards that no
//! other lowering module covers.

use super::Lowerer;
use crate::db::{types, Filter};
use crate::fish_ops::FishOp;
use crate::program::{Builder, Ext, Op, PileDest, Who};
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
        // "Each player draws up to n cards" (Diminishing Returns).
        E::EachPlayerDrawsUpTo(nodes::EachPlayerDrawsUpTo { amount }) => {
            let n = l.int("EachPlayerDrawsUpTo.amount", *amount, 1, 20) as u8;
            b.op(Op::Ext(Ext::Fish(FishOp::EachDrawsUpTo { n })));
        }
        _ => return false,
    }
    true
}
