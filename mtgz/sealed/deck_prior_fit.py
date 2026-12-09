"""Fit the sealed deck prior's parameters (docs/ENGINE.md 277) from our own self-play decks.

    python -m mtgz.sealed.deck_prior_fit GAMES.jsonl [GAMES.jsonl ...] [--out data/sealed/eoe_deck_prior.json]
                                         [--workers N] [--limit N]

The stated model of an opponent's hidden sealed deck (ENGINE.md 277) has three kinds of parameters, all fitted
here from the decks a run's games played (the game log's `seats`: the deck, its colours and splash, the pool's seed
and the spec's collation; the pool is regenerated bit for bit by `mtgz.sealed.collation`). **Only our own decks:**
the builder's and the run's choices, never 17lands or any human data (DESIGN.md 0: human data is a yardstick only).

* **The plans** c: a deck's main colours (one or two) and its splash colour (none or one), as the game log records
  them (the builder's `colors`, `splash`); pi(c) is a plan's share of the decks, times 1 - ANY_PI; the "any colour"
  plan has pi ANY_PI (a stated small prior: every card possible).
* **The inclusion rates** a_k(role): per card k and role, the share of its pool copies that the deck played, over
  the decks where k had that role under the deck's plan (`role`, below), smoothed toward the role's pooled rate
  over every card of its type (land / nonland) with SMOOTH pseudo-copies: a = (x + SMOOTH m) / (n + SMOOTH). A role
  whose pooled rate is 0 (no deck ever played such a card) keeps a = 0 for every card. "any": over every deck.
* **The basics** beta(c): the share of each basic land type among the basics of the plan's decks (the any plan:
  uniform); **the size** rho(P): the share of decks with P pool cards (P = 40 - basics), every P in 0..=40 floored
  with SIZE_FLOOR pseudo-decks so every size has support.

The role of a card under a plan (main colours M, splash s), from `eoe_set.json` (the engine reads the same file):
a nonland card of colours K is `on` when K is within M (colourless included), `splash` when s is in K and K is
within M + s, else `off`; a land of colour identity I is `on` when I is empty or meets M + s, else `off`.

Writes the JSON the engine compiles in (`engine/src/az/sealed/stated.rs`). Deterministic: the same logs give the
same file.
"""
import argparse
import json
import os
import sys
from collections import Counter, defaultdict
from multiprocessing import Pool

from mtgz.sealed import collation as COLL

ANY_PI = 1e-3
SMOOTH = 4.0
SIZE_FLOOR = 0.01
MAX_SIZE = 40
COLOURS = 'WUBRG'
BASICS = {'Plains': 'W', 'Island': 'U', 'Swamp': 'B', 'Mountain': 'R', 'Forest': 'G'}
SET = os.path.join(os.path.dirname(__file__), '..', '..', 'data', 'sealed', 'eoe_set.json')


def set_cards():
    """name -> (colours, colour identity, land?) of every non-basic card of the set list."""
    d = json.load(open(SET, encoding='utf-8'))
    out = {}
    for c in d['cards']:
        if c['sheet'] == 'basic':
            continue
        out[c['name']] = (set(c['colors']), set(c['color_identity']), 'Land' in c['type_line'])
    return out


def role(card, main, splash):
    """The card's role under the plan (main colours, splash colour or ''): 'on', 'splash' or 'off'."""
    colours, identity, land = card
    m = set(main)
    if land:
        return 'on' if not identity or identity & (m | set(splash)) else 'off'
    if colours <= m:
        return 'on'
    if splash and splash in colours and colours <= m | {splash}:
        return 'splash'
    return 'off'


def plan_key(colors, splash):
    main = ''.join(c for c in COLOURS if c in colors)
    assert len(main) in (1, 2) and len(main) == len(colors), f'a plan of main colours {colors!r}'
    assert splash == '' or (len(splash) == 1 and splash in COLOURS and splash not in main), f'splash {splash!r}'
    return main, splash


def seats_of(path, limit):
    """(collation, boosters, seat) for every seat of the log's games (the header line names the spec)."""
    out = []
    with open(path, encoding='utf-8') as f:
        head = None
        for line in f:
            g = json.loads(line)
            if 'seats' not in g:
                head = g
                continue
            if head is None or 'sealed' not in head:
                raise SystemExit(f'{path}: a game before a sealed spec header')
            s = head['sealed']
            if s.get('set') != 'eoe':
                raise SystemExit(f'{path}: set {s.get("set")!r}, not eoe')
            for seat in g['seats']:
                out.append((s['collation'], s.get('boosters', COLL.BOOSTERS), seat))
                if limit and len(out) >= limit:
                    return out
    return out


def pool_of(job):
    collation, boosters, seed = job
    return COLL.generate(seed, collation=collation, boosters=boosters).cards


