# shellcheck shell=bash
# Sourced by apply.sh and export-patches.sh: the single definition of "files owned by overlay/ and branding/".
#
# overlay_files ROOT
#   Prints NUL-separated repo paths (overlay/... and branding/...) that are:
#   - committed or staged (`git ls-files --cached`): untracked scratch files never enter the tree,
#     so a local run and a clean CI checkout produce the same overlay commit;
#   - regular files in the index (mode 100644/100755) and on disk (-f and not -L): symlinks and
#     submodules are skipped with a warning;
#   - free of `..` components and absolute paths: anything else aborts.
overlay_files() {
  local root="$1" mode path
  while IFS= read -r -d '' entry; do
    mode="${entry%% *}"
    path="${entry#*$'\t'}"
    case "/$path/" in
      */../*|*/./*|//*) echo "overlay: refusing unsafe path: $path" >&2; return 1 ;;
    esac
    if [ "$mode" != "100644" ] && [ "$mode" != "100755" ]; then
      echo "overlay: skipping non-regular entry (mode $mode): $path" >&2
      continue
    fi
    if [ -L "$root/$path" ] || [ ! -f "$root/$path" ]; then
      echo "overlay: skipping $path: not a regular file on disk" >&2
      continue
    fi
    printf '%s\0' "$path"
  # --stage lines: "<mode> <sha> <stage>\t<path>"
  done < <(git -C "$root" ls-files -z --cached --stage -- overlay branding)
}

# overlay_dest PATH -> path inside work/ (overlay/x -> x, branding/x -> branding/x)
overlay_dest() {
  case "$1" in
    overlay/*) printf '%s' "${1#overlay/}" ;;
    *) printf '%s' "$1" ;;
  esac
}
