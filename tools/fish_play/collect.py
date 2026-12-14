"""Quiz spots from the network's games against itself: the network plays both seats (the run's evaluation seat, a
fresh tree at every decision, a floor of visits on every option of a real choice so the runner-up has a measured
value), and every real choice on which the search had no clear favourite (core.is_uncertain) is stored as a spot.

  python tools/fish_play/collect.py --ckpt CKPT --config RUN/config.json --games 8 --sims 128 [--conc 4]
  python tools/fish_play/collect.py --import-db OTHER.db     (another database's spots that pass the rule, replayed)

Modest by default (a few games side by side, 2 torch threads on the CPU): the machine may be training.
"""
import argparse
import json
import os
import random
import secrets
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import core  # noqa: E402
from play import make_spot  # noqa: E402

_COLLECT = None


def _make_collect_driver():
    core.load_engine()
    from zero.play import PyDriver, Slot

    class CollectDriver(PyDriver):
        """zero-core's Python driver with the network in both seats, stepping each game through a core.Tracker
        (its moves and both seats' logs) and judging every decision it searches."""

        def __init__(self, net, n_games, sims, seed, concurrency, on_spot, on_game, spot_rule, engine, max_steps):
            self.net = net
            self.seat = net.seat(sims)
            self.sims_full = int(sims)
            self.on_spot, self.on_game = on_spot, on_game
            self.spot_rule = spot_rule
            self.engine = engine
            self.trk = {}
            self.gids = {}
            self.seeds = random.Random(seed)
            super().__init__(net.cfg['game'], n_games, lambda k: [self.seat, self.seat], spec=core.FISH_SPEC,
                             concurrency=concurrency, seed=seed, record=False, max_steps=max_steps)

        def _refill(self):
            while len(self.active) < self.concurrency and self.next_gid < self.n_games:
                k = self.next_gid
                slot = Slot(k, self.game, self.spec, [self.seat, self.seat], random.Random(self.rng.randrange(1 << 30)))
                tr = core.Tracker(self.seeds.getrandbits(48))
                slot.game = tr.game
                self.trk[k] = tr
                self.gids[k] = 'bot-' + secrets.token_hex(5)
                self.active.append(slot)
                self.next_gid += 1

        def _start(self, slot, seat, p):
            super()._start(slot, seat, p)
            tr = self.trk[slot.gid]
            d = tr.state.get('decision') or {}
            n = len(slot.game.legal())
            if core.is_real_choice(d):
                slot.target = self.sims_full
                slot.trees[p].set_root_min(core.floor_for(self.sims_full, n))
            else:
                slot.target = max(8, self.sims_full // 8)
                slot.trees[p].set_root_min(0)

        def _decide(self, slot, seat, tree, p):
            tr = self.trk[slot.gid]
            st = core.tree_stats(tree, p)
            d = tr.state.get('decision') or {}
            if core.is_real_choice(d) and core.is_uncertain(core.uncertainty(d, st), **self.spot_rule):
                self.on_spot(make_spot(tr, p, st, 'bot-game', self.gids[slot.gid], self.net.name, self.engine,
                                       self.sims_full, played=st['best']))
            slot.decisions += 1
            self._apply(slot, core.bot_move(d, st))

        def _apply(self, slot, a):
            self.trk[slot.gid].step(a)
            slot.steps += 1
            slot.trees.clear()
            slot.sims = 0
            slot.target = None

        def _finish(self, slot):
            super()._finish(slot)
            tr = self.trk.pop(slot.gid)
            self.on_game(self.gids.pop(slot.gid), tr)

    return CollectDriver


def collect(net, store, games=8, sims=128, seed=None, concurrency=4, spot_rule=None, engine=None, progress=None,
            max_steps=20000):
    """Play `games` network-vs-network games, storing their uncertain spots and the games -> {games, spots, new,
    seconds}. `progress(done, games, spots)` after each game."""
    global _COLLECT
    from zero.infer import drive
    if _COLLECT is None:
        _COLLECT = _make_collect_driver()
    seed = secrets.randbits(32) if seed is None else int(seed)
    engine = engine or core.engine_id()
    out = {'games': 0, 'spots': 0, 'new': 0}
    t0 = time.time()

    def on_spot(sp):
        out['spots'] += 1
        out['new'] += bool(store.add_spot(sp))

    def on_game(gid, tr):
        g = tr.game
        store.save_game({'id': gid, 'kind': 'bot', 'seed': tr.seed, 'spec': tr.spec, 'engine': engine,
                         'ckpt': net.name, 'sims': sims, 'actions': core.pack_actions(tr.actions),
                         'n_actions': len(tr.actions), 'over': bool(g.over),
                         'result': [float(x) for x in g.result()] if g.over else None})
        out['games'] += 1
        if progress:
            progress(out['games'], games, out['spots'])

    def ev(lb):
        # the evaluator a batch at a time: a game on the play page searches between two batches, not after the
        # whole collection
        with net.lock:
            return net.ev(lb)

    drv = _COLLECT(net, games, sims, seed, concurrency, on_spot, on_game, spot_rule or {}, engine, max_steps)
    drive(drv, {'m': ev})
    out['seconds'] = round(time.time() - t0, 1)
    return out


def rebuild(spot):
    """Replay a stored spot from its seed and moves -> (the tracker at the spot, its view rebuilt for the deciding
    seat); ValueError when the replay does not reach the same decision (another engine)."""
    actions = core.unpack_actions(spot['actions'])
    tr = core.Tracker(spot['seed'], spot['spec'], actions)
    d = tr.state.get('decision') or {}
    have = [(int(o['a']), o.get('t')) for o in d.get('options') or []]
    want = [(int(o['a']), o.get('t')) for o in spot['options']]
    if d.get('player') != spot['seat'] or have != want:
        raise ValueError(f'spot {spot["id"]}: the replay reaches another decision')
    return tr, tr.view(spot['seat'], last=40)


def import_spots(src, store, spot_rule=None):
    """Copy the spots of another fishplay database that are uncertain under `spot_rule` (core.SPOT_RULE by default),
    each replayed and its view rebuilt (a spot that no longer replays is skipped) -> {seen, kept, new, failed}."""
    from store import Store
    other = Store(src)
    out = {'seen': 0, 'kept': 0, 'new': 0, 'failed': 0}
    games = {g['id']: g for g in other.export('games')}
    for s in other.export('spots'):
        out['seen'] += 1
        d = {'kind': s['kind'], 'options': s['options']}
        u = core.uncertainty(d, s['stats'])
        if not core.is_uncertain(u, **(spot_rule or {})):
            continue
        try:
            _, view = rebuild(s)
        except ValueError:
            out['failed'] += 1
            continue
        s.update(view=view, groups=core.option_groups(d, s['stats']), top_share=u['top_share'], q_gap=u['q_gap'],
                 entropy=u['entropy'], choices=u['choices'])
        g = games.get(s['game_id'])
        if g is not None and store.game(g['id']) is None:
            g = dict(g)
            g['result'] = json.loads(g['result']) if g['result'] else None
            g['settings'] = json.loads(g['settings']) if g['settings'] else None
            store.save_game(g)
        out['kept'] += 1
        out['new'] += bool(store.add_spot(s))
    other.close()
    return out


def main(argv=None):
    from store import Store
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--ckpt')
    ap.add_argument('--config', help="the run's config.json (its search settings)")
    ap.add_argument('--import-db', help="instead of playing: copy another database's spots that pass the rule")
    ap.add_argument('--db', default=os.path.join(core.REPO, 'runs', 'fish-play', 'fishplay.db'))
    ap.add_argument('--engine-root', default=None)
    ap.add_argument('--device', default='cpu')
    ap.add_argument('--games', type=int, default=8)
    ap.add_argument('--sims', type=int, default=128)
    ap.add_argument('--conc', type=int, default=4)
    ap.add_argument('--seed', type=int, default=None)
    ap.add_argument('--top-share', type=float, default=core.SPOT_RULE['top_share'])
    ap.add_argument('--second-share', type=float, default=core.SPOT_RULE['second_share'])
    ap.add_argument('--q12', type=float, default=core.SPOT_RULE['q12'])
    a = ap.parse_args(argv)
    core.load_engine(a.engine_root)
    rule = {'top_share': a.top_share, 'second_share': a.second_share, 'q12': a.q12}
    st = Store(a.db)
    if a.import_db:
        print(import_spots(a.import_db, st, rule))
        return
    if not (a.ckpt and a.config):
        ap.error('--ckpt and --config (or --import-db)')
    net = core.Net(a.ckpt, a.config, a.device)
    r = collect(net, st, a.games, a.sims, a.seed, a.conc, rule, core.engine_id(a.engine_root),
                progress=lambda d, n, s: print(f'  game {d}/{n} done, {s} uncertain spots so far', flush=True))
    print(r)


if __name__ == '__main__':
    main()
