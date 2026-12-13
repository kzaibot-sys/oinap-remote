#!/usr/bin/env bash
# Checks the branding of the applied tree.
#
#   scripts/check-branding.sh [work-dir]      (default: work/)
#
#   1. no `Color(0x...)` literal in flutter/lib/**/*.dart outside lib/oinap/oinap_theme.g.dart;
#   2. no original upstream logo in flutter/assets, res or flutter/windows/runner/resources
#      (sha256 against the list in docs/UPSTREAM-INVENTORY.md, section 14);
#   3. oinap_theme.g.dart is what scripts/gen-theme.py makes of branding/tokens.json;
#   4. the font is declared in pubspec.yaml and the file in the tree is the one in branding/fonts/.
#   5. the OFL text asset is the one in branding/fonts/;
#   6. no RustDesk in ProductName, FileDescription, InternalName, OriginalFilename of Runner.rc and Cargo.toml;
#   7. currentThemeMode() has no light, system or preference branch (dark only).
# The strings of the built exe are checked by the build job (Task 9), not here.
# Exit: 0 clean, 1 a check failed (each problem printed), 2 usage error.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${1:-$ROOT/work}"
INVENTORY="$ROOT/docs/UPSTREAM-INVENTORY.md"
[ -d "$WORK/flutter/lib" ] || { echo "usage: scripts/check-branding.sh [work-dir]  (no flutter/lib in $WORK)" >&2; exit 2; }
[ -f "$INVENTORY" ] || { echo "check-branding: $INVENTORY is missing" >&2; exit 2; }

fail=0
problem() { echo "check-branding: $*" >&2; fail=1; }

# 1. Colour literals, also with spaces or line breaks after `Color(`.
while IFS= read -r hit; do
  problem "colour literal outside oinap_theme.g.dart: $hit"
done < <(python3 -I - "$WORK" <<'PY'
import pathlib, re, sys
work = pathlib.Path(sys.argv[1])
pattern = re.compile(r"Color\(\s*0[xX]")
for path in sorted((work / "flutter/lib").rglob("*.dart")):
    if path.as_posix().endswith("/lib/oinap/oinap_theme.g.dart"):
        continue
    text = path.read_text(encoding="utf-8")
    for m in pattern.finditer(text):
        line = text.count("\n", 0, m.start()) + 1
        print(f"{path.relative_to(work).as_posix()}:{line}")
PY
)

# 2. Upstream logos. The list is the sha256 block of the inventory: "<64 hex>  <path>".
hashes="$(awk '/^```sha256$/{on=1;next} /^```$/{on=0} on && /^[0-9a-f]{64}  /{print $1}' "$INVENTORY")"
[ -n "$hashes" ] || { echo "check-branding: no sha256 list in $INVENTORY" >&2; exit 2; }
for dir in flutter/assets res flutter/windows/runner/resources; do
  [ -d "$WORK/$dir" ] || continue
  while IFS= read -r -d '' f; do
    sum="$(sha256sum "$f" | cut -d' ' -f1)"
    if grep -qx "$sum" <<< "$hashes"; then
      problem "upstream logo still in the tree: ${f#"$WORK"/}"
    fi
  done < <(find "$WORK/$dir" -type f -print0)
done

# 3. Generated theme.
theme="$WORK/flutter/lib/oinap/oinap_theme.g.dart"
if [ ! -f "$theme" ]; then
  problem "flutter/lib/oinap/oinap_theme.g.dart is missing"
elif ! python3 -I "$ROOT/scripts/gen-theme.py" "$ROOT/branding/tokens.json" | cmp -s - "$theme"; then
  problem "oinap_theme.g.dart differs from scripts/gen-theme.py branding/tokens.json; regenerate it"
fi

# 4. Font.
grep -q 'family: Golos Text' "$WORK/flutter/pubspec.yaml" || problem "pubspec.yaml does not declare the Golos Text family"
font="$WORK/flutter/assets/oinap/GolosText-Variable.ttf"
if [ ! -f "$font" ]; then
  problem "flutter/assets/oinap/GolosText-Variable.ttf is missing"
elif ! cmp -s "$font" "$ROOT/branding/fonts/GolosText-Variable.ttf"; then
  problem "flutter/assets/oinap/GolosText-Variable.ttf differs from branding/fonts/GolosText-Variable.ttf (run scripts/gen-icons.sh)"
fi

# 5. Licence texts shipped in the app.
ofl="$WORK/flutter/assets/oinap/OFL-GolosText.txt"
if [ ! -f "$ofl" ]; then
  problem "flutter/assets/oinap/OFL-GolosText.txt is missing"
elif ! cmp -s "$ofl" "$ROOT/branding/fonts/OFL-GolosText.txt"; then
  problem "flutter/assets/oinap/OFL-GolosText.txt differs from branding/fonts/OFL-GolosText.txt (run scripts/gen-icons.sh)"
fi

# 6. Windows exe version resource: no RustDesk in the product identity (CompanyName and LegalCopyright
#    keep the upstream copyright on purpose).
identity='(ProductName|FileDescription|InternalName|OriginalFilename)'
for f in flutter/windows/runner/Runner.rc Cargo.toml; do
  [ -f "$WORK/$f" ] || continue
  while IFS= read -r hit; do
    problem "exe metadata names RustDesk: $f:$hit"
  done < <(grep -inE "^[[:space:]]*(VALUE[[:space:]]+\"$identity\"|$identity[[:space:]]*=).*rustdesk" "$WORK/$f" || true)
done

# 7. Dark only: currentThemeMode() must not have a light, system or preference branch.
if [ -f "$WORK/flutter/lib/common.dart" ]; then
  if ! python3 -I - "$WORK/flutter/lib/common.dart" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r"static ThemeMode currentThemeMode\(\)\s*(?:=>(.*?);|\{(.*?)\n  \})", text, re.S)
if not m:
    sys.exit("currentThemeMode() not found")
body = m.group(1) or m.group(2) or ""
if re.search(r"ThemeMode\.(light|system)|Brightness|Preference|preference", body):
    sys.exit("currentThemeMode() has a light, system or preference branch")
PY
  then
    problem "flutter/lib/common.dart: currentThemeMode() must return ThemeMode.dark only"
  fi
fi

[ "$fail" -eq 0 ] || exit 1
echo "check-branding: OK"
