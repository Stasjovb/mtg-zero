"""The dealt share's schedule (docs/ENGINE.md 276, mtgz.az.dealt_schedule): the schedule's checks and p, its
selfplay_specs hook (chained after the matchup model's table and before the forced find's p), its refusals, the package
setting and the engine's parse of the hook's specs through the bindings. No network, no process started."""
import json
import os
import sys

import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
import mtgz.az as A  # noqa: E402
from mtgz import _engine as E  # noqa: E402
from mtgz.az import decklists as D, dealt_schedule as DS, matchup as MU  # noqa: E402

DD, DELVER = 'doomsday_8027957', 'izzet_delver_8016541'
SCHED = {'start': 0.85, 'end': 0.15, 'from': 64, 'iters': 128}


class FakeRun:
    def __init__(self, cfg, run='r'):
        self.cfg = cfg
        self.run = run
        self.lines = []

    def log(self, s):
        self.lines.append(s)


def test_the_schedule():
    assert DS.p_at({}, 5) is None and DS.p_at(None, 5) is None
    assert [DS.p_at(SCHED, i) for i in (0, 64, 96, 128, 192, 500)] == [0.85, 0.85, 0.675, 0.5, 0.15, 0.15]
    assert DS.p_at({'start': 0.3}, 999) == 0.3 and DS.p_at({'start': 0.3, 'end': 0.3}, 7) == 0.3
    for bad in ([1], {'end': 0.1}, {'start': 1.5}, {'start': 0.5, 'end': 0.0}, {'start': 0}, {'start': True}, {'start': 0.5, 'end': 0.1},
                {'start': 0.5, 'iters': -1}, {'start': 0.5, 'from': 1.5}, {'start': 0.5, 'until': 3}):
        with pytest.raises(ValueError):
            DS.check_schedule(bad)


def test_the_hook_writes_the_iterations_p_and_leaves_the_rest_of_the_spec():
    spec = A.SPEC_DELVER_BO3_VARIED
    R = FakeRun({'spec': spec, 'dealt_decks_schedule': {}, 'matchup_every': 0})
    assert D.selfplay_spec(R, 3) is None                      # no schedule: the run's spec (its own p)
    R.cfg['dealt_decks_schedule'] = {'start': 0.8, 'end': 0.2, 'from': 1, 'iters': 4}
    got = [json.loads(D.selfplay_spec(R, it))['dealt_decks'] for it in range(7)]
    assert [g['p'] for g in got] == [0.8, 0.8, 0.65, 0.5, 0.35, 0.2, 0.2]
    assert all(g['swaps'] == [0, 15] and g['per_seat'] is True for g in got)     # only p moves
    assert D.selfplay_spec(R, 2) == D.selfplay_spec(R, 2)     # every call for one iteration answers the same
    sp = json.loads(D.selfplay_spec(R, 3))
    assert {k: v for k, v in sp.items() if k != 'dealt_decks'} == {k: v for k, v in json.loads(spec).items() if k != 'dealt_decks'}
    assert any('dealt_decks p = 0.5' in ln for ln in R.lines)
    for it in range(7):                                       # the hook's specs are the engine's
        E.mtg_spec_check(D.selfplay_spec(R, it))


def test_the_refusals():
    from zero.run import EncodingMismatch
    spec = A.SPEC_DELVER_BO3_VARIED
    # a schedule on a spec that deals no decks
    bad = FakeRun({'spec': A.SPEC_DELVER_BO3, 'dealt_decks_schedule': {'start': 0.5}, 'matchup_every': 0})
    with pytest.raises(EncodingMismatch, match='dealt_decks'):
        D.selfplay_spec(bad, 0)
    # a malformed schedule
    bad = FakeRun({'spec': spec, 'dealt_decks_schedule': {'start': 3}, 'matchup_every': 0})
    with pytest.raises(EncodingMismatch):
        D.selfplay_spec(bad, 0)
    # p 0 (the engine's share is in (0, 1]; the matchup model learns from the dealt seats): a floor is required
    bad = FakeRun({'spec': spec, 'dealt_decks_schedule': {'start': 0.85, 'end': 0.0, 'iters': 4}, 'matchup_every': 0})
    with pytest.raises(EncodingMismatch, match='floor'):
        D.selfplay_spec(bad, 0)
    with pytest.raises(ValueError, match='dealt_decks.p'):
        E.mtg_spec_check(json.dumps(dict(json.loads(spec), dealt_decks={'p': 0.0, 'swaps': [0, 15], 'per_seat': True})))


