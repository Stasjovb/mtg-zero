"""The deck evaluator's self-play games from the run's game records (docs/ENGINE.md 280): every self-play game an
iteration's quota accepted - the desktop's driver's, a remote host's workers', the farm's - as the EoE game log's lines
(docs/ENGINE.md 107.1, 107.3: the spec line and the version-2 game line), so the rolling retrain (mtgz.sealed.rolling,
ENGINE.md 112.4) reads farm self-play as it reads local self-play. The design is section 273's (mtgz.az.bo3_records,
the matchup model's) for EoE's single games.

**Why.** The game log (`<run>/games/games-<pid>.jsonl`) is written by the engine of the run's own process: only its local
self-play logs. Under farm self-play the evaluator's retrain would starve, or train on the desktop's share alone. The
run's game records (zero-core `game_records`, `<run>/records/iter_NNNN/*.jsonl.gz` + DONE.json, zero/gamerec.py) hold
every accepted game.

**How.** Each record (a single `mtg_eoe` game: `new_game(spec, n, seed)` + its actions) is replayed - as tools/gamedb.py
replays a game light: its game made from the record's spec and seed, its actions stepped, `check_end` (the record's
over / result; a mismatch raising, never a dropped game) - with the engine's game log on for that game alone
(gamedb's `_game_log_on` / `_game_log_off`). The lines the engine writes are the lines the live game wrote to its
process's log (the same engine: `game_log::Record::finish` at the step that ends the game; a game that did not end -
resigned, stopped - writes none, live or replayed). Four fields differ by meaning and are set from the record:

* `searched` (whose search dealt a world of the game): a replay searches nothing. A self-play record's seats are
  network seats, and a network seat's search deals worlds at each of its decisions with more than one legal action (the
  driver plays a single legal action without a search, zero-core driver/worker.rs `advance_slot`): `searched[p]` = seat
  p had such a decision in the game. Checked equal to the log's on the tests' games and the live run's.
* `time`: the record's `t` (the replay's wall clock is not the game's).
* `iter` (added): the record's accepting iteration - `mtgz.sealed.games.game_iteration` takes a line's own `iter` before
  its time, so the retrain's window, split and recency read it.
* `net` (added): the network that played the game's end, the newest of the record's `nets` (checkpoint
  `models/iter_<net>.pt`): `--checkpoint played` values the game by it (`mtgz.sealed.evaluator.played_checkpoint`) - a
  log game's is its iteration's newest network, `iter_<iteration - 1>`, which is the same for a local game, while a farm
  game may lag (zero-core `pool_max_stale`). A record without `nets` is refused (no network to value it by).
* `src` (added): the record's source ('local', a remote host's worker, 'pool:<farm run>').

**The engine.** A record replays only on the engine that played it (gamedb's identity check over the files' build lines,
bo3_records' `judge_iteration`). An iteration whose records another engine played (the run re-pinned since) is LEFT
OUT, counted and said - never replayed on the wrong engine, never refused (a re-pin would starve a whole window).

**The evaluator by content address.** A farm spec names its evaluator `"sha256:<hex>"` (the run's file, docs/ENGINE.md
278): every replaying process first registers the run's evaluators into its engine (`mtgz.sealed.assets
.register_evaluators(run)`).

**Cost.** `jobs` > 1 replays in that many processes at below-normal priority (gamedb's worker init); an iteration's lines
are cached (`cache`: `iter_NNNN.json.gz`, keyed by its DONE.json, the engine and this module's format), so a rolling
retrain replays each iteration once.
"""
import gzip
import hashlib
import json
import os
import time

FORMAT = 'mtgz-eoe-records/1'
GAME = 'mtg_eoe'
CHUNK = 64                     # records per replay task
# a retrain's window with fewer self-play games than this per iteration is STARVED: published, and said loudly. A module
# constant, not a run setting: every run setting must be known to the farm worker's setting classes
# (tests/test_farm_release.py). Run 2 plays ~600 self-play games an iteration; half of that is a share gone missing.
MIN_GAMES_PER_ITER = 300


def gamedb():
    from mtgz.az import bo3_records as BR
    return BR.gamedb()


def _register(run):
    from . import assets
    assets.register_evaluators(run)


