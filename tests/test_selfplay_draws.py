"""tools/selfplay_draws.py: draw share of kept self-play shards. Tiny synthetic shards, no runs."""
import json
import os
import sys

import numpy as np
import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tools'))
import selfplay_draws as S  # noqa: E402


def _shard(d, name, z):
    os.makedirs(d, exist_ok=True)
    np.savez(os.path.join(d, name), z=np.array(z, dtype=np.float16))


def test_shard_counts():
    assert S.shard_counts([[0.5, 0.5], [1, 0], [0, 1], [0.5, 0.5]]) == (4, 2)
    assert S.shard_counts(np.zeros((0, 2))) == (0, 0)


def test_shard_counts_bad_shape():
    with pytest.raises(ValueError):
        S.shard_counts([0.5, 0.5])


def test_report(tmp_path):
    run = tmp_path
    _shard(run / 'data' / 'iter_0001', 'a.npz', [[0.5, 0.5], [1, 0]])
    _shard(run / 'data' / 'iter_0001', 'b.npz', [[0.5, 0.5], [0.5, 0.5]])
    _shard(run / 'data' / 'iter_0002', 'a.npz', [[1, 0], [0, 1]])
    (run / 'metrics.jsonl').write_text(
        json.dumps({'iter': 1, 'selfplay': {'rounds': 44.5, 'avg_score': 11.0}}) + '\n\n')
    rep = S.report(str(run))
    assert [r['iter'] for r in rep] == [1, 2]
    assert rep[0]['rows'] == 4 and rep[0]['draw_rows'] == 3 and rep[0]['draw_share'] == 0.75
    assert rep[0]['rounds'] == 44.5
    assert rep[1]['draw_share'] == 0.0 and rep[1]['rounds'] is None
    assert [r['iter'] for r in S.report(str(run), last=1)] == [2]


def test_empty_iteration_and_missing_metrics(tmp_path):
    os.makedirs(tmp_path / 'data' / 'iter_0005')
    rep = S.report(str(tmp_path))
    assert rep[0]['rows'] == 0 and rep[0]['draw_share'] is None


def test_main(tmp_path, capsys):
    assert S.main([str(tmp_path)]) == 0
    assert 'no kept' in capsys.readouterr().out
    _shard(tmp_path / 'data' / 'iter_0003', 'a.npz', [[0.5, 0.5], [1, 0]])
    assert S.main([str(tmp_path)]) == 0
    assert 'draw rows 50.0%' in capsys.readouterr().out
    assert S.main([str(tmp_path), '--json']) == 0
    assert json.loads(capsys.readouterr().out)[0]['draw_rows'] == 1
