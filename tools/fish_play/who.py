"""Who's winning? The play page's third quiz: positions from finished network-vs-network games (the collector's), shown
with both hands and every library position either player knows. The person names the player they think is winning
and how sure; the network answers too, with its value head (a one-simulation search: the root's own estimate, from
the mover's view, which never sees the other hand) and a full-information search (both hands and the library as they
are: nothing dealt again), and the game's real end is shown. A score keeps the person against the network."""
import random

import core

FRACTIONS = (0.15, 0.35, 0.55, 0.75)   # where a game's positions lie: these shares of its moves
SEARCH_SIMS = 256                       # the full-information search's simulations


def position_moves(seed, spec, actions):
    """A game's positions, as move counts: at each of FRACTIONS of its moves, the first real choice from turn 2 on."""
    tr = core.Tracker(seed, spec)
    marks = sorted({max(1, int(len(actions) * f)) for f in FRACTIONS})
    out = []
    for i, a in enumerate(actions):
        if not marks:
            break
        st = tr.state
        if i >= marks[0] and (st.get('turn') or 0) >= 2 and core.is_real_choice(st.get('decision')):
            out.append(i)
            while marks and marks[0] <= i:
                marks.pop(0)
        tr.step(a)
    return out


def both_view(state):
    """Player 1's view (seat 0 at the bottom of the page) with player 2's hand too, and the library positions either
    player knows. No options and no log: the position is shown, not played."""
    v = core.seat_view(state, 0, decides=False)
    v1 = core.seat_view(state, 1, decides=False)
    v['players'][1]['hand'] = v1['players'][1]['hand']
    known = {k['pos']: k for k in v['library_known']}
    for k in v1['library_known']:
        known.setdefault(k['pos'], k)
    v['library_known'] = [known[p] for p in sorted(known)]
    v['both'] = True
    return v


def network_numbers(net, game, sims=SEARCH_SIMS):
    """Player 1's and player 2's win chances from the network: its value head (the root's own evaluation, a
    one-simulation search with no margin term, so its utility is the mover's win chance) and a full-information search
    of `sims` simulations (its root's mean win vector)."""
    jobs = [{'game': game, 'sims': 1, 'root_min': 0, 'margin_w': 0.0},
            {'game': game, 'sims': int(sims), 'root_min': 0, 'redet': False}]
    net.search(jobs)
    st = jobs[0]['stats']
    p = min(1.0, max(0.0, float(st['v0'])))
    value = [p, 1.0 - p] if st['player'] == 0 else [1.0 - p, p]
    return {'value': value, 'search': [float(x) for x in jobs[1]['stats']['win']], 'sims': int(sims),
            'mover': st['player']}


def person_p1(pick, certainty):
    """The person's answer as player 1's win chance: picking a player at c% sure gives them c%."""
    c = max(0.0, min(1.0, certainty / 100.0))
    return c if pick == 0 else 1.0 - c


def score(rows):
    """The person against the network over answered positions (rows: who_answers; `result` is player 1's: 1 or 0):
    how often each named the winner (a 50% answer counts half) and the Brier score of player 1's win chance (the mean
    squared miss, 0 is perfect, 0.25 is a coin's), the network's from its value head and from its search."""
    n = len(rows)
    if not n:
        return {'n': 0}

    def right(p, r):
        return 0.5 if p == 0.5 else float((p > 0.5) == (r > 0.5))

    def brier(k):
        return sum((r[k] - r['result']) ** 2 for r in rows) / n

    return {'n': n,
            'right': {k: sum(right(r[k], r['result']) for r in rows) for k in ('person', 'value', 'search')},
            'brier': {k: brier(k) for k in ('person', 'value', 'search')}}


class Positions:
    """The positions of the stored bot games of one engine, found once per game (a game replays to find them)."""

    def __init__(self, store, engine):
        self.store, self.engine = store, engine
        self.found = {}                 # game id -> [move counts]

    def _games(self):
        return [g for g in self.store.games('bot', 10 ** 6)
                if g['over'] and g['engine'] == self.engine and g.get('result') and winner(g) is not None]

    def of(self, g):
        if g['id'] not in self.found:
            self.found[g['id']] = position_moves(g['seed'], g['spec'], core.unpack_actions(g['actions']))
        return self.found[g['id']]

    def next_for(self, answered, rng=random):
        """A position the person has not answered: (game row, move count), or None."""
        games = self._games()
        rng.shuffle(games)
        for g in games:
            left = [n for n in self.of(g) if f'{g["id"]}:{n}' not in answered]
            if left:
                return g, rng.choice(left)
        return None

    def get(self, pos_id):
        """A position by its id ('<game id>:<move count>') -> (game row, move count); KeyError when it is none."""
        gid, _, n = pos_id.rpartition(':')
        g = self.store.game(gid)
        if not g or g['kind'] != 'bot' or g['engine'] != self.engine or not n.isdigit() or int(n) not in self.of(g):
            raise KeyError(pos_id)
        return g, int(n)


def winner(g):
    """A finished game's winner (0 or 1), None for a draw."""
    import json
    r = g['result'] if isinstance(g['result'], list) else json.loads(g['result'])
    return 0 if r[0] > r[1] else 1 if r[1] > r[0] else None


def replay_to(g, n):
    return core.Tracker(g['seed'], g['spec'], core.unpack_actions(g['actions'])[:n])
