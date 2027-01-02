#!/usr/bin/env bash
set -euo pipefail

BIN="${1:-target/release/poni}"

echo "[1/4] Checking D-Bus XML consistency"
diff -u crates/poni/dbus/com.oyenza.Cutie1.xml gnome-extension/dbus/com.oyenza.Cutie1.xml

echo "[2/5] Checking GSettings schema compilation"
TMP_SCHEMA_OUT="$(mktemp -d /tmp/cutie-schema.XXXXXX)"
glib-compile-schemas --targetdir="$TMP_SCHEMA_OUT" gnome-extension/schemas
[[ -f "$TMP_SCHEMA_OUT/gschemas.compiled" ]]
rm -rf "$TMP_SCHEMA_OUT"

echo "[3/5] Checking GJS module syntax and prefs isolation"
if grep -qE "gi://(St|Clutter|Meta|Shell)\b" gnome-extension/prefs.js; then
    echo "error: prefs.js must not import Shell-only modules (St, Clutter, Meta, Shell)" >&2
    exit 1
fi
CHECK_JS="$(mktemp /tmp/cutie-syntax.XXXXXX.mjs)"
trap 'rm -f "$CHECK_JS"' EXIT
cat > "$CHECK_JS" << 'JSEOF'
import GLib from 'gi://GLib';
import { DBUS_NAME, EXPECTED_PROTOCOL_MAJOR } from 'file://ROOT/gnome-extension/dbusClient.js';
import {
    buildMonitorChoices,
    clampExpandedActorX,
    computeIslandCenterX,
    findSelectedChoiceIndex,
    parseCenter,
    resolveMonitor,
} from 'file://ROOT/gnome-extension/monitorHelpers.js';
if (DBUS_NAME !== 'com.oyenza.Cutie' || EXPECTED_PROTOCOL_MAJOR !== 1)
    throw new Error('unexpected D-Bus constants');

const monitors = [
    { index: 0, x: 0, y: 0, width: 1920, height: 1080 },
    { index: 1, x: 1920, y: 0, width: 1920, height: 1080 },
];
const map = { 'eDP-1': 0, 'HDMI-1': 1 };
const lookup = c => (c in map ? map[c] : -1);
if (resolveMonitor(monitors, 0, { mode: 'external' }, lookup).index !== 1)
    throw new Error('expected external monitor 1');
if (resolveMonitor([monitors[0]], 0, { mode: 'external', connector: 'HDMI-1' }, lookup).index !== 0)
    throw new Error('expected fallback to primary when external unplugged');
if (resolveMonitor(monitors, 0, { mode: 'connector', connector: 'DP-9', center: '2880,540' }, lookup).index !== 1)
    throw new Error('expected center fallback to monitor 1');
if (parseCenter('bad') !== null || parseCenter('100,200')[0] !== 100)
    throw new Error('unexpected parseCenter result');
if (computeIslandCenterX(monitors[1], 0.5, 84) !== 2880)
    throw new Error('expected center X 2880 on secondary monitor');
if (clampExpandedActorX(1920, 620, 18, monitors[1]) !== 1902)
    throw new Error('expected left edge clamp on secondary monitor');
if (clampExpandedActorX(3840, 620, 18, monitors[1]) !== 3202)
    throw new Error('expected right edge clamp on secondary monitor');
const choices = buildMonitorChoices(
    [{ connector: 'eDP-1', x: 0, y: 0, width: 1920, height: 1080 }],
    'connector',
    'HDMI-1',
    '2880,540'
);
if (findSelectedChoiceIndex(choices, 'connector', 'HDMI-1') !== 3)
    throw new Error('expected disconnected saved connector preserved');
if (!choices[3].label.includes('disconnected'))
    throw new Error('expected disconnected label');
print('  dbusClient.js and monitorHelpers.js verified cleanly');
JSEOF
sed -i "s|ROOT|$(pwd)|g" "$CHECK_JS"
gjs -m "$CHECK_JS"
rm -f "$CHECK_JS"
# Verify pure Cairo helpers inside uiHelpers.js execute with no missing symbols (e.g. roundedRect).
QR_CHECK_JS="$(mktemp /tmp/cutie-qr.XXXXXX.mjs)"
grep -v "^import .* from 'gi://" gnome-extension/uiHelpers.js > "$QR_CHECK_JS"
cat >> "$QR_CHECK_JS" << 'QREOF'
let qrRects = 0;
let qrFilled = 0;
const mockCr = {
    newPath() {},
    arc() {},
    closePath() {},
    setSourceRGBA() {},
    rectangle() { qrRects++; },
    fill() { qrFilled++; },
};
roundedRect(mockCr, 0, 0, 96, 96, 10);
drawQrCode(mockCr, 0, 0, 96, ['101', '010', '101']);
if (qrRects !== 5 || qrFilled !== 2)
    throw new Error(`unexpected drawQrCode counts: rects=${qrRects} fills=${qrFilled}`);
