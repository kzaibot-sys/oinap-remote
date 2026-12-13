#!/usr/bin/env bash
# Fixtures for scripts/check-no-upstream-hosts.sh, in a temporary directory.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHECK="$ROOT/scripts/check-no-upstream-hosts.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail=0

expect() { # expect <exit code> <name> <dir>
  local want="$1" name="$2" dir="$3" got=0
  "$CHECK" "$dir" >"$TMP/out" 2>&1 || got=$?
  if [ "$got" = "$want" ]; then
    echo "ok   $name (exit $got)"
  else
    echo "FAIL $name: exit $got, expected $want" >&2
    cat "$TMP/out" >&2
    fail=1
  fi
}

# A binary-looking file: random bytes around a string.
blob() { # blob <file> <printf format for the embedded bytes>
  mkdir -p "$(dirname "$1")"
  { head -c 512 /dev/zero; printf "$2"; head -c 512 /dev/zero; } >"$1"
}

blob "$TMP/clean/bin/OinapRemote.exe" 'oinap-remote.threndy.io:21126\0https://github.com/kzaibot-sys/oinap-remote'
blob "$TMP/clean/data/app.so" 'RustDesk is the upstream project'
expect 0 "clean build" "$TMP/clean"

for host in rustdesk.com rs-ny.rustdesk.com api.rustdesk.com admin.rustdesk.com; do
  blob "$TMP/$host/lib/librustdesk.dll" "https://$host/x"
  expect 1 "ascii $host" "$TMP/$host"
done

blob "$TMP/upper/a.bin" 'HTTPS://API.RUSTDESK.COM/version'
expect 1 "uppercase" "$TMP/upper"

# UTF-16LE "rs-ny.rustdesk.com" (wide string literal / Windows resource).
wide="$(printf 'rs-ny.rustdesk.com' | sed 's/./&\\0/g')"
blob "$TMP/wide/res.dll" "$wide"
expect 1 "utf-16le" "$TMP/wide"
if ! grep -q 'rs-ny.rustdesk.com' "$TMP/out"; then
  echo "FAIL utf-16le: host not named in output" >&2
  fail=1
fi

# A nested file deep in the tree is found too.
blob "$TMP/nested/a/b/c/flutter_assets/x.json" '{"u":"https://admin.rustdesk.com"}'
expect 1 "nested file" "$TMP/nested"

mkdir -p "$TMP/empty"
expect 2 "empty dir" "$TMP/empty"
expect 2 "missing dir" "$TMP/missing"

[ "$fail" = 0 ] && echo "test-no-upstream-hosts: OK"
exit "$fail"
