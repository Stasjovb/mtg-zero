//! Forgetful Fish (ENGINE.md 281): two players share one 80-card library and
//! one graveyard (`GameSpec::shared_zones`), with a free mulligan for a hand of
//! fewer than two or more than five lands (`GameSpec::free_mulligan`). The
//! list is the one of mtg-bot's fork (`data/forgetful_fish/decklist.txt`,
//! 2026-11-02): blue cards and Islands, Dandan the one creature.

use crate::db::CardDb;
use crate::ids::DefId;

/// The shared library: (copies, card name), 80 cards.
pub const LIST: [(u8, &str); 23] = [
    (4, "Accumulated Knowledge"),
    (2, "Brainstorm"),
    (2, "Crystal Spray"),
    (2, "Dance of the Skywise"),
    (10, "Dand\u{e2}n"),
    (2, "Diminishing Returns"),
    (2, "Halimar Depths"),
    (20, "Island"),
    (2, "Izzet Boilerworks"),
    (2, "Lonely Sandbar"),
    (8, "Memory Lapse"),
    (2, "Metamorphose"),
    (2, "Mind Bend"),
    (2, "Mystic Retrieval"),
    (2, "Portent"),
    (2, "Predict"),
    (2, "Ray of Command"),
    (2, "Remote Isle"),
    (2, "Supplant Form"),
    (2, "Svyelunite Temple"),
    (2, "Temple of Epiphany"),
    (2, "Unsubstantiate"),
    (2, "Vision Charm"),
];

/// The shared library's size.
pub const LIBRARY_SIZE: usize = 80;

/// The most cards a Fish spec's shared list may hold (`MtgSpec::parse`, in
/// place of a deck's `constructed::MAX_DECK`, 64): the shared graveyard's
/// action slots, both `GRAVEYARD` ranges (`Game::graveyard_action`). The
/// other 64-slot lists don't grow with the library in Fish: no Fish card
/// lists the library (no search; Predict names by the game's card names,
/// Brainstorm and Portent look at three), and a hand goes back to seven at
/// its owner's cleanup, far below its 64 slots between two (ENGINE.md 281).
pub const MAX_LIBRARY: usize = 2 * crate::decision::act::GRAVEYARD_N as usize;

/// The list's card names, one per copy, in list order.
pub fn names() -> Vec<&'static str> {
    LIST.iter().flat_map(|&(k, n)| std::iter::repeat_n(n, k as usize)).collect()
}

/// The shared library's cards in `db` (the Fish table, [`CardDb::fish`]);
/// `Err` names every card `db` does not support.
pub fn library(db: &CardDb) -> Result<Vec<DefId>, String> {
    let mut ids = Vec::with_capacity(LIBRARY_SIZE);
    let mut bad: Vec<String> = Vec::new();
    for n in names() {
        match db.expect_id(n) {
            Ok(id) => ids.push(id),
            Err(e) if !bad.contains(&e) => bad.push(e),
            Err(_) => {}
        }
    }
    if bad.is_empty() {
        Ok(ids)
    } else {
        Err(bad.join("; "))
    }
}

/// The shared library less the cards `db` does not support yet (the fuzz's
/// `FUZZ_POOL=fish` while the port is under way, ENGINE.md 281).
pub fn supported_library(db: &CardDb) -> Vec<DefId> {
    names().into_iter().filter_map(|n| db.id(n)).collect()
}

/// A self-play spec's JSON (`MtgSpec::parse`): the Fish game, `max_turns`.
pub fn spec_json(max_turns: u32) -> String {
    let names: Vec<String> = names().into_iter().map(|n| format!("{n:?}")).collect();
    format!("{{\"fish\": true, \"max_turns\": {max_turns}, \"decks\": {{\"p0\": [{}], \"p1\": []}}}}", names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_80_cards() {
        assert_eq!(names().len(), LIBRARY_SIZE);
        assert_eq!(LIST.iter().map(|&(k, _)| k as usize).sum::<usize>(), LIBRARY_SIZE);
    }
}
