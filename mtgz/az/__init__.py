"""MTG Zero's AlphaZero stack = zero-core (third_party/zero-core, pinned; its docs/az.md and
docs/search.md) + what is MTG's, registered here as the process's game package: the game `mtg`
(engine/src/az, docs/ENGINE.md 21-22, 36: one game of Magic between two random 40-card decks of the
supported PowerLSV cube cards, or with `"format": "bo3"` a best-of-three match with sideboarding
between games, decks built from random card pools), its object layout for zero-core's token
network (arch 'tokens': layout v8, `layout_v8.json`, written by the engine's `encode::layout_json_v8`: v7's rows plus
a payment's state, a gone object's last known information and the find groups, docs/ENGINE.md 236), the game `mtg_v7`
(the same game in layout v7, `layout_v7.json`: the compatibility game of every run, checkpoint and record made before
layout v8, which name `mtg` without a layout record - zero-core's game alias, docs/ENGINE.md 236.9), the game
`team_draft` (docs/ENGINE.md 41, 43, 45, DESIGN.md 2.3: a team cube draft and deckbuilding up to
the matches, its deferred terminal; its layout `layout_draft_v2.json`, ENGINE.md 47), the run
presets (mtg-smoke, mtg-1, mtg-2, mtg-2-mlp, mtg-3, mtg-4, mtg-4-mac; the co-training presets
team_draft-smoke, team_draft-gpu-smoke, team_draft-4v4, team_draft-4v4-mac; the constructed Delver
mirror delver-mirror and delver-smoke, docs/ENGINE.md 54, and its best-of-three delver-mirror-bo3 and
delver-bo3-smoke, ENGINE.md 120; the three-deck Legacy metagame legacy-meta3 and legacy-meta3-smoke, ENGINE.md
176, and its Doomsday warm-up legacy-meta3-ddwheel and legacy-meta3-ddwheel-smoke, ENGINE.md 180; Forgetful Fish fish and
fish-smoke, ENGINE.md 281; Edge of Eternities sealed eoe-smoke and eoe-1, the game
`mtg_eoe`: `mtg` on the EoE card table in its own identity space, layout `layout_eoe.json`, docs/ENGINE.md 105), the default
spec, the
evaluation spec, the dashboard's title / port, the remote 'mac' (run setting eval_remote: the
MacBook evaluates with exactly the run's code; `mtgz/az/mac.py`, docs/ENGINE.md 44; run setting
selfplay_remote, or a co-training run's resolver_cfg selfplay_remote: it self-plays too, ENGINE.md
52), and for co-training runs
`team_draft`'s deferred glue (its payload's matches as `mtg` specs and their results back:
`mtgz.az.drafted`) and its other yardstick (the agreement with held-out human picks:
`mtgz.az.human_picks`).

The modules of this package are the core's under the usual names, so every command has the same
CLI as in the other games: `python -m mtgz.az.run`, `python -m mtgz.az.dashboard --host 0.0.0.0
--port 5340`, `python -m mtgz.az.h2h`, ... (each `mtgz.az.<m>` IS `zero.<m>`). Importing this
package stays light (no torch, no numpy): the tools import `mtgz.az.runctl`.

Yardsticks: the built-in Rust bots `heuristic` (the Elo anchor, 1000) and `random`
(engine/src/az/bots.rs). Self-play games use new random decks every game; evaluation matches
(vs the yardstick, vs random, Elo matches) use the fixed evaluation deck set (the spec with
"decks": "eval", `mtgz.az.evaldecks.eval_spec`: the package's evaluation spec of the game, which
zero-core's loop uses unless the run sets `eval_spec`), so win rates and Elo compare across
iterations.
"""
import json
import os

from zero import local_config
from zero.package import GamePackage, register

from . import deck_reader, decklists, single_games
from .evaldecks import eval_spec
from .mac import LocalGpuRemote, RunCommitRemote
from .publish import DELVER_PUBLISH, META3_PUBLISH
from .yardsticks import DELVER_YARDSTICKS
from ..sealed.games import REMOTE_EVAL_LOG
from ..sealed.rolling import SETTINGS as ROLLING_SETTINGS
from .matchup import SETTINGS as MATCHUP_SETTINGS
from .dealt_schedule import SETTINGS as DEALT_SCHEDULE_SETTINGS
from .forced_find import SETTINGS as FORCED_FIND_SETTINGS, with_forced_find

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# Self-play: two new random two-colour decks per game (engine az/decks.rs), London mulligan,
# the game is a draw after 60 turns (both players' turns; ~3% of heuristic-vs-heuristic games).
# Evaluation: 16 fixed deck pairs (evaluation set seed 1).
SPEC = '{"max_turns": 60, "eval_decks": 16, "eval_seed": 1}'
EVAL_SPEC = eval_spec(SPEC)

# The objects of encode layout v7 for zero-core's token network (docs/ENGINE.md 22, 35, 60, 100.5, 124.2, 125): v6 with
# wider permanent, hand, stack, trigger and list slots (new floats at their ends), the Cavern block of globals, tails on
# the seven capped segments (objects past their head slots as tail tokens: zero-core docs/search.md 1.4) and seven
# tail-only gated segments (the other player's waiting triggers, delayed triggers, links, exile offers, deep known
# library cards, stack relations, a positional graveyard reader's order, the face-down cards, the earlier games'
# reveals), with pointer overrides and a row limit of 4,096 tokens. Final (`draft: false`, ENGINE.md 125.12: it
# freezes at its first run); its rows' shards are sparse only (format v2, zero-core R8): every `mtg` preset sets
# `shard_sparse` 1 (below). A v6, v5 or v4 network widens onto it exactly (`python tools/fork_run.py <checkpoint> <new run>`,
# gates at 0), and the encoding guard refuses one unwidened. layout_v6.json, layout_v5.json and layout_v4.json stay: the
# layouts of the v6, v5 and v4 runs' checkpoints (their configs carry them too). The game `mtg_eoe` keeps layout v6
# (`layout_eoe.json`, below).
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'layout_v7.json'), encoding='utf-8') as _f:
    LAYOUT = json.load(_f)
# Layout v8 (ENGINE.md 236) is the game `mtg` from now on (every preset, the package's default game, every tool that
# starts fresh): the same specs, rules and head as layout v7, whose rows add six tail-only gated segments - a payment's
# state and picks in progress with its decisions' option meanings, a gone object's last known information (and a gone
# spell's item), the groups of places holding search finds mixed with other cards. Layout v7 is the game `mtg_v7`: the
# compatibility layout of every run, checkpoint, farm run and record made before layout v8. Those name `mtg` without a
# layout record, which zero-core's game alias (`game_aliases` below, zero-core docs/az.md 73) resolves to `mtg_v7`: such a
# run resumes as layout v7, byte for byte, with no file rewritten (`mtgz.az.layouts`); what is made from now on names
# `mtg` with `game_layout` 8. A v7 run moves by `python tools/fork_run.py <checkpoint> <new run> --game mtg` (the new
# segments' gates exactly 0).
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'layout_v8.json'), encoding='utf-8') as _f:
    LAYOUT_V8 = json.load(_f)
# (the games of `mtg`'s rules and identity space: v8's rows, the default, and v7's, the compatibility layout)
MTG_GAMES = ('mtg', 'mtg_v7')
# zero-core's game alias (docs/az.md 73, ENGINE.md 236.9): the game `mtg` is layout revision 8; a run config, network
# config, graph, shard, records header, farm job or record naming `mtg` without a layout record is `mtg_v7`
GAME_ALIASES = {'mtg': {'layout': 8, 'before': 'mtg_v7'}}
# The team draft's objects (DESIGN.md 2.3.5, docs/ENGINE.md 41, 47: layout draft_v2, the pack and pool
# slots and 13 bags; `id_actions`: a slot scores its card's identity, the pick or adding it to the deck
# next, zero-core's TokenNet since M6 part 3, ENGINE.md 45)
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'layout_draft_v2.json'), encoding='utf-8') as _f:
    LAYOUT_DRAFT = json.load(_f)
# The team draft's default spec: 3 packs of 15, min(T, 3) rounds of best-of-three matches (the seats,
# 2T, are the run's `players`: [8] for 4v4, [4] for 2v2). The co-training presets are below (M6 part 3,
# ENGINE.md 45).
SPEC_DRAFT = '{}'

