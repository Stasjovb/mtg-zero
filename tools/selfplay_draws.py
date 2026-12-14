"""Draw share of self-play rows per iteration, read from a run's kept shards (backlog item 12).

The self-play stats in `metrics.jsonl` log no draws, but a drawn game (e.g. the `max_turns` cap) scores both seats
0.5 in the shards' `z` column. This read-only tool counts, per kept iteration `data/iter_NNNN/*.npz`:

    python tools/selfplay_draws.py runs/fish1 [--last N] [--json]

Output per iteration: rows, `draw_rows` share (z == 0.5 for both seats), and from `metrics.jsonl` the mean `rounds`
per game and `avg_score`. It is a ROW share: drawn games run longer than decided ones, so it overstates the share of
games that ended in a draw (a game share needs per-game ids the shards do not carry). Compare the series before and
after a `margin_w` / `max_turns` change; the trend is what matters. Nothing in the run folder is written.
"""
import argparse
import glob
import json
import os
import re
import sys

import numpy as np

ITER = re.compile(r'iter_(\d+)$')
EPS = 0.01


def shard_counts(z):
    """z: (rows, 2) outcomes -> (rows, draw rows). A row is a draw when both seats score 0.5."""
    z = np.asarray(z, dtype=np.float32)
    if z.ndim != 2 or z.shape[1] != 2:
        raise ValueError(f'z must be (rows, 2), got {z.shape}')
    return int(z.shape[0]), int((np.abs(z - 0.5) < EPS).all(axis=1).sum())


def iter_counts(iter_dir):
    """Sum shard_counts over one iteration folder's *.npz."""
    rows = draws = 0
    for path in sorted(glob.glob(os.path.join(iter_dir, '*.npz'))):
        with np.load(path, allow_pickle=False) as f:
            r, d = shard_counts(f['z'])
        rows += r
        draws += d
    return rows, draws


def read_metrics(path):
    """metrics.jsonl -> {iter: {'rounds': .., 'avg_score': ..}} (missing file: empty)."""
    out = {}
    if not os.path.exists(path):
        return out
    with open(path) as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            m = json.loads(line)
            sp = m.get('selfplay') or {}
            out[m.get('iter')] = {'rounds': sp.get('rounds'), 'avg_score': sp.get('avg_score')}
    return out


def report(run, last=None):
    """-> list of {iter, rows, draw_rows, draw_share, rounds, avg_score} for the kept iterations, oldest first."""
    metrics = read_metrics(os.path.join(run, 'metrics.jsonl'))
    dirs = sorted(d for d in glob.glob(os.path.join(run, 'data', 'iter_*')) if ITER.search(d))
    if last:
        dirs = dirs[-last:]
    out = []
    for d in dirs:
        it = int(ITER.search(d).group(1))
        rows, draws = iter_counts(d)
        m = metrics.get(it, {})
        out.append({'iter': it, 'rows': rows, 'draw_rows': draws,
                    'draw_share': draws / rows if rows else None,
                    'rounds': m.get('rounds'), 'avg_score': m.get('avg_score')})
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('run')
    ap.add_argument('--last', type=int)
    ap.add_argument('--json', action='store_true')
    args = ap.parse_args(argv)
    rep = report(args.run, args.last)
    if args.json:
        print(json.dumps(rep, indent=1))
        return 0
    if not rep:
        print('no kept iterations under data/')
        return 0
    for r in rep:
        share = 'n/a' if r['draw_share'] is None else f'{r["draw_share"]:.1%}'
        rounds = 'n/a' if r['rounds'] is None else f'{r["rounds"]:.1f}'
        print(f'iter {r["iter"]}: {r["rows"]} rows, draw rows {share}, rounds/game {rounds}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
