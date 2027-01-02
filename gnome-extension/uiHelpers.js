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
    diorama: {
        ground: [0.973, 0.953, 0.906, 1.0], // #F8F3E7 DIORAMA_DAY
        border: [0.749, 0.706, 0.612, 0.50], // #BFB49C @ 0.5
        ink: [0.078, 0.090, 0.227, 1.0], // #14173A
        accent: [0.298, 0.345, 0.659, 1.0], // #4C58A8
        orange: [0.914, 0.545, 0.180, 1.0],
        green: [0.435, 0.565, 0.282, 1.0],
        red: [0.851, 0.345, 0.290, 1.0],
        blue: [0.333, 0.467, 0.784, 1.0],
        purple: [0.545, 0.361, 0.722, 1.0],
        cyan: [0.353, 0.635, 0.839, 1.0],
        track: [0.078, 0.090, 0.227, 0.14],
        shadowRgb: [0.0, 0.0, 0.0],
        frameFace: [0.937, 0.914, 0.859, 1.0], // #EFE9DB
        light: true,
        floating: true,
    },
    diorama_night: {
        ground: [0.106, 0.114, 0.251, 1.0], // #1B1D40 DIORAMA_NIGHT
        border: [0.333, 0.333, 0.541, 0.50], // #55558A @ 0.5
        ink: [1.0, 0.973, 0.910, 1.0], // #FFF8E8
        accent: [0.914, 0.682, 0.227, 1.0], // #E9AE3A
        orange: [0.914, 0.682, 0.227, 1.0],
        green: [0.188, 0.820, 0.345, 1.0],
        red: [1.0, 0.271, 0.227, 1.0],
        blue: [0.239, 0.545, 1.0, 1.0],
        purple: [0.749, 0.353, 0.949, 1.0],
        cyan: [0.353, 0.784, 0.980, 1.0],
        track: [1.0, 0.973, 0.910, 0.16],
        shadowRgb: [0.639, 0.478, 0.161], // #A37A29 warm window glow
        frameFace: [0.169, 0.173, 0.337, 1.0], // #2B2C56
        light: false,
        floating: true,
    },
};

export function getLook(theme, isDay = true) {
    if (theme === 'diorama')
        return isDay ? THEME_LOOKS.diorama : THEME_LOOKS.diorama_night;
    return THEME_LOOKS[theme] ?? THEME_LOOKS.classic;
}

/**
 * Load an exact Cutie non-symbolic vector icon exported from crates/poni/src/icons.rs.
 * Variant: 'default' | 'oyen' | 'diorama' | 'diorama-night' | 'dark' | 'accent*'.
 */
