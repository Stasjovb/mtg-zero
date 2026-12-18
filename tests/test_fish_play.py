"""The Fish play page (tools/fish_play): the per-seat views and logs never name a card the seat cannot know, games and
spots replay from seed + moves, the uncertainty rule, the search driver, the store, the quiz and play API, the bot-game
collector. A uniform stand-in evaluator plays the network: no checkpoint is needed."""
import json
import os
import random
import re
import shutil
import subprocess
import sys
import time

import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, 'tools', 'fish_play'))
import mtgz.az  # noqa: E402,F401
import core  # noqa: E402
from store import CERTAINTIES, Store, q_range  # noqa: E402
import who  # noqa: E402
from zero.infer import UniformEvaluator  # noqa: E402
import cards as C  # noqa: E402

CFG = {'game': 'mtg', 'c_puct': 1.0, 'chance_k': 0, 'margin_w': 0.0, 'redet': 1}


def net():
    return core.Net.from_evaluator(UniformEvaluator(), CFG, name='uniform')


def random_tracker(seed, moves=10 ** 4):
    tr = core.Tracker(seed)
    rng = random.Random(seed)
    while not tr.game.over and len(tr.actions) < moves:
        tr.step(rng.choice(tr.game.legal()))
    return tr


def to_real_choice(seed, min_turn=2):
    tr = core.Tracker(seed)
    rng = random.Random(seed)
    while not (core.is_real_choice(tr.state.get('decision')) and tr.state['turn'] >= min_turn):
        tr.step(rng.choice(tr.game.legal()))
    return tr


# ------------------------------------------------------------------------------------------------ views and logs

def test_actions_pack_round_trip():
    acts = [0, 1, 2, 300, 65535, 7]
    assert core.unpack_actions(core.pack_actions(acts)) == acts


def test_a_game_replays_from_its_seed_and_moves():
    tr = random_tracker(11, moves=400)
    g = core.replay(tr.seed, tr.actions)
    assert json.loads(g.export_state()) == tr.state


@pytest.mark.parametrize('seed', range(8))
def test_each_seat_log_names_only_cards_it_knows(seed):
    tr = random_tracker(100 + seed)
    assert tr.logs.mismatches == 0                     # every step's moves replayed onto the real hands
    for v in (0, 1):
        for line in tr.logs.lines[v]:
            assert not line.endswith(('Library -> Hand', 'Hand -> Library', 'Library -> Library')), line
            m = re.search(r'P(\d) draws (.+)$', line)
            if m and int(m.group(1)) != v:
                # the opponent's draws: "a card", or the engine's own count lines ("P1 draws 3")
                assert m.group(2) == 'a card' or re.match(r'\d+$|from an empty library', m.group(2)), line
            m = re.search(r'P(\d) puts (.+) from their hand into the library$', line)
            if m and int(m.group(1)) != v:
                assert m.group(2) == 'a card', line


def test_the_seat_view_hides_the_opponents_hand_and_options():
    tr = to_real_choice(5)
    d = tr.state['decision']['player']
    for v in (0, 1):
        view = tr.view(v)
        assert 'hand' in view['players'][v] and 'hand' not in view['players'][1 - v]
        assert view['players'][1 - v]['hand_size'] == len(tr.state['players'][1 - v]['hand'])
        assert ('options' in view['decision']) == (v == d)
        for k in view['library_known']:
            assert set(k) == {'pos', 'name'}
        assert 'known' not in view and 'order' not in json.dumps(view)


def test_hidden_moves_are_named_for_the_seat_that_drew():
    tr = core.Tracker(3)
    tr.step(tr.game.legal()[0])                         # play or draw: then both opening hands are dealt in one step
    lines = [tr.logs.lines[v] for v in (0, 1)]
    for v in (0, 1):
        mine = [x for x in lines[v] if re.search(rf'P{v} draws (?!a card)', x)]
        theirs = [x for x in lines[v] if f'P{1 - v} draws a card' in x]
        assert len(mine) == len(theirs) == 7            # the opening hands: 7 each, own named, the other's not


def test_the_view_names_cards_by_id_for_the_page():
    tr = to_real_choice(5)
    v = tr.view(tr.state['decision']['player'])
    ids = {c['id'] for p in v['players'] for c in p['battlefield']} | {c['id'] for c in v['players'][v['me']]['hand']}
    ids |= {c['id'] for z in ('graveyard', 'exile', 'stack') for c in v[z]}
    assert None not in ids
    assert all('known' in c for c in v['players'][v['me']]['hand'])
    # every option that names a card names one the page shows (or a card it is looking at, e.g. Brainstorm's)
    seen = [o for o in v['decision']['options'] if 'c' in o]
    assert all(o['c'] in ids for o in seen if o['t'].startswith(('Cast', 'Play', 'Target', 'Tap', 'Activate')))
    for x in v['stack']:
        assert set(x) >= {'id', 'name', 'controller', 'spell', 'targets'}


# ------------------------------------------------------------------------------------------------ cards

def test_the_fish_cards_and_their_pictures(tmp_path):
    names = C.fish_names()
    assert len(names) == 23 and 'Dand\u00e2n' in names and 'Island' in names and 'Memory Lapse' in names
    cards = C.Cards(images=str(tmp_path / 'img'))
    t = cards.table()
    assert set(t) == set(names)
    assert t['Island']['type'].startswith('Basic Land') and t['Brainstorm']['cost'] == '{U}'
    assert t['Dand\u00e2n']['pt'] == '4/1' and not t['Island']['img']
    # any printing's picture will do; copy finds them by Scryfall id, fetch downloads the rest
    src = tmp_path / 'src' / 'small'
    src.mkdir(parents=True)
    (src / (cards.ids['Island'][-1] + '.jpg')).write_bytes(b'jpg')
    r = C.copy_images(cards, str(tmp_path / 'src'), sizes=('small',))
    assert r['copied'] == 1 and cards.image('Island') and cards.table()['Island']['img']
    assert cards.image('Island', 'huge') is None
    got = []
    r = C.fetch_images(cards, sizes=('small',), fetch=lambda url: got.append(url) or b'jpg', pause=0)
    assert r['fetched'] == len(names) - 1 and all(u.startswith('https://') for u in got)
    assert cards.missing() == []


