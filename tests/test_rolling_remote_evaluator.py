"""rolling.local_spec_line: a remote evaluation's spec line names its machine's evaluator path; the snapshot points it
at the run's own version of the same sha256 (exact), or fails loudly (docs/ENGINE.md 278)."""
import json
import os

import pytest

from mtgz.sealed import rolling as R
from mtgz.sealed import scorer as S


def _line(path, sha, spec='abc'):
    return json.dumps({'sealed': {'set': 'eoe', 'deck_choice': {'by': 'evaluator', 'k': 32, 'evaluator': path,
                                                                'evaluator_sha': sha}}, 'spec': spec, 'v': 2},
                      separators=(',', ':')) + '\n'


def _run(tmp_path, body=b'{"w": [1, 2, 3]}'):
    os.makedirs(R.edir(str(tmp_path)))
    p = os.path.join(R.edir(str(tmp_path)), 'v0078.json')
    with open(p, 'wb') as f:
        f.write(body)
    return str(tmp_path), p.replace(os.sep, '/'), S.sha256_file(p)


def test_a_remote_path_becomes_the_runs_version_of_the_same_sha(tmp_path):
    run, local, sha = _run(tmp_path)
    out = json.loads(R.local_spec_line(run, _line('/Users/someone/remote/v0078.json', sha), {}))
    assert out['sealed']['deck_choice']['evaluator'] == local
    assert out['sealed']['deck_choice']['evaluator_sha'] == sha and out['spec'] == 'abc'


def test_a_local_path_and_a_spec_without_an_evaluator_are_unchanged(tmp_path):
    run, local, sha = _run(tmp_path)
    line = _line(local, sha)
    assert R.local_spec_line(run, line, {}) is line
    plain = json.dumps({'sealed': {'set': 'eoe'}, 'spec': 'x', 'v': 2}) + '\n'
    assert R.local_spec_line(run, plain, {}) is plain


def test_no_version_with_the_sha_fails_loudly(tmp_path):
    run, _, _ = _run(tmp_path)
    with pytest.raises(ValueError, match='no version'):
        R.local_spec_line(run, _line('/Users/someone/remote/v0078.json', '0' * 64), {})
    line = json.loads(_line('/Users/someone/remote/v0078.json', 'x'))
    del line['sealed']['deck_choice']['evaluator_sha']
    with pytest.raises(ValueError, match='no evaluator_sha'):
        R.local_spec_line(run, json.dumps(line) + '\n', {})
