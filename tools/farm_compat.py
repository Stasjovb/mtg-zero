"""Farm compatibility smoke (docs/ENGINE.md 155; AGENTS.md "Farm compatibility is required"): the release
`mtgz-worker` that zero-farm's PCs run must play and encode exactly as the Python run does. Every gate tier that
covers engine, encoding or search changes runs this (tools/gate.py's `farm-compat` step, after it builds the worker
from the commit under gate), so a change that breaks the worker fails the gate instead of the farm's leases.

    python tools/farm_compat.py --worker <target>/release/mtgz-worker(.exe) [--preset delver-mirror-bo3-dealt]
        [--games 6] [--threads 2] [--sims 24] [--sims-fast 8] [--out DIR] [--set key=JSON ...]

Both checks use the uniform evaluator (exact arithmetic in Rust and Python, no ONNX Runtime) on the preset's
settings - the default is the Delver best-of-three run's self-play preset (dealt decks, chained episodes, layout v7
tails and pointer overrides) - with the farm runs' row shaping (sparse rows and shards, value-only samples,
resignation), made small and deterministic (groups 1, `--games` games in flight, fewer simulations; no root belief:
the uniform evaluator has no auxiliary head, the auxiliary targets are still recorded):

1. **Gate 2, the plumbing** (zero-core tools/worker_parity.py): the native worker's self-play job against zero-core's
   Python remote worker (`remoteplay.Worker`, the run's own driver) from the same seed - every shard array, the
   shards' format meta and the first network batches (dense features, tails, overrides) byte-identical.
2. **Gate 3, records** (zero-core tools/worker_records_gate.py --uniform): the worker's game records replayed by the
   trainer's path (`mtgz._engine.replay_rows`) == the worker's own shards of the same games, bit for bit, with every
   game's decks (`record_setup`) compared by the replay.
3. **Features** (ENGINE.md 195): the worker's `info` announces the protocol feature `rolling` (zero-farm PROTOCOL rev
   15, 10.5) with this build's id: farm runs get rolling self-play leases by default (zero-core `pool_rolling` 'auto',
   docs/az.md 54.7) and their pool refuses a worker without it, so a build that loses the feature fails here first.
4. **The torch worker** (ENGINE.md 244; zero-core tools/torch_worker_gate.py): this checkout's torch worker entry
   (`tools/torch_worker_main.py serve`, the owner's machines' farm worker) plays a job on a small token network of the
   preset's layout on the CPU at float32, and its records, replayed by the trainer's path, must be the trainer's own
   local self-play rows of the same seed, game ids and network, game for game, bit for bit (pi and q at the float16 a
   record keeps) - the same seat, seeds, ids, evaluator and records as the run.

5. **EoE deck choice by the evaluator, shipped as an asset** (ENGINE.md 279; zero-core docs/az.md 87): gates 2 and 3
   again on the EoE preset `eoe-2e-smoke` whose `sealed.deck_choice` picks each seat's deck by a deck evaluator (the
   fixture export engine/tests/data/scorer_set.json), in `--farm-spec` mode: the worker plays the spec as a farm lease
   carries it (the evaluator named by its content address `sha256:<hex>`, the file handed over as `--asset`, checked
   against its sha256 and resolved from the worker's asset store), the Python side plays the run's own spec (the
   evaluator by path) - byte-identical shards and batches, and records that replay to the same rows (decks included).
   `--set` changes the main preset only. A worker of another platform than the trainer's (windows-x64; the Mac's)
   refuses a sealed spec by design (the deck builder's libm, zero-core docs/az.md 62): there check 5 is that both
   gates are refused with exactly that reason.

What this smoke does NOT cover (tools/farm_gates.py, run on a farm run's real config and checkpoint before it
attaches the farm, ENGINE.md 114.8): the run's own network on both sides through ONNX Runtime (zero-onnx/1 or /2:
the export, the runtime pack, the root belief through the auxiliary head), the run's own simulation counts, a
network switch inside a lease, and more games.

Prints one JSON summary, then a last line "farm compat: PASSED ..." or "farm compat: FAILED ..."; exit 0 iff all
five passed.
"""
import argparse
import json
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CORE = os.path.join(ROOT, 'third_party', 'zero-core')
CORE_TOOLS = os.path.join(CORE, 'tools')


