// Shared visual primitives matching Cutie's Windows/macOS design tokens
// (crates/poni-core/src/geom.rs, crates/poni-core/src/look.rs, crates/poni/src/island.rs).

import Gio from 'gi://Gio';
import St from 'gi://St';

export const SHOULDER = 9.0;
export const PILL_TOP_GAP = 6.0;

// Exact colours from poni_core::look and poni_core::geom::palette.
export const THEME_LOOKS = {
    classic: {
        ground: [0.0, 0.0, 0.0, 1.0],
        border: [1.0, 1.0, 1.0, 0.07],
        ink: [1.0, 1.0, 1.0, 0.96],
        accent: [0.039, 0.518, 1.0, 1.0], // #0A84FF
        orange: [1.0, 0.624, 0.039, 1.0], // #FF9F0A
        green: [0.188, 0.820, 0.345, 1.0], // #30D158
        red: [1.0, 0.271, 0.227, 1.0], // #FF453A
        blue: [0.039, 0.518, 1.0, 1.0], // #0A84FF
        purple: [0.749, 0.353, 0.949, 1.0], // #BF5AF2
        cyan: [0.353, 0.784, 0.980, 1.0], // #5AC8FA
        track: [1.0, 1.0, 1.0, 0.14],
        light: false,
        floating: false,
    },
    oyen: {
        ground: [1.0, 0.945, 0.871, 1.0], // #FFF1DE
        border: [0.55, 0.30, 0.10, 0.22],
        ink: [0.169, 0.106, 0.063, 1.0], // #2B1B10
        accent: [0.957, 0.541, 0.165, 1.0], // Oyen orange
        orange: [0.957, 0.541, 0.165, 1.0],
        green: [0.176, 0.706, 0.353, 1.0],
        red: [0.898, 0.282, 0.302, 1.0],
        blue: [0.184, 0.486, 0.965, 1.0],
        purple: [0.647, 0.322, 0.847, 1.0],
        cyan: [0.165, 0.647, 0.839, 1.0],
        track: [0.169, 0.106, 0.063, 0.14],
        light: true,
        floating: false,
    },
    glass: {
        ground: [0.11, 0.11, 0.12, 0.84], // #1C1C1E translucent
        border: [1.0, 1.0, 1.0, 0.12],
        ink: [1.0, 1.0, 1.0, 0.96],
        accent: [0.039, 0.518, 1.0, 1.0],
        orange: [1.0, 0.624, 0.039, 1.0],
        green: [0.188, 0.820, 0.345, 1.0],
        red: [1.0, 0.271, 0.227, 1.0],
        blue: [0.039, 0.518, 1.0, 1.0],
        purple: [0.749, 0.353, 0.949, 1.0],
        cyan: [0.353, 0.784, 0.980, 1.0],
        track: [1.0, 1.0, 1.0, 0.16],
        light: false,
        floating: false,
    },
    pill: {
        ground: [0.0, 0.0, 0.0, 1.0],
        border: [1.0, 1.0, 1.0, 0.10],
        ink: [1.0, 1.0, 1.0, 0.96],
        accent: [0.039, 0.518, 1.0, 1.0],
        orange: [1.0, 0.624, 0.039, 1.0],
        green: [0.188, 0.820, 0.345, 1.0],
        red: [1.0, 0.271, 0.227, 1.0],
        blue: [0.039, 0.518, 1.0, 1.0],
        purple: [0.749, 0.353, 0.949, 1.0],
        cyan: [0.353, 0.784, 0.980, 1.0],
        track: [1.0, 1.0, 1.0, 0.14],
        light: false,
        floating: true,
    },
};

export function getLook(theme) {
    return THEME_LOOKS[theme] ?? THEME_LOOKS.classic;
}

/**
 * Load an exact Cutie non-symbolic vector icon exported from crates/poni/src/icons.rs.
 * Variant: 'default' | 'oyen' | 'dark' | 'accent'.
 */
