"""tools/heldout_track.py (held-out losses of a run's checkpoints into one CSV per set): the checkpoint list, the
iterations to score, the `seen` flag, the set's game check, the CSV (header once, another set refused), and one
end-to-end pass on a small run of this build (Delver mirror shards, tiny token networks): every checkpoint scored
once, the ones that trained on the set's rows marked, a second pass adding only the new checkpoint."""
import csv
import json
import os
import sys

import pytest

import mtgz.az  # noqa: F401
from mtgz.az import decklists
from mtgz.az import games as G
from mtgz.az.infer import UniformEvaluator, drive

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tools'))
import heldout_track as T  # noqa: E402


def touch(p):
    with open(p, 'wb') as f:
        f.write(b'x')


def test_checkpoints_lists_iterations_only(tmp_path):
    for n in ('iter_0010.pt', 'iter_0002.pt', 'opt_latest.pt', 'swa_0001_0002.pt', 'iter_0003.pt.tmp', 'notes.txt'):
        touch(tmp_path / n)
    assert [it for it, _ in T.checkpoints(str(tmp_path))] == [2, 10]


def test_todo_skips_done_and_steps_from_start():
    ck = [(i, f'iter_{i:04d}.pt') for i in range(1, 11)]
    assert [i for i, _ in T.todo(ck, set())] == list(range(1, 11))
    assert [i for i, _ in T.todo(ck, {2, 3}, start=2)] == list(range(4, 11))
    assert [i for i, _ in T.todo(ck, {7}, start=1, every=3)] == [1, 4, 10]
    assert [i for i, _ in T.todo(ck, set(), every=0)] == list(range(1, 11))     # (0 = every one)


def test_seen_follows_the_training_window():
    assert [T.seen(i, 486, 6) for i in (485, 486, 491, 492)] == [False, True, True, False]
    assert T.seen(5, [1, 4], 2) is True and T.seen(3, [1, 4], 2) is False
    assert T.seen(5, None, 6) is None and T.seen(5, 4, None) is None


def test_same_game_without_layout_compares_names_before_resolution():
    # a set written by zero.heldout make: `game` without `game_layout` (it would resolve to 'mtg_v7')
    assert T.same_game({'game': 'mtg'}, {'game': 'mtg', 'game_layout': 8}) is None
    assert 'team_draft' in T.same_game({'game': 'team_draft'}, {'game': 'mtg', 'game_layout': 8})
    assert T.same_game({}, {'game': 'mtg'}) is None and T.same_game({'game': 'mtg'}, {}) is None


def test_same_game_with_layout_compares_resolved_games():
    assert T.same_game({'game': 'mtg', 'game_layout': 8}, {'game': 'mtg', 'game_layout': 8}) is None
    assert T.same_game({'game': 'mtg_v7'}, {'game': 'mtg_v7'}) is None
    why = T.same_game({'game': 'mtg', 'game_layout': 8}, {'game': 'mtg_v7'})
    assert why and "'mtg_v7'" in why
    why = T.same_game({'game': 'mtg', 'game_layout': 7}, {'game': 'mtg', 'game_layout': 8})
    assert why and 'GameAliasError' in why                      # (a layout this build does not play: reported)


def test_flatten_reads_decision_and_view_rows():
    r = {'rows': 100, 'set': 'abc', 'seconds': 1.5,
         'decision': {'rows': 80, 'decisions': 70, 'value_ce': 0.57, 'value_acc': 0.7, 'value_brier': 0.2,
                      'policy_ce': 0.6, 'policy_top1': 0.8},
         'view': {'rows': 20, 'value_ce': 0.6, 'value_acc': 0.65, 'value_brier': 0.21}}
    row = T.flatten(r, 12, '/x/models/iter_0012.pt', False)
    assert row['iter'] == 12 and row['seen'] == 0 and row['ckpt'] == 'iter_0012.pt'
    assert (row['value_ce'], row['policy_top1'], row['view_value_ce'], row['decisions']) == (0.57, 0.8, 0.6, 70)
    assert T.flatten({'rows': 1, 'decision': {}}, 1, 'p', None)['seen'] == ''
    assert set(row) == set(T.COLUMNS)


