"""The sealed deck prior's fitting tool (docs/ENGINE.md 277.3): the role rule, a fit of a small synthetic log, and
the shipped file's record of how it was fitted (our own self-play decks only)."""
import json
import os

from mtgz.sealed import collation as COLL
from mtgz.sealed import deck_prior_fit as F

ROOT = os.path.join(os.path.dirname(__file__), '..')


def test_roles():
    green = ({'G'}, {'G'}, False)
    gold = ({'G', 'U'}, {'G', 'U'}, False)
    colourless = (set(), set(), False)
    land_wu = (set(), {'W', 'U'}, True)
    land_none = (set(), set(), True)
    assert F.role(green, 'WG', '') == 'on'
    assert F.role(green, 'WU', '') == 'off'
    assert F.role(green, 'WU', 'G') == 'splash'
    assert F.role(gold, 'WG', 'U') == 'splash'
    assert F.role(gold, 'WG', 'R') == 'off'
    assert F.role(gold, 'UG', '') == 'on'
    assert F.role(colourless, 'BR', '') == 'on'
    assert F.role(land_wu, 'BR', 'U') == 'on'
    assert F.role(land_wu, 'BR', '') == 'off'
    assert F.role(land_none, 'BR', '') == 'on'


def test_a_small_fit(tmp_path):
    seats = []
    for seed in range(6):
        pool = COLL.generate(seed, collation='arena', boosters=COLL.BOOSTERS).cards
        deck = {}
        for name in pool[:23]:
            deck[name] = deck.get(name, 0) + 1
        deck['Forest'] = 9
        deck['Plains'] = 8
        seats.append({'deck': deck, 'colors': 'WG' if seed % 3 else 'UB', 'splash': 'R' if seed == 5 else '',
                      'pool_seed': seed})
    log = tmp_path / 'games.jsonl'
    with open(log, 'w', encoding='utf-8', newline='\n') as f:
        f.write(json.dumps({'sealed': {'set': 'eoe', 'collation': 'arena'}}) + '\n')
        for i in range(0, 6, 2):
            f.write(json.dumps({'seats': seats[i:i + 2]}) + '\n')
    out = F.fit([str(log)], 1, 0)
    assert out['fit']['decks'] == 6 and out['fit']['collations'] == ['arena']
    pis = {(p['main'], p['splash']): p['pi'] for p in out['plans']}
    assert set(pis) == {('WG', ''), ('UB', ''), ('WG', 'R')}
    assert abs(sum(pis.values()) + out['any']['pi'] - 1.0) < 1e-12
    assert abs(pis[('WG', '')] - (1 - F.ANY_PI) * 3 / 6) < 1e-12
    assert abs(sum(out['size']) - 1.0) < 1e-12 and out['size'].index(max(out['size'])) == 23
    for p in out['plans']:
        assert abs(sum(p['basics'].values()) - 1.0) < 1e-12
        assert abs(p['basics']['G'] - 9 / 17) < 1e-12
    for name, e in out['cards'].items():
        for r in ('on', 'splash', 'off', 'any'):
            assert 0.0 <= e[r] <= 1.0, (name, r)
            x, n = e['seen'][r]
            assert 0 <= x <= n
    # the smoothing: a = (x + SMOOTH m) / (n + SMOOTH), m the role's pooled rate over the card's type
    name, e = next((c, e) for c, e in sorted(out['cards'].items()) if e['seen']['any'][1] > 0)
    land = F.set_cards()[name][2]
    m = out['fit']['pooled_rates'][f'any/{"land" if land else "nonland"}']
    x, n = e['seen']['any']
    assert abs(e['any'] - (x + F.SMOOTH * m) / (n + F.SMOOTH)) < 1e-12


def test_the_shipped_fit_is_our_own_self_play():
    d = json.load(open(os.path.join(ROOT, 'data', 'sealed', 'eoe_deck_prior.json'), encoding='utf-8'))
    assert d['format'] == 'mtgz-eoe-deck-prior' and d['version'] == 1
    fit = d['fit']
    assert fit['tool'] == 'mtgz/sealed/deck_prior_fit.py'
    assert all(s.startswith('games-') and s.endswith('.jsonl') for s in fit['sources']), fit['sources']
    assert fit['decks'] > 100000
    assert abs(sum(p['pi'] for p in d['plans']) + d['any']['pi'] - 1.0) < 1e-9
