"""Play Forgetful Fish against the trained network, and answer quiz spots where its search had no clear favourite.

  python tools/fish_play/server.py --run RUN_DIR [--pick latest|best|averaged[:K]]   (the run's checkpoint, copied, and config.json)
  python tools/fish_play/server.py --ckpt CKPT --config RUN/config.json [--port 5077] [--host 127.0.0.1]

Serves on localhost by default. Everything the page sends and stores goes through the JSON API under /api (README.md
in this folder): a hosted copy only needs --host, a --token for friends, and --no-play / --no-collect to serve the
quiz alone. Data: runs/fish-play/ (the SQLite file fishplay.db and the copied checkpoints); runs/ is gitignored.
"""
import argparse
import json
import os
import random
import shutil
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import core  # noqa: E402
from averaging import DEFAULT_K, average_checkpoints, recent_checkpoints  # noqa: E402
from cards import Cards  # noqa: E402
from store import CERTAINTIES, Store  # noqa: E402
import who  # noqa: E402

STATIC = os.path.join(HERE, 'static')
MAX_USER = 40


class Ctx:
    """What the routes share: the network, the store, the live games, the collector's job."""

    def __init__(self, net, store, engine, spot_rule=None, token=None, allow_play=True, allow_collect=True,
                 run_dir=None, data_dir=None, default_sims=256, cards=None, admin=True, pick='latest'):
        self.net = net
        self.store = store
        self.engine = engine
        self.spot_rule = dict(spot_rule or core.SPOT_RULE)
        self.token = token or None
        self.allow_play = allow_play
        self.allow_collect = allow_collect
        self.run_dir = run_dir
        self.pick = pick
        self.data_dir = data_dir
        self.default_sims = int(default_sims)
        # the machine's own actions (collecting spots, loading another checkpoint): for requests from the machine
        # itself, and only while the server is not hosted (behind a reverse proxy every visitor looks local)
        self.admin = admin
        # card text and pictures: a cards.Cards, or a plain {name: text} table (no pictures)
        self.card_src = cards if hasattr(cards, 'table') else None
        self.cards = cards.table() if self.card_src else (cards or {})
        self.games = {}
        self.games_lock = threading.Lock()
        self.job = None                                  # the collector's current / last job
        self.rng = random.Random()
        self.who = who.Positions(store, engine)          # "Who's winning?" positions (bot games of this engine)


def clean_user(u):
    u = ' '.join(str(u or '').split())[:MAX_USER]
    return u or 'anonymous'


def is_averaged(pick):
    return pick == 'averaged' or pick.startswith('averaged:')


def averaged_k(pick):
    """'averaged' -> 5; 'averaged:K' -> K (at least 2)."""
    if pick == 'averaged':
        return DEFAULT_K
    try:
        k = int(pick.split(':', 1)[1])
    except ValueError:
        k = 0
    if k < 2:
        raise ValueError(f'pick {pick!r}: averaged or averaged:K with K >= 2')
    return k


def pick_arg(s):
    if s in ('latest', 'best'):
        return s
    try:
        if is_averaged(s):
            averaged_k(s)
            return s
    except ValueError:
        pass
    raise argparse.ArgumentTypeError(f'{s!r}: latest, best, averaged or averaged:K (K >= 2)')


def pick_checkpoint(run_dir, pick='latest'):
    """The run's checkpoint to play: 'latest' (the newest models/iter_NNNN.pt, at least a minute old: never one being
    written) or 'best' (models/best.pt: the run's Elo index's best; its Elo is anchored at the heuristic, so a change of
    the heuristic or of the card pool leaves an old checkpoint there)."""
    md = os.path.join(run_dir, 'models')
    if pick == 'best':
        return os.path.join(md, 'best.pt')
    if is_averaged(pick):
        raise ValueError(f'pick {pick!r} is a mean of checkpoints, not one file (copy_best builds it)')
    if pick != 'latest':
        raise ValueError(f'pick {pick!r}: latest, best or averaged[:K]')
    now = time.time()
    its = sorted(f for f in os.listdir(md) if f.startswith('iter_') and f.endswith('.pt')
                 and now - os.path.getmtime(os.path.join(md, f)) > 60)
    if not its:
        raise FileNotFoundError(f'no checkpoint iter_NNNN.pt in {md}')
    return os.path.join(md, its[-1])


