# MTG Zero - team cube drafting and play on zero-core (design)

Status: draft, 2026-10-21 (revised the same day: pure self-play team draft). Research behind it:
`docs/research/` (card_ir_survey.md, rust_engine_reuse.md, draft_data.md, prior_art.md),
`docs/data_m1.md`.

## 0. Decisions (user, 2026-10-21)

* Goal: AI drafters and players for **team cube draft** with LSV's PowerLSV cube, built on the
  shared AlphaZero framework `~/zero-core` like Glass Road, Caverna and Kingdom Builder.
* **Pure AlphaZero, no imitation of human drafters.** Every training signal comes from games the
  engine plays. Human data (CubeCobra / 17lands picks, Draft Ranker, roto) is used only as a
  yardstick, never as a training target or reward.
* MTG gameplay is **ported to Rust** as a zero-core `SearchGame` (not bridged to the Python
  engine, not a Python-game adapter).
* The mtg-bot EoE lineage (s2, v30) and `feature/s2-resolution-decisions` stay parked.
* Pacing: at most two agents at a time, Opus for design and review, Sonnet for mechanical
  porting, a stop for the user's go-ahead at every milestone (section 7).

Decisions (user, 2026-10-25), for M8 "matches and sideboarding":

* **A best-of-three match is the self-play unit** of the `mtg` game (one `SearchGame` episode
  is a match, not a game), with sideboarding between games; its result is the match's.
* **Each player knows the opponent's pool except the opponent's first picks** (one per pack:
  in a team draft the other players see every pick but the first of each pack). This replaces
  the open-decklist assumption (both decklists known).
* Phase 1 (M8a, ENGINE.md 35) lays the foundations inside one game: a sideboard per player
  (cards outside the game), the play-or-draw choice with the chooser a spec parameter (the
  loser of the previous game in later games of a match), companions. Phase 2: the match as the
  unit, sideboarding, the pool knowledge, layout v4 completed and a new training run.

## 1. Shape

Repo `~/mtg-zero` (local git), laid out per zero-core `docs/new_game.md`: `third_party/zero-core`
(pinned submodule), `engine/` (Rust), `card_ir/` (generated card types), `py/` (binding crate,
module `mtgz._engine`), package `mtgz` with `mtgz/az/*` shims, `tools/`, `tests/`, `runs/`.
One engine module registers two games:

| Game | What |
|---|---|
| `mtg` | one match of Magic between two decks (best-of-1 first, best-of-3 later) |
| `team_draft` | a team-draft event: draft, deckbuilding, then the matches (played by the `mtg` agent) |

The Python engine of the separate mtg-bot project was the source of card data (its
oracle-text parser) and a reference for differential tests. Nothing is imported from it at run
time: cards cross over as a data file (section 3.2). Since ENGINE.md 170 the parser and its IR
export live in this repo (`ir/`, `tools/card_ir.py`); mtg-bot is no longer needed for card data.

## 2. Team Draft Zero

### 2.1 The event

* Two teams of four, seated alternately (A1 B1 A2 B2 A3 B3 A4 B4), so every pass goes to an
  opponent.
* Draft: 3 packs of 15 from the cube, passed left, right, left. No communication during the draft.
* After the draft, teammates share everything: their pools, and what each of them saw and passed
  (which says a lot about the opponents' pools).
* Deckbuilding: each player builds a 40-card deck from their own pool plus basics.
* Matches: 3 rounds. Each round pairs every A player with a different B player; the 3 rounds are
  3 of the 4 rotations of a 4x4 Latin square, chosen at random, so everyone plays 3 of the 4
  opponents. 12 matches in total.
* Outcome: the team with more match wins wins; 6-6 is a draw. Per seat:
  1 / 0 / 0.5. Margin (aux target): (team match wins - opponent match wins) / 12.
* Settings: team size (2 or 4), rounds, match format (best-of-1 / best-of-3), cube list.
  Staging pod: **2v2** (4 seats, 180 cards, 2 rounds) while the Rust engine supports fewer than
  the 360 cards a 4v4 draft uses. (2026-10-27: every cube card is supported; 4v4 PowerLSV is the
  target pod, 2v2 for smoke tests; the event exactly: 2.3.1.)
* A match (best-of-three, 2026-10-25) is one episode of the `mtg` game: in game 1 a player
  chosen at random chooses to play or draw, in games 2 and 3 the loser of the previous game
  (CR 103.1); between games each player may exchange cards between deck and sideboard (CR
  100.4; in limited the sideboard is the rest of the pool, 100.4b). Each player knows the
  opponent's pool except the opponent's first picks (one per pack).

### 2.2 How it learns

Two self-play loops share each event:

* **Draft and deckbuilding decisions** are the `team_draft` game, searched by the draft network.
  Its terminal result is the team outcome after the matches have been played by the current
  play agent. This needs a zero-core hook for results that arrive after an expensive
  evaluation step (section 5).
* **Match decisions** are the `mtg` game, self-played on decks from team drafts. Before drafting
  works, the decks are random decks from the supported cards. Winning your own match is exactly
  how you help your team, so match outcomes are the right targets for in-game decisions.

Bootstrap order: rules engine, then the play agent on random decks, then drafting from random,
then the two co-evolve.

Risks, stated up front:
* The draft can only be as smart as the player. A weak play agent rewards decks that are easy
  to pilot (aggro creatures) and undervalues combo and control until play improves.
* Outcomes are noisy (published deck-strength prediction from drafts reaches Spearman ~0.20
  against a ~0.23 noise ceiling). Twelve matches per event help; volume does the rest, so the
  Rust engine's speed matters.

### 2.3 The `team_draft` game (M6 design, 2026-10-27)

The user's decisions of 2026-10-27: full co-training now (the matches that score a draft are the
play network's own self-play, `mtg` training data, and their results are the draft's terminal
result: two networks in one run); 4v4 PowerLSV is the target pod (team size stays a setting,
2v2 for smoke tests); learned deckbuilding inside `team_draft`; pure AlphaZero (human pick data
is a yardstick only); best-of-three matches with sideboarding; each player knows the opponent's
pool except their first picks, one per pack. Part 1 (this section, built in
`engine/src/az/draft*.rs`, docs/ENGINE.md 41) is the game; part 2 is zero-core's deferred hook
and co-training (section 5.1); part 3 the integration (section 7.1).

#### 2.3.1 The event, exactly

* **Seats and teams.** `2T` seats (`T` = team size 1-4; 4 for PowerLSV, 2 for smoke tests;
  zero-core's `MAX_SEATS` is 8), seated A1 B1 A2 B2 ...: seat `s` is in team `s % 2` (A = even
  seats), player `s / 2` of it. The players count of zero-core's `new_game` is `2T`.
* **The cube and the packs.** The draftable cube is the PowerLSV IR card list less the five basic
  lands: **541 cards**, singleton, every one supported by the engine (a cube card the engine does
  not support is an error, never skipped). The game seed shuffles the 541 (Fisher-Yates); pack
  `(round r, opener s)` is the next 15 cards of the shuffle (`r = 0..2`, `s = 0..2T-1`); the rest
  is never drafted (4v4: 360 drafted, 181 not; 2v2: 180 / 361). Settings `packs` (1-3) and
  `pack_size` (2-15) for small tests; a pool is `packs x pack_size` cards (45).
* **Passing.** Round 0 passes left (seat `s` to `s + 1`), round 1 right, round 2 left. At pick
  `t` (0-14) of round `r` seat `s` holds the pack opened by `s - t` (left) or `s + t` (right),
  modulo `2T`. Seats alternate teams, so **every pass goes to an opponent**, in both directions.
* **Picks** are simultaneous within a pick round (every seat holds a pack, all pick, all pass);
  the game asks them **in seat order 0..2T-1, each pick hidden from the others** (Glass Road
  Zero's simultaneous-choice pattern, its docs/search.md 9.3-9.5: the later chooser's
  `determinize` resamples what the earlier ones chose; `encode` never shows it). A pack's last
  card is a single-option pick (zero-core plays it without a search).
* **Deckbuilding** (2.3.3) follows the draft, seat by seat.
* **Pairings.** Round `k` of the matches pairs A-player `i` with B-player `(i + d_k) mod T`: the
  `rounds` rotations `d_k` are distinct rotations of a `T x T` Latin square drawn at random from
  the game seed (4v4: 3 of the 4 rotations, every player meets 3 of the 4 opponents, **12
  matches**). `rounds` defaults to `min(T, 3)`: 2v2 plays both rotations (4 matches), 1v1 one.
  The pairings are hidden until the matches (nothing reveals them earlier; `determinize`
  redraws them).
* **Matches**: best-of-three `mtg` matches (ENGINE.md 36) between the players' built decks, the
  A player as `mtg` seat 0; game 1's chooser at random (CR 103.1); sideboarding between games;
  the deck goes back to the built deck at the start of every match.
* **Outcome.** Per seat: 1 for a team win (more match wins than the other team), 0 for a loss,
  0.5 for a draw (6-6, or equal wins with drawn matches: a drawn match counts for neither).
  zero-core's result vector sums to 1, so `result()[seat]` is that outcome **divided by `T`**
  (each winner `1/T`; a draw `1/2T` each) and part 2's `team_size` hook scales the search's
  utility back to [0, 1] (5.1). Margin (the auxiliary target, every seat of a team the same):
  `(team match wins - opponent match wins) / matches` (4v4: / 12).

#### 2.3.2 The information model

What a seat knows is the packs it has seen: every time a pack reaches it (or it opens one) it
sees the pack's contents, and it knows its own picks. **During the draft nothing else is known**:
no communication, so not even a teammate's picks; the other seats' picks of the current pick
round are hidden (simultaneous). **After the draft teammates share everything**: each player
knows the union of its team's observations, and during deckbuilding the decks its teammates are
building.

**The first-picks rule follows from this** (my reading of the 2026-10-25 rule, checked by a
test, 2.3.7): a pick of an opposing seat at pick `t >= 1` of a pack was made between two seats of
my team (the seats alternate): the teammate before it passed the pack (its contents known), the
teammate after it received what was left (known), so the card taken is the difference; the last
card of a pack is passed by a teammate. The only opposing picks no seat of my team ever sees are
**the cards each opponent takes first from the pack it opens: its first picks, one per pack**.
After the draft a team knows the whole draft but the opposing team's `3T` first picks (4v4: 12
of 360 cards). So at the matches each player knows each opponent's pool except that opponent's 3
first picks, and also everything else of the event (its teammates' pools, the other opponents'
known cards), which narrows what an unseen first pick can be: a card the team never saw (4v4:
193 candidates, 12 of them the opposing first picks, 181 undrafted).

Readings to confirm (open questions 2.3.10): a player's knowledge at each match is the
post-draft knowledge only (what another match reveals is not carried to other matches); a
teammate's deck is shared with its team; the built deck is every match's game-1 deck. (All three
confirmed by the user on 2026-10-27; built in part 3, ENGINE.md 45.)

