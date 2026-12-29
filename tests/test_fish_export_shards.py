"""tools/fish_play/export_shards.py: answered quiz spots -> one training shard, on the real engine."""
import json
import os
import random
import sys

import numpy as np
import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tools', 'fish_play'))
import core  # noqa: E402
import export_shards as S  # noqa: E402
from export_training import training_rows  # noqa: E402
from store import Store  # noqa: E402

SPEC = '{"fish":true,"max_turns":12,"mulligans":true}'


@pytest.fixture(scope='module')
def played():
    """A finished random game: its moves, its result, and a mid-game decision with three options or more."""
    E = core.load_engine()
    g, rng, acts, at = E.Game('mtg', SPEC, 2, 11), random.Random(3), [], None
    while not g.over:
        legal = [int(a) for a in g.legal()]
        if at is None and len(acts) > 60 and len(legal) >= 3:
            at = {'n': len(acts), 'seat': g.to_move, 'legal': legal,
                  'options': core.state_of(g)['decision']['options']}
        acts.append(rng.choice(legal))
        g.step(acts[-1])
    return {'acts': acts, 'result': [float(r) for r in g.result()], 'margins': [g.margin(i) for i in range(2)], 'at': at}


def fill(path, played, over=True, result=None, options=None, answer=True):
    st, at = Store(str(path)), played['at']
    legal = at['legal']
    groups = [{'t': 'A', 'acts': legal[:2], 'n': 30, 'q': 0.6}] + [
        {'t': str(a), 'acts': [a], 'n': 10, 'q': 0.4} for a in legal[2:]]
    st.save_game({'id': 'g1', 'kind': 'bot', 'seed': 11, 'spec': SPEC, 'actions': core.pack_actions(played['acts']),
                  'n_actions': len(played['acts']), 'over': over, 'result': result or played['result']})
    st.add_spot({'id': 's1', 'game_id': 'g1', 'source': 'bot-game', 'seed': 11, 'spec': SPEC,
                 'actions': core.pack_actions(played['acts'][:at['n']]), 'n_actions': at['n'], 'seat': at['seat'],
                 'engine': 'test', 'ckpt': 'iter_1', 'kind': 'x', 'view': {}, 'options': options or at['options'],
                 'stats': {'win': [0.7, 0.3]}, 'groups': groups, 'net_action': legal[0]})
    if answer:
        st.add_answer({'spot_id': 's1', 'user': 'ann', 'action': legal[2], 'action_text': 'x', 'action_group': [legal[2]],
                       'certainty': 100})
    return st


@pytest.fixture
def config(tmp_path):
    p = tmp_path / 'cfg.json'
    p.write_text(json.dumps({'game': 'mtg', 'shard_sparse': 1}))
    return str(p)


def test_shard_holds_the_position_and_the_blended_target(tmp_path, played, config, capsys):
    from zero import games, mcts
    from zero.data import read_shard
    fill(tmp_path / 'f.db', played)
    out = str(tmp_path / 'q.npz')
    assert S.main(['--db', str(tmp_path / 'f.db'), '--config', config, '--out', out]) == 0
    assert '1 samples' in capsys.readouterr().out
    p, at = read_shard(out), played['at']
    assert p['meta']['source'] == 'fish-quiz' and p['meta']['spots'] == ['s1'] and p['meta']['rows'] == 1
    # the row is the decider's own network row at that position
    g = core.load_engine().Game('mtg', SPEC, 2, 11)
    for a in played['acts'][:at['n']]:
        g.step(a)
    x, tail, ov = mcts.leaf_row(g, at['seat'], mcts.rows_of(games.info('mtg')), opts=True)
    assert np.array_equal(p['x'][0], np.asarray(x, np.float16))
    assert list(p['t_slot']) == list(tail['t_slot']) and list(p['ov_tok']) == list(ov[1])
    # options and target: 0.5 search + 0.5 the person's certain pick; a choice's second member gets nothing
    assert list(p['opt_action']) == at['legal'] and int(p['player'][0]) == at['seat']
    pi = dict(zip(at['legal'], p['pi'].tolist()))
    n = 30 + 10 * (len(at['legal']) - 2)
    assert pi[at['legal'][0]] == pytest.approx(15 / n, abs=1e-3) and pi[at['legal'][1]] == 0
    assert pi[at['legal'][2]] == pytest.approx(0.5 + 5 / n, abs=1e-3) and sum(pi.values()) == pytest.approx(1, abs=2e-3)
    # values from the mover's side
    s = at['seat']
    assert p['z'][0].tolist() == [played['result'][s], played['result'][1 - s]]
    assert p['q'][0].tolist() == pytest.approx([[0.7, 0.3][s], [0.7, 0.3][1 - s]], abs=1e-3)
    assert p['sc'][0].tolist() == pytest.approx([played['margins'][s], played['margins'][1 - s]], abs=1e-3)