print('  uiHelpers.js drawQrCode and roundedRect verified cleanly');
QREOF
gjs -m "$QR_CHECK_JS"
rm -f "$QR_CHECK_JS"
MOTION_CHECK_JS="$(mktemp /tmp/cutie-motion.XXXXXX.mjs)"
cat > "$MOTION_CHECK_JS" << 'MOTEOF'
import {
    IslandMorph,
    Spring,
    contentTransform,
    hoverLiftGeom,
    outgoingLeft,
    pageTransitionFrame,
    tabOrderIndex,
} from 'file://ROOT/gnome-extension/motionHelpers.js';

const b = new Spring(0, 420, 30);
b.setTarget(100);
let max = 0;
for (let i = 0; i < 180; i++) {
    b.step(1 / 60);
    max = Math.max(max, b.value);
}
if (!b.isSettled() || b.value !== 100 || !(max > 100 && max < 115))
    throw new Error(`unexpected bouncy spring: val=${b.value} max=${max}`);

const m = new IslandMorph({ w: 84, h: 30, r: 14 });
m.setTarget({ w: 620, h: 332, r: 28 }, 0, true);
for (let i = 0; i < 6; i++)
    m.step(1 / 60, (i + 1) / 60);
const mid = m.current();
if (!(mid.w / 620 > mid.h / 332))
    throw new Error(`expected width to lead height while growing: w=${mid.w} h=${mid.h}`);
for (let i = 6; i < 120; i++)
    m.step(1 / 60, (i + 1) / 60);
if (!m.settled())
    throw new Error('IslandMorph did not settle within 2s');

const pMid = pageTransitionFrame(0.3, 1);
if (!(pMid.outAlpha > 0 && pMid.inAlpha > 0 && pMid.outX < 0 && pMid.inX > 0))
    throw new Error(`unexpected page transition midpoint: ${JSON.stringify(pMid)}`);
if (tabOrderIndex('today') >= tabOrderIndex('settings'))
    throw new Error('expected today before settings');
if (outgoingLeft(0) !== 1 || outgoingLeft(1) !== 0)
    throw new Error('unexpected outgoingLeft bounds');
const lift = hoverLiftGeom({ w: 84, h: 30, r: 14 }, false);
if (lift.w !== 96 || lift.h !== 34)
    throw new Error(`unexpected hover lift: ${JSON.stringify(lift)}`);
const cxf = contentTransform(0, false);
if (cxf.scale !== 0.94 || cxf.offsetY !== -6)
    throw new Error(`unexpected contentTransform: ${JSON.stringify(cxf)}`);
print('  motionHelpers.js springs and page transitions verified cleanly');
MOTEOF
sed -i "s|ROOT|$(pwd)|g" "$MOTION_CHECK_JS"
gjs -m "$MOTION_CHECK_JS"
rm -f "$MOTION_CHECK_JS"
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

echo "[4/5] Running GJS async D-Bus client integration test"
TMP_HOME="$(mktemp -d /tmp/cutie-gjs-test.XXXXXX)"
trap 'rm -rf "$TMP_HOME"' EXIT
dbus-run-session -- env PONI_HOME="$TMP_HOME" bash -euo pipefail -c "
    '$BIN' &
    PID=\$!
    trap 'kill -TERM \$PID 2>/dev/null || true; wait \$PID 2>/dev/null || true' EXIT
    gjs -m tools/test-gjs-dbus.js
    wait \$PID
"

echo "[5/5] Packing and validating GNOME extension archive"
TMP_OUT="$(mktemp -d /tmp/cutie-pack.XXXXXX)"
trap 'rm -rf "$TMP_HOME" "$TMP_OUT"' EXIT
gnome-extensions pack --force --out-dir="$TMP_OUT" \
    --extra-source=dbusClient.js \
    --extra-source=islandActor.js \
    --extra-source=monitorHelpers.js \
    --extra-source=motionHelpers.js \
    --extra-source=uiHelpers.js \
    --extra-source=icons \
    --extra-source=dbus \
    --extra-source=README.md \
    gnome-extension
ZIP="$TMP_OUT/cutie@cutie.local.shell-extension.zip"
[[ -f "$ZIP" ]]
echo "  packed: $ZIP"
python3 -c "
import zipfile, sys
with zipfile.ZipFile('$ZIP') as z:
    names = z.namelist()
    print('  contents count:', len(names))
    for bad in names:
        if bad.endswith(('.so', '.exe', '.deb', 'poni')):
            sys.exit(f'forbidden binary in extension zip: {bad}')
    for required in [
        'metadata.json',
        'extension.js',
        'prefs.js',
        'dbusClient.js',
        'islandActor.js',
        'monitorHelpers.js',
        'uiHelpers.js',
        'icons/music.svg',
        'icons/music-oyen.svg',
        'icons/timer.svg',
        'icons/gear.svg',
        'icons/calendar.svg',
        'dbus/com.oyenza.Cutie1.xml',
        'schemas/org.gnome.shell.extensions.cutie.gschema.xml',
    ]:
        assert required in names, f'missing {required}'
"
echo "All extension checks passed."