**`determinize(viewer)`** keeps exactly what the viewer knows and redraws the rest uniformly. A
pack is stored as its removal order (positions `0..14`: the card taken at pick `t` is at position
`t`; the cards still in it after them, unordered). The viewer's "knowing seats" are itself during
the draft and its team after it; their views of a pack are the picks `t_1 < t_2 < ...` at which a
knowing seat held it. Kept: every view's contents (positions `t_i..14` as a set) and the knowing
seats' own picks (position `t_i`). Redrawn: (a) positions before the first view (unseen picks:
an opener's first picks, picks made before the pack reached the viewer) and every position of a
pack no knowing seat has seen (later rounds, packs not yet reached), together with the undrafted
cards: the cards none of the knowing seats has seen, shuffled over those places; (b) between two
views, which of the seats in between took which of the cards that disappeared (a permutation);
(c) after the last view, which of the cards left were taken by the next seats and which are
still in the pack (a permutation of the suffix). Every such world is a legal draft history (a
pick is legal iff the card is in the pack, which the removal order guarantees). After the draft
only (a) remains: the opposing first picks and the undrafted cards. Also redrawn: the pairing
rotations and the match seeds (future chance), the decks of opponents who have built (hidden:
their deck becomes the heuristic deckbuilder's deck from their redrawn pool, `pools::build_deck`;
nothing the viewer sees depends on it) and the deckbuilding of an opponent building now (restarted;
only another viewer than the decider can see this state). The decider's own legal actions are
never changed. The uniform redraw ignores that strong cards go early (an opener's first pick is
usually strong): the opponents' simulated picks inside the viewer's tree play in worlds whose
unseen cards are average; a policy-aware prior is an option for later (2.3.10).

#### 2.3.3 Learned deckbuilding

After the draft each seat, in seat order, builds its deck with its own decisions (searched by the
draft network, never the heuristic builder of `az/pools.rs`). **Each decision picks the next card
of the deck** (the user's decision of 2026-10-27 after part 3's smoke runs, ENGINE.md 47; until
then a binary in-or-`OUT` decision per pool card in a build order, whose one `OUT` logit shared
by every card decision let a small bias flip every card the same way, ENGINE.md 45.10):

* **A deck is exactly 40 cards** (the user's decision of 2026-10-27, ENGINE.md 42: a limited deck
  built from a pool is always 40 cards; CR 100.2b makes 40 only a minimum, so exactly 40 is a
  format restriction of ours, not a rule of the CR).
* **Any pool card not in the deck, or `DONE`.** A decision adds one pool card to the deck, scored
  by its identity like a draft pick (its pool slot's pointer logit, `id_actions`: the cards
  compete head to head), or ends the pool cards with `DONE` (768; the rest of the pool is the
  sideboard). The cards come **in any order**: a deck is a set, one state whatever the order its
  cards were added in (the encoding and every later decision the same), reached by the k! orders
  of its k pool cards. The search does not merge those orders (zero-core's tree has no
  transpositions): below the root two orders of the same cards are two nodes, simulations spent
  twice on one state, not a bias. A canonical order (each card after the last one added in a
  build order: one path per deck) was built first and measured in both smokes: a card chosen
  passes over every card before it for good, an untrained builder runs out of cards to pass over
  within a few choices and the rest of the order is forced, so every self-play deck had exactly
  the minimum of pool cards and `DONE` was never offered (ENGINE.md 47.2).
* **`DONE` once the deck holds 22 pool cards** (the spec's `deck_min`, default 22, at most the
  pool): a deck has at most 18 basic lands, the most lands a 40-card deck plays (the pool's own
  lands are pool cards), and `DONE`, one generic logit as `OUT` was, cannot end every deck at its
  first decision: the decks of 40 basic lands of part 3's GPU smoke (every match drawn, no
  signal) are out of reach. A format restriction of ours like the 40 cards, for deckbuilding only
  (the matches' sideboarding is unchanged).
* **A full deck (40 pool cards), or the whole pool in it, ends the cards** (no `DONE` asked).
* **Then five counts**, Plains, Island, Swamp, Mountain, Forest: `COUNT + n` basic lands of that
  type, `n` limited so that a deck of exactly `DECK_SIZE` = **40** cards stays reachable and
  `n <= 31` (`matches::MAX_COUNT`, the `SideboardCount` range of the match). The Forest count is
  always forced (the rest of the 40).
* Every legal deck (22 to 40 pool cards, basic lands making 40, at most 31 of a type) is an end
  state. A seat makes 28-45 decisions (50 before): 22-40 cards, `DONE` unless the deck is full, 5
  counts (measured: random play 38.6, `consensus` 31.8); a card choice has up to 45 options (the
  cards left and `DONE`). The sideboard is the rest of the pool (CR 100.4b), and the matches'
  sideboarding keeps the deck at 40 cards (ENGINE.md 42). **Companions** as in ENGINE.md 35: a
  companion left in the sideboard is revealed in a match when the deck fulfills its condition (the
  `mtg` game asks); a companion put in the deck is an ordinary card. The encoding tells the
  builder which pool companions the deck so far still fulfills.
* **Temperature through deckbuilding**: the draft presets sample every decision of an event by
  visit count in self-play (`temp_moves` 1000; zero-core counts an event's searched decisions from
  its first pick, so covering deckbuilding covers the draft); lowered on a relaunch once the decks
  settle (ENGINE.md 47.3).
* **Measured in part 3's smoke runs, rerun** (ENGINE.md 47.8): no deck of mostly basic lands, every
  deck distinct; but the deck's size swung within one iteration to `DONE` as soon as offered (22
  pool cards and 18 basic lands), `DONE` being the one generic logit left; the colours not yet
  learned. To watch in the run's first iterations (ENGINE.md 47.10).

#### 2.3.4 The `team_draft` SearchGame

