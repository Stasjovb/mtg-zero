"""The deck evaluator by its content (docs/ENGINE.md 279, zero-core docs/az.md 85): an EoE spec's deck choice names its
evaluator's export by a path on this machine (`"evaluator": "<file>"`, docs/ENGINE.md 112.2); a farm worker gets the
same spec with the path replaced by the file's content address (`"evaluator": "sha256:<hex>"`) and the file's bytes in
its network's reference set, which the engine resolves from the process's asset store (engine/src/az/sealed/scorer.rs
`load`). The two specs play the same games bit for bit: the scorer is the same bytes either way (tools/farm_compat.py's
EoE leg checks it).

* `farm_spec` - zero-core's `spec_assets` hook for `mtg_eoe`: (the farm spec, {sha256: the file}).
* `register_evaluators(run)` - every version of a run's rolling retrain (`<run>/evaluators/v*.json`) and the file the
  run's spec names, put into this process's engine store: what a process needs before it replays a farm record of the
  run (the retrain's records source, gamedb).
"""
import hashlib
import json
import os

ADDRESS = 'sha256:'


def _sha(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for b in iter(lambda: f.read(1 << 20), b''):
            h.update(b)
    return h.hexdigest()


def is_address(s):
    return isinstance(s, str) and s.startswith(ADDRESS) and len(s) == len(ADDRESS) + 64 and \
        all(c in '0123456789abcdef' for c in s[len(ADDRESS):])


def farm_spec(spec):
    """An `mtg_eoe` spec (JSON text) -> (the spec a farm worker plays, {sha256: local file}): a deck choice by an
    evaluator named by a path gets its content address (and `evaluator_sha`, checked against the file when the spec
    pins one); any other spec is itself with no asset. A spec already naming an address has no file here to ship: an
    error (the trainer's specs name files)."""
    sp = json.loads(spec) if spec else {}
    dc = (sp.get('sealed') or {}).get('deck_choice') if isinstance(sp, dict) else None
    if not isinstance(dc, dict) or dc.get('by') != 'evaluator':
        return spec, {}
    path = dc.get('evaluator')
    if is_address(path):
        raise ValueError(f'the spec names its deck evaluator by its content address {path}: the trainer has no file to '
                         f'ship to the farm - name the export\'s file (docs/ENGINE.md 279)')
    if not isinstance(path, str) or not os.path.isfile(path):
        raise ValueError(f'the spec\'s deck evaluator {path!r} is not a file here')
    sha = _sha(path)
    if dc.get('evaluator_sha') not in (None, sha):
        raise ValueError(f'the spec\'s deck evaluator {path} has sha256 {sha}, not the spec\'s {dc["evaluator_sha"]}')
    sp['sealed']['deck_choice'] = dict(dc, evaluator=ADDRESS + sha, evaluator_sha=sha)
    return json.dumps(sp), {sha: path}


def register_files(paths):
    """Put each file into this process's engine store -> their sha256s (sorted, unique)."""
    from mtgz import _engine as E
    out = set()
    for p in paths:
        with open(p, 'rb') as f:
            out.add(E.asset_put(f.read()))
    return sorted(out)


def register_evaluators(run):
    """Every deck evaluator of the run - its versions `<run>/evaluators/v*.json` and the file its spec names - put into
    this process's engine store -> their sha256s (module docs)."""
    from .rolling import deck_choice_of, versions
    paths = [p for _, p in versions(run)]
    cfg = os.path.join(run, 'config.json')
    if os.path.exists(cfg):
        with open(cfg, encoding='utf-8') as f:
            dc = deck_choice_of(json.load(f).get('spec') or '{}')
        if dc is not None and not is_address(dc.get('evaluator')) and os.path.isfile(dc.get('evaluator') or ''):
            paths.append(dc['evaluator'])
    return register_files(paths)
