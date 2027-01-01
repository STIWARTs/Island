#!/usr/bin/env bash
set -euo pipefail

BIN="${1:-target/release/poni}"

echo "[1/4] Checking D-Bus XML consistency"
diff -u crates/poni/dbus/com.oyenza.Cutie1.xml gnome-extension/dbus/com.oyenza.Cutie1.xml

echo "[2/4] Checking GJS module syntax"
gjs -m -c "1;" >/dev/null 2>&1 || true
CHECK_JS="$(mktemp /tmp/cutie-syntax.XXXXXX.mjs)"
trap 'rm -f "$CHECK_JS"' EXIT
cat > "$CHECK_JS" << 'JSEOF'
import GLib from 'gi://GLib';
import { DBUS_NAME, EXPECTED_PROTOCOL_MAJOR } from 'file://ROOT/gnome-extension/dbusClient.js';
if (DBUS_NAME !== 'com.oyenza.Cutie' || EXPECTED_PROTOCOL_MAJOR !== 1)
    throw new Error('unexpected D-Bus constants');
print('  dbusClient.js loaded cleanly');
JSEOF
sed -i "s|ROOT|$(pwd)|g" "$CHECK_JS"
gjs -m "$CHECK_JS"
rm -f "$CHECK_JS"
if command -v node >/dev/null 2>&1; then
    for f in gnome-extension/*.js; do
        echo "  node --check: $f"
        node --check "$f"
    done
else
    for f in gnome-extension/*.js; do
        echo "  non-empty check: $f"
        [[ -s "$f" ]]
    done
fi

echo "[3/4] Running GJS async D-Bus client integration test"
TMP_HOME="$(mktemp -d /tmp/cutie-gjs-test.XXXXXX)"
trap 'rm -rf "$TMP_HOME"' EXIT
dbus-run-session -- env PONI_HOME="$TMP_HOME" bash -euo pipefail -c "
    '$BIN' &
    PID=\$!
    trap 'kill -TERM \$PID 2>/dev/null || true; wait \$PID 2>/dev/null || true' EXIT
    gjs -m tools/test-gjs-dbus.js
    wait \$PID
"

echo "[4/4] Packing and validating GNOME extension archive"
TMP_OUT="$(mktemp -d /tmp/cutie-pack.XXXXXX)"
trap 'rm -rf "$TMP_HOME" "$TMP_OUT"' EXIT
gnome-extensions pack --force --out-dir="$TMP_OUT" \
    --extra-source=dbusClient.js \
    --extra-source=islandActor.js \
    --extra-source=dbus \
    --extra-source=README.md \
    gnome-extension
ZIP="$TMP_OUT/cutie@oyenza.com.shell-extension.zip"
[[ -f "$ZIP" ]]
echo "  packed: $ZIP"
python3 -c "
import zipfile, sys
with zipfile.ZipFile('$ZIP') as z:
    names = z.namelist()
    print('  contents:', ', '.join(sorted(names)))
    for bad in names:
        if bad.endswith(('.so', '.exe', '.deb', 'poni')):
            sys.exit(f'forbidden binary in extension zip: {bad}')
    assert 'metadata.json' in names
    assert 'extension.js' in names
    assert 'dbusClient.js' in names
    assert 'islandActor.js' in names
    assert 'dbus/com.oyenza.Cutie1.xml' in names
"
echo "All Phase 3 extension checks passed."