| zero-core | `TeamDraftAz` |
|---|---|
| players | `2T` = 2, 4, 6 or 8 (`MIN_PLAYERS` 2, `MAX_PLAYERS` 8) |
| `NUM_ACTIONS` | 1024: `0..767` a card by identity (ENGINE.md 22.2: the cube IR position; pick it, or add it to the deck next); `DONE` = 768 (`OUT` until ENGINE.md 47); `COUNT + n` = 800 + n (n = 0..31); the rest unused (room) |
| `NUM_FEATURES` | 14,492 (layout `mtgz/az/layout_draft_v2.json`, 2.3.5) |
| spec (JSON, every key optional) | `{"rounds": min(T, 3), "packs": 3, "pack_size": 15, "max_turns": 60, "format": "bo3", "build_sims_div": 1, "deck_min": 22}` (`max_turns` and `format` are the matches'; `history` a yardstick's position, ENGINE.md 45.5); unknown keys are errors |
| `to_move`, `legal_actions` | the seat whose pick it is (its pack's identities, sorted) or the builder (its pool cards not in its deck, sorted, and `DONE` once offered; or the counts in range); `None` at the deferred terminal |
| `step` | a pick moves the card into the picker's pool; after the last seat of a pick round the packs pass (revelation keys); after the last pick the draft ends (team keys) and deckbuilding begins; after the last seat's Forest count the event is at its **deferred terminal** |
| chance and revelation keys | `KEY_SEE(seat, identity)`: every card of the pack a seat receives (or opens), sorted, when packs arrive; `KEY_TEAM(team, pack << 24 \| pick << 16 \| identity)`: at the end of the draft, every cell of the draft the team knows; **observer masking** as the `mtg` game (ENGINE.md 10): after `determinize(viewer)` a key private to other seats is emitted once per seat (or team) with the payload `HIDDEN`, so key counts are the same in every world of the viewer and the viewer's tree never branches on what it cannot see. Deckbuilding and the pairings emit none |
| `force_chance` | an opening (`KEY_SEE` at pick 0) takes the forced cards when the world allows it: a forced card is swapped in from a place nobody has seen (the undrafted cards, a later round's pack, another pack opened in the same transition) or, for the observer, any cell it has not seen; everything else (arrivals, team keys, `HIDDEN`) falls back and is consumed in order |
| `determinize(viewer)` | 2.3.2; sets the observer; reseeds the event's RNG |
| `encode(viewer)` | 2.3.5 |
| deferred terminal | `to_move()` is `None`; `TeamDraftAz::deferred()` is true until `resolve(results)`; `deferred_payload()` lists the matches (2.3.6). `result()` and `margin()` panic while the event is unresolved (a loud failure: before part 2 zero-core would read them as a real terminal; `score()`, a report, is 0); once resolved they are the outcome of 2.3.1 |
| `margin(seat)` | (team match wins - opponent match wins) / matches |
| `score(seat)`, `rounds` | the team's match wins; pick rounds played |
| `minor_decision` | none |
| bots | `random` (zero-core), `consensus` (2.3.8) |

**At the deferred terminal the search must not read a result** (there is none yet): part 2's
hook (5.1) makes the tree treat a deferred terminal as a leaf evaluated by the network from the
root viewer's encoding (the final pools and decks: the draft network's own estimate of the event,
the same thing it learns from the real outcomes), and the self-play driver park the event until
its matches are played.

#### 2.3.5 Layout `draft_v2` (14,492 floats; `mtgz/az/layout_draft_v2.json`; `draft_v1`, 14,488, until ENGINE.md 47)

A card code here is 64 floats: the identity's digits (16, 8, 8: the vocabulary and the identity
embedding are the `mtg` layout's, 1024) and a draft descriptor (types incl. planeswalker,
colours, colourless, mana value, coloured pips per colour, power, toughness, legendary,
companion, the colours a land makes or fetches, colourless mana, fetch land, interaction: all
read from the card's definition, nothing from human data).

| Block | Offset | Floats | Content |
|---|---:|---:|---|
| globals | 0 | 68 | phase (draft, deckbuilding, deferred terminal, resolved); round (3), pick / 15, picks left, pass direction; team size; my player index in my team, my team; I decide, a teammate decides, an opponent decides; my pool and pack sizes; my pool's colours; the deck being built (its size, colour pips, curve 0-7+, basics so far, choosing a card or the basic type being counted, options, its cards chosen; `DONE` offered, its pool cards, the pool cards still needed, the minimum) |
| pack | 68 | 15 x 68 | my current pack (the pack I hold, sorted by identity): card code, present, an option of my decision, wheeled (it was there at my previous view of this pack) |
| pool | 1,088 | 45 x 76 | my picks in pick order: card code, present, round (3), pick / 15, a first pick, in the deck, out of the deck (once the cards are chosen), still addable (while I choose), an option now, its rank in the pool by identity, a companion the deck so far fulfills |
| bags | 4,508 | 13 x 768 | multisets of identities (0.25 per card): my draft (cards others took between two of my views of a pack; cards I passed whose fate I don't know; cards that wheeled), my teammates' pools (3, in seat order after me), their decks (3, deck cards and basics), the opponents' known pools (4, in seat order from my left) |

The pack and pool segments are the token network's objects; their slot's action is the card's
identity (the layout's `id_actions: 0`: a slot scores action `0 + identity`: a pack card's pick, a
pool card's addition to the deck), which part 3 added to `TokenNet` (zero-core docs/az.md 10;
`DONE` and the counts are scored from the pooled state;
before part 3 the core ignored the key and scored every action so). A position holds about 31 tokens during picks (pack ~8, pool
~22, the global token) and 47 during deckbuilding. Everything is the viewer's own knowledge, so
the vector is the same in every world `determinize(viewer)` produces (tested).

#### 2.3.6 What changes in `mtg` (designed here, made in part 3; digests unchanged)

`deferred_payload()` describes each match: the round, the two seats, and per player its deck and
sideboard (the rest of its pool), its first picks (one per pack, the real ones) and **what it
knows is elsewhere**: the cards its team saw in the draft that are not in this opponent's known
pool (its own and its teammates' pools, the other opponents' known cards). Part 3 turns that
into an `mtg` spec:

```json
{"max_turns": 60, "format": "bo3",
 "decks": {"p0": [...], "p0_sideboard": [...], "p0_first_picks": [...], "p0_elsewhere": [...],
           "p1": [...], "p1_sideboard": [...], "p1_first_picks": [...], "p1_elsewhere": [...]}}
```

* `pN_first_picks` become `MatchPool::first_picks` (today only generated pools have them): the
  opponent's first picks are hidden exactly as ENGINE.md 36.11 hides generated ones.
* `pN_elsewhere` narrows the opponent's `FirstPickPrior`: its candidates today are the supported
  cards outside the known part of the opponent's pool and outside the viewer's own pool; a
  drafted match also removes every card the viewer's team saw elsewhere (4v4: 193 candidates
  instead of ~450). The weights stay the engine heuristic's (generator weights x 4 in the known
  pool's colours); a prior learned from the run's drafts is an open question.
* Both keys are new and optional: every existing spec, the generated pools, the evaluation
  pools, best-of-one and the behaviour digests are unchanged (7721970fa2b16be2 then,
  12642107250032a7 since the 40-card decks of ENGINE.md 42).
* **Built** in part 3 (ENGINE.md 45) as designed, with one more optional key: `"seed"` (top
  level), the event's match seed, which replaces the driver's game seed, so the spec plays
  exactly the event's match (`draft_bots::match_game`; tested move for move). The mapping
  payload -> specs and results -> `resolve` lives in the game package (`mtgz/az/drafted.py`,
  zero-core's `GamePackage.deferred`); the spec refuses knowledge that contradicts the pools
  (a first pick outside its pool, a card "elsewhere" that is in the opponent's pool).
* Spec decks with up to 31 of a basic: `MatchPool::new` takes them, and sideboarding keeps the
  first deck's size (ENGINE.md 42): a drafted deck is 40 cards and stays 40.

The part-1 test utility `draft::play_matches_heuristic` builds these matches directly
(`MtgAz` from `Seat`s with the real first picks) and plays them with the heuristic bot, so no
`mtg` change is needed before part 3.

#### 2.3.7 Tests (part 1, `engine/tests/draft.rs`)

Pack generation and sizes, seat alternation and pass directions, pick legality, every pool 45
cards, legal decks (exactly 40, at most 31 of a basic, the sideboard the rest of the pool), the
Latin-square pairings, the first-picks rule (after the draft a team knows every cell but the
opposing openers' first picks), the information model (`determinize` keeps the viewer's encoding,
known cells and the decider's actions; equal keys mean equal features), clones, `force_chance`,
a random-actions fuzz of whole 4v4 and 2v2 events in which every offered option completes,
deckbuilding as picks (ENGINE.md 47: every legal deck an end state reached by each order of its
pool cards, exhaustively on small pools; `DONE` offered exactly from the minimum on; the forced
decisions), an
event resolved end to end by the heuristic matches, the bots, the spec, the layout file checked
in; measurements (events per second of random drafts, encode, determinize).

#### 2.3.8 Yardsticks (2.4) for the draft network

* **Draft Elo**: events whose team A seats are draft checkpoint `k` and team B seats checkpoint
  `j` (and swapped), the matches played by the same play agent for both teams. Anchor (1000):
  the `consensus` team.
* **Built-in teams**: `random` (zero-core's: uniform picks and deckbuilding; since ENGINE.md 47
  its decks hold 22-40 pool cards, 33 on average) and `consensus`:
  picks the card with the highest human pick strength (M1: `cubecobra_bt_strength` in
  `data/powerlsv_card_values.json`; ties by identity) and builds the heuristic deckbuilder's
  deck (`pools::build_deck`). The AI team must beat it in real matches.
* **Cheap and frequent**: the matches of draft evaluations played by the heuristic bot (a 4v4
  event's 12 matches, ~30 games, take 0.02-0.04 s on one thread); **true but costly**: played by the current play
  network (every few iterations).
* Curiosity only: the draft network's top-1 agreement with held-out human picks (M1 baselines:
  random 21.9%, strongest card 42.3%), never optimised. Built in part 3 (ENGINE.md 45.5): 100
  held-out CubeCobra drafts of an 8-seat pod as 4v4 positions of seat 0 (the `team_draft` spec
  key `history`), cards of older cube versions replaced; the network's policy (no search) among
  the pack's current cards; logged every evaluated iteration with random and strongest-card
  references on the same positions (zero-core's `GamePackage.evals`, metrics `extras`).

#### 2.3.9 Compute budget

Measured on this desktop (runs/mtg5, preset mtg-4: 64 / 16 simulations, p_full 0.25, minor
decisions at 4; GPU inference of the 128 x 4 token network, 768 matches in flight): iterations 1-3
played 600 best-of-three matches each in 774-1,411 s (2,400-1,530 matches per hour as the
matches grew from 339 to 595 searched decisions), **17.1k-20.9k leaves per match**, ~11.4k
leaves/s; training 29-79 s; evaluation (every 2nd iteration) 600 s against the yardsticks and
1,052 s of Elo matches.

A 4v4 event (measured in part 1, ENGINE.md 41.5): 360 picks, 336 of them searched (a pack's last card
is a single option), and 400 deckbuilding decisions, 395 of them searched (a basic count is sometimes
forced; with exactly 40 cards, ENGINE.md 42, 387: the Forest count is always forced; with
deckbuilding as picks, ENGINE.md 47, 28-45 per seat with up to 45 options each: `consensus`-like
decks 243 searched per event, random ones 287). Proposal:

| | Simulations (full / fast, p_full 0.25) | Leaves per event | mtg-leaf equivalents |
|---|---|---:|---:|
| picks | 64 / 16 (mean 28) | 9.4k | |
| deckbuilding | 32 / 8 (mean 14) | 5.5k | |
| draft total | | 14.9k | ~30k (a draft position has 31-47 tokens, `mtg`'s ~21: ~2x per leaf at the same width) |
| 12 matches (mtg-4's search) | 64 / 16 | 205k-250k | 205k-250k |

* **GPU split**: the draft is ~11-13% of the GPU's leaves, the matches ~87-89%.
* **Events per hour**: 41M leaf-equivalents per hour / 235-280k per event = **~145-175 events
  (1,750-2,100 matches) per hour**.
* **An iteration = 48 events** (576 matches, mtg5's scale): self-play ~17-20 min; training both
  nets ~1-2 min (the draft net gets ~0.25 x 736 = ~185 samples per event, ~8.9k per iteration;
  the play net ~45-85k); evaluation: the play net as mtg-4 (every 2nd iteration, ~27 min), the
  draft Elo with heuristic-played matches every iteration (4 opponents x 16 events: ~2-3 min of
  draft search, the matches in seconds), with play-network matches every 4th iteration (32 events
  against `consensus`: ~10-13 min). **~35-40 min per iteration, ~1.6 iterations per hour**; 100
  iterations ~60-65 h, ~4,800 events, ~58k matches.
* **In flight**: ~64 events drafting (an event's draft is ~736 sequential decisions: ~15-20 min
  of latency with batched search), the matches queued up to 2 x 768 (backpressure: drafting
  pauses beyond it); a pending event's records (~185 x 29 KB in float16) wait ~10-20 min for
  their matches.
* **The signal is thin**: 48 event outcomes per iteration (each the result of 12 matches, with
  the margin as a graded auxiliary target), ~5k over 100 iterations.
* **Measured in part 3** (ENGINE.md 45.10, the GPU smoke: 4v4, the run's networks and search,
  16 events and 96 matches in flight beside runs/mtg5): ~14,600 draft leaves per event (704
  searched decisions; deckbuilding at 32 / 8 through zero-core's `SearchGame::sims_divisor`),
  17,200-21,200 leaves per match (mtg5's iteration-10 play network), 176-180 draft samples per
  event, 114-146 play samples per match, 5.4 MB of parked records per event; the draft ~5-6% of
  the leaves at steady state (~10-12% as leaf-equivalents). Projected with runs/mtg5's
  6,600-11,400 leaves/s: 84-175 events per hour of self-play (16-34 min per 48-event
  iteration); with mtg-4's evaluation of the play network every 2nd iteration (runs/mtg5: 28-69
  min) an iteration is ~42-91 min, ~65 on average (not 35-40): the play network's evaluation,
  not the draft, is the cost to cut if needed (ENGINE.md 45.12). Seen in both smokes: the draft
  network's deckbuilding swung to an extreme within two iterations (all pool cards out, decks of
  40 basic lands, or all in) in their policy and evaluation; in symmetric self-play a shared
  degenerate deck would draw every match and give no signal; temperature over deckbuilding is
  the first lever (ENGINE.md 45.10, 45.12). Ways to more events per
  hour (open question): matches at 32 / 8 simulations (~1.9x), best-of-one matches during
  co-training (~2.5x: against the user's best-of-three decision), 2v2 events (4 matches each:
  a different game, 180 cards).

#### 2.3.10 Open questions for the user

**Answered by the user on 2026-10-27** (built in part 3, ENGINE.md 45): 1 the default (learned
deckbuilding in `team_draft`, exactly 40 cards); 2 the reading as stated (post-draft knowledge,
teammates share decks, one deck per player for all its matches); 3 `team_size` (part 2); 4 the
team's match difference / matches; 5 both rotations in 2v2; 6 the engine heuristic's prior over
the team's unseen cards; 7 the play network starts from mtg5's best checkpoint
(`resolver_init`, chosen at launch); 8 mtg-4's match search; 9 heuristic-played draft
evaluation every `eval_every`, play-network matches every `draft_eval_net_every`; 10 the
uniform determinization; full co-training; a 4v4 PowerLSV pod (2v2 for smokes); dashboard
support for co-training runs. The questions as they were asked:

1. **Where game-1 deckbuilding lives.** Default (built): in `team_draft`, one deck per player for
   all its matches, learned by the draft network from the event's outcome. The alternative: no
   deckbuilding in `team_draft`; before game 1 of each match the players "sideboard" from a
   starting deck (the heuristic builder's) with the `mtg` game's existing `Sideboard` decisions
   under the frozen layout v4. For: the credit for a deck decision then comes from one match, not
   12 (far less noise), the play network has ~10x the data, nothing new in the layout. Against:
   a deck per match knowing the opponent's pool (a format change: in the event as designed the
   deck is built before the pairings), the heuristic deck as the search's starting point, and the
   draft network no longer learns what makes a pool good to build from (only to draft it).
2. **The first-picks reading** (2.3.2): the rule follows from teammates sharing what they saw;
   knowledge at a match is the post-draft knowledge (cards revealed in another match, even a
   teammate's earlier match against the same opponent, are not carried over); teammates share
   decks; the built deck is every match's game-1 deck (no rebuilding between rounds).
3. **Team values in zero-core**: `result()` = outcome / `T` (the value head is a softmax over
   seats); part 2 adds `SearchGame::team_size` so the search's utility is `T x` the decider's
   value (else `c_puct` and `cq_c_scale` would have to be scaled by hand).
4. **Margin**: the team's match difference / 12 as specified; an alternative auxiliary target is
   the player's own match difference / 3 (more direct credit, still match-derived).
5. **2v2 rounds**: both rotations (4 matches) as DESIGN.md 2.1 had; 1 would be "3 of 4" scaled
   literally (2 matches, many 1-1 draws).
6. **The first-pick prior in drafted matches**: the engine heuristic's weights over the team's
   unseen cards (2.3.6), or a prior learned from the run's own drafts (e.g. how often each card is
   first-picked).
7. **The play network's start**: tabula rasa with the draft network, or from mtg5's best
   checkpoint (itself pure self-play).
8. **Throughput vs signal** (2.3.9): keep mtg-4's match search (~160 events per hour), or cheaper
   matches during co-training.
9. **Draft evaluation's play agent**: heuristic-played matches every iteration plus
   play-network matches every 4th, as proposed.
10. **The uniform determinization** (2.3.2) of unseen cards, or a policy-aware prior later.

### 2.4 Yardsticks (measuring only)

* Elo between draft checkpoints (teams of different checkpoints), with the same play agent.
* Built-in opponent teams: `random`, and a **human-consensus drafter** that takes the card with
  the highest human pick strength (from M1). The AI team must beat it in real matches.
* Curiosity only: agreement with held-out human picks (M1 baselines: random 21.9%, strongest card
  42.3% top-1). Never optimised.

## 3. The Rust rules engine

### 3.1 Principles (lessons from the old crate, rust_engine_reuse.md section 7)

* **Fresh crate, rules-correct.** The old `mtg-bot/rust` is reference only. Where the Python
  engine and the Comprehensive Rules disagree, the CR wins and the difference is written down.
  The Python engine is an imperfect oracle, not a spec.
* **Every choice is an action.** Resolution is resumable: an effect that needs a choice (target,
  mode, X, may, sacrifice, search, discard, order of triggers, damage assignment) suspends, and
  the choice comes back through `step()`. The Python engine has about 400 choice call sites of
  37 kinds; its search sees only 11.
* **Cards are data.** No per-card or per-class bridge. Unknown tags are hard errors; a card is
  supported only when Rust claims every part of it. No silent drops.
* **The game loop lives in Rust.** Priority, steps, SBAs and combat all run in Rust.
* **Tests are Rust tests.** Rules tests with CR expectations (from the old parity-gap catalogue),
  random-game fuzzing for panics and invariants, and a differential harness that drives the
  Python engine with the Rust engine's recorded choices.

### 3.2 Card IR

In mtg-bot: a generic encoder from the parser's frozen dataclasses to JSON (`$t` class tags,
sparse fields; the cube is 0.5 MB) plus a schema dump that generates the Rust `serde` types.
Before freezing IR v1, the string-keyed soft spots are cleaned up (card_ir_survey.md 2.3).
The 193 per-card flags stay a flat struct. (Milestone M3.)

### 3.3 Stages (card_ir_survey.md section 7)

Greedy order: port the card needing the fewest new features next. Feature = primitive class,
flag, keyword or trigger event; 759 in total.

| Stage | Content | Features | Cube cards |
|---|---|---:|---:|
| 0 | Engine core: state, turns, priority, stack, resumable resolution, mana and casting, SBAs, combat + basic keywords, zone moves, core events, targeting | - | basics, vanilla |
| 1 | lands, cantrips, counterspells, burn, simple tutors | 68 | 137 (25%) |
| 2 | common effect combinators, tokens, equipment, initiative/monarch, transform | 184 | 273 (50%) |
| 2b | enough of Stage 3 to reach 360 cards (a full 4v4 draft) | ~300 | 360 (66%) |
| 3 | layers 4/6/7 statics, alternative costs, planeswalkers, copies, delayed triggers | 446 | 437 (80%) |
| 4 | single-card tail, replacement effects, lock pieces, vehicles | 759 | 546 (100%) |

Self-play always uses only supported cards. Size: about 45-50k lines of Python semantics,
roughly 50-70k lines of Rust.

### 3.4 The `mtg` SearchGame

Two players. Actions are decision-relative slots under a fixed u16 cap. Hidden information: the
opponent's hand and library and both libraries' order; in a team draft, partial knowledge of the
opponent's pool: all of it but their first picks, one per pack (2026-10-25), so their deck and
sideboard are sampled from it (best-of-three, M8b part b: the unseen first picks from a prior,
the deck consistent with what the viewer has seen; best-of-one keeps open decklists). The episode is a best-of-three match (2026-10-25, M8 phase 2) with
the play-or-draw choice and sideboarding between games. Shuffles, searches and random discards
are chance events. Fixed-width `encode`
for a start; real strength needs a network that reads the board card by card (section 5).

## 4. Order of work

Rules core (Stage 0), then `mtg` self-play on random decks from supported cards (Stage 1), then
`team_draft` 2v2 on the supported cards with the deferred-result hook, then coverage to 360+
cards and 4v4 PowerLSV, then best-of-3 with sideboarding.

## 5. zero-core work this needs

* **Deferred results**: a game whose terminal result comes from a separate evaluation step (the
  matches), with samples held until the result arrives. Designed in 5.1 (M6 part 2), with the
  co-training of the draft and play networks in one run.
* A set/transformer encoder network: done in M5b (zero-core arch `tokens`, `net.TokenNet`, its
  docs/az.md 10; MTG's object layout `mtgz/az/layout_v5.json` since ENGINE.md 60, v4 since M8a, v3 before). Also for `team_draft`
  (`layout_draft_v2.json`, 2.3.5), with one addition in part 2: a segment's slots score the action of
  their card's identity (`id_actions`).
* Remote (Mac) workers: zero-core step 2, already planned.

### 5.1 Deferred results and co-training (M6 part 2 design, 2026-10-27)

Generic: nothing in the core names MTG. A **primary** game (`team_draft`) whose episodes end at a
deferred terminal, a **resolver** game (`mtg`) whose episodes produce the result, one network
each, in one run. Single-game runs never touch the new paths.

**The `SearchGame` hook** (defaults keep every game as it is):

```rust
fn deferred(&self) -> bool { false }                 // over (to_move None) but the result comes from outside
fn deferred_payload(&self) -> String { String::new() } // JSON: {"episodes": [<resolver spec JSON>, ...], ...}
fn resolve(&mut self, results: &str) -> Result<(), String> { Err(..) } // the episodes' results, in order
fn team_size(&self) -> usize { 1 }                     // seats per team: result() = team outcome / team_size
```

`team_draft`'s payload lists its matches as `mtg` specs (2.3.6: decks, sideboards, first picks,
what each player knows elsewhere, the match seed); `resolve` takes
`[{"result": [r0, r1], "scores": [...]}, ...]` in the same order.

**Search** (`tree.rs`, `mcts.py`, parity): a state with `to_move() == None && deferred()` is a
leaf evaluated by the network: the leaf is the tree's viewer's `encode`, with zero legal actions
(the protocol allows an empty option segment for such rows; the evaluator returns value and
margin, no priors); the value is stored on the node (as an expanded node's `vec`) and backed up
on every later visit; `result()` is never called there. `team_size() = T`: the backup utility is
`T x win[decider]` (+ the margin term), so Q stays in [0, 1] and `c_puct`, `cq_c_scale` keep their
meaning. Parity tests on a toy team game with a deferred terminal.

**Driver** (`driver.rs`, `worker.rs`, bindings):

* A game reaching a deferred terminal is **parked** with its records and root-search values
  (`rq`); its slot starts the next game (rolling) or the next queued setup. `take_deferred()` ->
  `[(gid, payload)]`; `resolve(gid, results_json)` calls the game's `resolve`, then emits its
  samples exactly as `finish` does today (`z` from `result()`, `q` from `rq`, `sc` from
  `margin()`) and its result row. `pending()` counts parked games. Rolling quotas count resolved
  games. Parked records are float16 in memory (~5 MB per 4v4 event).
* **Queued setups**: `enqueue(tag, spec_json)` makes the next new game of a free slot use that spec
  (parsed per game) instead of the driver's; `queue_only = True` leaves slots idle when the queue
  is empty; result rows carry the `tag`. The seats are the driver's (self-play: both the play
  network).
* Golden digests (toy, Glass Road self-play records) unchanged: no game defines `deferred`, no
  driver enqueues.

**The run** (`zero.run`; settings with defaults that keep today's loop): `resolver` (''), the
resolver's settings `resolver_cfg` (its game, spec, network, search and evaluation settings, as a
nested dict saved in config.json), `resolver_init` (a checkpoint to start the play network from,
or ''), `resolver_conc` (matches in flight), `pending_max` (backpressure). With a resolver:

* **Directories**: the primary at the run root as today (`models/`, `data/`, `elo/`,
  `metrics.jsonl`, `progress.json`: the dashboards and tools work unchanged); the resolver in
  `<run>/resolver/` with the same layout, iteration numbers shared. Checkpoints, optimizer states
  and windows per net.
* **Iteration `i`**: two rolling drivers in the run process, each driven on its own thread
  (`infer.drive` releases the GIL in `next_batch`): the draft driver (`team_draft`, draft net
  `i-1`, recording) and the match driver (`mtg`, play net `i-1`, recording, `queue_only`). A
  coordinator moves each deferred event's matches into the match driver's queue (tag = event,
  match), collects the results by tag and resolves the event when all of its matches are in.
  The draft samples go to `data/iter_i/`, the match samples to `resolver/data/iter_i/`. The
  phase ends when `games` **events** have been resolved in it; events still drafting or waiting
  for matches carry over in the drivers' memory (rolling; a new net is a new search epoch for
  both).
* **Training**: the draft net on its window, then the play net on its own (settings per net);
  **the non-finite guard for both** (shards on write and load, every step, checkpoints and
  optimizer states; `NonFinite` names the net; quarantined shards in `<run>/debug/` and
  `<run>/resolver/debug/`).
* **Evaluation**: the play net as today (the `mtg` evaluation spec, the yardstick, random, Elo
  between play checkpoints) into `resolver/metrics.jsonl`; the draft net (2.3.8): events against
  `consensus` (the anchor), `random` and earlier draft checkpoints, team seats alternating
  between the two agents (`team_size` tells the core which seats are a team), their matches
  played through a second match driver: the heuristic bot every `eval_every` iterations, the
  play net every `draft_eval_net_every`; Elo per net (`elo/`, `resolver/elo/`).
* **progress.json**: `{iter, phase, events_resolved, target, drafting, pending_events,
  matches_queued, matches_in_flight, matches_done}`.
* **Resume**: as today, per iteration: interrupted before both checkpoints, the iteration is
  replayed from its start (both data directories cleared; events and matches in flight
  dropped; matches already played for a dropped event are play data and stay only if their
  iteration completes); interrupted after them, the evaluations finish. The supervisor, PAUSE,
  STOP, kill and fork work on the one process; `fork_run` copies both nets.
* **Bootstrap**: iteration 0 = a fresh draft net and a fresh play net or `resolver_init`.

**Unchanged for single-game runs**: `resolver = ''` is today's loop line for line; the core's
pytest, `smoke_all` (Glass Road, Caverna, Kingdom Builder, MTG smoke runs) and the golden
digests stay green; `checkpoint_compat` for an mtg checkpoint.

**Built** in part 2 (zero-core branch `feat/deferred-cotrain`, its docs/search.md 1.1, 2.8-2.9,
3.2, 5.1 and docs/az.md 11; pinned here by branch `m6-corepin`, ENGINE.md 43), with these
changes to the above (ENGINE.md 43.3 has why): `deferred_payload()` returns `Result<String,
String>`; the core never parses a payload (the run's game package turns it into resolver specs
and the results back: `GamePackage.deferred`, default the payload's `"episodes"` list and
`[{"result", "scores"}, ...]`), so `team_draft`'s part-1 payload (`"matches"`) needs part 3's
mapping to `mtg` specs; `pending_max` counts resolver episodes queued or playing (0 = 2 x
`resolver_conc`); an iteration resolves exactly `games` events; the draft net's play-net
evaluation (`eval_yard_net`) stays out of its Elo fit; one player count per game; `eval_remote`
is refused with a resolver.

## 6. Not doing

No imitation of human picks; no human-derived reward or deck scorer; no Python-to-Rust parity
"flip" campaign; no work on the EoE lineage; no reuse of the old bridge or crate beyond ideas
and edge cases.

## 7. Milestones (stop for the user's go-ahead after each)

| # | Milestone | Status |
|---|---|---|
| M1 | Human pick data + human pick strength (yardsticks only) | done (branch m1-draft-data) |
| M3 | Card IR v1 in mtg-bot + generated Rust types | in progress |
| M4 | Rust Stage 0: full games between vanilla/basic decks, every choice an action, fuzzed | next |
| M5 | Stage 1 cards + `mtg` SearchGame on zero-core + play self-play on random supported-card decks + differential harness | M5a done (branch m5a-zero): `mtg` on zero-core with 191 cards, fixed-width encoding, decks, bots, first self-play run (ENGINE.md 21) |
| M5b | A network that reads the board card by card (in zero-core), replacing M5a's fixed-width encoding | done (branch m5b-run2): zero-core arch `tokens` (a transformer over the encoding's object slots), stable card identities (layout v2), minor decisions, eval specs, cheaper Elo; runs/mtg2 (tokens, 5 iterations) vs runs/mtg2c (MLP control, 10): ENGINE.md 22 |
| M6 | Team cube drafting end to end (decisions of 2026-10-27, 2.3): `team_draft` (4v4 PowerLSV, 2v2 for tests) with learned deckbuilding, the deferred-result hook and co-training in zero-core (5.1), the yardsticks; parts in 7.1 | part 1 (branch m6-team-draft): the design (2.3, 5.1, 7.1) and the `team_draft` game (ENGINE.md 41): 1v1-4v4 events of the 541-card cube, picks hidden within a pick round, learned deckbuilding (50 decisions per seat), the information model (a seat knows its views, its team's after the draft: the first-picks rule), `determinize`, keys with observer masking, `force_chance` for openings, layout `draft_v1` (14,488 floats), the deferred terminal (`matches`, `resolve`; the result refused until then), the `consensus` drafter, heuristic-played matches for tests; registered next to `mtg`. Forty-card decks (branch m6-deck40, the user's decision of 2026-10-27): a deck built from a pool is exactly 40 cards, in `team_draft`'s deckbuilding (the rest of the pool forced out once the deck holds 40) and in the matches' sideboarding (`PASS` only at 40; a spec decklist of tests keeps its size); layouts v4 and `draft_v1` unchanged (ENGINE.md 42). Part 2 (zero-core `feat/deferred-cotrain`, pinned by branch m6-corepin): the deferred hook (`deferred`, `deferred_payload`, `resolve`, `team_size`; the search's deferred leaf; the driver's parking, `resolve`, queued setups) and co-training in zero-core (two networks in one run, `<run>/resolver/`), `team_draft`'s hooks (ENGINE.md 43). Part 3 (branch m6-part3, zero-core `feat/m6-part3`): team drafting end to end: drafted `mtg` matches, the deferred glue, actions by identity, deckbuilding at half a pick's simulations, the co-training presets, the draft yardsticks (the human-pick agreement), the search smoke's `team_draft` specs, the dashboard for co-training runs, CPU and GPU smoke runs (ENGINE.md 45). Deckbuilding as picks (branch m6-deckpick, the user's decision of 2026-10-27 after the smokes' collapse): each decision adds any pool card not in the deck (scored by its identity) or `DONE` from 22 pool cards on, a deck one state whatever the order, layout `draft_v2` (14,492 floats), temperature through deckbuilding (`temp_moves` 1000); zero-core unchanged (ENGINE.md 47) |
| M7 | Coverage to 360+ cards, 4v4 PowerLSV team drafts; then best-of-3 + sideboarding; Stages 3-4 | M7a threats-first coverage (branch m7a-threats): 360 cards, 113 creatures (ENGINE.md 23). M7b part 1 planeswalkers (branch m7b-walkers): 378 cards, 18 of the 20 planeswalkers, attacking planeswalkers, emblems (ENGINE.md 24). M7b part 2 faces (branch m7b-faces): 394 cards, transforming and modal double-faced cards, Adventures, Sagas, day and night, a split card (ENGINE.md 25). M7b part 3a copies (branch m7b-copies): 410 cards, copy effects, token copies, copies of spells, entering as a copy, squad, offspring, replicate, spree, bestow, prepare (ENGINE.md 26). M7b part 3b the stack (branch m7b-stack): 438 cards, 155 creatures, spells and abilities on the stack as targets, "becomes the target", ward, improvise, the initiative and Undercity, abilities activated from graveyards, storm, mobilize; the total cost of 601.2f and reductions on alternative costs fixed (ENGINE.md 27); the M7b card batch ends. M7c tail part 1 (branch m7c-tail1): 467 cards, 168 creatures: mana abilities with a mana cost or a choice (with priority), exhaust, spending restrictions, converge, a painted colour, incubate, turn skipping, granted leave triggers (earthbend, Serra Paragon), a target linked to another's controller (ENGINE.md 28); Chromatic Star blocked by an IR defect, Memory Jar and Headliner Scarlett by face-down exile, Rain of Filth by a granted mana ability. M7c tail part 2 (branch m7c-tail2): 491 cards, 184 creatures: the cards needing two features: cascade, miracle, warp, boast, ascend, airbend and waterbend, harness, teamwork, additional combat phases, Yawgmoth's Will, X in activation costs and "X targets", X life, "triggers only once each turn" (ENGINE.md 29); Forth Eorlingas! and Green Sun's Zenith blocked by IR defects, Abhorrent Oculus by face-down permanents, Shelldock Isle by face-down exile. M7c tail part 3 (branch m7c-tail3): 524 cards, 201 creatures: the cards needing three or more features: face-down exile (a hidden exile zone: Headliner Scarlett, Memory Jar, Shelldock Isle), splice, kicker on permanents (multikicker, kicker {X}), "put into a graveyard from anywhere", infect, annihilator, draw replacements, reflexive "you may" triggers, a player's protection, reanimating Auras, saddle, fading, graveyard triggers, X life removal (ENGINE.md 30); 12 still blocked (face-down permanents, Class levels, reconfigure, plot, emerge, exert, Citadel, Dauthi, Nadu, Urza, Peacekeeper, Gemstone Caverns), Wizard's Rockets by an IR defect. M7d (branch m7d-last): 537 cards, 208 creatures: the last 13 cards needing subsystems: face-down permanents and manifest dread, plot and special actions, an opening-hand action, shadow and void counters, reconfigure, Class levels, a granted target trigger limited per creature, a chosen card name and its taxes, a mana ability that taps another permanent, exert and haste mana, emerge, a top card known and cast for life, a granted sacrifice mana ability used with the land's own (ENGINE.md 31); the 9 cards still blocked are IR defects. M7d's IR fixes (branch m7d-ir): the IR of mtg-bot feature/ir-fixes-mtgzero 8ea9fcca fixes them: 546 cards, the whole cube, 209 creatures: reflexive triggers with an intervening "if", "this turn" triggered abilities, a spell shuffling itself into its library, mana abilities with {X} (ENGINE.md 32) M7e part 1 (branch m7e-rules): the documented rules shortcuts removed, tracked in docs/shortcuts.md: the monarch's and Okoye's triggers on the stack, "one or more" triggers once per event, the order of replacement effects chosen by the controller (616.1), Mox Diamond however it enters, entering with counters, Metamorph not copying what enters with it, a granted escape or retrace with a card's own additional costs, the permission a graveyard card is cast with chosen (Paragon, Lurrus, flashback, Yawgmoth's Will), the Citadel's faces, last known information of a damage source, saddle and teamwork, turning face up after losing abilities, Necromancy's flash permission, exact converge, Equipment timestamps, granted triggers; two decision kinds (ENGINE.md 33); the payment model is part 2's. M7e part 2 (branch m7e-pay): the payment model's shortcuts removed (docs/shortcuts.md): the player chooses which pool mana pays (PayPool), mana abilities with a mana cost or a sacrifice of another permanent while paying any cost, Pentad Prism once per counter, a tap and a sacrifice of one land in one payment whatever the tap's condition, mana abilities activated before the costs are paid (a Lotus Petal delved or exiled for escape, X life after a painland's damage); one decision kind (ENGINE.md 34) |
| M8 | Matches and sideboarding (decisions of 2026-10-25, section 0): a best-of-three match as the `mtg` episode, sideboarding, the opponent's pool known but their first picks, layout v4, a new run | M8a, phase 1 (branch m8a-companion): a sideboard per player (cards outside the game, hidden but a revealed companion), the play-or-draw choice (CR 103.1; the chooser a spec parameter), companions (702.139: revealed before the hands, the {3} special action) with their deck conditions in the IR (mtg-bot feature/companion-ir), self-play decks with sideboards and companions, layout v4 started (ENGINE.md 35). M8b part a (branch m8b-match): the `mtg` episode a match: `"format": "bo1"` (the game of before) or `"bo3"` (two wins or three games, drawn games count, a match can be drawn; the next game's chooser the loser, after a draw the previous chooser, CR 103.1), sideboarding between games (two decision kinds over the pool list in increasing order: every legal deck of 40-60 cards reachable once; exactly 40 since ENGINE.md 42), seeded 45-card pools with three first picks and a heuristic deckbuilder, the heuristic keeps its deck, layout v4's match block, pool list and two bags, preset `mtg-4`; open decklists kept, with the list of what part b (the hidden pool) changes (ENGINE.md 36). M8b part b (branch m8b-hidden): the hidden pool in best-of-three: `determinize` samples the opponent's unseen first picks (a colour-weighted prior over the cards known to be elsewhere) and their deck and sideboard within the pool, consistent with the public sizes, what the viewer has seen this game and before, its clouds and a revealed companion; the first sideboarder's deck resampled for the second; the companion question asked of every player; the bags read only what the viewer knows; generated pools disjoint (singleton cube); best-of-one keeps open decklists; `temp_moves` kept at 60 (ENGINE.md 36.11-36.12). M8d part 1 (the cube's official rulings as engine tests: 1,607 fetched and triaged, three engine faults fixed; ENGINE.md 37). M8d part 2 (branch m8d-interact): interaction confidence: 77 tests of the riskiest rulings left and of the interaction matrix's cells (`docs/interactions.md`: 16 mechanics, every reachable pair tested or n/a but two), a combo-dense fuzz mode (`FUZZ_POOL=interactions`); seven engine faults found and fixed (exile-until one card at a time, combat damage one dealt-damage event per recipient, a split card with two graveyard permissions, Bolas's Citadel's life kept for additional mana costs, Containment Priest and a card entering as a copy, an instant or sorcery card can't enter the battlefield, a Lotus Petal exiled by Yawgmoth's Will as a graveyard exile cost) (ENGINE.md 38). M8d part 3 (branch m8d-rulings2): the rulings triage narrowed (990 untested class-a texts decided: 181 already tested, 214 reclassified b or c, 595 to test) and 122 tests of the replacement, copies, stack, triggers, protection, dfc and walkers rulings and of the matrix's last two cells; ten engine faults fixed (an attached reconfigure permanent's creature types, an Aura entering without being cast, CDAs in every zone, Tezzeret's emblem keeping subtypes, Bolas's Citadel's new top card unseen mid-cast, a reflexive trigger per token, last known power and saddled, a new Nadu's triggers, Bilbo casting an Adventure); 913 rulings (726 distinct) tested, 251 distinct texts left in zones, combat, mana and other (ENGINE.md 39). M8d part 4 (branch m8d-rulings3): the last 251 distinct texts (zones, combat, mana, other) decided: 8 already tested, 1 reclassified, 242 tested by 120 new tests; eight engine faults fixed (Lurrus's and Serra Paragon's mana value limit with X, alternative costs with a permission to cast from exile or a graveyard, escape exiling the cards its own costs discard or sacrifice, a card's two flashback costs, a latent mana ability for Squandered Resources, either face for casts during a resolution, Thieving Skydiver attaching Lion Sash, Gut's "another" from the IR); every class-a ruling tested: 1,225 (976 distinct), none deferred (ENGINE.md 40) |

(The old M2, a draft game scored by a human-derived deck evaluator, was dropped on 2026-10-21.)

### 7.1 M6 parts (a stop for the user after each)

| Part | What | Stop | Status |
|---|---|---|---|
| 1 | The design (2.3, 5.1); the `team_draft` game in Rust (`engine/src/az/draft*.rs`, registered next to `mtg`): 4v4 and 2v2, the packs, picks, the information model, learned deckbuilding, `determinize`, `encode` and `layout_draft_v1.json`, keys and `force_chance`, the deferred terminal, the bots `random` and `consensus`, a test-only utility that resolves an event with heuristic-played matches; tests and measurements (ENGINE.md 41) | the user approves or amends the design | done (branch m6-team-draft) |
| 2 | zero-core: the deferred hook (search leaf, driver parking and `resolve`, queued setups, `team_size`), the co-training loop (two networks, directories, windows, the non-finite guard for both, progress, resume, evaluation and Elo of both), a toy team game with a deferred terminal for the core's tests, parity, `smoke_all` green for Glass Road, Caverna, Kingdom Builder and MTG; then the pin in mtg-zero | the user reviews the core change | done (zero-core `feat/deferred-cotrain`; the pin: branch m6-corepin, ENGINE.md 43) |
| 3 | Integration: `mtg` matches from drafts (spec keys `pN_first_picks`, `pN_elsewhere`; digests unchanged), `TokenNet` actions by identity (`id_actions`), the co-training presets (a 2v2 smoke, the 4v4 run), the draft yardsticks (draft Elo, `consensus` and `random` teams, held-out human-pick agreement), the search smoke for `team_draft`, a smoke run | the user's go-ahead for the first run | done (branch m6-part3, zero-core `feat/m6-part3`; ENGINE.md 45): drafted `mtg` specs (`pN_first_picks`, `pN_elsewhere`, `seed`; digests 12642107250032a7 unchanged), the glue `mtgz/az/drafted.py`, `TokenNet`'s `id_actions`, `SearchGame::sims_divisor` (deckbuilding at 32 / 8), the presets `team_draft-smoke`, `team_draft-gpu-smoke`, `team_draft-4v4`, the human-pick yardstick (`GamePackage.evals`), the search smoke's `team_draft` specs, the dashboard for co-training runs, the CPU and GPU smoke runs |
| run | The first co-training run (4v4 PowerLSV) | | |


## 8. Side project: the Legacy Izzet Delver mirror (user, 2026-10-28)

AlphaZero self-play on one constructed matchup, the **Legacy Izzet Delver mirror**: both seats play
one pinned 75, "Izzet Delver" by i_b_TRUE (Legacy Challenge 32, 2026-10-23, 1st place 8-1, MTGO;
https://www.mtggoldfish.com/deck/8016541, checked in as `data/decks/izzet_delver_8016541.json`
next to its MTGO export). It lives in this repository (the `mtg` game, the same engine and
network code), its runs under `runs/delver1`, apart from the cube's work.

* **Run 1: best-of-one, maindeck only** (the pinned 60 against itself, no sideboards; the London
  mulligan, the play-or-draw choice, a draw after 60 turns). Run 2: best-of-three with
  sideboarding (the user's decisions of 2026-11-11, ENGINE.md 120: each pool exactly the 75, every
  deck after sideboarding exactly 60 of it, no free basic lands; game 1 the mains with open
  decklists, each later game's 60 hidden within the public 75 and dealt by the search from a prior
  conditioned on what it saw; the deck target and its tilt predict it). Since 2026-11-12 (the
  user's decision, ENGINE.md 130) only the post-sideboard games are played and trained: every match
  starts at the sideboarding before game 2, game 1's result drawn (each seat 1/2) - with both 75s
  public and game 1 always the mains it tells nothing about the decks, and the network had
  plateaued at best-of-one play.
* **Cards outside the cube** come from mtg-bot's parser like the cube's (its pool `legacy`), in a
  separate IR file (`data/cards/legacy.ir.json`) and a separate card table (`CardDb::constructed`):
  nothing of the cube (its generators, pools, team draft, fuzz pool, behaviour digests) sees them.
  Their identities are appended in the cube's free range (546..767), so layout v4 is unchanged and
  a network can read both worlds. D1 ports the two maindeck cards (Murktide Regent, Prismari Charm);
  the five sideboard cards outside the cube came with D3 (ENGINE.md 122).
* **Open decklists**: both players know both 75s (best-of-one shows only the 60s in play);
  hidden are the hands, library order and face-down cards (`determinize` deals the opponent's
  unseen cards from their 60 minus what the viewer has seen).
* Yardsticks: the M7c heuristic playing the same deck (the Elo anchor), random, Elo between
  iterations. Preset `delver-mirror` (mtg-3's settings, ENGINE.md 54.6 for the measured cost).

| # | Milestone | Status |
|---|---|---|
| D1 | The deck, the two maindeck cards (full oracle fidelity, rulings as tests), constructed best-of-one (CR 100.2a), the preset and its measurements, gates, docs | done (branch delver-d1, mtg-bot feature/legacy-delver-ir; ENGINE.md 54) |
| D2 | The run `runs/delver1` | the user's go-ahead |
| D3 | Best-of-three with constructed sideboarding; the five sideboard cards | sideboarding, the hidden 60s, the deck target and tilt (branch delver-bo3, ENGINE.md 120); one episode per game, the label each game's outcome (branch bo3-game-episodes, ENGINE.md 121); the five sideboard cards (branch delver-sb-cards, ENGINE.md 122); integrated with presets `delver-mirror-bo3` and `delver-bo3-smoke` on the full 75, one episode per game (branch delver-bo3-int, ENGINE.md 129): done; post-sideboard games only (`"start_game": 2` in both presets) and the keep-its-deck yardstick `mtgz.az.keep_h2h` (branch bo3-postboard, ENGINE.md 130); a world's observer in the games it starts, the yardstick's informed arm (`keep_known`, its default) and the private-key fuzz check (branch fix/bo3-hidden, ENGINE.md 141; game 3's use of game 2's reveals awaits a decision, 141.4) |
| D4 | Real MTGO games: the engine builds the position the MTGO adapter describes (spec `build`, `describe`, `mtgz.az.build`) | engine side built (branch mtgo-build, ported to layout v7 on mtgo-build-main; ENGINE.md 95); the adapter next |

## 9. Sealed deckbuilding: Edge of Eternities first (user, 2026-11-07)

**Goal (user):** a tool that builds the best deck from a sealed pool you give it, and that might
help "solve" new sealed formats faster. Practise first on an older set with human data as the
yardstick: **Edge of Eternities** (cube sealed is not a real format). **Pure self-play still
holds** (section 0): 17lands data measures, never trains. **Best-of-one first**, best-of-three with
sideboarding later. Star Trek (released 2026-11-13; it shares Station and a differently-named-lands
count with EoE) is the likely second set: decks and card ratings made before its human data exists,
scored as the data arrives.

**Method (agreed 2026-11-07): AlphaZero plays; deckbuilding is not a search tree.** Building is one
decision with no opponent reply and one noisy match result per game; as a sequence of card picks
inside AlphaZero it collapsed twice (team draft, ENGINE.md 45.10, 47). The play network stays
AlphaZero; deckbuilding is optimisation of a learned deck evaluator:

1. **A play network for any EoE limited deck**: self-play over decks from generated sealed pools
   (EoE play-booster collation), built by a randomised builder (colours, splash, land count,
   curve) so it plays good and mediocre decks.
2. **Credit per card**: drawn vs not drawn within a deck is a free randomised experiment; the play
   network's value just before and after a draw is a low-variance version of it.
3. **A deck evaluator**: a set network over card embeddings predicting deck A vs deck B, trained on
   every self-play game (it pools the evidence of all pools). The play network's value before the
   opening hand already sees both decklists (open decklists): a crude evaluator for free.
4. **Search, then verify**: every colour pair and splash, local card swaps on the evaluator, the
   best few raced in paired games (same opponents, same shuffles), losers dropped early.
5. **The loop**: the field is our own builder's decks from other pools; better play, relabel,
   repeat. Optionally a fast pool -> deck network distilled from the search.

**Yardsticks (never training):** the same play network piloting our build and the human build of
the same 17lands pool; the bot's card ratings against 17lands' drawn-card win rates; the heuristic
builder.

**Milestones** (a stop for the user after each): S1 the set's cards in the engine (ENGINE.md 99:
four parallel lanes, then the cross-lane cards and one IR-fix batch); S2 sealed pools (collation),
a heuristic builder, a best-of-one sealed preset, the 17lands yardstick pools; S3 the play
network; S4 the deck evaluator and the builder; S5 the comparison with human builds.

**S1 status (2026-11-08, main ab364a8):** 258 of the set's 320 cards supported (ENGINE.md 99: four
lanes, the cross-lane pass, the mtg-bot IR-fix batch); 62 blocked: 23 by IR defects still open
(docs/ir_defects.md; `lower::IR_DEFECTS`), a few by declined subsystems (phasing, controlling
another player's turn, targets among exiled cards), the rest by single-card features, mostly rares.
Encoding gaps the EoE network's layout must close (S3): void, "cast for its warp cost", life gained
this turn (the amount). The IR comes from mtg-bot branch `feature/eoe-ir-fixes` (unmerged there).

**S2 data (2026-11-08, branch `eoe-s2-data`; docs/sealed_data.md):** the 17lands yardstick
(`data/sealed/eoe_17lands_sealed.json.gz`, `mtgz.sealed.seventeen_lands`: 9,765 Premier and 903
Traditional Sealed pools with every build and game; a pool is six Play Boosters' 78 nonbasic cards,
basics free and never counted; 8% of them fully supported at 9cdda51) and a seeded sealed-pool
generator with two collations (`mtgz.sealed.collation.generate(seed, collation=...)`, recorded in the
pool's metadata; splitmix64 so a Rust port reproduces it): `paper`, Wizards' published Play Booster
(land slot, booster-fun printings, 14% Stellar Sights, optional prerelease promo), and `arena`, MTG
Arena's boosters (13 cards, no booster-fun weighting, 15.2% Stellar Sights, colour-balanced print
runs: every colour one or two commons, no repeated card, the uncommons spread), which reproduces
Arena's pools and packs including their colour depth (paper's spreads 1.5-2x wider). Paradox Haze is
skipped in both. **Decision (user, 2026-11-08):** inferring how the game generates packs from 17lands'
data is environment modelling, not human play, and is allowed (the `arena` collation); 17lands stays a
yardstick for everything humans do.

**S2 status (2026-11-09, branch `eoe-s2-pools`; ENGINE.md 101):** the collations in Rust, bit-identical
to the Python reference (2,006 seeds per collation compared slot by slot); a randomised builder with
no human data (land count 16-18, colour pair by a softmax over pair scores, sometimes mono, ~25%
splashes only when a fixer makes the splash castable, a random curve tilt; always 40 cards, the rest
of the pool the sideboard); the `mtg` spec's `"sealed"` key (two generated or given pools per game
from its seed, built, best-of-one on the EoE table with open decklists; an evaluation set; a pool
holding an unsupported card fails loudly); the 17lands pools in engine terms (93.7% of Premier
pools fully supported on this base, 99.1% once The Dominion Bracelet merges) and a helper that
makes a spec playing a pool's human build or our build of it; `FUZZ_POOL=sealed` (20,000 seeds: three
find engine bugs, a payment panic and two loops that don't end, ENGINE.md 101.7). Next: hidden
decklists (the encoding owner's; ENGINE.md 101.5 lists what the deal's prior needs), then S3.

**Hidden decklists (2026-11-09, branch `eoe-hidden-decks`; docs/ENGINE.md 102):** the spec key
`"hidden_decklists"` (best-of-one) hides each deck from the other player: `determinize` deals the opponent's whole
unseen deck from a prior conditioned on what the viewer has seen (a `DeckPrior` per seat: a stub over the set's
table until S2's sealed builder plugs in), and no encoding shows an unseen decklist (checked by the public-state
gate, `tests/hidden.rs` and `FUZZ_HIDDEN_DECKS=1`). The deck reader's target (`aux` `deck`, the opponent's unseen
cards) and its declared inputs (`mtgz/az/deck_reader_v6.json`) are in place for zero-core's reader.

**S4 verify / S5 yardstick tool (2026-11-09, branch `eoe-paired`; ENGINE.md 104):** paired deck
comparison, `python -m mtgz.sealed.compare`: candidate decks play the same games against a field (a
fixed deck or our builder's decks from generated pools) with one pilot (random, the heuristic, or a
network checkpoint as zero.h2h plays it): one seed, opponent, seat and chooser per game for every
candidate, the decks laid out slot by slot so the setup shuffle maps their slots alike (the sealed
spec's `"order": "given"`, digests unchanged), the pilot's streams shared; paired differences with
their intervals; racing by pairwise GSPRT against every survivor (ENGINE.md 73's test, alpha / (N - 1));
the 17lands mode (a human build against our builds of its pool, a yardstick only). The heuristic's
noise and what it means for S4: ENGINE.md 104.5.

**Yardsticks on EoE (2026-11-09, branch `eoe-bot`; ENGINE.md 103):** the heuristic reads station,
warp, void and Landers (general rules; `Heuristic::m7c` keeps the old policy): 99.4% / 99.8% against
random on random / two-colour EoE decks, at most 0.1% turn-limit draws, 57% against the M7c policy; the
cube's numbers unchanged (97.8% against random). A run's evaluation can play these baselines on EoE
once S2's `"sealed"` spec merges (and 103.6's payment panic is fixed).

**The EoE network's input and run setup (2026-11-10, branch `eoe-net`; ENGINE.md 105):** EoE cards have identities
of their own (a per-card-table space: the set's 321 cards in set order, then its 9 token kinds; every other table
keeps the cube's), so EoE sealed is the zero-core game `mtg_eoe` with the layout `eoe` (layout v6's shape; the
encoding guard refuses a cube or Delver network on it and the reverse). The deck reader is wired (its inputs narrowed
to the EoE identities: 3,169 floats), the zero-core pin is `feat/aux-widen` 477a026, and the presets `eoe-smoke`
(CPU) and `eoe-1` (GPU, 128 x 4) train the deck target with its reader; the smoke ran end to end (the reader 3.68
nats per card after 4 iterations, against 4.47 for the static composition and 6.93 uniform). Left before the first
run: the deck tilt in the search, `eoe-1`'s throughput on the GPU (ENGINE.md 105.8).

**The deck tilt (2026-11-10, branch `eoe-tilt`; ENGINE.md 106):** the deck prediction is now a head, an input and the
search's deal, as the hand's belief is: the root's prediction of the opponent's unseen cards weighs the K cached decks
of the sealed prior by likelihood ratio (69's per-card weights against the K decks' own composition, tempered to at least
16 effective decks of 32), and the hand's tilt deals the chosen deck's hand. zero-core `feat/deck-tilt` adds per-target
tilts (`selfplay_belief_tilts` / `eval_belief_tilts` = `{"deck": alpha}`); `eoe-1` deals at 1 in self-play and
evaluation (a first value, to be A/B'd). Left before the first run: `eoe-1`'s throughput on the GPU, the zero-core pin on
GitHub (ENGINE.md 106.7).

**Status 2026-11-10 (gates engine, encoding and optin-core passed on d1c2edc):** S1 complete: all 320 cards of
the set's table (Paradox Haze excluded by the user), and the faithfulness audit's workstreams done (A0, A, B-B6, C,
C2, D, D2, E, F7; B6's narrower cost-order cases are a todo). S2 complete: the collations, the randomised builder,
the `"sealed"` spec and the 17lands yardstick pools (ENGINE.md 101), the paired deck comparison (104). S3 built:
hidden decklists (102), the game `mtg_eoe` with its own identities, the deck reader and the presets `eoe-smoke` /
`eoe-1` (105), the deck tilt (106), the heuristic yardstick on EoE (103). Verified on the integrated commit: the
full suite (2,232 passed), 20k fuzz of the default, EoE, EoE with hidden decklists, sealed and sealed with the deck
tilt (0 aborted). zero-core pin `feat/deck-tilt` 193ee15. Next: `eoe-1`'s throughput on the GPU, then the first
run (the user's go-ahead).

**The mixed field (2026-11-10, branch `eoe-field`; ENGINE.md 107.1):** the user's decisions of 2026-11-10 - best-of-one only;
run 1 trains play on a mixed field; run 2 brings deck choice into self-play (each player picks its deck among builder
candidates by the network's value); success measured as the picked build against a random build of the same pool, our build
against the human build of the same pool, both against a field of 17lands human decks (a yardstick only). Built for run 1:
the builder's **best guess** (every random choice at its most likely value: 17 lands, the strongest pair, no splash, no curve
tilt, the spells greedy by weight; deterministic per pool), the sealed spec's `"best_share"` (per game and seat the best guess
with that probability, else an exploratory build; `eoe-smoke` and `eoe-1` at 0.5), the hidden-decklist prior sampling the same
mixture, and the **game log** (every finished `mtg_eoe` game's two decks, their modes and the result in `<run>/games/`,
`python -m mtgz.sealed.games RUN --check`; no zero-core change). Next: deck choice by value (107.2).

**The deck choice by value (2026-11-10, branch `eoe-field`; ENGINE.md 107.2):** for run 2, the sealed spec's
`"deck_choice": {"k": 32, "explore": 0.1}`: each seat's K candidate builds of its pool (the best guess and 31 randomised
builds), a tenth of the seats playing a random one, the others choosing in a hidden pre-game decision (`ChooseDeck`, before
CR 103.1's choice of who plays first) by the network's value of the game started with each candidate - zero-core's opt-in
**value choice** (`feat/value-choice`, docs/search.md 3.17: a one-ply lookahead over M worlds from the decider's view, the
best mean or a softmax draw, never recorded: the network cannot see the candidates) - so the built decks become the field.
The value is "my deck against the field" before any hand (the network's expectation over hands); the explore share, the
temperature and the paired race (`python -m mtgz.sealed.compare choice`: a pool's value-picked build against its random
builds) guard against a field that rates what it trains on. Presets `eoe-2` (eoe-1 + the choice, 8 worlds, temperature
0.03; a fork of run 1) and `eoe-choice-smoke`. Success is then measured three ways: the picked build against a random build of
the same pool, our build against the human build (S5), both against a field of 17lands human decks (a yardstick only).

**The game record for draw credit (2026-11-10, branch `eoe-field`; ENGINE.md 107.3):** for S4's card ranking (draw credit, the
deck evaluator's marginal values, pairwise synergy: the user's plan), the game log's version 2 carries what replays each game
exactly (its whole spec, seed and actions: ~4.8 KB a self-play game line) and every draw (turn, kind), bottomed card and play
per seat; `python -m mtgz.sealed.cardcredit RUN --checkpoint CKPT` replays the games and gives each card's draw credit - the
drawer's value just after its draws less just before, with any checkpoint - beside the raw drawn-vs-not-drawn win rates.

**S4a, the deck evaluator (2026-11-11, branch `s4-evaluator`; ENGINE.md 108):** `mtgz.sealed.evaluator` trains on run 1's
logged games (27,857 network-vs-network games to iteration 43, held out by iteration: the test from 40 on). Found: the play
network's pre-game value half-memorises the games it trained on (correlation with results 0.21-0.26 on iteration 39's own
games, 0.05-0.09 on later ones) and is a poor judge out of sample (test log loss 0.697, worse than a constant; the winner's
deck ranked higher in 53%), which explains the value pick's +3 +- 7 in the race. The leak-free target (each game valued by the
network that played it) adds nothing over results, so evaluator v0 trains on results: a linear card-value model (log loss
0.677, winner's deck ranked higher in 60.8%, calibrated) and a set network that ties it; card ranking v0 (Spearman 0.17 with
17lands' game-in-hand rates, a yardstick); the picker `python -m mtgz.sealed.compare evalpick` races the evaluators' picks
against the value pick and random builds (dry-run on CPU; the GPU race waits for run 1's end).

**S4a v2 (2026-11-11, branch `eval-v2`; ENGINE.md 111):** a pairwise kind, P(deck A beats deck B) from both decks (a
Bradley-Terry strength plus a skew-symmetric matchup term between deck embeddings, antisymmetric by construction),
trained on the logged pairings; it scores a deck against any named field (default: a stored sample of its newest
training decks) at about one embedding per candidate; recency weighting (`--half-life`, `--from-iter`); a torch-free
JSON export with a numpy reference scorer for the Rust port. On run 1's last 9 iterations: the pair model predicts a
game at log loss 0.663 (deck-only kinds 0.678), and against its field judges a deck as well as the linear model; the
matchup term adds nothing measurable; a half-life of 40 iterations (validation's pick) gains ~0.0005 for linear and
pair, nothing for the set network. All opt-in; v1's evaluators score unchanged.

**Run 2's deck choice by the evaluator (2026-11-11, branch `deck-choice-eval`; ENGINE.md 112):** the sealed spec's
`"deck_choice": {..., "by": "evaluator", "evaluator": <file>}` - each seat scores its own pool's K candidates with the
exported deck evaluator (a Rust scorer of v2's export, ENGINE.md 111.6: linear, set and pair, equal to its numpy reference) and plays the best,
no Python in self-play, the hidden decklists' prior of a choosing seat choosing the same way; the run retrains the evaluator
every N iterations in a CPU background job on its newest games and switches versions (immutable files named by sha256, every
chosen deck logged with its version) between iterations (zero-core's opt-in game-package hooks, `feat/selfplay-spec-hook`);
an evaluation of the network choosing its deck from the fixed evaluation pools against the heuristic's best guess. Preset
`eoe-2e`, a fork of run 1's iteration 78 deepened to 128 x 8; the launch command in ENGINE.md 112.6 (not launched).
Integrated with the win % against real decks (113) on branch `eoe-run2-int` (2026-11-12, ENGINE.md 126): run 2 measures it
every 40th iteration with our decks chosen by the run's own evaluator version, its games kept out of the evaluator's data.

**Status 2026-11-12: ON HOLD** (the user paused EoE indefinitely for Legacy work; everything is merged on main, nothing
running). Where it stands:
- **Run 1** (`runs/eoe1`, finished): 80 iterations; against the heuristic 2.5% (iterations 0-9) -> 22% (30-39) -> 26%
  (61-80): flat in its second half. Strength saturates at 64 simulations (iteration 78: 16 sims 23.2%, 32 28.2%, 64 31.8%,
  256 32.5%), so the network, not the search, was the limit.
- **Deck choice** (S4a races, ENGINE.md 108-110, pilot iteration 78): the evaluator's pick beats random builds of the same
  pool by +15.9 +- 2.9 points and the network's value pick by +8.1 +- 2.7 (8 pools, 64 simulations every decision; won 7 of
  8); the batched race (16 pools, self-play's simulation mix) agrees: +11.9 +- 1.9 and +10.5 +- 1.8, the same picks and 7 of
  8 winners on the shared pools. The network's own pre-game value is a poor deck judge (+8.1 / +1.8 over random).
- **Real decks** (ENGINE.md 113; a yardstick, never a target): run 1's builder best guess against 17lands players' own
  builds of the same pools, against real decks, is within noise at every checkpoint (+0.8 +- 5.3 at 78); run 2's first
  measurement with the evaluator's deck: **+11.7 +- 5.5** (iteration 80).
- **Run 2** (`runs/eoe2e`, ENGINE.md 112.6 with no random games): **paused by the user at iteration 87** (the PAUSE file
  kept; its supervisor stopped), pinned to `mtg-zero-wt/run-02a50db` (main 02a50dbf). Self-play ~3.5-4.5 minutes an
  iteration on the 128 x 8 network when the desktop is free; runs at below-normal priority (the user: other sessions first).

**To resume** (hub todos "EoE RESUME ...", "sealedai: publish run 2", "EoE S4b"): re-pin run 2 onto current main before it
continues - ENGINE.md 128 fixed a search bug that reaches EoE (two of the opponent's dealt worlds could merge into one node;
layout unchanged, so no fork): measure how often it changed EoE games, a pinned worktree of main, the repin gate (digests =
main's, the EoE search smoke, iteration 87 loads), `mac.sh --eval-checkout`, then the launch script
`E:/mtg-zero/runs/eoe2e_launch.sh` pointed at the new worktree with PAUSE removed, the run at below-normal priority, the
sealedai publisher restarted. Next work after run 2: S4b, the deck search for a given pool (9.1 steps 1, 3-5). Artefacts:
`E:/mtg-zero/s4a/` (evaluators v1_time / v2_time, races, real decks, the search sweep, the 128 x 8 deepen).

### 9.1 Deckbuilding from a pool: the plan (user, 2026-11-10)

**Best-of-one only.** A deck is only "best" against a field. Training uses our own decks (pure self-play),
so the field is our builders' and choosers' decks, and the target is the fixed point the loop converges to:
every player builds the best deck for its pool against a field of everyone else doing the same.

**The runs.**
- **Run 1 (`eoe1`, live 2026-11-10):** play skill on a **mixed field**. Each seat's deck is the builder's
  best guess half the time and an exploratory build otherwise (ENGINE.md 107.1). Every game's decks and
  result are logged.
- **Run 2:** **deck choice by value** (ENGINE.md 107.2; preset `eoe-2`, forked from run 1). Each seat
  picks among K = 32 builder candidates of its own pool by the network's own-view value of the game
  started with that deck, averaged over 8 opponent-deck worlds; 10% of seats play a random build. The
  chosen decks become the field. The deck tilt (106) corrects the opponent prior toward chosen decks. Draws
  and exact replays are logged for card credit (107.3).

**The search, not enumeration.** A pool has far too many builds to enumerate (about 23 spells from about
40 playables, times land counts, splashes and basic splits).
1. **A card ranking from self-play:**
   - **draw credit:** the mean change in the drawing player's value across a draw, computed offline from
     exact replays with any checkpoint; less biased than drawn-vs-not-drawn win rates;
   - **marginal value in context:** from the deck evaluator (step 2), per colour pair and curve;
   - **pairwise synergy:** from the evaluator's interactions, or an explicit pairwise term (card vectors
     interacting by dot product).

   It also replaces the builder's hand-made weights (every creature above any removal) for run 2's
   candidates and later.
2. **A deck evaluator (S4a):** a small set network over a deck's cards predicting its win probability
   against the field, in microseconds. It is trained on the logged games (deck, opponent deck, result),
   with the play network's pre-game value as a low-noise target and draw credit as per-card signal.
3. **Seeds:** for each colour pair, mono, and pair plus a castable splash (about 30-60 seeds), the
   top-ranked playable cards plus their best synergy partners, within curve and creature-count limits.
   A few deliberately different seeds (lower curve, more removal) keep the climb from settling on one
   style.
4. **Hill climbing on the evaluator (S4b):** swaps of a deck card for a pool card, add or remove,
   land count, basic split (given the spells, land count and split are enumerated exactly). Restarts and
   annealing. About 500k evaluations a pool: seconds.
5. **Don't trust the evaluator blindly** (the search finds what it overrates): the top about 100 builds are
   re-scored by the play network over many opponent-deck worlds, and the best re-scored build is the answer.
   Seconds to minutes a pool. **No race per pool** (the user, 2026-11-11): races are an offline check of the
   evaluator, not a step of the tool (below).
6. **Close the loop (S4c):** the search's best decks enter self-play as candidates, so wherever the search
   goes the evaluator gets real results, and the field and evaluator improve together.

**What "optimal" means in practice:** no build the search finds re-scores meaningfully above it, and the
evaluator's picks hold up in real games whenever a race checks them.

**Races are an offline check** (the user, 2026-11-11). A paired race (ENGINE.md 104: same opponents, seeds, seats
and pilot; losers dropped by a sequential test) validates each evaluator version on a handful of pools: its picks
against the previous evaluator's, the value pick and random builds. It is not part of training (run 2 and later
choose decks with the evaluator, in microseconds) nor of the per-pool tool; as the evaluator learns from the self-play
results of the decks the search finds (S4c), it needs checking less. Paired games separate builds 3 points apart in
about 460 games each and 1 point in about 4,200 (heuristic pilot). **Measured cost** (2026-11-11, evaluator v1's race,
ENGINE.md 108.6, run 1's iteration 78 piloting at 64 simulations on every decision): pool 2030 on the MacBook (one CPU
process of six) took 4.1 h for 1,664 games (0.11 games/s; 5 builds, decided at 384 games each); a close pool runs to
1,024 games a build, about 10-12 h. The earlier napkin estimate (10-20 minutes for 5 finalists) was some 15x too low:
searching every decision at 64 simulations costs about 4x self-play's mix per game (~32k network evaluations against
~8.4k), and one process per pool gives the GPU small batches (about 2x). **When races are needed again**, make them
about 10x cheaper first: every pool's games in one batched driver (self-play's concurrency), self-play's simulation
mix or 16 simulations (the search sweep of iteration 78 measures what that costs in pilot strength), and a screening
round at 5 points before 3-point finals. **Built** (ENGINE.md 110, opt-in flags of `compare`): `--batched` (every pool's
and build's drivers in one process, answered by an evaluator whose answers depend on each row alone, so a batched race
is the per-process race game for game), `--pilot-search mix` (or a lower `--sims`; `--eval-cache` on top) and
`--screen-delta 0.05` (alpha split between the stages: the best build dropped with probability <= 0.05).

**Measures of success** (yardsticks; human data never trains):
1. the picked build (the evaluator's; the value pick beside it) vs a random build of the same pool (run 1's
   final network as pilot, before run 2; the race of ENGINE.md 108.6);
2. our build vs the human build of the same 17lands pool, same pilot;
3. both against a field of 17lands human decks (closest to "would this help on Arena");
4. our card ranking's correlation with 17lands' game-in-hand win rates (a sanity check).

Measures 2 and 3 are built as one paired metric, **win % against real players' decks** (user, 2026-11-11: "a
separate metric ... It should not be a target for deck building"; ENGINE.md 113, `mtgz.sealed.realdecks`): our deck of
a fixed set of 17lands pools and the player's own deck of each pool, in the same games against real players' decks, one
checkpoint piloting every seat; A, B and A - B with standard errors. Computed and logged only - a run's opt-in extra
evaluation (`real_decks_every`, off by default) and a command line for any checkpoint - never fed to training, the deck
choice, the evaluator, model selection or best.pt.

## 10. Side project: Forgetful Fish (Stasjovb's fork, 2026-12-10)

AlphaZero self-play on **Forgetful Fish**: a two-player format played from one shared 80-card library and one shared
graveyard (blue spells, Islands and ten Dandan, the one creature), with house rules of its own (a card is owned by the
player who drew it; the free mulligan of a hand of fewer than 2 or more than 5 lands). The list and the rules are those
of the mtg-bot fork's Forgetful Fish (its web bot plays it). It lives beside the Delver mirror: the `mtg` game, the same
engine and network code, its own card table (`CardDb::fish`, IR `data/cards/fish.ir.json`) and identities (from 736),
nothing of the cube's work seeing it.

* **Engine** (ENGINE.md 281): `GameSpec::shared_zones` (player 0's library and graveyard are both players'), the
  holder-owns rule, the free mulligan, one hidden pool per viewer (the other hand and the library dealt together), the
  spec `"fish": true` and the fuzz pool `fish`. The format's rules and the engine's simplifications of them are listed
  in docs/shortcuts.md ("Format rules (not CR)").
* **Cards**: the list's 23 names. The cube's Brainstorm, Memory Lapse and Island, 6 of the 20 others as lowered, and
  Dandan, Accumulated Knowledge, Unsubstantiate, Izzet Boilerworks, Diminishing Returns, Portent, Predict, Dance of the
  Skywise, Metamorphose, Vision Charm, Supplant Form and Ray of Command ported (76 of the 80 cards); the other 2 (Crystal Spray and Mind Bend's text changes) are ported one by one, each with its
  rulings as tests. Until then the engine plays the list's supported cards (the spec's default).
* **Presets** `fish` (the Delver mirror's settings, sized for one laptop) and `fish-smoke`. Yardsticks: the M7c
  heuristic playing the same library (the Elo anchor), random, Elo between iterations.

| # | Milestone | Status |
|---|---|---|
| F1 | Shared zones, the free mulligan, the Fish table and spec, the fuzz pool, five cards (Dandan first); the presets | branch `feat/forgetful-fish` (ENGINE.md 281) |
| F2 | The other 8 cards | under way (Portent, Predict, Dance of the Skywise, Metamorphose, Vision Charm, Supplant Form, Ray of Command done) |
| F3 | The run | after F1 |
