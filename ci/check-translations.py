#!/usr/bin/env python3
"""Fail when an English message changed after it was translated.

The catalog compiler already refuses a missing or unknown key. What it cannot see is a changed
ENGLISH text whose translations still say the old thing. `locales/source-lock.json` records, per
key, a digest of the English value every translation was last checked against.

    python3 ci/check-translations.py            # the gate: `make check` and the release run it
    python3 ci/check-translations.py --accept   # after updating the translations

`--accept` compares each language with the commit that last wrote the lock and refuses a changed
message whose translation did not move, or a new one left in English. When the old wording is still right, name its key:
`--accept --still-right library.results`.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
LOCK = 'locales/source-lock.json'


def digest(value) -> str:
    text = json.dumps(value, ensure_ascii=False, sort_keys=True)
    return hashlib.sha256(text.encode()).hexdigest()[:12]


def merged(files) -> dict:
    return {k: v for text in files for k, v in json.loads(text).items()}


def catalog(root: Path, lang: str) -> dict:
    return merged(p.read_text(encoding='utf-8') for p in sorted((root / 'locales' / lang).glob('*.json')))


def digests(root: Path) -> dict[str, str]:
    return {k: digest(m['value']) for k, m in catalog(root, 'en').items()}


def stale(now: dict[str, str], lock: dict[str, str]) -> list[str]:
    """Keys whose English text is new, changed or gone since the lock was written."""
    return sorted(k for k in now.keys() | lock.keys() if now.get(k) != lock.get(k))


def untouched(changed, before: dict[str, dict], after: dict[str, dict]) -> dict[str, list[str]]:
    """Of the `changed` keys, the ones some language still translates exactly as `before`."""
    out = {}
    for key in changed:
        langs = [l for l in sorted(after) if key in after[l] and before.get(l, {}).get(key) == after[l][key]]
        if langs:
            out[key] = langs
    return out


def in_english(new, english: dict[str, dict], after: dict[str, dict]) -> dict[str, list[str]]:
    """Of the `new` keys, the ones some language carries exactly as English does."""
    out = {}
    for key in new:
        langs = [l for l in sorted(after) if after[l].get(key) == english[key]['value']]
        if langs:
            out[key] = langs
    return out


def git(root: Path, *args: str) -> str:
    return subprocess.run(['git', '-C', str(root), *args], check=True, capture_output=True, text=True).stdout


def catalog_at(root: Path, commit: str, lang: str) -> dict:
    names = git(root, 'ls-tree', '--name-only', commit, f'locales/{lang}/').split()
    return merged(git(root, 'show', f'{commit}:{n}') for n in names if n.endswith('.json'))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--accept', action='store_true')
    ap.add_argument('--still-right', nargs='+', default=[], metavar='KEY')
    args = ap.parse_args()
    path = ROOT / LOCK
    lock = json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}
    now = digests(ROOT)
    keys = stale(now, lock)
    if not args.accept:
        for k in keys:
            print(f'::error::{k}: its English text changed after it was translated' if k in now and k in lock
                  else f'::error::{k}: not recorded in {LOCK}' if k in now
                  else f'::error::{k}: recorded in {LOCK} but gone from the catalog')
        if keys:
            print('Update every language in locales/, then run: python3 ci/check-translations.py --accept')
            return 1
        print(f'check-translations: {len(now)} messages, every translation current')
        return 0
    commit = git(ROOT, 'log', '-1', '--format=%H', '--', LOCK).strip()
    if commit:
        langs = [p.name for p in (ROOT / 'locales').iterdir() if p.is_dir() and p.name != 'en']
        asked = [k for k in keys if k in now and k not in args.still_right]
        after = {l: catalog(ROOT, l) for l in langs}
        left = untouched([k for k in asked if k in lock], {l: catalog_at(ROOT, commit, l) for l in langs}, after)
        left |= in_english([k for k in asked if k not in lock], catalog(ROOT, 'en'), after)
        for k, ls in left.items():
            print(f'{k}: not updated in {", ".join(ls)}')
        if left:
            print('Translate these, or pass --still-right KEY where the old wording still fits.')
            return 1
    path.write_text(json.dumps(now, indent=0, sort_keys=True) + '\n', encoding='utf-8')
    print(f'check-translations: recorded {len(now)} messages ({len(keys)} changed)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
