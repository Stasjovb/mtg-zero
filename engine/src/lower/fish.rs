//! Forgetful Fish (ENGINE.md 281): the effect classes of its cards that no
//! other lowering module covers.

use super::Lowerer;
use crate::db::{types, Filter};
use crate::fish_ops::FishOp;
use crate::program::{Builder, Ext, Op};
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
        // "Each player draws up to n cards" (Diminishing Returns).
        E::EachPlayerDrawsUpTo(nodes::EachPlayerDrawsUpTo { amount }) => {
            let n = l.int("EachPlayerDrawsUpTo.amount", *amount, 1, 20) as u8;
            b.op(Op::Ext(Ext::Fish(FishOp::EachDrawsUpTo { n })));
        }
        _ => return false,
    }
    true
}
