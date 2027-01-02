// Exact spring physics and page-transition curves ported from Cutie's
// Windows/macOS implementation:
// - crates/poni-core/src/spring.rs
// - crates/poni/src/island.rs
// - crates/poni/src/pill/motion.rs
// - crates/poni/src/pages/mod.rs
//
// Pure ES module (no gi:// imports) so tools/test-linux-extension.sh can
// verify the math directly in gjs -m.

export const GROW_W = [420.0, 30.0]; // zeta 0.73: width leads
export const GROW_H = [300.0, 26.0]; // zeta 0.75: height trails
export const SHRINK_W = [330.0, 33.0]; // zeta 0.91
export const SHRINK_H = [420.0, 38.0]; // zeta 0.93: height leads shrinking
export const RADIUS = [420.0, 41.0]; // critical: corners never wobble
export const CONTENT = [700.0, 52.9]; // critical opacity spring (~38 ms tau)

export const PILL_GROW_W = [500.0, 32.5];
export const PILL_GROW_H = [250.0, 23.0];
export const PILL_SHRINK_W = [400.0, 36.0];
export const PILL_SHRINK_H = [560.0, 43.0];
export const PILL_RADIUS_GROW = [1200.0, 69.3];
export const PILL_RADIUS_SHRINK = [150.0, 24.5];
export const PILL_TOP = [300.0, 34.6];

export const FADE_DELAY_GROW = 0.03;
export const FADE_DELAY_SHRINK = 0.05;
export const OUTGOING_FADE = 0.14;
export const PAGE_SWITCH = 0.26;
export const PAGE_SLIDE = 20.0;
export const PAGE_OUT_END = 0.4;
export const PAGE_IN_START = 0.1;
export const PAGE_IN_LEN = 0.5;
export const CONTENT_SCALE_FROM = 0.94;
export const CONTENT_DROP_CLASSIC = 6.0;
export const CONTENT_DROP_PILL = 2.0;
export const GHOST_MIN_SCALE = 0.6;

export const PAGE_ORDER = [
    'music',
    'today',
    'shelf',
    'clipboard',
    'tasks',
    'focus',
    'ai',
    'oyen',
    'health',
    'notes',
    'script',
    'downloads',
    'system',
    'caffeine',
    'addons',
    'settings',
];

export function clamp(x, min, max) {
    return Math.max(min, Math.min(max, x));
}