PRESETS = {
    # the end-to-end check on CPU (tiny network, few sims; a game has ~300-500 decisions with
    # >= 2 options, docs/ENGINE.md 21.5)
    # (layout v7, ENGINE.md 125.12: a token network - an MLP takes no tail tokens, zero-core R4)
    'mtg-smoke': dict(game='mtg', spec=SPEC, players=[2], iters=3, games=16, conc=16, sims=8, sims_fast=2,
                      p_full=0.25, temp_moves=30, arch='tokens', hidden=32, blocks=1, heads=2, ff=64, batch=128, min_window_samples=0,
                      min_steps=10, lr_warmup_steps=0, yardstick='heuristic', eval_games=8, eval_sims=4,
                      eval_random_games=4, elo_games=4, ref_games=8, threads=2, max_steps=20_000,
                      # (a few games here, never the farm: no reason needed beside a published farm build either way,
                      # zero-core docs/az.md 70; every smoke preset made from this one inherits it)
                      selfplay_local_reason='a smoke run: a few games on this machine'),
    # the first small self-play run (M5a, docs/ENGINE.md 21.6; CPU inference while other
    # projects' runs use the GPU): a few iterations at modest sims, evaluated against the
    # heuristic (the Elo anchor) and random. Rolling self-play keeps 384 games in flight (CPU
    # inference needs large batches: 96 games in flight gave batches of ~22 and 5.7k leaves/s).
    # runs/mtg1 started with 400 games and 40-game Elo matches and continued from iteration 2
    # with these (Elo matches with both seats searching batch badly on CPU)
    'mtg-1': dict(game='mtg', spec=SPEC, players=[2], iters=10, games=800, rolling=1, conc=384, sims=32,
                  sims_fast=8, p_full=0.25, temp_moves=60, chance_k=0, hidden=256, blocks=3, batch=512, reuse=4.0,
                  window=4, window_grow=1, min_window_samples=20_000, value_q=0.5, value_q_warmup=3,
                  yardstick='heuristic', eval_games=100, eval_sims=32, eval_random_games=50, elo_games=20,
                  ref_games=100, threads=8, groups=2, torch_threads=6, max_steps=20_000),
}
# The second run (M5b, docs/ENGINE.md 22): the token network (a transformer over the cards:
# width 96, 3 layers; CPU inference on 4 threads of 2 torch threads each, 4 batches in flight),
# 64 / 16 simulations, mana payments (minor decisions) at 4 and never recorded, completed-Q
# policy targets, value targets 0.9 search estimate, 2 reuses, evaluation as mtg-1 (100 games vs
# the heuristic and 50 vs random at 32 simulations on the evaluation decks), Elo against the 2
# previous checkpoints in one driver. mtg-2-mlp: the same with mtg-1's MLP (the control).
_M2 = dict(game='mtg', spec=SPEC, eval_spec=EVAL_SPEC, players=[2], iters=40, games=600, rolling=1, conc=768,
           sims=64, sims_fast=16, p_full=0.25, sims_minor=4, temp_moves=60, chance_k=0, policy_target='cq',
           cq_c_visit=50.0, cq_c_scale=1.0, arch='tokens', hidden=96, blocks=3, heads=4, ff=192, batch=512,
           reuse=2.0, lr=1e-3, window=6, window_grow=1, min_window_samples=30_000, value_q=0.9, value_q_warmup=2,
           yardstick='heuristic', eval_games=100, eval_sims=32, eval_random_games=50, elo_games=20, elo_opponents=2,
           elo_together=1, ref_games=100, threads=6, groups=4, infer_workers=4, torch_threads=2, max_steps=20_000,
           keep_data=6)
PRESETS['mtg-2'] = _M2
PRESETS['mtg-2-mlp'] = dict(_M2, arch='mlp', hidden=256, blocks=3)
# the third run (M7c, docs/ENGINE.md 22.6, 27-28): the 467-card pool, layout v3, the M7c heuristic
# (activations) as the yardstick, mimalloc search, and the GPU for inference and training, which
# lets the token network grow (128 x 4). A layout v3 sample is ~60 KB (float16), ~3 GB per 600-game
# iteration: a 12 GB window budget.
PRESETS['mtg-3'] = dict(_M2, hidden=128, blocks=4, heads=4, ff=256, threads=8, groups=2, infer_workers=1,
                        infer_device='cuda', train_device='cuda', ram_budget_gb=12.0, elo_games=20,
                        elo_opponents=2, elo_together=1)

# the fourth run (M8b, docs/ENGINE.md 36): the episode is a best-of-three match with sideboarding
# between games (the terminal result is the match's), decks built by the heuristic deckbuilder from
# random 45-card pools (the rest of the pool the sideboard); evaluation (the yardstick, random, Elo)
# plays matches on the fixed evaluation pools (the evaluation spec keeps the format). Otherwise
# mtg-3's settings; a match is ~2.5 games, so three times the step cap.
SPEC_BO3 = '{"max_turns": 60, "eval_decks": 16, "eval_seed": 1, "format": "bo3"}'
PRESETS['mtg-4'] = dict(PRESETS['mtg-3'], spec=SPEC_BO3, eval_spec=eval_spec(SPEC_BO3), max_steps=60_000)

# Co-training (M6 part 3, DESIGN.md 2.3.9 and 5.1, docs/ENGINE.md 45, zero-core docs/az.md 11): the run's
# game is `team_draft` (the draft network: picks and deckbuilding, at the run root), its events' matches
# are the self-play of the play network (the resolver `mtg`, mtg-4's settings, in <run>/resolver/), each
# event's outcome its matches' (its deferred terminal resolved by `mtgz.az.drafted`). Draft search: picks
# 64 / 16 simulations, deckbuilding half of that (the spec's build_sims_div 2: 32 / 8), p_full 0.25,
# completed-Q targets, temperature for every decision of an event (temp_moves 1000: a 4v4 event has at
# most ~700 searched decisions, so deckbuilding is sampled by visit count too: ENGINE.md 47; lower it
# with --temp-moves on a relaunch once deckbuilding has settled); the draft network the token network
# of mtg-3 (128 x 4, actions by identity). An
# iteration = 48 events resolved (576 matches, mtg5's scale), 64 events in flight drafting, the matches
# 768 in flight with backpressure at 2 x 768 queued or playing. Evaluation: the draft network every
# iteration against `consensus` (the anchor: human pick strength and the heuristic deckbuilder) and
# random teams, Elo against its checkpoints 1, 2, 4 and 8 back, the matches played by the heuristic
# (one play agent for the Elo), and every 4th iteration against `consensus` with the matches played by
# the play network (eval_yard_net); the agreement with held-out human picks (a curiosity); the play
# network every 2nd iteration as mtg-4 (its yardstick the heuristic, the fixed evaluation pools) ON THE
# MAC (resolver_cfg eval_remote 'mac', zero-core docs/az.md 11.5, docs/ENGINE.md 48: ~9 min there, ~30-70
# on the shared desktop; the run's checkout needs `bash tools/mac.sh --eval-checkout` before it starts);
# the draft network's evaluation stays on the desktop. resolver_init: the play network's start, a
# checkpoint of runs/mtg5 chosen at launch (--resolver-init); '' = a fresh play network.
SPEC_DRAFT_RUN = '{"build_sims_div": 2}'
_DRAFT_NET = dict(arch='tokens', hidden=128, blocks=4, heads=4, ff=256)
PRESETS['team_draft-4v4'] = dict(
    game='team_draft', spec=SPEC_DRAFT_RUN, players=[8], iters=100, games=48, rolling=1, conc=64, sims=64,
    sims_fast=16, p_full=0.25, temp_moves=1000, chance_k=0, policy_target='cq', cq_c_visit=50.0, cq_c_scale=1.0,
    **_DRAFT_NET, batch=512, reuse=4.0, lr=1e-3, window=8, window_grow=1, min_window_samples=20_000, value_q=0.5,
    value_q_warmup=5, keep_data=12, ram_budget_gb=6.0, yardstick='consensus', eval_games=32, eval_sims=32,
    eval_random_games=16, eval_every=1, elo_games=16, elo_opponents=4, elo_together=0, ref_games=32, threads=8,
    groups=2, infer_workers=1, torch_threads=2, infer_device='cuda', train_device='cuda', max_steps=20_000,
    resolver='mtg', resolver_cfg={'preset': 'mtg-4', 'eval_every': 2, 'eval_remote': 'mac'}, resolver_init='',
    resolver_conc=768,
    pending_max=0, draft_eval_net_every=4)
