#!/usr/bin/env python3
"""Export exact 24x24 vector SVG icons from crates/poni/src/icons.rs
into gnome-extension/icons/ as non-symbolic SVGs.

Using non-symbolic SVGs avoids GNOME St's symbolic icon recolorer filling
closed stroked paths (Calendar, Tray, Gauge, Coffee, Gear, etc.).
Variants:
  - <name>.svg        white (#FFFFFF) for dark themes
  - <name>-dark.svg   near-black (#1D1D1F) / espresso (#2B1B10) for light/button surfaces
  - <name>-accent.svg accent-tinted icons for active indicators
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
ICONS_RS = ROOT / "crates" / "poni" / "src" / "icons.rs"
OUT_DIR = ROOT / "gnome-extension" / "icons"

WANTED = {
    "Play": "play",
    "Pause": "pause",
    "Next": "next",
    "Prev": "prev",
    "Music": "music",
    "Lyrics": "lyrics",
    "Timer": "timer",
    "Coffee": "coffee",
    "Tray": "tray",
    "ListChecks": "list-checks",
    "Check": "check",
    "CheckCircle": "check-circle",
    "Circle": "circle",
    "Plus": "plus",
    "Minus": "minus",
    "Close": "close",
    "Calendar": "calendar",
    "Clock": "clock",
    "Cpu": "cpu",
    "Memory": "memory",
    "Disk": "disk",
    "Battery": "battery",
    "Bolt": "bolt",
    "Bluetooth": "bluetooth",
    "Volume": "volume",
    "VolumeLow": "volume-low",
    "VolumeMute": "volume-mute",
    "Pin": "pin",
    "PinFill": "pin-fill",
    "Folder": "folder",
    "File": "file",
    "Trash": "trash",
    "Reset": "reset",
    "Gear": "gear",
    "Gauge": "gauge",
    "Addons": "addons",
    "Open": "open",
}

def render_svg(parts, color: str) -> str:
    elements = []
    for kind, d in parts:
        if kind == "s":
            elements.append(
                f'  <path d="{d}" fill="none" stroke="{color}" '
                f'stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>'
            )
        else:
            elements.append(f'  <path d="{d}" fill="{color}"/>')
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" '
        'viewBox="0 0 24 24">\n'
        + "\n".join(elements)
        + "\n</svg>\n"
    )

def main() -> int:
    src = ICONS_RS.read_text(encoding="utf-8")

    consts = {}
    for m in re.finditer(r'const\s+([A-Z0-9_]+)\s*:\s*&str\s*=\s*"([^"]*)";', src):
        consts[m.group(1)] = m.group(2)

    fn_start = src.index("pub fn parts(icon: Icon)")
    body_start = src.index("match icon {", fn_start) + len("match icon {")
    depth = 1
    i = body_start
    while i < len(src) and depth > 0:
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
        i += 1
    body = src[body_start:i - 1]

    # Remove old *-symbolic.svg files so nothing stale remains.
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for old in OUT_DIR.glob("*-symbolic.svg"):
        old.unlink()

    exported = 0
    accent_colors = {
        "bolt": "#30D158",
        "pin-fill": "#0A84FF",
        "check-circle": "#0A84FF",
    }

    for variant, fname in WANTED.items():
        pat = re.compile(rf'\b{variant}\s*=>\s*p!\[(.*?)\]\s*,', re.DOTALL)
        m = pat.search(body)
        if not m:
            print(f"error: icon variant {variant} not found in icons.rs", file=sys.stderr)
            return 1
        expr = m.group(1)
        parts = []
        for pm in re.finditer(r'\b(s|f)\(\s*(?:"([^"]*)"|([A-Z0-9_]+))\s*\)', expr):
            kind = pm.group(1)
            d = pm.group(2) if pm.group(2) is not None else consts[pm.group(3)]
            parts.append((kind, d))
        if not parts:
            print(f"error: no path parts parsed for {variant}", file=sys.stderr)
            return 1

        (OUT_DIR / f"{fname}.svg").write_text(render_svg(parts, "#FFFFFF"), encoding="utf-8")
        exported += 1
        if fname in {"play", "pause"}:
            (OUT_DIR / f"{fname}-dark.svg").write_text(render_svg(parts, "#000000"), encoding="utf-8")
            exported += 1
        if fname in accent_colors:
            (OUT_DIR / f"{fname}-accent.svg").write_text(render_svg(parts, accent_colors[fname]), encoding="utf-8")
            exported += 1
        # Espresso variant for the light Oyen theme.
        (OUT_DIR / f"{fname}-oyen.svg").write_text(render_svg(parts, "#2B1B10"), encoding="utf-8")
        exported += 1

    print(f"Exported {exported} non-symbolic SVG icons to {OUT_DIR}")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