# ------------------------------------------------------------------------------------------------ uncertainty

def dec(kind, texts):
    return {'kind': kind, 'options': [{'a': i, 't': t} for i, t in enumerate(texts)]}


def stats(n, q, p0=None, best=0):
    k = len(n)
    return {'acts': list(range(k)), 'n': list(n), 'n_puct': list(n), 'q': list(q), 'p0': p0 or [1.0 / k] * k,
            'best': best, 'win': [0.5, 0.5]}


def test_passing_and_floating_mana_are_one_choice():
    d = dec('Priority', ['Pass priority', 'Activate mana abilities', 'Cast Brainstorm'])
    assert core.is_real_choice(d)
    gs = core.option_groups(d, stats([10, 30, 20], [0.5, 0.5, 0.6]))
    assert [g['t'] for g in gs] == ['Pass priority', 'Cast Brainstorm']
    assert gs[0]['acts'] == [0, 1] and gs[0]['n'] == 40 and gs[0]['q'] == 0.5
    assert not core.is_real_choice(dec('Priority', ['Pass priority', 'Activate mana abilities', 'Tap Island for mana']))
    assert not core.is_real_choice(dec('PayMana', ['Tap Island for mana', 'Tap Temple of Epiphany for mana']))
    assert not core.is_real_choice(dec('Target', ['Target P1', 'Target P1']))


def test_the_bot_passes_rather_than_float_mana_for_nothing():
    # with nothing but passing or floating mana, the bot passes unless floating searched FLOAT_EDGE better (item 15)
    d = dec('Priority', ['Pass priority', 'Activate mana abilities'])
    assert core.bot_move(d, stats([6, 121], [-0.076, -0.055], best=1)) == 0         # iteration 343's lost position
    assert core.bot_move(d, stats([60, 60], [0.1, 0.1 + core.FLOAT_EDGE + 0.01], best=1)) == 1
    assert core.bot_move(d, stats([0, 8], [None, 0.3], best=1)) == 0                # passing never searched
    assert core.bot_move(d, stats([70, 50], [0.2, 0.2], best=0)) == 0
    tap = dec('Priority', ['Pass priority', 'Activate mana abilities', 'Tap Island for mana'])
    assert core.bot_move(tap, stats([1, 1, 9], [0.0, 0.0, 0.0], best=2)) == 0
    # a real choice, another kind of decision, or no pass: the visits rule's move
    real = dec('Priority', ['Pass priority', 'Activate mana abilities', 'Cast Brainstorm'])
    assert core.bot_move(real, stats([5, 30, 20], [0.5, 0.5, 0.5], best=1)) == 1
    mana = dec('ActivateMana', ['Done activating mana abilities', 'Tap Island for mana'])
    assert core.bot_move(mana, stats([5, 30], [0.5, 0.5], best=1)) == 1
    assert core.bot_move(dec('Priority', ['Activate mana abilities', 'Tap Island for mana']), stats([5, 9], [0, 0], best=1)) == 1
    assert core.bot_move(None, stats([5, 9], [0, 0], best=1)) == 1


def test_the_spot_rule():
    d = dec('Target', ['Target P1', 'Target P2', 'Target Dandan'])
    torn = core.uncertainty(d, stats([40, 35, 25], [0.5, 0.49, 0.3]))
    assert torn['top_share'] == 0.4 and core.is_uncertain(torn)
    close = core.uncertainty(d, stats([60, 40, 0], [0.5, 0.49, 0.3]))
    assert close['top_share'] == 0.6 and abs(close['q12'] - 0.01) < 1e-9 and core.is_uncertain(close)
    far = core.uncertainty(d, stats([60, 40, 0], [0.55, 0.45, 0.3]))
    assert not core.is_uncertain(far)
    sure = core.uncertainty(d, stats([90, 5, 5], [0.5, 0.5, 0.5]))
    assert sure['second_share'] == 0.05 and not core.is_uncertain(sure)
    one = core.uncertainty(dec('Target', ['Target P1', 'Target P1']), stats([5, 5], [0.5, 0.5]))
    assert one['choices'] == 1 and not core.is_uncertain(one)


def test_q_range():
    assert q_range([{'q': 0.4}, {'q': None}, {'q': 0.47}]) == pytest.approx(0.07)
    assert q_range([{'q': 0.4}]) == 0.0


# ------------------------------------------------------------------------------------------------ search

def test_the_search_driver_searches_every_job_on_a_clone():
    tr = to_real_choice(7)
    before = tr.game.export_state()
    n = net()
    legal = [int(x) for x in tr.game.legal()]
    jobs = n.search([{'game': tr.game, 'sims': 24, 'root_min': 2}, {'game': tr.game, 'sims': 8, 'root_min': 0}])
    assert tr.game.export_state() == before
    for job, sims in zip(jobs, (24, 8)):
        st = job['stats']
        assert sorted(st['acts']) == sorted(legal) and st['best'] in legal
        assert sum(st['n']) <= sims and sum(st['n_puct']) <= sum(st['n'])
        assert len(st['q']) == len(st['acts']) == len(st['p0'])
    assert jobs[0]['stats']['root_min'] == 2 and min(jobs[0]['stats']['n']) >= 2


# ------------------------------------------------------------------------------------------------ store

def spot_from(tr, source='bot-game', game_id=None, n=None):
    from play import make_spot
    n = n or net()
    st = n.search([{'game': tr.game, 'sims': 16, 'root_min': 1}])[0]['stats']
    return make_spot(tr, tr.game.to_move, st, source, game_id, n.name, 'test', 16, played=st['best'])