export function createIcon(extensionDir, name, size = 16, styleClass = 'cutie-icon', variant = 'default') {
    const suffix = variant === 'oyen'
        ? '-oyen'
        : (variant === 'dark' ? '-dark' : (variant === 'accent' ? '-accent' : ''));
    let file = extensionDir.get_child('icons').get_child(`${name}${suffix}.svg`);
    if (suffix && !file.query_exists(null))
        file = extensionDir.get_child('icons').get_child(`${name}.svg`);
    return new St.Icon({
        gicon: new Gio.FileIcon({ file }),
        icon_size: size,
        style_class: styleClass,
    });
}

/**
 * Trace the exact Dynamic Island notch outline (concave top shoulders + rounded
 * bottom corners), or a floating capsule when `floating` is true.
 */
export function traceIslandPath(cr, x, y, w, h, r, shoulder, floating) {
    const rad = Math.min(r, h / 2, w / 2);
    if (floating) {
        const k = 0.55228475;
        cr.newPath();
        cr.moveTo(x + rad, y);
        cr.lineTo(x + w - rad, y);
        cr.curveTo(x + w - rad * (1 - k), y, x + w, y + rad * (1 - k), x + w, y + rad);
        cr.lineTo(x + w, y + h - rad);
        cr.curveTo(x + w, y + h - rad * (1 - k), x + w - rad * (1 - k), y + h, x + w - rad, y + h);
        cr.lineTo(x + rad, y + h);
        cr.curveTo(x + rad * (1 - k), y + h, x, y + h - rad * (1 - k), x, y + h - rad);
        cr.lineTo(x, y + rad);
        cr.curveTo(x, y + rad * (1 - k), x + rad * (1 - k), y, x + rad, y);
        cr.closePath();
        return;
    }

    const s = Math.min(shoulder, h / 2);
    // Exact concave flare from crates/poni/src/gfx.rs (shoulders meet screen edge y=0).
    cr.newPath();
    cr.moveTo(x - s, y);
    cr.curveTo(x - s * 0.45, y, x, y + s * 0.45, x, y + s);
    cr.lineTo(x, y + h - rad);
    cr.arcNegative(x + rad, y + h - rad, rad, Math.PI, Math.PI * 0.5);
    cr.lineTo(x + w - rad, y + h);
    cr.arcNegative(x + w - rad, y + h - rad, rad, Math.PI * 0.5, 0);
    cr.lineTo(x + w, y + s);
    cr.curveTo(x + w, y + s * 0.45, x + w + s * 0.45, y, x + w + s, y);
    cr.closePath();
}

const OPERATOR_CLEAR = 0; // Cairo.Operator.CLEAR (verified in GJS 1.88)
const LINE_CAP_ROUND = 1; // Cairo.LineCap.ROUND (verified in GJS 1.88)

export function drawIslandBackdrop(cr, canvasW, canvasH, bodyX, bodyY, bodyW, bodyH, radius, look, expanded) {
    cr.save();
    cr.setOperator(OPERATOR_CLEAR);
    cr.paint();
    cr.restore();

    const s = look.floating ? 0 : SHOULDER;
    // Soft drop shadow only when expanded or floating so resting notch meets panel cleanly.
    if (expanded || look.floating) {
        for (let i = 3; i >= 1; i--) {
            traceIslandPath(cr, bodyX - i, bodyY + i * 1.4, bodyW + i * 2, bodyH + i * 1.8, radius + i, s, look.floating);
            cr.setSourceRGBA(0, 0, 0, expanded ? 0.10 : 0.08);
            cr.fill();
        }
    }

    traceIslandPath(cr, bodyX, bodyY, bodyW, bodyH, radius, s, look.floating);
    const [gr, gg, gb, ga] = look.ground;
    cr.setSourceRGBA(gr, gg, gb, ga);
    cr.fillPreserve();

    const [br, bg, bb, ba] = look.border;
    cr.setSourceRGBA(br, bg, bb, ba);
    cr.setLineWidth(1.0);
    cr.stroke();
}