# The GPU smoke (M6 part 3): the 4v4 run's networks and search at a few events per iteration, modest
# concurrency (other runs share the GPU), small evaluations, the play network's on the Mac as the run's
# (ENGINE.md 48); the play network from --resolver-init.
PRESETS['team_draft-gpu-smoke'] = dict(
    PRESETS['team_draft-4v4'], iters=3, games=8, conc=16, eval_games=4, eval_random_games=2, elo_games=2,
    elo_opponents=2, ref_games=4, min_window_samples=0, draft_eval_net_every=2, resolver_conc=96, pending_max=0,
    resolver_cfg={'preset': 'mtg-4', 'conc': 96, 'eval_games': 8, 'eval_random_games': 4, 'elo_games': 4,
                  'ref_games': 8, 'min_window_samples': 0, 'eval_every': 1, 'eval_remote': 'mac'})
# The CPU smoke (M6 part 3): 2v2 events (4 seats, 4 matches each: both rotations) with tiny token
# networks for both games, few simulations, a few events per iteration; no GPU, everything evaluated here
# (the remote's end-to-end check adds "eval_remote": "mac" to its resolver_cfg, ENGINE.md 48).
# Remote self-play on the Mac (docs/ENGINE.md 52, 56, zero-core docs/az.md 5.3 and 11.6), opt-in: the
# MacBook and the desktop pull an iteration's games from one shared queue (zero-core's zero/workqueue.py),
# each with its measured throughput's share in flight, all with the run's checkpoint i-1 (the Mac's
# samples come back as compressed shards into data/iter_i/), or in a co-training run the Mac plays a
# share of the play network's queued matches. mtg-4-mac: mtg-4 with the Mac (its 600 matches an
# iteration are the total of both machines since ENGINE.md 56: the same data per iteration, sooner);
# team_draft-4v4-mac: team_draft-4v4 with the play network's
# matches on the Mac too, and the draft network's evaluation whose matches the play network plays
# (eval_yard_net: run setting draft_eval_net_remote, ENGINE.md 53). The run's checkout needs `bash tools/mac.sh --eval-checkout` before it starts
# (the same checkout as the evaluations). A running run turns it on at a restart with a flag
# (ENGINE.md 52.5): presets fill only settings a run has not saved.
PRESETS['mtg-4-mac'] = dict(PRESETS['mtg-4'], selfplay_remote='mac')
PRESETS['team_draft-4v4-mac'] = dict(
    PRESETS['team_draft-4v4'], resolver_cfg=dict(PRESETS['team_draft-4v4']['resolver_cfg'], selfplay_remote='mac'),
    draft_eval_net_remote='mac')
PRESETS['team_draft-smoke'] = dict(
    game='team_draft', spec=SPEC_DRAFT_RUN, players=[4], iters=2, games=4, conc=4, sims=8, sims_fast=2, p_full=0.25,
    temp_moves=1000, policy_target='cq', arch='tokens', hidden=32, blocks=1, heads=2, ff=64, batch=64, min_steps=10,
    lr_warmup_steps=0, min_window_samples=0, yardstick='consensus', eval_games=4, eval_sims=4, eval_random_games=2,
    elo_games=2, ref_games=4, threads=2, max_steps=20_000, resolver='mtg', resolver_conc=16, pending_max=0,
    draft_eval_net_every=2,
    resolver_cfg={'preset': 'mtg-smoke', 'spec': SPEC_BO3, 'eval_spec': eval_spec(SPEC_BO3), 'arch': 'tokens',
                  'hidden': 32, 'blocks': 1, 'heads': 2, 'ff': 64, 'conc': 16, 'sims_minor': 2, 'max_steps': 60_000,
                  'eval_games': 4, 'eval_random_games': 2, 'elo_games': 2, 'ref_games': 4})

# The Legacy Izzet Delver mirror (docs/ENGINE.md 54, DESIGN.md 8): both seats the pinned 60 of
# data/decks/izzet_delver_8016541.json (i_b_TRUE, Legacy Challenge 32, 2026-10-23, 1st), best-of-one,
# no sideboards, the London mulligan, a draw after 60 turns; constructed play's card table (the cube's
# cards and Murktide Regent, Prismari Charm). Self-play and every evaluation (the yardstick, the M7c
# heuristic playing the same deck; random; Elo between iterations) play that one spec: the decks are
# fixed, so the evaluation spec is the spec. Otherwise mtg-3's settings (the last best-of-one run): the
# token network 128 x 4 on layout v5 (v4 until ENGINE.md 60; the legacy cards' identities 546..547 are in the free range),
# 64 / 16 simulations, mana payments at 4, completed-Q targets, 600 games an iteration (ENGINE.md 54.6
# for the measured cost and the configuration recommended while td1 holds the GPU).
SPEC_DELVER = decklists.mirror_spec(decklists.IZZET_DELVER, max_turns=60)
# The run's own delverai publisher (docs/ENGINE.md 163, mtgz.az.publish): on in every delver-mirror* preset (the
# supervisor starts it with the run and it ends with the run); the smoke presets leave it off.
# The run's standing yardsticks (docs/ENGINE.md 164, mtgz.az.yardsticks): every evaluated checkpoint's paired best-of-one
# head-to-heads against the run's anchors and its generation 0, and the canary library - on in every delver-mirror*
# preset (the run's companion beside the publisher measures them), off in the smokes.
PRESETS['delver-mirror'] = dict(PRESETS['mtg-3'], spec=SPEC_DELVER, eval_spec=SPEC_DELVER, publish=dict(DELVER_PUBLISH),
                                yardsticks=dict(DELVER_YARDSTICKS))
# the end-to-end check of the mirror on CPU (mtg-smoke's tiny network and sims)
PRESETS['delver-smoke'] = dict(PRESETS['mtg-smoke'], spec=SPEC_DELVER, eval_spec=SPEC_DELVER)
# Forgetful Fish (docs/ENGINE.md 281, DESIGN.md 10): one shared 80-card library and one shared graveyard (the list of
# the mtg-bot fork's Forgetful Fish), best-of-one, the London mulligan and the format's free mulligan; the engine plays
# the list's supported cards (all of them once the port is done). The decks are fixed, so the evaluation spec is the
# spec; the yardstick is the M7c heuristic playing the same library. Otherwise the Delver mirror's settings (mtg-3's:
# the token network 128 x 4 on layout v8, 64 / 16 simulations, 600 games an iteration), which run on one laptop with an
# 8 GB GPU (~1,000 Delver games an hour there).
SPEC_FISH = decklists.fish_spec(max_turns=60)
PRESETS['fish'] = dict(PRESETS['mtg-3'], spec=SPEC_FISH, eval_spec=SPEC_FISH)
# the end-to-end check of Fish on CPU (mtg-smoke's tiny network and sims)
PRESETS['fish-smoke'] = dict(PRESETS['mtg-smoke'], spec=SPEC_FISH, eval_spec=SPEC_FISH)
# The mirror's best-of-three (docs/ENGINE.md 120, DESIGN.md 8 D3): constructed best-of-three with sideboarding, both
# seats the pinned 75 (each pool exactly the 75, every deck after sideboarding exactly 60 of it); game 1 plays the mains
# with open decklists, each later game's 60 is hidden from the other player, whose search deals it from the constructed
# prior (uniform over the number of swaps, then over the decks: ENGINE.md 120.2) conditioned on what it saw this game.
# Self-play and evaluation play the same matches (the evaluation spec is the spec). The deck target (docs/ENGINE.md
# 102.4: the opponent's unseen cards by identity) is trained (aux_deck_w, as the EoE presets) and the search deals the
# opponent's hidden 60 by its prediction (the deck tilt at 1 in self-play and evaluation, ENGINE.md 106; nothing to tilt
# in game 1); the deck reader is not on. A match is up to three games: the step cap x 3. Every card of the 75 is supported
# (the five sideboard cards outside the cube: ENGINE.md 122), so both presets play the full 75. Each game of a match is
# its own episode, its rows labelled by that game's outcome (`"game_episodes": true` in the spec and so in the evaluation
# spec, ENGINE.md 121; the user's decision of 2026-11-11, on in the presets since 129.2): self-play still plays matches
# and evaluation measures the match win rate, with the games' numbers beside it. Post-sideboard games only (`"start_game":
# 2`, ENGINE.md 130; the user's decision of 2026-11-12): game 1 is not played - with both 75s public and game 1 always the
# mains it tells nothing about the decks, and the Delver network plateaued at best-of-one play -, every match starts at
# the sideboarding before game 2 with game 1's result drawn (each seat 1/2), so every row is a game 2's or 3's (about 1.5
# games a match); the match win rate counts that drawn game 1, the games' numbers (`per_game`) are the measure. The
# sideboarding yardstick: `python -m mtgz.az.keep_h2h <checkpoint>` (one side keeps its 60 at every sideboarding).
_DELVER_BO3 = dict(aux_deck_w=0.5, selfplay_belief_tilts={'deck': 1.0}, eval_belief_tilts={'deck': 1.0}, max_steps=60_000)
SPEC_DELVER_BO3 = decklists.mirror_bo3_spec(decklists.IZZET_DELVER, max_turns=60, game_episodes=True, start_game=2)
PRESETS['delver-mirror-bo3'] = dict(PRESETS['delver-mirror'], spec=SPEC_DELVER_BO3, eval_spec=SPEC_DELVER_BO3, **_DELVER_BO3)
# the end-to-end check on CPU: the same spec (the full 75, one episode per game) with mtg-smoke's tiny network and sims
PRESETS['delver-bo3-smoke'] = dict(PRESETS['delver-smoke'], spec=SPEC_DELVER_BO3, eval_spec=SPEC_DELVER_BO3, **_DELVER_BO3)
# Forced deck variety (docs/ENGINE.md 154, the user's decisions of 2026-11-13; hub design note
# delver_bo3_forced_variety_design_2026-11-13): delver-mirror-bo3 with dealt decks in self-play - in half the matches one
# seat (each 1/2) has its 60 for games 2 and 3 dealt from its 75 (1 to 8 swaps against the main, uniform over the count,
# then over the 60s; each game's deal independent) instead of sideboarding, public to both players, so the network plays
# - and its value net learns the worth of - its sideboard cards. The evaluation spec is delver-mirror-bo3's (never
# dealt), as are keep_h2h's, the census's and the recorded matches' (`evaldecks.undealt`).
SPEC_DELVER_BO3_DEALT = decklists.mirror_bo3_spec(decklists.IZZET_DELVER, max_turns=60, game_episodes=True, start_game=2,
                                                  dealt_decks={'p': 0.5, 'swaps': [1, 8]})