def test_store_spots_answers_and_export(tmp_path):
    s = Store(str(tmp_path / 'f.db'))
    tr = to_real_choice(9)
    sp = spot_from(tr)
    assert s.add_spot(sp) and not s.add_spot(sp)              # the same position once
    got = s.next_spot('ann')
    assert got['id'] == sp['id'] and got['view']['me'] == sp['seat']
    g = got['groups'][0]
    s.add_answer({'spot_id': sp['id'], 'user': 'ann', 'action': g['acts'][0], 'action_text': g['t'],
                  'action_group': g['acts'], 'certainty': 70, 'net_action': sp['net_action'],
                  'net_text': sp['net_text'], 'ckpt': sp['ckpt'], 'engine': 'test', 'agrees': True})
    assert s.next_spot('ann') is None and s.next_spot('bob')['id'] == sp['id']
    assert s.tally(sp['id']) == {g['t']: {'n': 1, 'certainty': 70}}
    rows = s.export('answers')
    assert len(rows) == 1 and rows[0]['user'] == 'ann' and rows[0]['certainty'] == 70
    rep = rows[0]['spot']
    g2 = core.replay(rep['seed'], core.unpack_actions(rep['actions']), rep['spec'])
    assert [int(o['a']) for o in json.loads(g2.export_state())['decision']['options']] == \
        [o['a'] for o in rep['options']]
    assert s.counts('ann')['mine'] == {'answers': 1, 'agree': 1}


def test_the_served_checkpoints_spots_come_first(tmp_path):
    s = Store(str(tmp_path / 'f.db'))
    a = spot_from(to_real_choice(9))
    b = dict(spot_from(to_real_choice(21)), ckpt='newer', id='b' * 16)
    s.add_spot(a)
    s.add_spot(b)
    assert s.next_spot('ann', prefer_ckpt='newer')['id'] == b['id']
    assert s.next_spot('ann', prefer_ckpt=a['ckpt'])['id'] == a['id']


def test_spots_of_a_game_in_play_stay_out_of_the_quiz(tmp_path):
    s = Store(str(tmp_path / 'f.db'))
    tr = to_real_choice(13)
    s.save_game({'id': 'g1', 'kind': 'human', 'seed': tr.seed, 'spec': tr.spec, 'actions': '', 'over': False})
    s.add_spot(spot_from(tr, 'human-game', 'g1'))
    assert s.next_spot('ann') is None                          # its bot hand would show
    assert s.next_spot('ann', stale_after=-1) is not None      # an abandoned game's spots come back
    s.save_game({'id': 'g1', 'kind': 'human', 'seed': tr.seed, 'spec': tr.spec, 'actions': '', 'over': True})
    assert s.next_spot('ann') is not None


def test_one_games_spots_in_the_order_they_came_up(tmp_path):
    s = Store(str(tmp_path / 'o.db'))
    tr = to_real_choice(21)
    rng = random.Random(21)
    spots = []
    while len(spots) < 3:
        spots.append(spot_from(tr, 'human-game', 'g1'))
        tr.step(rng.choice(tr.game.legal()))
        while not core.is_real_choice(tr.state.get('decision')):
            tr.step(rng.choice(tr.game.legal()))
    for sp in reversed(spots):                                   # stored newest first: the order is the game's
        s.add_spot(sp)
    s.save_game({'id': 'g1', 'kind': 'human', 'seed': tr.seed, 'spec': tr.spec, 'actions': '', 'over': True,
                 'user': 'ann'})
    s.save_game({'id': 'g2', 'kind': 'bot', 'seed': 1, 'spec': tr.spec, 'actions': '', 'over': True})
    s.add_spot(spot_from(to_real_choice(22), 'bot-game', 'g2'))
    moves = sorted(sp['n_actions'] for sp in spots)
    first = s.next_spot('ann', game='g1')
    assert first['n_actions'] == moves[0] and s.spot_place(first) == (1, 3)
    s.add_answer({'spot_id': first['id'], 'user': 'ann', 'action': 0, 'action_text': 'x', 'action_group': [0],
                  'certainty': 50})
    second = s.next_spot('ann', game='g1')
    assert second['n_actions'] == moves[1] and s.spot_place(second) == (2, 3)
    assert s.next_spot('ann', exclude=[second['id']], game='g1')['n_actions'] == moves[2]
    assert s.next_spot('ann', game='nope') is None
    gs = s.spot_games('ann')
    assert [g['id'] for g in gs][0] == 'g1' and {g['id'] for g in gs} == {'g1', 'g2'}     # ann's own game first
    assert (gs[0]['spots'], gs[0]['answered'], gs[0]['player']) == (3, 1, 'ann')
    assert s.spot_games('bob')[0]['answered'] == 0


def test_rebuild_and_import(tmp_path):
    from collect import import_spots, rebuild
    a = Store(str(tmp_path / 'a.db'))
    sp = spot_from(to_real_choice(17))
    a.add_spot(sp)
    _, view = rebuild(a.spot(sp['id']))
    assert view['decision']['options'] == sp['view']['decision']['options']
    bad = dict(a.spot(sp['id']))
    bad['options'] = bad['options'][:-1]
    with pytest.raises(ValueError):
        rebuild(bad)
    a.close()
    b = Store(str(tmp_path / 'b.db'))
    r = import_spots(str(tmp_path / 'a.db'), b, {'top_share': 1.01})       # every spot passes
    assert r == {'seen': 1, 'kept': 1, 'new': 1, 'failed': 0} and b.spot(sp['id']) is not None