def fit(paths, workers, limit):
    cards = set_cards()
    seats = []
    for p in paths:
        seats += seats_of(p, limit and limit - len(seats))
        if limit and len(seats) >= limit:
            break
    jobs = [(c, b, s['pool_seed']) for c, b, s in seats]
    with Pool(workers) as pool:
        pools = pool.map(pool_of, jobs, chunksize=64)
    n = defaultdict(Counter)   # role -> card -> pool copies
    x = defaultdict(Counter)   # role -> card -> deck copies
    plans = Counter()
    basics = defaultdict(Counter)
    sizes = Counter()
    for (coll, _, seat), names in zip(seats, pools):
        main, splash = plan_key(seat['colors'], seat['splash'])
        plans[(main, splash)] += 1
        pc = Counter(names)
        deck = seat['deck']
        nb = 0
        for name, k in deck.items():
            if name in BASICS:
                basics[(main, splash)][BASICS[name]] += k
                nb += k
            elif k > pc[name]:
                raise SystemExit(f'pool seed {seat["pool_seed"]} ({coll}): the deck plays {k} {name}, the pool holds {pc[name]}')
        if sum(deck.values()) != 40:
            raise SystemExit(f'pool seed {seat["pool_seed"]}: a deck of {sum(deck.values())} cards')
        sizes[40 - nb] += 1
        for name, k in pc.items():
            if name not in cards:
                raise SystemExit(f'{name}: a pool card outside the set list')
            r = role(cards[name], main, splash)
            for rr in (r, 'any'):
                n[rr][name] += k
                x[rr][name] += deck.get(name, 0)
    rates = {}
    pooled = {}
    for r in ('on', 'splash', 'off', 'any'):
        for land in (False, True):
            names = [c for c in cards if cards[c][2] == land]
            nn = sum(n[r][c] for c in names)
            xx = sum(x[r][c] for c in names)
            pooled[(r, land)] = xx / nn if nn else 0.0
    for c, card in sorted(cards.items()):
        e = {}
        for r in ('on', 'splash', 'off', 'any'):
            m = pooled[(r, card[2])]
            e[r] = 0.0 if m == 0.0 else (x[r][c] + SMOOTH * m) / (n[r][c] + SMOOTH)
        e['seen'] = {r: [x[r][c], n[r][c]] for r in ('on', 'splash', 'off', 'any')}
        rates[c] = e
    total = sum(plans.values())
    plan_rows = []
    for (main, splash), k in sorted(plans.items(), key=lambda t: (len(t[0][0]), t[0][0], t[0][1])):
        b = basics[(main, splash)]
        bt = sum(b.values())
        plan_rows.append({
            'main': main, 'splash': splash, 'decks': k, 'pi': (1.0 - ANY_PI) * k / total,
            'basics': {c: (b[c] / bt if bt else 0.0) for c in COLOURS},
        })
    floor_total = total + SIZE_FLOOR * (MAX_SIZE + 1)
    size = [(sizes[p] + SIZE_FLOOR) / floor_total for p in range(MAX_SIZE + 1)]
    if any(p > MAX_SIZE for p in sizes):
        raise SystemExit(f'a deck of more than {MAX_SIZE} pool cards')
    return {
        'format': 'mtgz-eoe-deck-prior',
        'version': 1,
        'fit': {
            'tool': 'mtgz/sealed/deck_prior_fit.py',
            'sources': [os.path.basename(p) for p in paths],
            'decks': total,
            'collations': sorted({c for c, _, _ in seats}),
            'any_pi': ANY_PI,
            'smoothing': SMOOTH,
            'size_floor': SIZE_FLOOR,
            'pooled_rates': {f'{r}/{"land" if land else "nonland"}': v for (r, land), v in sorted(pooled.items())},
            'note': 'Fitted from our own self-play decks only (the game log seats: deck, plan, regenerated pool); '
                    'never human data. docs/ENGINE.md 277.',
        },
        'any': {'pi': ANY_PI, 'basics': {c: 0.2 for c in COLOURS}},
        'plans': plan_rows,
        'size': size,
        'cards': rates,
    }


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('games', nargs='+')
    ap.add_argument('--out', default=os.path.join(os.path.dirname(__file__), '..', '..', 'data', 'sealed', 'eoe_deck_prior.json'))
    ap.add_argument('--workers', type=int, default=4)
    ap.add_argument('--limit', type=int, default=0, help='at most this many decks (0: all)')
    a = ap.parse_args(argv)
    out = fit(a.games, a.workers, a.limit)
    with open(a.out, 'w', encoding='utf-8', newline='\n') as f:
        json.dump(out, f, indent=1, sort_keys=True)
        f.write('\n')
    print(f"{out['fit']['decks']} decks, {len(out['plans'])} plans -> {a.out}")


if __name__ == '__main__':
    sys.exit(main())
