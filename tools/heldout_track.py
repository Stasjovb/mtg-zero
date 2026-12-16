"""Held-out progress tracker (zero-core docs/az.md 20.2): a run's checkpoints scored on one frozen held-out set,
one CSV row per checkpoint, so value and policy learning can be followed across changes the game tests cannot
see through (a new test opponent, a settings switch, a plateau of the Elo yardstick).

  python tools/heldout_track.py --run runs/x --set heldout/x_486.npz --csv heldout/x_486.csv \
      [--from 400] [--every 1] [--device cuda] [--watch 600]

A pass scores the checkpoints `models/iter_NNNN.pt` of the run that the CSV does not hold yet (iterations
>= `--from`, every `--every`-th), oldest first, and appends their rows; nothing else is written and the run is
only read. `--watch N` repeats the pass every N seconds (a pass with nothing new prints nothing): it follows a
live run. One CSV per set: a CSV of another set is refused, and rows are compared only within it (the
rows' own difficulty cancels; zero.heldout).

Columns: iter, seen, value_ce, value_acc, value_brier, policy_ce, policy_top1 (the decision rows'; zero.heldout's
`losses`), view_value_ce, view_value_acc (value-only view rows, when the set has them), decisions, rows, set,
seconds, ckpt. `seen` 1 = the checkpoint trained on the set's rows: a set made from iteration s (its meta's
`heldout.from`) trains checkpoints s .. s + window - 1 (`window` from the run's config.json); compare only
rows with seen 0.

The set's game: zero.heldout's `make` (pinned zero-core) copies the source shards' `game` into the set's meta but
not their `game_layout`, so a set made from shards of an aliased game's current layout resolves to that name's
oldest layout (an MTG set of layout 8 shards: 'mtg_v7', while the run's checkpoints and shards say 'mtg') and
`python -m mtgz.az.heldout eval` refuses it. Here a set without `game_layout` must name the checkpoint's game
before resolution (`game`), and one with it the same resolved game; the encoding is checked as zero.heldout does
(features / actions, the token layout).
"""
import argparse
import csv
import json
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

COLUMNS = ['iter', 'seen', 'value_ce', 'value_acc', 'value_brier', 'policy_ce', 'policy_top1', 'view_value_ce',
           'view_value_acc', 'decisions', 'rows', 'set', 'seconds', 'ckpt']
CKPT = re.compile(r'^iter_(\d+)\.pt$')


def checkpoints(models):
    """[(iter, path)] of a models directory's iteration checkpoints, oldest first (averages, optimizer states and
    other files left out)."""
    out = []
    for name in os.listdir(models):
        m = CKPT.match(name)
        if m:
            out.append((int(m.group(1)), os.path.join(models, name)))
    return sorted(out)


def todo(ckpts, done, start=0, every=1):
    """The checkpoints of `ckpts` to score: iterations >= start, every `every`-th from `start`, not in `done`."""
    every = max(1, int(every))
    return [(it, p) for it, p in ckpts if it >= start and (it - start) % every == 0 and it not in done]


def seen(it, src, window):
    """Whether checkpoint `it` trained on rows of iteration(s) `src` (a set's `heldout.from`): iteration s's rows
    train checkpoints s .. s + window - 1. Unknown source or window -> None."""
    if src is None or not window:
        return None
    for s in (src if isinstance(src, list) else [src]):
        if int(s) <= it <= int(s) + int(window) - 1:
            return True
    return False


def same_game(set_meta, ckpt_config):
    """None when the set may be scored with the checkpoint, else why not (module docstring: the set's game)."""
    from zero import package
    if not set_meta.get('game') or not ckpt_config.get('game'):
        return None
    if set_meta.get('game_layout') is None:
        if set_meta['game'] != ckpt_config['game']:
            return f"held-out set of the game {set_meta['game']!r}, the checkpoint's is {ckpt_config['game']!r}"
        return None
    try:
        a, b = package.record_game(set_meta), package.record_game(ckpt_config)
    except ValueError as e:                              # (a layout this build does not play: GameAliasError)
        return f'{type(e).__name__}: {e}'
    return None if a == b else f'held-out set of the game {a!r}, the checkpoint\'s is {b!r}'


def flatten(result, it, ckpt, was_seen):
    """One CSV row (a dict of COLUMNS) of zero.heldout's `evaluate` result."""
    d, v = result.get('decision') or {}, result.get('view') or {}
    return {'iter': it, 'seen': '' if was_seen is None else int(was_seen),
            'value_ce': d.get('value_ce'), 'value_acc': d.get('value_acc'), 'value_brier': d.get('value_brier'),
            'policy_ce': d.get('policy_ce'), 'policy_top1': d.get('policy_top1'),
            'view_value_ce': v.get('value_ce'), 'view_value_acc': v.get('value_acc'),
            'decisions': d.get('decisions'), 'rows': result.get('rows'), 'set': result.get('set'),
            'seconds': result.get('seconds'), 'ckpt': os.path.basename(ckpt)}