PRESETS['delver-mirror-bo3-dealt'] = dict(PRESETS['delver-mirror-bo3'], spec=SPEC_DELVER_BO3_DEALT, eval_spec=SPEC_DELVER_BO3)
# Wide 60 variety and the in-run matchup model (docs/ENGINE.md 168; the run pb3, user-approved 2026-11-15): each seat's
# 60 is dealt on its own with probability 0.85 (swaps uniform over 0..15, then uniform: the constructed prior's base,
# so a dealt 60 is distributed as the opponent prior), the rest sideboard - by search until the matchup model's first
# version, then by its choice table (teacher decisions: the table's 60 played and recorded as the policy target). The
# model (mtgz.az.matchup) is retrained in the background every 4 iterations on the run's logged games (the newest 32
# iterations, the newest 2 validating, half-life 16). The evaluation spec is delver-mirror-bo3's (no deal, no table).
SPEC_DELVER_BO3_VARIED = decklists.mirror_bo3_spec(decklists.IZZET_DELVER, max_turns=60, game_episodes=True, start_game=2,
                                                   dealt_decks={'p': 0.85, 'swaps': [0, 15], 'per_seat': True})
# (min_window 8, the table's 0.005-nat gain threshold, swaps only past 2 standard errors and 20 bootstrap members: the
# guards proposed for the first versions' noise, pending the user's approval, docs/ENGINE.md 168.6)
_MATCHUP = dict(matchup_every=4, matchup_window=32, matchup_min_window=8, matchup_val_iters=2, matchup_half_life=16.0,
                matchup_threads=4, matchup_worlds=8000, matchup_table_min_gain=0.005, matchup_swap_z=2.0, matchup_members=20)
PRESETS['delver-mirror-bo3-varied'] = dict(PRESETS['delver-mirror-bo3'], spec=SPEC_DELVER_BO3_VARIED,
                                           eval_spec=SPEC_DELVER_BO3, **_MATCHUP)
# its CPU smoke: delver-bo3-smoke's network and sims, a retrain every iteration from the second
PRESETS['delver-bo3-varied-smoke'] = dict(PRESETS['delver-bo3-smoke'], spec=SPEC_DELVER_BO3_VARIED,
                                          eval_spec=SPEC_DELVER_BO3, **dict(_MATCHUP, matchup_every=1, matchup_min_window=2,
                                                                            matchup_val_iters=1, matchup_worlds=1000,
                                                                            matchup_members=5))

# The three-deck Legacy metagame (docs/ENGINE.md 176): ONE network learns all 9 ordered (my deck, opponent's deck) cells
# of Izzet Delver, Legacy Doomsday and Sneak and Show, mirrors included. One spec plays every pairing: each game's
# (p0's deck, p1's deck) is drawn by the engine from the game's seed, uniform over the 9 cells (`"metagame"`,
# decklists.metagame_spec), so every machine - this desktop, the Mac, the farm's release worker, the replays and the
# trainer's replay path - plays the same pairing for a seed. The first phase is best-of-one with open decklists: the
# three mains (no sideboards, as the Delver mirror's best-of-one spec). Every evaluation (the heuristic yardstick playing
# the same pairing, random, zero-core's Elo between iterations) plays the same spec - each evaluation game a pairing of
# its seed -, so the evaluation spec is the spec; the per-cell yardstick is its own lane's (mtgz.az.yardsticks is not
# touched here). Every game's pairing is in the run's game log (<run>/games/: "kind": "bo1" lines with "pairing") and
# in each game record (`record_setup`'s "pairing").
# The training settings are the Delver line's best-of-one preset, `delver-mirror` (mtg-3's: the 128 x 4 token network,
# 64 / 16 simulations, mana payments at 4, completed-Q targets, 600 games an iteration, GPU inference and training) -
# the settings the Delver mirror's best-of-one runs started from, on the same three decks' table - with the metagame
# publisher (`publish` = META3_PUBLISH since 2026-11-21, docs/ENGINE.md 224: every metagame run and every fork of one
# appears on the Delver AI site unless it says otherwise) and WITHOUT the Delver mirror's standing yardsticks
# (`yardsticks`: its anchors and canary library). A launch adds its own flags as the Delver runs did (network size,
# evaluation cadence, remotes, the publisher's title).
SPEC_META3 = decklists.metagame_spec(decklists.META3, fmt='bo1', max_turns=60)
PRESETS['legacy-meta3'] = dict(PRESETS['delver-mirror'], spec=SPEC_META3, eval_spec=SPEC_META3,
                                publish=dict(META3_PUBLISH), yardsticks={})
# the end-to-end check on CPU: the same spec with mtg-smoke's tiny network and sims (as delver-smoke)
PRESETS['legacy-meta3-smoke'] = dict(PRESETS['mtg-smoke'], spec=SPEC_META3, eval_spec=SPEC_META3)
# The Doomsday warm-up ("training wheel", docs/ENGINE.md 180, mtgz.az.forced_find): legacy-meta3 with the forced find in
# the SELF-PLAY spec only - a share p of Doomsday's resolutions must put Thassa's Oracle in the pile (its last pick, when
# the network chose none, has none in hand and one can be found; every other pick and the order the network's) - and p
# turned down by the run setting `forced_find_schedule` through the selfplay_specs hook: here 1.0 at iteration 0 to 0.0
# at iteration 100, linear (`from` the first iteration of the ramp: set it to a copied fork's first iteration; `iters` 0
# holds `start`). The evaluation spec is legacy-meta3's (no forced find), the weights uniform: the launch sets the
# weights, the length (`--forced-find-schedule '{"start": 1.0, "end": 0.0, "from": 0, "iters": N}'`) and the rest.
SPEC_META3_DDWHEEL = with_forced_find(SPEC_META3, 1.0)
DDWHEEL_SCHEDULE = {'start': 1.0, 'end': 0.0, 'from': 0, 'iters': 100}
PRESETS['legacy-meta3-ddwheel'] = dict(PRESETS['legacy-meta3'], spec=SPEC_META3_DDWHEEL, eval_spec=SPEC_META3,
                                       forced_find_schedule=dict(DDWHEEL_SCHEDULE))
# its CPU smoke: legacy-meta3-smoke with the forced find, 1.0 -> 0.5 over its 3 iterations (forced and free resolutions)
PRESETS['legacy-meta3-ddwheel-smoke'] = dict(PRESETS['legacy-meta3-smoke'], spec=SPEC_META3_DDWHEEL, eval_spec=SPEC_META3,
                                             forced_find_schedule={'start': 1.0, 'end': 0.5, 'from': 0, 'iters': 2})

