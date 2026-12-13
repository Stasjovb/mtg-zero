"""Elo per heuristic version, read from a run's Elo table (backlog item 1).

The run's `elo/results.json` files every game against the built-in bot under one name, `heuristic`, so when the
heuristic's rules change (e.g. the Forgetful Fish play rules, 66081763) the Elo before and after cannot be compared.
The table stays as it is (zero-core writes it); this tool reads it and splits it by heuristic version:

    python tools/elo_by_heuristic.py runs/fish1 [--versions FILE] [--json]

`--versions` (default `<run>/elo/heuristic_versions.json`) names each version and the first checkpoint iteration
that was evaluated against it, oldest first:

    {"versions": [{"name": "v1", "from_iter": 0}, {"name": "v2", "from_iter": 66}]}

Without the file everything is one version, "v1". Every `heuristic|iter_K` pair goes to the version covering K, and
every version is fitted on its own table with the heuristic anchored at 1000, so the checkpoints' Elo is read
against the heuristic they actually faced. A checkpoint-vs-checkpoint pair counts for a version only when both
checkpoints fall in it. The old pairs are never rewritten. Pairs that carry no iteration (`heuristic|random`, the
yardstick's own reference games) cannot be attributed to a version and are left out; they are listed as skipped.
"""
import argparse
import json
import os
import re
import sys

ITER = re.compile(r'^iter_(\d+)$')
YARD = 'heuristic'


def load_versions(path):
    """The versions file -> [(name, from_iter)] sorted by from_iter; no file: [('v1', 0)]. ValueError if malformed."""
    if not path or not os.path.exists(path):
        return [('v1', 0)]
    with open(path) as f:
        raw = json.load(f).get('versions')
    if not raw:
        raise ValueError(f'{path}: "versions" must be a non-empty list')
    out = []
    for v in raw:
        if 'name' not in v or 'from_iter' not in v:
            raise ValueError(f'{path}: every version needs "name" and "from_iter" ({v!r})')
        out.append((str(v['name']), int(v['from_iter'])))
    out.sort(key=lambda x: x[1])
    if len({n for n, _ in out}) != len(out):
        raise ValueError(f'{path}: version names must be distinct')
    if out[0][1] > 0:
        raise ValueError(f'{path}: the first version must start at iteration 0 (got {out[0][1]})')
    return out


def version_of(it, versions):
    """The version name that faced checkpoint iteration `it` (the last one starting at or before it)."""
    name = versions[0][0]
    for n, start in versions:
        if start <= it:
            name = n
    return name


def split_results(res, versions):
    """The Elo table {'pairs': {'a|b': [score_a, n]}} -> ({version: table}, [skipped pair keys]).

    Each version's table keeps the key `heuristic` for its yardstick, so zero.elo.fit anchors it as before."""
    tables = {n: {'anchor': YARD, 'pairs': {}} for n, _ in versions}
    skipped = []
    for key, val in res.get('pairs', {}).items():
        a, b = key.split('|')
        ia, ib = ITER.match(a), ITER.match(b)
        if YARD in (a, b):
            other = ITER.match(b if a == YARD else a)
            if not other:
                skipped.append(key)
                continue
            tables[version_of(int(other.group(1)), versions)]['pairs'][key] = list(val)
        elif ia and ib:
            va, vb = version_of(int(ia.group(1)), versions), version_of(int(ib.group(1)), versions)
            if va == vb:
                tables[va]['pairs'][key] = list(val)
        elif not (ia or ib):
            skipped.append(key)
        # checkpoint-vs-random and cross-version checkpoint pairs belong to no single heuristic: dropped silently
        # from the split (the table on disk still has them)
    return tables, skipped


def vs_heuristic(table):
    """{iter name: win rate of the checkpoint against the heuristic} from one version's table."""
    out = {}
    for key, (s, n) in table['pairs'].items():
        a, b = key.split('|')
        if YARD in (a, b) and n > 0:
            it = b if a == YARD else a
            out[it] = 1 - s / n if a == YARD else s / n
    return out


def report(res, versions, fit=None):
    """-> {version: {'checkpoints': n, 'vs_heuristic': {iter: rate}, 'elo': {iter: [elo, se]} or {}}, ...,
    '_skipped': [...]}. `fit` is zero.elo.fit (omitted: no Elo, win rates only)."""
    tables, skipped = split_results(res, versions)
    out = {}
    for name, table in tables.items():
        rates = vs_heuristic(table)
        elo = {}
        if fit and rates:
            elo = {p: [round(e, 1), round(se, 1)] for p, (e, se, _) in fit(table).items() if ITER.match(p)}
        out[name] = {'checkpoints': len(rates), 'vs_heuristic': rates, 'elo': elo}
    out['_skipped'] = skipped
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('run')
    ap.add_argument('--versions')
    ap.add_argument('--json', action='store_true')
    args = ap.parse_args(argv)
    res_path = os.path.join(args.run, 'elo', 'results.json')
    with open(res_path) as f:
        res = json.load(f)
    versions = load_versions(args.versions or os.path.join(args.run, 'elo', 'heuristic_versions.json'))
    try:
        from zero import elo
        fit = elo.fit
    except ImportError:
        fit = None
    rep = report(res, versions, fit)
    if args.json:
        print(json.dumps(rep, indent=1))
        return 0
    for name, _ in versions:
        r = rep[name]
        rates = list(r['vs_heuristic'].items())
        if not rates:
            print(f'{name}: no checkpoints evaluated')
            continue
        last = rates[-1]
        mean = sum(v for _, v in rates) / len(rates)
        print(f'{name}: {r["checkpoints"]} checkpoints, mean win rate {mean:.1%}, newest {last[0]} {last[1]:.1%}')
    if rep['_skipped']:
        print(f'skipped (no iteration to attribute): {", ".join(rep["_skipped"])}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