def test_collect_plays_and_stores_bot_games(tmp_path, monkeypatch):
    from collect import collect
    moves = []
    bot_move = core.bot_move
    monkeypatch.setattr(core, 'bot_move', lambda d, st: moves.append(bot_move(d, st)) or moves[-1])
    s = Store(str(tmp_path / 'c.db'))
    r = collect(net(), s, games=1, sims=8, seed=3, concurrency=1, engine='test')
    assert r['games'] == 1 and r['new'] == r['spots'] > 0     # a uniform network is unsure everywhere
    g = s.games('bot')[0]
    assert g['over'] and g['n_actions'] > 0
    assert 0 < len(moves) <= g['n_actions']                    # every searched move goes through the bot's rule
    sp = s.export('spots')[0]
    assert sp['source'] == 'bot-game' and sp['game_id'] == g['id']


# ------------------------------------------------------------------------------------------------ the API

@pytest.fixture
def client(tmp_path):
    from server import Ctx, create_app
    ctx = Ctx(net(), Store(str(tmp_path / 's.db')), 'test', default_sims=8, cards={'Island': {'text': ''}})
    app = create_app(ctx)
    app.testing = True
    return app.test_client(), ctx


def wait_turn(c, gid, limit=60.0):
    t0 = time.time()
    while True:
        v = c.get(f'/api/game/{gid}').get_json()
        if v['over'] or (v['your_turn'] and not v['thinking']):
            return v
        assert time.time() - t0 < limit, 'the bot did not hand the game back'
        time.sleep(0.05)


def test_play_api(client, monkeypatch):
    c, ctx = client
    bot = []
    bot_move = core.bot_move
    monkeypatch.setattr(core, 'bot_move', lambda d, st: bot.append(d['player']) or bot_move(d, st))
    v = c.post('/api/game/new', json={'seat': 1, 'sims': 8, 'user': ' ann ',
                                      'settings': {'auto_pass': True, 'auto_mana': True}}).get_json()
    gid = v['id']
    assert v['me'] == 1 and v['user'] == 'ann'
    rng = random.Random(0)
    for _ in range(25):
        v = wait_turn(c, gid)
        if v['over']:
            break
        assert 'hand' not in v['players'][0] and 'options' in v['decision']
        opts = v['decision']['options']
        if _ == 2:
            h = c.post(f'/api/game/{gid}/hint', json={'sims': 8}).get_json()
            assert {g['a'] for g in h['groups']} <= {o['a'] for o in opts}
        r = c.post(f'/api/game/{gid}/move', json={'a': rng.choice(opts)['a']})
        assert r.status_code == 200, r.get_json()
    v = wait_turn(c, gid)
    if not v['over']:
        assert c.post(f'/api/game/{gid}/move', json={'a': 9999}).status_code == 409
    row = ctx.store.game(gid)
    assert row['user'] == 'ann' and row['n_actions'] == v['n_actions']
    # a restart: the game comes back from the database, replayed
    ctx.games.clear()
    assert c.get(f'/api/game/{gid}').get_json()['n_actions'] == v['n_actions']
    assert c.get('/api/game/nope').status_code == 404
    assert c.get('/api/games?user=ann').get_json()[0]['id'] == gid
    assert bot and set(bot) == {0}                              # the bot's searched moves only (the person is seat 1)



def test_two_people_play_each_other(client):
    """A game of two people: each seat has its own link (key), sees only its own hand and options, moves only at its own
    decisions and keeps its own settings; nobody gets in without a key; the game comes back from the database with
    both seats and adds no quiz spots."""
    c, ctx = client
    v = c.post('/api/game/new', json={'seat': 0, 'opponent': 'person', 'user': 'ann',
                                      'settings': {'auto_pass': True}}).get_json()
    gid, keys = v['id'], {0: v['key'], 1: v['invite']}
    assert v['me'] == 0 and v['vs'] == 'person' and v['opponent'] == {'user': None, 'joined': False}
    assert keys[0] != keys[1]
    assert c.get(f'/api/game/{gid}').status_code == 403                       # no key
    assert c.get(f'/api/game/{gid}?key=nope').status_code == 403
    assert c.post(f'/api/game/{gid}/move', json={'a': 0}).status_code == 403
    b = c.get(f'/api/game/{gid}?key={keys[1]}&user=bob').get_json()          # the friend opens their link
    assert b['me'] == 1 and b['user'] == 'bob' and b['opponent']['user'] == 'ann' and 'invite' not in b and 'key' not in b
    a = c.get(f'/api/game/{gid}?key={keys[0]}').get_json()
    assert a['opponent'] == {'user': 'bob', 'joined': True} and 'invite' not in a
    # the friend's settings are their own
    c.post(f'/api/game/{gid}/settings', json={'key': keys[1], 'settings': {'auto_pass': False, 'stops': ['my:end']}})
    assert c.get(f'/api/game/{gid}?key={keys[0]}').get_json()['settings']['auto_pass'] is True
    assert c.get(f'/api/game/{gid}?key={keys[1]}').get_json()['settings']['stops'] == ['my:end']
    rng = random.Random(3)
    moved = {0: 0, 1: 0}
    t0 = time.time()
    while sum(moved.values()) < 40:
        views = {s: c.get(f'/api/game/{gid}?key={keys[s]}').get_json() for s in (0, 1)}
        if views[0]['over']:
            break
        for s, w in views.items():
            assert 'hand' not in w['players'][1 - s] and isinstance(w['players'][s].get('hand'), list)
        if views[0]['thinking']:
            assert time.time() - t0 < 60, 'the game did not come back to a person'
            time.sleep(0.05)
            continue
        s = views[0]['decision']['player']
        assert views[s]['your_turn'] and not views[1 - s]['your_turn'] and 'options' not in views[1 - s]['decision']
        o = rng.choice(views[s]['decision']['options'])['a']
        assert c.post(f'/api/game/{gid}/move', json={'key': keys[1 - s], 'a': o}).status_code == 409   # not theirs
        r = c.post(f'/api/game/{gid}/move?key={keys[s]}', json={'a': o})
        assert r.status_code == 200, r.get_json()
        moved[s] += 1
    assert moved[0] and moved[1], moved
    while c.get(f'/api/game/{gid}?key={keys[0]}').get_json()['thinking']:   # (the game plays on after a move)
        assert time.time() - t0 < 60
        time.sleep(0.05)
    row = ctx.store.game(gid)
    assert row['kind'] == 'pvp' and row['user'] == 'ann' and row['human_seat'] == 0
    ctx.games.clear()                                                         # a restart: back from the database
    w = c.get(f'/api/game/{gid}?key={keys[1]}').get_json()
    assert w['me'] == 1 and w['user'] == 'bob' and w['n_actions'] == row['n_actions'] and w['settings']['stops'] == ['my:end']
    assert c.get(f'/api/game/{gid}').status_code == 403
    assert not ctx.store._q('SELECT id FROM spots WHERE game_id=?', (gid,))   # no bot: no quiz spots
    assert gid not in [g['id'] for g in c.get('/api/games').get_json()]       # resumed by its links, not the list
    assert c.post('/api/game/new', json={'opponent': 'cat'}).status_code == 400


