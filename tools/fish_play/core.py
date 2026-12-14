"""The Fish play page's engine side: the engine and a network checkpoint, the network's search of one decision, the
position as one seat may see it (its log included), and what makes a decision an uncertain spot.

Everything here is plain Python over the engine's bindings (`mtgz._engine`) and zero-core's Python driver
(`zero.play.PyDriver` with the Rust tree), so the search is the run's evaluation seat's: the run's c_puct, chance_k,
margin_w, redet (every simulation deals the hidden cards again from the decider's information: the search never
reads the real hidden cards), the 'visits' move rule (argmax visits, then prior).
"""
import base64
import collections
import hashlib
import json
import math
import os
import random
import sys
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))

FISH_SPEC = '{"fish":true,"max_turns":60,"mulligans":true}'
# decision kinds that are a mana payment's details, never a quiz spot (heuristic_review's list)
MINOR_KINDS = frozenset({'PayMana', 'PayPool', 'ActivateMana', 'CastMana', 'CostPart', 'ChooseColorsSpent'})
HIDDEN_ZONES = ('Library', 'Hand')

_E = None


def load_engine(root=None):
    """Import the engine and zero-core of the checkout (or engine snapshot) at `root` (default: this checkout) ->
    the engine module. A snapshot is a folder with `mtgz/` (its `_engine` built) and `third_party/zero-core/`."""
    global _E
    if _E is not None:
        return _E
    root = os.path.abspath(root or REPO)
    if not os.path.isdir(os.path.join(root, 'mtgz')):
        raise SystemExit(f'no mtgz package at {root}')
    if root not in sys.path:
        sys.path.insert(0, root)
    import mtgz.az  # noqa: F401  (registers the game package, puts zero-core on sys.path)
    from zero import games as G
    _E = G.engine()
    return _E


ENGINE_PATHS = ('engine', 'card_ir', 'data', 'py', 'Cargo.toml', 'Cargo.lock')


def engine_id(root=None):
    """A short name of the engine in use: the commit in the snapshot's COMMIT.txt, else the checkout's last commit that
    changed the engine (its Rust, card data or bindings: what the built `_engine` is made from)."""
    root = os.path.abspath(root or REPO)
    p = os.path.join(root, 'COMMIT.txt')
    if os.path.isfile(p):
        with open(p) as f:
            return f.read().split()[0][:12]
    try:
        import subprocess
        out = subprocess.run(['git', '-C', root, 'log', '-1', '--format=%H', '--', *ENGINE_PATHS], capture_output=True,
                             text=True, check=True).stdout.strip()
        return out[:12] or 'unknown'
    except Exception:
        return 'unknown'


def new_game(seed, spec=FISH_SPEC, log=True):
    """A Fish game from its seed, with the engine's log on (what the play page and the views read)."""
    E = load_engine()
    return E.Game('mtg', spec_with_log(spec) if log else spec, 2, int(seed))


def spec_with_log(spec):
    s = json.loads(spec)
    s['log'] = True
    return json.dumps(s, separators=(',', ':'))


def replay(seed, actions, spec=FISH_SPEC):
    """The game from its seed and its moves (a game replays exactly: the engine is deterministic)."""
    g = new_game(seed, spec)
    for a in actions:
        g.step(int(a))
    return g


def pack_actions(actions):
    return base64.b64encode(b''.join(int(a).to_bytes(2, 'little') for a in actions)).decode('ascii')


def unpack_actions(s):
    b = base64.b64decode(s)
    return [int.from_bytes(b[i:i + 2], 'little') for i in range(0, len(b), 2)]


def state_of(g):
    return json.loads(g.export_state())


# ------------------------------------------------------------------------------------------------ the network

