"""The Fish play page's data: one SQLite file (default runs/fish-play/fishplay.db; runs/ is gitignored).

* `games`: every game the page or the collector played - seed, spec, moves (so it replays exactly), the seats, the
  checkpoint and engine, the result.
* `spots`: uncertain decisions (core.is_uncertain) - each replayable (game seed, spec, the moves before it), the
  deciding seat, the position as that seat saw it, its options, the search's numbers per option, the checkpoint.
* `answers`: a person's answer to a spot - who, the option picked (its words and action ids), how sure (50-100%),
  the network's move and checkpoint, when.
* `who_answers`: a person's answer to a "Who's winning?" position (who.py) - the position (a bot game and a move
  count), the player picked and how sure, player 1's win chance by the person, the network's value head and its
  full-information search, and player 1's real result; `who_net`: the network's numbers per position and checkpoint.

  python tools/fish_play/store.py export --db runs/fish-play/fishplay.db --what answers --out answers.jsonl
"""
import argparse
import json
import os
import sqlite3
import threading
import time

SCHEMA = """
CREATE TABLE IF NOT EXISTS games (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, created REAL NOT NULL, updated REAL NOT NULL,
  seed INTEGER NOT NULL, spec TEXT NOT NULL, engine TEXT, ckpt TEXT, sims INTEGER,
  human_seat INTEGER, user TEXT, actions TEXT NOT NULL DEFAULT '', n_actions INTEGER NOT NULL DEFAULT 0,
  over INTEGER NOT NULL DEFAULT 0, result TEXT, settings TEXT
);
CREATE TABLE IF NOT EXISTS spots (
  id TEXT PRIMARY KEY, game_id TEXT, source TEXT NOT NULL, created REAL NOT NULL,
  seed INTEGER NOT NULL, spec TEXT NOT NULL, actions TEXT NOT NULL, n_actions INTEGER NOT NULL,
  seat INTEGER NOT NULL, engine TEXT, ckpt TEXT NOT NULL, sims INTEGER, kind TEXT, task TEXT,
  view TEXT NOT NULL, options TEXT NOT NULL, stats TEXT NOT NULL, groups TEXT NOT NULL,
  top_share REAL, q_gap REAL, entropy REAL, choices INTEGER,
  net_action INTEGER, net_text TEXT, played_action INTEGER, retired INTEGER NOT NULL DEFAULT 0,
  q_range REAL
);
CREATE TABLE IF NOT EXISTS answers (
  id INTEGER PRIMARY KEY AUTOINCREMENT, spot_id TEXT NOT NULL, user TEXT NOT NULL, created REAL NOT NULL,
  action INTEGER NOT NULL, action_text TEXT NOT NULL, action_group TEXT NOT NULL, certainty INTEGER NOT NULL,
  net_action INTEGER, net_text TEXT, ckpt TEXT, engine TEXT, agrees INTEGER, comment TEXT
);
CREATE INDEX IF NOT EXISTS answers_spot ON answers(spot_id);
CREATE TABLE IF NOT EXISTS who_answers (
  id INTEGER PRIMARY KEY AUTOINCREMENT, pos_id TEXT NOT NULL, game_id TEXT NOT NULL, n_actions INTEGER NOT NULL,
  user TEXT NOT NULL, created REAL NOT NULL, pick INTEGER NOT NULL, certainty INTEGER NOT NULL,
  person REAL NOT NULL, value REAL NOT NULL, search REAL NOT NULL, result REAL NOT NULL, ckpt TEXT, sims INTEGER
);
CREATE INDEX IF NOT EXISTS who_answers_user ON who_answers(user);
CREATE TABLE IF NOT EXISTS who_net (
  pos_id TEXT NOT NULL, ckpt TEXT NOT NULL, numbers TEXT NOT NULL, PRIMARY KEY (pos_id, ckpt)
);
CREATE INDEX IF NOT EXISTS answers_user ON answers(user);
CREATE INDEX IF NOT EXISTS spots_game ON spots(game_id);
"""

CERTAINTIES = (50, 70, 90, 100)
MATTERS = 0.03          # a spot whose choices' win chances lie this far apart or more: the choice matters


def q_range(groups):
    """The spread of a spot's choices' measured win chances (best - worst; 0 with fewer than two)."""
    qs = [g['q'] for g in groups if g.get('q') is not None]
    return max(qs) - min(qs) if len(qs) > 1 else 0.0