def test_quiz_api(client):
    c, ctx = client
    sp = spot_from(to_real_choice(21), n=ctx.net)
    ctx.store.add_spot(sp)
    r = c.get('/api/quiz/next?user=ann').get_json()
    q = r['spot']
    assert q['id'] == sp['id'] and r['counts']['spots'] == 1
    assert 'stats' not in q and 'groups' not in q and 'net_action' not in json.dumps(q)       # no hint
    labels = [ch['t'] for ch in q['choices']]
    assert len(labels) == len(set(labels)) == sp['choices']
    a = q['choices'][-1]['a']
    assert c.post('/api/quiz/answer', json={'spot_id': sp['id'], 'user': 'ann', 'a': a, 'certainty': 55}).status_code == 400
    assert c.post('/api/quiz/answer', json={'spot_id': sp['id'], 'user': 'ann', 'a': -5, 'certainty': 70}).status_code == 400
    assert c.post('/api/quiz/answer', json={'spot_id': 'x', 'user': 'ann', 'a': a, 'certainty': 70}).status_code == 404
    rv = c.post('/api/quiz/answer', json={'spot_id': sp['id'], 'user': 'ann', 'a': a, 'certainty': CERTAINTIES[-1],
                                          'comment': 'why not'}).get_json()
    assert rv['yours'] == q['choices'][-1]['t'] and rv['network'] in labels and len(rv['groups']) == sp['choices']
    assert rv['answers'] == {rv['yours']: {'n': 1, 'certainty': 100}}
    assert c.get('/api/quiz/next?user=ann').get_json()['spot'] is None
    hist = c.get('/api/quiz/history?user=ann').get_json()
    assert len(hist) == 1 and hist[0]['comment'] == 'why not'
    lines = c.get('/api/export/answers.jsonl').get_data(as_text=True).strip().split('\n')
    row = json.loads(lines[0])
    assert row['spot']['seed'] == sp['seed'] and row['spot']['actions'] == sp['actions'] and row['certainty'] == 100
    assert c.get('/api/export/nothing.jsonl').status_code == 404


def test_quiz_api_one_game_in_order(client):
    c, ctx = client
    tr = to_real_choice(23)
    ctx.store.save_game({'id': 'g9', 'kind': 'bot', 'seed': tr.seed, 'spec': tr.spec, 'actions': '', 'over': True})
    ctx.store.add_spot(spot_from(tr, 'bot-game', 'g9'))
    gs = c.get('/api/quiz/games?user=ann').get_json()
    assert [(g['id'], g['spots'], g['answered']) for g in gs] == [('g9', 1, 0)]
    r = c.get('/api/quiz/next?user=ann&game=g9').get_json()
    assert r['game'] == 'g9' and r['spot']['game_id'] == 'g9' and r['spot']['place'] == [1, 1]
    assert r['spot']['n_actions'] == len(tr.actions)
    assert c.get('/api/quiz/next?user=ann&game=other').get_json()['spot'] is None


def test_the_token_guards_the_api(client):
    c, ctx = client
    ctx.token = 's3cret'
    assert c.get('/api/status').status_code == 401
    assert c.get('/api/status', headers={'X-Fish-Token': 's3cret'}).status_code == 200
    assert c.get('/api/status?token=s3cret').status_code == 200
    assert c.get('/').status_code == 200                       # the page itself (it asks for the token)


def test_admin_actions_only_on_an_unhosted_server(client):
    c, ctx = client
    assert c.get('/api/status').get_json()['allow_collect'] is True
    ctx.admin = False
    assert c.get('/api/status').get_json()['allow_collect'] is False
    assert c.post('/api/collect', json={'games': 1}).status_code == 403
    assert c.post('/api/admin/reload', json={}).status_code == 403


def test_a_game_of_another_engine_is_not_resumed(client):
    c, ctx = client
    gid = c.post('/api/game/new', json={'seat': 0, 'sims': 8}).get_json()['id']
    wait_turn(c, gid)
    assert c.get('/api/games').get_json()[0]['resumable'] is True
    ctx.games.clear()
    ctx.engine = 'another'
    r = c.get(f'/api/game/{gid}')
    assert r.status_code == 410 and 'engine' in r.get_json()['error']
    assert c.get('/api/games').get_json()[0]['resumable'] is False


def test_the_runs_checkpoint(tmp_path):
    from server import pick_checkpoint
    md = tmp_path / 'models'
    md.mkdir()
    for i, age in ((3, 600), (4, 300), (5, 5)):           # iter 5 is still being written
        f = md / f'iter_{i:04d}.pt'
        f.write_bytes(b'x')
        t = time.time() - age
        os.utime(f, (t, t))
    (md / 'best.pt').write_bytes(b'x')
    assert pick_checkpoint(str(tmp_path)).endswith('iter_0004.pt')
    assert pick_checkpoint(str(tmp_path), 'best').endswith('best.pt')
    with pytest.raises(ValueError):
        pick_checkpoint(str(tmp_path), 'worst')


