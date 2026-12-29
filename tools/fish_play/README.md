# Fish play: play Forgetful Fish against the network or a friend, and answer the network's uncertain spots

A small web app over the engine and a run's checkpoint:

* **Play**: you take one seat, the network's search takes the other (the run's evaluation seat: its `c_puct`,
  `chance_k`, `margin_w`, `redet`, the 'visits' move rule, a fresh tree at every decision; with nothing to do but pass
  or float mana it passes, `core.bot_move`, docs/shortcuts.md "The Fish play bot"). The table is laid out as
  on MTGO: each seat's hand at its edge, then its battlefield: its lands (identical ones piled) in the row nearest it
  (yours at the bottom, the bot's at the top), its creatures and other permanents in the row toward the middle; the shared library (with the positions you know), graveyard and exile
  between, in a thin strip with each count beside its pile; a strip of the turn's steps above. Cards are pictures (hover
  one for a large view, tap it on a phone) sized to the window's height: the battlefield rows shown and your hand share
  it (fewer rows, bigger cards), the piles are a thin strip and the stack floats, so the whole table fits the window; a big hand overlaps to fit its row, and the cards you know in the bot's hand are face up,
  outlined in its colour. The stack is a box floating over the table while it holds something (the user: "a floating
  box on the battlefield that is moving and show the cards stacked indicating which will resolve first"): its cards
  are piled, the oldest at the back and the newest in front, numbered in the order they resolve, with a list of who
  cast what at what below. Magic's stack is last in, first out, so the front card (1, "resolves first") is the newest.
  Drag the box by its title to move it (where it goes stays in the browser; a double click puts it back). You act on the board: whatever the decision can act on
  glows (a card in hand to cast or play, a land to tap, a target, an attacker, a player) and a click does it; a card
  with more than one move, or any card on a touch screen, opens a menu of its moves. Turns are counted by round, as
  the user asked: both players have turn 1, then both turn 2 ("Turn 3 · Your turn" is the engine's turn 5 or 6;
  `names.js` `roundOf`), in the step strip, the log and the quiz headers; the engine's own counter is unchanged. The
  step strip names whose turn it is in their colour, then the steps by phase (combat's labelled), the current one
  filled. The rest (passing, modes, yes or no, naming a card) are buttons in the prompt box (`app.js` `promptHtml`):
  its first line says where the game is ("Your upkeep · 1 on the stack"), the next what is asked ("Vision Charm (your
  spell) is on the stack. Respond, or pass to let it resolve."); the main answer comes first and stands out, with what
  it does under it ("Vision Charm resolves", "to the draw step"); floating mana and the yields sit below a line; it
  also lists every option. The game log reads as a game (`names.js` `logRows`): each turn is a heading in its
  player's colour, each row is marked with the colour of the seat it is about and names its step where the step
  changes; zone moves another line already tells are left out ("Predict Hand -> Stack" beside "You cast Predict"), a
  spell leaving the stack says it resolved, other moves are worded ("Memory Lapse: library → graveyard"), a cast shows
  its target ("You cast Metamorphose → Izzet Boilerworks") and a run of mana abilities is one row ("You tap Island,
  Island for mana"). Card names in the log show the card on hover (tap on a phone). The look mixes Arena's clarity with MTGO's control, as the user asked
  ("mix arena and modo"; own layout and styling, nothing copied): the main answer is also a big button beside your hand
  (not on a phone, where the prompt sits at the bottom), choosing a target or a permanent glows in your colour rather
  than the coral of a card to play, and every zone is always on the table (an empty exile too). You never see the bot's hand: the
  page only receives your seat's view (`core.seat_view`), and the log names a card moved between the library and a
  hand only to the seat that knows it (`core.SeatLogs`). The search never reads the real hidden cards either: with
  `redet` every simulation deals them again from the bot's own information. Bot strength is the simulations per
  decision (16 to 1024, changeable mid-game). Two conveniences, both on by default and switchable mid-game:
  passing priority for you when you can only pass or float mana, and letting the network pick your mana payments (a
  16-simulation search from your seat; off, you click your lands). "Ask the network" searches your own decision from
  your seat (your information only) and marks its share of the search on the cards.
  Options the engine words as numbers get their names on the page (`app.js` `nameOption`): a modal spell's modes are
  its rules text's bullets (Vision Charm), a land type question as a spell resolves names the land types (Vision Charm,
  Crystal Spray, Mind Bend; Crystal Spray's other word is "a colour word", which changes nothing) and its colour
  question the basic land types, and Diminishing Returns' "draws up to seven" the number of cards. Two yields, as on
  MTGO (`play.py` `PlayGame._yields`): "Pass until a spell is cast" passes your priority until a spell is put onto the
  stack (one that was not there when you yielded) or the turn ends; "Always pass at your upkeep" (at this step of
  your or the bot's turn) passes there from now on while no spell is on the stack (such steps are struck out in the
  step strip; click one to stop there again). Each zone of the table (the battlefields, the middle with the piles and the stack, your hand, the
  side column) can be resized by dragging its bottom edge (the side column's left edge); its cards follow, the sizes
  stay in the browser, and a double click puts a zone back.
  Naming a card (Predict) shows a search box over the names, in the Quiz too (`static/names.js`): typing filters
  them, names that start with the text first, then a word of the name, then anywhere, ignoring case and accents
  ("d" shows Dandân); Enter takes the first match. "Name a card not in this game" (the engine's pass) stays below.
* **Play a friend** (Opponent: "A friend"): two people, one per seat, on the same server. Starting the game gives
  you a link for the other seat (`/?game=ID&key=KEY`) to send; whoever opens it plays that seat (the page keeps the
  key, and drops it from the address). Each seat has its own secret key (`play.py` `PlayGame.people`, made with
  `secrets`): every API call names its seat by it (`?key=`), sees that seat's view only (its own hand, never the
  other's: the same `core.seat_view` as against the bot), moves only at its own decisions, and keeps its own
  settings, yields and stops; a call without a key, or with a wrong one, is refused (403). Each person gets the same
  prompts, step strip, log and next-step button, with the other's name in place of "Bot". Nothing is searched for a
  person but their automatic mana, so such a game adds no quiz spots; it is saved as a game of kind `pvp` (both
  seats, their names and settings) and comes back after a restart by its links (the game list on the Play tab is the
  bot games). Both people need to reach the server: on one machine, two browser windows do; from another device the
  server has to listen on an address that device reaches, which it does not by default (it binds 127.0.0.1) - see
  "Hosting it later" (`--host`, `--token`); that is a choice for whoever runs the server, not something this does.
* **Quiz**: decisions where the network's search had no clear favourite, shown from the deciding seat's view (its
  own hand, never the opponent's). You pick a move and a certainty (50 / 70 / 90 / 100%), optionally say why; the
  network's numbers are shown after you answer, with everyone's answers so far. A card a choice acts on glows on the
  board; clicking it picks that choice. Spots come from network-vs-network
  games (`collect.py`, or "Find more spots" on the Data tab) and from the bot's decisions in games against people
  (those enter the quiz only when that game is over, or after an hour idle: they show the bot's hand).
  "Spots from" picks one game instead (your own games first, with how many of its spots you answered): its spots
  then come in the order they came up in the game, by move number, each saying which of the game's spots it is
  (`store.next_spot(game=...)`, `/api/quiz/games`).
* **Who's winning?** (`who.py`): positions from finished, decided network-vs-network games (the collector's; draws
  and other engines' games are left out), four a game, at the first real choice from turn 2 on after 15, 35, 55 and
  75% of its moves, shown with both hands and every library card either player knows. You name the player you think is
  winning and how sure (50-100%); then the page shows the network's value head (the root's own estimate from the
  mover's seat, which never sees the other hand: a one-simulation search without the margin term, so its utility is a
  win chance), its full-information search (256 simulations, `redet` off: nothing hidden is dealt again) and who won.
  A score keeps you against both over your answers: how often each named the winner (a 50% answer counts half) and
  the Brier score of player 1's win chance. The network's numbers are kept per position and checkpoint (`who_net`);
  answers are in `who_answers` (export `who`).
* **Data**: the checkpoint and engine in use, counts, JSON-lines exports, your answers.

```bash
# the run's newest checkpoint (copied into runs/fish-play/models with the run's config.json); --pick best takes
# models/best.pt, the run's Elo index's best (its Elo is anchored at the heuristic: after a change of the heuristic or
# of the card pool, an old checkpoint stays there)
python tools/fish_play/server.py --run runs/fish1
# or a given checkpoint
python tools/fish_play/server.py --ckpt runs/fish1/models/iter_0060.pt --config runs/fish1/config.json
# then open http://127.0.0.1:5077/
```

Card pictures come from a local folder (`runs/fish-play/card_images/<size>/<scryfall id>.jpg`, `--images`); a card
without one is drawn as a text card. `python tools/fish_play/cards.py status` lists what is there, `cards.py copy SRC`
copies them from another folder of that layout, and `cards.py fetch` downloads the missing ones from Scryfall's image
CDN (the links in the repo's Scryfall dumps; only when you run it; `--sizes small` for the board's size alone). The
page picks up new pictures without a restart. The card text comes from those dumps, the card
names from the engine's decklist (`engine/src/az/fish.rs`).

`--device cpu` is the default: a single game's search sends one leaf at a time, which a CPU answers faster than a GPU
that is busy training. `--sims` sets the bot's default (256). The data lives in `runs/fish-play/` (`--data`):
`fishplay.db` (SQLite) and the copied checkpoints; `runs/` is gitignored.

## Which spots count as uncertain

`core.option_groups` merges the options into choices: options with the same words are one choice (two "Tap Island
for mana"), and in a priority decision passing and floating mana are one choice ("Pass priority"). Mana payments and
priority decisions with nothing but passing or floating mana are never spots. A searched real choice is a spot when
(`core.is_uncertain`, `core.SPOT_RULE`):

* no choice holds 50% of the search's visits (the visits without the root floor's forced walks), or
* the top two choices each hold at least 30% of them, with win chances (Q) within 2 points of each other.

Every option of a real choice gets a floor of visits (`core.floor_for`: up to 8 each, at most a quarter of the
simulations) so the runner-up's Q is measured. Calibrated on 4 network-vs-network games at 128 simulations: about 9%
of real choices pass (`--top-share`, `--second-share`, `--q12` change it). The quiz shows the served checkpoint's spots
first; among them, spots whose choices' win chances lie at least 3 points apart ("the choice matters",
`store.MATTERS`), then the least sure.

## The data

`store.py` holds three tables (`python tools/fish_play/store.py export --what answers|spots|games --out F.jsonl`, or
the Data tab's links, `/api/export/<what>.jsonl`; `who` too):

* `games`: seed, spec, every move (packed little-endian u16 actions, base64), the seats, checkpoint, engine commit,
  result. A game replays exactly from seed and moves (`core.replay`). Kind `human` is a person against the bot,
  `bot` the network against itself, `pvp` two people (its `settings` holds both seats: names, settings and their
  seat keys, so an export of games carries the keys of games of two people).
* `spots`: the game's seed, spec and the moves before the decision (so the position replays: `collect.rebuild` checks
  it reaches the same decision), the deciding seat, the view shown in the quiz, the options, the search's numbers per
  option (`stats`: actions, visits with and without the floor, Q, priors, the root value and win chance per seat),
  the merged choices, the uncertainty measures, the network's move, the checkpoint and the simulations.
* `answers`: spot id, who (the name typed on the page), the choice picked (its words and every action id it merges),
  the certainty, an optional comment, the network's move and checkpoint for that spot, whether they agree, when. The
  answers export carries each answer's spot replay data and search numbers, so a later step can rebuild the position
  without the database.

How answers would feed training is not designed here. Note the project's decision in `DESIGN.md` §0 (pure self-play:
human data is a yardstick, never a training target, reward or prior): using these answers as a target changes it.

## Hosting it later

Everything the page does goes through the JSON API under `/api`, so the same server can be hosted:

* `--host 0.0.0.0` (behind a reverse proxy with HTTPS), `--token SECRET` (or `$FISH_PLAY_TOKEN`): every API call
  then needs it (header `X-Fish-Token`; the page takes `?token=SECRET` once and keeps it). Answers are tagged with the
  name each person types.
* `--no-play` serves the quiz alone (no search per visitor: spots are precomputed), `--no-collect` turns off the Data
  tab's collector. The collector and "Load the run's newest network" only answer requests from the machine itself, and
  only while the server is bound to a loopback address (behind a reverse proxy every visitor would look local;
  `--admin` overrides it for a server that is not proxied).
* The engine is this checkout's built `mtgz/_engine` (a host needs the build for its platform), or an engine
  snapshot given by `--engine-root` (a folder with `mtgz/`, its built `_engine`, `third_party/zero-core/` and a
  `COMMIT.txt` naming the commit; without one the engine is named by the checkout's last commit that changed
  `engine/`, `card_ir/`, `data/` or `py/`). Spots and games record the engine: a spot replays only on an engine that
  plays the same, so keep a snapshot of each engine a database holds spots from (the copied `mtgz/` with its built
  `_engine`, `data/`, `engine/src/`, `third_party/zero-core/python/`). A game against a person resumes only on the
  engine it was played on.

Nothing is published anywhere by this tool.

## Files

| File | What |
|---|---|
| `core.py` | the engine and checkpoint (`Net`), the search of a list of decisions (a `zero.play.PyDriver` with the Rust tree), the seat view and logs (`Tracker`), choices and the spot rule |
| `play.py` | a game of the page: the person's moves, the bot's searches on a background thread, its spots |
| `collect.py` | spots from network-vs-network games; `--import-db` copies another database's spots that pass the rule, replayed |
| `store.py` | the SQLite store and its exports |
| `cards.py` | the Fish cards' text and local pictures; copying or downloading the pictures |
| `server.py` | the Flask app and its API |
| `static/` | the page: the table, the quiz, the data tab (no external requests) |

Tests: `tests/test_fish_play.py` (a uniform stand-in evaluator; no checkpoint needed).

## Quiz answers as training targets (stage 1)

`export_training.py` turns answered quiz spots into JSON lines for a later training mix: the spot's replay data and a
policy target over its choices = (1 - w) * the search's visit shares + w * the people's answers (the pick gets its
stated certainty, the rest is spread over the other choices; several answers averaged). Read-side only: it reads
`fishplay.db` and writes a file; nothing goes into a run.
`python tools/fish_play/export_training.py --db runs/fish-play/fishplay.db --out q.jsonl`

## Quiz answers as a training shard (stage 2)

`export_shards.py` writes the same rows as one shard in the run's own layout, which the trainer's window loads. Each
answered spot is replayed in the engine: the row is the decider's network row, `pi` the blended target, `z` and the
margin the game's real result, `q` the search's win chance there. There are no auxiliary targets (the trainer masks
those losses for such a shard). A spot is skipped, and counted by reason, when its game has no recorded end
(`unfinished`) or when this engine does not reproduce the position or the result (`replay`: a spot from an older
engine build). It refuses to write into a run's folder. Mixing a shard into training is not done here and needs the
user's yes.

    python tools/fish_play/export_shards.py --db runs/fish-play/fishplay.db --config runs/fish1/config.json --out quiz_shard.npz
