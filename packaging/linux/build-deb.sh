#!/usr/bin/env bash
set -euo pipefail

BIN="${1:-target/release/poni}"
OUT_DIR="${2:-dist}"

if [[ ! -x "$BIN" ]]; then
    echo "error: release binary not found or not executable: $BIN" >&2
    exit 1
fi

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$VERSION" ]]; then
    echo "error: failed to read workspace version from Cargo.toml" >&2
    exit 1
fi

ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
PKG_NAME="cutie-backend"
STAGE="$(mktemp -d /tmp/cutie-deb.XXXXXX)"
trap 'rm -rf "$STAGE"' EXIT

ROOT="$STAGE/${PKG_NAME}_${VERSION}_${ARCH}"
mkdir -p \
    "$ROOT/DEBIAN" \
    "$ROOT/usr/bin" \
    "$ROOT/usr/share/dbus-1/services" \
    "$ROOT/usr/lib/systemd/user" \
    "$ROOT/usr/share/fonts/truetype/cutie" \
    "$ROOT/usr/share/doc/${PKG_NAME}"
find "$ROOT" -type d -exec chmod 0755 {} +

install -m 0755 "$BIN" "$ROOT/usr/bin/poni"
install -m 0644 packaging/linux/com.oyenza.Cutie.service \
    "$ROOT/usr/share/dbus-1/services/com.oyenza.Cutie.service"
install -m 0644 packaging/linux/cutie.service \
    "$ROOT/usr/lib/systemd/user/cutie.service"
if [[ -d crates/poni/res/fonts ]]; then
    install -m 0644 crates/poni/res/fonts/Outfit-*.ttf "$ROOT/usr/share/fonts/truetype/cutie/"
    if [[ -f crates/poni/res/fonts/OFL.txt ]]; then
        install -m 0644 crates/poni/res/fonts/OFL.txt "$ROOT/usr/share/doc/${PKG_NAME}/Outfit-OFL.txt"
    fi
fi
if [[ -f LICENSE ]]; then
    install -m 0644 LICENSE "$ROOT/usr/share/doc/${PKG_NAME}/LICENSE"
fi
if [[ -f THIRD-PARTY-NOTICES.txt ]]; then
    install -m 0644 THIRD-PARTY-NOTICES.txt "$ROOT/usr/share/doc/${PKG_NAME}/THIRD-PARTY-NOTICES.txt"
fi

INSTALLED_KB="$(du -sk "$ROOT/usr" | awk '{print $1}')"

cat > "$ROOT/DEBIAN/control" << EOF
Package: ${PKG_NAME}
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libc6, libdbus-1-3
Recommends: curl
Maintainer: Cutie Maintainers <https://github.com/STIWARTs/Island>
Homepage: https://github.com/STIWARTs/Island
Description: Cutie Linux backend (session D-Bus service)
 Provides the Rust backend service for Cutie (Dynamic Island) on Linux.
 Exposes com.oyenza.Cutie1 on the user session D-Bus for Focus, Tasks,
 MPRIS media controls, LRCLIB and local lyrics, System status, Shelf, and Caffeine.
 The GNOME Shell extension is packaged and installed separately.
EOF

cat > "$ROOT/DEBIAN/postrm" << 'EOF'
#!/bin/sh
set -e
# User data under ~/.config/cutie and ~/.local/share/cutie is preserved on removal.
exit 0
EOF
chmod 0755 "$ROOT/DEBIAN/postrm"

mkdir -p "$OUT_DIR"
DEB_PATH="${OUT_DIR}/${PKG_NAME}_${VERSION}_${ARCH}.deb"
dpkg-deb --build --root-owner-group "$ROOT" "$DEB_PATH"
echo "Built: $DEB_PATH"
