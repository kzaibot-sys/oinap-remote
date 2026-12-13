#!/usr/bin/env bash
# Fixture tests for the series tooling. They run in a throw-away copy of the repository
# (the current working-tree contents of all tracked files, committed into a temp git repo),
# so the real patches/ and work/ are never touched.
#
#   1. a symlink and an untracked file in overlay/ are neither copied nor committed;
#   2. a dummy patch survives apply -> export byte for byte, and check-series.sh passes;
#   3. a staged but altered patch makes check-series.sh fail (diff against HEAD);
#   4. a patch that no longer applies makes apply.sh exit 1 and name the patch;
#   5. a commit in work/ that edits an overlay file is refused by export-patches.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
FX="$TMP/repo"
LOG="$TMP/log"

fail() { echo "test-series: FAIL: $*" >&2; [ -f "$LOG" ] && sed 's/^/  | /' "$LOG" >&2; exit 1; }
pass() { echo "test-series: ok - $*"; }
gfx() { git -C "$FX" -c user.name=Oinap -c user.email=dev@oinap.kz "$@"; }
gw() { git -C "$FX/work" -c user.name=Oinap -c user.email=dev@oinap.kz "$@"; }

# Fixture repo: tracked files as they are now in the working tree.
mkdir -p "$FX"
(cd "$ROOT" && git ls-files -z) | (cd "$ROOT" && xargs -0 cp --parents -P -t "$FX" --)
git -C "$FX" init -q
gfx add -A
gfx commit -q -m fixture
# The fixtures exercise the tooling on an empty series (the dummy patch is 0001); the real series is
# checked by check-series.sh.
gfx rm -q --ignore-unmatch -- 'patches/*.patch'
head -n1 "$FX/patches/series" > "$TMP/series" && cp "$TMP/series" "$FX/patches/series"
gfx commit -q -am "fixture: empty series"

# 1. Symlink and untracked file in overlay/.
ln -s /etc/passwd "$FX/overlay/leak-link"
gfx add overlay/leak-link
gfx commit -q -m "fixture: symlink in overlay"
echo scratch > "$FX/overlay/untracked-scratch.txt"
"$FX/scripts/apply.sh" > "$LOG" 2>&1 || fail "apply.sh with a symlink in overlay"
[ ! -e "$FX/work/leak-link" ] && [ ! -L "$FX/work/leak-link" ] || fail "symlink copied into work/"
[ ! -e "$FX/work/untracked-scratch.txt" ] || fail "untracked overlay file copied into work/"
committed="$(gw show --name-only --format= oinap-overlay)"
! grep -qx 'leak-link\|untracked-scratch.txt' <<< "$committed" || fail "symlink or untracked file in the overlay commit"
grep -q 'skipping non-regular entry (mode 120000): overlay/leak-link' "$LOG" || fail "no warning for the skipped symlink"
grep -qx 'libs/oinap/src/lib.rs' <<< "$committed" || fail "overlay commit lacks libs/oinap/src/lib.rs"
gfx rm -q overlay/leak-link
gfx commit -q -m "fixture: drop symlink"
rm -f "$FX/overlay/untracked-scratch.txt"
pass "symlink and untracked file in overlay/ are not copied or committed"

# 2. Dummy patch round trip.
"$FX/scripts/apply.sh" > "$LOG" 2>&1 || fail "apply.sh on the empty series"
echo "// oinap fixture" >> "$FX/work/src/lib.rs"
gw commit -q -am "oinap(fixture): dummy change"
"$FX/scripts/export-patches.sh" > "$LOG" 2>&1 || fail "export of the dummy patch"
[ -f "$FX/patches/0001-oinap-fixture-dummy-change.patch" ] || fail "dummy patch not exported"
grep -qx '0001-oinap-fixture-dummy-change.patch' "$FX/patches/series" || fail "series lacks the dummy patch"
gfx add patches
gfx commit -q -m "fixture: dummy patch"
cp -R "$FX/patches" "$TMP/patches-before"
"$FX/scripts/apply.sh" > "$LOG" 2>&1 || fail "apply.sh with the dummy patch"
"$FX/scripts/export-patches.sh" > "$LOG" 2>&1 || fail "re-export of the dummy patch"
diff -r "$TMP/patches-before" "$FX/patches" > "$LOG" 2>&1 || fail "apply -> export is not byte-identical"
"$FX/scripts/check-series.sh" > "$LOG" 2>&1 || fail "check-series.sh with the dummy patch"
pass "dummy patch: apply -> export is byte-identical, check-series passes"

# 3. Staged but altered patch: check-series compares against HEAD.
# Change only the author date: git am keeps it and export reproduces it, so the regenerated
# series equals the index (staged) but not HEAD.
sed -i 's/^Date: .*$/Date: Mon, 1 Jan 2024 00:00:00 +0000/' "$FX/patches/0001-oinap-fixture-dummy-change.patch"
grep -q '^Date: Mon, 1 Jan 2024' "$FX/patches/0001-oinap-fixture-dummy-change.patch" || fail "fixture could not alter the patch"
gfx add patches
if "$FX/scripts/check-series.sh" > "$LOG" 2>&1; then fail "check-series.sh passed with a staged altered patch"; fi
gfx checkout -q HEAD -- patches
pass "a staged altered patch fails check-series"

# 4. Conflict names the patch.
sed -i 's/^ mod kcp_stream;$/ mod kcp_stream_changed_upstream;/' "$FX/patches/0001-oinap-fixture-dummy-change.patch"
grep -q 'kcp_stream_changed_upstream' "$FX/patches/0001-oinap-fixture-dummy-change.patch" \
  || fail "fixture could not break the patch context (upstream src/lib.rs changed?)"
if "$FX/scripts/apply.sh" > "$LOG" 2>&1; then fail "apply.sh succeeded with a conflicting patch"; fi
grep -q 'apply: CONFLICT in patch 0001-oinap-fixture-dummy-change.patch' "$LOG" || fail "conflict message does not name the patch"
gfx checkout -q HEAD -- patches
pass "a conflicting patch makes apply exit 1 and names it"

# 5. Edits to overlay files in work/ are refused.
"$FX/scripts/apply.sh" > "$LOG" 2>&1 || fail "apply.sh before the overlay-edit test"
echo "// edited in work" >> "$FX/work/libs/oinap/src/lib.rs"
gw commit -q -am "oinap(fixture): edit overlay in work"
if "$FX/scripts/export-patches.sh" > "$LOG" 2>&1; then fail "export accepted an edit of an overlay file"; fi
grep -q 'libs/oinap/src/lib.rs' "$LOG" || fail "export refusal does not name the file"
pass "an overlay edit in work/ is refused by export"

echo "test-series: all fixtures passed"
