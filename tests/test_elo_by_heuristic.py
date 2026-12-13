"""tools/elo_by_heuristic.py: the Elo table split by heuristic version. Pure data in, no runs, no games."""
import json
import os
import sys

import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tools'))
import elo_by_heuristic as E  # noqa: E402

V = [('v1', 0), ('v2', 10)]
RES = {'anchor': 'heuristic', 'pairs': {
    'heuristic|iter_0003': [20.0, 100],
    'heuristic|iter_0012': [40.0, 100],
    'heuristic|random': [98.0, 100],
    'iter_0003|random': [49.0, 50],
    'iter_0001|iter_0003': [5.0, 20],
    'iter_0009|iter_0012': [7.0, 20],
    'iter_0011|iter_0012': [9.0, 20],
}}


def test_no_file_is_one_version(tmp_path):
    assert E.load_versions(None) == [('v1', 0)]
    assert E.load_versions(str(tmp_path / 'missing.json')) == [('v1', 0)]


def test_load_versions_sorted(tmp_path):
    p = tmp_path / 'v.json'
    p.write_text(json.dumps({'versions': [{'name': 'b', 'from_iter': 5}, {'name': 'a', 'from_iter': 0}]}))
    assert E.load_versions(str(p)) == [('a', 0), ('b', 5)]


@pytest.mark.parametrize('body', [{'versions': []}, {'versions': [{'name': 'a'}]},
                                  {'versions': [{'name': 'a', 'from_iter': 3}]},
                                  {'versions': [{'name': 'a', 'from_iter': 0}, {'name': 'a', 'from_iter': 4}]}])
def test_load_versions_refuses_malformed(tmp_path, body):
    p = tmp_path / 'v.json'
    p.write_text(json.dumps(body))
    with pytest.raises(ValueError):
        E.load_versions(str(p))


def test_version_of_boundaries():
    assert [E.version_of(i, V) for i in (0, 9, 10, 400)] == ['v1', 'v1', 'v2', 'v2']


def test_split_attributes_pairs_to_the_version_faced():
    tables, skipped = E.split_results(RES, V)
    assert set(tables['v1']['pairs']) == {'heuristic|iter_0003', 'iter_0001|iter_0003'}
    assert set(tables['v2']['pairs']) == {'heuristic|iter_0012', 'iter_0011|iter_0012'}
    assert skipped == ['heuristic|random']          # iter_0009|iter_0012 crosses versions, iter_0003|random is no yardstick
    assert tables['v1']['anchor'] == 'heuristic'


def test_split_does_not_modify_the_input():
    before = json.dumps(RES, sort_keys=True)
    E.split_results(RES, V)
    assert json.dumps(RES, sort_keys=True) == before


def test_vs_heuristic_rates_both_key_orders():
    t = {'pairs': {'heuristic|iter_0003': [20.0, 100], 'iter_0050|random': [1, 2], 'a|heuristic': [1.0, 4]}}
    assert E.vs_heuristic(t) == {'iter_0003': 0.8, 'a': 0.25}


def test_vs_heuristic_ignores_empty_pairs():
    assert E.vs_heuristic({'pairs': {'heuristic|iter_0001': [0.0, 0]}}) == {}


def test_report_without_fit_gives_rates_only():
    rep = E.report(RES, V)
    assert rep['v1']['vs_heuristic'] == {'iter_0003': 0.8}
    assert rep['v2']['vs_heuristic'] == {'iter_0012': 0.6}
    assert rep['v1']['elo'] == {} and rep['_skipped'] == ['heuristic|random']


def test_report_with_fit_keeps_only_checkpoints():
    def fake_fit(table):
        return {'heuristic': (1000.0, 0.0, 9), 'iter_0003': (1200.04, 30.0, 9)}
    rep = E.report(RES, V, fake_fit)
    assert rep['v1']['elo'] == {'iter_0003': [1200.0, 30.0]}


def test_empty_version_reports_no_checkpoints():
    rep = E.report({'pairs': {'heuristic|iter_0001': [10.0, 20]}}, V)
    assert rep['v2'] == {'checkpoints': 0, 'vs_heuristic': {}, 'elo': {}}


def test_main_text_and_json(tmp_path, capsys):
    d = tmp_path / 'elo'
    d.mkdir()
    (d / 'results.json').write_text(json.dumps(RES))
    (d / 'heuristic_versions.json').write_text(json.dumps({'versions': [{'name': 'v1', 'from_iter': 0},
                                                                          {'name': 'v2', 'from_iter': 10},
                                                                          {'name': 'v3', 'from_iter': 99}]}))
    assert E.main([str(tmp_path)]) == 0
    out = capsys.readouterr().out
    assert 'v1: 1 checkpoints' in out and 'v2: 1 checkpoints' in out and 'v3: no checkpoints evaluated' in out
    assert 'skipped' in out
    assert E.main([str(tmp_path), '--json']) == 0
    assert json.loads(capsys.readouterr().out)['v2']['vs_heuristic'] == {'iter_0012': 0.6}
