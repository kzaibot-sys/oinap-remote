#!/usr/bin/env bash
# Fixture tests for scripts/check-l10n.py and scripts/check-branding.sh. They need the applied tree
# (work/, scripts/apply.sh) for a clean branding fixture and the upstream logo to plant.
#
#   1. check-l10n: the real strings pass; a missing key, an exclamation mark, a banned phrase and
#      an empty value fail; a long Kazakh string only warns;
#   2. check-branding: the applied tree passes; a colour literal, a planted upstream logo, a stale
#      generated theme, a missing font declaration and a different font file each fail.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${OINAP_WORK:-$ROOT/work}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
LOG="$TMP/log"

fail() { echo "test-branding: FAIL: $*" >&2; [ -f "$LOG" ] && sed 's/^/  | /' "$LOG" >&2; exit 1; }
pass() { echo "test-branding: ok - $*"; }
# expect_fail DESCRIPTION COMMAND...: the command must exit 1.
expect_fail() {
  local what="$1"; shift
  if "$@" > "$LOG" 2>&1; then fail "$what: expected a failure"; fi
}

# --- check-l10n ---
L10N="$ROOT/scripts/check-l10n.py"
LANGS="$ROOT/overlay/libs/oinap/lang"
python3 -I "$L10N" "$LANGS" > "$LOG" 2>&1 || fail "check-l10n on the real strings"
pass "check-l10n accepts the real strings"

mutate() { # mutate FILE JSON-PATCH-PYTHON: copy lang/ to $TMP/lang and edit one file
  rm -rf "$TMP/lang"; cp -r "$LANGS" "$TMP/lang"
  python3 -I - "$TMP/lang/$1" "$2" <<'PY'
import json, sys
path, code = sys.argv[1], sys.argv[2]
data = json.load(open(path, encoding="utf-8"))
exec(code)
json.dump(data, open(path, "w", encoding="utf-8"), ensure_ascii=False, indent=2)
PY
}
mutate kk.json 'del data["oinap.viewOnly"]'
expect_fail "missing key" python3 -I "$L10N" "$TMP/lang"
grep -q 'missing key oinap.viewOnly' "$LOG" || fail "missing key not named"
mutate en.json 'data["oinap.viewOnly"] = "View only!"'
expect_fail "exclamation mark" python3 -I "$L10N" "$TMP/lang"
mutate ru.json 'data["oinap.viewOnly"] = "Добро пожаловать"'
expect_fail "banned phrase" python3 -I "$L10N" "$TMP/lang"
mutate kk.json 'data["oinap.viewOnly"] = " "'
expect_fail "empty value" python3 -I "$L10N" "$TMP/lang"
pass "check-l10n rejects a missing key, !, a banned phrase and an empty value"
mutate kk.json 'data["oinap.viewOnly"] = "Тек көру " * 4'
python3 -I "$L10N" "$TMP/lang" > "$LOG" 2>&1 || fail "a long Kazakh string must only warn"
grep -q 'warning: kk: oinap.viewOnly' "$LOG" || fail "no warning for the long Kazakh string"
pass "check-l10n warns about a Kazakh string over 40 % longer than the Russian one"

cp -r "$LANGS" "$TMP/dup"
python3 -I - "$TMP/dup/en.json" <<'PY'
import sys
path = sys.argv[1]
text = open(path, encoding="utf-8").read().rstrip().rstrip("}").rstrip()
open(path, "w", encoding="utf-8").write(text + ',\n  "oinap.viewOnly": "Again"\n}\n')
PY
expect_fail "duplicate key" python3 -I "$L10N" "$TMP/dup"
grep -q 'duplicate key oinap.viewOnly' "$LOG" || fail "duplicate key not named"
pass "check-l10n rejects a duplicate JSON key"

# --- check-branding ---
if [ ! -d "$WORK/.git" ] || [ ! -f "$WORK/flutter/lib/oinap/oinap_theme.g.dart" ]; then
  echo "test-branding: work/ is not applied (scripts/apply.sh); check-branding fixtures skipped" >&2
  exit 0
fi
CHECK="$ROOT/scripts/check-branding.sh"
"$CHECK" "$WORK" > "$LOG" 2>&1 || fail "check-branding on the applied tree"
pass "check-branding accepts the applied tree"

FX="$TMP/tree"
mkdir -p "$FX/flutter/lib/oinap" "$FX/flutter/assets/oinap" "$FX/res"
cp "$WORK/flutter/lib/oinap/oinap_theme.g.dart" "$FX/flutter/lib/oinap/"
cp "$WORK/flutter/pubspec.yaml" "$FX/flutter/"
cp "$WORK/flutter/assets/oinap/GolosText-Variable.ttf" "$FX/flutter/assets/oinap/"
cp "$WORK/flutter/assets/oinap/OFL-GolosText.txt" "$FX/flutter/assets/oinap/"
"$CHECK" "$FX" > "$LOG" 2>&1 || fail "check-branding on the fixture tree"