def worker_default():
    exe = 'mtgz-worker.exe' if os.name == 'nt' else 'mtgz-worker'
    t = os.environ.get('CARGO_TARGET_DIR') or os.path.join(ROOT, 'target')
    p = os.path.join(t, 'release', exe)
    return p if os.path.exists(p) else None


EOE_PRESET = 'eoe-2e-smoke'
EOE_EVALUATOR = os.path.join(ROOT, 'engine', 'tests', 'data', 'scorer_set.json')


def eoe_settings(a):
    """Check 5's settings (module docs): EOE_PRESET made small as settings() does, its deck evaluator the fixture."""
    cfg = settings(a, EOE_PRESET, [])
    spec = json.loads(cfg['spec'])
    dc = spec['sealed']['deck_choice']
    if dc.get('by') != 'evaluator':
        raise SystemExit(f'{EOE_PRESET}: deck_choice is not by the evaluator ({dc})')
    dc['evaluator'] = EOE_EVALUATOR
    cfg['spec'] = json.dumps(spec)
    return cfg


def settings(a, preset=None, sets=None):
    """The preset's run settings made small and deterministic (module docs)."""
    preset = a.preset if preset is None else preset
    sets = a.set if sets is None else sets
    sys.path.insert(0, ROOT)
    sys.path.insert(0, os.path.join(CORE, 'python'))
    import mtgz.az  # noqa: F401
    from zero import run as R
    ns = type('A', (), {k: None for k in R.DEFAULTS})()
    cfg = R.resolve_config(ns, {'preset': preset})
    cfg.update(conc=a.games, threads=a.threads, groups=1, selfplay_belief_tilt=0.0, selfplay_belief_tilts={},
               shard_rows=8192, sims=a.sims, sims_fast=a.sims_fast, infer_device='cpu',
               # (the farm runs' row shaping, as delver-bo3-pb2 plays: sparse rows and shards, value-only samples of
               # the other seat's view, resignation)
               sparse=1, shard_sparse=1, selfplay_view_samples=0.5, selfplay_resign_k=3, selfplay_resign_t=0.02)
    for s in sets:
        k, v = s.split('=', 1)
        if k not in cfg:
            raise SystemExit(f'--set {k}: not a run setting')
        cfg[k] = json.loads(v)
    # (a game --set now means the name's current layout - `mtg` = v8, `mtg_v7` = v7 - unless game_layout is --set too,
    # e.g. `--set game_layout=null` with `game="mtg"`: the name as a run of before layout v8 recorded it; ENGINE.md 236.9)
    from zero import package
    keys = {s.split('=', 1)[0] for s in sets}
    lay = cfg.get('game_layout') if 'game_layout' in keys or 'game' not in keys else package.active().layout_of(cfg['game'])
    package.set_game(cfg, package.resolve_game(cfg['game'], lay, '--set'))
    return cfg


def checkpoint(cfg, path):
    """A small network of the settings' layout and auxiliary targets (the remote worker builds its seat from a
    checkpoint; the uniform evaluator then answers instead of it)."""
    import torch
    from zero import games as G
    from zero.net import make_net, save
    from zero.run import aux_settings
    info = G.info(cfg['game'])
    _, aux = aux_settings(cfg, info)
    torch.manual_seed(0)
    m = make_net(info, cfg['game'], cfg.get('arch', 'mlp'), 16, 1, 8, 2, aux=aux or None)
    save(m, path, {'iter': 0})


