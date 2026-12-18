"""tools/fish_play/export_training.py: quiz answers -> policy-target rows (no engine needed)."""
import json
import os
import sys

import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tools', 'fish_play'))
import export_training as X  # noqa: E402
from store import Store  # noqa: E402

GROUPS = [{'t': 'Cast A', 'acts': [3, 4], 'n': 60, 'q': 0.5}, {'t': 'Pass', 'acts': [9], 'n': 30, 'q': 0.4},
          {'t': 'Cast B', 'acts': [7], 'n': 10, 'q': 0.3}]


def spot(sid='s1', groups=GROUPS):
    return {'id': sid, 'source': 'bot-game', 'seed': 5, 'spec': '{}', 'actions': '1,2', 'n_actions': 2, 'seat': 0,
            'engine': 'test', 'ckpt': 'iter_1', 'kind': 'priority', 'view': {}, 'options': [], 'stats': {},
            'groups': groups, 'net_action': 3}


def ans(sid, action, cert, user='ann'):
    return {'spot_id': sid, 'user': user, 'action': action, 'action_text': 'x', 'action_group': [action],
            'certainty': cert}


def test_search_shares():
    s = X.search_shares(GROUPS)
    assert s == {3: 0.6, 9: 0.3, 7: 0.1}
    assert X.search_shares([{'t': 'a', 'acts': [1], 'n': 0}, {'t': 'b', 'acts': [2], 'n': 0}]) == {1: 0.5, 2: 0.5}


def test_answer_dist_pick_certainty_and_group_member():
    d = X.answer_dist(GROUPS, [ans('s1', 4, 70)])           # 4 is a member of the 'Cast A' choice
    assert d[3] == pytest.approx(0.7) and d[9] == pytest.approx(0.15) and d[7] == pytest.approx(0.15)
    d = X.answer_dist(GROUPS, [ans('s1', 3, 100), ans('s1', 9, 100)])   # averaged
    assert d[3] == pytest.approx(0.5) and d[9] == pytest.approx(0.5) and d[7] == pytest.approx(0.0)
    assert X.answer_dist(GROUPS, [ans('s1', 99, 90)]) is None            # not one of the options
    assert sum(X.answer_dist(GROUPS, [ans('s1', 7, 50)]).values()) == pytest.approx(1.0)
    assert X.answer_dist([GROUPS[0]], [ans('s1', 3, 90)]) == {3: 1.0}    # one choice only


def test_training_rows_and_blend(tmp_path):
    st = Store(str(tmp_path / 'f.db'))
    st.add_spot(spot('s1'))
    st.add_spot(spot('s2'))
    st.add_answer(ans('s1', 9, 100))
    st.add_answer(ans('s1', 9, 100, user='bob'))
    st.add_answer(ans('s2', 99, 90))                           # unusable: no row for s2
    rows = X.training_rows(st, weight=0.5)
    assert [r['spot_id'] for r in rows] == ['s1'] and rows[0]['n_answers'] == 2
    t = rows[0]['target']
    assert t[9] == pytest.approx(0.5 * 0.3 + 0.5) and sum(t.values()) == pytest.approx(1.0)
    assert rows[0]['options'] == [3, 9, 7] and rows[0]['seed'] == 5 and rows[0]['seat'] == 0
    assert X.training_rows(st, weight=0.0)[0]['target'] == rows[0]['search']
    assert X.training_rows(st, min_answers=3) == []
    assert [r['spot_id'] for r in X.training_rows(st, user='bob')] == ['s1']
    assert X.training_rows(st, user='nobody') == []


def test_bad_weight_and_cli(tmp_path, capsys):
    st = Store(str(tmp_path / 'f.db'))
    st.add_spot(spot())
    st.add_answer(ans('s1', 3, 90))
    with pytest.raises(ValueError):
        X.training_rows(st, weight=1.5)
    out = tmp_path / 'o.jsonl'
    assert X.main(['--db', str(tmp_path / 'f.db'), '--out', str(out), '--weight', '1']) == 0
    row = json.loads(out.read_text().splitlines()[0])
    assert row['target']['3'] == pytest.approx(0.9) and 'spots' in capsys.readouterr().out