export function drawRing(cr, cx, cy, radius, strokeW, progress, trackRgba, fillRgba) {
    const start = -Math.PI / 2;
    cr.setLineWidth(strokeW);
    cr.setLineCap(LINE_CAP_ROUND);

    cr.newPath();
    cr.arc(cx, cy, radius, 0, Math.PI * 2);
    cr.setSourceRGBA(trackRgba[0], trackRgba[1], trackRgba[2], trackRgba[3]);
    cr.stroke();

    const clamped = Math.max(0, Math.min(1, progress));
    if (clamped > 0.002) {
        cr.newPath();
        cr.arc(cx, cy, radius, start, start + Math.PI * 2 * clamped);
        cr.setSourceRGBA(fillRgba[0], fillRgba[1], fillRgba[2], fillRgba[3]);
        cr.stroke();
    }
}

export function drawEqualizer(cr, x, y, w, h, colorRgba, playing, timeSec) {
    const n = 4;
    const gap = 2.5;
    const bw = (w - gap * (n - 1)) / n;
    const cy = y + h / 2;
    cr.setSourceRGBA(colorRgba[0], colorRgba[1], colorRgba[2], colorRgba[3]);
    for (let i = 0; i < n; i++) {
        const phase = timeSec * (5.0 + i * 1.3) + i * 1.7;
        const amp = playing ? (0.35 + 0.65 * (0.5 + 0.5 * Math.sin(phase))) : 0.25;
        const bh = Math.max(3, h * amp);
        const bx = x + i * (bw + gap);
        const r = bw / 2;
        const top = cy - bh / 2;
        cr.newPath();
        cr.arc(bx + r, top + r, r, Math.PI, 0);
        cr.arc(bx + r, top + bh - r, r, 0, Math.PI);
        cr.closePath();
        cr.fill();
    }
}

export function drawEyes(cr, cx, cy, lookX, blink, colorRgba) {
    const ew = 6.5;
    const eh = blink ? 2.5 : 11.0;
    const r = Math.min(3.25, eh / 2);
    cr.setSourceRGBA(colorRgba[0], colorRgba[1], colorRgba[2], colorRgba[3]);
    for (const dx of [-11.0, 11.0]) {
        const ex = cx + dx + lookX - ew / 2;
        const ey = cy - eh / 2;
        cr.newPath();
        cr.arc(ex + r, ey + r, r, Math.PI, Math.PI * 1.5);
        cr.arc(ex + ew - r, ey + r, r, Math.PI * 1.5, 0);
        cr.arc(ex + ew - r, ey + eh - r, r, 0, Math.PI * 0.5);
        cr.arc(ex + r, ey + eh - r, r, Math.PI * 0.5, Math.PI);
        cr.closePath();
        cr.fill();
    }
}

/**
 * Simple warm Oyen peeking cat head drawn in Cairo for the Oyen theme.
 */
export function drawOyenHead(cr, cx, baseY, size, blink) {
    const w = size;
    const h = size * 0.78;
    const top = baseY - h;

    // Ears
    cr.setSourceRGBA(0.957, 0.541, 0.165, 1.0); // #F48A2A
    cr.newPath();
    cr.moveTo(cx - w * 0.44, top + h * 0.45);
    cr.lineTo(cx - w * 0.38, top - h * 0.16);
    cr.lineTo(cx - w * 0.10, top + h * 0.18);
    cr.closePath();
    cr.fill();

    cr.newPath();
    cr.moveTo(cx + w * 0.44, top + h * 0.45);
    cr.lineTo(cx + w * 0.38, top - h * 0.16);
    cr.lineTo(cx + w * 0.10, top + h * 0.18);
    cr.closePath();
    cr.fill();

    // Head dome
    cr.newPath();
    cr.save();
    cr.translate(cx, baseY - h * 0.38);
    cr.scale(w * 0.50, h * 0.56);
    cr.arc(0, 0, 1.0, 0, Math.PI * 2);
    cr.restore();
    cr.fill();

    // Cream eyes / blink
    cr.setSourceRGBA(0.169, 0.106, 0.063, 1.0);
    for (const dx of [-w * 0.16, w * 0.16]) {
        if (blink) {
            cr.setLineWidth(1.5);
            cr.newPath();
            cr.moveTo(cx + dx - 2.0, baseY - h * 0.36);
            cr.lineTo(cx + dx + 2.0, baseY - h * 0.36);
            cr.stroke();
        } else {
            cr.newPath();
            cr.arc(cx + dx, baseY - h * 0.36, Math.max(1.5, w * 0.075), 0, Math.PI * 2);
            cr.fill();
        }
    }
}