# The stew's specialists (docs/ENGINE.md 239, 223): ONE pairing {A, B} of the metagame's 75s, self-played as FULL
# best-of-three matches (game 1 played, "start_game" 1; each game its own episode) with sideboarding learned pb3's way
# (docs/ENGINE.md 168): every seat's 60 dealt on its own with probability 0.85 from ITS OWN 75 (swaps uniform over
# 0..15, then uniform), the rest sideboard - by search until the pairing's matchup model publishes, then by its choice
# tables (one per deck, keyed by the deck so it follows the deck to its seat; teacher decisions). The spec is the
# best-of-three metagame restricted to the pairing (decklists.pairing_spec: decks [A, B], weights [[0, 1], [1, 0]]; a
# mirror decks [A], weights [[1]]), so each match is exactly its pairing's fixed match of the seed. A pairing with the
# Doomsday deck keeps the meta3 run's forced find (its "forced_find" key; p 0.0 by default: the meta3 run's schedule
# reached 0 at its iteration 61) beside the dealt decks. The network and training settings are the meta3 run's
# (legacy-meta3-ddwheel with its launch's settings: the 128 x 8 token network, reuse 2.0, lr 1e-4 flat, 64 / 16
# simulations, window 6, 30,000 samples at least; the run-specific ones - farm pools, anchors, yardsticks, evaluation
# cadence, the run's length and seed - are the stew orchestrator's), with best of three's deck tilt and deck target
# (delver-mirror-bo3's) and pb3's matchup settings (user-approved guards, docs/ENGINE.md 168.6). The evaluation spec is
# the same spec without dealt decks, tables and the forced find. `games` an iteration: PAIR_GAMES matches of the
# preset's pairing, Delver-Doomsday (docs/ENGINE.md 239.3's measured decisions per match: 287.2 a best-of-one meta3
# game vs 689.5 a best-of-three Delver-Doomsday match, so 2,444 x 287.2 / 689.5 ~ 1,018 matches give an iteration of the
# meta3 run's rows; the stew sizes each of its pairings from the same table).
_META3_LAUNCH = dict(aux_belief_w=0.25, aux_deck_w=0.5, belief_mix=0.25, blocks=8, conc=1536, cq_c_scale=0.3,
                     eval_belief_tilt=1.0, eval_cache=8192, eval_leaf_value_view='root', eval_select='cq',
                     eval_select_c_scale=0.3, eval_select_min_visits=4, groups=4, infer_precision='bf16', lr=1e-4,
                     lr_min=1e-4, max_steps=60_000, selfplay_belief_tilt=1.0, selfplay_leaf_value_view='root',
                     selfplay_resign_k=3, selfplay_resign_t=0.02, selfplay_view_samples=0.5, sparse=1, threads=16,
                     train_prefetch=2, train_static=1, train_tf32=1, value_q=0.6, value_q_warmup=0, window_cache=1,
                     window_sparse=1, shard_writer_thread=1, shard_writer_queue_mb=2048, game_records=1)
PAIR_DEALT = {'p': 0.85, 'swaps': [0, 15], 'per_seat': True}
# (docs/ENGINE.md 261: the dealt 60s around each seat's choice table instead of its main - `pair_varied_specs(...,
# around='table')`, or `dealt_decks` with 'around'; no preset uses it by default)
DEALT_AROUND = ('main', 'table')
PAIR_GAMES = 1018


def pair_varied_specs(a, b, forced_find_p=0.0, dealt_decks=PAIR_DEALT, max_turns=60, around=None):
    """(the self-play spec, the evaluation spec) of the stew specialist of decks `a`, `b` (names of data/decks/; a == b:
    the mirror) - docs/ENGINE.md 240: decklists.pairing_spec in best-of-three (game 1 played, one episode per game) with
    each seat dealt from its own 75 (`dealt_decks`), and the forced find (Doomsday for Thassa's Oracle at
    `forced_find_p`; None: none) when a deck's 75 holds both (the engine refuses it where it could never apply).
    `around` (docs/ENGINE.md 261): None keeps `dealt_decks` as given; 'main' or 'table' sets its `around` (each dealt 60
    around the seat's main, or its choice table's 60 for the context)."""
    if around is not None:
        if around not in DEALT_AROUND or not dealt_decks:
            raise ValueError(f'around {around!r}: one of {DEALT_AROUND}, with dealt decks (docs/ENGINE.md 261)')
        dealt_decks = dict(dealt_decks, around=around)
    spec = decklists.pairing_spec(a, b, fmt='bo3', max_turns=max_turns, game_episodes=True, start_game=1,
                                  dealt_decks=dealt_decks)
    ff = forced_find_p is not None and any(
        {'Doomsday', "Thassa's Oracle"} <= set(decklists.names(d['main']) + decklists.names(d['sideboard']))
        for d in (decklists.load(a), decklists.load(b)))
    sp = with_forced_find(spec, forced_find_p) if ff else spec
    return sp, eval_spec(sp)


def pair_varied_settings(a, b, forced_find_p=0.0, smoke=False, dealt_decks=PAIR_DEALT, around=None):
    """The settings of the stew specialist of decks `a`, `b` (docs/ENGINE.md 240): `legacy-pair-bo3-varied`'s (or its
    CPU smoke's) with the pairing's specs (`dealt_decks`, `around`: `pair_varied_specs`'s)."""
    sp, ev = pair_varied_specs(a, b, forced_find_p, dealt_decks=dealt_decks, around=around)
    return dict(PRESETS['legacy-pair-bo3-varied-smoke' if smoke else 'legacy-pair-bo3-varied'], spec=sp, eval_spec=ev)


_PAIR_SPEC, _PAIR_EVAL = pair_varied_specs(decklists.IZZET_DELVER, decklists.LEGACY_DOOMSDAY)
PRESETS['legacy-pair-bo3-varied'] = dict(dict(dict(PRESETS['legacy-meta3-ddwheel'], **_META3_LAUNCH), **_DELVER_BO3),
                                         **_MATCHUP, spec=_PAIR_SPEC, eval_spec=_PAIR_EVAL, forced_find_schedule={},
                                         games=PAIR_GAMES)
# its CPU smoke: mtg-smoke's tiny network and sims on the same spec shape, the forced find at p 1.0 (a Doomsday pile
# forced whenever it can be), a retrain every iteration from the second (delver-bo3-varied-smoke's matchup settings)
_PAIR_SMOKE_SPEC, _ = pair_varied_specs(decklists.IZZET_DELVER, decklists.LEGACY_DOOMSDAY, forced_find_p=1.0)
PRESETS['legacy-pair-bo3-varied-smoke'] = dict(dict(PRESETS['mtg-smoke'], **_DELVER_BO3), spec=_PAIR_SMOKE_SPEC,
                                               eval_spec=_PAIR_EVAL,
                                               **dict(_MATCHUP, matchup_every=1, matchup_min_window=2,
                                                      matchup_val_iters=1, matchup_worlds=1000, matchup_members=5))

# Edge of Eternities sealed (DESIGN.md 9, docs/ENGINE.md 101, 105): the game `mtg_eoe` - `mtg` on the EoE card table,
# whose encodings carry the EoE identity space (the set's cards in set order, then its tokens: engine/src/az/eoe_cards.txt,
# eoe_tokens.txt), so a network of its own: its layout `layout_eoe.json` is layout v6 under the name `eoe` with the EoE
# space's card names, and the encoding guard refuses a cube or Delver network (game `mtg`) on it and the reverse. A spec is
# an `mtg` spec with the `"sealed"` key (`mtg` refuses one): each game two pools generated by the `arena` collation (Arena's
# boosters, docs/sealed_data.md), each built by the randomised builder (no human data, ENGINE.md 101.2), best-of-one;
# evaluation on the fixed pairs of the evaluation set (`"decks": "eval"`: `eval_decks` pools-and-builds pairs generated
# from `eval_seed`). Yardsticks: the heuristic improved for EoE (ENGINE.md 103; the Elo anchor) and random. 17lands is a
# yardstick of S5 only (mtgz/sealed/yardstick.py), never in a run. The mixed field (ENGINE.md 107.1, the user's decision of
# 2026-11-10): `best_share` 0.5 - per game and seat, the deck is the builder's best guess (every random choice at its most
# likely value: the strongest pair, 17 lands, no splash, no curve tilt, the spells greedy by weight) half the time, an
# exploratory build of the randomised builder the other half; the hidden-decklist prior samples the same mixture. Every
# finished game's decks, modes and result go to the run's game log (<run>/games/, mtgz.sealed.games).
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'layout_eoe.json'), encoding='utf-8') as _f:
    LAYOUT_EOE = json.load(_f)
SPEC_EOE = ('{"sealed": {"set": "eoe", "collation": "arena", "best_share": 0.5}, "max_turns": 60, "eval_decks": 64, '
            '"eval_seed": 1}')