def replay_record(E, GDB, rec, spec_txt):
    """One EoE self-play record replayed with the game log on -> its game log lines: [] (a game that did not end: no
    line, as live) or [spec line, game line] (module docs: `searched` from the replay, `time`, `iter`, `net`, `src`
    from the record). Raises when it does not replay as recorded."""
    spec = json.loads(spec_txt)
    where = f'iteration {rec.get("it")} source {rec.get("src")} game {rec.get("gid")} (seed {rec.get("seed")})'
    if 'sealed' not in spec:
        raise ValueError(f'{where}: not an EoE sealed spec (no "sealed")')
    if rec.get('branch') is not None:
        raise ValueError(f'{where}: a branch record (zero-core records/2): the evaluator reads games only')
    if GDB.chained(rec, spec):
        raise ValueError(f'{where}: a chained contest: EoE self-play games are single games')
    n = int(rec['n'])
    path = GDB._game_log_on(E)
    if path is None:
        raise ValueError('this engine has no game log (docs/ENGINE.md 107.1): no lines to give')
    try:
        g = E.Game(GAME, spec_txt, n, int(rec['seed']))
        decided = [False] * n
        for a in GDB.actions_of(rec):
            if g.to_move is None:
                raise ValueError(f'game {rec["gid"]}: actions after the game ended')
            if len(g.legal()) > 1:
                decided[g.to_move] = True
            g.step(int(a))
        GDB.check_end(g, rec)
        ended = g.to_move is None or bool(g.aborted)
    except Exception as e:                     # (loud: the caller's retrain fails with it)
        GDB._game_log_off(E, path)
        raise RuntimeError(f'{where}: {type(e).__name__}: {e}') from e
    lines = GDB._game_log_off(E, path)
    specs = [x for x in lines if 'sealed' in x]
    games = [x for x in lines if 'seats' in x]
    if len(specs) + len(games) != len(lines) or len(games) != int(ended) or len(specs) != int(ended):
        raise RuntimeError(f'{where}: the replay wrote {len(specs)} spec and {len(games)} game lines '
                           f'({len(lines)} lines), its game {"ended" if ended else "did not end"}')
    if not ended:
        return []
    gl = games[0]
    if gl['spec'] != specs[0]['spec'] or gl['seed'] != int(rec['seed']) or gl['n_actions'] != int(rec['n_actions']):
        raise RuntimeError(f'{where}: the game line names spec {gl["spec"]} seed {gl["seed"]} with {gl["n_actions"]} '
                           f'actions, not the record\'s')
    nets = rec.get('nets')
    if not nets or nets[-1] is None:
        raise RuntimeError(f'{where}: no network named (`nets` {nets}): the game cannot be valued by the network that '
                           f'played it')
    gl['searched'] = decided
    gl['time'] = rec['t']
    gl['iter'] = int(rec['it'])
    gl['net'] = int(nets[-1])
    gl['src'] = str(rec.get('src'))
    return [specs[0], gl]


def replay_lines(items):
    """[(record, spec JSON)] -> [each record's lines] (a process pool's task; module docs)."""
    GDB = gamedb()
    import mtgz.az  # noqa: F401
    from mtgz import _engine as E
    return [replay_record(E, GDB, rec, spec_txt) for rec, spec_txt in items]


def _worker_init(run):
    gamedb()._worker_init()
    _register(run)


def _cache_key(run, it, engine):
    from zero import gamerec as GR
    with open(os.path.join(GR.iter_dir(run, it), GR.DONE), 'rb') as f:
        done = f.read()
    return hashlib.sha256(f'{FORMAT}|{engine}|'.encode() + done).hexdigest()[:24]


def _cache_path(cache, it):
    return os.path.join(cache, f'iter_{it:04d}.json.gz')


def _read_cache(cache, it, key):
    if not cache:
        return None
    try:
        with gzip.open(_cache_path(cache, it), 'rt', encoding='utf-8') as f:
            x = json.load(f)
    except (OSError, ValueError, EOFError):
        return None
    return x if x.get('format') == FORMAT and x.get('key') == key else None


def _write_cache(cache, it, x):
    os.makedirs(cache, exist_ok=True)
    p = _cache_path(cache, it)
    tmp = p + f'.{os.getpid()}.tmp'
    with gzip.open(tmp, 'wt', encoding='utf-8', compresslevel=6) as f:
        json.dump(x, f, separators=(',', ':'))
    os.replace(tmp, p)


def prune_cache(cache, lo):
    """Delete the cached iterations before `lo` (out of every later window)."""
    from mtgz.az import bo3_records as BR
    BR.prune_cache(cache, lo)