def test_card_pictures_and_the_page(tmp_path):
    from server import Ctx, create_app
    cards = C.Cards(images=str(tmp_path / 'img'))
    (tmp_path / 'img' / 'small').mkdir(parents=True)
    (tmp_path / 'img' / 'small' / (cards.ids['Island'][0] + '.jpg')).write_bytes(b'\xff\xd8jpg')
    ctx = Ctx(net(), Store(str(tmp_path / 's.db')), 'test', default_sims=8, cards=cards, token='t')
    c = create_app(ctx).test_client()
    r = c.get('/card_img/small/Island')                      # no token needed: an <img> sends none
    assert r.status_code == 200 and r.mimetype == 'image/jpeg' and r.data == b'\xff\xd8jpg'
    assert c.get('/card_img/small/Portent').status_code == 404
    assert c.get('/card_img/huge/Island').status_code == 404
    t = c.get('/api/cards', headers={'X-Fish-Token': 't'}).get_json()
    assert t['Island']['img'] is True and t['Portent']['img'] is False
    page = c.get('/').get_data(as_text=True)
    assert re.search(r'/static/app\.js\?v=\d+"', page) and re.search(r'/static/names\.js\?v=\d+"', page) \
        and re.search(r'/static/style\.css\?v=\d+"', page)


def test_quiz_only_server(client):
    c, ctx = client
    ctx.allow_play = False
    assert c.post('/api/game/new', json={}).status_code == 403
    st = c.get('/api/status').get_json()
    assert st['allow_play'] is False and st['ckpt'] == 'uniform'


def test_yielding_until_a_spell_and_to_stops(client):
    """'Pass until a spell is cast' passes the person's priority until a spell not on the stack when they yielded is on
    it, or the turn ends; a stop they yield to passes that step while no spell is on the stack."""
    c, ctx = client
    gid = c.post('/api/game/new', json={'seat': 0, 'sims': 8, 'settings': {'auto_pass': False}}).get_json()['id']
    rng = random.Random(1)
    stops = c.post(f'/api/game/{gid}/settings', json={'settings': {'stops': ['my:upkeep', 'their:end', 'my:upkeep']}})
    assert stops.get_json()['settings']['stops'] == ['my:upkeep', 'their:end']
    yields = 0
    for _ in range(150):
        v = wait_turn(c, gid)
        if v['over']:
            break
        d = v['decision']
        spells = {x['id'] for x in v['stack'] if x['spell']}
        side = 'my' if v['active'] == v['me'] else 'their'
        if d['kind'] == 'Priority':
            assert spells or f'{side}:{v["step"]}' not in ('my:upkeep', 'their:end'), 'a yielded stop stopped'
        if d['kind'] == 'Priority' and yields < 3 and rng.random() < 0.3:
            before = (v['turn'], v['active'], spells)
            yields += 1
            v = c.post(f'/api/game/{gid}/settings', json={'settings': {'yield': True}}).get_json()
            v = wait_turn(c, gid)
            if v['over']:
                break
            now = {x['id'] for x in v['stack'] if x['spell']}
            assert (v['decision']['kind'] != 'Priority' or now - before[2]
                    or v['turn'] != before[0]), 'the yield stopped early'
            if v['turn'] != before[0]:
                assert not v['settings'].get('yield'), 'the yield outlived its turn'
            continue
        c.post(f'/api/game/{gid}/move', json={'a': rng.choice(d['options'])['a']})
    assert yields
    assert c.post(f'/api/game/{gid}/settings', json={'settings': {'yield': False}}).get_json()['settings']['yield'] is None


@pytest.mark.skipif(not shutil.which('node'), reason='node runs the page\'s name search (static/names.js)')
def test_naming_a_card_search():
    # Predict's name-a-card box: the name starting with the text first, then a word of it, then anywhere; case and
    # accents ignored ("d" shows Dandan, "DANDAN" too); the order inside a rank is the options' own
    names = ['Brainstorm', 'Island', 'Accumulated Knowledge', 'Dance of the Skywise', 'Dand\u00e2n', 'Diminishing Returns',
             'Halimar Depths', 'Mind Bend', 'Predict', 'Svyelunite Temple', 'Temple of Epiphany']
    js = os.path.join(ROOT, 'tools', 'fish_play', 'static', 'names.js')
    prog = ('const N = require(process.argv[1]); const names = JSON.parse(process.argv[2]);'
            'const out = {}; for (const q of JSON.parse(process.argv[3])) out[q] = N.filterNames(q, names, x => x);'
            'process.stdout.write(JSON.stringify(out));')
    qs = ['d', 'DANDAN', 'dand\u00e2n', '  te', 'temple', 'ict', '', 'zzz']
    r = subprocess.run(['node', '-e', prog, js, json.dumps(names), json.dumps(qs)], capture_output=True, check=True)
    got = json.loads(r.stdout.decode('utf-8'))
    assert got['d'] == ['Dance of the Skywise', 'Dand\u00e2n', 'Diminishing Returns', 'Halimar Depths',
                        'Island', 'Accumulated Knowledge', 'Mind Bend', 'Predict']
    assert got['DANDAN'] == got['dand\u00e2n'] == ['Dand\u00e2n']
    assert got['  te'] == ['Temple of Epiphany', 'Svyelunite Temple', 'Accumulated Knowledge']
    assert got['temple'] == ['Temple of Epiphany', 'Svyelunite Temple']
    assert got['ict'] == ['Predict']
    assert got[''] == names and got['zzz'] == []



