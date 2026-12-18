"""A weight-averaged checkpoint for the play site and the collector: the mean of the run's newest K checkpoints
(Izmailov et al., SWA). Measured +35 Elo in play (0.550 +- 0.022 over 400 paired games, rounds 482-486 vs 486; held-out
error unchanged). Read-only on the run: the average is written to a new file; training never sees it.

    python tools/fish_play/averaging.py RUN_DIR [--k 5] --out AVG.pt
"""
import argparse
import os
import re
import time

DEFAULT_K = 5
_ITER = re.compile(r'^iter_(\d+)\.pt$')


def recent_checkpoints(run_dir, k=DEFAULT_K, min_age=60):
    """The paths of the run's newest `k` iter_NNNN.pt (oldest first), ignoring any younger than `min_age` seconds (one
    being written)."""
    md = os.path.join(run_dir, 'models')
    now = time.time()
    its = sorted((int(m.group(1)), f) for f in os.listdir(md) if (m := _ITER.match(f))
                 and now - os.path.getmtime(os.path.join(md, f)) > min_age)
    if not its:
        raise FileNotFoundError(f'no checkpoint iter_NNNN.pt in {md}')
    return [os.path.join(md, f) for _, f in its[-k:]]


def average_checkpoints(paths, out):
    """Write the mean of the checkpoints' weights to `out`; the config comes from the newest, `extra` is its too plus
    'averaged' (the iterations). Floating tensors are averaged; others (counters, indices) are the newest's. Checkpoints
    that differ in layout are refused. -> the newest's iteration (or None)."""
    import torch
    if not paths:
        raise ValueError('no checkpoints to average')
    cks = [torch.load(p, map_location='cpu', weights_only=False) for p in paths]
    last = cks[-1]
    for p, c in zip(paths, cks):
        if c['config'] != last['config'] or list(c['state']) != list(last['state']):
            raise ValueError(f'{p}: a different network layout than {paths[-1]}')
    state = {}
    for key, ref in last['state'].items():
        if torch.is_floating_point(ref):
            state[key] = (sum(c['state'][key].double() for c in cks) / len(cks)).to(ref.dtype)
        else:
            state[key] = ref
    extra = dict(last.get('extra', {}))
    extra['averaged'] = [c.get('extra', {}).get('iter') for c in cks]
    tmp = out + '.tmp'
    torch.save({'config': last['config'], 'state': state, 'extra': extra}, tmp)
    os.replace(tmp, out)
    return extra.get('iter')


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('run')
    ap.add_argument('--k', type=int, default=DEFAULT_K)
    ap.add_argument('--out', required=True)
    a = ap.parse_args()
    paths = recent_checkpoints(a.run, a.k)
    it = average_checkpoints(paths, a.out)
    print(f'averaged {len(paths)} checkpoints (newest iter {it}) -> {a.out}')


if __name__ == '__main__':
    main()