def test_csv_header_once_and_another_set_refused(tmp_path):
    p = str(tmp_path / 'sub' / 'h.csv')
    assert T.read_done(p, 's1') == set()
    T.append(p, [{'iter': 3, 'set': 's1', 'value_ce': 0.5}])
    T.append(p, [{'iter': 5, 'set': 's1'}])
    with open(p, newline='', encoding='utf-8') as f:
        rows = list(csv.reader(f))
    assert rows[0] == T.COLUMNS and len(rows) == 3 and rows[2][T.COLUMNS.index('value_ce')] == ''
    assert T.read_done(p, 's1') == {3, 5}
    with pytest.raises(ValueError, match='one CSV per set'):
        T.read_done(p, 's2')


def test_tracker_refuses_a_directory_that_is_not_a_run(tmp_path):
    with pytest.raises(FileNotFoundError, match='not a run'):
        T.Tracker(str(tmp_path), str(tmp_path / 'set.npz'), str(tmp_path / 'h.csv'))


def test_a_pass_scores_each_checkpoint_once_and_marks_the_seen_ones(tmp_path):
    import torch
    from zero import package
    from zero.data import ShardWriter, shard_format
    from zero.heldout import HeldOut, make, shard_meta
    from zero.net import make_net, save
    info = G.info('mtg')
    meta = {'game': 'mtg', **package.layout_stamp('mtg'), 'features': info['num_features'],
            'actions': info['num_actions'], **shard_format({'shard_sparse': 1}, info)}
    run = tmp_path / 'run'
    seat = G.nn_seat('m', 4, selfplay=True, sims_fast=2, p_full=0.5, temp_moves=10)
    drv = G.Driver('mtg', [[seat, seat]] * 2, spec=decklists.mirror_spec(decklists.IZZET_DELVER, max_turns=40),
                   concurrency=2, threads=1, seed=3, record=True, max_steps=20000)
    w = ShardWriter(str(run / 'data' / 'iter_0003'), 'c00', rows=4096, meta=dict(meta, iter=3))
    drive(drv, {'m': UniformEvaluator()}, on_batch=lambda lb: w.add(drv.take_samples()))
    w.add(drv.take_samples())
    assert w.close()['samples'] > 50
    hs = str(tmp_path / 'set.npz')
    make(str(run / 'data' / 'iter_0003'), hs, rows=48)
    os.makedirs(run / 'models')
    torch.manual_seed(0)
    nets = {i: make_net(info, 'mtg', 'tokens', 16, 1, heads=2) for i in (1, 3, 4, 6)}
    for i in (1, 3, 4):
        save(nets[i], str(run / 'models' / f'iter_{i:04d}.pt'), {'iter': i})
    touch(run / 'models' / 'opt_latest.pt')
    (run / 'config.json').write_text(json.dumps({'window': 2, 'game': 'mtg'}))
    set_meta = shard_meta(hs)
    if set_meta.get('game_layout') is None:
        # the pinned zero-core's make drops the layout: its own eval path refuses the set, the tracker scores it
        with pytest.raises(ValueError, match='mtg_v7'):
            HeldOut([hs], game=package.record_game(nets[1].config))
    out = str(tmp_path / 'h.csv')
    logs = []
    t = T.Tracker(str(run), hs, out, log=logs.append)
    rows = t.step()
    assert [(r['iter'], r['seen']) for r in rows] == [(1, 0), (3, 1), (4, 1)]
    assert all(r['rows'] == 48 and 0 < r['value_ce'] < 5 and r['set'] == t.H.name for r in rows)
    assert t.step() == []                                       # nothing new: nothing appended
    save(nets[6], str(run / 'models' / 'iter_0006.pt'), {'iter': 6})
    assert [(r['iter'], r['seen']) for r in t.step()] == [(6, 0)]
    with open(out, newline='', encoding='utf-8') as f:
        assert [int(r['iter']) for r in csv.DictReader(f)] == [1, 3, 4, 6]
    # main: the same CSV, nothing left to score
    assert T.main(['--run', str(run), '--set', hs, '--csv', out]) == 0
    with open(out, newline='', encoding='utf-8') as f:
        assert len(list(csv.DictReader(f))) == 4