class Store:
    def __init__(self, path):
        self.path = path
        d = os.path.dirname(os.path.abspath(path))
        os.makedirs(d, exist_ok=True)
        self.db = sqlite3.connect(path, check_same_thread=False, timeout=30)
        self.db.row_factory = sqlite3.Row
        self.lock = threading.Lock()
        with self.lock:
            self.db.execute('PRAGMA journal_mode=WAL')
            self.db.executescript(SCHEMA)
            cols = {r[1] for r in self.db.execute('PRAGMA table_info(spots)')}
            if 'q_range' not in cols:                    # (a database from before the column)
                self.db.execute('ALTER TABLE spots ADD COLUMN q_range REAL')
            for sid, groups in self.db.execute('SELECT id, groups FROM spots WHERE q_range IS NULL').fetchall():
                self.db.execute('UPDATE spots SET q_range=? WHERE id=?', (q_range(json.loads(groups)), sid))
            self.db.commit()

    def close(self):
        self.db.close()

    def _x(self, sql, args=()):
        with self.lock:
            cur = self.db.execute(sql, args)
            self.db.commit()
            return cur

    def _q(self, sql, args=()):
        with self.lock:
            return [dict(r) for r in self.db.execute(sql, args).fetchall()]

    # ---- games
    def save_game(self, g):
        """Insert or update a game row: {id, kind, seed, spec, engine, ckpt, sims, human_seat, user, actions (packed),
        n_actions, over, result (list), settings (dict)}."""
        now = time.time()
        self._x("""INSERT INTO games (id, kind, created, updated, seed, spec, engine, ckpt, sims, human_seat, user,
                   actions, n_actions, over, result, settings) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
                   ON CONFLICT(id) DO UPDATE SET updated=excluded.updated, actions=excluded.actions,
                   n_actions=excluded.n_actions, over=excluded.over, result=excluded.result, sims=excluded.sims,
                   ckpt=excluded.ckpt, settings=excluded.settings""",
                (g['id'], g['kind'], g.get('created', now), now, int(g['seed']), g['spec'], g.get('engine'),
                 g.get('ckpt'), g.get('sims'), g.get('human_seat'), g.get('user'), g.get('actions', ''),
                 int(g.get('n_actions', 0)), int(bool(g.get('over'))),
                 json.dumps(g.get('result')) if g.get('result') is not None else None,
                 json.dumps(g.get('settings') or {})))

    def game(self, gid):
        r = self._q('SELECT * FROM games WHERE id=?', (gid,))
        return r[0] if r else None

    def games(self, kind=None, limit=50):
        if kind:
            return self._q('SELECT * FROM games WHERE kind=? ORDER BY updated DESC LIMIT ?', (kind, limit))
        return self._q('SELECT * FROM games ORDER BY updated DESC LIMIT ?', (limit,))

    # ---- spots
    def add_spot(self, s):
        """Insert a spot (a dict of the spots columns; view / options / stats / groups as Python objects); an
        identical position (same id) already stored is kept as it was -> whether it was new."""
        cur = self._x("""INSERT OR IGNORE INTO spots (id, game_id, source, created, seed, spec, actions, n_actions,
                         seat, engine, ckpt, sims, kind, task, view, options, stats, groups, top_share, q_gap, entropy,
                         choices, net_action, net_text, played_action, q_range)
                         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                      (s['id'], s.get('game_id'), s['source'], s.get('created', time.time()), int(s['seed']),
                       s['spec'], s['actions'], int(s['n_actions']), int(s['seat']), s.get('engine'), s['ckpt'],
                       s.get('sims'), s.get('kind'), s.get('task'), json.dumps(s['view']), json.dumps(s['options']),
                       json.dumps(s['stats']), json.dumps(s['groups']), s.get('top_share'), s.get('q_gap'),
                       s.get('entropy'), s.get('choices'), s.get('net_action'), s.get('net_text'),
                       s.get('played_action'), q_range(s['groups'])))
        return cur.rowcount > 0

    def spot(self, sid):
        r = self._q('SELECT * FROM spots WHERE id=?', (sid,))
        return _decode_spot(r[0]) if r else None

    def next_spot(self, user, exclude=(), stale_after=3600.0, rng=None, prefer_ckpt=None, game=None):
        """A spot `user` has not answered: from a bot game or a finished (or long-idle) game of the page - never
        from a game still being played, whose bot hand it would show. The spots of checkpoint `prefer_ckpt` (the one
        being served) come first; then spots where the choice matters (the choices' win chances `MATTERS` apart or
        more), then the least sure (lowest top share), with a little shuffle among the first few. With `game`: that
        game's spots only, in the order they came up (move number), no shuffle."""
        now = time.time()
        order = ('s.n_actions ASC' if game else
                 '(s.ckpt IS ?) DESC, (COALESCE(s.q_range, 0) >= ?) DESC, s.top_share ASC, s.created ASC')
        rows = self._q(f"""SELECT s.id, s.top_share FROM spots s LEFT JOIN games g ON g.id = s.game_id
                          WHERE s.retired = 0
                            AND (g.id IS NULL OR g.kind != 'human' OR g.over = 1 OR g.updated < ?)
                            AND s.id NOT IN (SELECT spot_id FROM answers WHERE user = ?)
                            {'AND s.game_id = ?' if game else ''}
                          ORDER BY {order} LIMIT 200""",
                       (now - stale_after, user, game) if game else (now - stale_after, user, prefer_ckpt, MATTERS))
        rows = [r for r in rows if r['id'] not in set(exclude)]
        if not rows:
            return None
        if game:
            return self.spot(rows[0]['id'])
        k = min(len(rows), 5)
        pick = rows[(rng.randrange(k) if rng else 0)]
        return self.spot(pick['id'])

    def spot_games(self, user, stale_after=3600.0):
        """The games with quiz spots (those next_spot may give), `user`'s own games first, then the newest: per game
        its id, kind, player, checkpoint, when, its spots and how many of them `user` answered."""
        rows = self._q("""SELECT s.game_id id, g.kind kind, g.user player, g.ckpt ckpt, MIN(s.created) created,
                                 COUNT(*) spots,
                                 SUM(s.id IN (SELECT spot_id FROM answers WHERE user = ?)) answered
                          FROM spots s LEFT JOIN games g ON g.id = s.game_id
                          WHERE s.retired = 0 AND s.game_id IS NOT NULL
                            AND (g.id IS NULL OR g.kind != 'human' OR g.over = 1 OR g.updated < ?)
                          GROUP BY s.game_id
                          ORDER BY (g.kind = 'human' AND g.user = ?) DESC, created DESC LIMIT 100""",
                       (user, time.time() - stale_after, user))
        return rows

    def spot_place(self, s):
        """Where spot `s` lies in its game: (its number in move order from 1, the game's spots)."""
        r = self._q("""SELECT SUM(n_actions < ?) before, COUNT(*) n FROM spots WHERE game_id = ? AND retired = 0""",
                    (s['n_actions'], s['game_id']))[0]
        return (r['before'] or 0) + 1, r['n']

    def counts(self, user=None):
        out = {'spots': self._q('SELECT COUNT(*) n FROM spots WHERE retired=0')[0]['n'],
               'answers': self._q('SELECT COUNT(*) n FROM answers')[0]['n'],
               'games': self._q('SELECT kind, COUNT(*) n FROM games GROUP BY kind')}
        if user is not None:
            r = self._q('SELECT COUNT(*) n, SUM(agrees) a FROM answers WHERE user=?', (user,))[0]
            out['mine'] = {'answers': r['n'], 'agree': r['a'] or 0}
        return out

    # ---- answers
    def add_answer(self, a):
        cur = self._x("""INSERT INTO answers (spot_id, user, created, action, action_text, action_group, certainty,
                         net_action, net_text, ckpt, engine, agrees, comment) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                      (a['spot_id'], a['user'], a.get('created', time.time()), int(a['action']), a['action_text'],
                       json.dumps(a['action_group']), int(a['certainty']), a.get('net_action'), a.get('net_text'),
                       a.get('ckpt'), a.get('engine'), int(bool(a.get('agrees'))), a.get('comment')))
        return cur.lastrowid

    def tally(self, spot_id):
        """Everyone's answers to a spot: {choice words: {n, certainty (the mean)}}."""
        out = {}
        for r in self._q('SELECT action_text, certainty FROM answers WHERE spot_id=?', (spot_id,)):
            o = out.setdefault(r['action_text'], {'n': 0, 'certainty': 0})
            o['n'] += 1
            o['certainty'] += r['certainty']
        for o in out.values():
            o['certainty'] = round(o['certainty'] / o['n'])
        return out

    def answers(self, user=None):
        if user:
            return self._q('SELECT * FROM answers WHERE user=? ORDER BY id', (user,))
        return self._q('SELECT * FROM answers ORDER BY id')

    # ---- who's winning
    def who_net(self, pos_id, ckpt):
        r = self._q('SELECT numbers FROM who_net WHERE pos_id=? AND ckpt=?', (pos_id, ckpt))
        return json.loads(r[0]['numbers']) if r else None

    def set_who_net(self, pos_id, ckpt, numbers):
        self._x('INSERT OR REPLACE INTO who_net (pos_id, ckpt, numbers) VALUES (?,?,?)', (pos_id, ckpt, json.dumps(numbers)))

    def add_who_answer(self, a):
        """Store an answer (a dict of the who_answers columns) -> its id."""
        cur = self._x("""INSERT INTO who_answers (pos_id, game_id, n_actions, user, created, pick, certainty, person,
                         value, search, result, ckpt, sims) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                      (a['pos_id'], a['game_id'], int(a['n_actions']), a['user'], a.get('created', time.time()),
                       int(a['pick']), int(a['certainty']), float(a['person']), float(a['value']), float(a['search']),
                       float(a['result']), a.get('ckpt'), a.get('sims')))
        return cur.lastrowid

    def who_answers(self, user=None):
        if user:
            return self._q('SELECT * FROM who_answers WHERE user=? ORDER BY id', (user,))
        return self._q('SELECT * FROM who_answers ORDER BY id')

    # ---- export
    def export(self, what='answers'):
        """-> rows to write as JSON lines. 'answers': each answer with its spot's replay data (seed, spec, moves,
        seat, engine) and the network's numbers - everything a training step would need to rebuild the position;
        'spots': every spot; 'games': every game."""
        if what == 'games':
            return self._q('SELECT * FROM games ORDER BY created')
        if what == 'who':
            return self.who_answers()
        if what == 'spots':
            return [_decode_spot(r) for r in self._q('SELECT * FROM spots ORDER BY created')]
        if what != 'answers':
            raise ValueError(f'export {what!r}: answers, spots, games or who')
        out = []
        spots = {}
        for a in self.answers():
            s = spots.get(a['spot_id'])
            if s is None:
                s = spots[a['spot_id']] = self.spot(a['spot_id'])
            a = dict(a)
            a['action_group'] = json.loads(a['action_group'])
            a['agrees'] = bool(a['agrees'])
            if s is not None:
                a['spot'] = {k: s[k] for k in ('id', 'source', 'game_id', 'seed', 'spec', 'actions', 'n_actions', 'seat',
                                               'engine', 'ckpt', 'sims', 'kind', 'task', 'options', 'stats', 'groups',
                                               'top_share', 'q_gap', 'entropy')}
            out.append(a)
        return out


def _decode_spot(r):
    r = dict(r)
    for k in ('view', 'options', 'stats', 'groups'):
        r[k] = json.loads(r[k])
    return r


def main(argv=None):
    ap = argparse.ArgumentParser(description='Export the Fish play page data as JSON lines.')
    sub = ap.add_subparsers(dest='cmd', required=True)
    p = sub.add_parser('export')
    p.add_argument('--db', default=os.path.join('runs', 'fish-play', 'fishplay.db'))
    p.add_argument('--what', default='answers', choices=('answers', 'spots', 'games', 'who'))
    p.add_argument('--out', default='-')
    p = sub.add_parser('counts')
    p.add_argument('--db', default=os.path.join('runs', 'fish-play', 'fishplay.db'))
    a = ap.parse_args(argv)
    st = Store(a.db)
    if a.cmd == 'counts':
        print(json.dumps(st.counts(), indent=1))
        return
    rows = st.export(a.what)
    f = open(a.out, 'w', encoding='utf-8') if a.out != '-' else None
    try:
        for r in rows:
            line = json.dumps(r, ensure_ascii=False)
            if f:
                f.write(line + '\n')
            else:
                print(line)
    finally:
        if f:
            f.close()
    if f:
        print(f'{len(rows)} {a.what} -> {a.out}')


if __name__ == '__main__':
    main()
