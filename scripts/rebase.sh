#!/usr/bin/env bash
# Moves the fork to a new upstream tag:
#   scripts/rebase.sh 1.5.6
# Applies the current series on the new tag. On a conflict the failing patch is named and
# work/ is left with `git am` stopped on it: resolve, `git -C work am --continue`, apply the
# rest of the series by hand, then run scripts/rebase.sh --finish 1.5.6.
# On success UPSTREAM is updated and the series is re-exported.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${OINAP_WORK:-$ROOT/work}"

finish=0
if [ "${1:-}" = "--finish" ]; then finish=1; shift; fi
[ $# -eq 1 ] || { echo "usage: scripts/rebase.sh [--finish] NEW_TAG" >&2; exit 64; }
TAG="$1"

if [ "$finish" -eq 0 ]; then
  OINAP_KEEP_AM=1 "$ROOT/scripts/apply.sh" --tag "$TAG"
fi

COMMIT="$(git -C "$WORK" rev-parse "refs/tags/$TAG^{commit}")"
BASE="$(git -C "$WORK" rev-parse upstream-base)"
[ "$COMMIT" = "$BASE" ] || { echo "rebase: work/ is not based on $TAG" >&2; exit 1; }

REPO="$(sed -n 's/^repo=//p' "$ROOT/UPSTREAM")"
printf 'repo=%s\ntag=%s\ncommit=%s\n' "$REPO" "$TAG" "$COMMIT" > "$ROOT/UPSTREAM"
"$ROOT/scripts/export-patches.sh"
echo "rebase: UPSTREAM now $TAG ($COMMIT). Update docs/UPSTREAM-INVENTORY.md, then run scripts/check-series.sh."