@pytest.mark.skipif(not shutil.which('node'), reason='node runs the page\'s text helpers (static/names.js)')
def test_turns_are_shown_by_round():
    # both players have turn 1, then both turn 2: the engine's turns 1 and 2 are round 1, 3 and 4 round 2
    js = os.path.join(ROOT, 'tools', 'fish_play', 'static', 'names.js')
    prog = ('const N = require(process.argv[1]);'
            'process.stdout.write(JSON.stringify({r: [0, 1, 2, 3, 4, 59, 60].map(N.roundOf),'
            ' l: ["turn 5: P0", "turn 6: P1", "P0 draws a card", "turn 12: P1 x"].map(b => N.turnLine(b, ["You", "Bot"]))}));')
    got = json.loads(subprocess.run(['node', '-e', prog, js], capture_output=True, check=True).stdout)
    assert got['r'] == [0, 1, 1, 2, 2, 30, 30]
    assert got['l'] == ['Turn 3 - You', 'Turn 3 - Bot', 'P0 draws a card', 'Turn 6 - Bot x']


@pytest.mark.skipif(not shutil.which('node'), reason="node runs the page's log rows (static/names.js)")
def test_the_log_reads_as_a_game():
    # a zone move another line tells is dropped, a spell leaving the stack resolves (or was countered), other moves
    # are worded, a cast takes its target, a run of one seat's mana abilities is one row
    js = os.path.join(ROOT, 'tools', 'fish_play', 'static', 'names.js')
    lines = ['T5 Untap turn 5: P0', 'T5 Main1 Island Hand -> Battlefield', 'T5 Main1 P0 plays Island',
             'T5 Main1 Metamorphose Hand -> Stack', 'T5 Main1 P0 casts Metamorphose (Hand)', 'T5 Main1 target Izzet Boilerworks#45',
             'T5 Main1 P0 activates a mana ability of Island', 'T5 Main1 P0 activates a mana ability of Island',
             'T5 Main1 Izzet Boilerworks Battlefield -> Library', 'T5 Main1 Metamorphose Stack -> Graveyard',
             'T6 Untap turn 6: P1', 'T6 Main1 trigger of Izzet Boilerworks goes on the stack',
             'T6 Main1 P1 returns Svyelunite Temple to its owner\'s hand', 'T6 Main1 Svyelunite Temple Battlefield -> Hand',
             'T6 Main1 P0 casts Memory Lapse (Hand)', 'T6 Main1 counters Dandân', 'T6 Main1 Dandân Stack -> Graveyard',
             'T6 Main1 P1 activates a mana ability of Island', 'T6 Main1 P0 activates a mana ability of Island',
             'T7 Draw P0 names a card no card of the game is', 'T8 Main1 Dandân Stack -> Battlefield']
    prog = ('const N = require(process.argv[1]);'
            'process.stdout.write(JSON.stringify({rows: N.logRows(JSON.parse(process.argv[2])), s: ["Main1", "BeginCombat", "Upkeep"].map(N.stepWord)}));')
    got = json.loads(subprocess.run(['node', '-e', prog, js, json.dumps(lines)], capture_output=True, check=True).stdout)
    assert [(r['turn'], r['who'], r['text']) for r in got['rows']] == [
        (True, 0, 'turn 5: P0'), (False, 0, 'P0 plays Island'), (False, 0, 'P0 casts Metamorphose → Izzet Boilerworks#45'),
        (False, 0, 'P0 taps Island, Island for mana'), (False, None, 'Izzet Boilerworks: battlefield → library'),
        (False, None, 'Metamorphose resolves'),
        (True, 1, 'turn 6: P1'), (False, None, 'Izzet Boilerworks triggers'),
        (False, 1, "P1 returns Svyelunite Temple to its owner's hand"),
        (False, 0, 'P0 casts Memory Lapse'), (False, None, 'counters Dandân'),
        (False, 1, 'P1 taps Island for mana'), (False, 0, 'P0 taps Island for mana'),
        (False, 0, 'P0 names a card not in this game'), (False, None, 'Dandân resolves and enters the battlefield')]
    assert got['rows'][2]['step'] == 'Main1'
    assert got['s'] == ['Main 1', 'Begin combat', 'Upkeep']


# ------------------------------------------------------------------------------------------------ who's winning?

def decisive_bot_game(store, engine='test'):
    """A finished, decided random game stored as a bot game -> (row, tracker)."""
    for seed in range(1, 60):
        tr = random_tracker(seed)
        r = [float(x) for x in tr.game.result()]
        if r[0] != r[1]:
            g = {'id': f'bot-{seed:04d}', 'kind': 'bot', 'seed': seed, 'spec': core.FISH_SPEC, 'engine': engine,
                 'ckpt': 'uniform', 'sims': 8, 'actions': core.pack_actions(tr.actions), 'n_actions': len(tr.actions),
                 'over': True, 'result': r}
            store.save_game(g)
            return store.game(g['id']), tr
    raise AssertionError('no decided random game')


def test_who_positions_show_both_hands(tmp_path):
    g, tr = decisive_bot_game(Store(str(tmp_path / 'w.db')))
    acts = core.unpack_actions(g['actions'])
    ns = who.position_moves(g['seed'], g['spec'], acts)
    assert ns == sorted(set(ns)) and 1 <= len(ns) <= len(who.FRACTIONS)
    assert ns[0] >= int(len(acts) * who.FRACTIONS[0])
    for n in ns:
        t = who.replay_to(g, n)
        assert t.state['turn'] >= 2 and core.is_real_choice(t.state['decision'])
        v = who.both_view(t.state)
        for p in (0, 1):
            assert [c['name'] for c in v['players'][p]['hand']] == [c['name'] for c in t.state['players'][p]['hand']]
        assert v['both'] and 'options' not in v['decision'] and v['log'] == []
        pos = [k['pos'] for k in v['library_known']]
        assert pos == sorted(set(pos))
    assert who.winner(g) in (0, 1) and who.winner({'result': '[0.5, 0.5]'}) is None


