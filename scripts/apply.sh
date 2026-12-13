#!/usr/bin/env bash
# Builds the applied Oinap Remote tree in work/:
#   1. fetches the pinned upstream commit (from UPSTREAM, or --tag T) with submodules;
#   2. commits overlay/ and branding/ on top as one "oinap: overlay" commit (tag oinap-overlay);
#   3. applies patches/ in the order of patches/series with `git am`;
#   4. leaves work/ on branch `oinap`.
# Exit code != 0 on any failure; on a patch conflict the patch name is printed.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${OINAP_WORK:-$ROOT/work}"
TAG_OVERRIDE=""
# shellcheck source=scripts/lib-overlay.sh
. "$ROOT/scripts/lib-overlay.sh"

usage() { echo "usage: scripts/apply.sh [--tag TAG]" >&2; exit 64; }

while [ $# -gt 0 ]; do
  case "$1" in
    --tag) [ $# -ge 2 ] || usage; TAG_OVERRIDE="$2"; shift 2 ;;
    -h|--help) usage ;;
    *) usage ;;
  esac
done

upstream_value() {
  local v
  v="$(sed -n "s/^$1=//p" "$ROOT/UPSTREAM" | head -n1)"
  [ -n "$v" ] || { echo "apply: UPSTREAM has no '$1='" >&2; exit 1; }
  printf '%s' "$v"
}

REPO="$(upstream_value repo)"
if [ -n "$TAG_OVERRIDE" ]; then
  TAG="$TAG_OVERRIDE"
  COMMIT=""
else
  TAG="$(upstream_value tag)"
  COMMIT="$(upstream_value commit)"
fi

g() { git -C "$WORK" -c user.name=Oinap -c user.email=dev@oinap.kz -c advice.detachedHead=false "$@"; }

if [ ! -d "$WORK/.git" ]; then
  mkdir -p "$WORK"
  git -C "$WORK" init -q
  git -C "$WORK" remote add origin "$REPO"
fi

# Abort any half-finished git am from a previous run.
g am --abort >/dev/null 2>&1 || true

echo "apply: fetching $REPO tag $TAG"
g fetch -q --depth 1 --no-tags origin "+refs/tags/$TAG:refs/tags/$TAG"
FETCHED="$(g rev-parse "refs/tags/$TAG^{commit}")"
if [ -n "$COMMIT" ] && [ "$FETCHED" != "$COMMIT" ]; then
  echo "apply: tag $TAG is $FETCHED, UPSTREAM pins $COMMIT; refusing to continue" >&2
  exit 1
fi
COMMIT="$FETCHED"

g checkout -q -f --detach "$COMMIT"
g clean -q -ffdx -e target/
# A previous run flattened submodules; their directories must be empty for `submodule update`.
while read -r _ sm_path; do
  [ -e "$WORK/$sm_path/.git" ] || rm -rf "${WORK:?}/$sm_path"
done < <(git -C "$WORK" config -f .gitmodules --get-regexp '^submodule\..*\.path$' 2>/dev/null || true)
g submodule sync -q --recursive
g submodule update -q --init --recursive --depth 1 --force
g checkout -q -B oinap "$COMMIT"
g tag -f upstream-base "$COMMIT" >/dev/null

# Flatten submodules (libs/hbb_common) into the tree, so patches and the source archive
# cover them like any other upstream file. Their pinned commits are recorded in the message.
if [ -f "$WORK/.gitmodules" ]; then
  msg="oinap: vendor upstream submodules"$'\n'
  while read -r _ sm_path; do
    sm_commit="$(git -C "$WORK/$sm_path" rev-parse HEAD)"
    msg+=$'\n'"$sm_path $sm_commit"
    g rm -q --cached "$sm_path"
    rm -rf "$WORK/$sm_path/.git"
    g add -f -- "$sm_path"
  done < <(git -C "$WORK" config -f .gitmodules --get-regexp '^submodule\..*\.path$')
  g rm -q .gitmodules
  g commit -q -m "$msg"
fi

# Overlay and branding: one commit, excluded from the exported patches.
# Only committed/staged regular files (scripts/lib-overlay.sh): no symlinks, no untracked or ignored
# files, no build output.
rm -rf "$WORK/branding"
files_list="$(mktemp)"
trap 'rm -f "$files_list"' EXIT
overlay_files "$ROOT" > "$files_list"
added=()
while IFS= read -r -d '' f; do
  dest="$(overlay_dest "$f")"
  mkdir -p "$WORK/$(dirname "$dest")"
  cp -- "$ROOT/$f" "$WORK/$dest"
  added+=("$dest")
done < "$files_list"
[ "${#added[@]}" -eq 0 ] || g add -f -- "${added[@]}"
g commit -q --allow-empty -m "oinap: overlay"
g tag -f oinap-overlay >/dev/null

n=0
while IFS= read -r line || [ -n "$line" ]; do
  line="${line%%#*}"
  line="$(printf '%s' "$line" | tr -d '[:space:]')"
  [ -n "$line" ] || continue
  patch="$ROOT/patches/$line"
  if [ ! -f "$patch" ]; then
    echo "apply: patch listed in series is missing: $line" >&2
    exit 1
  fi
  if ! g am -q --3way --keep-cr "$patch"; then
    echo "apply: CONFLICT in patch $line" >&2
    # OINAP_KEEP_AM=1 (scripts/rebase.sh) leaves git am stopped on the patch for manual resolution.
    [ "${OINAP_KEEP_AM:-0}" = "1" ] || g am --abort >/dev/null 2>&1 || true
    exit 1
  fi
  n=$((n + 1))
done < "$ROOT/patches/series"

echo "apply: work/ on branch oinap = upstream $TAG ($COMMIT) + overlay + $n patch(es)"
