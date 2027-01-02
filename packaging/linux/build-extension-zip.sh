#!/usr/bin/env bash
set -euo pipefail

OUT_DIR="${1:-dist}"
mkdir -p "$OUT_DIR"

gnome-extensions pack --force --out-dir="$OUT_DIR" \
    --extra-source=dbusClient.js \
    --extra-source=islandActor.js \
    --extra-source=monitorHelpers.js \
    --extra-source=motionHelpers.js \
    --extra-source=uiHelpers.js \
    --extra-source=icons \
    --extra-source=dbus \
    --extra-source=README.md \
    gnome-extension

ZIP_PATH="${OUT_DIR}/cutie@cutie.local.shell-extension.zip"
if [[ ! -f "$ZIP_PATH" ]]; then
    echo "error: expected archive not found: $ZIP_PATH" >&2
    exit 1
fi

python3 -c "
import zipfile, sys
with zipfile.ZipFile('$ZIP_PATH') as z:
    for name in z.namelist():
        if name.endswith(('.so', '.exe', '.deb')) or name == 'poni':
            sys.exit(f'forbidden binary in extension zip: {name}')
"

echo "Built: $ZIP_PATH"