class Net:
    """A checkpoint and its evaluator, with the run's search settings (its config.json)."""

    def __init__(self, ckpt, config, device=None, name=None):
        load_engine()
        import torch
        from zero.infer import NetEvaluator
        from zero.net import load
        with open(config) as f:
            self.cfg = json.load(f)
        if device in (None, '', 'auto'):
            device = 'cuda' if torch.cuda.is_available() else 'cpu'
        self.device = device
        self.path = ckpt
        self.name = name or os.path.splitext(os.path.basename(ckpt))[0]
        if device == 'cpu':
            torch.set_num_threads(max(1, int(os.environ.get('FISH_PLAY_TORCH_THREADS', '2'))))
        m, extra = load(ckpt, device, game=self.cfg['game'])
        self.iter = extra.get('iter')
        self.ev = NetEvaluator(m, device, precision=self.cfg.get('infer_precision', 'fp32'))
        self.lock = threading.Lock()          # one search at a time on the evaluator

    @classmethod
    def from_evaluator(cls, ev, cfg, name='stand-in', device='cpu'):
        """A Net around any evaluator (zero.infer.UniformEvaluator in the tests) and a run config's search keys."""
        self = cls.__new__(cls)
        self.cfg, self.ev, self.name, self.device, self.path, self.iter = dict(cfg), ev, name, device, None, None
        self.lock = threading.Lock()
        return self

    def seat(self, sims, redet=None, margin_w=None):
        """The run's evaluation seat (zero.run's nn_seat, selfplay False) at `sims` simulations, on the Rust tree.
        `redet` False: a full-information search (the hidden cards as they are, never dealt again); `margin_w` 0: the
        utilities are the win chances alone (a root's `v0` is then its decider's win chance by the value head)."""
        from zero.play import NNSeat
        c = self.cfg
        return NNSeat(key='m', sims=int(sims), c_puct=c['c_puct'], selfplay=False, chance_k=c['chance_k'],
                      margin_w=c['margin_w'] if margin_w is None else margin_w,
                      redet=bool(c['redet'] if redet is None else redet), impl='rs',
                      leaf_value_view=c.get('eval_leaf_value_view', 'mover'))

    def search(self, jobs, concurrency=8, seed=None):
        """Search each job's decision -> the jobs, each with its `stats` (`tree_stats`). A job: {'game': an engine
        Game whose decision is searched (not changed: the search runs on a clone), 'sims': int, 'root_min': the
        root's floor of visits per option (0 = off; docs/search.md 3.5), 'redet' and 'margin_w': optional,
        the seat's own (Net.seat)}. `seed`: the searches' random streams (the
        worlds each simulation deals; None: fresh ones)."""
        from zero.infer import drive
        seed = random.getrandbits(32) if seed is None else int(seed)
        with self.lock:
            drv = search_driver(self, jobs, concurrency, seed)
            drive(drv, {'m': self.ev})
        return jobs