def token_checkpoint(cfg, path):
    """A small token network of the settings' layout (the torch worker check: a game with tail segments needs a token
    network, docs/az.md 43.8)."""
    import torch
    from zero import games as G
    from zero.net import make_net, save
    from zero.run import aux_settings
    info = G.info(cfg['game'])
    _, aux = aux_settings(cfg, info)
    torch.manual_seed(0)
    m = make_net(info, cfg['game'], 'tokens', 16, 1, 8, 2, 32, aux=aux or None)
    save(m, path, {'iter': 0})


def last_json(text):
    for ln in reversed(text.splitlines()):
        ln = ln.strip()
        if ln.startswith('{'):
            try:
                return json.loads(ln)
            except ValueError:
                pass
    return None


REQUIRED_FEATURES = ('rolling',)
TRAINER_PLATFORM = 'windows-x64'     # (the trainer's: where a farm record of a sealed spec is replayed, docs/az.md 62)


def worker_features(worker):
    """Check 3 (module docs): `<worker> info --ort-dll none` -> {'features', 'build_id', 'missing', 'passed'} (passed:
    exit 0, a build id, and every REQUIRED_FEATURES announced)."""
    from zero.farm_h2h import worker_json
    rc, info, text = worker_json(worker, 'info', '--ort-dll', 'none')
    if rc != 0 or not isinstance(info, dict):
        return {'features': None, 'build_id': None, 'missing': list(REQUIRED_FEATURES), 'passed': False,
                'error': f'info exit {rc}: {text.strip()[-300:]}'}
    feats = list(info.get('features') or [])
    missing = [f for f in REQUIRED_FEATURES if f not in feats]
    return {'features': feats, 'build_id': info.get('build_id'), 'missing': missing, 'platform': info.get('platform'),
            'passed': not missing and bool(info.get('build_id'))}


def run(cmd, log):
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, text=True, encoding='utf-8', errors='replace', cwd=ROOT)
    with open(log, 'w', encoding='utf-8') as f:
        f.write(p.stdout + '\n--- stderr\n' + p.stderr)
    return p.returncode, last_json(p.stdout), round(time.time() - t0, 1), (p.stdout + p.stderr)[-1500:]


def gates_2_3(a, py, cfg_path, ck, out, tag, summary, k2, k3, farm_spec=False):
    """Gates 2 and 3 (module docs) on `cfg_path` -> (gate 2 passed, gate 3 passed); results into summary[k2], [k3].
    farm_spec: both in zero-core's --farm-spec mode (check 5), each naming the assets it shipped."""
    fs = ['--farm-spec'] if farm_spec else []
    rc2, r2, s2, tail2 = run([py, os.path.join(CORE_TOOLS, 'worker_parity.py'), '--root', ROOT, '--package', 'mtgz.az',
                              '--config', cfg_path, '--checkpoint', ck, '--worker', a.worker, '--out',
                              os.path.join(out, tag + 'gate2'), '--games', str(a.games), '--batches', str(a.batches),
                              '--iter', '1', '--threads', str(a.threads), *fs], os.path.join(out, tag + 'gate2.log'))
    ok2 = rc2 == 0 and bool(r2 and r2.get('identical')) and (r2 or {}).get('rows', 0) > 0 and \
        (not farm_spec or bool(((r2 or {}).get('farm_spec') or {}).get('assets')))
    summary[k2] = {'passed': ok2, 'seconds': s2, 'result': r2, **({} if ok2 else {'tail': tail2})}
    rep = os.path.join(out, tag + 'gate3.json')
    rc3, _, s3, tail3 = run([py, os.path.join(CORE_TOOLS, 'worker_records_gate.py'), '--worker', a.worker, '--settings',
                             cfg_path, '--package', 'mtgz.az', '--root', ROOT, '--uniform', '--games', str(a.games),
                             '--seed', '17', '--gid-base', '3', '--threads', str(a.threads), '--out',
                             os.path.join(out, tag + 'gate3'), '--json', rep, *fs], os.path.join(out, tag + 'gate3.log'))
    r3 = None
    if os.path.exists(rep):
        with open(rep, encoding='utf-8') as f:
            r3 = json.load(f)
    # (with branched games, zero-core records/2, each branch is a game record of its own: a setup each)
    ok3 = rc3 == 0 and bool(r3 and r3.get('identical')) and (r3 or {}).get('rows', 0) > 0 and \
        (r3 or {}).get('setups') == a.games + int((r3 or {}).get('branches') or 0) and \
        (not farm_spec or bool(((r3 or {}).get('farm_spec') or {}).get('assets')))
    summary[k3] = {'passed': ok3, 'seconds': s3, 'result': r3, **({} if ok3 else {'tail': tail3})}
    return ok2, ok3


