"""The deck evaluator shipped to the farm by its content (docs/ENGINE.md 278, zero-core docs/az.md 85): the farm spec
(`mtgz.sealed.assets.farm_spec`, the package's `spec_assets` hook), the engine resolving a content address from its
asset store, and the two specs - the run's (a path) and the farm's (`sha256:<hex>`) - choosing and playing the same."""
import json
import os

import pytest

import mtgz.az as P
from mtgz import _engine as E
from mtgz.az import games as G
from mtgz.az.infer import drive
from mtgz.sealed import assets as A
from mtgz.sealed import engine as SE
from mtgz.sealed import scorer as S
from zero import package
from zero import spec_assets as ZA


def choice_spec(js, k=6, explore=0.25, **dc):
    return json.dumps({'sealed': {'set': 'eoe', 'collation': 'paper', 'best_share': 0.5,
                                  'deck_choice': dict({'k': k, 'explore': explore, 'by': 'evaluator', 'evaluator': js}, **dc)},
                       'max_turns': 20})


@pytest.fixture(scope='module')
def exported(tmp_path_factory):
    d = tmp_path_factory.mktemp('farm_eval')
    e = S.random_evaluator('set', seed=23, members=2, d=5, k=2, hidden=6)
    js = str(d / 'set.json')
    e.export(js)
    return js, S.sha256_file(js)


def test_the_farm_spec_names_the_evaluator_by_its_content(exported, tmp_path):
    js, sha = exported
    spec = choice_spec(js)
    fs, assets = A.farm_spec(spec)
    dc = json.loads(fs)['sealed']['deck_choice']
    assert (dc['evaluator'], dc['evaluator_sha']) == ('sha256:' + sha, sha) and assets == {sha: js}
    # everything else as the run's spec has it
    want = json.loads(spec)
    want['sealed']['deck_choice'].update(evaluator='sha256:' + sha, evaluator_sha=sha)
    assert json.loads(fs) == want
    # the same through zero-core's hook (the package's spec_assets), which checks each file's sha256
    game = package.resolve_game('mtg_eoe')
    assert ZA.farm_spec(game, spec) == (fs, assets)
    # a pinned sha must be the file's
    assert A.farm_spec(choice_spec(js, evaluator_sha=sha))[0] == fs
    with pytest.raises(ValueError, match='not the spec'):
        A.farm_spec(choice_spec(js, evaluator_sha='0' * 64))
    # no file to ship: loud
    with pytest.raises(ValueError, match='not a file'):
        A.farm_spec(choice_spec(str(tmp_path / 'missing.json')))
    with pytest.raises(ValueError, match='content address'):
        A.farm_spec(fs)
    # any other spec plays on the farm as it is
    for other in (json.dumps({'sealed': {'set': 'eoe', 'collation': 'paper', 'deck_choice': {'k': 4}}}),
                  json.dumps({'sealed': {'set': 'eoe', 'collation': 'paper'}}), '{}', ''):
        assert A.farm_spec(other) == (other, {})
        assert ZA.farm_spec(game, other) == (other, {})
    # (the other MTG games have no hook)
    assert ZA.farm_spec(package.resolve_game('mtg'), spec) == (spec, {})


def test_the_evaluator_settings_are_the_trainers():
    """ENGINE.md 278: the rolling retrain stays on the trainer; the farm plays its exports as assets, so the settings
    are farm-capable (`trainer`), and an older worker build that still declares them python_only refuses them."""
    for k in ('evaluator_every', 'evaluator_window', 'evaluator_min_window', 'evaluator_val_iters', 'evaluator_kind',
              'evaluator_half_life', 'evaluator_threads'):
        assert P.SETTING_CLASSES[k] == 'trainer', k


def test_an_address_the_process_does_not_hold_is_an_error(tmp_path):
    e = S.random_evaluator('linear', seed=97, members=1, d=3, k=2, hidden=4)
    js = str(tmp_path / 'never.json')
    e.export(js)
    fs, _ = A.farm_spec(choice_spec(js))
    assert S.sha256_file(js) not in E.asset_shas()
    with pytest.raises(ValueError, match='no such asset'):
        SE.candidates(fs, 1)


def test_the_two_specs_choose_and_play_the_same(exported):
    js, sha = exported
    spec = choice_spec(js)
    fs, assets = A.farm_spec(spec)
    assert A.register_files(assets.values()) == [sha] and sha in E.asset_shas()
    n_chosen = 0
    for seed in range(8):
        a, b = SE.candidates(spec, seed), SE.candidates(fs, seed)
        assert a == b, seed
        n_chosen += sum(1 for s in a if s and s.get('explore') is None)
        assert all(s['evaluator_sha'] == sha for s in a if s)
    assert n_chosen > 4
    bot = G.seat_dict('heuristic')
    res = []
    for sp in (spec, fs):
        drv = G.Driver('mtg_eoe', [[bot, bot]] * 3, spec=sp, concurrency=3, seed=5, threads=2, record=False)
        drive(drv, {})
        res.append(sorted(drv.take_results(), key=lambda r: json.dumps(r, sort_keys=True)))
    assert len(res[0]) == 3 and all(r['over'] for r in res[0])
    assert res[0] == res[1]


def test_a_tampered_asset_is_refused(exported, tmp_path):
    js, sha = exported
    with open(js, 'rb') as f:
        data = f.read()
    with pytest.raises(ValueError):
        ZA.register_bytes({sha: data + b' '})
    assert os.path.getsize(js) == len(data)