def floor_for(sims, n_options, k=8):
    """The root floor of visits a judged search takes: k per option, at most a quarter of the simulations."""
    if n_options < 2:
        return 0
    return max(1, min(k, sims // (4 * n_options)))


_DRIVER = None


def search_driver(net, jobs, concurrency, seed):
    """A driver that searches a list of decisions (one per job) with the network seat, side by side, one batch of
    leaves a round: zero-core's PyDriver protocol (`drive` answers the batches), as heuristic_review's judge."""
    global _DRIVER
    if _DRIVER is None:
        _DRIVER = _make_search_driver()
    return _DRIVER(net, jobs, concurrency, seed)


def _make_search_driver():
    load_engine()
    from zero.play import PyDriver, Slot

    class _SearchDriver(PyDriver):
        def __init__(self, net, jobs, concurrency, seed):
            self.net = net
            self.jobs = jobs
            self.seats = {}
            super().__init__(net.cfg['game'], len(jobs), lambda k: [self._seat(k)] * 2, spec=FISH_SPEC,
                             concurrency=concurrency, seed=seed, record=False, max_steps=10 ** 9)

        def _seat(self, k):
            key = (self.jobs[k]['sims'], self.jobs[k].get('redet'), self.jobs[k].get('margin_w'))
            if key not in self.seats:
                self.seats[key] = self.net.seat(*key)
            return self.seats[key]

        def _refill(self):
            while len(self.active) < self.concurrency and self.next_gid < self.n_games:
                k = self.next_gid
                seat = self._seat(k)
                slot = Slot(k, self.game, self.spec, [seat, seat], random.Random(self.rng.randrange(1 << 30)))
                slot.game = self.jobs[k]['game'].clone()
                self.active.append(slot)
                self.next_gid += 1

        def _round(self):
            need = {}
            finished = []
            for slot in self.active:
                job = self.jobs[slot.gid]
                g = slot.game
                p = g.to_move
                seat = self._seat(slot.gid)
                while True:
                    if slot.target is None:
                        self._start(slot, seat, p)
                        slot.target = int(job['sims'])
                        slot.trees[p].set_root_min(int(job.get('root_min') or 0))
                    tree = slot.trees[p]
                    if slot.sims >= slot.target:
                        job['stats'] = tree_stats(tree, p)
                        finished.append(slot)
                        break
                    if self._simulate(slot, seat, tree, p, g, need):
                        break
            for slot in finished:
                self.active.remove(slot)
            self._refill()
            self._leaf_batches(need)

    return _SearchDriver


def tree_stats(tree, p):
    """A searched root's numbers: per option its visits (all, and without the root floor's forced walks), Q (the
    mover's mean value = its win chance), prior; the root's value and the win chance per seat."""
    t = tree.t
    acts = [int(x) for x in t.root_acts]
    n_all = [int(x) for x in t.root_visits]
    n_pr = [int(x) for x in t.root_visits_pruned] if t.root_min else n_all
    w = [float(x) for x in t.root_values]
    p0 = [float(x) for x in t.root_priors0]
    q = [w[i] / n_all[i] if n_all[i] else None for i in range(len(acts))]
    wv = t.root_win_pruned() if t.root_min else t.root_win()
    win = [float(x) for x in wv] if wv is not None else None          # (None: no backup yet, a 1-simulation search)
    best = max(range(len(acts)), key=lambda k: (n_pr[k], p0[k]))      # the 'visits' move rule
    return {'player': p, 'acts': acts, 'n': n_all, 'n_puct': n_pr, 'q': q, 'p0': p0, 'v0': float(t.root_value0),
            'win': win, 'root_min': int(t.root_min), 'best': acts[best]}


# Floating mana with nothing to spend it on: the search values it as passing up to noise (a few hundredths), and the
# network's prior can lean hard towards it (0.94 in a lost position of iteration 343), so the visits rule floated mana
# for nothing. The bot plays a priority decision with nothing but passing or floating mana as a pass, unless floating
# searched better by FLOAT_EDGE (a float before an opponent's spell that changes the lands' mana is real but rare).
# Tools only: the run's own move rule is unchanged (docs/shortcuts.md, "The Fish play bot").
FLOAT_EDGE = 0.05


def bot_move(decision, st):
    """The bot's move from a searched decision: the visits rule's (`st['best']`), but a pass instead of floating mana
    when that is all there is to do and floating isn't FLOAT_EDGE better (or passing was never searched)."""
    best = st['best']
    d = decision or {}
    if d.get('kind') != 'Priority' or is_real_choice(d):
        return best
    text = {int(o['a']): o.get('t') or '' for o in d.get('options') or []}
    passes = [a for a, t in text.items() if t.startswith('Pass')]
    if not passes or text.get(best, '').startswith('Pass'):
        return best
    q = dict(zip(st['acts'], st['q']))
    qb, qp = q.get(best), q.get(passes[0])
    if qb is not None and qp is not None and qb - qp > FLOAT_EDGE:
        return best
    return passes[0]


# ------------------------------------------------------------------------------------------------ uncertainty

def trivial(t):
    """A Priority option that is no real choice: passing, or floating mana."""
    t = t or ''
    return t.startswith('Pass') or t.startswith('Activate mana abilities') or (t.startswith('Tap ') and 'for mana' in t)


def is_real_choice(decision):
    """Whether a decision is a real choice (a spot candidate): two choices or more (`choice_label`), not a mana
    payment's details, and for priority some option other than passing and floating mana."""
    if not decision:
        return False
    opts = decision.get('options') or []
    texts = {choice_label(decision.get('kind'), o.get('t')) for o in opts}
    if len(texts) < 2 or decision.get('kind') in MINOR_KINDS:
        return False
    if decision.get('kind') == 'Priority':
        return any(not trivial(o.get('t')) for o in opts)
    return True


PASS_LABEL = 'Pass priority'


def choice_label(kind, text):
    """The words a choice is known by: in a priority decision, passing and floating mana are one choice (floating
    mana does nothing a pass would not), labelled 'Pass priority'; every other option its own words."""
    if kind == 'Priority' and trivial(text):
        return PASS_LABEL
    return text


def option_groups(decision, stats):
    """The decision's options merged into choices (`choice_label`: two 'Tap Island for mana' are one choice, and so
    are passing and floating mana): [{t, acts, n, n_all, q, p0}], most visited first; n the visits without the
    root floor's forced walks, n_all with them, q the Q of the member with the most visits (all of them counted),
    acts[0] the member the search liked best (a pass first in the pass choice)."""
    kind = decision.get('kind')
    text = {int(o['a']): o.get('t') for o in decision.get('options') or []}
    groups = collections.OrderedDict()
    for i, a in enumerate(stats['acts']):
        t = text.get(a, str(a))
        label = choice_label(kind, t)
        g = groups.setdefault(label, {'t': label, 'acts': [], 'texts': [], 'n': 0, 'n_all': 0, 'q': None, 'p0': 0.0,
                                      '_key': None})
        g['acts'].append(a)
        g['texts'].append(t)
        g['n'] += stats['n_puct'][i]
        g['n_all'] += stats['n'][i]
        g['p0'] += stats['p0'][i]
        key = (t == label, stats['n'][i])
        if stats['q'][i] is not None and (g['_key'] is None or key > g['_key']):
            g['_key'] = key
            g['q'] = stats['q'][i]
    for g in groups.values():
        # the representative action: the option named as the choice (the pass), else the most visited member
        order = sorted(range(len(g['acts'])), key=lambda k: (g['texts'][k] != g['t'], -stats['n'][stats['acts'].index(g['acts'][k])]))
        g['acts'] = [g['acts'][k] for k in order]
        g['texts'] = [g['texts'][k] for k in order]
    out = sorted(groups.values(), key=lambda g: (-g['n'], -g['p0']))
    for g in out:
        del g['_key']
    return out


def uncertainty(decision, stats):
    """How sure the search was, over the choices (`option_groups`): top_share / second_share = the most visited
    choice's and the runner-up's shares of the visits; q12 = the favourite's Q minus the runner-up's (in win chance);
    q_gap = the favourite's Q minus the best Q among all the other choices (< 0: an alternative measured better, on
    fewer visits); entropy = the visit distribution's entropy / log(choices)."""
    gs = option_groups(decision, stats)
    tot = sum(g['n'] for g in gs) or 1
    shares = [g['n'] / tot for g in gs]
    ent = -sum(s * math.log(s) for s in shares if s > 0)
    ent = ent / math.log(len(gs)) if len(gs) > 1 else 0.0
    q_gap = q12 = None
    others = [g['q'] for g in gs[1:] if g['q'] is not None]
    if gs and gs[0]['q'] is not None and others:
        q_gap = gs[0]['q'] - max(others)
        if gs[1]['q'] is not None:
            q12 = gs[0]['q'] - gs[1]['q']
    return {'top_share': shares[0] if shares else 1.0, 'second_share': shares[1] if len(shares) > 1 else 0.0,
            'q12': q12, 'q_gap': q_gap, 'entropy': ent, 'choices': len(gs)}


# Calibrated on 4 network-vs-network games at 128 simulations (about 1,460 real choices): keeps about 9% of them
SPOT_RULE = {'top_share': 0.5, 'second_share': 0.3, 'q12': 0.02}


def is_uncertain(u, top_share=SPOT_RULE['top_share'], second_share=SPOT_RULE['second_share'], q12=SPOT_RULE['q12']):
    """An uncertain spot (no clear favourite): no choice holds `top_share` of the visits, or the top two choices
    both hold `second_share` or more of them with win chances within `q12` of each other."""
    if u['choices'] < 2:
        return False
    if u['top_share'] < top_share:
        return True
    return u['second_share'] >= second_share and u['q12'] is not None and abs(u['q12']) <= q12


def spot_id(seed, spec, actions):
    h = hashlib.sha1(f'{seed}|{spec}|{pack_actions(actions)}'.encode()).hexdigest()
    return h[:16]


# ------------------------------------------------------------------------------------------------ what a seat sees

ZONES = ('Library', 'Hand', 'Graveyard', 'Battlefield', 'Stack', 'Exile', 'Command', 'Nowhere')


def _move(body):
    """'NAME From -> To' -> (name, from, to), else None."""
    for src in ZONES:
        for dst in ZONES:
            tag = f' {src} -> {dst}'
            if body.endswith(tag):
                return body[:-len(tag)], src, dst
    return None


class SeatLogs:
    """The game log as each seat may read it, built step by step: a card moved between hidden zones (the library and
    the hands) is named only to the seat that knows it (it drew it, it put it back, it looked at it); the other seat
    reads 'P1 draws a card'. The log names no player on a zone move, so each step's moves are replayed in order
    against both players' real hands (before and after the step, `add`) to tell whose card each one is."""

    def __init__(self):
        self.lines = [[], []]
        self.looker = None             # the player whose 'looks at' the next library moves follow
        self.mismatches = 0            # steps whose replayed hands did not end as the real ones (a test's check)

    def add(self, lines, before, after):
        run = [collections.Counter(h) for h in before]
        goal = [collections.Counter(h) for h in after]

        def owner(name, losing):
            # whose hand a card leaves (losing) or enters: one holding it / one still short of it, the one that ends
            # with fewer (more) of it than it has now first
            cand = [p for p in (0, 1) if (run[p][name] > 0 if losing else True)]
            if not cand:
                return None
            if losing:
                return max(cand, key=lambda p: (run[p][name] - goal[p][name], p == 0))
            return max(cand, key=lambda p: (goal[p][name] - run[p][name], sum(goal[p].values()) - sum(run[p].values())))

        for line in lines:
            parts = line.split(' ', 2)
            body = parts[2] if len(parts) == 3 else line
            head = line[:len(line) - len(body)]
            if ' looks at ' in body:
                w = body.split(' ', 1)[0]
                self.looker = int(w[1:]) if w.startswith('P') and w[1:].isdigit() else None
            mv = _move(body)
            if mv is None:
                for v in (0, 1):
                    self.lines[v].append(line)
                continue
            name, src, dst = mv
            who = None
            if src == 'Hand':
                who = owner(name, True)
                if who is not None:
                    run[who][name] -= 1
            if dst == 'Hand':
                who = owner(name, False)
                if who is not None:
                    run[who][name] += 1
            hidden = src in ('Library', 'Hand') and dst in ('Library', 'Hand')
            for v in (0, 1):
                if not hidden:
                    self.lines[v].append(line)
                elif src == 'Library' and dst == 'Hand':
                    self.lines[v].append(f'{head}P{who} draws {name}' if who == v else f'{head}P{who} draws a card')
                elif src == 'Hand' and dst == 'Library':
                    self.lines[v].append(f'{head}P{who} puts {name} from their hand into the library' if who == v
                                         else f'{head}P{who} puts a card from their hand into the library')
                else:
                    self.lines[v].append(f'{head}{name} moves in the library' if self.looker == v
                                         else f'{head}a card moves in the library')
        if run != goal:
            self.mismatches += 1


def hands_of(state):
    return [[c['name'] for c in p.get('hand') or []] for p in state['players']]


def _shared(state, zone):
    """A zone the Fish players share (graveyard, exile), once: both players' lists, merged by card id in order."""
    seen, out = set(), []
    for p in state['players']:
        for c in p.get(zone) or []:
            if c.get('id') in seen:
                continue
            seen.add(c.get('id'))
            out.append({'name': c['name'], 'owner': c.get('owner'), 'id': c.get('id')})
    return out


def _perm(c):
    keep = ('name', 'owner', 'controller', 'tapped', 'types', 'pt', 'sick', 'attacking', 'blocking', 'damage', 'kw',
            'counters', 'token')
    d = {k: c[k] for k in keep if k in c}
    d['id'] = c.get('id')
    return d


def seat_view(state, viewer, log=None, decides=None):
    """The position as `viewer` may see it: its hand, the opponent's hand size (and the cards of it the viewer knows),
    both battlefields, the shared library's size and the positions the viewer knows, the shared graveyard and exile,
    the stack, life, turn, step, the decision (its options only when the viewer decides) and the viewer's log."""
    s = state
    pl = s['players']
    you = 1 - viewer
    d = s.get('decision') or {}
    if decides is None:
        decides = d.get('player') == viewer
    known = s.get('known') or [{}, {}]
    lib_known = []
    for k in known:
        for e in k.get('library') or []:
            pos, mask, name = e[0], e[1], e[2]
            if mask & (1 << viewer):
                lib_known.append({'pos': pos, 'name': name})
    opp_known = [x[1] for x in (known[you].get('hand') or [])] if you < len(known) else []
    mine_known = [x[1] for x in (known[viewer].get('hand') or [])] if viewer < len(known) else []
    mine_known_ids = {x[0] for x in (known[viewer].get('hand') or [])} if viewer < len(known) else set()
    stack = []
    for x in s.get('stack') or []:
        tg = []
        for y in x.get('targets') or []:
            tg.append(y.get('name') or (f'P{y["player"]}' if 'player' in y else '?'))
        stack.append({'name': x.get('name'), 'controller': x.get('controller'), 'spell': not x.get('ability'),
                      'ability': x.get('ability'), 'targets': tg, 'id': x.get('id')})
    players = []
    for p in (0, 1):
        q = pl[p]
        m = {'life': q.get('life'), 'hand_size': len(q.get('hand') or []), 'lands_played': q.get('lands_played'),
             'mulligans': q.get('mulligans'), 'pool': q.get('pool', ''),
             'battlefield': [_perm(c) for c in q.get('battlefield') or []]}
        if p == viewer:
            m['hand'] = [{'name': c['name'], 'id': c.get('id'), 'known': c.get('id') in mine_known_ids}
                         for c in q.get('hand') or []]
            m['known_to_opponent'] = mine_known
        else:
            m['hand_known'] = opp_known
        players.append(m)
    dec = None
    if d:
        dec = {'player': d.get('player'), 'kind': d.get('kind'), 'task': d.get('task'),
               # the spell a mode or land type question is about (both public: on the stack; app.js nameOption)
               'source': d.get('source'), 'for': d.get('for')}
        if decides:
            dec['options'] = [{'a': int(o['a']), 't': o.get('t'), **({'c': o['c']} if 'c' in o else {})}
                              for o in d.get('options') or []]
    return {
        'me': viewer, 'turn': s.get('turn'), 'step': s.get('step'), 'active': s.get('active'),
        'priority': s.get('priority'), 'starting': s.get('starting'),
        'players': players, 'library': pl[0].get('library'), 'library_known': lib_known,
        'graveyard': _shared(s, 'graveyard'), 'exile': _shared(s, 'exile'), 'stack': stack,
        'decision': dec, 'log': list(log or []),
    }


class Tracker:
    """A live game and both seats' logs: step it with `step(a)` (never `game.step` directly)."""

    def __init__(self, seed, spec=FISH_SPEC, actions=()):
        self.seed = int(seed)
        self.spec = spec
        self.game = new_game(self.seed, spec)
        self.actions = []
        self.logs = SeatLogs()
        st = state_of(self.game)
        self.log_n = st.get('log_n', 0)
        self.logs.add(st.get('log') or [], [[], []], hands_of(st))
        self.state = st
        for a in actions:
            self.step(a)

    def step(self, a):
        a = int(a)
        before = self.state
        self.game.step(a)
        self.actions.append(a)
        st = state_of(self.game)
        n = st.get('log_n', 0)
        new = n - self.log_n
        tail = st.get('log') or []
        lines = tail[-new:] if 0 < new <= len(tail) else (tail if new > len(tail) else [])
        self.log_n = n
        self.logs.add(lines, hands_of(before), hands_of(st))
        self.state = st
        return st

    def view(self, viewer, last=60):
        return seat_view(self.state, viewer, self.logs.lines[viewer][-last:])