def test_the_chain_keeps_the_matchup_table_and_the_forced_find(tmp_path, monkeypatch):
    # the matchup model's spec (a choice table) passes through with the iteration's p
    spec = A.SPEC_DELVER_BO3_VARIED
    with_table = json.dumps(dict(json.loads(spec), sideboard_table={'version': 'v0002'}))
    monkeypatch.setattr(MU, 'selfplay_spec', lambda R, it: with_table if it >= 4 else None)
    R = FakeRun({'spec': spec, 'dealt_decks_schedule': {'start': 0.8, 'end': 0.2, 'iters': 4}, 'matchup_every': 2})
    s2, s4 = json.loads(D.selfplay_spec(R, 2)), json.loads(D.selfplay_spec(R, 4))
    assert 'sideboard_table' not in s2 and s2['dealt_decks']['p'] == 0.5
    assert s4['sideboard_table'] == {'version': 'v0002'} and s4['dealt_decks']['p'] == 0.2
    # schedule off: the matchup model's spec, unchanged
    R.cfg['dealt_decks_schedule'] = {}
    assert D.selfplay_spec(R, 4) == with_table and D.selfplay_spec(R, 2) is None
    # a stew specialist's spec (the pairing's metagame spec with dealt decks and the forced find): both schedules write
    monkeypatch.undo()
    pair, _ = A.pair_varied_specs(DELVER, DD)
    R = FakeRun({'spec': pair, 'matchup_every': 0, 'dealt_decks_schedule': dict(SCHED), 'forced_find_schedule': {}})
    s = json.loads(D.selfplay_spec(R, 128))
    assert s['dealt_decks'] == dict(A.PAIR_DEALT, p=0.5) and s['forced_find'] == json.loads(pair)['forced_find']
    assert {k: v for k, v in s.items() if k != 'dealt_decks'} == {k: v for k, v in json.loads(pair).items() if k != 'dealt_decks'}
    E.mtg_spec_check(json.dumps(s))


def test_the_package_setting():
    assert A.PACKAGE.settings['dealt_decks_schedule'] == {} and A.SETTING_CLASSES['dealt_decks_schedule'] == 'trainer'
    assert all('dealt_decks_schedule' not in p or not p['dealt_decks_schedule'] for p in A.PRESETS.values()), 'off in every preset'


# ---- "from": "boards": the decay starts by itself once every deck's choice table boards (docs/ENGINE.md 276.1)
LIST = [['A', 4], ['B', 4], ['S', 2]]
MAIN = [4, 4, 0]
BOARDS = {'choices': [[2, 0, 0, 0, [4, 2, 2]], [2, 0, 0, 1, list(MAIN)]]}
ALL_MAIN = {'choices': [[2, 0, 0, 0, list(MAIN)], [2, 0, 0, 1, list(MAIN)]]}


def _mirror_version(table):
    return {'list': LIST, 'main': MAIN, 'table': table}


def _pair_version(t0, t1):
    l0, l1 = LIST, [['X', 4], ['Y', 4], ['Z', 3]]
    tabs = [dict(t, list=l) for t, l in ((t0, l0), (t1, l1)) if t is not None]
    return {'pairing': {'mirror': False, 'decks': [{'name': 'd0', 'list': l0, 'main': MAIN},
                                                    {'name': 'd1', 'list': l1, 'main': [4, 4, 0]}]},
            'tables': tabs}


