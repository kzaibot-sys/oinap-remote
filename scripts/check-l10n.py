#!/usr/bin/env python3
"""Checks the Oinap UI strings in ru, kk and en.

    python3 -I scripts/check-l10n.py [lang-dir]     (default: overlay/libs/oinap/lang)

Errors (exit 1): a duplicate key in a file, the three files do not have identical keys, an empty value, an exclamation mark,
a banned phrase (Добро пожаловать, Упс). A Kazakh string more than 40 % longer than the Russian
one is only a warning for the editor: it may not fit the control. Exit 0 otherwise.
"""
import json
import sys
from pathlib import Path

LANGS = ("ru", "kk", "en")
BANNED = ("добро пожаловать", "упс", "ой!", "welcome", "oops")
KK_OVER_RU = 1.4


class DuplicateKey(ValueError):
    pass


def no_duplicates(pairs):
    seen = {}
    for key, value in pairs:
        if key in seen:
            raise DuplicateKey(f"duplicate key {key}")
        seen[key] = value
    return seen


def load(directory):
    tables = {}
    for lang in LANGS:
        path = directory / f"{lang}.json"
        try:
            data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=no_duplicates)
        except (OSError, ValueError) as err:
            sys.exit(f"check-l10n: {path}: {err}")
        if not isinstance(data, dict):
            sys.exit(f"check-l10n: {path}: not a JSON object")
        tables[lang] = data
    return tables


def check(tables):
    errors, warnings = [], []
    keys = {lang: set(t) for lang, t in tables.items()}
    for lang in LANGS[1:]:
        for key in sorted(keys["ru"] - keys[lang]):
            errors.append(f"{lang}: missing key {key}")
        for key in sorted(keys[lang] - keys["ru"]):
            errors.append(f"{lang}: extra key {key} (not in ru)")
    for lang, table in tables.items():
        for key, text in table.items():
            if not isinstance(text, str) or not text.strip():
                errors.append(f"{lang}: {key}: empty value")
                continue
            if "!" in text:
                errors.append(f"{lang}: {key}: exclamation mark")
            low = text.lower()
            for phrase in BANNED:
                if phrase in low:
                    errors.append(f"{lang}: {key}: banned phrase {phrase!r}")
    for key, ru in tables["ru"].items():
        kk = tables["kk"].get(key)
        if isinstance(ru, str) and isinstance(kk, str) and ru.strip() and len(kk) > len(ru) * KK_OVER_RU:
            warnings.append(f"kk: {key}: {len(kk)} characters against {len(ru)} in ru (over {round((KK_OVER_RU - 1) * 100)} %), check that it fits")
    return errors, warnings


def main(argv):
    root = Path(__file__).resolve().parent.parent
    directory = Path(argv[1]) if len(argv) > 1 else root / "overlay/libs/oinap/lang"
    errors, warnings = check(load(directory))
    for w in warnings:
        print(f"check-l10n: warning: {w}", file=sys.stderr)
    for e in errors:
        print(f"check-l10n: error: {e}", file=sys.stderr)
    if errors:
        return 1
    print(f"check-l10n: OK ({len(warnings)} warning(s))")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