export function roundedRect(cr, x, y, w, h, r) {
    const rad = Math.max(0, Math.min(r, w / 2, h / 2));
    cr.newPath();
    cr.arc(x + w - rad, y + rad, rad, -Math.PI / 2, 0);
    cr.arc(x + w - rad, y + h - rad, rad, 0, Math.PI / 2);
    cr.arc(x + rad, y + h - rad, rad, Math.PI / 2, Math.PI);
    cr.arc(x + rad, y + rad, rad, Math.PI, (3 * Math.PI) / 2);
    cr.closePath();
}

export function drawQrCode(cr, x, y, size, rows) {
    // Clean white rounded backdrop (quiet zone included) for reliable phone scanning.
    roundedRect(cr, x, y, size, size, 10);
    cr.setSourceRGBA(1, 1, 1, 1);
    cr.fill();

    if (!Array.isArray(rows) || rows.length === 0)
        return;

    const n = rows.length;
    const quiet = Math.max(6, Math.round(size * 0.065));
    const inner = Math.max(8, size - quiet * 2);
    const cell = inner / n;
    cr.setSourceRGBA(0, 0, 0, 1);
    for (let r = 0; r < n; r++) {
        const row = String(rows[r] || '');
        const y0 = Math.floor(y + quiet + r * cell);
        const y1 = Math.ceil(y + quiet + (r + 1) * cell);
        for (let c = 0; c < row.length; c++) {
            if (row[c] === '1') {
                const x0 = Math.floor(x + quiet + c * cell);
                const x1 = Math.ceil(x + quiet + (c + 1) * cell);
                cr.rectangle(x0, y0, Math.max(1, x1 - x0), Math.max(1, y1 - y0));
            }
        }
    }
    cr.fill();
}

export function drawSparkline(cr, x, y, w, h, values, strokeRgba, fillRgba, maxVal = 1.0) {
    // Faint horizontal guide lines
    cr.setSourceRGBA(strokeRgba[0], strokeRgba[1], strokeRgba[2], 0.10);
    cr.setLineWidth(1.0);
    for (let g = 0; g <= 2; g++) {
        const gy = y + (h * g) / 2;
        cr.newPath();
        cr.moveTo(x, gy);
        cr.lineTo(x + w, gy);
        cr.stroke();
    }

    if (!Array.isArray(values) || values.length === 0)
        return;

    const pts = values.length === 1 ? [values[0], values[0]] : values;
    const denom = Math.max(1e-6, maxVal);
    const stepX = w / (pts.length - 1);

    // Filled area
    cr.newPath();
    cr.moveTo(x, y + h);
    for (let i = 0; i < pts.length; i++) {
        const px = x + i * stepX;
        const frac = Math.max(0, Math.min(1, pts[i] / denom));
        const py = y + h - frac * h;
        cr.lineTo(px, py);
    }
    cr.lineTo(x + w, y + h);
    cr.closePath();
    cr.setSourceRGBA(fillRgba[0], fillRgba[1], fillRgba[2], fillRgba[3]);
    cr.fill();

    // Stroke line
    cr.newPath();
    for (let i = 0; i < pts.length; i++) {
        const px = x + i * stepX;
        const frac = Math.max(0, Math.min(1, pts[i] / denom));
        const py = y + h - frac * h;
        if (i === 0)
            cr.moveTo(px, py);
        else
            cr.lineTo(px, py);
    }
    cr.setSourceRGBA(strokeRgba[0], strokeRgba[1], strokeRgba[2], strokeRgba[3]);
    cr.setLineWidth(1.8);
    cr.stroke();
}

export function fmtDuration(secs) {
    const s = Math.max(0, Math.floor(Number(secs) || 0));
    const m = Math.floor(s / 60);
    const r = s % 60;
    return `${m}:${r.toString().padStart(2, '0')}`;
}