def _use(run, it, name, v=None):
    md = MU.mdir(run)
    os.makedirs(md, exist_ok=True)
    if v is not None:
        with open(os.path.join(md, name), 'w', encoding='utf-8') as f:
            json.dump(v, f)
    MU._append(os.path.join(md, 'used.jsonl'), {'iter': it, 'version': name})


def test_from_boards_holds_then_starts_once_and_never_moves(tmp_path, monkeypatch):
    monkeypatch.setattr(MU, 'selfplay_spec', lambda R, it: None)       # the used.jsonl rows below stand for it
    run = str(tmp_path / 'run')
    sched = {'start': 0.85, 'end': 0.15, 'from': 'boards', 'iters': 4}
    assert DS.check_schedule(sched) == sched
    R = FakeRun({'spec': A.SPEC_DELVER_BO3_VARIED, 'matchup_every': 2, 'dealt_decks_schedule': sched}, run=run)
    p = lambda it: json.loads(D.selfplay_spec(R, it))['dealt_decks']['p']
    assert p(1) == 0.85                                     # no version yet
    _use(run, 2, 'v0002.json', _mirror_version(None))       # no table
    _use(run, 3, 'v0003.json', _mirror_version(ALL_MAIN))   # a table that keeps the main 60
    assert p(2) == 0.85 and p(3) == 0.85 and not os.path.exists(os.path.join(run, DS.TRIGGER_FILE))
    _use(run, 5, 'v0005.json', _mirror_version(BOARDS))     # boards: the decay starts at iteration 5
    assert p(5) == 0.85 and p(5) == 0.85                    # every call for one iteration answers the same
    with open(os.path.join(run, DS.TRIGGER_FILE), encoding='utf-8') as f:
        assert json.load(f)['from'] == 5
    assert any('starts to fall' in ln for ln in R.lines)
    _use(run, 6, 'v0006.json', _mirror_version(None))       # a later version with no table: the start stays
    assert [p(it) for it in (6, 7, 9, 12)] == [0.675, 0.5, 0.15, 0.15]
    assert p(3) == 0.85                                     # (an earlier iteration asked again: before the start)


def test_from_boards_needs_every_deck_of_a_pairing(tmp_path, monkeypatch):
    monkeypatch.setattr(MU, 'selfplay_spec', lambda R, it: None)
    run = str(tmp_path / 'run')
    R = FakeRun({'spec': A.SPEC_DELVER_BO3_VARIED, 'matchup_every': 2,
                 'dealt_decks_schedule': {'start': 0.8, 'end': 0.2, 'from': 'boards', 'iters': 2}}, run=run)
    p = lambda it: json.loads(D.selfplay_spec(R, it))['dealt_decks']['p']
    _use(run, 1, 'v0001.json', _pair_version(BOARDS, ALL_MAIN))     # one side boards: hold
    _use(run, 2, 'v0002.json', _pair_version(BOARDS, None))         # the other side has no table: hold
    assert p(1) == 0.8 and p(2) == 0.8
    _use(run, 3, 'v0003.json', _pair_version(BOARDS, BOARDS))       # both board: starts at 3
    assert [p(it) for it in (3, 4, 5)] == [0.8, 0.5, 0.2]
    assert DS.version_boards(_pair_version(BOARDS, BOARDS)) and not DS.version_boards(_pair_version(ALL_MAIN, BOARDS))
    assert DS.version_boards(_mirror_version(BOARDS)) and not DS.version_boards(_mirror_version(None))


def test_from_boards_refusals():
    from zero.run import EncodingMismatch
    with pytest.raises(ValueError, match='boards'):
        DS.check_schedule({'start': 0.8, 'from': 'soon'})
    bad = FakeRun({'spec': A.SPEC_DELVER_BO3_VARIED, 'matchup_every': 0,
                   'dealt_decks_schedule': {'start': 0.8, 'end': 0.2, 'from': 'boards', 'iters': 2}})
    with pytest.raises(EncodingMismatch, match='matchup'):
        D.selfplay_spec(bad, 0)
    assert DS.p_at({'start': 0.8, 'end': 0.2, 'from': 'boards', 'iters': 2}, 50) == 0.8     # not found: start
