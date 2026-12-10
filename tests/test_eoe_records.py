"""The deck evaluator's games from the run's game records (docs/ENGINE.md 279, mtgz.sealed.records): EoE self-play games
of two searching network seats (a uniform network), each seat's deck chosen by an exported evaluator (the engine's
fixture scorer_set.json; explore builds too), played with the engine's game log on (what a run's local self-play
writes) and recorded from the driver's game log as zero-core records them (`gamerec.from_row`), plus evaluation games
in the log. The records' lines equal to the log's field for field (the time aside), the source rule, the retrain's
snapshot from the records (evaluation games and record-less iterations from the log), the cache, records of another
engine left out and said, a record that does not replay failing loudly, a game that did not end writing no line, the
played checkpoint of a records game, the run log's loud lines and the refusal of remote self-play without records."""
import json
import os
import shutil
import time

import pytest

import mtgz.az as P
from mtgz import _engine as E
from mtgz.az import games as G
from mtgz.az import run as RUN
from mtgz.az.infer import UniformEvaluator, drive
from mtgz.sealed import evaluator as EV
from mtgz.sealed import games as GL
from mtgz.sealed import records as REC
from mtgz.sealed import rolling as RO
from zero import gamerec as GR

FIXTURES = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'engine', 'tests', 'data')
EVALUATOR = os.path.join(FIXTURES, 'scorer_set.json').replace(os.sep, '/')
SPEC = json.dumps({'sealed': {'set': 'eoe', 'collation': 'paper', 'best_share': 0.5,
                              'deck_choice': {'k': 6, 'explore': 0.25, 'by': 'evaluator', 'evaluator': EVALUATOR}},
                   'max_turns': 12})
OTHER = {'pkg': 'mtgz', 'commit': '0' * 40, 'core': '0' * 40, 'engine': '00000000deadbeef', 'module': 'x'}
ITERS = 3
PER_ITER = 6
IGNORED = ('time', 'iter', 'net', 'src')       # the fields a records line sets from its record (module docs)


def play(seed, n=PER_ITER):
    """`n` self-play games of two searching network seats -> the driver's result rows (with their game logs)."""
    seat = G.nn_seat('m', 4, selfplay=True, sims_fast=2, p_full=0.5, temp_moves=10, sims_minor=2)
    drv = G.Driver('mtg_eoe', [[seat, seat]] * n, spec=SPEC, concurrency=3, seed=seed, threads=2, record=True)
    drv.set_game_log(True)
    drive(drv, {'m': UniformEvaluator()})
    drv.take_samples()
    return drv.take_results()


def play_eval(seed):
    """Two evaluation games (the run's evaluation pools: spec decks 'eval') of the heuristic: the log's, never records."""
    h = G.seat_dict('heuristic')
    drv = G.Driver('mtg_eoe', [[h, h]] * 2, spec=P.EVAL_SPEC_EOE, concurrency=2, seed=seed, threads=2, record=False)
    drive(drv, {})
    return drv.take_results()


@pytest.fixture(scope='module')
def played(tmp_path_factory):
    """Run `local`: ITERS iterations of self-play (and two evaluation games each) with the game log on, records of
    source 'local' and metrics lines between the iterations. -> (base, run, result rows per iteration)."""
    base = tmp_path_factory.mktemp('eoe_records')
    run = str(base / 'local')
    os.makedirs(os.path.join(run, 'games'))
    rows = {}
    E.game_log(os.path.join(run, 'games', 'games-1.jsonl'))
    try:
        for it in range(1, ITERS + 1):
            rows[it] = play(100 + it)
            play_eval(200 + it)
            time.sleep(0.01)
            with open(os.path.join(run, 'metrics.jsonl'), 'a', encoding='utf-8') as f:
                f.write(json.dumps({'iter': it, 'time': time.time()}) + '\n')
            time.sleep(0.01)
    finally:
        E.game_log(None)
    w = GR.Records(run)
    for it, rs in rows.items():
        w.add_rows(it, 'local', rs)
        w.close(it, {'local': len(rs)})
    return base, run, rows


def records_run(base, played_run, name, srcs, builds=None, edit=None):
    """A copy of the played run (its game log and metrics) whose records come from sources `srcs` per iteration
    ({it: source}; None: no records), each iteration's file written with `builds[it]` (None: this checkout's engine),
    each record through `edit(it, record)` when given."""
    run = str(base / name)
    if os.path.isdir(run):
        shutil.rmtree(run)
    shutil.copytree(played_run, run, ignore=shutil.ignore_patterns('records', 'evaluators'))
    w = GR.Records(run)
    for it in range(1, ITERS + 1):
        if srcs.get(it) is None:
            continue
        specs, rs = GR.read_iteration(played_run, it)
        rs = [edit(it, dict(r)) if edit else dict(r) for r in rs]
        w.add(it, srcs[it], [(r, specs[r['spec']]) for r in rs], build=(builds or {}).get(it))
        w.close(it, {srcs[it]: len(rs)})
    return run


