#!/usr/bin/env bash
# The series must be reproducible: apply -> export -> no diff in patches/.
# Also checks that the applied tree is a valid cargo workspace (cargo metadata).
#   OINAP_METADATA_DEPS=1  resolve the full dependency graph (slow, network);
#                          default is `cargo metadata --no-deps`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${OINAP_WORK:-$ROOT/work}"

"$ROOT/scripts/apply.sh"
"$ROOT/scripts/export-patches.sh"

# Against HEAD, not the index: a staged but wrong patch must fail too.
if ! git -C "$ROOT" diff --exit-code HEAD -- patches/; then
  echo "check-series: patches/ changed after apply+export; the series is not reproducible" >&2
  exit 1
fi
untracked="$(git -C "$ROOT" ls-files --others --exclude-standard -- patches/)"
if [ -n "$untracked" ]; then
  echo "check-series: export produced untracked patches:" >&2
  echo "$untracked" >&2
  exit 1
fi

meta_args=(--format-version 1)
[ "${OINAP_METADATA_DEPS:-0}" = "1" ] || meta_args+=(--no-deps)
if ! cargo metadata "${meta_args[@]}" --manifest-path "$WORK/Cargo.toml" > /dev/null; then
  echo "check-series: cargo metadata failed on work/" >&2
  exit 1
fi

echo "check-series: OK"