def copy_best(run_dir, data_dir, pick='latest'):
    """Copy the run's checkpoint (`pick_checkpoint`) and config.json into data_dir/models (named after the run and the
    checkpoint's iteration) -> (checkpoint path, config path, name). The run's files are only read."""
    import torch
    run = os.path.basename(os.path.normpath(run_dir))
    md = os.path.join(data_dir, 'models')
    os.makedirs(md, exist_ok=True)
    tmp = os.path.join(md, f'.{run}_copy.tmp')
    if is_averaged(pick):
        k = averaged_k(pick)
        average_checkpoints(recent_checkpoints(run_dir, k), tmp)
        run = f'{run}_avg{k}'
    else:
        shutil.copyfile(pick_checkpoint(run_dir, pick), tmp)
    it = torch.load(tmp, map_location='cpu', weights_only=False).get('extra', {}).get('iter')
    name = f'{run}_iter_{int(it):04d}' if it is not None else f'{run}_{int(time.time())}'
    dst = os.path.join(md, name + '.pt')
    os.replace(tmp, dst)
    cfg = os.path.join(md, f'{run}_config.json')
    shutil.copyfile(os.path.join(run_dir, 'config.json'), cfg)
    return dst, cfg, name


def create_app(ctx):
    from flask import Flask, Response, abort, jsonify, request, send_from_directory
    from play import PlayGame

    app = Flask(__name__, static_folder=None)
    app.config['ctx'] = ctx

    def body():
        return request.get_json(silent=True) or {}

    def bad(msg, code=400):
        return jsonify({'error': msg}), code

    @app.before_request
    def _auth():
        if ctx.token and request.path.startswith('/api/'):
            got = request.headers.get('X-Fish-Token') or request.args.get('token')
            if got != ctx.token:
                abort(401)

    def local_only():
        return ctx.admin and request.remote_addr in ('127.0.0.1', '::1')

    @app.get('/')
    def index():
        # the page names its script and styles with their file times, so a changed one is never served from a cache
        with open(os.path.join(STATIC, 'index.html'), encoding='utf-8') as f:
            page = f.read()
        for name in ('style.css', 'names.js', 'app.js'):
            v = int(os.path.getmtime(os.path.join(STATIC, name)))
            page = page.replace(f'/static/{name}"', f'/static/{name}?v={v}"')
        return Response(page, mimetype='text/html')

    @app.get('/static/<path:p>')
    def static_files(p):
        return send_from_directory(STATIC, p)

    @app.get('/api/status')
    def status():
        u = request.args.get('user')
        return jsonify({'ckpt': ctx.net.name, 'iter': ctx.net.iter, 'engine': ctx.engine, 'device': ctx.net.device,
                        'counts': ctx.store.counts(clean_user(u) if u else None), 'allow_play': ctx.allow_play,
                        'allow_collect': ctx.allow_collect and local_only(), 'job': ctx.job,
                        'default_sims': ctx.default_sims, 'certainties': CERTAINTIES, 'spot_rule': ctx.spot_rule,
                        'can_reload': bool(ctx.run_dir) and local_only()})

    @app.get('/api/cards')
    def cards():
        # read again each time: pictures added to the folder (cards.py copy / fetch) show without a restart
        return jsonify(ctx.card_src.table() if ctx.card_src else ctx.cards)

    @app.get('/card_img/<size>/<path:name>')
    def card_img(size, name):
        # public card pictures (no token: an <img> sends no header); 404 -> the page draws a text card
        p = ctx.card_src.image(name, size) if ctx.card_src else None
        if not p:
            abort(404)
        return send_from_directory(os.path.dirname(p), os.path.basename(p), mimetype='image/jpeg', max_age=86400)

    # ---- play
    def get_game(gid):
        with ctx.games_lock:
            g = ctx.games.get(gid)
            if g is None:
                row = ctx.store.game(gid)
                if row is None or row['kind'] not in ('human', 'pvp'):
                    abort(404)
                if row['engine'] != ctx.engine:
                    # (another engine deals and plays it differently: its moves would not replay)
                    abort(Response(json.dumps({'error': f'this game was played on engine {row["engine"]}; this server runs '
                                                        f'{ctx.engine} (--engine-root a snapshot of that engine to '
                                                        f'resume it)'}), 410, mimetype='application/json'))
                g = ctx.games[gid] = PlayGame.load(ctx, row)
            return g

    def seat_of(g):
        """The seat a request plays: a bot game's person; in a game of two people, the seat whose link key the request
        gives (?key=, or "key" in the body) - no key or a wrong one is refused."""
        if g.bot is not None:
            return g.human
        seat = g.seat_of_key(request.args.get('key') or body().get('key'))
        if seat is None:
            abort(Response(json.dumps({'error': 'this game is between two people: open it by your seat link'}), 403,
                           mimetype='application/json'))
        return seat

    @app.post('/api/game/new')
    def game_new():
        if not ctx.allow_play:
            return bad('playing is off on this server', 403)
        b = body()
        seat = b.get('seat', 'random')
        seat = ctx.rng.randrange(2) if seat in ('random', None, '') else int(seat)
        if seat not in (0, 1):
            return bad('seat: 0, 1 or random')
        sims = max(1, min(int(b.get('sims') or ctx.default_sims), 4096))
        vs = b.get('opponent', 'bot')
        if vs not in ('bot', 'person'):
            return bad('opponent: bot or person')
        g = PlayGame.new(ctx, seat, sims, clean_user(b.get('user')), b.get('settings'), friend=vs == 'person')
        with ctx.games_lock:
            ctx.games[g.id] = g
        v = g.view()
        if g.bot is None:
            v['key'] = g.people[seat]['key']                # the starter's own seat link
        return jsonify(v)

    @app.get('/api/game/<gid>')
    def game_view(gid):
        g = get_game(gid)
        seat = seat_of(g)
        if g.bot is None and (not g.people[seat]['joined'] or request.args.get('user')):
            g.join(seat, clean_user(request.args.get('user')) if request.args.get('user') else None)
        return jsonify(g.view(seat))

    @app.post('/api/game/<gid>/move')
    def game_move(gid):
        g = get_game(gid)
        seat = seat_of(g)
        b = body()
        if 'a' not in b:
            return bad('missing a')
        err = g.move(int(b['a']), seat)
        if err:
            return bad(err, 409)
        return jsonify(g.view(seat))

    @app.post('/api/game/<gid>/settings')
    def game_settings(gid):
        g = get_game(gid)
        seat = seat_of(g)
        b = body()
        g.set(b.get('sims') if g.bot is not None else None, b.get('settings'), seat)
        return jsonify(g.view(seat))

    @app.post('/api/game/<gid>/hint')
    def game_hint(gid):
        """The network's search of the person's own decision, from the person's seat (its information only)."""
        g = get_game(gid)
        seat = seat_of(g)
        with g.lock:
            d = g.tr.state.get('decision') or {}
            if g.over or g.thinking or d.get('player') != seat:
                return bad('not your decision', 409)
            snap = g.tr.game.clone()
            n = len(snap.legal())
        sims = max(1, min(int(body().get('sims') or g.sims), 4096))
        st = ctx.net.search([{'game': snap, 'sims': sims, 'root_min': core.floor_for(sims, n)}])[0]['stats']
        return jsonify({'groups': reveal_groups(d, st), 'best': st['best'], 'sims': sims})

    @app.get('/api/games')
    def games_list():
        u = request.args.get('user')
        rows = ctx.store.games('human', 30)
        if u:
            rows = [r for r in rows if r['user'] == clean_user(u)]
        return jsonify([dict({k: r[k] for k in ('id', 'created', 'updated', 'human_seat', 'sims', 'over', 'result',
                                                'n_actions', 'ckpt', 'user', 'engine')},
                             resumable=r['engine'] == ctx.engine) for r in rows])

    # ---- quiz
    def quiz_choices(spot):
        """The spot's choices in the decision's own order (never the search's: no hint), merged as option_groups."""
        by_label = {g['t']: g for g in spot['groups']}
        out, seen = [], set()
        for o in spot['options']:
            label = core.choice_label(spot['kind'], o['t'])
            if label in seen or label not in by_label:
                continue
            seen.add(label)
            out.append({'a': by_label[label]['acts'][0], 't': label, 'n': len(by_label[label]['acts'])})
        return out

    @app.get('/api/quiz/next')
    def quiz_next():
        user = clean_user(request.args.get('user'))
        ex = [x for x in (request.args.get('exclude') or '').split(',') if x]
        game = request.args.get('game') or None                  # one game's spots, in the order they came up
        s = ctx.store.next_spot(user, ex, rng=ctx.rng, prefer_ckpt=ctx.net.name, game=game)
        if s is None:
            return jsonify({'spot': None, 'counts': ctx.store.counts(user), 'game': game})
        place = ctx.store.spot_place(s) if s.get('game_id') else None
        return jsonify({'spot': {'id': s['id'], 'view': s['view'], 'kind': s['kind'], 'task': s['task'],
                                 'choices': quiz_choices(s), 'source': s['source'], 'ckpt': s['ckpt'],
                                 'created': s['created'], 'game_id': s.get('game_id'), 'n_actions': s['n_actions'],
                                 'place': place},
                        'counts': ctx.store.counts(user), 'game': game})

    @app.get('/api/quiz/games')
    def quiz_games():
        return jsonify(ctx.store.spot_games(clean_user(request.args.get('user'))))

    @app.post('/api/quiz/answer')
    def quiz_answer():
        b = body()
        user = clean_user(b.get('user'))
        s = ctx.store.spot(str(b.get('spot_id') or ''))
        if s is None:
            return bad('no such spot', 404)
        try:
            a = int(b.get('a'))
            cert = int(b.get('certainty'))
        except (TypeError, ValueError):
            return bad('a and certainty: integers')
        if cert not in CERTAINTIES:
            return bad(f'certainty: one of {CERTAINTIES}')
        grp = next((g for g in s['groups'] if a in g['acts']), None)
        if grp is None:
            return bad('a is not one of the spot\'s options')
        net_grp = next((g for g in s['groups'] if s['net_action'] in g['acts']), None)
        comment = str(b.get('comment') or '')[:500] or None
        ctx.store.add_answer({'spot_id': s['id'], 'user': user, 'action': grp['acts'][0], 'action_text': grp['t'],
                              'action_group': grp['acts'], 'certainty': cert, 'net_action': s['net_action'],
                              'net_text': net_grp['t'] if net_grp else s['net_text'], 'ckpt': s['ckpt'],
                              'engine': s['engine'], 'agrees': net_grp is grp, 'comment': comment})
        return jsonify(reveal(s, grp, user))

    def reveal(s, grp, user):
        d = {'kind': s['kind'], 'options': s['options']}
        net_grp = next((g for g in s['groups'] if s['net_action'] in g['acts']), None)
        return {'spot_id': s['id'], 'yours': grp['t'], 'network': net_grp['t'] if net_grp else s['net_text'],
                'agrees': net_grp is grp, 'groups': reveal_groups(d, s['stats']),
                'answers': ctx.store.tally(s['id']), 'ckpt': s['ckpt'], 'sims': s['sims'],
                'win': s['stats'].get('win'), 'seat': s['seat'], 'played': s.get('played_action'),
                'counts': ctx.store.counts(user)}

    @app.get('/api/quiz/history')
    def quiz_history():
        user = clean_user(request.args.get('user'))
        return jsonify(ctx.store.answers(user)[-200:])

    # ---- who's winning? (who.py): a bot game's position with both hands; the person and the network guess the winner
    @app.get('/api/who/next')
    def who_next():
        user = clean_user(request.args.get('user'))
        done = {r['pos_id'] for r in ctx.store.who_answers(user)}
        skip = set(str(request.args.get('skip') or '').split(',')) - {''}
        hit = ctx.who.next_for(done | skip, ctx.rng)
        if hit is None:
            return jsonify({'position': None, 'score': who.score(ctx.store.who_answers(user)),
                            'games': len(ctx.who._games())})
        g, n = hit
        tr = who.replay_to(g, n)
        return jsonify({'position': {'id': f'{g["id"]}:{n}', 'game_id': g['id'], 'n': n, 'moves': g['n_actions'],
                                     'ckpt': g['ckpt'], 'view': who.both_view(tr.state)},
                        'score': who.score(ctx.store.who_answers(user))})

    @app.post('/api/who/answer')
    def who_answer():
        b = body()
        user = clean_user(b.get('user'))
        try:
            g, n = ctx.who.get(str(b.get('id') or ''))
        except KeyError:
            return bad('no such position', 404)
        try:
            pick, cert = int(b.get('pick')), int(b.get('certainty'))
        except (TypeError, ValueError):
            return bad('pick and certainty: integers')
        if pick not in (0, 1) or cert not in CERTAINTIES:
            return bad(f'pick: 0 or 1; certainty: one of {CERTAINTIES}')
        pos_id = f'{g["id"]}:{n}'
        nums = ctx.store.who_net(pos_id, ctx.net.name)
        if nums is None:
            nums = who.network_numbers(ctx.net, who.replay_to(g, n).game)
            ctx.store.set_who_net(pos_id, ctx.net.name, nums)
        won = who.winner(g)
        ctx.store.add_who_answer({'pos_id': pos_id, 'game_id': g['id'], 'n_actions': n, 'user': user, 'pick': pick,
                                  'certainty': cert, 'person': who.person_p1(pick, cert), 'value': nums['value'][0],
                                  'search': nums['search'][0], 'result': 1.0 if won == 0 else 0.0,
                                  'ckpt': ctx.net.name, 'sims': nums['sims']})
        return jsonify({'id': pos_id, 'pick': pick, 'certainty': cert, 'winner': won, 'network': nums,
                        'ckpt': ctx.net.name, 'game_ckpt': g['ckpt'], 'moves': g['n_actions'],
                        'score': who.score(ctx.store.who_answers(user))})

    # ---- collecting spots from the network's own games (this machine only)
    @app.post('/api/collect')
    def collect_start():
        if not (ctx.allow_collect and local_only()):
            return bad('collecting is off here', 403)
        if ctx.job and ctx.job.get('running'):
            return bad('a collection is already running', 409)
        b = body()
        games = max(1, min(int(b.get('games') or 4), 64))
        sims = max(16, min(int(b.get('sims') or 128), 1024))
        ctx.job = {'running': True, 'games': games, 'sims': sims, 'done': 0, 'spots': 0, 'started': time.time()}

        def run():
            from collect import collect
            try:
                r = collect(ctx.net, ctx.store, games, sims, None, min(4, games), ctx.spot_rule, ctx.engine,
                            progress=lambda d, n, sp: ctx.job.update(done=d, spots=sp))
                ctx.job.update(result=r)
            except Exception as e:                       # pragma: no cover - shown on the page
                ctx.job.update(error=f'{type(e).__name__}: {e}')
            finally:
                ctx.job['running'] = False
        threading.Thread(target=run, name='fish-collect', daemon=True).start()
        return jsonify(ctx.job)

    @app.post('/api/admin/reload')
    def reload_best():
        if not (ctx.run_dir and local_only()):
            return bad('reloading is off here', 403)
        ckpt, cfg, name = copy_best(ctx.run_dir, ctx.data_dir, ctx.pick)
        if name != ctx.net.name:
            net = core.Net(ckpt, cfg, ctx.net.device, name)
            with ctx.net.lock:
                ctx.net = net
        return jsonify({'ckpt': ctx.net.name, 'iter': ctx.net.iter})

    # ---- export
    @app.get('/api/export/<what>.jsonl')
    def export(what):
        if what not in ('answers', 'spots', 'games', 'who'):
            abort(404)
        rows = ctx.store.export(what)
        data = ''.join(json.dumps(r, ensure_ascii=False) + '\n' for r in rows)
        return Response(data, mimetype='application/x-ndjson',
                        headers={'Content-Disposition': f'attachment; filename=fish_{what}.jsonl'})

    return app


