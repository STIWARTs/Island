// Pure monitor selection and positioning helpers shared by extension.js and prefs.js.
// Contains no GI/Shell imports so logic stays testable outside GNOME Shell.

export function clampPositionX(value) {
    const num = Number(value);
    if (!Number.isFinite(num))
        return 0.5;
    return Math.max(0.0, Math.min(1.0, num));
}

export function parseCenter(raw) {
    if (typeof raw !== 'string')
        return null;
    const trimmed = raw.trim();
    if (!trimmed)
        return null;
    const parts = trimmed.split(',');
    if (parts.length !== 2)
        return null;
    const x = Number.parseInt(parts[0].trim(), 10);
    const y = Number.parseInt(parts[1].trim(), 10);
    if (!Number.isFinite(x) || !Number.isFinite(y))
        return null;
    if (String(x) !== parts[0].trim() || String(y) !== parts[1].trim())
        return null;
    return [x, y];
}

export function formatCenter(x, y, width, height) {
    return `${Math.round(x + width / 2)},${Math.round(y + height / 2)}`;
}

function matchByCenter(monitors, center, excludeIndex = -1) {
    if (!center)
        return null;
    const [cx, cy] = center;
    let exact = null;
    let contains = null;
    let bestDist = Infinity;

    for (const m of monitors) {
        if (m.index === excludeIndex)
            continue;
        const mcx = m.x + m.width / 2;
        const mcy = m.y + m.height / 2;
        const dist = Math.hypot(mcx - cx, mcy - cy);
        if (dist <= 4 && dist < bestDist) {
            bestDist = dist;
            exact = m;
        }
        if (!contains && cx >= m.x && cx < m.x + m.width && cy >= m.y && cy < m.y + m.height)
            contains = m;
    }
    return exact ?? contains;
}

/**
 * Choose which logical monitor displays the island while preserving the saved
 * preference if the external monitor is currently unplugged.
 */
export function resolveMonitor(monitors, primaryIndex, prefs, connectorToIndex = null, pointer = null) {
    if (!Array.isArray(monitors) || monitors.length === 0)
        return null;

    const primary = monitors.find(m => m.index === primaryIndex) ?? monitors[0];
    const mode = prefs?.mode || 'primary';
    const connector = (prefs?.connector || '').trim();
    const center = parseCenter(prefs?.center || '');

    const byConnector = name => {
        if (!name || typeof connectorToIndex !== 'function')
            return null;
        const idx = connectorToIndex(name);
        if (typeof idx !== 'number' || idx < 0)
            return null;
        return monitors.find(m => m.index === idx) ?? null;
    };

    if (mode === 'connector') {
        const hit = byConnector(connector);
        if (hit)
            return hit;
        const byPos = matchByCenter(monitors, center);
        if (byPos)
            return byPos;
        return primary;
    }

    if (mode === 'external') {
        const connHit = byConnector(connector);
        if (connHit && connHit.index !== primary.index)
            return connHit;
        const posHit = matchByCenter(monitors, center, primary.index);
        if (posHit)
            return posHit;
        const firstOther = monitors.find(m => m.index !== primary.index);
        return firstOther ?? primary;
    }

    if (mode === 'cursor' && pointer) {
        const hit = monitors.find(m =>
            pointer.x >= m.x && pointer.x < m.x + m.width &&
            pointer.y >= m.y && pointer.y < m.y + m.height
        );
        if (hit)
            return hit;
    }

    return primary;
}

export function computeIslandCenterX(monitor, positionX, collapsedWidth = 84) {
    const pos = clampPositionX(positionX);
    const half = Math.max(20, collapsedWidth / 2);
    const minX = monitor.x + half;
    const maxX = monitor.x + monitor.width - half;
    if (maxX <= minX)
        return monitor.x + monitor.width / 2;
    const target = monitor.x + monitor.width * pos;
    return Math.max(minX, Math.min(maxX, target));
}

export function clampExpandedActorX(centerX, bodyWidth, canvasPadX, monitor) {
    const cw = bodyWidth + canvasPadX * 2;
    let x = Math.round(centerX - cw / 2);
    if (monitor && Number.isFinite(monitor.x) && Number.isFinite(monitor.width)) {
        const minX = Math.round(monitor.x - canvasPadX);
        const maxX = Math.round(monitor.x + monitor.width - bodyWidth - canvasPadX);
        if (maxX >= minX)
            x = Math.max(minX, Math.min(maxX, x));
    }
    return x;
}

export function formatMonitorLabel(info) {
    const connector = info.connector || 'Display';
    const detail = info.model || info.description || '';
    const res = info.width > 0 && info.height > 0 ? `${info.width}x${info.height}` : '';
    const parts = [connector];
    if (detail)
        parts.push(`- ${detail}`);
    if (res)
        parts.push(`(${res})`);
    return parts.join(' ');
}

export function buildMonitorChoices(connected, savedMode, savedConnector, savedCenter = '') {
    const choices = [
        { mode: 'primary', connector: '', center: '', label: 'Main display' },
        { mode: 'external', connector: '', center: '', label: 'External monitor (auto)' },
    ];

    let foundSavedConnector = false;
    for (const info of connected) {
        if (!info.connector)
            continue;
        if (savedMode === 'connector' && info.connector === savedConnector)
            foundSavedConnector = true;
        choices.push({
            mode: 'connector',
            connector: info.connector,
            center: formatCenter(info.x, info.y, info.width, info.height),
            label: formatMonitorLabel(info),
        });
    }

    if (savedMode === 'connector' && savedConnector && !foundSavedConnector) {
        choices.push({
            mode: 'connector',
            connector: savedConnector,
            center: savedCenter || '',
            label: `${savedConnector} (disconnected)`,
        });
    }

    return choices;
}

export function findSelectedChoiceIndex(choices, savedMode, savedConnector) {
    if (savedMode === 'external')
        return choices.findIndex(c => c.mode === 'external');
    if (savedMode === 'connector' && savedConnector) {
        const idx = choices.findIndex(c => c.mode === 'connector' && c.connector === savedConnector);
        if (idx >= 0)
            return idx;
    }
    return 0;
}