def test_the_trainers_window_loads_it(tmp_path, played, config):
    from zero import package
    from zero.data import Window
    fill(tmp_path / 'f.db', played)
    out = str(tmp_path / 'q.npz')
    assert S.main(['--db', str(tmp_path / 'f.db'), '--config', config, '--out', out]) == 0
    from zero import games
    i = games.info('mtg')
    W = Window([out], i['num_features'], i['num_actions'], sparse=True, layout=package.active().tokens_of('mtg'))
    b = W.batch(np.array([0]))
    assert float(b['pi'].sum()) == pytest.approx(1.0) and float(b['z'].sum()) == pytest.approx(1.0)


@pytest.mark.parametrize('kw, why', [
    (dict(over=False), 'unfinished'),
    (dict(result=[0.25, 0.75]), 'replay'),
    (dict(options=[{'a': 1, 't': 'something else'}]), 'replay')])
def test_a_spot_that_does_not_rebuild_is_skipped(tmp_path, played, config, capsys, kw, why):
    fill(tmp_path / 'f.db', played, **kw)
    out = tmp_path / 'q.npz'
    assert S.main(['--db', str(tmp_path / 'f.db'), '--config', config, '--out', str(out)]) == 1
    assert f'1 skipped ({why})' in capsys.readouterr().out and not out.exists()


def test_a_broken_move_list_is_skipped(tmp_path, played):
    st = fill(tmp_path / 'f.db', played)
    row, spot, game = training_rows(st)[0], st.spot('s1'), st.game('g1')
    E = core.load_engine()
    with pytest.raises(S.Skip) as e:                     # the spot's moves are not its game's
        S.record_of(E, None, row, spot, dict(game, actions=core.pack_actions([1, 2])))
    assert e.value.reason == 'replay'
    with pytest.raises(S.Skip):                          # a move the engine does not allow
        S.step_all(E.Game('mtg', SPEC, 2, 11), [1023])
    with pytest.raises(S.Skip):                          # a spot without its game
        S.record_of(E, None, row, spot, None)


def test_no_answers_writes_nothing(tmp_path, played, config, capsys):
    fill(tmp_path / 'f.db', played, answer=False)
    out = tmp_path / 'q.npz'
    assert S.main(['--db', str(tmp_path / 'f.db'), '--config', config, '--out', str(out)]) == 1
    assert '0 answered spots' in capsys.readouterr().out and not out.exists()


def test_it_never_writes_into_a_run_or_over_a_file(tmp_path, config):
    run = tmp_path / 'run'
    (run / 'data' / 'iter_0001').mkdir(parents=True)
    (run / 'models').mkdir()
    (run / 'config.json').write_text('{}')
    with pytest.raises(SystemExit, match='training run'):
        S.check_out(str(run / 'data' / 'iter_0001' / 'q.npz'))
    (tmp_path / 'there.npz').write_text('')
    with pytest.raises(SystemExit, match='exists'):
        S.check_out(str(tmp_path / 'there.npz'))
    with pytest.raises(SystemExit, match='.npz'):
        S.check_out(str(tmp_path / 'q.txt'))
    with pytest.raises(SystemExit, match='no file'):
        S.main(['--db', str(tmp_path / 'none.db'), '--config', config, '--out', str(tmp_path / 'q.npz')])
