"""Forgetful Fish (docs/ENGINE.md 281): the spec (`decklists.fish_spec`), the presets `fish` / `fish-smoke` (the
evaluation spec is the spec: the one list is fixed), and a game through the engine bindings: one shared library,
random play to the end, the rows finite and a world's row the real game's."""
import json

import numpy as np
import pytest

from mtgz.az import decklists
from mtgz.az import games as G
from mtgz.az.evaldecks import eval_spec


def test_the_spec_and_presets():
    import mtgz.az as A
    assert json.loads(decklists.fish_spec()) == {'fish': True, 'max_turns': 60, 'mulligans': True}
    for name in ('fish', 'fish-smoke'):
        p = A.PRESETS[name]
        assert p['spec'] == A.SPEC_FISH
        # (no evaluation decks: Fish's one list is the spec's or the format's)
        assert p['eval_spec'] == p['spec'] == eval_spec(p['spec'])
    f, three = A.PRESETS['fish'], A.PRESETS['mtg-3']
    for k in ('sims', 'sims_fast', 'p_full', 'sims_minor', 'hidden', 'blocks', 'heads', 'ff', 'arch', 'games',
              'yardstick', 'eval_games', 'eval_random_games', 'elo_games', 'policy_target'):
        assert f[k] == three[k], k
    assert f['yardstick'] == 'heuristic'
    # the engine's rule is the same (MtgSpec::eval_json)
    E = G.engine()
    if hasattr(E, 'eval_spec'):
        assert json.loads(E.eval_spec(A.SPEC_FISH)) == json.loads(A.SPEC_FISH)


def test_a_game_through_the_bindings():
    E = G.engine()
    rng = np.random.default_rng(3)
    for seed in (5, 6):
        g = E.Game('mtg', decklists.fish_spec(), 2, seed)
        steps = 0
        while not g.over:
            legal = g.legal()
            p = g.to_move
            x = G.row(g, p)
            assert np.isfinite(x).all()
            if steps % 25 == 0:
                d = g.clone()
                d.determinize(p, 7)
                assert list(d.legal()) == list(legal)
                assert np.array_equal(G.row(d, p), x)
            g.step(int(legal[rng.integers(len(legal))]))
            steps += 1
            assert steps < 20000
        assert abs(sum(g.result()) - 1) < 1e-6


def test_refused_settings():
    E = G.engine()
    s = json.loads(decklists.fish_spec())
    for bad in (dict(s, constructed=True), dict(s, format='bo3'), dict(s, decks='eval'),
                dict(s, decks={'p0': ['Island'] * 40, 'p1': ['Island'] * 40})):
        with pytest.raises(Exception):
            E.Game('mtg', json.dumps(bad), 2, 1)