def read_done(path, set_name):
    """The iterations a CSV already holds; a CSV of another set refused (ValueError)."""
    if not os.path.exists(path) or os.path.getsize(path) == 0:
        return set()
    with open(path, newline='', encoding='utf-8') as f:
        rows = list(csv.DictReader(f))
    other = sorted({r['set'] for r in rows if r.get('set') and r['set'] != set_name})
    if other:
        raise ValueError(f'{path} holds rows of the held-out set(s) {other}, not {set_name}: one CSV per set')
    return {int(r['iter']) for r in rows}


def append(path, rows):
    """Append rows (dicts of COLUMNS) to the CSV, its header first when it is new."""
    new = not os.path.exists(path) or os.path.getsize(path) == 0
    os.makedirs(os.path.dirname(os.path.abspath(path)) or '.', exist_ok=True)
    with open(path, 'a', newline='', encoding='utf-8') as f:
        w = csv.DictWriter(f, fieldnames=COLUMNS)
        if new:
            w.writeheader()
        for r in rows:
            w.writerow({k: ('' if r.get(k) is None else r[k]) for k in COLUMNS})


def run_window(run):
    p = os.path.join(run, 'config.json')
    if not os.path.exists(p):
        return None
    with open(p, encoding='utf-8') as f:
        return json.load(f).get('window')


class Tracker:
    """The held-out set (loaded once) and the run; `step()` = one pass -> the rows it appended."""

    def __init__(self, run, set_path, csv_path, device='cpu', start=0, every=1, log=print):
        import mtgz.az  # noqa: F401  (registers the game package: the set's and checkpoints' games resolve)
        from zero.heldout import HeldOut, shard_meta
        self.run, self.csv, self.device, self.start, self.every, self.log = run, csv_path, device, start, every, log
        self.models = os.path.join(run, 'models')
        if not os.path.isdir(self.models):
            raise FileNotFoundError(f'{self.models}: not a run (no models directory)')
        self.meta = shard_meta(set_path)
        self.H = HeldOut([set_path], game=None)          # (the game checked per checkpoint: same_game)
        self.src = (self.meta.get('heldout') or {}).get('from')
        self.window = run_window(run)
        self.bad = {}                                    # iteration -> why it was refused (logged once)

    def step(self):
        from zero.net import load
        done = read_done(self.csv, self.H.name)
        out = []
        for it, path in todo(checkpoints(self.models), done | set(self.bad), self.start, self.every):
            try:
                model, _ = load(path, self.device)
            except Exception as e:                       # (a checkpoint being written: the next pass retries)
                self.log(f'iter {it}: not loadable yet ({type(e).__name__}: {e}); retried next pass')
                continue
            why = same_game(self.meta, model.config)
            if why:
                self.bad[it] = why
                self.log(f'iter {it}: refused: {why}')
                continue
            row = flatten(self.H.evaluate(model, self.device), it, path, seen(it, self.src, self.window))
            append(self.csv, [row])
            out.append(row)
            self.log(f"iter {it}: value_ce {row['value_ce']} acc {row['value_acc']} policy_top1 {row['policy_top1']}"
                     f"{' (seen)' if row['seen'] == 1 else ''}")
        return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--run', required=True, help='the run directory (its models/ and config.json are read)')
    ap.add_argument('--set', required=True, help='the held-out set (one shard, zero.heldout make)')
    ap.add_argument('--csv', required=True, help='the CSV to append to (one per set)')
    ap.add_argument('--from', dest='start', type=int, default=0, help='first iteration to score')
    ap.add_argument('--every', type=int, default=1, help='score every N-th iteration from --from')
    ap.add_argument('--device', default='cpu')
    ap.add_argument('--torch-threads', type=int, default=4)
    ap.add_argument('--watch', type=float, default=0, help='repeat every N seconds (0: one pass)')
    a = ap.parse_args(argv)
    import torch
    torch.set_num_threads(max(1, a.torch_threads))
    t = Tracker(a.run, a.set, a.csv, a.device, a.start, a.every, log=lambda s: print(s, flush=True))
    while True:
        t.step()
        if not a.watch:
            return 0
        time.sleep(a.watch)


if __name__ == '__main__':
    sys.exit(main())