def games_of(run, its, jobs=1, cache=None, log=None):
    """The record iterations `its` of `run` -> {it: {'records', 'missing' (DONE.json's accepted games without a record),
    and either 'lines': [[spec line, game line] per record whose game ended, in record order], 'engine', 'cached', or
    'excluded': {'why', 'engine', 'commit', 'core', 'hint'}}} (module docs). Replays in `jobs` processes."""
    from zero import gamerec as GR
    from mtgz.az import bo3_records as BR
    GDB = gamedb()
    log = log or (lambda m: None)
    mine = GDB.my_build()
    out, todo = {}, []
    for it in its:
        specs, recs, ex = BR.judge_iteration(run, it, mine)
        done = GR.read_done(run, it) or {}
        o = {'records': len(recs), 'missing': done.get('missing')}
        out[it] = o
        if ex is not None:
            o['excluded'] = ex
            continue
        key = _cache_key(run, it, mine.get('engine'))
        c = _read_cache(cache, it, key)
        if c is not None:
            o.update(lines=c['lines'], engine=c['engine'], cached=True)
            continue
        o.update(engine=mine.get('engine'), cached=False, _key=key)
        todo.append((it, [(r, specs[r['spec']]) for r in recs]))
    tasks = [(it, items[k:k + CHUNK]) for it, items in todo for k in range(0, len(items), CHUNK)]
    if tasks:
        t0 = time.time()
        n = sum(len(t[1]) for t in tasks)
        log(f'# replaying {n} games of {len(todo)} iterations ({jobs} process{"es" if jobs > 1 else ""})')
        if jobs > 1:
            from concurrent.futures import ProcessPoolExecutor
            with ProcessPoolExecutor(jobs, initializer=_worker_init, initargs=(run,)) as pool:
                res = list(pool.map(replay_lines, [t[1] for t in tasks]))
        else:
            _register(run)
            res = [replay_lines(t[1]) for t in tasks]
        by = {}
        for (it, _), lines in zip(tasks, res):
            by.setdefault(it, []).extend(ls for ls in lines if ls)
        for it, _ in todo:
            o = out[it]
            o['lines'] = by.get(it, [])
            if cache:
                _write_cache(cache, it, {'format': FORMAT, 'key': o['_key'], 'it': it, 'engine': o['engine'],
                                         'lines': o['lines'], 'time': time.time()})
        log(f'# replayed {n} games in {time.time() - t0:.1f} s')
    for o in out.values():
        o.pop('_key', None)
    return out


# ----------------------------------------------------------------------------- the source rule

def record_iterations(run, lo=None, hi=None):
    """The iterations lo..hi with complete game records (records/iter_NNNN/DONE.json)."""
    from zero import gamerec as GR
    if not os.path.isdir(os.path.join(run, GR.DIR)):
        return []
    return [it for it in GR.done_iterations(run) if (lo is None or it >= lo) and (hi is None or it <= hi)]


def data_source(run, lo=None, hi=None):
    """The source rule (docs/ENGINE.md 280, as 273's) -> ('log' | 'records', why). The game log when it covers the window
    - no iteration of it has game records, or every one that has them accepted local self-play only (DONE.json's
    sources: 'local') -; the game records otherwise (an iteration with a remote host's or the farm's games)."""
    from zero import gamerec as GR
    its = record_iterations(run, lo, hi)
    if not its:
        return 'log', 'no game records in the window'
    off = [it for it in its if set((GR.read_done(run, it) or {}).get('by_source') or {}) - {'local'}]
    if not off:
        return 'log', f'the game log covers the window: its {len(its)} iterations of records are local self-play only'
    return 'records', (f'{len(off)} of the window\'s {len(its)} iterations of records hold games played off this '
                       f'machine (remote or farm self-play: not in the game log)')


def ranges(its):
    out = []
    for i in sorted(its):
        if out and out[-1][1] == i - 1:
            out[-1][1] = i
        else:
            out.append([i, i])
    return ', '.join(f'{a}' if a == b else f'{a}-{b}' for a, b in out) or 'none'


def excluded_groups(got, its):
    """The left-out iterations of `games_of`'s result, grouped by engine -> ([groups], games left out)."""
    groups = {}
    for it in its:
        e = got[it].get('excluded')
        if e is None:
            continue
        k = (e['why'], e['engine'], e['commit'])
        g = groups.setdefault(k, {'why': e['why'], 'engine': e['engine'], 'commit': e['commit'], 'hint': e.get('hint'),
                                  'iterations': [], 'games': 0})
        g['iterations'].append(it)
        g['games'] += got[it]['records']
    out = [dict(g, iterations=ranges(g['iterations'])) for g in groups.values()]
    return out, sum(g['games'] for g in out)


def data_note(info):
    """The snapshot's info -> one line for the job's log, the version's status and the run log."""
    s = (f'{info.get("selfplay_games")} self-play games from the {info.get("source")} ({info.get("why")}), '
         f'{info.get("eval_games")} evaluation games from the game log')
    if info.get('source') == 'records':
        s += (f': {info["games_records"]} replayed from the records of iterations {info["records_iterations"]} '
              f'({info["records"]} records, {info["cached_iterations"]} iterations cached, {info["seconds"]} s)')
        if info.get('games_log'):
            s += f', {info["games_log"]} from the game log of iterations {info["log_iterations"]} (no records)'
        if info.get('log_dupes'):
            s += f', {info["log_dupes"]} logged games also in the records counted once'
    for e in info.get('excluded') or []:
        s += (f'; LEFT OUT {e["games"]} games of iterations {e["iterations"]}: their records were played by engine '
              f'{e["engine"]} (mtg-zero {(e["commit"] or "?")[:12]}; {e["why"]}), which this checkout cannot replay')
    if info.get('missing'):
        s += f'; accepted games without a record: {info["missing"]}'
    return s