def reveal_groups(decision, stats):
    """The search's numbers per choice for the page: words, share of the visits, Q as a win chance, prior."""
    gs = core.option_groups(decision, stats)
    tot = sum(g['n'] for g in gs) or 1
    return [{'t': g['t'], 'a': g['acts'][0], 'acts': g['acts'], 'share': g['n'] / tot, 'visits': g['n'], 'q': g['q'], 'prior': g['p0']}
            for g in gs]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--run', help="a run folder: its checkpoint (--pick) and config.json are copied and used")
    ap.add_argument('--pick', default='latest', type=pick_arg,
                    help="with --run: the newest iter_NNNN.pt (default), models/best.pt (the run's Elo index's best), or "
                         "averaged[:K]: the mean of the newest K checkpoints (default 5; about +35 Elo in play)")
    ap.add_argument('--ckpt', help='a checkpoint (instead of --run)')
    ap.add_argument('--config', help="the checkpoint's run config.json (with --ckpt)")
    ap.add_argument('--data', default=os.path.join(core.REPO, 'runs', 'fish-play'))
    ap.add_argument('--images', default=None,
                    help='card pictures, <size>/<scryfall id>.jpg (default DATA/card_images; tools/fish_play/cards.py)')
    ap.add_argument('--engine-root', default=None, help='an engine snapshot or checkout (default: this checkout)')
    ap.add_argument('--device', default='cpu', help='cpu (default), cuda or auto')
    ap.add_argument('--host', default='127.0.0.1')
    ap.add_argument('--port', type=int, default=5077)
    ap.add_argument('--sims', type=int, default=256, help="the bot's default simulations a decision")
    ap.add_argument('--token', default=os.environ.get('FISH_PLAY_TOKEN'), help='a shared secret every API call needs')
    ap.add_argument('--no-play', action='store_true', help='quiz only')
    ap.add_argument('--no-collect', action='store_true')
    ap.add_argument('--admin', action='store_true',
                    help='allow collecting and reloading from this machine even when --host is not a loopback address')
    ap.add_argument('--top-share', type=float, default=core.SPOT_RULE['top_share'])
    ap.add_argument('--second-share', type=float, default=core.SPOT_RULE['second_share'])
    ap.add_argument('--q12', type=float, default=core.SPOT_RULE['q12'])
    a = ap.parse_args(argv)
    core.load_engine(a.engine_root)
    os.makedirs(a.data, exist_ok=True)
    if a.ckpt:
        if not a.config:
            ap.error('--ckpt needs --config')
        ckpt, cfg, name = a.ckpt, a.config, None
    elif a.run:
        ckpt, cfg, name = copy_best(a.run, a.data, a.pick)
    else:
        ap.error('give --run or --ckpt')
    net = core.Net(ckpt, cfg, a.device, name)
    store = Store(os.path.join(a.data, 'fishplay.db'))
    ctx = Ctx(net, store, core.engine_id(a.engine_root),
              {'top_share': a.top_share, 'second_share': a.second_share, 'q12': a.q12}, a.token,
              not a.no_play, not a.no_collect, a.run, a.data, a.sims,
              Cards(a.engine_root or core.REPO, core.REPO, a.images or os.path.join(a.data, 'card_images')),
              admin=a.admin or a.host in ('127.0.0.1', 'localhost', '::1'), pick=a.pick)
    app = create_app(ctx)
    print(f'Fish play: http://{a.host}:{a.port}/  (network {net.name}, engine {ctx.engine}, {net.device})', flush=True)
    app.run(host=a.host, port=a.port, threaded=True, use_reloader=False)


if __name__ == '__main__':
    main()