export function smoothstep(x) {
    const t = clamp(x, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

export function outgoingLeft(age) {
    return 1.0 - smoothstep(age / OUTGOING_FADE);
}

export function tabOrderIndex(pageId) {
    const idx = PAGE_ORDER.indexOf(pageId);
    return idx >= 0 ? idx : PAGE_ORDER.length;
}

export function pageTransitionFrame(progress, dir) {
    const t = clamp(progress, 0.0, 1.0);
    const outAlpha = 1.0 - smoothstep(t / PAGE_OUT_END);
    const inAlpha = smoothstep((t - PAGE_IN_START) / PAGE_IN_LEN);
    const outX = -dir * PAGE_SLIDE * (1.0 - outAlpha);
    const inX = dir * PAGE_SLIDE * (1.0 - inAlpha);
    return { outAlpha, inAlpha, outX, inX, done: t >= 1.0 };
}

export function hoverLiftGeom(geom, floating) {
    if (floating) {
        const d = 3.0;
        return {
            w: geom.w + 2.0 * d,
            h: geom.h + 2.0 * d,
            r: geom.r + d,
            dy: (geom.dy || 0.0) - d + 1.0,
        };
    }
    return {
        w: geom.w + 12.0,
        h: geom.h + 4.0,
        r: geom.r + 2.0,
        dy: 0.0,
    };
}

export function ghostScale(nowGeom, wasGeom, floating, minScale = GHOST_MIN_SCALE) {
    const rw = nowGeom.w / Math.max(1.0, wasGeom.w);
    const rh = nowGeom.h / Math.max(1.0, wasGeom.h);
    const s = floating ? Math.min(rw, rh) : rw;
    return clamp(s, minScale, 1.0);
}

export function contentTransform(alpha, floating) {
    const a = clamp(alpha, 0.0, 1.0);
    const drop = floating ? CONTENT_DROP_PILL : CONTENT_DROP_CLASSIC;
    return {
        scale: CONTENT_SCALE_FROM + (1.0 - CONTENT_SCALE_FROM) * a,
        offsetY: -drop * (1.0 - a),
    };
}

export class Spring {
    constructor(value, stiffness, damping) {
        this.value = value;
        this.velocity = 0.0;
        this.target = value;
        this.stiffness = stiffness;
        this.damping = damping;
    }

    retune(stiffness, damping) {
        this.stiffness = stiffness;
        this.damping = damping;
    }

    setTarget(target) {
        this.target = target;
    }

    snap(value) {
        this.value = value;
        this.target = value;
        this.velocity = 0.0;
    }

    step(dt) {
        if (this.isSettled()) {
            this.value = this.target;
            this.velocity = 0.0;
            return;
        }
        let remaining = clamp(dt, 0.0, 0.1);
        const H = 1.0 / 240.0;
        while (remaining > 0.0) {
            const h = Math.min(remaining, H);
            const force = -this.stiffness * (this.value - this.target) - this.damping * this.velocity;
            this.velocity += force * h;
            this.value += this.velocity * h;
            remaining -= h;
        }
        if (this.isSettled()) {
            this.value = this.target;
            this.velocity = 0.0;
        }
    }

    isSettled() {
        return this.isSettledEps(0.05);
    }

    isSettledEps(eps) {
        return Math.abs(this.value - this.target) < eps && Math.abs(this.velocity) < eps * 4.0;
    }
}

function floorFor(spring, to, prev) {
    if (to < spring.value)
        return to;
    if (prev !== null && to <= prev)
        return prev;
    return null;
}

function landFloor(spring, floor) {
    if (floor !== null && spring.value <= floor)
        spring.snap(floor);
}

export class IslandMorph {
    constructor(geom) {
        const g = { w: geom.w, h: geom.h, r: geom.r, dy: geom.dy || 0.0 };
        this.w = new Spring(g.w, GROW_W[0], GROW_W[1]);
        this.h = new Spring(g.h, GROW_H[0], GROW_H[1]);
        this.r = new Spring(g.r, RADIUS[0], RADIUS[1]);
        this.content = new Spring(1.0, CONTENT[0], CONTENT[1]);
        this.top = new Spring(0.0, PILL_TOP[0], PILL_TOP[1]);
        this.fadeInAt = null;
        this.target = g;
        this.gap = null;
        this.floorW = null;
        this.floorH = null;
        this.stepped = false;
    }

    setFloating(gap) {
        const next = gap === undefined ? null : gap;
        if (next === this.gap)
            return;
        const retune = (next !== null) !== (this.gap !== null);
        this.gap = next;
        if (retune)
            this._tune();
        this._aim();
        if (!this.stepped)
            this.top.snap(this._topTarget());
    }

    floating() {
        return this.gap !== null || this.top.value > 0.0;
    }

    topValue() {
        return this.top.value;
    }

    setTarget(geom, nowS, newContent) {
        const g = { w: geom.w, h: geom.h, r: geom.r, dy: geom.dy || 0.0 };
        this.target = g;
        const growing = this._tune();
        this._aim();
        if (newContent) {
            this.content.snap(0.0);
            this.fadeInAt = nowS + (growing ? FADE_DELAY_GROW : FADE_DELAY_SHRINK);
        }
    }

    resumeContent(alpha) {
        this.content.snap(clamp(alpha, 0.0, 1.0));
        this.content.setTarget(1.0);
        this.fadeInAt = null;
    }

    snap(geom) {
        const g = { w: geom.w, h: geom.h, r: geom.r, dy: geom.dy || 0.0 };
        this.target = g;
        this.w.snap(g.w);
        this.h.snap(g.h);
        this.r.snap(this._radiusFor(g));
        this.top.snap(this._topTarget());
        this.floorW = null;
        this.floorH = null;
        this.content.snap(1.0);
        this.fadeInAt = null;
    }

    step(dt, nowS) {
        this.stepped = true;
        this.w.step(dt);
        this.h.step(dt);
        this.r.step(dt);
        if (this.gap !== null) {
            landFloor(this.w, this.floorW);
            landFloor(this.h, this.floorH);
            if (this.h.isSettled() && this.r.target >= this.h.target / 2.0 && this.r.value >= this.h.value / 2.0)
                this.r.snap(this.r.target);
        }
        this.top.step(dt);
        if (this.fadeInAt !== null && nowS >= this.fadeInAt) {
            this.content.setTarget(1.0);
            this.fadeInAt = null;
        }
        this.content.step(dt);
    }

    settled() {
        return this.fadeInAt === null &&
            this.w.isSettled() &&
            this.h.isSettled() &&
            this.r.isSettled() &&
            this.top.isSettled() &&
            this.content.isSettledEps(0.002);
    }

    current() {
        const w = Math.max(20.0, this.w.value);
        const h = Math.max(8.0, this.h.value);
        const r = this.gap !== null ? Math.min(this.r.value, h / 2.0) : this.r.value;
        return { w, h, r: Math.max(0.0, r), dy: this.top.value - (this.gap ?? 0.0) };
    }

    contentAlpha() {
        return clamp(this.content.value, 0.0, 1.0);
    }

    _tune() {
        const g = this.target;
        const growing = g.w * g.h > this.w.value * this.h.value;
        if (this.gap !== null) {
            const tw = g.w >= this.w.value ? PILL_GROW_W : PILL_SHRINK_W;
            const th = g.h >= this.h.value ? PILL_GROW_H : PILL_SHRINK_H;
            const tr = g.r >= this.r.value ? PILL_RADIUS_GROW : PILL_RADIUS_SHRINK;
            this.w.retune(tw[0], tw[1]);
            this.h.retune(th[0], th[1]);
            this.r.retune(tr[0], tr[1]);
            this.floorW = floorFor(this.w, g.w, this.floorW);
            this.floorH = floorFor(this.h, g.h, this.floorH);
        } else {
            const tw = growing ? GROW_W : SHRINK_W;
            const th = growing ? GROW_H : SHRINK_H;
            this.w.retune(tw[0], tw[1]);
            this.h.retune(th[0], th[1]);
            this.r.retune(RADIUS[0], RADIUS[1]);
            this.floorW = null;
            this.floorH = null;
        }
        return growing;
    }

    _aim() {
        const g = this.target;
        this.w.setTarget(g.w);
        this.h.setTarget(g.h);
        this.r.setTarget(this._radiusFor(g));
        this.top.setTarget(this._topTarget());
    }

    _radiusFor(g) {
        return this.gap !== null ? Math.min(g.r, g.h / 2.0) : g.r;
    }

    _topTarget() {
        return this.gap !== null ? Math.max(0.0, this.gap + (this.target.dy || 0.0)) : 0.0;
    }
}