EVAL_SPEC_EOE = eval_spec(SPEC_EOE)
# Both presets play hidden decklists (the sealed spec's default, docs/ENGINE.md 102: the search deals the opponent's
# unseen deck from the sealed prior) and train the deck target with its reader (docs/ENGINE.md 105.5: aux_deck_w, the
# reader over the EoE identities of the opponent's shown cards and the public counts, fed into the trunk) and the belief
# head (the auxiliary head covers both targets: 2,048 outputs).
# the end-to-end check on CPU: mtg-smoke's tiny network and sims on EoE sealed
# (the deck tilt at 1 in both seats, docs/ENGINE.md 106: the smoke exercises the search's deck-tilted deal and its
# root belief rows)
PRESETS['eoe-smoke'] = dict(PRESETS['mtg-smoke'], game='mtg_eoe', spec=SPEC_EOE, eval_spec=EVAL_SPEC_EOE, arch='tokens',
                            hidden=32, blocks=1, heads=2, ff=64, sims_minor=2, aux_belief_w=0.5, aux_deck_w=0.5,
                            reader_deck=1, selfplay_belief_tilts={'deck': 1.0}, eval_belief_tilts={'deck': 1.0})
# the first real run (S3): the token network 128 x 4 (the Delver line's start) on mtg-3's settings (GPU inference and
# training, 64 / 16 simulations, mana payments at 4, completed-Q targets, 600 games an iteration, lr 1e-3, evaluation
# every iteration: 100 games against the heuristic and 50 against random at 32 simulations on the evaluation pairs, Elo
# against the 2 previous checkpoints) with what the Delver line measured on this desktop since (ENGINE.md 54.6, 82, 86,
# 93; runs/r3-deep128x8-2410): sparse batches and windows, the window cache and prefetch, the shard writer thread, the
# evaluation cache, cq scale 0.3, value targets 0.6 search estimate, the cq move rule in evaluation; the belief head on
# (aux_belief_w 0.25, as the Delver line), the deck target 0.5 with its reader; the search deals the opponent's deck by
# the deck prediction at the deck tilt 1 in self-play and evaluation, the spec's default floor of 16 effective decks of 32
# (ENGINE.md 106.6: a first value, to be A/B'd; the hand's tilt off). Sparse shards are a launch flag (--shard-sparse 1: presets leave it off, ENGINE.md 94)
# Run 2's deck choice (docs/ENGINE.md 107.2): self-play's seats choose their decks among K = 32 candidate builds of their
# pools (the best guess and 31 randomised builds) by the network's value of the game started with each (zero-core value
# choices: 8 worlds, temperature 0.03), a 0.1 share of seats playing a random candidate instead; never recorded. Evaluation
# keeps run 1's spec (the fixed evaluation pairs, no choice: the Elo pool and yardsticks continue); the picked build is
# measured by `mtgz.sealed.compare choice` (paired races against random builds of the same pool).
DECK_CHOICE = {'k': 32, 'explore': 0.1}
SPEC_EOE_CHOICE = json.dumps(dict(json.loads(SPEC_EOE), sealed=dict(json.loads(SPEC_EOE)['sealed'], deck_choice=DECK_CHOICE)))
PRESETS['eoe-1'] = dict(PRESETS['mtg-3'], game='mtg_eoe', spec=SPEC_EOE, eval_spec=EVAL_SPEC_EOE, sparse=1,
                        window_sparse=1, window_cache=1, train_prefetch=2, shard_writer_thread=1,
                        eval_cache=8192, cq_c_scale=0.3, value_q=0.6, eval_select='cq', aux_belief_w=0.25,
                        aux_deck_w=0.5, reader_deck=1, selfplay_belief_tilts={'deck': 1.0},
                        eval_belief_tilts={'deck': 1.0})
# run 2 (docs/ENGINE.md 107.2): eoe-1 with the deck choice in self-play - a fork of run 1 at the iteration chosen to
# turn it on (its value head's then; `tools/fork_run.py`), not a fresh start
PRESETS['eoe-2'] = dict(PRESETS['eoe-1'], spec=SPEC_EOE_CHOICE, selfplay_value_choice_worlds=8,
                        selfplay_value_choice_temp=0.03)
# the deck choice end to end on CPU: eoe-smoke with 8 candidates, 4 worlds
PRESETS['eoe-choice-smoke'] = dict(PRESETS['eoe-smoke'], spec=json.dumps(dict(json.loads(SPEC_EOE), sealed=dict(
    json.loads(SPEC_EOE)['sealed'], deck_choice={'k': 8, 'explore': 0.1}))), selfplay_value_choice_worlds=4,
                                   selfplay_value_choice_temp=0.03)
# Run 2 with the deck choice by the evaluator (docs/ENGINE.md 112): each self-play seat scores its own pool's K = 32
# candidates with the deck evaluator's export (ENGINE.md 111.6; the engine's scorer, no Python in self-play) and plays
# the best, a 0.1 share a random candidate; the hidden decklists' prior of a choosing seat chooses the same way. The
# evaluator (the set kind) is retrained every 4 iterations by a background CPU job on the run's newest games (8
# iterations at first, then up to 40, weighted by recency with a half-life of 40 iterations - v2's pick, ENGINE.md 111;
# the last 2 validate) and published as <run>/evaluators/v<iter>.json, used from the next phase (`mtgz.sealed.rolling`); the deck-choice
# evaluation (64 games: the network chooses from the fixed evaluation pools by its iteration's evaluator, the heuristic
# plays its best guess) beside run 1's evaluations, unchanged. The spec's evaluator file is the run's first version: a
# launch names it (`--spec`; EVALUATOR below is a placeholder the launch replaces, ENGINE.md 112 has the command).
# Evaluation on the Mac every second iteration (`--eval-remote mac --eval-every 2`, ENGINE.md 109.3) is the launch's.
# The win % against real decks (ENGINE.md 113, a yardstick only) every 40th iteration (113.3's cadence for the Mac),
# our decks built by the evaluator the iteration's self-play chose by ('run_evaluator', ENGINE.md 126).
EVALUATOR_PLACEHOLDER = '<the deck evaluator export: python -m mtgz.sealed.evaluator export ...>'
SPEC_EOE_EVAL_CHOICE = json.dumps(dict(json.loads(SPEC_EOE), sealed=dict(
    json.loads(SPEC_EOE)['sealed'], deck_choice={'k': 32, 'explore': 0.1, 'by': 'evaluator',
                                                 'evaluator': EVALUATOR_PLACEHOLDER})))
PRESETS['eoe-2e'] = dict(PRESETS['eoe-1'], spec=SPEC_EOE_EVAL_CHOICE, evaluator_every=4, evaluator_window=40,
                         evaluator_min_window=8, evaluator_val_iters=2, evaluator_kind='set', evaluator_half_life=40.0,
                         evaluator_threads=4, deckchoice_eval_games=64, real_decks_every=40,
                         real_decks_builder='run_evaluator')
# the same end to end on CPU (ENGINE.md 112's smoke): eoe-smoke, K = 8, a retrain every iteration on the 2 newest; the
# real-deck yardstick off (`--real-decks-every N` turns it on: 2 pools x 2 games, ENGINE.md 126's smoke)
PRESETS['eoe-2e-smoke'] = dict(PRESETS['eoe-smoke'], spec=json.dumps(dict(json.loads(SPEC_EOE), sealed=dict(
    json.loads(SPEC_EOE)['sealed'], deck_choice={'k': 8, 'explore': 0.1, 'by': 'evaluator',
                                                 'evaluator': EVALUATOR_PLACEHOLDER}))),
                               evaluator_every=1, evaluator_window=2, evaluator_min_window=2, evaluator_val_iters=1,
                               evaluator_kind='set', evaluator_half_life=40.0, evaluator_threads=2, deckchoice_eval_games=4,
                               real_decks_builder='run_evaluator', real_decks_pools=2, real_decks_games=2)

# Layout v7 (ENGINE.md 125.12): the `mtg` game's rows have tail tokens and pointer overrides, whose shards are sparse
# only (format v2, zero-core R8: a dense shard would drop them), so every `mtg` preset writes sparse shards. (Its MLP
# presets, mtg-1 and mtg-2-mlp, layout v6's, are refused on v7 at the start: an MLP takes no tail tokens, R4.)
# Layout v8 (ENGINE.md 236) is every MTG preset's: `game='mtg'` - a new run records `game_layout` 8 at its first start (a
# run made before saved `mtg` without one: it stays `mtg_v7`, zero.run's resolve_run_game; presets never set game_layout).
for _p in PRESETS.values():
    if _p.get('game') in MTG_GAMES:
        _p['shard_sparse'] = 1