def log_lines(run):
    """The played run's game log: ({spec key: spec line}, {seed: self-play game line}, [evaluation game lines])."""
    specs, sp, ev = {}, {}, []
    with open(os.path.join(run, 'games', 'games-1.jsonl'), encoding='utf-8') as f:
        for x in f:
            v = json.loads(x)
            if 'seats' not in v:
                specs[v['spec']] = v
            elif specs[v['spec']]['decks'] == 'eval':
                ev.append(v)
            else:
                sp[v['seed']] = v
    return specs, sp, ev


def strip(g):
    return {k: v for k, v in g.items() if k not in IGNORED}


def test_the_records_replay_into_the_logs_lines(played):
    base, run, rows = played
    specs, logged, _ = log_lines(run)
    assert len(logged) == ITERS * PER_ITER
    got = REC.games_of(run, list(range(1, ITERS + 1)))
    recs = {it: GR.read_iteration(run, it)[1] for it in range(1, ITERS + 1)}
    n = 0
    for it in range(1, ITERS + 1):
        o = got[it]
        assert o['records'] == PER_ITER and not o['cached'] and 'excluded' not in o
        t_of = {r['seed']: r for r in recs[it]}
        for sl, gl in o['lines']:
            assert strip(gl) == strip(logged[gl['seed']]), 'every field of the live line (the time aside)'
            assert sl == specs[gl['spec']], 'the spec line the live game wrote'
            r = t_of[gl['seed']]
            assert (gl['time'], gl['iter'], gl['net'], gl['src']) == (r['t'], it, r['nets'][1], 'local')
            n += 1
    assert n == ITERS * PER_ITER
    seats = [s for g in logged.values() for s in g['seats']]
    # the deck choice by the evaluator round-trips (its sha256 and the chosen deck's score), explore builds too
    chosen = [s for s in seats if s['mode'] == 'chosen']
    assert chosen and all(len(s['evaluator']) == 64 and isinstance(s['score'], float) for s in chosen)
    assert any(s['mode'] == 'explore' for s in seats)
    assert all(g['searched'] == [True, True] for g in logged.values())


def test_a_game_that_did_not_end_writes_no_line_and_a_bad_record_fails(played):
    base, run, rows = played
    GDB = REC.gamedb()
    specs, recs = GR.read_iteration(run, 1)
    r = recs[0]
    # (stopped unfinished: the driver's max_steps - no line, live or replayed)
    cut = dict(r, actions=None, steps=list(GDB.actions_of(r))[:20], n_actions=20, over=False, result=[0.0, 0.0])
    assert REC.replay_record(E, GDB, cut, specs[r['spec']]) == []
    bad = dict(r, result=[0.25, 0.75])
    with pytest.raises(RuntimeError, match=f'iteration 1 source local game {r["gid"]}.*replayed result'):
        REC.replay_record(E, GDB, bad, specs[r['spec']])
    no_net = dict(r, nets=None)
    with pytest.raises(RuntimeError, match='no network named'):
        REC.replay_record(E, GDB, no_net, specs[r['spec']])
    # through the retrain's path: one changed result in a farm iteration fails the snapshot, never a dropped game
    farm = records_run(base, run, 'bad', {it: 'pool:x' for it in range(1, ITERS + 1)},
                       edit=lambda it, x: dict(x, result=[0.25, 0.75])
                       if it == 2 and x['gid'] == r['gid'] else x)
    with pytest.raises(RuntimeError, match='iteration 2 source pool:x game'):
        RO.snapshot(farm, 1, ITERS, str(base / 'bad_snap'))


def test_the_source_rule(played):
    base, run, rows = played
    assert REC.data_source(run, 1, ITERS)[0] == 'log', 'local self-play only: the log covers the window'
    assert REC.data_source(str(base / 'nowhere'), 1, ITERS) == ('log', 'no game records in the window')
    farm = records_run(base, run, 'farm', {it: 'pool:x' for it in range(1, ITERS + 1)})
    src, why = REC.data_source(farm, 1, ITERS)
    assert src == 'records' and 'off this machine' in why
    mixed = records_run(base, run, 'mixed', {1: 'local', 2: 'pool:x', 3: 'local'})
    assert REC.data_source(mixed, 1, ITERS)[0] == 'records' and REC.data_source(mixed, 3, 3)[0] == 'log'