echo "const c = Color(0xFF123456);" > "$FX/flutter/lib/bad.dart"
expect_fail "colour literal" "$CHECK" "$FX"
grep -q 'colour literal outside oinap_theme.g.dart: flutter/lib/bad.dart:1' "$LOG" || fail "colour literal not reported"
rm "$FX/flutter/lib/bad.dart"
printf 'const c = Color(\n    0xFF123456);\nconst d = Color( 0x11223344);\n' > "$FX/flutter/lib/bad2.dart"
expect_fail "colour literal split over lines" "$CHECK" "$FX"
grep -q 'bad2.dart:1' "$LOG" && grep -q 'bad2.dart:3' "$LOG" || fail "spaced or multi-line colour literals not reported"
rm "$FX/flutter/lib/bad2.dart"
pass "check-branding rejects a colour literal outside the theme, also with spaces or line breaks"

mkdir -p "$FX/flutter/windows/runner"
cp "$WORK/flutter/windows/runner/Runner.rc" "$FX/flutter/windows/runner/"
cp "$WORK/Cargo.toml" "$FX/"
"$CHECK" "$FX" > "$LOG" 2>&1 || fail "check-branding with the exe metadata"
sed -i 's/VALUE "ProductName", "Oinap Remote"/VALUE "ProductName", "RustDesk"/' "$FX/flutter/windows/runner/Runner.rc"
expect_fail "exe metadata in Runner.rc" "$CHECK" "$FX"
grep -q 'Runner.rc' "$LOG" || fail "Runner.rc metadata not reported"
cp "$WORK/flutter/windows/runner/Runner.rc" "$FX/flutter/windows/runner/"
sed -i 's/^FileDescription = .*/FileDescription = "RustDesk Remote Desktop"/' "$FX/Cargo.toml"
expect_fail "exe metadata in Cargo.toml" "$CHECK" "$FX"
grep -q 'Cargo.toml' "$LOG" || fail "Cargo.toml metadata not reported"
cp "$WORK/Cargo.toml" "$FX/"
pass "check-branding rejects RustDesk in the exe version resource (Runner.rc, winres)"

cp "$WORK/flutter/lib/common.dart" "$FX/flutter/lib/common.dart"
"$CHECK" "$FX" > "$LOG" 2>&1 || fail "check-branding with the patched common.dart"
python3 -I - "$FX/flutter/lib/common.dart" <<'PY'
import sys
p = sys.argv[1]
s = open(p, encoding="utf-8").read()
s = s.replace("static ThemeMode currentThemeMode() => ThemeMode.dark;", "static ThemeMode currentThemeMode() {\n    if (DateTime.now().hour > 8) return ThemeMode.light;\n    return ThemeMode.dark;\n  }", 1)
open(p, "w", encoding="utf-8").write(s)
PY
expect_fail "light branch" "$CHECK" "$FX"
grep -q 'currentThemeMode' "$LOG" || fail "light branch not reported"
cp "$WORK/flutter/lib/common.dart" "$FX/flutter/lib/common.dart"
pass "check-branding rejects a light branch in currentThemeMode"

git -C "$WORK" show upstream-base:res/icon.png > "$FX/res/icon.png"
expect_fail "upstream logo" "$CHECK" "$FX"
grep -q 'upstream logo still in the tree: res/icon.png' "$LOG" || fail "upstream logo not reported"
rm "$FX/res/icon.png"
pass "check-branding rejects an upstream logo (sha256)"

echo "// edited" >> "$FX/flutter/lib/oinap/oinap_theme.g.dart"
expect_fail "stale theme" "$CHECK" "$FX"
grep -q 'oinap_theme.g.dart differs' "$LOG" || fail "stale theme not reported"
cp "$WORK/flutter/lib/oinap/oinap_theme.g.dart" "$FX/flutter/lib/oinap/"
pass "check-branding rejects a hand-edited generated theme"

sed -i 's/family: Golos Text/family: Other/' "$FX/flutter/pubspec.yaml"
expect_fail "font declaration" "$CHECK" "$FX"
cp "$WORK/flutter/pubspec.yaml" "$FX/flutter/"
head -c 100 /dev/zero >> "$FX/flutter/assets/oinap/GolosText-Variable.ttf"
expect_fail "font file" "$CHECK" "$FX"
pass "check-branding rejects a missing font declaration and a different font file"
echo "test-branding: all fixtures passed"