# a rented GPU box's self-play settings (tools/vast.py, docs/ENGINE.md 97): one worker process, CUDA inference with
# token CUDA graphs, the Delver line's 16 threads x 3 groups and 1,536 games in flight (the box's bench: ~25 games/s,
# GPU-bound from 16x3, E:/mtg-zero-scratch/vast-test/NOTES.md); sparse batches
VAST_SELFPLAY = {'infer_device': 'cuda', 'train_device': 'cuda', 'conc': 1536, 'threads': 16, 'groups': 3,
                 'shard_rows': 8192, 'sparse': 1}


# The MacBook (remote 'mac', tools/mac.sh): its ssh target and home directory are the machine's own settings, never
# committed (zero.local_config: MTGZ_MAC / MTGZ_MAC_HOME in ~/.config/zero/local.env; AGENTS.md "Private details").
# Unset: the ssh alias `mac` and /Users/<the target's user> (a machine without a Mac never uses the remote).
MAC_HOST = local_config.get('MTGZ_MAC', 'mac')
MAC_HOME = local_config.get('MTGZ_MAC_HOME') or f"/Users/{MAC_HOST.split('@')[0] if '@' in MAC_HOST else 'user'}"
MAC_PYTHON = f'{MAC_HOME}/.venvs/dominion-zero/bin/python'      # (the venv: torch CPU/MPS, numpy, psutil; tools/mac.sh)


def vast_remote(box, host=None):
    """The rented box `box` (`python tools/vast.py rent <box>` + `prep <box> --checkout <the run's checkout>`, ssh alias
    mtgz-<box>) as a RunCommitRemote: its checkout ~/mtg-zero-wt/run-<sha12> of exactly the run's commit."""
    return RunCommitRemote(ROOT, host=host or f'mtgz-{box}', home='/root', python='/usr/bin/python',
                           workdir='/root/mtgz-remote', env={'ZERO_TOKEN_GRAPHS': '1'},
                           prepare=f'python tools/vast.py prep {box}',
                           overrides={'infer_device': 'cuda', 'train_device': 'cuda', 'threads': 16, 'groups': 3,
                                      'sparse': 1},
                           selfplay={'workdir': '/root/mtgz-selfplay', 'procs': 1, 'nice': 0,
                                     'env': {'ZERO_TOKEN_GRAPHS': '1'}, 'overrides': dict(VAST_SELFPLAY)})


# the real-deck yardstick's run settings (docs/ENGINE.md 113; mtgz.sealed.realdecks.DEFAULTS' pools, games, builder)
REAL_DECKS_SETTINGS = {'real_decks_every': 0, 'real_decks_pools': 64, 'real_decks_games': 2, 'real_decks_builder': 'best'}
assert not set(REAL_DECKS_SETTINGS) & set(ROLLING_SETTINGS), 'two features of the package declare one setting'
assert not set(MATCHUP_SETTINGS) & (set(ROLLING_SETTINGS) | set(REAL_DECKS_SETTINGS)), 'two features declare one setting'
assert not set(FORCED_FIND_SETTINGS) & (set(ROLLING_SETTINGS) | set(REAL_DECKS_SETTINGS) | set(MATCHUP_SETTINGS)), 'two features declare one setting'
assert not set(DEALT_SCHEDULE_SETTINGS) & (set(ROLLING_SETTINGS) | set(REAL_DECKS_SETTINGS) | set(MATCHUP_SETTINGS)
                                        | set(FORCED_FIND_SETTINGS)), 'two features declare one setting'

# How the native farm worker treats each of the package's own settings (zero-core GamePackage.setting_classes, its
# docs/az.md 61; docs/ENGINE.md 196): the trainer declares these classes with a run's settings to a worker build that
# announces the feature `setting_classes`, which then takes a trainer-only setting it doesn't know as unused - a new
# trainer-only setting here needs no new worker build. worker/src/main.rs PACKAGE_SETTINGS (what a build itself knows)
# holds the same classes (tests/test_farm_release.py keeps them equal). A new setting: 'trainer' unless the worker's
# self-play reads it ('play': then the worker must implement it, and needs a rebuild anyway).
# The deck evaluator's rolling retrain is 'trainer' (docs/ENGINE.md 279): the selfplay_specs hook names each version in
# the self-play spec, which the farm pool's template follows per gen (zero-core docs/az.md 52) with the version's file
# shipped in the gen's reference set by its content address (docs/az.md 87) - the worker only plays the spec.
SETTING_CLASSES = dict(
    {k: 'trainer' for k in ROLLING_SETTINGS if k.startswith('evaluator_')}, deckchoice_eval_games='trainer',
    **{k: 'trainer' for k in REAL_DECKS_SETTINGS}, **{k: 'trainer' for k in MATCHUP_SETTINGS},
    **{k: 'trainer' for k in FORCED_FIND_SETTINGS}, **{k: 'trainer' for k in DEALT_SCHEDULE_SETTINGS},
    publish='trainer', yardsticks='trainer')

# Every Rust input of the engine (tools/zcache.py's RUST_PATHS; tests/test_gamedb.py keeps them equal): with zero-core's
# crates they name the engine that played a game record (zero-core docs/az.md 59.4, docs/gamedb.md "The engine"): a
# record replays only on that engine
ENGINE_PATHS = ('engine', 'card_ir', 'py', 'worker', 'data', 'Cargo.toml', 'Cargo.lock', '.cargo', 'rust-toolchain',
                'rust-toolchain.toml')

