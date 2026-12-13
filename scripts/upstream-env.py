#!/usr/bin/env python3
"""Print the top-level `env:` block of an upstream GitHub workflow in GITHUB_ENV format.

    scripts/upstream-env.py work/.github/workflows/flutter-build.yml >> "$GITHUB_ENV"

Only plain scalar values are printed. Values with GitHub expressions (`${{ ... }}`) are
skipped: they refer to upstream secrets and inputs, which our CI does not have.
No YAML library is needed; the block is `KEY: value` lines indented under `env:`.
Exit 1 if the file has no top-level env block or no FLUTTER_VERSION / RUST_VERSION.
"""
import re
import sys

KEY_LINE = re.compile(r'^\s+([A-Za-z_][A-Za-z0-9_]*):\s*(.*)$')
REQUIRED = ("FLUTTER_VERSION", "RUST_VERSION")


def scalar(raw: str) -> str:
    raw = raw.strip()
    if raw[:1] in ('"', "'"):
        quote = raw[0]
        end = raw.find(quote, 1)
        if end < 0:
            raise ValueError(f"unterminated quote: {raw}")
        return raw[1:end]
    return raw.split(" #", 1)[0].strip()


def read_env(lines):
    out = {}
    inside = False
    for line in lines:
        line = line.rstrip("\n")
        if not inside:
            if line.rstrip() == "env:":
                inside = True
            continue
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line[0].isspace():
            break
        m = KEY_LINE.match(line)
        if not m:
            continue
        value = scalar(m.group(2))
        if "${{" in value:
            continue
        out[m.group(1)] = value
    return out


def main(argv):
    if len(argv) != 2:
        print("usage: upstream-env.py <workflow.yml>", file=sys.stderr)
        return 64
    with open(argv[1], encoding="utf-8") as f:
        env = read_env(f)
    missing = [k for k in REQUIRED if k not in env]
    if missing:
        print(f"upstream-env: missing {', '.join(missing)} in {argv[1]}", file=sys.stderr)
        return 1
    for key, value in env.items():
        if "\n" in value:
            print(f"upstream-env: multi-line value for {key}", file=sys.stderr)
            return 1
        print(f"{key}={value}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