export function createIcon(extensionDir, name, size = 16, styleClass = 'cutie-icon', variant = 'default') {
    const suffix = variant && variant !== 'default' ? `-${variant}` : '';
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
    const shRgb = look.shadowRgb || [0, 0, 0];
    // Silky Gaussian-approximated feathered shadow when expanded or floating.
    // Clipped below bodyY for docked themes so zero shadow smears onto the top bar
    // and fades smoothly to 0 well before the canvas boundary (no boxy edge).
    if (expanded || look.floating) {
        cr.save();
        if (!look.floating) {
            cr.rectangle(0, bodyY, canvasW, Math.max(0, canvasH - bodyY));
            cr.clip();
        }
        const layers = expanded ? 12 : 8;
        const maxSpread = expanded ? 15.0 : 9.0;
        const dropY = expanded ? 4.5 : 2.5;
        for (let i = layers; i >= 1; i--) {
            const t = i / layers;
            const spread = t * maxSpread;
            // Smooth cubic falloff so outer edge dissolves invisibly.
            const alpha = (expanded ? 0.022 : 0.018) * Math.pow(1.0 - t * 0.72, 2.2);
            const sx = bodyX - spread * 0.68;
            const sy = bodyY + dropY * t - spread * 0.18;
            const sw = bodyW + spread * 1.36;
            const sh = bodyH + spread * 0.85;
            roundedRect(cr, sx, sy, sw, sh, radius + spread * 0.65);
            cr.setSourceRGBA(shRgb[0], shRgb[1], shRgb[2], alpha);
            cr.fill();
        }
        cr.restore();
    }

    // When a pre-framed Diorama pill image owns the collapsed capsule, draw shadow only.
    if (look.skipSurface)
        return;

    // Expanded Diorama draws its raised beveled outer frame around the ground pane.
    if (look.frameFace && expanded) {
        const bezel = 3.0;
        roundedRect(cr, bodyX - bezel, bodyY - bezel, bodyW + bezel * 2, bodyH + bezel * 2, radius + bezel);
        const [fr, fg, fb, fa] = look.frameFace;
        cr.setSourceRGBA(fr, fg, fb, fa);
        cr.fillPreserve();
        const [br, bg, bb, ba] = look.border;
        cr.setSourceRGBA(br, bg, bb, ba);
        cr.setLineWidth(1.0);
        cr.stroke();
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

// Exact vector outlines verbatim from crates/poni-core/src/oyen/mark.rs
const OYEN_HEAD_SVG = 'M25.65 -58.33L25.65 -58.33Q28.39 -61.57 32.53 -60.63Q36.67 -59.7 37.75 -55.6L47.91 -17.24Q48.01 -16.87 48.19 -16.53Q52 -9.16 52 3.81e-06Q52 23.69 41.99 31.1Q31.98 38.52 0 38.52Q-31.98 38.52 -41.99 31.1Q-52 23.69 -52 0Q-52 -9.16 -48.19 -16.53Q-48.01 -16.87 -47.92 -17.24L-43.17 -35.16Q-42.86 -36.31 -41.86 -36.94L-21.64 -49.62Q-19.44 -51.01 -17.76 -49.02L-9.7 -39.52Q-9.57 -39.36 -9.42 -39.22Q-9.27 -39.08 -9.1 -38.96Q-8.94 -38.84 -8.76 -38.74Q-8.58 -38.64 -8.39 -38.56Q-8.2 -38.48 -8.01 -38.42Q-7.81 -38.37 -7.61 -38.33Q-7.41 -38.3 -7.2 -38.29Q-7 -38.28 -6.79 -38.29Q-3.48 -38.52 0 -38.52Q3.48 -38.52 6.79 -38.29Q7 -38.28 7.2 -38.29Q7.41 -38.3 7.61 -38.33Q7.81 -38.37 8.01 -38.42Q8.2 -38.48 8.39 -38.56Q8.58 -38.64 8.76 -38.74Q8.94 -38.84 9.1 -38.96Q9.27 -39.08 9.42 -39.22Q9.57 -39.36 9.7 -39.52L25.65 -58.33Z';
const OYEN_FOLD_SVG = 'M-19.82 -49.75Q-20.08 -49.82 -20.35 -49.85Q-20.62 -49.87 -20.88 -49.83Q-21.15 -49.8 -21.4 -49.71Q-21.65 -49.62 -21.88 -49.47L-37.5 -39.68Q-37.65 -39.58 -37.8 -39.45Q-37.94 -39.33 -38.06 -39.19Q-38.18 -39.05 -38.28 -38.89Q-38.38 -38.73 -38.46 -38.56Q-38.53 -38.39 -38.58 -38.21Q-38.63 -38.03 -38.65 -37.84Q-38.67 -37.66 -38.67 -37.47Q-38.66 -37.28 -38.62 -37.1Q-38.59 -36.92 -38.53 -36.74Q-38.47 -36.56 -38.38 -36.4Q-38.29 -36.23 -38.18 -36.08Q-38.07 -35.93 -37.94 -35.8Q-37.81 -35.66 -37.66 -35.55Q-37.51 -35.44 -37.34 -35.35Q-37.18 -35.26 -37 -35.2Q-36.83 -35.14 -36.64 -35.1L-20.95 -32.07Q-20.76 -32.03 -20.56 -32.01Q-20.37 -31.98 -20.17 -31.97Q-19.97 -31.96 -19.78 -31.96Q-19.58 -31.97 -19.39 -31.98Q-19.19 -32 -19 -32.03Q-18.8 -32.06 -18.61 -32.1Q-18.42 -32.14 -18.23 -32.2Q-18.04 -32.25 -17.86 -32.32Q-17.67 -32.39 -17.49 -32.47Q-17.31 -32.55 -17.14 -32.64Q-16.97 -32.73 -16.8 -32.84Q-16.63 -32.94 -16.48 -33.06Q-16.32 -33.17 -16.17 -33.3Q-16.01 -33.42 -15.87 -33.56Q-15.73 -33.69 -15.6 -33.84Q-15.47 -33.98 -15.34 -34.14Q-15.22 -34.29 -15.11 -34.45Q-15 -34.61 -14.9 -34.78Q-14.8 -34.95 -14.71 -35.13Q-14.62 -35.3 -14.54 -35.48Q-14.47 -35.66 -14.4 -35.85Q-14.34 -36.04 -14.29 -36.23Q-14.24 -36.42 -14.2 -36.61Q-14.16 -36.8 -14.14 -37Q-14.11 -37.19 -14.1 -37.39Q-14.09 -37.58 -14.09 -37.78Q-14.09 -37.98 -14.11 -38.17Q-14.12 -38.37 -14.15 -38.56Q-14.18 -38.76 -14.22 -38.95Q-14.26 -39.14 -14.32 -39.33Q-14.37 -39.52 -14.44 -39.7Q-14.5 -39.89 -14.58 -40.07L-18.27 -48.37Q-18.38 -48.61 -18.54 -48.83Q-18.69 -49.05 -18.9 -49.23Q-19.1 -49.4 -19.33 -49.54Q-19.57 -49.67 -19.82 -49.75Z';
const OYEN_BAR_TOP = 23.0; // crates/poni/src/oyen.rs flat peek cutoff

function traceSvgPath(cr, d) {
    const tokens = d.match(/[MLQZ]|-?\d*\.?\d+(?:e[-+]?\d+)?/gi);
    if (!tokens)
        return;
    cr.newPath();
    let i = 0;
    let cx = 0;
    let cy = 0;
    let cmd = '';
    while (i < tokens.length) {
        if (/^[MLQZ]$/i.test(tokens[i])) {
            cmd = tokens[i++];
            if (cmd === 'Z' || cmd === 'z') {
                cr.closePath();
                continue;
            }
        }
        if (cmd === 'M') {
            cx = parseFloat(tokens[i++]);
            cy = parseFloat(tokens[i++]);
            cr.moveTo(cx, cy);
            cmd = 'L';
        } else if (cmd === 'L') {
            cx = parseFloat(tokens[i++]);
            cy = parseFloat(tokens[i++]);
            cr.lineTo(cx, cy);
        } else if (cmd === 'Q') {
            const qx = parseFloat(tokens[i++]);
            const qy = parseFloat(tokens[i++]);
            const ex = parseFloat(tokens[i++]);
            const ey = parseFloat(tokens[i++]);
            // Exact quadratic-to-cubic Bezier conversion for Cairo.
            const c1x = cx + (2.0 / 3.0) * (qx - cx);
            const c1y = cy + (2.0 / 3.0) * (qy - cy);
            const c2x = ex + (2.0 / 3.0) * (qx - ex);
            const c2y = ey + (2.0 / 3.0) * (qy - ey);
            cr.curveTo(c1x, c1y, c2x, c2y, ex, ey);
            cx = ex;
            cy = ey;
        } else {
            i++;
        }
    }
}

/**
 * Exact Oyen / Cutie cat head rendered from crates/poni-core/src/oyen/mark.rs.
 * Peeks flat at BAR_TOP (y=23.0) just like Windows Cutie, with natural blinking,
 * pointer tracking (lookX/lookY), happy music bounce ('happy'), and midnight sleep ('sleep').
 */
export function drawOyenHead(cr, cx, baseY, size, blink, opts = {}) {
    const scale = size / 104.0;
    const mood = opts.mood || (blink ? 'blink' : 'idle');
    const lookX = Math.max(-1, Math.min(1, Number(opts.lookX || 0)));
    const lookY = Math.max(-1, Math.min(1, Number(opts.lookY || 0)));
    const t = Number(opts.timeSec || 0);
    const leanRad = mood === 'happy' ? Math.sin(t * Math.PI * 2.0) * 0.065 : 0;
    const bounceY = mood === 'happy' ? -Math.abs(Math.sin(t * Math.PI * 2.0)) * (size * 0.05) : 0;
    const eyeR = size <= 34 ? 8.06 : 6.76;

    cr.save();
    // Clip flat at the bottom peek line (BAR_TOP = 23.0 in mark units).
    cr.rectangle(cx - size * 0.72, baseY - size * 0.92, size * 1.44, size * 0.92);
    cr.clip();

    cr.translate(cx, baseY - OYEN_BAR_TOP * scale + bounceY);
    cr.scale(scale, scale);
    if (leanRad !== 0)
        cr.rotate(leanRad);

    // Real HEAD silhouette (#F0892E)
    traceSvgPath(cr, OYEN_HEAD_SVG);
    cr.setSourceRGBA(0.941, 0.537, 0.180, 1.0);
    cr.fill();

    // Real FOLD left ear crease (#C9581A)
    traceSvgPath(cr, OYEN_FOLD_SVG);
    cr.setSourceRGBA(0.788, 0.345, 0.102, 1.0);
    cr.fill();

    // Eyes (#171717), exact positions (-18.2, 6.16) and (18.2, 6.16) from mark.rs
    const exOff = lookX * 5.2;
    const eyOff = lookY * 4.2;
    cr.setSourceRGBA(0.090, 0.090, 0.090, 1.0);
    cr.setLineCap(LINE_CAP_ROUND);

    for (const bx of [-18.2, 18.2]) {
        const ex = bx + exOff;
        const ey = 6.16 + eyOff;
        if (mood === 'happy') {
            cr.setLineWidth(4.8);
            cr.newPath();
            cr.arc(ex, ey + 5.0, 9.5, Math.PI * 1.18, Math.PI * 1.82);
            cr.stroke();
        } else if (mood === 'sleep') {
            cr.setLineWidth(4.2);
            cr.newPath();
            cr.arc(ex, ey - 1.5, 8.2, Math.PI * 0.18, Math.PI * 0.82);
            cr.stroke();
        } else if (blink || mood === 'blink') {
            cr.setLineWidth(4.6);
            cr.newPath();
            cr.moveTo(ex - eyeR * 0.95, ey);
            cr.lineTo(ex + eyeR * 0.95, ey);
            cr.stroke();
        } else {
            cr.newPath();
            cr.arc(ex, ey, eyeR, 0, Math.PI * 2);
            cr.fill();
        }
    }

    // Floating sleep z's at night (drawn in mark units inside clip region)
    if (mood === 'sleep' && size >= 28) {
        const floatCol = opts.floatColor || [0.941, 0.537, 0.180, 0.82];
        cr.setSourceRGBA(floatCol[0], floatCol[1], floatCol[2], floatCol[3]);
        cr.setLineWidth(3.2);
        for (let i = 0; i < 2; i++) {
            const phase = (t * 0.65 + i * 0.5) % 1.0;
            const zx = 34 + i * 14;
            const zy = -42 - phase * 18;
            const zs = 7 + i * 3;
            cr.newPath();
            cr.moveTo(zx, zy);
            cr.lineTo(zx + zs, zy);
            cr.lineTo(zx, zy + zs);
            cr.lineTo(zx + zs, zy + zs);
            cr.stroke();
        }
    }

    cr.restore();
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

export function drawUsageBar(cr, w, h, fraction, trackRgba, fillRgba) {
    if (w <= 0 || h <= 0)
        return;
    const r = h / 2;
    roundedRect(cr, 0, 0, w, h, r);
    cr.setSourceRGBA(trackRgba[0], trackRgba[1], trackRgba[2], trackRgba[3]);
    cr.fill();

    const k = Math.max(0, Math.min(1, Number(fraction) || 0));
    if (k > 0) {
        const fw = Math.max(h, w * k);
        roundedRect(cr, 0, 0, Math.min(w, fw), h, r);
        cr.setSourceRGBA(fillRgba[0], fillRgba[1], fillRgba[2], fillRgba[3]);
        cr.fill();
    }
}

export function drawDayBars(cr, w, h, values, inkRgba) {
    if (!Array.isArray(values) || values.length === 0 || w <= 0 || h <= 0)
        return;
    const vals = values.map(v => Math.max(0, Number(v) || 0));
    const maxVal = Math.max(0, ...vals);
    const gap = 3.0;
    const n = Math.max(1, vals.length);
    const bw = Math.max(1.0, (w - gap * (n - 1)) / n);
    const r = Math.min(bw / 2, 1.5);
    for (let i = 0; i < vals.length; i++) {
        const v = vals[i];
        const barH = (maxVal > 0 && v > 0) ? Math.max(3.0, h * (v / maxVal)) : 2.0;
        const alpha = (i + 1 === vals.length) ? 0.86 : (v > 0 ? 0.38 : 0.16);
        const x = i * (bw + gap);
        roundedRect(cr, x, h - barH, bw, barH, r);
        cr.setSourceRGBA(inkRgba[0], inkRgba[1], inkRgba[2], alpha);
        cr.fill();
    }
}

export function fmtDuration(secs) {
    const s = Math.max(0, Math.floor(Number(secs) || 0));
    const m = Math.floor(s / 60);
    const r = s % 60;
    return `${m}:${r.toString().padStart(2, '0')}`;
}
