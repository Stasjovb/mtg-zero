"""A game of the play page: a person in one seat, the network's search in the other; or two people, one per seat.

A game of two people (`people`, saved as kind 'pvp') gives each seat a secret key: its seat link. A request names its
seat by that key (server.py), sees that seat's view only (its own hand, never the other's) and moves for it; each seat
has its own settings (automatic passes, yields, stops). Nothing is searched for a person but their automatic mana, so
such a game adds no quiz spots.

The bot's decisions are searched on a background thread (one search at a time on the evaluator, `core.Net.lock`);
the page polls the game's view. A decision of the bot that is a real choice and on which the search had no clear
favourite is stored as a quiz spot (from the bot's view, shown in the quiz only once the game is over).
"""
import json
import secrets
import threading
import time
import traceback

import core

DEFAULT_SETTINGS = {'auto_pass': True, 'auto_mana': True}


def _spells(state):
    """The ids of the spells (not abilities) on the stack."""
    return [x.get('id') for x in state.get('stack') or [] if not x.get('ability')]
AUTO_MANA_SIMS = 16


def make_spot(tr, p, stats, source, game_id, ckpt, engine, sims, played=None):
    """A spot record (store.Store.add_spot) of tracker `tr`'s current decision, decided by seat `p`, searched to
    `stats` (core.tree_stats)."""
    d = tr.state['decision']
    u = core.uncertainty(d, stats)
    groups = core.option_groups(d, stats)
    text = {int(o['a']): o.get('t') for o in d.get('options') or []}
    return {
        'id': core.spot_id(tr.seed, tr.spec, tr.actions), 'game_id': game_id, 'source': source, 'created': time.time(),
        'seed': tr.seed, 'spec': tr.spec, 'actions': core.pack_actions(tr.actions), 'n_actions': len(tr.actions),
        'seat': p, 'engine': engine, 'ckpt': ckpt, 'sims': sims, 'kind': d.get('kind'), 'task': d.get('task'),
        'view': tr.view(p, last=40), 'options': [{'a': int(o['a']), 't': o.get('t')} for o in d.get('options') or []],
        'stats': stats, 'groups': groups, 'top_share': u['top_share'], 'q_gap': u['q_gap'], 'entropy': u['entropy'],
        'choices': u['choices'], 'net_action': stats['best'], 'net_text': text.get(stats['best']),
        'played_action': played,
    }


def _person(user, key=None, settings=None, joined=True):
    return {'user': user, 'key': key, 'joined': bool(joined), 'settings': dict(DEFAULT_SETTINGS, **(settings or {}))}