PACKAGE = register(GamePackage(
    'mtgz', 'MTG Zero', ROOT, engine='mtgz._engine', run_module='mtgz.az.run', game='mtg',
    # the belief target (docs/ENGINE.md 66, zero-core docs/az.md 15): the decider's opponent's hand by
    # card identity, learned as a distribution by an auxiliary head (run setting aux_belief_w, 0 = off);
    # replays of a checkpoint with the head show it per network decision (`mtgz.az.belief.render`);
    # the deck target (docs/ENGINE.md 102.4): the opponent's unseen cards by identity (run setting
    # aux_deck_w, 0 = off), the deck reader's target (`mtgz.az.deck_reader`); `mtg_eoe` (docs/ENGINE.md 105)
    # the same targets in the EoE identity space
    aux={'mtg': [{'name': 'belief', 'width': 1024, 'loss': 'multinomial'},
                 {'name': 'deck', 'width': 1024, 'loss': 'multinomial'}],
         'mtg_v7': [{'name': 'belief', 'width': 1024, 'loss': 'multinomial'},
                    {'name': 'deck', 'width': 1024, 'loss': 'multinomial'}],
         'mtg_eoe': [{'name': 'belief', 'width': 1024, 'loss': 'multinomial'},
                     {'name': 'deck', 'width': 1024, 'loss': 'multinomial'}]},
    replay_aux={'mtg': 'mtgz.az.belief:render', 'mtg_v7': 'mtgz.az.belief:render', 'mtg_eoe': 'mtgz.az.belief:render_eoe'},
    # the deck readers (zero-core docs/az.md 36, docs/ENGINE.md 102.4, 105.5): a small branch of the network
    # over the declared bags and globals predicts the `deck` target and feeds the trunk (run settings
    # reader_deck 1 with aux_deck_w > 0; off by default); `mtg_eoe`'s reads the EoE space's identities
    readers=deck_reader.READERS,
    # team_draft's deferred results and its other yardstick (M6 part 3, docs/ENGINE.md 45)
    deferred={'team_draft': 'mtgz.az.drafted:GLUE'},
    # `mtg_eoe`'s two other yardsticks, in this order (docs/ENGINE.md 126): the deck-choice evaluation (112.5,
    # mtgz.sealed.rolling; deckchoice_eval_games 0 = off: it answers None) and the win % against real decks (113)
    evals={'team_draft': 'mtgz.az.human_picks:EVALS',
           'mtg_eoe': {'deckchoice': 'mtgz.sealed.rolling:deckchoice_eval', 'real_decks': 'mtgz.sealed.realdecks:run_eval'}},
    # win % against real players' decks (docs/ENGINE.md 113, mtgz.sealed.realdecks): an EoE run's extra evaluation, a
    # yardstick only (never a training signal, deck choice, evaluator target, model selection or best.pt), OFF by
    # default; real_decks_every N > 0 runs it on the evaluated iterations that are multiples of N (zero-core docs/az.md
    # 40: `evals_every`), real_decks_pools test pools of 17lands Premier Sealed x real_decks_games games each, our deck
    # by real_decks_builder ('best' = the builder's best guess; 'value', 'evaluator:PATH', 'module:attr')
    evals_every={'real_decks': 'real_decks_every'},
    # the game log of a remote evaluation (docs/ENGINE.md 109): the evaluating process on the remote logs the games
    # it plays to the mirror (mtgz.az.mac.eval_log), and zero.remote copies the files into the run's games/
    remote_eval_files={'mtg_eoe': [REMOTE_EVAL_LOG]},
    # the deck choice by the evaluator, retrained inside the run (docs/ENGINE.md 112, zero-core docs/az.md 40): the
    # package's run settings (evaluator_every 0 and deckchoice_eval_games 0: off), each self-play phase's spec naming
    # the run's newest evaluator version, the deck-choice evaluation (a yardstick: None when off) and its evaluator
    # file shipped to a remote evaluation; the package's run settings are both features' (every one off by default)
    # `mtg`'s hook keeps the run's spec and refuses one with "keep_deck" (an evaluation setting, docs/ENGINE.md 147.4)
    # the run's own delverai publisher (docs/ENGINE.md 163): the run setting `publish` (a dict of the publisher's
    # options, {} = off; on in the delver-mirror* presets), the supervisor's companion process made of it, and a
    # fork's (a side run, its fork record for the lineage)
    # and the run's standing yardsticks (docs/ENGINE.md 164: the run setting `yardsticks`, {} = off; on in the
    # delver-mirror* presets), measured by a second companion process: mtgz.az.companions composes the two
    # the matchup model of a constructed best-of-three mirror and sideboarding by its choice table (docs/ENGINE.md 168,
    # mtgz.az.matchup: matchup_every 0 = off), through `mtg`'s selfplay_specs hook; and the forced find's schedule
    # (docs/ENGINE.md 180, mtgz.az.forced_find: forced_find_schedule {} = off), through the same hook after it; and the
    # dealt share's schedule (docs/ENGINE.md 276, mtgz.az.dealt_schedule: dealt_decks_schedule {} = off), between them
    settings=dict(ROLLING_SETTINGS, **REAL_DECKS_SETTINGS, **MATCHUP_SETTINGS, **FORCED_FIND_SETTINGS,
                  **DEALT_SCHEDULE_SETTINGS, publish={}, yardsticks={}),
    setting_classes=SETTING_CLASSES,
    companion='mtgz.az.companions:companion', on_fork='mtgz.az.publish:on_fork',
    # the published farm build of this checkout's commit (docs/ENGINE.md 218, zero-core docs/az.md 70): a run whose
    # self-play stays here beside one says why (selfplay_local_reason) at its first start
    farm_build='mtgz.az.farm_builds:published_for_run',
    engine_paths=ENGINE_PATHS,
    # zero.h2h's farm backend (docs/ENGINE.md 217, zero-core docs/az.md 69): `python -m mtgz.az.h2h` plays on zero-farm
    # when the farm can play exactly the match (--backend auto, the default), else here - decided before any game
    h2h_backend='mtgz.az.h2h_farm:BACKEND',
    # `mtg` = layout v8; `mtg` without a layout record (everything made before it) = `mtg_v7` (ENGINE.md 236.9)
    game_aliases=GAME_ALIASES,
    selfplay_specs={'mtg_eoe': 'mtgz.sealed.rolling:selfplay_spec', 'mtg': 'mtgz.az.decklists:selfplay_spec',
                    'mtg_v7': 'mtgz.az.decklists:selfplay_spec'},
    # a multi-source distillation's row selector (zero-core docs/az.md 76, docs/ENGINE.md 239.1): a metagame run's
    # rows by the acting player's deck and the pairing ({"actor"}, {"pairing"}, {"not_pairing"}), read exactly from
    # each row's bags (mtgz.az.rowselect)
    row_selectors={'mtg': 'mtgz.az.rowselect:row_select', 'mtg_v7': 'mtgz.az.rowselect:row_select'},
    # the single games of one game id (zero-core docs/az.md 82, docs/ENGINE.md 256): 1 for a best-of-one spec, asked of
    # the engine; a best-of-three match is counted from its record's episodes (`game_episodes`) or not at all
    id_games=single_games.ID_GAMES,
    remote_eval_inputs={'mtg_eoe': 'mtgz.sealed.rolling:remote_eval_inputs'},
    # the farm's spec of an EoE deck choice by an evaluator (docs/ENGINE.md 279, zero-core docs/az.md 87): the export's
    # path replaced by its content address, the file shipped in each gen's reference set
    spec_assets={'mtg_eoe': 'mtgz.sealed.assets:farm_spec'},
    specs={'mtg': SPEC, 'mtg_v7': SPEC, 'team_draft': SPEC_DRAFT, 'mtg_eoe': SPEC_EOE}, dashboard_port=5340, hub_id='mtg_zero',
    env_prefix='MTGZ', presets=PRESETS,
    tokens={'mtg': LAYOUT_V8, 'mtg_v7': LAYOUT, 'team_draft': LAYOUT_DRAFT, 'mtg_eoe': LAYOUT_EOE},
    eval_specs={'mtg': eval_spec, 'mtg_v7': eval_spec, 'mtg_eoe': eval_spec},
    # remote evaluation (run setting eval_remote='mac', zero.remote; docs/ENGINE.md 44): the MacBook
    # (M4 Max, 16 cores, no CUDA) evaluates with exactly the run's code: its checkout
    # ~/mtg-zero-wt/run-<sha12> of the commit of the run's checkout (`bash tools/mac.sh
    # --eval-checkout` there), checked when the run starts and before every evaluation (mtgz/az/mac.py).
    # CPU inference (MPS: twice the time at these batches of ~6-13 leaves), 3 inference workers of 4
    # torch threads each (ENGINE.md 44.4: the Elo matches 325 s, against 575 s with one worker of 12).
    # Remote self-play (run setting selfplay_remote 'mac', zero.remoteplay; ENGINE.md 50.3, 52): 2 worker
    # processes (one is bound by its own Python loop: 1 / 2 / 3 processes 19.4k / 33.0k / 37.1k leaves/s),
    # each 768 matches in flight, 12 search threads, 4 groups of 192 with 4 inference workers of 3 torch
    # threads (50.3's best), CPU inference, shards of 8192 samples compressed; at nice 5 (above the fuzz
    # farm's and the studies' 19, below anything at normal priority); mirrors in ~/mtgz-selfplay; they
    # back off while an evaluation holds ~/mtgz-remote/.eval.lock (always) or the other games' remotes'
    # locks on the Mac (their evaluations share the cores). Dense network batches on the Mac (sparse 0 whatever the
    # run's setting: its CPU evaluators would densify a sparse batch; not measured there, zero-core run setting sparse)
    remotes={'mac': RunCommitRemote(ROOT, host=MAC_HOST, home=MAC_HOME,
                                    python=MAC_PYTHON,
                                    workdir=f'{MAC_HOME}/mtgz-remote', env={'OMP_NUM_THREADS': '4'},
                                    overrides={'infer_device': 'cpu', 'train_device': 'cpu', 'threads': 12,
                                               'groups': 2, 'infer_workers': 3, 'sparse': 0},
                                    selfplay={'workdir': f'{MAC_HOME}/mtgz-selfplay', 'procs': 2, 'nice': 5,
                                              'locks': [f'{MAC_HOME}/kbz-remote/.eval.lock',
                                                        f'{MAC_HOME}/domz-remote/.eval.lock'],
                                              'env': {'OMP_NUM_THREADS': '3'},
                                              'overrides': {'infer_device': 'cpu', 'train_device': 'cpu', 'conc': 768,
                                                            'threads': 12, 'groups': 4, 'infer_workers': 4,
                                                            'torch_threads': 3, 'shard_rows': 8192, 'sparse': 0}}),
             # a rented GPU box (tools/vast.py, docs/ENGINE.md 97; `vast_remote` above): 'vast' = the box named
             # vast (ssh alias mtgz-vast, or $MTGZ_VAST_HOST); with zero-core's multi-host self-play (ENGINE.md
             # 97.2) any box by name - 'vast:w1' = box w1 (alias mtgz-w1) - and 'gpu:N' = GPU N of this machine
             # (a box with several GPUs: the run trains on GPU 0; LocalGpuRemote). A remote list or the run's
             # selfplay_remotes file names several at once, e.g. 'vast:w1,vast:w2' or 'gpu:1,vast:w1'.
             'vast': vast_remote('vast', host=os.environ.get('MTGZ_VAST_HOST', 'mtgz-vast')),
             'vast:': vast_remote,
             'gpu:': lambda n: LocalGpuRemote(ROOT, n, VAST_SELFPLAY, env={'ZERO_TOKEN_GRAPHS': '1'})},
))
