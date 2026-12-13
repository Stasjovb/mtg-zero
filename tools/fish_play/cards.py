"""The Fish cards' text and pictures.

The names come from the engine's decklist (engine/src/az/fish.rs), the text and the pictures' Scryfall ids from the
repo's Scryfall dumps (ir/data: forgetful_fish.json first, then the others, for Brainstorm, Memory Lapse and Island).
Pictures are read from a local folder laid out as `<size>/<scryfall id>.jpg` (any printing of the card will do); the
page draws a text card for a card without one. Nothing is downloaded unless asked (`fetch`):

    python tools/fish_play/cards.py status [--images DIR]
    python tools/fish_play/cards.py copy SRC [--images DIR]     # copy from another folder of the same layout
    python tools/fish_play/cards.py fetch [--images DIR] [--sizes small]   # download the missing ones (Scryfall's CDN)
"""
import argparse
import glob
import json
import os
import re
import shutil
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
SIZES = ('small', 'normal')
DEFAULT_IMAGES = os.path.join(REPO, 'runs', 'fish-play', 'card_images')


def fish_names(root=REPO):
    """The Fish deck's card names, from the engine's decklist (`fish::LIST`); [] when the source is not there."""
    p = os.path.join(root, 'engine', 'src', 'az', 'fish.rs')
    if not os.path.isfile(p):
        return []
    with open(p, encoding='utf-8') as f:
        src = f.read()
    m = re.search(r'pub const LIST:[^=]*=\s*\[(.*?)\];', src, re.S)
    if not m:
        return []
    names = re.findall(r'\(\s*\d+\s*,\s*"((?:[^"\\]|\\.)*)"\s*\)', m.group(1))
    return [re.sub(r'\\u\{([0-9a-fA-F]+)\}', lambda u: chr(int(u.group(1), 16)), n) for n in names]


def _dumps(data_root):
    d = os.path.join(data_root, 'ir', 'data')
    first = os.path.join(d, 'forgetful_fish.json')
    rest = [p for p in sorted(glob.glob(os.path.join(d, '*.json')))
            if p != first and not p.endswith(('.meta.json', '.sheet.json', '_custom.json'))]
    return ([first] if os.path.isfile(first) else []) + rest


class Cards:
    """Card name -> text, and the local pictures of it."""

    def __init__(self, names_root=REPO, data_root=REPO, images=DEFAULT_IMAGES):
        self.images = images
        self.names = fish_names(names_root)
        self.info, self.ids, self.uris = {}, {}, {}
        want = set(self.names)
        for p in _dumps(data_root):
            with open(p, encoding='utf-8') as f:
                rows = json.load(f)
            if not want:                          # no decklist: the Fish dump's cards
                want = {c['name'] for c in rows}
                self.names = [c['name'] for c in rows]
            for c in rows:
                n = c.get('name')
                if n not in want:
                    continue
                self.ids.setdefault(n, []).append(c['id'])
                if n in self.info:
                    continue
                faces = c.get('card_faces') or [c]
                self.info[n] = {'cost': c.get('mana_cost') or faces[0].get('mana_cost', ''),
                                'type': c.get('type_line', ''),
                                'text': c.get('oracle_text') or '\n//\n'.join(x.get('oracle_text', '') for x in faces),
                                'pt': f"{c['power']}/{c['toughness']}" if 'power' in c else None,
                                'colors': c.get('colors') or []}
                self.uris[n] = c.get('image_uris') or faces[0].get('image_uris') or {}

    def image(self, name, size='small'):
        """The local picture of `name` at `size` -> its path, or None."""
        if size not in SIZES:
            return None
        for i in self.ids.get(name, ()):
            p = os.path.join(self.images, size, i + '.jpg')
            if os.path.isfile(p):
                return p
        return None

    def table(self):
        """Every card's text, and which pictures there are: {name: {cost, type, text, pt, colors, img, big}}."""
        return {n: dict(self.info.get(n, {'cost': '', 'type': '', 'text': '', 'pt': None, 'colors': []}),
                        img=self.image(n, 'small') is not None, big=self.image(n, 'normal') is not None)
                for n in self.names}

    def missing(self, size='small'):
        return [n for n in self.names if self.image(n, size) is None]


def copy_images(cards, src, sizes=SIZES):
    """Copy the pictures of the Fish cards found in `src` (`<size>/<scryfall id>.jpg`, any printing) -> counts."""
    out = {'copied': 0, 'had': 0, 'missing': []}
    for size in sizes:
        for n in cards.names:
            if cards.image(n, size):
                out['had'] += 1
                continue
            for i in cards.ids.get(n, ()):
                p = os.path.join(src, size, i + '.jpg')
                if os.path.isfile(p):
                    os.makedirs(os.path.join(cards.images, size), exist_ok=True)
                    shutil.copyfile(p, os.path.join(cards.images, size, i + '.jpg'))
                    out['copied'] += 1
                    break
            else:
                out['missing'].append(f'{n} ({size})')
    return out


def fetch_images(cards, sizes=SIZES, fetch=None, pause=0.1):
    """Download the missing pictures from the dump's image links (Scryfall's CDN), `pause` seconds apart -> counts."""
    import urllib.request

    def http(url):
        req = urllib.request.Request(url, headers={'User-Agent': 'fish-play/0.1', 'Accept': 'image/jpeg'})
        with urllib.request.urlopen(req, timeout=20) as r:
            return r.read()
    fetch = fetch or http
    out = {'fetched': 0, 'failed': []}
    for size in sizes:
        for n in cards.missing(size):
            url = cards.uris.get(n, {}).get(size)
            if not url or not cards.ids.get(n):
                out['failed'].append(f'{n} ({size}): no link')
                continue
            try:
                data = fetch(url)
            except Exception as e:                   # pragma: no cover - the network
                out['failed'].append(f'{n} ({size}): {e}')
                continue
            os.makedirs(os.path.join(cards.images, size), exist_ok=True)
            with open(os.path.join(cards.images, size, cards.ids[n][0] + '.jpg'), 'wb') as f:
                f.write(data)
            out['fetched'] += 1
            time.sleep(pause)
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('what', choices=('status', 'copy', 'fetch'))
    ap.add_argument('src', nargs='?', help='copy: a folder with <size>/<scryfall id>.jpg')
    ap.add_argument('--images', default=DEFAULT_IMAGES)
    ap.add_argument('--sizes', nargs='+', default=list(SIZES), choices=SIZES, help='copy / fetch only these sizes')
    a = ap.parse_args(argv)
    cards = Cards(images=a.images)
    if a.what == 'copy':
        if not a.src:
            ap.error('copy needs SRC')
        print(json.dumps(copy_images(cards, a.src, a.sizes)))
    elif a.what == 'fetch':
        print(json.dumps(fetch_images(cards, a.sizes)))
    for size in SIZES:
        miss = cards.missing(size)
        print(f'{size}: {len(cards.names) - len(miss)}/{len(cards.names)} cards have a picture'
              + (f'; missing: {", ".join(miss)}' if miss else ''))


if __name__ == '__main__':
    sys.exit(main())