def gates_text(summary, k2, k3, ok2, ok3):
    r2 = (summary[k2] or {}).get('result') or {}
    r3 = (summary[k3] or {}).get('result') or {}
    return (f'gate 2 (worker vs the Python remote worker) {"identical" if ok2 else "DIFFERENT or failed"}: '
            f'{r2.get("games", 0)} games, {r2.get("rows", 0)} rows, {r2.get("batches_compared", 0)} batches; '
            f'gate 3 (records -> trainer rows) {"identical" if ok3 else "DIFFERENT or failed"}: '
            f'{r3.get("games", 0)} games, {r3.get("rows", 0)} rows, {r3.get("setups", 0)} decks compared')


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    ap.add_argument('--worker', default=worker_default(), help='the release mtgz-worker built from this checkout')
    ap.add_argument('--preset', default='delver-mirror-bo3-dealt')
    ap.add_argument('--games', type=int, default=6, help='games (best-of-three: matches) each gate plays')
    ap.add_argument('--threads', type=int, default=2)
    ap.add_argument('--sims', type=int, default=24)
    ap.add_argument('--sims-fast', type=int, default=8)
    ap.add_argument('--batches', type=int, default=150, help='gate 2: network batches compared')
    ap.add_argument('--out', help='work directory (default: gates/tmp/farm-compat-<time>)')
    ap.add_argument('--set', action='append', default=[], help='key=JSON: a setting changed for both gates')
    a = ap.parse_args(argv)
    if not a.worker or not os.path.exists(a.worker):
        print(f'farm compat: FAILED - no built release worker ({a.worker!r}: cargo build --release -p mtgz_worker)')
        return 1
    out = os.path.abspath(a.out or os.path.join(ROOT, 'gates', 'tmp', f'farm-compat-{int(time.time())}'))
    os.makedirs(out, exist_ok=True)
    cfg = settings(a)
    cfg_path = os.path.join(out, 'config.json')
    with open(cfg_path, 'w', encoding='utf-8') as f:
        json.dump(cfg, f, indent=1)
    ck = os.path.join(out, 'iter_0000.pt')
    checkpoint(cfg, ck)
    py = sys.executable
    summary = {'preset': a.preset, 'worker': os.path.abspath(a.worker), 'games': a.games, 'sims': [a.sims, a.sims_fast],
               'settings': cfg_path}
    ok2, ok3 = gates_2_3(a, py, cfg_path, ck, out, '', summary, 'gate2', 'gate3')
    feats = worker_features(a.worker)
    okf = feats['passed']
    summary['features'] = feats
    tck = os.path.join(out, 'torch', 'iter_0000.pt')
    os.makedirs(os.path.dirname(tck), exist_ok=True)
    token_checkpoint(cfg, tck)
    rept = os.path.join(out, 'torch.json')
    rct, _, st_, tailt = run([py, os.path.join(CORE_TOOLS, 'torch_worker_gate.py'), '--root', ROOT, '--package', 'mtgz.az',
                              '--worker', os.path.join(ROOT, 'tools', 'torch_worker_main.py'), '--no-isolate', '--settings',
                              cfg_path, '--checkpoint', tck, '--out', os.path.join(out, 'torch'), '--games', str(a.games),
                              '--seed', '29', '--gid-base', '5', '--device', 'cpu', '--precision', 'fp32', '--groups', '1',
                              '--threads', str(a.threads), '--json', rept], os.path.join(out, 'torch.log'))
    rt = None
    if os.path.exists(rept):
        with open(rept, encoding='utf-8') as f:
            rt = json.load(f)
    okt = rct == 0 and bool(rt) and rt.get('identical') == rt.get('compared') == a.games and rt.get('rows', 0) > 0
    summary['torch'] = {'passed': okt, 'seconds': st_, 'result': rt, **({} if okt else {'tail': tailt})}
    # check 5: EoE deck choice by the evaluator, the evaluator shipped as a content-addressed asset (module docs)
    eoe = os.path.join(out, 'eoe')
    os.makedirs(eoe, exist_ok=True)
    ecfg = eoe_settings(a)
    ecfg_path = os.path.join(eoe, 'config.json')
    with open(ecfg_path, 'w', encoding='utf-8') as f:
        json.dump(ecfg, f, indent=1)
    eck = os.path.join(eoe, 'iter_0000.pt')
    (token_checkpoint if ecfg.get('arch') == 'tokens' else checkpoint)(ecfg, eck)
    summary['eoe'] = {'preset': EOE_PRESET, 'evaluator': os.path.relpath(EOE_EVALUATOR, ROOT), 'settings': ecfg_path}
    oke2, oke3 = gates_2_3(a, py, ecfg_path, eck, eoe, '', summary, 'eoe_gate2', 'eoe_gate3', farm_spec=True)
    plat = feats.get('platform')
    if plat and plat != TRAINER_PLATFORM:
        # (a worker of another platform refuses a sealed spec - the deck builder's libm, zero-core docs/az.md 62 - so
        # it never plays EoE: the check is that it refuses, both gates, with exactly that reason)
        why = f'refused on {plat}: sealed:'
        oke2 = (not oke2) and why in (summary['eoe_gate2'].get('tail') or '')
        oke3 = (not oke3) and why in (summary['eoe_gate3'].get('tail') or '')
        summary['eoe']['refused_on'] = plat
        summary['eoe']['refused_as_designed'] = oke2 and oke3
    ok = ok2 and ok3 and okf and okt and oke2 and oke3
    summary['passed'] = ok
    with open(os.path.join(out, 'summary.json'), 'w', encoding='utf-8') as f:
        json.dump(summary, f, indent=1)
    print(json.dumps(summary))
    g23 = gates_text(summary, 'gate2', 'gate3', ok2, ok3)
    gf = (f'features {",".join(REQUIRED_FEATURES)} announced (build {feats["build_id"]})' if okf else
          f'features: the worker does NOT announce {feats["missing"]} (announces {feats["features"]}'
          f'{"; " + feats["error"] if feats.get("error") else ""})')
    gt = (f'torch worker {"identical to the trainer" if okt else "DIFFERENT or failed"}: '
          f'{(rt or {}).get("identical", 0)} of {(rt or {}).get("compared", 0)} games, {(rt or {}).get("rows", 0)} rows')
    ge = (gates_text(summary, 'eoe_gate2', 'eoe_gate3', oke2, oke3) if 'refused_on' not in summary['eoe'] else
          f'the {summary["eoe"]["refused_on"]} worker refuses the sealed spec as designed (zero-core docs/az.md 62): '
          f'{"both gates" if oke2 and oke3 else "NOT refused as designed"}')
    print(f'farm compat: {"PASSED" if ok else "FAILED"} - {a.preset}: {g23}; {gf}; {gt}; '
          f'{EOE_PRESET} by the evaluator as a farm asset: {ge} ({out})')
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())