class PlayGame:
    def __init__(self, ctx, gid, seed, human_seat, sims, user='me', settings=None, actions=(), created=None,
                 people=None):
        self.ctx = ctx                       # the server's context: net, store, engine id, spot thresholds
        self.id = gid
        self.human = int(human_seat)         # the seat of the person who started the game
        # the people at the table, by seat: {user, key, joined, settings}; a bot game has one, with no key
        if people:
            self.people = {int(s): _person(p.get('user'), p.get('key'), p.get('settings'), p.get('joined'))
                           for s, p in people.items()}
        else:
            self.people = {self.human: _person(user, settings=settings)}
        self.bot = None if len(self.people) == 2 else 1 - self.human
        self.sims = int(sims)
        self.created = created or time.time()
        self.tr = core.Tracker(seed, core.FISH_SPEC, actions)
        self.lock = threading.RLock()
        self.thinking = False
        self.thread = None
        self.error = None
        self.spots = 0
        self.bot_decisions = 0
        self.touched = time.time()

    @classmethod
    def new(cls, ctx, human_seat, sims, user, settings=None, seed=None, friend=False):
        """A new game: against the bot, or (`friend`) against a person who joins by the other seat's link."""
        gid = secrets.token_hex(6)
        seed = int(seed if seed is not None else secrets.randbits(48))
        people = None
        if friend:
            people = {int(human_seat): _person(user, secrets.token_urlsafe(12), settings),
                      1 - int(human_seat): _person(None, secrets.token_urlsafe(12), joined=False)}
        g = cls(ctx, gid, seed, human_seat, sims, user, settings, people=people)
        g.save()
        g.kick()
        return g

    @classmethod
    def load(cls, ctx, row):
        settings = json.loads(row['settings'] or '{}')
        people = settings.get('people') if row['kind'] == 'pvp' else None
        g = cls(ctx, row['id'], row['seed'], row['human_seat'], row['sims'] or 256, row['user'],
                None if people else settings, core.unpack_actions(row['actions']), row['created'], people)
        g.kick()
        return g

    # ---- state
    @property
    def user(self):
        return self.people[self.human]['user']

    @property
    def settings(self):
        """The settings of the person who started the game (each seat's own: people[seat]['settings'])."""
        return self.people[self.human]['settings']

    def seat_of_key(self, key):
        """The seat whose link has `key` (a game of two people), else None."""
        for s, p in self.people.items():
            if key and p['key'] and secrets.compare_digest(str(key), p['key']):
                return s
        return None

    def join(self, seat, user=None):
        """The person at `seat` opened the game by its link (and gave their name)."""
        with self.lock:
            p = self.people[seat]
            changed = not p['joined'] or (user and user != p['user'])
            p['joined'] = True
            p['user'] = user or p['user'] or 'anonymous'
            if changed:
                self.save()

    @property
    def over(self):
        return bool(self.tr.game.over)

    def result(self):
        if not self.over:
            return None
        return [float(x) for x in self.tr.game.result()]

    def save(self):
        self.ctx.store.save_game({
            'id': self.id, 'kind': 'human' if self.bot is not None else 'pvp', 'created': self.created,
            'seed': self.tr.seed, 'spec': self.tr.spec, 'engine': self.ctx.engine, 'ckpt': self.ctx.net.name,
            'sims': self.sims, 'human_seat': self.human, 'user': self.user,
            'actions': core.pack_actions(self.tr.actions), 'n_actions': len(self.tr.actions),
            'over': self.over, 'result': self.result(),
            'settings': self.settings if self.bot is not None else
            {'people': {str(s): p for s, p in self.people.items()}}})

    def view(self, seat=None):
        """What `seat` (default: the person who started the game) sees: its own hand, never the other's."""
        seat = self.human if seat is None else int(seat)
        with self.lock:
            self.touched = time.time()
            v = self.tr.view(seat, last=200)
            d = v.get('decision') or {}
            waiting = (not self.over and not self.thinking and d.get('player') == seat)
            if not waiting and d:
                d.pop('options', None)
            me = self.people[seat]
            v.update({'id': self.id, 'over': self.over, 'result': self.result(), 'thinking': self.thinking,
                      'your_turn': waiting, 'sims': self.sims, 'settings': me['settings'], 'error': self.error,
                      'n_actions': len(self.tr.actions), 'ckpt': self.ctx.net.name, 'seed': self.tr.seed,
                      'bot_decisions': self.bot_decisions, 'spots': self.spots, 'user': me['user'],
                      'vs': 'bot' if self.bot is not None else 'person'})
            if self.bot is None:
                other = self.people[1 - seat]
                v['opponent'] = {'user': other['user'], 'joined': other['joined']}
                if seat == self.human and not other['joined']:
                    v['invite'] = other['key']      # the other seat's link, for whoever started it to send
            return v

    # ---- moves
    def move(self, a, seat=None):
        """The move of the person at `seat` (default: who started the game) -> None, else the reason it was refused."""
        seat = self.human if seat is None else int(seat)
        with self.lock:
            if self.over:
                return 'the game is over'
            if self.thinking:
                return 'the bot is still playing' if self.bot is not None else 'the game is still playing on'
            d = self.tr.state.get('decision') or {}
            if d.get('player') != seat:
                return 'not your decision'
            if int(a) not in [int(x) for x in self.tr.game.legal()]:
                return f'action {a} is not one of your options'
            self.tr.step(int(a))
            self.save()
        self.kick()
        return None

    def set(self, sims=None, settings=None, seat=None):
        """Change the bot's simulations, or the settings of the person at `seat` (default: who started the game)."""
        mine = self.people[self.human if seat is None else int(seat)]['settings']
        with self.lock:
            if sims is not None:
                self.sims = max(1, min(int(sims), 4096))
            if settings:
                mine.update({k: bool(v) for k, v in settings.items() if k in DEFAULT_SETTINGS})
                if 'yield' in settings:                     # from now: the spells on the stack now do not end it
                    s = self.tr.state
                    mine['yield'] = {'seen': _spells(s), 'turn': s.get('turn')} if settings['yield'] else None
                if 'stops' in settings:
                    mine['stops'] = sorted({str(x)[:40] for x in settings['stops'] or ()})[:64]
            self.save()
        self.kick()

    def kick(self):
        """Play on (the bot's decisions, single options, the person's automatic ones) on a background thread."""
        with self.lock:
            if self.thinking or self.over:
                return
            self.thinking = True
            self.error = None
            self.thread = threading.Thread(target=self._run, name=f'fish-game-{self.id}', daemon=True)
            self.thread.start()

    def _run(self):
        try:
            while self._advance_one():
                pass
        except Exception as e:                              # pragma: no cover - shown on the page
            self.error = f'{type(e).__name__}: {e}'
            traceback.print_exc()
        finally:
            with self.lock:
                self.thinking = False
                self.save()

    def _yields(self, seat):
        """Pass this priority for the person at `seat`? Their yield ("Pass: yield until a spell") holds until a spell not on the
        stack when they yielded is on it, or the turn ends (a new turn always ends it); a stop they yield to ('my:upkeep', 'their:end':
        a step of their or the bot's turn) passes while no spell is on the stack."""
        s = self.tr.state
        mine = self.people[seat]['settings']
        spells = _spells(s)
        y = mine.get('yield')
        if y:
            if set(spells) - set(y.get('seen') or ()) or s.get('turn') != y.get('turn'):
                mine['yield'] = None
            else:
                return True
        side = 'my' if s.get('active') == seat else 'their'
        return not spells and f'{side}:{s.get("step")}' in (mine.get('stops') or ())

    def _advance_one(self):
        """One step of play on: -> False when the person decides next or the game is over."""
        with self.lock:
            g = self.tr.game
            if g.over:
                return False
            legal = [int(x) for x in g.legal()]
            if len(legal) == 1:
                self.tr.step(legal[0])
                return True
            d = self.tr.state['decision']
            p = g.to_move
            if p in self.people:
                mine = self.people[p]['settings']
                yielding = self._yields(p)              # (at any decision of theirs: ends a yield whose turn is over)
                if d.get('kind') == 'Priority' and yielding:
                    pas = [int(o['a']) for o in d['options'] if (o.get('t') or '').startswith('Pass')]
                    if pas:
                        self.tr.step(pas[0])
                        return True
                if mine.get('auto_pass') and d.get('kind') == 'Priority' and \
                        all(core.trivial(o.get('t')) for o in d['options']):
                    pas = [int(o['a']) for o in d['options'] if (o.get('t') or '').startswith('Pass')]
                    if pas:
                        self.tr.step(pas[0])
                        return True
                if not (mine.get('auto_mana') and d.get('kind') in core.MINOR_KINDS):
                    return False
                sims, root_min, real = AUTO_MANA_SIMS, 0, False
            else:
                real = core.is_real_choice(d)
                sims = self.sims if real else max(8, min(self.sims, self.sims // 8))
                root_min = core.floor_for(sims, len(legal)) if real else 0
            snap = g.clone()
        # the search, outside the game's lock (it runs on a clone; nothing else steps the game meanwhile)
        job = self.ctx.net.search([{'game': snap, 'sims': sims, 'root_min': root_min}])[0]
        st = job['stats']
        with self.lock:
            if p == self.bot:
                self.bot_decisions += 1
                if real:
                    u = core.uncertainty(d, st)
                    if core.is_uncertain(u, **self.ctx.spot_rule):
                        sp = make_spot(self.tr, p, st, 'human-game', self.id, self.ctx.net.name, self.ctx.engine, sims,
                                       played=st['best'])
                        if self.ctx.store.add_spot(sp):
                            self.spots += 1
            self.tr.step(core.bot_move(d, st) if p == self.bot else st['best'])
            self.save()
        return True