def snap_games(snap):
    specs, games = GL.load(snap)
    times = GL.iteration_times(snap)
    return specs, games, times


def test_the_snapshot_from_the_log_and_from_the_records(played):
    base, run, rows = played
    _, logged, ev = log_lines(run)
    # the log (local only): every game of the window, as before
    info = {}
    n, seen = RO.snapshot(run, 1, ITERS, str(base / 'snap_log'), info=info)
    assert n == ITERS * (PER_ITER + 2) and seen == [1, 2, 3]
    assert info['source'] == 'log' and info['selfplay_games'] == ITERS * PER_ITER and info['eval_games'] == 2 * ITERS
    _, lg, times = snap_games(str(base / 'snap_log'))
    log_iter = {g['seed']: GL.game_iteration(g, times) for g in lg if g['phase'] == 'selfplay'}
    # the farm: the self-play games from the records, the evaluation games from the log
    farm = records_run(base, run, 'farm_snap', {it: 'pool:x' for it in range(1, ITERS + 1)})
    info = {}
    snap = str(base / 'snap_farm')
    n, seen = RO.snapshot(farm, 1, ITERS, snap, jobs=2, info=info)
    assert n == ITERS * (PER_ITER + 2) and seen == [1, 2, 3]
    assert (info['source'], info['games_records'], info['games_log'], info['eval_games']) == \
        ('records', ITERS * PER_ITER, 0, 2 * ITERS)
    assert info['records_iterations'] == '1-3' and info['excluded'] == [] and info['excluded_games'] == 0
    assert 'replayed from the records of iterations 1-3' in REC.data_note(info)
    specs, games, times = snap_games(snap)
    sp = [g for g in games if g['phase'] == 'selfplay']
    assert sorted(g['seed'] for g in sp) == sorted(logged)
    for g in sp:
        assert strip({k: v for k, v in g.items() if k not in ('file', 'phase')}) == strip(logged[g['seed']])
        assert GL.game_iteration(g, times) == g['iter'], "a records game's iteration: its record's"
        assert EV.played_checkpoint('m', g['iter'], ITERS, g.get('net')) == os.path.join('m', 'iter_0000.pt')
    assert sum(1 for g in games if g['phase'] == 'eval') == 2 * ITERS
    # (here each game's logged iteration is its accepting one: the metrics lines fall between the iterations)
    assert all(log_iter[g['seed']] == g['iter'] for g in sp)
    # the dataset reads them: the window's games, both seats searched, the iterations the records'
    ds = EV.dataset(snap)
    assert EV.describe(ds)['selfplay_games'] == ITERS * PER_ITER and sorted(set(ds['iter'])) == [1, 2, 3]
    # `--checkpoint played`: a log game by its iteration's network (iter_<it - 1>), a records game by the network its
    # record names - a farm game accepted into iteration 3 that was played by network 1 (a lagging lease) by iter_0001
    models = str(base / 'no_models')
    lag = records_run(base, run, 'lag', {it: 'pool:x' for it in range(1, ITERS + 1)},
                      edit=lambda it, x: dict(x, nets=[0, 1]) if it == 3 else x)
    RO.snapshot(lag, 1, ITERS, str(base / 'snap_lag'))
    for snap_dir, want in ((str(base / 'snap_log'), {1: 'iter_0000.pt', 2: 'iter_0001.pt', 3: 'iter_0002.pt'}),
                           (snap, {1: 'iter_0000.pt', 2: 'iter_0000.pt', 3: 'iter_0000.pt'}),
                           (str(base / 'snap_lag'), {1: 'iter_0000.pt', 2: 'iter_0000.pt', 3: 'iter_0001.pt'})):
        seen_ck = []
        real = EV.played_checkpoint

        def spy(m, it, last, net=None):
            seen_ck.append((it, net, os.path.basename(real(m, it, last, net))))
            return real(m, it, last, net)
        EV.played_checkpoint = spy
        try:
            with pytest.raises(FileNotFoundError, match='checkpoints missing'):
                EV.pregame_values(snap_dir, 'played', models=models, threads=1, assets=lag)
        finally:
            EV.played_checkpoint = real
        _, games, times = snap_games(snap_dir)
        sp = [k for k, g in enumerate(games) if g['phase'] == 'selfplay']
        assert len(seen_ck) == len(games) and len(sp) == ITERS * PER_ITER
        assert {(seen_ck[k][0], seen_ck[k][2]) for k in sp} == set(want.items()), snap_dir
        assert all(seen_ck[k][1] is None for k in range(len(games)) if k not in sp), 'evaluation games: by iteration'


