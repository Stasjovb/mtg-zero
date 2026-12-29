"""Quiz answers as a training shard (stage 2 of backlog item 26): the rows of `export_training.py` written in the run's
own shard layout. It writes one file where it is told to and never into a run: mixing it into training is a separate
step that needs the user's yes.

Each answered spot is replayed in the engine (seed, spec, moves) and becomes one sample, as self-play records one
(`zero.play`): the decider's row (features, tail tokens, pointer overrides), the legal options, and

* `pi`: the blended target (search and people), on each choice's representative action; the other members of a merged
  choice (a second identical "Tap Island", floating mana beside passing) get 0;
* `z` / `sc`: the real game's result and margin, from replaying the rest of the game;
* `q`: the search's win chance at the spot (the result when the spot has none).

No auxiliary targets are written: the trainer masks those losses for a shard without them.

A spot is skipped, with its reason counted, rather than guessed at:

* `unfinished`: its game has no recorded end, so there is no true result to train the value on;
* `replay`: this engine does not reproduce the position or the game's end (a spot from an older engine build).

  python tools/fish_play/export_shards.py --db runs/fish-play/fishplay.db --config runs/fish1/config.json
      --out quiz_shard.npz [--root ENGINE_CHECKOUT] [--weight 0.5] [--min-answers 1] [--user NAME]
"""
import argparse
import collections
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import core  # noqa: E402
from export_training import training_rows  # noqa: E402
from store import Store  # noqa: E402


class Skip(Exception):
    """A spot that cannot become a sample; `reason` is the short name it is counted under."""

    def __init__(self, reason, detail):
        super().__init__(detail)
        self.reason = reason


def step_all(g, actions):
    """Play `actions` on `g`; Skip('replay') at the first one this engine does not allow there."""
    for i, a in enumerate(actions):
        if g.over or a not in g.legal():
            raise Skip('replay', f'move {i} ({a}) is not legal here')
        g.step(a)


def check_position(g, spot):
    """The replayed game is at the spot: same decider, and the same options in the same words."""
    if g.over or g.to_move != spot['seat']:
        raise Skip('replay', 'another player decides here')
    texts = {int(o['a']): o.get('t') for o in core.state_of(g)['decision']['options']}
    want = {int(o['a']): o.get('t') for o in spot['options']}
    if texts != want or set(g.legal()) != set(want):
        raise Skip('replay', 'the options differ')


def record_of(E, rk, row, spot, game):
    """One answered spot -> ((features, options, pi, seat, q, tail, overrides), result, margins); Skip when it cannot
    be rebuilt. `row`: a `training_rows` dict, `game`: the spot's `games` row (or None)."""
    from zero import mcts
    if game is None or not game['over']:
        raise Skip('unfinished', 'the game has no recorded end')
    before = core.unpack_actions(row['actions'])
    whole = core.unpack_actions(game['actions'])
    if whole[:len(before)] != before or game['seed'] != row['seed']:
        raise Skip('replay', "the spot's moves are not the start of its game's")
    g = E.Game('mtg', row['spec'], 2, int(row['seed']))
    step_all(g, before)
    check_position(g, spot)
    seat = row['seat']
    acts = [int(a) for a in g.legal()]
    pi = [float(row['target'].get(a, 0.0)) for a in acts]
    x, tail, ov = mcts.leaf_row(g, seat, rk, opts=True)
    step_all(g, whole[len(before):])
    result = [float(r) for r in g.result()] if g.over else None
    if result is None or result != [float(r) for r in json.loads(game['result'])]:
        raise Skip('replay', "the game does not end as recorded")
    win = (spot['stats'] or {}).get('win')
    return (x, acts, pi, seat, win, tail, ov), result, [g.margin(i) for i in range(2)]


def build_samples(E, store, rows):
    """-> (samples in the driver's format or None, the spot ids written, Counter of skip reasons)."""
    from zero import games, mcts
    from zero.play import _sample_arrays
    from zero.protocol import concat_samples
    rk = mcts.rows_of(games.info('mtg'))
    parts, done, skipped = [], [], collections.Counter()
    for row in rows:
        spot = store.spot(row['spot_id'])
        try:
            rec, result, margins = record_of(E, rk, row, spot, store.game(spot['game_id']))
        except Skip as e:
            skipped[e.reason] += 1
            print(f'skipped {row["spot_id"]}: {e.reason}: {e}', file=sys.stderr)
            continue
        parts.append(_sample_arrays([rec], result, margins, 2, rk))
        done.append(row['spot_id'])
    return (concat_samples(parts) if parts else None), done, skipped


def shard_meta(cfg, **extra):
    """The meta of a run's shard (zero.run.Run.shard_meta), marked as quiz data."""
    from zero import games, package
    from zero.data import shard_format
    info = games.info(cfg['game'])
    return {'game': cfg['game'], **package.layout_stamp(cfg['game']), 'features': info['num_features'],
            'actions': info['num_actions'], 'source': 'fish-quiz', **extra, **shard_format(cfg, info)}


def check_out(path):
    """Refuse a path inside a run's folder (one with a config.json at or above it, next to `data` / `models`)."""
    if not path.endswith('.npz'):
        raise SystemExit('--out: a .npz file')
    if os.path.exists(path):
        raise SystemExit(f'--out: {path} exists already')
    d = os.path.dirname(os.path.abspath(path))
    while True:
        if os.path.isfile(os.path.join(d, 'config.json')) and os.path.isdir(os.path.join(d, 'models')):
            raise SystemExit(f'--out: {d} is a training run; this tool never writes into one')
        up = os.path.dirname(d)
        if up == d:
            return
        d = up


def main(argv=None):
    ap = argparse.ArgumentParser(description='Write answered quiz spots as one training shard (never into a run).')
    ap.add_argument('--db', default='runs/fish-play/fishplay.db')
    ap.add_argument('--config', required=True, help="the run's config.json (read only: its game and shard format)")
    ap.add_argument('--out', required=True)
    ap.add_argument('--root', default=None, help='the checkout whose built engine to use (default: this one)')
    ap.add_argument('--weight', type=float, default=0.5, help="the people's share of the target (0-1)")
    ap.add_argument('--min-answers', type=int, default=1)
    ap.add_argument('--user', default=None, help="only this person's answers")
    a = ap.parse_args(argv)
    check_out(a.out)
    if not os.path.isfile(a.db):
        raise SystemExit(f'--db: no file {a.db}')
    with open(a.config, encoding='utf-8') as f:
        cfg = json.load(f)
    if cfg['game'] != 'mtg':
        raise SystemExit(f"--config: game {cfg['game']!r}; the quiz's positions are 'mtg'")
    E = core.load_engine(a.root)
    st = Store(a.db)
    rows = training_rows(st, a.weight, a.min_answers, a.user)
    s, done, skipped = build_samples(E, st, rows)
    note = ''.join(f', {n} skipped ({why})' for why, n in sorted(skipped.items()))
    if s is None:
        print(f'{len(rows)} answered spots{note}: nothing to write')
        return 1
    from zero.data import write_shard
    n, size = write_shard(a.out, s, shard_meta(cfg, spots=done, weight=a.weight))
    print(f'{n} samples ({size} bytes) -> {a.out}{note}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