def test_who_network_numbers_and_score():
    tr = to_real_choice(5)
    nums = who.network_numbers(net(), tr.game, sims=8)
    for k in ('value', 'search'):
        assert len(nums[k]) == 2 and abs(sum(nums[k]) - 1) < 1e-6
    assert nums['sims'] == 8 and nums['mover'] == tr.game.to_move
    assert who.person_p1(0, 90) == 0.9 and abs(who.person_p1(1, 70) - 0.3) < 1e-9 and who.person_p1(1, 50) == 0.5
    rows = [{'person': 0.9, 'value': 0.6, 'search': 0.2, 'result': 1.0},
            {'person': 0.5, 'value': 0.4, 'search': 0.3, 'result': 0.0}]
    sc = who.score(rows)
    assert sc['n'] == 2 and sc['right'] == {'person': 1.5, 'value': 2.0, 'search': 1.0}
    assert abs(sc['brier']['person'] - (0.01 + 0.25) / 2) < 1e-9 and abs(sc['brier']['search'] - (0.64 + 0.09) / 2) < 1e-9
    assert who.score([]) == {'n': 0}


def test_who_api(client):
    c, ctx = client
    g, _ = decisive_bot_game(ctx.store)
    ctx.store.save_game({**g, 'id': 'bot-draw', 'result': [0.5, 0.5]})           # a draw has no positions
    ctx.store.save_game({**g, 'id': 'bot-other', 'engine': 'other'})            # nor a game of another engine
    r = c.get('/api/who/next?user=ann').get_json()
    p = r['position']
    assert p['game_id'] == g['id'] and r['score'] == {'n': 0} and 'hand' in p['view']['players'][1]
    assert c.post('/api/who/answer', json={'id': p['id'], 'user': 'ann', 'pick': 2, 'certainty': 70}).status_code == 400
    assert c.post('/api/who/answer', json={'id': p['id'], 'user': 'ann', 'pick': 0, 'certainty': 65}).status_code == 400
    assert c.post('/api/who/answer', json={'id': 'bot-draw:5', 'user': 'ann', 'pick': 0, 'certainty': 70}).status_code == 404
    assert c.post('/api/who/answer', json={'id': f'{g["id"]}:0', 'user': 'ann', 'pick': 0, 'certainty': 70}).status_code == 404
    a = c.post('/api/who/answer', json={'id': p['id'], 'user': 'ann', 'pick': 0, 'certainty': 70}).get_json()
    assert a['winner'] == who.winner(g) and a['score']['n'] == 1 and len(a['network']['search']) == 2
    assert ctx.store.who_net(p['id'], ctx.net.name) == a['network']                # searched once per checkpoint
    row = ctx.store.who_answers('ann')[0]
    assert row['person'] == 0.7 and row['result'] == (1.0 if a['winner'] == 0 else 0.0)
    n = len(ctx.who.of(g))
    for _ in range(n - 1):
        q = c.get('/api/who/next?user=ann').get_json()['position']
        assert q['id'] != p['id']
        c.post('/api/who/answer', json={'id': q['id'], 'user': 'ann', 'pick': 1, 'certainty': 100})
    end = c.get('/api/who/next?user=ann').get_json()
    assert end['position'] is None and end['score']['n'] == n and end['games'] == 1
    assert c.get('/api/who/next?user=bob').get_json()['position'] is not None   # each person has their own
    lines = c.get('/api/export/who.jsonl').get_data(as_text=True).strip().split('\n')
    assert len(lines) == n and json.loads(lines[0])['user'] == 'ann'



def _fake_ckpt(path, val, it, layout='a'):
    import torch
    torch.save({'config': {'arch': layout}, 'state': {'w': torch.full((2,), float(val)), 'n': torch.tensor(it)},
                'extra': {'iter': it}}, path)


def test_averaged_checkpoint(tmp_path):
    pytest.importorskip('torch')
    import torch
    from averaging import average_checkpoints, recent_checkpoints
    from server import averaged_k, copy_best, is_averaged, pick_arg, pick_checkpoint
    run = tmp_path / 'run'
    (run / 'models').mkdir(parents=True)
    for i, v in ((1, 0), (2, 2), (3, 4), (4, 9)):
        f = run / 'models' / f'iter_{i:04d}.pt'
        _fake_ckpt(f, v, i)
        t = time.time() - 600 + i
        os.utime(f, (t, t))
    (run / 'config.json').write_text('{}')
    assert [os.path.basename(p) for p in recent_checkpoints(str(run), 3)] == ['iter_0002.pt', 'iter_0003.pt', 'iter_0004.pt']
    dst, cfg, name = copy_best(str(run), str(tmp_path / 'data'), 'averaged:3')
    assert name == 'run_avg3_iter_0004'
    d = torch.load(dst, weights_only=False)
    assert d['state']['w'].tolist() == [5.0, 5.0]          # mean of 2, 4, 9
    assert int(d['state']['n']) == 4 and d['extra']['averaged'] == [2, 3, 4]
    assert averaged_k('averaged') == 5 and is_averaged('averaged:2') and not is_averaged('latest')
    for bad in ('averaged:1', 'averaged:x', 'worst'):
        with pytest.raises(Exception):
            pick_arg(bad)
    assert pick_arg('averaged:4') == 'averaged:4'
    with pytest.raises(ValueError):
        pick_checkpoint(str(run), 'averaged')
    _fake_ckpt(run / 'models' / 'other.pt', 1, 9, layout='b')
    with pytest.raises(ValueError):
        average_checkpoints([str(run / 'models' / 'iter_0004.pt'), str(run / 'models' / 'other.pt')], str(tmp_path / 'x.pt'))
    with pytest.raises(ValueError):
        average_checkpoints([], str(tmp_path / 'x.pt'))
    (run / 'models' / 'iter_0004.pt').unlink()
    for i in (1, 2, 3):
        (run / 'models' / f'iter_{i:04d}.pt').unlink()
    with pytest.raises(FileNotFoundError):
        recent_checkpoints(str(run))