def test_an_iteration_without_records_comes_from_the_log(played):
    base, run, rows = played
    part = records_run(base, run, 'part', {1: 'pool:x', 2: None, 3: 'pool:x'})
    info = {}
    n, seen = RO.snapshot(part, 1, ITERS, str(base / 'snap_part'), info=info)
    assert info['records_iterations'] == '1, 3' and info['log_iterations'] == '2'
    assert (info['games_records'], info['games_log']) == (2 * PER_ITER, PER_ITER) and n == ITERS * (PER_ITER + 2)
    _, games, _ = snap_games(str(base / 'snap_part'))
    _, logged, _ = log_lines(run)
    assert sorted(g['seed'] for g in games if g['phase'] == 'selfplay') == sorted(logged)
    # a game logged before its accepting iteration (here: iteration 2's games also recorded in iteration 3) counts once
    twice = records_run(base, run, 'twice', {1: 'pool:x', 2: None, 3: None})
    specs, rs = GR.read_iteration(run, 2)
    w = GR.Records(twice)
    w.add(3, 'pool:y', [(r, specs[r['spec']]) for r in rs])
    _, r3 = GR.read_iteration(run, 3)
    w.add(3, 'pool:x', [(r, specs[r['spec']]) for r in r3])
    w.close(3, {'pool:x': len(r3), 'pool:y': len(rs)})
    info = {}
    n, _ = RO.snapshot(twice, 1, ITERS, str(base / 'snap_twice'), info=info)
    assert info['log_dupes'] == PER_ITER and info['games_log'] == 0 and n == ITERS * (PER_ITER + 2)
    assert 'counted once' in REC.data_note(info)


def test_the_replay_cache(played):
    base, run, rows = played
    farm = records_run(base, run, 'cached', {it: 'pool:x' for it in range(1, ITERS + 1)})
    cache = RO.replay_cache(farm)
    a = REC.games_of(farm, [1, 2, 3], cache=cache)
    b = REC.games_of(farm, [1, 2, 3], cache=cache)
    assert not any(a[i]['cached'] for i in a) and all(b[i]['cached'] for i in b)
    assert [a[i]['lines'] for i in a] == [b[i]['lines'] for i in b]
    # a changed iteration (its DONE.json) is replayed again
    p = os.path.join(GR.iter_dir(farm, 2), GR.DONE)
    d = json.load(open(p, encoding='utf-8'))
    d['time'] += 1
    json.dump(d, open(p, 'w', encoding='utf-8'))
    c = REC.games_of(farm, [1, 2, 3], cache=cache)
    assert [c[i]['cached'] for i in (1, 2, 3)] == [True, False, True]
    REC.prune_cache(cache, 3)
    assert sorted(os.listdir(cache)) == ['iter_0003.json.gz']


def test_records_of_another_engine_are_left_out_and_said(played):
    base, run, rows = played
    other = records_run(base, run, 'other', {it: 'pool:x' for it in range(1, ITERS + 1)}, builds={1: OTHER})
    info = {}
    n, seen = RO.snapshot(other, 1, ITERS, str(base / 'snap_other'), info=info)
    assert seen == [1, 2, 3], 'iteration 1 still has its evaluation games'
    assert (info['games_records'], info['games_log'], info['excluded_games']) == (2 * PER_ITER, 0, PER_ITER)
    ex = info['excluded']
    assert len(ex) == 1 and ex[0]['iterations'] == '1' and ex[0]['engine'] == OTHER['engine']
    assert ex[0]['why'] == 'other_engine' and ex[0]['games'] == PER_ITER and 'git worktree add' in ex[0]['hint']
    assert f'LEFT OUT {PER_ITER} games of iterations 1' in REC.data_note(info)
    _, games, _ = snap_games(str(base / 'snap_other'))
    assert sorted({g['iter'] for g in games if g['phase'] == 'selfplay'}) == [2, 3]


class FakeRun:
    def __init__(self, run, cfg):
        self.run = str(run)
        self.cfg = cfg
        self.lines = []

    def log(self, m):
        self.lines.append(m)


