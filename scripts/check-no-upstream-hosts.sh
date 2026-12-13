#!/usr/bin/env bash
# Fails if any file of a build contains an upstream host: rustdesk.com and its subdomains
# (rs-ny., api., admin., ...). Clients of Oinap Remote never contact *.rustdesk.com.
#
#   scripts/check-no-upstream-hosts.sh <build-dir>
#
# Every regular file under <build-dir> is scanned like `strings`, as ASCII/UTF-8 and as UTF-16LE
# (Windows resources and wide literals), case-insensitive. Implemented in Python so it behaves the
# same on Linux and in Git Bash on Windows, where binutils `strings` may be missing.
# Exit: 0 clean, 1 an upstream host was found (each hit printed), 2 usage error or nothing scanned.
set -euo pipefail

if [ $# -ne 1 ] || [ ! -d "$1" ]; then
  echo "usage: scripts/check-no-upstream-hosts.sh <build-dir>" >&2
  exit 2
fi

PYTHON="$(command -v python3 || command -v python || true)"
[ -n "$PYTHON" ] || { echo "check-no-upstream-hosts: python3 is required" >&2; exit 2; }

exec "$PYTHON" -I - "$1" <<'PY'
import os
import re
import sys

root = sys.argv[1]
# Covers rustdesk.com, rs-ny.rustdesk.com, api.rustdesk.com, admin.rustdesk.com and any other
# subdomain; a hit prints the full host.
ascii_re = re.compile(rb"(?:[a-z0-9-]+\.)*rustdesk\.com", re.IGNORECASE)


def utf16_pattern():
    """The same pattern for UTF-16LE text: every character followed by a NUL byte."""

    def word(text):
        return b"".join(b"[" + bytes([c]) + bytes([c]).upper() + b"]\x00" for c in text)

    label = rb"(?:[a-zA-Z0-9-]\x00)+"
    return re.compile(b"(?:" + label + rb"\.\x00)*" + word(b"rustdesk") + rb"\.\x00" + word(b"com"))


utf16_re = utf16_pattern()

hits = []
scanned = 0
for dirpath, dirnames, filenames in os.walk(root):
    dirnames.sort()
    for name in sorted(filenames):
        path = os.path.join(dirpath, name)
        if os.path.islink(path) or not os.path.isfile(path):
            continue
        with open(path, "rb") as f:
            data = f.read()
        scanned += 1
        found = {m.group(0).decode("ascii", "replace").lower() for m in ascii_re.finditer(data)}
        found |= {
            m.group(0).replace(b"\x00", b"").decode("ascii", "replace").lower()
            for m in utf16_re.finditer(data)
        }
        for host in sorted(found):
            hits.append((os.path.relpath(path, root), host))

if scanned == 0:
    print(f"check-no-upstream-hosts: no files under {root}", file=sys.stderr)
    sys.exit(2)
for path, host in hits:
    print(f"{path}: {host}", file=sys.stderr)
if hits:
    print(f"check-no-upstream-hosts: {len(hits)} upstream host reference(s) in {root}", file=sys.stderr)
    sys.exit(1)
print(f"check-no-upstream-hosts: OK ({scanned} files)")
PY
