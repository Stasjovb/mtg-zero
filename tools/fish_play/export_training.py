"""Quiz answers as training examples (stage 1 of backlog item 26: read-side only, nothing goes into a run).

For every spot a person answered, one JSON line: how to rebuild the position (seed, spec, moves, seat, engine,
checkpoint), the options as the policy head sees them (one representative action id per choice, `core.option_groups`)
and a policy target over them: the search's visit shares blended with the people's answers.

A person's answer to a spot is a distribution over its choices: the choice picked gets the stated certainty
(50/70/90/100%), the rest of the mass is spread evenly over the other choices. Several answers are averaged.
target = (1 - weight) * search + weight * people. A spot with no answer has no line.

  python tools/fish_play/export_training.py --db runs/fish-play/fishplay.db --out quiz_targets.jsonl [--weight 0.5]
      [--min-answers 1] [--user NAME]

Stage 2 (not done): write these rows into the run's shard layout (the observation tensors come from replaying the
position in the engine; zero-core's shard writer owns the format), and only then, with the user's yes, mix them
into training.
"""
import argparse
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from store import Store  # noqa: E402


def search_shares(groups):
    """{representative action: share of the search's visits} (uniform when nothing was visited)."""
    tot = sum(g['n'] for g in groups)
    if tot <= 0:
        return {g['acts'][0]: 1.0 / len(groups) for g in groups}
    return {g['acts'][0]: g['n'] / tot for g in groups}


def answer_dist(groups, answers):
    """The people's distribution over the spot's choices (keyed like `search_shares`), or None without a usable
    answer. An answer naming a choice the spot does not have is skipped."""
    reps = [g['acts'][0] for g in groups]
    total, used = {a: 0.0 for a in reps}, 0
    for ans in answers:
        pick = next((g['acts'][0] for g in groups if int(ans['action']) in g['acts']), None)
        if pick is None:
            continue
        c = min(max(int(ans['certainty']), 0), 100) / 100.0
        rest = (1.0 - c) / (len(reps) - 1) if len(reps) > 1 else 0.0
        for a in reps:
            total[a] += c if a == pick else rest
        used += 1
    if not used:
        return None
    s = sum(total.values())
    return {a: v / s for a, v in total.items()}


def blend(search, people, weight):
    return {a: (1.0 - weight) * search[a] + weight * people[a] for a in search}


def training_rows(store, weight=0.5, min_answers=1, user=None):
    """-> one dict per answered spot (see the module doc), in spot order."""
    if not 0.0 <= weight <= 1.0:
        raise ValueError('weight: between 0 and 1')
    by_spot = {}
    for a in store.answers(user):
        by_spot.setdefault(a['spot_id'], []).append(a)
    rows = []
    for sid, ans in by_spot.items():
        if len(ans) < min_answers:
            continue
        s = store.spot(sid)
        if s is None or not s['groups']:
            continue
        people = answer_dist(s['groups'], ans)
        if people is None:
            continue
        search = search_shares(s['groups'])
        rows.append({'spot_id': sid, 'seed': s['seed'], 'spec': s['spec'], 'actions': s['actions'],
                     'n_actions': s['n_actions'], 'seat': s['seat'], 'engine': s['engine'], 'ckpt': s['ckpt'],
                     'kind': s['kind'], 'options': [g['acts'][0] for g in s['groups']],
                     'search': search, 'people': people, 'target': blend(search, people, weight),
                     'n_answers': len(ans), 'weight': weight})
    rows.sort(key=lambda r: r['spot_id'])
    return rows


def main(argv=None):
    ap = argparse.ArgumentParser(description="Export answered quiz spots as policy-target rows (JSON lines).")
    ap.add_argument('--db', default='runs/fish-play/fishplay.db')
    ap.add_argument('--out', required=True)
    ap.add_argument('--weight', type=float, default=0.5, help="the people's share of the target (0-1)")
    ap.add_argument('--min-answers', type=int, default=1)
    ap.add_argument('--user', default=None, help='only this person\'s answers')
    a = ap.parse_args(argv)
    st = Store(a.db)
    rows = training_rows(st, a.weight, a.min_answers, a.user)
    with open(a.out, 'w', encoding='utf-8') as f:
        for r in rows:
            f.write(json.dumps(r) + '\n')
    print(f'{len(rows)} spots -> {a.out}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