def test_the_run_log_says_a_starved_or_left_out_version(tmp_path):
    R = FakeRun(tmp_path, {})
    d = RO.job_dir(R.run, 8)
    os.makedirs(d)
    info = {'source': 'records', 'why': 'w', 'selfplay_games': 900, 'eval_games': 4, 'games_records': 800,
            'games_log': 100, 'log_iterations': '1', 'records': 800, 'records_iterations': '2-8',
            'cached_iterations': 0, 'seconds': 1.0, 'excluded_games': 120,
            'excluded': [{'why': 'other_engine', 'engine': 'e', 'commit': 'c' * 40, 'iterations': '1', 'games': 120}]}
    with open(os.path.join(d, 'status.json'), 'w', encoding='utf-8') as f:
        json.dump({'ok': True, 'sha256': 'a' * 64, 'games': 900, 'window': [1, 8], 'starved': True, 'min_games': 2400,
                   'min_games_per_iter': REC.MIN_GAMES_PER_ITER, 'data': info, 'data_note': REC.data_note(info)}, f)
    RO.poll(R)
    assert R.lines[0].startswith('deck evaluator v0008 published') and '- data: 900 self-play games' in R.lines[0]
    assert R.lines[1].startswith('DECK EVALUATOR STARVED v0008: fitted on 900 self-play games (< 2400')
    assert R.lines[2].startswith('DECK EVALUATOR v0008: 120 games of its window LEFT OUT')


def test_remote_self_play_without_records_is_refused(tmp_path):
    cfg = dict(RUN.DEFAULTS, game='mtg_eoe', spec=SPEC, evaluator_every=4, selfplay_remote='pool:eoe-x',
               game_records=0)
    R = FakeRun(tmp_path / 'r', cfg)
    os.makedirs(R.run)
    with pytest.raises(ValueError, match='--game-records 1'):
        RO.selfplay_spec(R, 1)
    assert not os.path.isdir(RO.edir(R.run)), 'refused before anything is written'
    # a selfplay_remotes file naming a pool too (it replaces the setting)
    R.cfg = dict(cfg, selfplay_remote='')
    with open(os.path.join(R.run, 'selfplay_remotes'), 'w') as f:
        f.write('pool:eoe-x\n')
    with pytest.raises(ValueError, match='pool:eoe-x.*--game-records 1'):
        RO.selfplay_spec(R, 1)
    # with the records on, or without the retrain, it plays
    R.cfg = dict(cfg, game_records=1)
    assert json.loads(RO.selfplay_spec(R, 1))['sealed']['deck_choice']['evaluator'].endswith('/evaluators/v0000.json')
    os.remove(os.path.join(R.run, 'selfplay_remotes'))
    R2 = FakeRun(tmp_path / 'r2', dict(cfg, evaluator_every=0))
    assert RO.selfplay_spec(R2, 1) is None


def tiny_net(path, seed=0):
    import torch
    from zero.net import make_net, save
    torch.manual_seed(seed)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    save(make_net(G.info('mtg_eoe'), 'mtg_eoe', 'tokens', 16, 1, heads=2), path)
    return path


def test_a_retrain_from_the_records(played):
    """The job on farm self-play up to its training: the snapshot from the records, the values by the played networks
    (`--assets`), then train - which a window this small fails (its 17lands yardstick on a constant ranking: no
    Spearman) - so the failure's status and the run log carry the data note."""
    base, run, rows = played
    farm = records_run(base, run, 'retrain', {it: 'pool:x' for it in range(1, ITERS + 1)})
    for k in range(ITERS):
        tiny_net(os.path.join(farm, 'models', f'iter_{k:04d}.pt'), seed=k)
    lines = []
    with pytest.raises(RuntimeError, match='evaluator train exit'):
        RO.retrain(farm, ITERS, 1, val_iters=1, kind='linear', threads=1, check_decks=20, log=lines.append)
    st = json.load(open(os.path.join(RO.job_dir(farm, ITERS), 'status.json'), encoding='utf-8'))
    assert not st['ok'] and st['data']['source'] == 'records' and st['data']['games_records'] == ITERS * PER_ITER
    assert st['starved'] and st['min_games'] == REC.MIN_GAMES_PER_ITER * ITERS
    assert any(x.startswith('# STARVED') for x in lines)
    v = EV.load_values(os.path.join(RO.job_dir(farm, ITERS), 'values.npz'))
    assert v['meta']['games'] == ITERS * (PER_ITER + 2) and v['meta']['checkpoints'] == ITERS
    assert sorted(os.listdir(RO.replay_cache(farm))) == [f'iter_{i:04d}.json.gz' for i in range(1, ITERS + 1)]
    R = FakeRun(farm, {})
    RO.poll(R)
    assert R.lines[0].startswith(f'EVALUATOR RETRAIN FAILED v{ITERS:04d}')
    assert R.lines[0].endswith(f'- data: {st["data_note"]}') and 'replayed from the records' in R.lines[0]
