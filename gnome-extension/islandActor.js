// Cutie Dynamic Island actor for GNOME Shell 50 (Wayland).
// Mirrors the original Windows/macOS Cutie design, geometry, icons, themes,
// and page layouts from crates/poni/src/{island,activities,pages/*.rs}.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import St from 'gi://St';

import {
    clampExpandedActorX,
    clampPositionX,
    computeIslandCenterX,
} from './monitorHelpers.js';
import {
    IslandMorph,
    PAGE_SWITCH,
    contentTransform,
    ghostScale,
    hoverLiftGeom,
    outgoingLeft,
    pageTransitionFrame,
    tabOrderIndex,
} from './motionHelpers.js';
import {
    PILL_TOP_GAP,
    SHOULDER,
    createIcon,
    drawDayBars,
    drawEqualizer,
    drawEyes,
    drawIslandBackdrop,
    drawOyenHead,
    drawQrCode,
    drawRing,
    drawSparkline,
    drawUsageBar,
    fmtDuration,
    getLook,
} from './uiHelpers.js';

const CANVAS_PAD_X = 28; // Room for concave shoulders (9px) + silky feathered shadow
const CANVAS_PAD_BOTTOM = 28; // Room for soft drop shadow to decay cleanly to 0
const EXPANDED_W = 620;
const HEADER_H = 50;
const PAD = 18;
const CONTENT_W = EXPANDED_W - 2 * PAD; // 584px, identical to Windows

const TABS = [
    { id: 'music', label: 'Music', icon: 'music' },
    { id: 'today', label: 'Today', icon: 'calendar' },
    { id: 'shelf', label: 'Shelf', icon: 'tray' },
    { id: 'clipboard', label: 'Clipboard', icon: 'clipboard' },
    { id: 'tasks', label: 'Tasks', icon: 'list-checks' },
    { id: 'focus', label: 'Focus', icon: 'timer' },
    { id: 'ai', label: 'AI', icon: 'ai' },
    { id: 'oyen', label: 'Cutie', icon: 'oyen-tab' },
    { id: 'health', label: 'Health', icon: 'steps' },
    { id: 'notes', label: 'Notes', icon: 'notes' },
    { id: 'script', label: 'Script', icon: 'script' },
    { id: 'downloads', label: 'Downloads', icon: 'download' },
    { id: 'system', label: 'System', icon: 'gauge' },
    { id: 'caffeine', label: 'Caffeine', icon: 'coffee' },
];

const PAGE_HEIGHTS = {
    music: 148,
    today: 214,
    shelf: 264,
    clipboard: 204,
    tasks: 200,
    focus: 144,
    ai: 256,
    oyen: 176,
    health: 184,
    notes: 230,
    script: 214,
    downloads: 184,
    system: 256,
    caffeine: 170,
    addons: 292,
    settings: 226,
};

const CORE_SETTINGS_TABS = new Set(['music', 'today', 'shelf', 'tasks', 'focus', 'system', 'caffeine']);

const TAB_PREF_KEY = {
    music: 'showMusicTab',
    today: 'showTodayTab',
    shelf: 'showShelfTab',
    clipboard: 'clipboardHistory',
    tasks: 'showTasksTab',
    focus: 'showFocusTab',
    ai: 'showAiTab',
    oyen: 'showOyenTab',
    health: 'showHealthTab',
    notes: 'showNotesTab',
    script: 'showScriptTab',
    downloads: 'showDownloadsTab',
    system: 'showSystemTab',
    caffeine: 'showCaffeineTab',
};

const TAB_SCHEMA_KEY = {
    music: 'show-music-tab',
    today: 'show-today-tab',
    shelf: 'show-shelf-tab',
    tasks: 'show-tasks-tab',
    focus: 'show-focus-tab',
    system: 'show-system-tab',
    caffeine: 'show-caffeine-tab',
};

const WEEKDAY_LONG = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTH_SHORT = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const MONTH_LONG = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const INITIALS = ['M', 'T', 'W', 'T', 'F', 'S', 'S'];

const SYS_MODULES = [
    { id: 'cpu', label: 'CPU', colorKey: 'blue' },
    { id: 'gpu', label: 'GPU', colorKey: 'blue' },
    { id: 'memory', label: 'Memory', colorKey: 'purple' },
    { id: 'disk', label: 'Disk', colorKey: 'blue' },
    { id: 'network', label: 'Network', colorKey: 'blue' },
    { id: 'battery', label: 'Battery', colorKey: 'green' },
    { id: 'audio', label: 'Audio', colorKey: 'orange' },
];

const THUMB_MEDIA_EXTS = new Set([
    'mp4', 'mkv', 'webm', 'mov', 'avi', 'm4v', 'ogv', 'mp3', 'm4a', 'flac',
]);

function shortText(text, maxLen) {
    if (!text)
        return '';
    return text.length > maxLen ? `${text.slice(0, maxLen - 1)}...` : text;
}

function escapeCssUrl(path) {
    return encodeURI(`file://${path}`).replace(/[()'"]/g, c => `%${c.charCodeAt(0).toString(16)}`);
}

function friendlyPlayer(busName) {
    const raw = (busName || '').replace(/^org\.mpris\.MediaPlayer2\./, '').split('.')[0];
    if (!raw)
        return 'Player';
    return raw.charAt(0).toUpperCase() + raw.slice(1);
}

function makeSwitch(on, onClick) {
    const btn = new St.Button({
        style_class: on ? 'cutie-switch on' : 'cutie-switch',
        width: 30,
        height: 18,
        reactive: true,
        can_focus: true,
        y_align: Clutter.ActorAlign.CENTER,
        x_align: Clutter.ActorAlign.END,
    });
    const track = new St.Widget({
        layout_manager: new Clutter.FixedLayout(),
        width: 30,
        height: 18,
        reactive: false,
    });
    const knob = new St.Widget({
        style_class: 'cutie-switch-knob',
        width: 14,
        height: 14,
        reactive: false,
    });
    knob.set_position(on ? 14 : 2, 2);
    track.add_child(knob);
    btn.set_child(track);
    btn.connect('clicked', onClick);
    return btn;
}

export const IslandActor = GObject.registerClass(
class CutieIslandActor extends St.Widget {
    _init(extensionDir, callbacks) {
        super._init({
            style_class: 'cutie-root',
            layout_manager: new Clutter.FixedLayout(),
            reactive: true,
            can_focus: true,
            track_hover: true,
            accessible_name: 'Cutie Dynamic Island',
        });

        this._extDir = extensionDir;
        this._callbacks = callbacks ?? {};

        this._expanded = false;
        this._pinned = false;
        this._seeking = false;
        this._seekTargetS = null;
        this._seekCommittedS = null;
        this._status = 'offline';
        this._statusMessage = 'Cutie backend is not running';
        this._activePage = 'music';
        this._sysModule = 'cpu';
        this._state = {};
        this._capabilities = {};

        this._anchorCenterX = 0;
        this._anchorTopY = 0;
        this._panelHeight = 30;
        this._monitorBounds = null;
        this._positionX = 0.5;
        this._bodyW = 84;
        this._bodyH = 30;
        this._bodyR = 14;

        this._prefs = {
            hoverOpenDelayMs: 220,
            collapseDelayMs: 0,
            expandedWidth: EXPANDED_W,
            hideInFullscreen: true,
            reducedMotion: false,
            theme: 'classic',
            idleStyle: 'clock',
            showMusicTab: true,
            showTodayTab: true,
            showShelfTab: true,
            showTasksTab: true,
            showFocusTab: true,
            showAiTab: false,
            showOyenTab: true,
            showHealthTab: false,
            showNotesTab: false,
            showScriptTab: false,
            showDownloadsTab: false,
            showSystemTab: true,
            showCaffeineTab: true,
            clipboardHistory: false,
        };
        this._todayMonthOffset = 0;
        this._todayPickKey = null;
        this._todayMode = 'events'; // 'events' | 'ics' | 'google' | 'mail'
        this._oyenLookX = 0;
        this._oyenLookY = 0;
        this._clipboardItems = [];
        this._clipboardCopiedTimerId = 0;
        this._clipboardCopied = false;
        this._thumbCache = new Map();
        this._thumbInFlight = new Set();
        this._destroyed = false;
        this._updateCheckText = '';
        this._updateChecking = false;
        this._aiServicesView = false;
        this._aiEditingId = null;
        this._aiKeyDraft = '';
        this._aiAutoRequested = false;
        this._aiRenderSig = null;
        this._aiKeyEntry = null;
        this._lastIconThemeKey = null;

        this._openTimeoutId = 0;
        this._closeTimeoutId = 0;
        this._hudTimerId = 0;
        this._hudActive = false;
        this._lastHudSeq = null;
        this._eqTimerId = 0;
        this._sysTimerId = 0;
        this._blinkTimerId = 0;
        this._blinkEndTimerId = 0;
        this._blinking = false;
        this._morph = new IslandMorph({ w: 84, h: 30, r: 14, dy: 0 });
        this._morphInitialized = false;
        this._outgoing = null; // { kind: 'collapsed'|'expanded', t0, fromGeom, fromAlpha }
        this._pageAnim = null; // { from, to, t0, dir }
        this._expandedLayoutGeom = { w: EXPANDED_W, h: HEADER_H + 148 + PAD };
        this._lastAnimNowS = 0;
        this._animTimeline = new Clutter.Timeline({ duration: 60000 });
        this._animTimeline.set_repeat_count(-1);
        this._animTimeline.set_actor(this);
        this._animFrameId = this._animTimeline.connect('new-frame', () => this._onAnimFrame());
        this._signals = [];
        this._tabButtons = new Map();
        this._tabLabels = new Map();
        this._pages = new Map();
        this._sysChips = new Map();

        // Cairo backdrop renders exact concave-shoulder silhouette + shadows.
        this._backdrop = new St.DrawingArea({
            reactive: false,
        });
        this._backdrop.connect('repaint', area => this._repaintBackdrop(area));
        this.add_child(this._backdrop);

        // Inner body container sits flush inside the backdrop silhouette and clips
        // content cleanly while the liquid outline morphs.
        this._body = new St.Widget({
            layout_manager: new Clutter.FixedLayout(),
            clip_to_allocation: true,
            reactive: false,
        });
        this.add_child(this._body);

        this._buildCollapsed();
        this._buildExpanded();

        this._signals.push([this, this.connect('notify::hover', () => this._onHoverChanged())]);
        this._signals.push([this, this.connect('button-press-event', (_a, ev) => this._onButtonPress(ev))]);
        this._signals.push([this, this.connect('key-press-event', (_a, ev) => this._onKeyPress(ev))]);
        this._signals.push([this, this.connect('destroy', () => this._cleanup())]);

        this._syncAll();
    }

    _iconVariant() {
        if (this._prefs.theme === 'oyen')
            return 'oyen';
        if (this._prefs.theme === 'diorama')
            return this._state.diorama_is_day !== false ? 'diorama' : 'diorama-night';
        return 'default';
    }

    _accentVariant() {
        if (this._prefs.theme === 'oyen')
            return 'accent-oyen';
        if (this._prefs.theme === 'diorama')
            return this._state.diorama_is_day !== false ? 'accent-diorama' : 'accent-diorama-night';
        return 'accent';
    }

    _icon(name, size = 16, cls = 'cutie-icon', variant = null) {
        if (name === 'oyen-tab')
            return createIcon(this._extDir, 'oyen-tab', size, cls, 'default');
        const resolved = variant === 'accent'
            ? this._accentVariant()
            : (variant ?? this._iconVariant());
        return createIcon(this._extDir, name, size, cls, resolved);
    }

    _look() {
        const isDay = this._state.diorama_is_day !== false;
        return getLook(this._prefs.theme, isDay);
    }

    _syncThemeClass() {
        this.remove_style_class_name('oyen');
        this.remove_style_class_name('diorama-day');
        this.remove_style_class_name('diorama-night');
        if (this._prefs.theme === 'oyen')
            this.add_style_class_name('oyen');
        else if (this._prefs.theme === 'diorama')
            this.add_style_class_name(this._state.diorama_is_day !== false ? 'diorama-day' : 'diorama-night');

        const key = this._iconVariant();
        if (this._lastIconThemeKey !== key) {
            this._lastIconThemeKey = key;
            this._refreshThemedIcons();
        }
    }

    _refreshThemedIcons() {
        if (this._boltIcon && this._collapsedLayer) {
            const wasVis = this._boltIcon.visible;
            const nextBolt = this._icon('bolt', 11, 'cutie-icon-accent', 'accent');
            nextBolt.visible = wasVis;
            nextBolt.reactive = false;
            nextBolt.y_align = Clutter.ActorAlign.CENTER;
            this._collapsedLayer.replace_child(this._boltIcon, nextBolt);
            this._boltIcon = nextBolt;
        }
        if (this._mediaArtLg) {
            this._mediaArtPlaceholder = this._icon('music', 36, 'cutie-icon-dim');
            if (!this._state.media_art_path)
                this._mediaArtLg.set_child(this._mediaArtPlaceholder);
        }
        if (this._prevBtn)
            this._prevBtn.set_child(this._icon('prev', 18, 'cutie-icon'));
        if (this._nextBtn)
            this._nextBtn.set_child(this._icon('next', 18, 'cutie-icon'));
        if (this._shelfEmpty && this._shelfEmptyIcon) {
            const nextIc = this._icon('tray', 26, 'cutie-icon-dim');
            nextIc.x_align = Clutter.ActorAlign.CENTER;
            this._shelfEmpty.replace_child(this._shelfEmptyIcon, nextIc);
            this._shelfEmptyIcon = nextIc;
        }
        if (this._clipEmpty && this._clipEmptyIcon) {
            const nextIc = this._icon('clipboard', 26, 'cutie-icon-dim');
            nextIc.x_align = Clutter.ActorAlign.CENTER;
            this._clipEmpty.replace_child(this._clipEmptyIcon, nextIc);
            this._clipEmptyIcon = nextIc;
        }
        if (this._taskInputRow && this._tasksPlusIcon) {
            const nextIc = this._icon('plus', 15, 'cutie-icon-dim');
            nextIc.y_align = Clutter.ActorAlign.CENTER;
            this._taskInputRow.replace_child(this._tasksPlusIcon, nextIc);
            this._tasksPlusIcon = nextIc;
        }
    }

    _onButtonPress(event) {
        if (event.get_button() !== Clutter.BUTTON_PRIMARY)
            return Clutter.EVENT_PROPAGATE;
        if (!this._expanded) {
            this._cancelOpen();
            this._cancelClose();
            this._setExpanded(true);
            this.grab_key_focus();
            return Clutter.EVENT_STOP;
        }
        return Clutter.EVENT_PROPAGATE;
    }

    _onKeyPress(event) {
        if (this._expanded && event.get_key_symbol() === Clutter.KEY_Escape) {
            this._pinned = false;
            this._setExpanded(false);
            return Clutter.EVENT_STOP;
        }
        if (this._expanded && this._activePage === 'shelf') {
            const sym = event.get_key_symbol();
            const ctrl = (event.get_state() & Clutter.ModifierType.CONTROL_MASK) !== 0;
            if (ctrl && (sym === Clutter.KEY_v || sym === Clutter.KEY_V)) {
                this._pasteToShelf();
                return Clutter.EVENT_STOP;
            }
        }
        return Clutter.EVENT_PROPAGATE;
    }

    _pasteToShelf() {
        try {
            St.Clipboard.get_default().get_text(St.ClipboardType.CLIPBOARD, (_clip, text) => {
                const val = (text || '').trim();
                if (val)
                    this._callbacks.onCommand?.('shelf.add_text', { text: val });
            });
        } catch (err) {
            console.warn(`Cutie: clipboard paste unavailable: ${err.message}`);
        }
    }

    _repaintBackdrop(area) {
        const cr = area.get_context();
        const [cw, ch] = area.get_surface_size();
        const look = this._look();
        const floating = this._morph ? this._morph.floating() : look.floating;
        const topOffset = this._morph ? this._morph.topValue() : (look.floating ? PILL_TOP_GAP : 0);
        const bx = CANVAS_PAD_X;
        const by = topOffset;
        const isExpanded = this._expanded || Boolean(this._outgoing && this._outgoing.kind === 'expanded');
        const showDioramaPill = this._prefs.theme === 'diorama' && !isExpanded && !this._hudActive && !this._state.focus_running && !(this._state.media_playing && this._state.show_media_activity !== false) && Boolean(this._state.diorama_path);
        drawIslandBackdrop(
            cr,
            cw,
            ch,
            bx,
            by,
            this._bodyW,
            this._bodyH,
            this._bodyR,
            { ...look, floating, skipSurface: showDioramaPill },
            isExpanded
        );
        cr.$dispose();
    }

    _buildCollapsed() {
        this._collapsedBin = new St.Bin({
            reactive: false,
            x_align: Clutter.ActorAlign.FILL,
            y_align: Clutter.ActorAlign.FILL,
        });
        this._collapsedBin.set_pivot_point(0.5, 0.5);
        this._collapsedLayer = new St.BoxLayout({
            vertical: false,
            reactive: false,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._collapsedBin.set_child(this._collapsedLayer);
        this._body.add_child(this._collapsedBin);

        // Offline pill dot + "Cutie"
        this._offlineDot = new St.Widget({
            style_class: 'cutie-collapsed-offline-dot',
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        // Timer mini ring
        this._miniRing = new St.DrawingArea({
            width: 20,
            height: 20,
            reactive: false,
            visible: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._miniRing.connect('repaint', area => {
            const cr = area.get_context();
            const look = this._look();
            const isBreak = (this._state.focus_phase || '').toLowerCase().includes('break');
            const col = isBreak ? look.green : look.orange;
            drawRing(cr, 10, 10, 8, 2.3, Number(this._state.focus_progress ?? 0), look.track, col);
            cr.$dispose();
        });

        // Media mini art
        this._miniArt = new St.Widget({
            style_class: 'cutie-art-sm',
            reactive: false,
            visible: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        // Oyen / Eyes canvas
        this._idleCanvas = new St.DrawingArea({
            width: 44,
            height: 26,
            reactive: false,
            visible: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._idleCanvas.connect('repaint', area => {
            const cr = area.get_context();
            const [w, h] = area.get_surface_size();
            const look = this._look();
            const hour = new Date().getHours();
            const isNight = hour >= 0 && hour < 5;
            const mood = isNight ? 'sleep' : (this._state.media_playing ? 'happy' : 'idle');
            const nowSec = GLib.get_monotonic_time() / 1e6;
            if (this._prefs.theme === 'oyen') {
                drawOyenHead(cr, w / 2, h - 2, this._prefs.idleStyle === 'eyes' ? 28 : 21, this._blinking, {
                    mood,
                    lookX: this._oyenLookX,
                    lookY: this._oyenLookY,
                    timeSec: nowSec,
                });
            } else {
                drawEyes(cr, w / 2, h / 2, this._oyenLookX * 3.0, this._blinking, look.ink);
            }
            cr.$dispose();
        });

        // Charging bolt / low battery %
        this._boltIcon = this._icon('bolt', 11, 'cutie-icon-accent', 'accent');
        this._boltIcon.visible = false;
        this._boltIcon.reactive = false;
        this._boltIcon.y_align = Clutter.ActorAlign.CENTER;

        this._lowBatLabel = new St.Label({
            style_class: 'cutie-collapsed-badge-low',
            text: '',
            reactive: false,
            visible: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._collapsedLabel = new St.Label({
            style_class: 'cutie-collapsed-clock',
            text: 'Cutie',
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._collapsedLyricLbl = new St.Label({
            style_class: 'cutie-collapsed-lyric',
            text: '',
            reactive: false,
            visible: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._collapsedLyricLbl.clutter_text.set_single_line_mode(true);
        this._collapsedLyricLbl.clutter_text.set_ellipsize(Pango.EllipsizeMode.END);

        this._eqCanvas = new St.DrawingArea({
            width: 20,
            height: 16,
            reactive: false,
            visible: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._eqCanvas.connect('repaint', area => {
            const cr = area.get_context();
            const look = this._look();
            const playing = Boolean(this._state.media_playing);
            drawEqualizer(cr, 0, 0, 20, 16, look.accent, playing, GLib.get_monotonic_time() / 1_000_000);
            cr.$dispose();
        });

        this._collapsedLayer.add_child(this._offlineDot);
        this._collapsedLayer.add_child(this._idleCanvas);
        this._collapsedLayer.add_child(this._miniRing);
        this._collapsedLayer.add_child(this._miniArt);
        this._collapsedLayer.add_child(this._boltIcon);
        this._collapsedLayer.add_child(this._lowBatLabel);
        this._collapsedLayer.add_child(this._collapsedLabel);
        this._collapsedLayer.add_child(this._collapsedLyricLbl);
        this._collapsedLayer.add_child(this._eqCanvas);

        // HUD pop-up overlay (Volume, Bluetooth connected, Charger/battery).
        this._hudLayer = new St.BoxLayout({
            vertical: false,
            visible: false,
            reactive: false,
            x_align: Clutter.ActorAlign.FILL,
            y_align: Clutter.ActorAlign.CENTER,
            style_class: 'cutie-hud-row',
        });
        this._hudBadge = new St.Bin({
            style_class: 'cutie-hud-bt-badge',
            visible: false,
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._hudIcon = this._icon('volume', 16, 'cutie-icon');
        this._hudIcon.y_align = Clutter.ActorAlign.CENTER;
        this._hudTextCol = new St.BoxLayout({
            vertical: true,
            visible: false,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._hudTitleLbl = new St.Label({ style_class: 'cutie-hud-title', text: '' });
        this._hudSubLbl = new St.Label({ style_class: 'cutie-hud-sub', text: '' });
        this._hudTextCol.add_child(this._hudTitleLbl);
        this._hudTextCol.add_child(this._hudSubLbl);

        this._hudBarTrack = new St.Widget({
            style_class: 'cutie-hud-bar-track',
            layout_manager: new Clutter.FixedLayout(),
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
            visible: false,
            reactive: false,
        });
        this._hudBarFill = new St.Widget({
            style_class: 'cutie-hud-bar-fill',
            width: 0,
            height: 4,
            reactive: false,
        });
        this._hudBarTrack.add_child(this._hudBarFill);

        this._hudBatPill = new St.Widget({
            style_class: 'cutie-hud-bat-pill',
            layout_manager: new Clutter.FixedLayout(),
            width: 18,
            height: 10,
            visible: false,
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._hudBatFill = new St.Widget({
            style_class: 'cutie-hud-bat-fill',
            width: 10,
            height: 6,
            reactive: false,
        });
        this._hudBatFill.set_position(2, 2);
        this._hudBatPill.add_child(this._hudBatFill);

        this._hudPctLbl = new St.Label({
            style_class: 'cutie-hud-pct',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
            visible: false,
        });

        this._hudLayer.add_child(this._hudBadge);
        this._hudLayer.add_child(this._hudIcon);
        this._hudLayer.add_child(this._hudTextCol);
        this._hudLayer.add_child(this._hudBarTrack);
        this._hudLayer.add_child(this._hudBatPill);
        this._hudLayer.add_child(this._hudPctLbl);
        this._collapsedLayer.add_child(this._hudLayer);
    }

    _buildExpanded() {
        this._expandedLayer = new St.BoxLayout({
            vertical: true,
            visible: false,
            reactive: false,
        });
        this._expandedLayer.set_pivot_point(0.5, 0.0);
        this._body.add_child(this._expandedLayer);

        // ---- Header (HEADER_H = 50px: 6px top + 36px row + 8px gap)
        this._header = new St.BoxLayout({
            style_class: 'cutie-header',
            vertical: false,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });

        const tabRow = new St.BoxLayout({
            style_class: 'cutie-tab-row',
            vertical: false,
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });

        for (const tab of TABS) {
            const btn = new St.Button({
                style_class: 'cutie-tab',
                reactive: true,
                can_focus: true,
                accessible_name: tab.label,
                y_align: Clutter.ActorAlign.CENTER,
            });
            const inner = new St.BoxLayout({
                style_class: 'cutie-tab-inner',
                vertical: false,
                y_align: Clutter.ActorAlign.CENTER,
            });
            const ic = this._icon(tab.icon, 16, 'cutie-icon-dim');
            ic.y_align = Clutter.ActorAlign.CENTER;
            const lbl = new St.Label({
                text: tab.label,
                visible: false,
                y_align: Clutter.ActorAlign.CENTER,
            });
            inner.add_child(ic);
            inner.add_child(lbl);
            btn.set_child(inner);
            btn.connect('clicked', () => this._selectPage(tab.id));
            this._tabButtons.set(tab.id, { btn, icon: ic, label: lbl });
            tabRow.add_child(btn);
        }

        // Add-ons / More features button right next to System tab (matching Windows header).
        this._addonsBtn = new St.Button({
            style_class: 'cutie-tab',
            reactive: true,
            can_focus: true,
            accessible_name: 'Add-ons and more features',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._addonsIcon = this._icon('addons', 16, 'cutie-icon-dim');
        this._addonsBtn.set_child(this._addonsIcon);
        this._addonsBtn.connect('clicked', () => {
            this._selectPage(this._activePage === 'addons' ? 'system' : 'addons');
        });
        tabRow.add_child(this._addonsBtn);

        this._pinBtn = new St.Button({
            style_class: 'cutie-hdr-icon-btn',
            reactive: true,
            can_focus: true,
            accessible_name: 'Pin island open',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._pinIcon = this._icon('pin', 15, 'cutie-icon-dim');
        this._pinBtn.set_child(this._pinIcon);
        this._pinBtn.connect('clicked', () => {
            this._pinned = !this._pinned;
            this._syncHeader();
            if (!this._pinned && !this.hover)
                this._setExpanded(false);
        });

        this._gearBtn = new St.Button({
            style_class: 'cutie-hdr-icon-btn',
            reactive: true,
            can_focus: true,
            accessible_name: 'Settings',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._gearIcon = this._icon('gear', 15, 'cutie-icon-dim');
        this._gearBtn.set_child(this._gearIcon);
        this._gearBtn.connect('clicked', () => {
            this._selectPage(this._activePage === 'settings' ? 'music' : 'settings');
        });

        this._hdrDate = new St.Label({
            style_class: 'cutie-hdr-date',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._hdrClock = new St.Label({
            style_class: 'cutie-hdr-clock',
            text: '--:--',
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._header.add_child(tabRow);
        this._header.add_child(this._pinBtn);
        this._header.add_child(this._gearBtn);
        this._header.add_child(this._hdrDate);
        this._header.add_child(this._hdrClock);
        this._expandedLayer.add_child(this._header);

        // Offline banner (shown only when backend disconnected)
        this._offlineBox = new St.BoxLayout({
            style_class: 'cutie-tile',
            vertical: true,
            x_expand: true,
            visible: false,
        });
        this._offlineTitle = new St.Label({
            style_class: 'cutie-ts-headline',
            text: 'Cutie backend is offline',
        });
        this._offlineMsg = new St.Label({
            style_class: 'cutie-ts-dim',
            text: 'Start the service or install cutie-backend.',
        });
        this._offlineCmd = new St.Label({
            style_class: 'cutie-mono',
            text: 'systemctl --user start cutie.service',
        });
        this._offlineBox.add_child(this._offlineTitle);
        this._offlineBox.add_child(this._offlineMsg);
        this._offlineBox.add_child(this._offlineCmd);
        this._expandedLayer.add_child(this._offlineBox);

        this._pageHost = new St.Widget({
            layout_manager: new Clutter.BinLayout(),
            x_expand: true,
            y_expand: true,
            clip_to_allocation: true,
        });
        this._expandedLayer.add_child(this._pageHost);

        this._buildMusicPage();
        this._buildTodayPage();
        this._buildShelfPage();
        this._buildClipboardPage();
        this._buildTasksPage();
        this._buildFocusPage();
        this._buildAiPage();
        this._buildOyenPage();
        this._buildHealthPage();
        this._buildNotesPage();
        this._buildScriptPage();
        this._buildDownloadsPage();
        this._buildSystemPage();
        this._buildCaffeinePage();
        this._buildAddonsPage();
        this._buildSettingsPage();
    }

    _buildMusicPage() {
        const page = new St.BoxLayout({ vertical: false, x_expand: true, y_expand: true, style: 'spacing: 16px;' });

        // Left: 104x104 art
        this._mediaArtLg = new St.Bin({
            style_class: 'cutie-art-lg',
            width: 104,
            height: 104,
            y_align: Clutter.ActorAlign.START,
        });
        this._mediaArtPlaceholder = this._icon('music', 36, 'cutie-icon-dim');
        this._mediaArtLg.set_child(this._mediaArtPlaceholder);
        page.add_child(this._mediaArtLg);

        // Middle: track info + seek bar + transport
        const mid = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        this._mediaTitle = new St.Label({ style_class: 'cutie-ts-headline', text: 'Nothing playing' });
        this._mediaArtist = new St.Label({ style_class: 'cutie-ts-dim', text: 'Start Spotify, VLC, or a browser player' });

        const sourceRow = new St.BoxLayout({ vertical: false, style: 'spacing: 6px; padding-top: 2px;' });
        this._playerDot = new St.Widget({ style_class: 'cutie-player-dot', y_align: Clutter.ActorAlign.CENTER });
        this._mediaPlayerLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: 'MPRIS', y_align: Clutter.ActorAlign.CENTER });
        sourceRow.add_child(this._playerDot);
        sourceRow.add_child(this._mediaPlayerLbl);

        this._seekHit = new St.Widget({
            style_class: 'cutie-seek-hit',
            layout_manager: new Clutter.BinLayout(),
            x_expand: true,
            reactive: true,
            track_hover: true,
            accessible_name: 'Playback progress bar',
        });
        this._seekTrack = new St.Widget({
            style_class: 'cutie-seek-track',
            layout_manager: new Clutter.FixedLayout(),
            x_expand: true,
            x_align: Clutter.ActorAlign.FILL,
            y_align: Clutter.ActorAlign.CENTER,
            reactive: false,
        });
        this._seekFill = new St.Widget({ style_class: 'cutie-seek-fill', width: 0, height: 4, reactive: false });
        this._seekKnob = new St.Widget({ style_class: 'cutie-seek-knob', width: 10, height: 10, reactive: false, visible: false });
        this._seekKnob.set_position(0, -3);
        this._seekTrack.add_child(this._seekFill);
        this._seekTrack.add_child(this._seekKnob);
        this._seekHit.add_child(this._seekTrack);

        this._seekTrack.connect('notify::width', () => this._updateSeekVisuals());
        this._seekHit.connect('notify::hover', () => {
            this._seekKnob.visible = this._seekHit.hover && Number(this._state.media_duration_s ?? 0) > 0;
        });
        this._seekHit.connect('button-press-event', (_actor, event) => {
            if (event.get_button() !== Clutter.BUTTON_PRIMARY)
                return Clutter.EVENT_PROPAGATE;
            this._seeking = true;
            this._seekTargetS = null;
            this._seekCommittedS = null;
            this._handleSeekEvent(event, true);
            return Clutter.EVENT_STOP;
        });
        this._seekHit.connect('motion-event', (_actor, event) => {
            if ((event.get_state() & Clutter.ModifierType.BUTTON1_MASK) === 0) {
                if (this._seeking) {
                    this._seeking = false;
                    if (this._seekTargetS !== null)
                        this._commitSeekPosition(this._seekTargetS);
                }
                return Clutter.EVENT_PROPAGATE;
            }
            if (this._seeking)
                this._handleSeekEvent(event, false);
            return Clutter.EVENT_STOP;
        });
        this._seekHit.connect('button-release-event', (_actor, event) => {
            if (event.get_button() !== Clutter.BUTTON_PRIMARY)
                return Clutter.EVENT_PROPAGATE;
            if (this._seeking) {
                this._seeking = false;
                this._handleSeekEvent(event, true);
            }
            return Clutter.EVENT_STOP;
        });
        this._seekHit.connect('leave-event', (_actor, event) => {
            if (this._seeking && (event.get_state() & Clutter.ModifierType.BUTTON1_MASK) === 0) {
                this._seeking = false;
                if (this._seekTargetS !== null)
                    this._commitSeekPosition(this._seekTargetS);
            }
            return Clutter.EVENT_PROPAGATE;
        });

        const timesRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'padding-top: 2px;' });
        this._mediaPosLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '0:00', x_expand: true });
        this._mediaRemLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '-0:00' });
        timesRow.add_child(this._mediaPosLbl);
        timesRow.add_child(this._mediaRemLbl);

        const controls = new St.BoxLayout({
            vertical: false,
            x_align: Clutter.ActorAlign.CENTER,
            style: 'spacing: 14px; padding-top: 8px;',
        });
        const prevBtn = new St.Button({ style_class: 'cutie-ctrl-btn', reactive: true, can_focus: true, accessible_name: 'Previous track' });
        prevBtn.set_child(this._icon('prev', 18, 'cutie-icon'));
        prevBtn.connect('clicked', () => this._callbacks.onCommand?.('media.previous', {}));
        this._prevBtn = prevBtn;

        this._playDiscBtn = new St.Button({ style_class: 'cutie-play-disc', reactive: true, can_focus: true, accessible_name: 'Play or pause' });
        this._playDiscIcon = this._icon('play', 20, 'cutie-icon-dark', 'dark');
        this._playDiscBtn.set_child(this._playDiscIcon);
        this._playDiscBtn.connect('clicked', () => this._callbacks.onCommand?.('media.play_pause', {}));

        const nextBtn = new St.Button({ style_class: 'cutie-ctrl-btn', reactive: true, can_focus: true, accessible_name: 'Next track' });
        nextBtn.set_child(this._icon('next', 18, 'cutie-icon'));
        nextBtn.connect('clicked', () => this._callbacks.onCommand?.('media.next', {}));
        this._nextBtn = nextBtn;

        controls.add_child(prevBtn);
        controls.add_child(this._playDiscBtn);
        controls.add_child(nextBtn);

        mid.add_child(this._mediaTitle);
        mid.add_child(this._mediaArtist);
        mid.add_child(sourceRow);
        mid.add_child(this._seekHit);
        mid.add_child(timesRow);
        mid.add_child(controls);
        page.add_child(mid);

        // Right (42%): synced lyrics column (full height divider)
        const lyrCol = new St.BoxLayout({
            style_class: 'cutie-lyrics-col',
            vertical: true,
            width: 215,
            y_expand: true,
        });
        const lyrInner = new St.BoxLayout({
            vertical: true,
            x_expand: true,
            y_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
            style: 'spacing: 6px;',
        });
        this._lyrPrev2 = new St.Label({ style_class: 'cutie-lyric-dim', text: '' });
        this._lyrPrev = new St.Label({ style_class: 'cutie-lyric-dim', text: '' });
        this._lyrCur = new St.Label({ style_class: 'cutie-lyric-cur', text: 'No lyrics loaded' });
        this._lyrNext = new St.Label({ style_class: 'cutie-lyric-dim', text: '' });
        this._lyrNext2 = new St.Label({ style_class: 'cutie-lyric-dim', text: '' });
        this._lyrCur.clutter_text.set_line_wrap(true);
        lyrInner.add_child(this._lyrPrev2);
        lyrInner.add_child(this._lyrPrev);
        lyrInner.add_child(this._lyrCur);
        lyrInner.add_child(this._lyrNext);
        lyrInner.add_child(this._lyrNext2);
        lyrCol.add_child(lyrInner);
        page.add_child(lyrCol);

        this._pages.set('music', page);
        this._pageHost.add_child(page);
    }

    _buildTodayPage() {
        const page = new St.BoxLayout({ vertical: false, x_expand: true, y_expand: true, style: 'spacing: 20px;' });

        // Left: month/year header with < > arrows + clickable Monday-first month grid
        const left = new St.BoxLayout({ vertical: true, width: 170, style: 'spacing: 4px;' });
        const navRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 4px;' });
        this._todayWeekday = new St.Label({ style_class: 'cutie-ts-caption-strong', text: '', x_expand: true, y_align: Clutter.ActorAlign.CENTER });
        const prevBtn = new St.Button({ style_class: 'cutie-cal-btn', label: '‹', width: 20, height: 18, reactive: true, can_focus: true, accessible_name: 'Previous month' });
        prevBtn.connect('clicked', () => {
            this._todayMonthOffset -= 1;
            this._todayPickKey = null;
            this._syncToday();
        });
        const nextBtn = new St.Button({ style_class: 'cutie-cal-btn', label: '›', width: 20, height: 18, reactive: true, can_focus: true, accessible_name: 'Next month' });
        nextBtn.connect('clicked', () => {
            this._todayMonthOffset += 1;
            this._todayPickKey = null;
            this._syncToday();
        });
        navRow.add_child(this._todayWeekday);
        navRow.add_child(prevBtn);
        navRow.add_child(nextBtn);
        left.add_child(navRow);

        const dateBtn = new St.Button({ style_class: 'cutie-cal-btn', reactive: true, can_focus: true, x_align: Clutter.ActorAlign.START });
        this._todayDateBig = new St.Label({ style_class: 'cutie-ts-value', text: '' });
        dateBtn.set_child(this._todayDateBig);
        dateBtn.connect('clicked', () => {
            this._todayMonthOffset = 0;
            this._todayPickKey = null;
            this._todayMode = 'events';
            this._syncToday();
        });
        left.add_child(dateBtn);

        this._calBox = new St.BoxLayout({ vertical: true, style: 'spacing: 2px; padding-top: 2px;' });
        left.add_child(this._calBox);
        page.add_child(left);

        // Right: day events / inline .ics editor / inline Google OAuth / Gmail inbox + footer
        const right = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 6px;' });
        this._todayRightBody = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 6px;' });
        this._todayFooter = new St.BoxLayout({ vertical: false, x_expand: true, x_align: Clutter.ActorAlign.END, style: 'spacing: 6px;' });
        right.add_child(this._todayRightBody);
        right.add_child(this._todayFooter);

        page.add_child(right);
        this._pages.set('today', page);
        this._pageHost.add_child(page);
    }

    _buildAiPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });
        const top = new St.BoxLayout({ vertical: false, x_expand: true, height: 28, style: 'spacing: 8px;' });

        const noticesRow = new St.BoxLayout({ vertical: false, style: 'spacing: 8px;', y_align: Clutter.ActorAlign.CENTER });
        noticesRow.add_child(new St.Label({ style_class: 'cutie-ts-body', text: 'Tell me before I run out', y_align: Clutter.ActorAlign.CENTER }));
        this._aiNoticesSlot = new St.Bin({ y_align: Clutter.ActorAlign.CENTER });
        noticesRow.add_child(this._aiNoticesSlot);
        top.add_child(noticesRow);

        top.add_child(new St.Widget({ x_expand: true }));

        this._aiUpdatedLbl = new St.Label({
            style_class: 'cutie-ts-footnote',
            text: '',
            y_align: Clutter.ActorAlign.CENTER,
        });
        top.add_child(this._aiUpdatedLbl);

        this._aiRefreshBtn = new St.Button({
            style_class: 'cutie-ai-refresh-btn',
            reactive: true,
            can_focus: true,
            accessible_name: 'Refresh AI usage',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._aiRefreshIcon = this._icon('reset', 15, 'cutie-icon-dim');
        this._aiRefreshBtn.set_child(this._aiRefreshIcon);
        this._aiRefreshBtn.connect('clicked', () => {
            if (!this._state.usage_busy)
                this._callbacks.onCommand?.('usage.refresh', {});
        });
        top.add_child(this._aiRefreshBtn);

        this._aiServicesBtn = new St.Button({
            style_class: 'cutie-pill small',
            reactive: true,
            can_focus: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const svcInner = new St.BoxLayout({ vertical: false, style: 'spacing: 5px;', y_align: Clutter.ActorAlign.CENTER });
        this._aiServicesIcon = this._icon('sliders', 13, 'cutie-icon');
        this._aiServicesIcon.y_align = Clutter.ActorAlign.CENTER;
        this._aiServicesLbl = new St.Label({ text: 'Services', y_align: Clutter.ActorAlign.CENTER });
        svcInner.add_child(this._aiServicesIcon);
        svcInner.add_child(this._aiServicesLbl);
        this._aiServicesBtn.set_child(svcInner);
        this._aiServicesBtn.connect('clicked', () => {
            this._aiServicesView = !this._aiServicesView;
            if (!this._aiServicesView) {
                this._aiEditingId = null;
                this._aiKeyDraft = '';
            }
            this._aiRenderSig = null;
            this._syncAi();
        });
        top.add_child(this._aiServicesBtn);

        page.add_child(top);

        this._aiScroll = new St.ScrollView({
            x_expand: true,
            y_expand: true,
            overlay_scrollbars: true,
        });
        this._aiList = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 8px;' });
        this._aiScroll.set_child(this._aiList);
        page.add_child(this._aiScroll);
        this._pages.set('ai', page);
        this._pageHost.add_child(page);
    }

    _buildOyenPage() {
        const page = new St.BoxLayout({ vertical: false, x_expand: true, y_expand: true, style: 'spacing: 20px;' });
        this._oyenCanvas = new St.DrawingArea({ width: 120, height: 120, reactive: true, y_align: Clutter.ActorAlign.CENTER });
        this._oyenCanvas.connect('repaint', area => {
            const cr = area.get_context();
            const [w, h] = area.get_surface_size();
            const hour = new Date().getHours();
            const isNight = hour >= 0 && hour < 5;
            const mood = isNight ? 'sleep' : (this._state.media_playing ? 'happy' : 'idle');
            const nowSec = GLib.get_monotonic_time() / 1e6;
            drawOyenHead(cr, w / 2, h - 10, 86, this._blinking, {
                mood,
                lookX: this._oyenLookX,
                lookY: this._oyenLookY,
                timeSec: nowSec,
            });
            cr.$dispose();
        });
        this._oyenCanvas.connect('motion-event', (_a, ev) => {
            const [px, py] = ev.get_coords();
            const [ax, ay] = this._oyenCanvas.get_transformed_position();
            const [aw, ah] = this._oyenCanvas.get_size();
            this._oyenLookX = Math.max(-1, Math.min(1, ((px - ax) / Math.max(1, aw)) * 2 - 1));
            this._oyenLookY = Math.max(-1, Math.min(1, ((py - ay) / Math.max(1, ah)) * 2 - 1));
            this._oyenCanvas.queue_repaint();
            return Clutter.EVENT_PROPAGATE;
        });
        page.add_child(this._oyenCanvas);

        const info = new St.BoxLayout({ vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER, style: 'spacing: 6px;' });
        this._oyenMoodLbl = new St.Label({ style_class: 'cutie-ts-headline', text: 'Cutie is keeping an eye on things' });
        info.add_child(this._oyenMoodLbl);
        const body = new St.Label({
            style_class: 'cutie-ts-footnote',
            text: 'Local-first edition: AI usage, Meeting notes, Downloads, and Linux integrations are unlocked locally. Sign-in is intentionally disabled so no data is sent to Oyenza.',
        });
        body.clutter_text.set_line_wrap(true);
        info.add_child(body);
        // Visually matches Windows Oyenza row; click intentionally disabled in local-first build.
        const signInBtn = new St.Button({
            style_class: 'cutie-pill small disabled-look',
            label: 'Sign in with Oyenza (disabled)',
            reactive: false,
            x_align: Clutter.ActorAlign.START,
        });
        info.add_child(signInBtn);
        page.add_child(info);

        this._pages.set('oyen', page);
        this._pageHost.add_child(page);
    }

    _buildHealthPage() {
        const page = new St.BoxLayout({ vertical: false, x_expand: true, y_expand: true, style: 'spacing: 18px;' });
        this._healthRing = new St.DrawingArea({ width: 108, height: 108, reactive: false, y_align: Clutter.ActorAlign.CENTER });
        this._healthRing.connect('repaint', area => {
            const cr = area.get_context();
            const look = this._look();
            const steps = Number(this._state.health_steps ?? 0);
            const goal = Math.max(1, Number(this._state.health_goal ?? 8000));
            drawRing(cr, 54, 54, 44, 8, Math.min(1, steps / goal), look.track, look.green);
            cr.$dispose();
        });
        page.add_child(this._healthRing);

        const col = new St.BoxLayout({ vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER, style: 'spacing: 6px;' });
        this._healthValLbl = new St.Label({ style_class: 'cutie-ts-value', text: '0 steps' });
        this._healthGoalLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: 'Goal: 8,000' });
        this._healthUrlLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '' });
        this._healthUrlLbl.clutter_text.set_line_wrap(true);
        const btnRow = new St.BoxLayout({ vertical: false, style: 'spacing: 6px;' });
        const subBtn = new St.Button({ style_class: 'cutie-pill small', label: '-500', reactive: true, can_focus: true });
        subBtn.connect('clicked', () => this._callbacks.onCommand?.('health.add_steps', { delta: -500 }));
        const addBtn = new St.Button({ style_class: 'cutie-pill small green', label: '+500', reactive: true, can_focus: true });
        addBtn.connect('clicked', () => this._callbacks.onCommand?.('health.add_steps', { delta: 500 }));
        this._healthSyncBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Start Wi-Fi sync', reactive: true, can_focus: true });
        this._healthSyncBtn.connect('clicked', () => {
            const on = Boolean(this._state.health_enabled);
            this._callbacks.onCommand?.(on ? 'health.disable' : 'health.enable', {});
        });
        btnRow.add_child(subBtn);
        btnRow.add_child(addBtn);
        btnRow.add_child(this._healthSyncBtn);
        col.add_child(this._healthValLbl);
        col.add_child(this._healthGoalLbl);
        col.add_child(this._healthUrlLbl);
        col.add_child(btnRow);
        page.add_child(col);

        this._pages.set('health', page);
        this._pageHost.add_child(page);
    }

    _buildNotesPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 6px;' });
        const top = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
        top.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Meeting Notes', x_expand: true, y_align: Clutter.ActorAlign.CENTER }));
        this._notesRecBtn = new St.Button({ style_class: 'cutie-pill small primary', label: 'Record', reactive: true, can_focus: true });
        this._notesRecBtn.connect('clicked', () => {
            this._callbacks.onCommand?.(this._state.notes_recording ? 'notes.stop' : 'notes.start', {});
        });
        this._notesTxBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Transcribe', reactive: true, can_focus: true });
        this._notesTxBtn.connect('clicked', () => this._callbacks.onCommand?.('notes.transcribe', {}));
        const copyBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Copy', reactive: true, can_focus: true });
        copyBtn.connect('clicked', () => {
            const txt = this._state.notes_transcript || '';
            if (txt)
                St.Clipboard.get_default().set_text(St.ClipboardType.CLIPBOARD, txt);
        });
        const cfgBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Whisper / API', reactive: true, can_focus: true });
        cfgBtn.connect('clicked', () => {
            this._notesShowCfg = !this._notesShowCfg;
            this._syncNotes();
        });
        top.add_child(this._notesRecBtn);
        top.add_child(this._notesTxBtn);
        top.add_child(copyBtn);
        top.add_child(cfgBtn);
        page.add_child(top);

        this._notesStatusLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '' });
        this._notesStatusLbl.clutter_text.set_line_wrap(true);
        page.add_child(this._notesStatusLbl);

        this._notesCfgBox = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 5px;', visible: false });
        this._notesModelEntry = new St.Entry({ style_class: 'cutie-entry', hint_text: 'Whisper model path (e.g. /path/ggml-base.en.bin)', can_focus: true });
        this._notesApiUrlEntry = new St.Entry({ style_class: 'cutie-entry', hint_text: 'API URL (e.g. https://api.groq.com/openai/v1/audio/transcriptions)', can_focus: true });
        this._notesApiKeyEntry = new St.Entry({ style_class: 'cutie-entry', hint_text: 'API key (optional if using local whisper-cli)', can_focus: true });
        const saveRow = new St.BoxLayout({ vertical: false, style: 'spacing: 6px;' });
        const saveLocal = new St.Button({ style_class: 'cutie-pill small primary', label: 'Use Local Whisper', reactive: true, can_focus: true });
        saveLocal.connect('clicked', () => {
            this._callbacks.onCommand?.('notes.set_config', { backend: 'local', whisper_model: this._notesModelEntry.text.trim() });
            this._notesShowCfg = false;
        });
        const saveApi = new St.Button({ style_class: 'cutie-pill small', label: 'Use API', reactive: true, can_focus: true });
        saveApi.connect('clicked', () => {
            this._callbacks.onCommand?.('notes.set_config', { backend: 'api', api_url: this._notesApiUrlEntry.text.trim(), api_key: this._notesApiKeyEntry.text.trim() });
            this._notesShowCfg = false;
        });
        saveRow.add_child(saveLocal);
        saveRow.add_child(saveApi);
        this._notesCfgBox.add_child(this._notesModelEntry);
        this._notesCfgBox.add_child(this._notesApiUrlEntry);
        this._notesCfgBox.add_child(this._notesApiKeyEntry);
        this._notesCfgBox.add_child(saveRow);
        page.add_child(this._notesCfgBox);

        this._notesBox = new St.BoxLayout({ style_class: 'cutie-feature-card', vertical: true, x_expand: true, y_expand: true });
        this._notesTextLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: 'Click Record to capture microphone audio with parecord, then Transcribe locally with Whisper or via API.' });
        this._notesTextLbl.clutter_text.set_line_wrap(true);
        this._notesBox.add_child(this._notesTextLbl);
        page.add_child(this._notesBox);

        this._pages.set('notes', page);
        this._pageHost.add_child(page);
    }

    _buildScriptPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });
        const top = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
        top.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Script Reader', x_expand: true, y_align: Clutter.ActorAlign.CENTER }));
        const slower = new St.Button({ style_class: 'cutie-pill small', label: '−', reactive: true, can_focus: true });
        slower.connect('clicked', () => this._callbacks.onCommand?.('script.set_wpm', { wpm: Math.max(100, Number(this._state.script_wpm ?? 175) - 15) }));
        this._scriptWpmLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '175 wpm', y_align: Clutter.ActorAlign.CENTER });
        const faster = new St.Button({ style_class: 'cutie-pill small', label: '+', reactive: true, can_focus: true });
        faster.connect('clicked', () => this._callbacks.onCommand?.('script.set_wpm', { wpm: Math.min(300, Number(this._state.script_wpm ?? 175) + 15) }));
        this._scriptReadBtn = new St.Button({ style_class: 'cutie-pill small primary', label: 'Read', reactive: true, can_focus: true });
        this._scriptReadBtn.connect('clicked', () => {
            if (this._state.script_speaking)
                this._callbacks.onCommand?.('script.stop', {});
            else
                this._callbacks.onCommand?.('script.read', { text: this._scriptEntry.text });
        });
        top.add_child(slower);
        top.add_child(this._scriptWpmLbl);
        top.add_child(faster);
        top.add_child(this._scriptReadBtn);
        page.add_child(top);

        this._scriptEntry = new St.Entry({
            style_class: 'cutie-entry-multiline',
            hint_text: 'Paste or type text to read aloud with speech-dispatcher (spd-say)…',
            can_focus: true,
            x_expand: true,
            y_expand: true,
        });
        this._scriptEntry.clutter_text.set_single_line_mode(false);
        this._scriptEntry.clutter_text.set_line_wrap(true);
        page.add_child(this._scriptEntry);

        this._scriptStatusLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '' });
        page.add_child(this._scriptStatusLbl);

        this._pages.set('script', page);
        this._pageHost.add_child(page);
    }

    _buildDownloadsPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });
        page.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Downloads (yt-dlp)' }));

        this._dlUrlEntry = new St.Entry({
            style_class: 'cutie-entry',
            hint_text: 'Paste video or audio link (https://…)',
            can_focus: true,
            x_expand: true,
        });
        page.add_child(this._dlUrlEntry);

        const qRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 4px;' });
        this._dlQualityBtns = new Map();
        for (const q of [
            { id: 'best', label: 'Best' },
            { id: '1080', label: '1080p' },
            { id: '720', label: '720p' },
            { id: '480', label: '480p' },
            { id: '360', label: '360p' },
            { id: 'audio', label: 'Audio' },
        ]) {
            const btn = new St.Button({ style_class: 'cutie-seg-btn', label: q.label, reactive: true, can_focus: true, x_expand: true });
            btn.connect('clicked', () => this._callbacks.onCommand?.('downloads.set_quality', { quality: q.id }));
            this._dlQualityBtns.set(q.id, btn);
            qRow.add_child(btn);
        }
        page.add_child(qRow);

        const actRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
        this._dlStartBtn = new St.Button({ style_class: 'cutie-pill small primary', label: 'Download', reactive: true, can_focus: true });
        this._dlStartBtn.connect('clicked', () => {
            const url = this._dlUrlEntry.text.trim();
            if (url)
                this._callbacks.onCommand?.('downloads.start', { url, quality: this._state.dl_quality || 'best' });
        });
        const clrBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Clear', reactive: true, can_focus: true });
        clrBtn.connect('clicked', () => { this._dlUrlEntry.text = ''; });
        this._dlStatusLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '', x_expand: true, y_align: Clutter.ActorAlign.CENTER });
        this._dlStatusLbl.clutter_text.set_line_wrap(true);
        actRow.add_child(this._dlStartBtn);
        actRow.add_child(clrBtn);
        actRow.add_child(this._dlStatusLbl);
        page.add_child(actRow);

        this._pages.set('downloads', page);
        this._pageHost.add_child(page);
    }

    _buildShelfPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });

        // Top action strip: count left, File / Folder / App / Paste / Phone / Clear right.
        const topBar = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 5px;' });
        this._shelfFooterLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '0 items', x_expand: true, y_align: Clutter.ActorAlign.CENTER });
        const addFileBtn = new St.Button({ style_class: 'cutie-pill small', label: 'File', reactive: true, can_focus: true, accessible_name: 'Add files to Shelf' });
        addFileBtn.connect('clicked', () => this._callbacks.onCommand?.('shelf.pick_files', {}));
        const addFolderBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Folder', reactive: true, can_focus: true, accessible_name: 'Add folders to Shelf' });
        addFolderBtn.connect('clicked', () => this._callbacks.onCommand?.('shelf.pick_folder', {}));
        const addAppBtn = new St.Button({ style_class: 'cutie-pill small', label: 'App', reactive: true, can_focus: true, accessible_name: 'Add applications to Shelf' });
        addAppBtn.connect('clicked', () => this._callbacks.onCommand?.('shelf.pick_app', {}));
        const pasteBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Paste', reactive: true, can_focus: true, accessible_name: 'Paste clipboard to Shelf' });
        pasteBtn.connect('clicked', () => this._pasteToShelf());
        this._phoneBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Phone', reactive: true, can_focus: true, accessible_name: 'Toggle Phone Drop QR' });
        this._phoneBtn.connect('clicked', () => {
            if (this._state.phonedrop_active)
                this._callbacks.onCommand?.('phonedrop.stop', {});
            else
                this._callbacks.onCommand?.('phonedrop.start', {});
        });
        const clearBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Clear', reactive: true, can_focus: true, accessible_name: 'Clear Shelf' });
        clearBtn.connect('clicked', () => this._callbacks.onCommand?.('shelf.clear', {}));
        topBar.add_child(this._shelfFooterLbl);
        topBar.add_child(addFileBtn);
        topBar.add_child(addFolderBtn);
        topBar.add_child(addAppBtn);
        topBar.add_child(pasteBtn);
        topBar.add_child(this._phoneBtn);
        topBar.add_child(clearBtn);
        page.add_child(topBar);

        this._shelfEmpty = new St.BoxLayout({
            style_class: 'cutie-tile',
            vertical: true,
            x_expand: true,
            y_expand: true,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.CENTER,
            style: 'spacing: 5px;',
        });
        const emptyIcon = this._icon('tray', 26, 'cutie-icon-dim');
        emptyIcon.x_align = Clutter.ActorAlign.CENTER;
        this._shelfEmptyIcon = emptyIcon;
        this._shelfEmpty.add_child(emptyIcon);
        this._shelfEmpty.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Your shelf is empty', x_align: Clutter.ActorAlign.CENTER }));
        this._shelfEmpty.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: 'Add a file, folder, or app, Paste (Ctrl+V), or use Phone', x_align: Clutter.ActorAlign.CENTER }));

        this._shelfScroll = new St.ScrollView({ x_expand: true, y_expand: true, overlay_scrollbars: true, visible: false });
        this._shelfList = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 8px;' });
        this._shelfScroll.set_child(this._shelfList);

        page.add_child(this._shelfEmpty);
        page.add_child(this._shelfScroll);

        // Phone Drop QR card (shown only when explicitly started or reporting an error).
        this._dropCard = new St.BoxLayout({
            style_class: 'cutie-drop-card',
            vertical: false,
            x_expand: true,
            visible: false,
            style: 'spacing: 14px;',
        });
        this._dropQr = new St.DrawingArea({
            width: 96,
            height: 96,
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._dropQr.connect('repaint', area => {
            const cr = area.get_context();
            const [cw, ch] = area.get_surface_size();
            const size = Math.min(cw || 96, ch || 96);
            drawQrCode(cr, 0, 0, size, this._state.phonedrop_qr_rows || []);
            cr.$dispose();
        });
        const dropInfo = new St.BoxLayout({ vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER, style: 'spacing: 4px;' });
        this._dropTitleLbl = new St.Label({ style_class: 'cutie-ts-headline', text: 'Send files from your phone' });
        this._dropDetailLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: 'Scan with your phone on the same Wi-Fi' });
        this._dropDetailLbl.clutter_text.set_line_wrap(true);
        this._dropMetaLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '' });
        dropInfo.add_child(this._dropTitleLbl);
        dropInfo.add_child(this._dropDetailLbl);
        dropInfo.add_child(this._dropMetaLbl);

        this._dropActions = new St.BoxLayout({ vertical: false, style: 'spacing: 8px;', y_align: Clutter.ActorAlign.END });
        this._dropDeclineBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Decline', reactive: true, can_focus: true, visible: false });
        this._dropDeclineBtn.connect('clicked', () => {
            const id = Number(this._state.phonedrop_ask_id ?? 0);
            if (id > 0)
                this._callbacks.onCommand?.('phonedrop.decline', { id });
        });
        this._dropAcceptBtn = new St.Button({ style_class: 'cutie-pill small green', label: 'Accept', reactive: true, can_focus: true, visible: false });
        this._dropAcceptBtn.connect('clicked', () => {
            const id = Number(this._state.phonedrop_ask_id ?? 0);
            if (id > 0)
                this._callbacks.onCommand?.('phonedrop.accept', { id });
        });
        this._dropStopBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Stop', reactive: true, can_focus: true });
        this._dropStopBtn.connect('clicked', () => this._callbacks.onCommand?.('phonedrop.stop', {}));
        this._dropActions.add_child(this._dropDeclineBtn);
        this._dropActions.add_child(this._dropAcceptBtn);
        this._dropActions.add_child(this._dropStopBtn);

        this._dropCard.add_child(this._dropQr);
        this._dropCard.add_child(dropInfo);
        this._dropCard.add_child(this._dropActions);
        page.add_child(this._dropCard);

        this._pages.set('shelf', page);
        this._pageHost.add_child(page);
    }

    _buildClipboardPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });

        const topBar = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
        this._clipStatusLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '0 items', x_expand: true, y_align: Clutter.ActorAlign.CENTER });
        const clearBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Clear', reactive: true, can_focus: true, accessible_name: 'Clear clipboard history' });
        clearBtn.connect('clicked', () => this.clearClipboardHistory());
        topBar.add_child(this._clipStatusLbl);
        topBar.add_child(clearBtn);
        page.add_child(topBar);

        this._clipEmpty = new St.BoxLayout({
            style_class: 'cutie-tile',
            vertical: true,
            x_expand: true,
            y_expand: true,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.CENTER,
            style: 'spacing: 5px;',
        });
        const emptyIc = this._icon('clipboard', 26, 'cutie-icon-dim');
        emptyIc.x_align = Clutter.ActorAlign.CENTER;
        this._clipEmptyIcon = emptyIc;
        this._clipEmpty.add_child(emptyIc);
        this._clipEmpty.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Clipboard history is empty', x_align: Clutter.ActorAlign.CENTER }));
        this._clipEmpty.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: 'Copy any text and it will appear here (memory only).', x_align: Clutter.ActorAlign.CENTER }));

        this._clipScroll = new St.ScrollView({ x_expand: true, y_expand: true, overlay_scrollbars: true, visible: false });
        this._clipList = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        this._clipScroll.set_child(this._clipList);

        page.add_child(this._clipEmpty);
        page.add_child(this._clipScroll);

        this._pages.set('clipboard', page);
        this._pageHost.add_child(page);
    }

    pushClipboardItem(text) {
        const val = String(text || '').trim();
        if (!val || val.length > 4096)
            return;
        const idx = this._clipboardItems.indexOf(val);
        if (idx === 0)
            return;
        if (idx > 0)
            this._clipboardItems.splice(idx, 1);
        this._clipboardItems.unshift(val);
        if (this._clipboardItems.length > 20)
            this._clipboardItems.length = 20;
        if (this._activePage === 'clipboard')
            this._syncClipboard();
    }

    clearClipboardHistory() {
        this._clipboardItems = [];
        this._clipboardCopied = false;
        if (this._clipboardCopiedTimerId !== 0) {
            GLib.source_remove(this._clipboardCopiedTimerId);
            this._clipboardCopiedTimerId = 0;
        }
        this._syncClipboard();
    }

    _buildTasksPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });

        const inputRow = new St.BoxLayout({ style_class: 'cutie-input-row', vertical: false, x_expand: true });
        this._taskInputRow = inputRow;
        const plusIc = this._icon('plus', 15, 'cutie-icon-dim');
        plusIc.y_align = Clutter.ActorAlign.CENTER;
        this._tasksPlusIcon = plusIc;
        this._taskEntry = new St.Entry({
            style_class: 'cutie-entry-bare',
            hint_text: 'Add a task, Enter to save',
            x_expand: true,
            can_focus: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._taskEntry.clutter_text.connect('activate', () => {
            const text = (this._taskEntry.get_text() || '').trim();
            if (!text)
                return;
            this._taskEntry.set_text('');
            this._callbacks.onCommand?.('task.add', { text });
        });
        inputRow.add_child(plusIc);
        inputRow.add_child(this._taskEntry);
        page.add_child(inputRow);

        this._tasksScroll = new St.ScrollView({ x_expand: true, y_expand: true, overlay_scrollbars: true });
        this._tasksList = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 2px;' });
        this._tasksScroll.set_child(this._tasksList);
        page.add_child(this._tasksScroll);

        const footer = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 8px;' });
        this._tasksRing = new St.DrawingArea({ width: 16, height: 16, y_align: Clutter.ActorAlign.CENTER });
        this._tasksRing.connect('repaint', area => {
            const cr = area.get_context();
            const look = this._look();
            const total = Math.max(0, Number(this._state.tasks_total_today ?? 0));
            const done = Math.max(0, Number(this._state.tasks_done_today ?? 0));
            drawRing(cr, 8, 8, 6.5, 2.0, total > 0 ? done / total : 0, look.track, look.accent);
            cr.$dispose();
        });
        this._tasksFooterLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '0 / 0 today', x_expand: true, y_align: Clutter.ActorAlign.CENTER });
        const clearDoneBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Clear done', reactive: true, can_focus: true });
        clearDoneBtn.connect('clicked', () => this._callbacks.onCommand?.('task.clear_done', {}));
        footer.add_child(this._tasksRing);
        footer.add_child(this._tasksFooterLbl);
        footer.add_child(clearDoneBtn);
        page.add_child(footer);

        this._pages.set('tasks', page);
        this._pageHost.add_child(page);
    }

    _buildFocusPage() {
        const page = new St.BoxLayout({ vertical: false, x_expand: true, y_expand: true, style: 'spacing: 30px;', y_align: Clutter.ActorAlign.CENTER });

        // Left: 122x122 ring with centred countdown
        const ringHost = new St.Widget({ layout_manager: new Clutter.FixedLayout(), width: 122, height: 122, y_align: Clutter.ActorAlign.CENTER });
        this._focusRing = new St.DrawingArea({ width: 122, height: 122, reactive: false });
        this._focusRing.connect('repaint', area => {
            const cr = area.get_context();
            const look = this._look();
            const isBreak = (this._state.focus_phase || '').toLowerCase().includes('break');
            const col = isBreak ? look.green : look.orange;
            drawRing(cr, 61, 61, 54, 7, Number(this._state.focus_progress ?? 0), look.track, col);
            cr.$dispose();
        });
        ringHost.add_child(this._focusRing);

        const ringLabelsBin = new St.Bin({
            width: 122,
            height: 122,
        });
        const ringLabels = new St.BoxLayout({
            vertical: true,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._focusCountdown = new St.Label({ style_class: 'cutie-ts-display', text: '25:00', x_align: Clutter.ActorAlign.CENTER });
        this._focusEndLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '', x_align: Clutter.ActorAlign.CENTER });
        ringLabels.add_child(this._focusCountdown);
        ringLabels.add_child(this._focusEndLbl);
        ringLabelsBin.set_child(ringLabels);
        ringHost.add_child(ringLabelsBin);
        page.add_child(ringHost);

        // Right: phase picker + primary controls + session stats & cycle dots
        const col = new St.BoxLayout({ vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER, style: 'spacing: 14px;' });

        const seg = new St.BoxLayout({ style_class: 'cutie-seg-track', vertical: false, x_align: Clutter.ActorAlign.START });
        this._phaseBtns = new Map();
        for (const ph of [
            { id: 'focus', label: 'Focus', match: 'Focus' },
            { id: 'short_break', label: 'Short break', match: 'Short break' },
            { id: 'long_break', label: 'Long break', match: 'Long break' },
        ]) {
            const btn = new St.Button({ style_class: 'cutie-seg-btn', label: ph.label, reactive: true, can_focus: true });
            btn.connect('clicked', () => this._callbacks.onCommand?.('focus.set_phase', { phase: ph.id }));
            this._phaseBtns.set(ph.match, btn);
            seg.add_child(btn);
        }

        const btnRow = new St.BoxLayout({ vertical: false, style: 'spacing: 8px;' });
        this._focusToggleBtn = new St.Button({ style_class: 'cutie-pill orange', reactive: true, can_focus: true, style: 'min-width: 112px;' });
        const toggleInner = new St.BoxLayout({ vertical: false, x_align: Clutter.ActorAlign.CENTER, style: 'spacing: 6px;' });
        this._focusToggleIcon = this._icon('play', 14, 'cutie-icon-dark');
        this._focusToggleLbl = new St.Label({ text: 'Start', y_align: Clutter.ActorAlign.CENTER });
        toggleInner.add_child(this._focusToggleIcon);
        toggleInner.add_child(this._focusToggleLbl);
        this._focusToggleBtn.set_child(toggleInner);
        this._focusToggleBtn.connect('clicked', () => this._callbacks.onCommand?.('focus.toggle', {}));

        const resetBtn = new St.Button({ style_class: 'cutie-pill', label: 'Reset', reactive: true, can_focus: true });
        resetBtn.connect('clicked', () => this._callbacks.onCommand?.('focus.reset', {}));
        const skipBtn = new St.Button({ style_class: 'cutie-pill', label: 'Skip', reactive: true, can_focus: true });
        skipBtn.connect('clicked', () => this._callbacks.onCommand?.('focus.skip', {}));

        btnRow.add_child(this._focusToggleBtn);
        btnRow.add_child(resetBtn);
        btnRow.add_child(skipBtn);

        const statsRow = new St.BoxLayout({ vertical: false, style: 'spacing: 10px;' });
        this._focusStatsLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '0 sessions today', y_align: Clutter.ActorAlign.CENTER });
        this._cycleDotsBox = new St.BoxLayout({ vertical: false, style: 'spacing: 5px;', y_align: Clutter.ActorAlign.CENTER });
        statsRow.add_child(this._focusStatsLbl);
        statsRow.add_child(this._cycleDotsBox);

        col.add_child(seg);
        col.add_child(btnRow);
        col.add_child(statsRow);
        page.add_child(col);

        this._pages.set('focus', page);
        this._pageHost.add_child(page);
    }

    _buildSystemPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 12px;' });

        // Windows-parity top strip: 7 compact chips with live mini sparklines inside each chip.
        const strip = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
        for (const mod of SYS_MODULES) {
            const btn = new St.Button({
                style_class: 'cutie-sys-chip',
                reactive: true,
                can_focus: true,
                x_expand: true,
            });
            const host = new St.Widget({ layout_manager: new Clutter.FixedLayout(), x_expand: true, height: 42, clip_to_allocation: true, reactive: false });
            const spark = new St.DrawingArea({ width: 68, height: 16, reactive: false });
            spark.set_position(2, 23);
            spark.connect('repaint', area => {
                const cr = area.get_context();
                const [w, h] = area.get_surface_size();
                const { vals, maxVal, color } = this._sysSeriesFor(mod.id);
                drawSparkline(cr, 0, 1, w, Math.max(6, h - 2), vals, color, [color[0], color[1], color[2], 0.28], maxVal);
                cr.$dispose();
            });
            const textCol = new St.BoxLayout({ vertical: true, style: 'spacing: 0px;', reactive: false });
            const lbl = new St.Label({ style_class: 'cutie-sys-chip-lbl', text: mod.label });
            const val = new St.Label({ style_class: 'cutie-sys-chip-val', text: '--' });
            textCol.add_child(lbl);
            textCol.add_child(val);
            textCol.set_position(6, 3);
            host.add_child(spark);
            host.add_child(textCol);
            btn.connect('notify::width', () => {
                if (btn.width > 12)
                    spark.set_width(Math.max(12, btn.width - 6));
            });
            btn.set_child(host);
            btn.connect('clicked', () => {
                this._sysModule = mod.id;
                this._syncSystem();
            });
            this._sysChips.set(mod.id, { btn, val, spark });
            strip.add_child(btn);
        }
        page.add_child(strip);

        // Rich 3-column detail dashboard matching Windows System tab.
        const dash = new St.BoxLayout({ vertical: false, x_expand: true, y_expand: true, style: 'spacing: 14px;' });

        // Left: overview + quick controls / Wayland FPS note
        const left = new St.BoxLayout({ vertical: true, width: 162, style: 'spacing: 8px;' });
        this._sysLeftTitle = new St.Label({ style_class: 'cutie-ts-caption-strong', text: 'DETAILS' });
        this._sysPrimaryLbl = new St.Label({ style_class: 'cutie-ts-value', text: '--' });
        this._sysDetailLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: '' });
        this._sysDetailLbl.clutter_text.set_line_wrap(true);

        const audioRow = new St.BoxLayout({ vertical: false, style: 'spacing: 5px; padding-top: 4px;' });
        const volDown = new St.Button({ style_class: 'cutie-pill small', label: '-', reactive: true, can_focus: true });
        volDown.connect('clicked', () => {
            const cur = Number(this._state.audio_volume_pct ?? 50);
            this._callbacks.onCommand?.('audio.set_volume', { pct: Math.max(0, cur - 5) });
        });
        const muteBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Mute', reactive: true, can_focus: true, x_expand: true });
        muteBtn.connect('clicked', () => this._callbacks.onCommand?.('audio.toggle_mute', {}));
        const volUp = new St.Button({ style_class: 'cutie-pill small', label: '+', reactive: true, can_focus: true });
        volUp.connect('clicked', () => {
            const cur = Number(this._state.audio_volume_pct ?? 50);
            this._callbacks.onCommand?.('audio.set_volume', { pct: Math.min(100, cur + 5) });
        });
        audioRow.add_child(volDown);
        audioRow.add_child(muteBtn);
        audioRow.add_child(volUp);

        this._sysBtLbl = new St.Label({ style_class: 'cutie-ts-caption', text: 'Bluetooth: checking...' });
        this._sysBtLbl.clutter_text.set_line_wrap(true);

        left.add_child(this._sysLeftTitle);
        left.add_child(this._sysPrimaryLbl);
        left.add_child(this._sysDetailLbl);
        left.add_child(audioRow);
        left.add_child(this._sysBtLbl);
        dash.add_child(left);

        // Middle: bold filled blue area chart
        const mid = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        this._sysHistTitle = new St.Label({ style_class: 'cutie-ts-caption-strong', text: 'CPU USAGE' });
        this._sysChartBox = new St.Bin({ style_class: 'cutie-sys-chart-box', x_expand: true, y_expand: true });
        this._sysChart = new St.DrawingArea({ height: 108, x_expand: true, y_expand: true, reactive: false });
        this._sysChart.connect('repaint', area => {
            const cr = area.get_context();
            const [w, h] = area.get_surface_size();
            const { vals, maxVal, color } = this._sysSeriesFor(this._sysModule);
            drawSparkline(cr, 0, 4, w, Math.max(20, h - 4), vals, color, [color[0], color[1], color[2], 0.45], maxVal);
            cr.$dispose();
        });
        this._sysChartBox.set_child(this._sysChart);
        this._sysUptimeLbl = new St.Label({ style_class: 'cutie-ts-caption', text: '' });
        mid.add_child(this._sysHistTitle);
        mid.add_child(this._sysChartBox);
        mid.add_child(this._sysUptimeLbl);
        dash.add_child(mid);

        // Right: crisp tabular metrics table + Refresh
        const right = new St.BoxLayout({ vertical: true, width: 170, style: 'spacing: 6px;' });
        this._sysTableTitle = new St.Label({ style_class: 'cutie-ts-caption-strong', text: 'IN DETAIL' });
        this._sysTable = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 5px;' });
        const refBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Refresh', reactive: true, can_focus: true });
        refBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('system.refresh', {});
            this._callbacks.onCommand?.('bluetooth.refresh', {});
        });
        right.add_child(this._sysTableTitle);
        right.add_child(this._sysTable);
        right.add_child(refBtn);
        dash.add_child(right);

        page.add_child(dash);
        this._pages.set('system', page);
        this._pageHost.add_child(page);
    }

    _buildAddonsPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });
        page.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Add-ons & Features' }));
        page.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: 'Switch optional Linux modules on or off. Changes apply immediately.' }));

        this._addonsList = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 6px;' });
        page.add_child(this._addonsList);

        this._pages.set('addons', page);
        this._pageHost.add_child(page);
    }

    _buildCaffeinePage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 10px;' });

        const top = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 10px;' });
        const mgBox = new St.BoxLayout({ vertical: true, x_expand: true });
        this._cafMgLbl = new St.Label({ style_class: 'cutie-ts-value', text: '0 mg' });
        this._cafSubLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: 'In body right now' });
        mgBox.add_child(this._cafMgLbl);
        mgBox.add_child(this._cafSubLbl);

        const addEsp = new St.Button({ style_class: 'cutie-pill small orange', label: '+ Espresso', reactive: true, can_focus: true, y_align: Clutter.ActorAlign.CENTER });
        addEsp.connect('clicked', () => this._callbacks.onCommand?.('caffeine.add', { amount: 1 }));
        const clearBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Clear', reactive: true, can_focus: true, y_align: Clutter.ActorAlign.CENTER });
        clearBtn.connect('clicked', () => this._callbacks.onCommand?.('caffeine.clear', {}));

        top.add_child(mgBox);
        top.add_child(addEsp);
        top.add_child(clearBtn);
        page.add_child(top);

        this._cafChart = new St.DrawingArea({ height: 86, x_expand: true, reactive: false });
        this._cafChart.connect('repaint', area => {
            const cr = area.get_context();
            const [w, h] = area.get_surface_size();
            const look = this._look();
            const curve = Array.isArray(this._state.caffeine_curve) ? this._state.caffeine_curve : [];
            const peak = Math.max(100, ...curve);
            drawSparkline(cr, 0, 4, w, Math.max(20, h - 8), curve, look.orange, [look.orange[0], look.orange[1], look.orange[2], 0.22], peak);
            cr.$dispose();
        });
        page.add_child(this._cafChart);

        const axis = new St.BoxLayout({ vertical: false, x_expand: true });
        axis.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: '06:00', x_expand: true }));
        axis.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: '18:00', x_expand: true, x_align: Clutter.ActorAlign.CENTER }));
        axis.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: '06:00' }));
        page.add_child(axis);

        this._pages.set('caffeine', page);
        this._pageHost.add_child(page);
    }

    _buildSettingsPage() {
        const page = new St.BoxLayout({ vertical: true, x_expand: true, y_expand: true, style: 'spacing: 8px;' });

        // Top pickers row: Theme & Idle look side by side (settings.rs layout).
        const pickersRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 24px;' });

        const themeCol = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        themeCol.add_child(new St.Label({ style_class: 'cutie-ts-caption-strong', text: 'THEME' }));
        const themeTrack = new St.BoxLayout({ style_class: 'cutie-seg-track', vertical: false });
        this._themeBtns = new Map();
        for (const t of [
            { id: 'classic', label: 'Classic' },
            { id: 'oyen', label: 'Oyen' },
            { id: 'glass', label: 'Glass' },
            { id: 'pill', label: 'Pill' },
            { id: 'diorama', label: 'Diorama' },
        ]) {
            const btn = new St.Button({ style_class: 'cutie-seg-btn', label: t.label, reactive: true, can_focus: true, x_expand: true });
            btn.connect('clicked', () => {
                this._callbacks.onPrefChanged?.('theme', t.id);
                this._callbacks.onCommand?.('settings.update', { theme: t.id });
                if (t.id === 'diorama')
                    this._callbacks.onCommand?.('diorama.refresh', {});
            });
            this._themeBtns.set(t.id, btn);
            themeTrack.add_child(btn);
        }
        themeCol.add_child(themeTrack);

        const idleCol = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        idleCol.add_child(new St.Label({ style_class: 'cutie-ts-caption-strong', text: 'IDLE LOOK' }));
        const idleTrack = new St.BoxLayout({ style_class: 'cutie-seg-track', vertical: false });
        this._idleBtns = new Map();
        for (const s of [
            { id: 'clock', label: 'Clock' },
            { id: 'eyes', label: 'Eyes' },
            { id: 'minimal', label: 'Minimal' },
            { id: 'hidden', label: 'Hidden' },
        ]) {
            const btn = new St.Button({ style_class: 'cutie-seg-btn', label: s.label, reactive: true, can_focus: true, x_expand: true });
            btn.connect('clicked', () => {
                this._callbacks.onPrefChanged?.('idle-style', s.id);
                this._callbacks.onCommand?.('settings.update', { idle_style: s.id });
            });
            this._idleBtns.set(s.id, btn);
            idleTrack.add_child(btn);
        }
        idleCol.add_child(idleTrack);

        pickersRow.add_child(themeCol);
        pickersRow.add_child(idleCol);
        page.add_child(pickersRow);

        page.add_child(new St.Widget({ style_class: 'cutie-rule', x_expand: true }));

        // Two-column everyday controls (3 rows x 2 cols, mirroring Windows LEFT/RIGHT).
        this._settingsGrid = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 24px;' });
        this._settingsLeftCol = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        this._settingsRightCol = new St.BoxLayout({ vertical: true, x_expand: true, style: 'spacing: 4px;' });
        this._settingsGrid.add_child(this._settingsLeftCol);
        this._settingsGrid.add_child(this._settingsRightCol);
        page.add_child(this._settingsGrid);

        // Tabs visibility chip row.
        const tabsRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 8px;', y_align: Clutter.ActorAlign.CENTER });
        tabsRow.add_child(new St.Label({ style_class: 'cutie-ts-body', text: 'Tabs', y_align: Clutter.ActorAlign.CENTER }));
        this._settingsTabsRow = new St.BoxLayout({
            vertical: false,
            x_expand: true,
            x_align: Clutter.ActorAlign.END,
            y_align: Clutter.ActorAlign.CENTER,
            style: 'spacing: 4px;',
        });
        tabsRow.add_child(this._settingsTabsRow);
        page.add_child(tabsRow);

        page.add_child(new St.Widget({ style_class: 'cutie-rule', x_expand: true }));

        // Advanced settings row: closes the island and opens the GTK4/Adw preferences window.
        this._advancedBtn = new St.Button({
            style_class: 'cutie-advanced-row',
            reactive: true,
            can_focus: true,
            x_expand: true,
            accessible_name: 'Advanced settings',
        });
        const advInner = new St.BoxLayout({ vertical: false, x_expand: true, y_align: Clutter.ActorAlign.CENTER });
        advInner.add_child(new St.Label({
            style_class: 'cutie-ts-body',
            text: 'Advanced settings',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        }));
        this._advancedIcon = this._icon('open', 15, 'cutie-icon-dim');
        this._advancedIcon.y_align = Clutter.ActorAlign.CENTER;
        advInner.add_child(this._advancedIcon);
        this._advancedBtn.set_child(advInner);
        this._advancedBtn.connect('clicked', () => {
            this._pinned = false;
            this._setExpanded(false);
            this._callbacks.onOpenSettings?.();
        });
        page.add_child(this._advancedBtn);

        this._pages.set('settings', page);
        this._pageHost.add_child(page);
    }

    _sysMetric() {
        const look = this._look();
        switch (this._sysModule) {
            case 'memory':
                return { frac: Number(this._state.sys_mem_pct ?? 0), color: look.purple };
            case 'disk':
                return { frac: Number(this._state.sys_disk_pct ?? 0), color: look.green };
            case 'battery':
                return {
                    frac: Number(this._state.power_pct ?? 0) / 100,
                    color: (this._state.power_pct ?? 100) <= 20 ? look.red : look.green,
                };
            case 'audio':
                return {
                    frac: this._state.audio_muted ? 0 : Math.min(1, Number(this._state.audio_volume_pct ?? 0) / 100),
                    color: look.orange,
                };
            default:
                return { frac: Number(this._state.sys_cpu_pct ?? 0), color: look.blue };
        }
    }

    _isTabVisible(tabId) {
        const key = TAB_PREF_KEY[tabId];
        if (!key)
            return true;
        if (tabId === 'clipboard')
            return Boolean(this._prefs[key]);
        return this._prefs[key] !== false;
    }

    _expandedWidth() {
        const w = Number(this._prefs.expandedWidth);
        if (!Number.isFinite(w))
            return EXPANDED_W;
        return Math.max(480, Math.min(900, Math.round(w)));
    }

    _hiddenTabsForBackend(toggledId, nowVisible) {
        const existing = Array.isArray(this._state.hidden_tabs) ? this._state.hidden_tabs : [];
        const known = new Set(TABS.filter(t => t.id !== 'clipboard').map(t => t.id));
        const unknown = existing.filter(k => !known.has(k));
        const hidden = [...unknown];
        for (const tab of TABS) {
            if (tab.id === 'clipboard')
                continue;
            const visible = tab.id === toggledId ? nowVisible : this._isTabVisible(tab.id);
            if (!visible)
                hidden.push(tab.id);
        }
        return hidden;
    }

    applyPreferences(prefs) {
        this._prefs = { ...this._prefs, ...prefs };
        this._syncThemeClass();

        if (this._activePage !== 'settings' && this._activePage !== 'addons' && !this._isTabVisible(this._activePage)) {
            const next = TABS.find(t => this._isTabVisible(t.id));
            this._activePage = next ? next.id : 'settings';
        }
        if (this._prefs.reducedMotion)
            this._snapMotion();
        this._syncAll();
    }

    setAnchor(centerX, topY, panelHeight = 30, monitorBounds = null, positionX = 0.5) {
        this._anchorCenterX = centerX;
        this._anchorTopY = topY;
        this._panelHeight = Math.max(26, Math.round(panelHeight));
        this._monitorBounds = monitorBounds;
        this._positionX = clampPositionX(positionX);
        if (!this._morphInitialized)
            this._snapMotion();
        else
            this._applyMorphFrame();
    }

    setStatus(status, message) {
        this._status = status || 'offline';
        this._statusMessage = message || '';
        this._syncAll();
    }

    applySnapshot(snapshot) {
        this._state = { ...this._state, ...snapshot };
        if (typeof snapshot.active_page === 'string' && this._pages.has(snapshot.active_page)) {
            const nextPage = snapshot.active_page;
            if (nextPage !== this._activePage && this._expanded && !this._prefs.reducedMotion)
                this._beginPageTransition(this._activePage, nextPage);
            this._activePage = nextPage;
        }
        if (typeof snapshot.hud_seq === 'number') {
            if (this._lastHudSeq === null) {
                this._lastHudSeq = snapshot.hud_seq;
            } else if (snapshot.hud_seq !== this._lastHudSeq && snapshot.hud_seq > 0) {
                this._lastHudSeq = snapshot.hud_seq;
                this._triggerHud();
            }
        }
        this._syncAll();
    }

    _triggerHud() {
        if (this._expanded || !this._state.hud_kind)
            return;
        this._hudActive = true;
        if (this._hudTimerId !== 0) {
            GLib.source_remove(this._hudTimerId);
            this._hudTimerId = 0;
        }
        this._hudTimerId = GLib.timeout_add(
            GLib.PRIORITY_DEFAULT,
            this._state.hud_kind === 'update' ? 4000 : 2200,
            () => {
                this._hudTimerId = 0;
                this._hudActive = false;
                this._syncAll();
                return GLib.SOURCE_REMOVE;
            }
        );
    }

    _cancelHud() {
        this._hudActive = false;
        if (this._hudTimerId !== 0) {
            GLib.source_remove(this._hudTimerId);
            this._hudTimerId = 0;
        }
    }

    setCapabilities(caps) {
        this._capabilities = { ...caps };
        this._syncAll();
    }

    _selectPage(pageId) {
        if (!this._pages.has(pageId))
            return;
        const fromId = this._activePage;
        if (fromId !== pageId && this._expanded && !this._prefs.reducedMotion)
            this._beginPageTransition(fromId, pageId);
        this._activePage = pageId;
        this._syncAll();
        this._callbacks.onPageChanged?.(pageId);
        if (pageId === 'system') {
            this._callbacks.onCommand?.('system.refresh', {});
            this._callbacks.onCommand?.('bluetooth.refresh', {});
        } else if (pageId === 'ai' && !this._state.usage_updated_at && !this._state.usage_busy && !this._aiAutoRequested) {
            this._aiAutoRequested = true;
            this._callbacks.onCommand?.('usage.refresh', {});
        }
        this._syncTimers();
    }

    _nowS() {
        return GLib.get_monotonic_time() / 1_000_000.0;
    }

    _beginPageTransition(fromId, toId) {
        if (!fromId || fromId === toId || !this._pages.has(fromId) || !this._pages.has(toId))
            return;
        // Finish any previous outgoing page cleanly so only two pages overlap at once.
        if (this._pageAnim && this._pageAnim.from !== fromId && this._pageAnim.from !== toId) {
            const oldPage = this._pages.get(this._pageAnim.from);
            if (oldPage) {
                oldPage.visible = false;
                oldPage.set_opacity(255);
                oldPage.set_translation(0, 0, 0);
            }
        }
        const dir = tabOrderIndex(toId) > tabOrderIndex(fromId) ? 1.0 : -1.0;
        this._pageAnim = { from: fromId, to: toId, t0: this._nowS(), dir };
        this._ensureAnimLoop();
    }

    _resetPageVisuals(page) {
        if (!page)
            return;
        page.set_opacity(255);
        page.set_translation(0, 0, 0);
    }

    _collapsedMediaText() {
        if (this._state.lyrics !== false && this._state.media_lyric_line) {
            const line = String(this._state.media_lyric_line).trim();
            if (line)
                return line;
        }
        if (this._state.media_title)
            return String(this._state.media_title).trim();
        return '';
    }

    _seekTrackWidth() {
        if (this._seekTrack && this._seekTrack.width > 20)
            return this._seekTrack.width;
        return Math.max(120, this._expandedWidth() - 2 * PAD - 104 - 215 - 32);
    }

    _updateSeekVisuals(posOverride = null) {
        if (posOverride === null && this._seeking)
            return;
        const dur = Math.max(0, Number(this._state.media_duration_s ?? 0));
        const pos = posOverride !== null
            ? Math.max(0, Math.min(dur > 0 ? dur : posOverride, posOverride))
            : Math.max(0, Number(this._state.media_position_s ?? 0));
        const frac = dur > 0 ? Math.max(0, Math.min(1, pos / dur)) : 0;
        const trackW = this._seekTrackWidth();
        const barW = Math.max(0, Math.round(trackW * frac));
        this._seekFill.set_size(barW, 4);
        this._seekKnob.set_position(Math.max(0, Math.min(trackW - 10, barW - 5)), -3);
        this._seekKnob.visible = this._seekHit.hover && dur > 0;
        this._mediaPosLbl.text = fmtDuration(pos);
        this._mediaRemLbl.text = dur > 0 ? `-${fmtDuration(Math.max(0, dur - pos))}` : '-0:00';
    }

    _commitSeekPosition(targetS) {
        const dur = Math.max(0, Number(this._state.media_duration_s ?? 0));
        if (dur <= 0)
            return;
        const clampedS = Math.max(0, Math.min(dur, targetS));
        if (this._seekCommittedS !== null && Math.abs(clampedS - this._seekCommittedS) < 0.25)
            return;
        this._seekCommittedS = clampedS;
        this._state.media_position_s = clampedS;
        this._callbacks.onCommand?.('media.set_position', { position_s: clampedS });
    }

    _handleSeekEvent(event, commit) {
        const dur = Math.max(0, Number(this._state.media_duration_s ?? 0));
        if (dur <= 0)
            return;
        const [stageX, stageY] = event.get_coords();
        const [ok, localX] = this._seekTrack.transform_stage_point(stageX, stageY);
        if (!ok)
            return;
        const trackW = this._seekTrackWidth();
        const frac = Math.max(0, Math.min(1, localX / trackW));
        const targetS = frac * dur;
        this._seekTargetS = targetS;
        this._updateSeekVisuals(targetS);
        if (commit)
            this._commitSeekPosition(targetS);
    }

    _computeTargetGeometry() {
        const look = this._look();
        if (this._expanded) {
            const contentH = this._status === 'ready'
                ? (PAGE_HEIGHTS[this._activePage] ?? 180)
                : 112;
            return { w: this._expandedWidth(), h: HEADER_H + contentH + PAD, r: 28 };
        }
        if (this._status !== 'ready')
            return { w: 100, h: this._panelHeight, r: 14 };
        if (this._hudActive) {
            if (this._state.hud_kind === 'bluetooth' || this._state.hud_kind === 'update')
                return { w: 274, h: 48, r: 22 };
            if (this._state.hud_kind === 'volume')
                return { w: 230, h: Math.max(32, this._panelHeight), r: 16 };
            return { w: 228, h: Math.max(34, this._panelHeight), r: 17 };
        }
        if (this._state.focus_running) {
            const long = (this._state.focus_text || '').length > 5;
            return { w: long ? 112 : 96, h: this._panelHeight, r: 15 };
        }
        if (this._state.media_playing && this._state.show_media_activity !== false) {
            const text = this._collapsedMediaText();
            if (!text)
                return { w: 108, h: this._panelHeight, r: 15 };
            let textW = Math.round(text.length * 5.6);
            try {
                const [, natW] = this._collapsedLyricLbl.clutter_text.get_preferred_width(-1);
                if (Number.isFinite(natW) && natW > 0)
                    textW = Math.ceil(natW);
            } catch (_err) {
                // Keep character-based estimate before the label is mapped.
            }
            const clampedTextW = Math.min(280, Math.max(24, textW));
            // 18px left/right pad + 22px art + 12px*2 gaps + 20px equalizer = 102px.
            const exactW = Math.max(140, Math.min(382, 102 + clampedTextW));
            return { w: exactW, h: this._panelHeight, r: 15 };
        }

        if (this._prefs.theme === 'diorama' && this._prefs.idleStyle !== 'hidden') {
            const dw = Number(this._state.diorama_w) || 190;
            return { w: dw, h: 38, r: 19 };
        }

        switch (this._prefs.idleStyle) {
            case 'minimal':
                return { w: 150, h: Math.min(26, this._panelHeight), r: 12 };
            case 'hidden':
                return { w: 150, h: 6, r: 3 };
            case 'eyes':
                return { w: look.floating ? 112 : 118, h: this._panelHeight, r: 14 };
            default: {
                const use24 = this._state.use_24h !== false;
                const base = use24 ? 84 : 104;
                const oyenLead = this._prefs.theme === 'oyen' ? 30 : 0;
                const batBadge = this._state.power_has_battery
                    ? (this._state.power_status === 'Charging' ? 18 : ((this._state.power_pct ?? 100) <= 20 ? 32 : 0))
                    : 0;
                return { w: base + oyenLead + batBadge, h: this._panelHeight, r: 14 };
            }
        }
    }

    _targetGeomWithHover() {
        const g = this._computeTargetGeometry();
        const look = this._look();
        if (!this._expanded && this.hover && this._status === 'ready')
            return hoverLiftGeom(g, look.floating);
        return { w: g.w, h: g.h, r: g.r, dy: 0.0 };
    }

    _snapMotion() {
        const look = this._look();
        const gap = look.floating ? PILL_TOP_GAP : null;
        const tgt = this._targetGeomWithHover();
        if (this._expanded)
            this._expandedLayoutGeom = { w: tgt.w, h: tgt.h };
        this._morph.setFloating(gap);
        this._morph.snap(tgt);
        this._morphInitialized = true;
        this._outgoing = null;
        if (this._pageAnim) {
            const oldPage = this._pages.get(this._pageAnim.from);
            if (oldPage && this._pageAnim.from !== this._activePage)
                oldPage.visible = false;
            this._resetPageVisuals(oldPage);
            this._resetPageVisuals(this._pages.get(this._activePage));
            this._pageAnim = null;
        }
        this._stopAnimLoop();
        this._applyMorphFrame();
    }

    _updateMotionTarget(newContent = false, fromKind = null) {
        if (this._destroyed)
            return;
        const nowS = this._nowS();
        const look = this._look();
        const gap = look.floating ? PILL_TOP_GAP : null;
        const tgt = this._targetGeomWithHover();
        if (this._expanded)
            this._expandedLayoutGeom = { w: tgt.w, h: tgt.h };

        if (!this._morphInitialized || this._prefs.reducedMotion) {
            this._snapMotion();
            return;
        }

        const prevFloating = this._morph.gap !== null;
        this._morph.setFloating(gap);
        const curTarget = this._morph.target;
        const geomChanged =
            Math.abs(curTarget.w - tgt.w) > 0.25 ||
            Math.abs(curTarget.h - tgt.h) > 0.25 ||
            Math.abs(curTarget.r - tgt.r) > 0.25 ||
            Math.abs((curTarget.dy || 0) - (tgt.dy || 0)) > 0.25 ||
            prevFloating !== (gap !== null);

        if (newContent) {
            const nextKind = this._expanded ? 'expanded' : 'collapsed';
            const backAlpha = (this._outgoing && this._outgoing.kind === nextKind)
                ? this._outgoing.fromAlpha * outgoingLeft(nowS - this._outgoing.t0)
                : null;
            this._outgoing = {
                kind: fromKind ?? (this._expanded ? 'collapsed' : 'expanded'),
                t0: nowS,
                fromGeom: { ...this._morph.target },
                fromAlpha: this._morph.contentAlpha(),
            };
            this._morph.setTarget(tgt, nowS, true);
            if (backAlpha !== null)
                this._morph.resumeContent(backAlpha);
            this._ensureAnimLoop();
        } else if (geomChanged) {
            this._morph.setTarget(tgt, nowS, false);
            this._ensureAnimLoop();
        }

        this._applyMorphFrame();
    }

    _ensureAnimLoop() {
        if (this._destroyed || !this._animTimeline)
            return;
        this._lastAnimNowS = this._nowS();
        if (!this._animTimeline.is_playing())
            this._animTimeline.start();
    }

    _stopAnimLoop() {
        if (this._animTimeline && this._animTimeline.is_playing())
            this._animTimeline.stop();
        this._lastAnimNowS = 0;
    }

    _onAnimFrame() {
        if (this._destroyed) {
            this._stopAnimLoop();
            return;
        }
        const nowS = this._nowS();
        const dt = this._lastAnimNowS > 0 ? Math.min(0.1, Math.max(0.0, nowS - this._lastAnimNowS)) : (1.0 / 60.0);
        this._lastAnimNowS = nowS;

        this._morph.step(dt, nowS);
        if (this._outgoing && outgoingLeft(nowS - this._outgoing.t0) <= 0.002)
            this._outgoing = null;

        this._applyMorphFrame();

        if (this._morph.settled() && !this._outgoing && !this._pageAnim)
            this._stopAnimLoop();
    }

    _applyMorphFrame() {
        const nowS = this._nowS();
        const cur = this._morph.current();
        const floating = this._morph.floating();
        const topGap = this._morph.topValue();
        const showShadowSpace = this._expanded || Boolean(this._outgoing && this._outgoing.kind === 'expanded');

        this._bodyW = cur.w;
        this._bodyH = cur.h;
        this._bodyR = cur.r;

        const cw = Math.ceil(cur.w + CANVAS_PAD_X * 2);
        const ch = Math.ceil(cur.h + topGap + (showShadowSpace ? CANVAS_PAD_BOTTOM : 0));

        const targetCenterX = this._monitorBounds
            ? (this._expanded
                ? this._monitorBounds.x + this._monitorBounds.width * this._positionX
                : computeIslandCenterX(this._monitorBounds, this._positionX, cur.w))
            : this._anchorCenterX;
        const actorX = clampExpandedActorX(targetCenterX, cur.w, CANVAS_PAD_X, this._monitorBounds);

        this.set_size(cw, ch);
        this.set_position(actorX, Math.round(this._anchorTopY));

        this._backdrop.set_size(cw, ch);
        this._backdrop.set_position(0, 0);
        this._backdrop.queue_repaint();

        this._body.set_size(Math.round(cur.w), Math.round(cur.h));
        this._body.set_position(CANVAS_PAD_X, Math.round(topGap));

        const morphSettled = this._morph.settled() && !this._outgoing;
        const contentAlpha = this._morph.contentAlpha();
        const inXf = contentTransform(contentAlpha, floating);
        const outAlpha = this._outgoing
            ? this._outgoing.fromAlpha * outgoingLeft(nowS - this._outgoing.t0)
            : 0.0;

        // Expanded layer: stays laid out at its final target width/height centered
        // inside the morphing outline so text and controls never reflow or squash.
        const expW = Math.max(120, Math.round(this._expandedLayoutGeom.w - 2 * PAD));
        const baseExpH = Math.max(60, Math.round(this._expandedLayoutGeom.h - 14));
        const expH = this._pageAnim ? Math.max(baseExpH, Math.round(cur.h - 14)) : baseExpH;
        const expX = Math.round((cur.w - expW) / 2);

        if (this._expanded) {
            this._expandedLayer.visible = true;
            this._expandedLayer.set_size(expW, expH);
            this._expandedLayer.set_position(expX, 6);
            if (morphSettled) {
                this._expandedLayer.set_opacity(255);
                this._expandedLayer.set_scale(1.0, 1.0);
                this._expandedLayer.set_translation(0, 0, 0);
            } else {
                this._expandedLayer.set_opacity(Math.round(contentAlpha * 255));
                this._expandedLayer.set_scale(inXf.scale, inXf.scale);
                this._expandedLayer.set_translation(0, inXf.offsetY, 0);
            }

            if (this._outgoing && this._outgoing.kind === 'collapsed' && outAlpha > 0.002) {
                const colW = Math.round(this._outgoing.fromGeom.w);
                const colH = Math.round(this._outgoing.fromGeom.h);
                this._collapsedBin.visible = true;
                this._collapsedBin.set_size(colW, colH);
                this._collapsedBin.set_position(
                    Math.round((cur.w - colW) / 2),
                    Math.round((cur.h - colH) / 2)
                );
                const s = 0.85 + 0.15 * outAlpha;
                this._collapsedBin.set_opacity(Math.round(outAlpha * 255));
                this._collapsedBin.set_scale(s, s);
                this._collapsedBin.set_translation(0, 0, 0);
            } else {
                this._collapsedBin.visible = false;
                this._collapsedBin.set_opacity(255);
                this._collapsedBin.set_scale(1.0, 1.0);
                this._collapsedBin.set_translation(0, 0, 0);
            }
        } else {
            this._collapsedBin.visible = true;
            this._collapsedBin.set_size(Math.round(cur.w), Math.round(cur.h));
            this._collapsedBin.set_position(0, 0);
            if (morphSettled) {
                this._collapsedBin.set_opacity(255);
                this._collapsedBin.set_scale(1.0, 1.0);
                this._collapsedBin.set_translation(0, 0, 0);
            } else {
                this._collapsedBin.set_opacity(Math.round(contentAlpha * 255));
                this._collapsedBin.set_scale(inXf.scale, inXf.scale);
                this._collapsedBin.set_translation(0, inXf.offsetY, 0);
            }

            if (this._outgoing && this._outgoing.kind === 'expanded' && outAlpha > 0.002) {
                const gs = ghostScale(cur, this._outgoing.fromGeom, floating);
                this._expandedLayer.visible = true;
                this._expandedLayer.set_size(expW, expH);
                this._expandedLayer.set_position(expX, 6);
                this._expandedLayer.set_opacity(Math.round(outAlpha * 255));
                this._expandedLayer.set_scale(gs, gs);
                this._expandedLayer.set_translation(0, -4.0 * (1.0 - outAlpha), 0);
            } else {
                this._expandedLayer.visible = false;
                this._expandedLayer.set_opacity(255);
                this._expandedLayer.set_scale(1.0, 1.0);
                this._expandedLayer.set_translation(0, 0, 0);
            }
        }

        // Page-switch liquid slide + overlapping smoothstep cross-fade.
        if (this._pageAnim) {
            const p = (nowS - this._pageAnim.t0) / PAGE_SWITCH;
            const frame = pageTransitionFrame(p, this._pageAnim.dir);
            const fromPage = this._pages.get(this._pageAnim.from);
            const toPage = this._pages.get(this._pageAnim.to);
            if (frame.done) {
                if (fromPage && this._pageAnim.from !== this._activePage)
                    fromPage.visible = false;
                this._resetPageVisuals(fromPage);
                this._resetPageVisuals(toPage);
                this._pageAnim = null;
            } else {
                if (fromPage && fromPage !== toPage) {
                    fromPage.visible = frame.outAlpha > 0.002;
                    fromPage.set_opacity(Math.round(frame.outAlpha * 255));
                    fromPage.set_translation(frame.outX, 0, 0);
                }
                if (toPage) {
                    toPage.visible = true;
                    toPage.set_opacity(Math.round(frame.inAlpha * 255));
                    toPage.set_translation(frame.inX, 0, 0);
                }
            }
        }
    }

    _relayout() {
        this._updateMotionTarget(false);
    }

    _syncAll() {
        this._syncThemeClass();
        if (this._status === 'ready' && this._prefs.theme === 'diorama' && !this._state.diorama_path && !this._dioramaRequested) {
            this._dioramaRequested = true;
            this._callbacks.onCommand?.('diorama.refresh', {});
        }
        this._syncCollapsed();
        this._syncHeader();
        if (this._status === 'ready') {
            this._offlineBox.visible = false;
            this._pageHost.visible = true;
            this._syncMusic();
            this._syncToday();
            this._syncShelf();
            this._syncClipboard();
            this._syncTasks();
            this._syncFocus();
            this._syncAi();
            this._syncOyen();
            this._syncHealth();
            this._syncNotes();
            this._syncScript();
            this._syncDownloads();
            this._syncSystem();
            this._syncCaffeine();
            this._syncAddons();
            this._syncSettings();
            for (const [id, page] of this._pages.entries()) {
                const isAnimFrom = this._pageAnim && id === this._pageAnim.from;
                page.visible = (id === this._activePage) || Boolean(isAnimFrom);
                if (!this._pageAnim)
                    this._resetPageVisuals(page);
            }
        } else {
            this._offlineBox.visible = true;
            this._pageHost.visible = false;
            this._offlineMsg.text = this._statusMessage || 'Start cutie-backend over session D-Bus.';
        }
        this._updateMotionTarget(false);
        this._syncTimers();
    }

    _syncCollapsed() {
        const hideAll = () => {
            this._offlineDot.visible = false;
            this._idleCanvas.visible = false;
            this._miniRing.visible = false;
            this._miniArt.visible = false;
            this._boltIcon.visible = false;
            this._lowBatLabel.visible = false;
            this._collapsedLabel.visible = false;
            this._collapsedLyricLbl.visible = false;
            this._eqCanvas.visible = false;
            this._hudLayer.visible = false;
            this._hudBadge.visible = false;
            this._hudIcon.visible = false;
            this._hudTextCol.visible = false;
            this._hudBarTrack.visible = false;
            this._hudBatPill.visible = false;
            this._hudPctLbl.visible = false;
        };
        hideAll();
        this._collapsedLayer.style = 'spacing: 6px;';
        this._collapsedLayer.x_align = Clutter.ActorAlign.CENTER;

        if (this._status !== 'ready') {
            this._offlineDot.visible = true;
            this._collapsedLabel.style_class = 'cutie-collapsed-clock';
            this._collapsedLabel.text = 'Cutie';
            this._collapsedLabel.visible = true;
            return;
        }

        if (this._hudActive) {
            this._syncHudCollapsed();
            return;
        }

        if (this._state.focus_running) {
            this._miniRing.visible = true;
            this._miniRing.queue_repaint();
            const isBreak = (this._state.focus_phase || '').toLowerCase().includes('break');
            this._collapsedLabel.style_class = `cutie-collapsed-timer${isBreak ? ' break' : ''}`;
            this._collapsedLabel.text = this._state.focus_text || '25:00';
            this._collapsedLabel.visible = true;
            return;
        }

        if (this._state.media_playing && this._state.show_media_activity !== false) {
            this._miniArt.visible = true;
            const artPath = this._state.media_art_path || '';
            this._miniArt.set_style(artPath ? `background-image: url("${escapeCssUrl(artPath)}");` : '');
            const text = this._collapsedMediaText();
            if (text) {
                this._collapsedLyricLbl.text = text;
                this._collapsedLyricLbl.visible = true;
                this._collapsedLayer.style = 'spacing: 12px;';
            } else {
                this._collapsedLayer.style = 'spacing: 34px;';
            }
            this._eqCanvas.visible = true;
            this._eqCanvas.queue_repaint();
            return;
        }

        // Diorama theme: display the exact pixel-art scene rendered by studio-diorama
        // at its true 1:1 DIP size (190x38) with zero cropping or scaling grid.
        if (this._prefs.theme === 'diorama' && this._state.diorama_path && this._prefs.idleStyle !== 'hidden') {
            const dw = Number(this._state.diorama_w) || 190;
            this._collapsedBin.set_size(dw, 38);
            this._collapsedBin.set_style(`background-image: url("${escapeCssUrl(this._state.diorama_path)}"); background-size: ${dw}px 38px; background-repeat: no-repeat; background-position: center; border-radius: 19px;`);
            return;
        }
        this._collapsedBin.set_style('');
        this._collapsedBin.set_size(-1, -1);

        if (this._prefs.idleStyle === 'minimal' || this._prefs.idleStyle === 'hidden')
            return;

        if (this._prefs.idleStyle === 'eyes') {
            this._idleCanvas.set_size(44, 24);
            this._idleCanvas.visible = true;
            this._idleCanvas.queue_repaint();
            return;
        }

        // Clock look (default): optional Oyen peeking head + optional charging bolt / low %
        if (this._prefs.theme === 'oyen') {
            this._idleCanvas.set_size(24, 22);
            this._idleCanvas.visible = true;
            this._idleCanvas.queue_repaint();
        }
        if (this._state.power_has_battery) {
            if (this._state.power_status === 'Charging') {
                this._boltIcon.visible = true;
            } else if ((this._state.power_pct ?? 100) <= 20) {
                this._lowBatLabel.text = `${this._state.power_pct}%`;
                this._lowBatLabel.visible = true;
            }
        }
        this._collapsedLabel.style_class = 'cutie-collapsed-clock';
        this._collapsedLabel.text = this._state.clock_text || '--:--';
        this._collapsedLabel.visible = true;
    }

    _syncHudCollapsed() {
        const kind = this._state.hud_kind;
        const pct = Number(this._state.hud_pct ?? -1);
        const muted = Boolean(this._state.hud_muted);
        this._collapsedLayer.x_align = Clutter.ActorAlign.FILL;
        this._collapsedLayer.style = 'spacing: 0px; padding: 0 14px;';
        this._hudLayer.visible = true;

        if (kind === 'volume') {
            const icName = muted ? 'volume-mute' : (pct < 40 ? 'volume-low' : 'volume');
            const newIc = this._icon(icName, 16, 'cutie-icon');
            newIc.y_align = Clutter.ActorAlign.CENTER;
            this._hudLayer.replace_child(this._hudIcon, newIc);
            this._hudIcon = newIc;
            this._hudIcon.visible = true;
            this._hudBarTrack.visible = true;
            const fillW = muted ? 0 : Math.round(132 * Math.max(0, Math.min(100, pct)) / 100);
            this._hudBarTrack.set_width(132);
            this._hudBarFill.set_size(fillW, 4);
            this._hudPctLbl.text = muted ? 'Muted' : `${Math.max(0, Math.min(100, pct))}%`;
            this._hudPctLbl.visible = true;
            return;
        }

        if (kind === 'bluetooth') {
            this._hudBadge.visible = true;
            this._hudBadge.set_child(this._icon('bluetooth', 16, 'cutie-icon', 'default'));
            this._hudTitleLbl.text = shortText(this._state.hud_title || 'Bluetooth', 20);
            this._hudSubLbl.text = this._state.hud_subtitle || 'Connected';
            this._hudSubLbl.visible = true;
            this._hudTextCol.visible = true;
            if (pct >= 0) {
                const clamped = Math.max(0, Math.min(100, pct));
                this._hudBatFill.set_size(Math.max(2, Math.round(14 * clamped / 100)), 6);
                this._hudBatPill.visible = true;
                this._hudPctLbl.text = `${clamped}%`;
                this._hudPctLbl.visible = true;
            }
            return;
        }

        if (kind === 'update') {
            this._hudBadge.visible = true;
            this._hudBadge.set_child(this._icon('open', 15, 'cutie-icon', 'default'));
            this._hudTitleLbl.text = this._state.hud_title || 'Update available';
            this._hudSubLbl.text = this._state.hud_subtitle || 'New release on GitHub';
            this._hudSubLbl.visible = true;
            this._hudTextCol.visible = true;
            return;
        }

        // Power HUD (Charging / On battery / Low battery)
        const onAc = Boolean(this._state.hud_on_ac);
        const newIc = this._icon(onAc ? 'bolt' : 'battery', 16, onAc ? 'cutie-icon-accent' : 'cutie-icon', onAc ? 'accent' : null);
        newIc.y_align = Clutter.ActorAlign.CENTER;
        this._hudLayer.replace_child(this._hudIcon, newIc);
        this._hudIcon = newIc;
        this._hudIcon.visible = true;
        this._hudTitleLbl.text = this._state.hud_title || (onAc ? 'Charging' : 'On battery');
        this._hudSubLbl.text = '';
        this._hudSubLbl.visible = false;
        this._hudTextCol.visible = true;
        if (pct >= 0) {
            this._hudPctLbl.text = `${Math.max(0, Math.min(100, pct))}%`;
            this._hudPctLbl.visible = true;
        }
    }

    _syncHeader() {
        for (const tab of TABS) {
            const entry = this._tabButtons.get(tab.id);
            if (!entry)
                continue;
            entry.btn.visible = this._isTabVisible(tab.id);
            const active = this._activePage === tab.id;
            if (active)
                entry.btn.add_style_class_name('active');
            else
                entry.btn.remove_style_class_name('active');
            if (tab.id === 'oyen')
                entry.btn.add_style_class_name('icon-only');
            entry.label.visible = active && tab.id !== 'oyen';
            const inner = entry.btn.get_child();
            const newIcon = this._icon(tab.icon, 16, active ? 'cutie-icon' : 'cutie-icon-dim');
            newIcon.y_align = Clutter.ActorAlign.CENTER;
            inner.replace_child(entry.icon, newIcon);
            entry.icon = newIcon;
        }

        if (this._pinned)
            this._pinBtn.add_style_class_name('active');
        else
            this._pinBtn.remove_style_class_name('active');
        this._pinBtn.set_child(this._icon(
            this._pinned ? 'pin-fill' : 'pin',
            15,
            this._pinned ? 'cutie-icon-accent' : 'cutie-icon-dim',
            this._pinned ? 'accent' : null
        ));

        if (this._activePage === 'addons')
            this._addonsBtn.add_style_class_name('active');
        else
            this._addonsBtn.remove_style_class_name('active');
        this._addonsIcon = this._icon('addons', 16, this._activePage === 'addons' ? 'cutie-icon' : 'cutie-icon-dim');
        this._addonsBtn.set_child(this._addonsIcon);

        if (this._activePage === 'settings')
            this._gearBtn.add_style_class_name('active');
        else
            this._gearBtn.remove_style_class_name('active');
        this._gearIcon = this._icon('gear', 15, this._activePage === 'settings' ? 'cutie-icon' : 'cutie-icon-dim');
        this._gearBtn.set_child(this._gearIcon);

        this._hdrDate.visible = this._activePage !== 'today';
        this._hdrDate.text = this._state.date_text || '';
        this._hdrClock.text = this._state.clock_text || '--:--';
    }

    _syncMusic() {
        const hasTrack = Boolean(this._state.media_has_track);
        const playing = Boolean(this._state.media_playing);
        if (hasTrack) {
            this._mediaTitle.text = shortText(this._state.media_title || 'Unknown track', 32);
            this._mediaArtist.text = shortText(this._state.media_artist || this._state.media_album || '', 36);
            this._mediaPlayerLbl.text = this._state.media_player_name || friendlyPlayer(this._state.media_player);
        } else {
            this._mediaTitle.text = 'Nothing playing';
            this._mediaArtist.text = 'Start Spotify, VLC, or a browser player';
            this._mediaPlayerLbl.text = 'No player';
        }

        const artPath = this._state.media_art_path || '';
        if (artPath) {
            this._mediaArtLg.set_style(`background-image: url("${escapeCssUrl(artPath)}");`);
            this._mediaArtLg.set_child(null);
        } else {
            this._mediaArtLg.set_style('');
            this._mediaArtLg.set_child(this._mediaArtPlaceholder);
        }

        this._updateSeekVisuals();

        const discUsesLightGlyph = this._prefs.theme === 'oyen'
            || (this._prefs.theme === 'diorama' && this._state.diorama_is_day !== false);
        this._playDiscIcon = this._icon(
            playing ? 'pause' : 'play',
            20,
            discUsesLightGlyph ? 'cutie-icon' : 'cutie-icon-dark',
            discUsesLightGlyph ? 'default' : 'dark'
        );
        this._playDiscBtn.set_child(this._playDiscIcon);

        if (this._state.lyrics === false) {
            this._lyrPrev2.text = '';
            this._lyrPrev.text = '';
            this._lyrCur.text = 'Synced lyrics turned off';
            this._lyrNext.text = '';
            this._lyrNext2.text = '';
        } else if (this._state.media_lyrics_status === 'loading') {
            this._lyrPrev2.text = '';
            this._lyrPrev.text = '';
            this._lyrCur.text = 'Searching lyrics...';
            this._lyrNext.text = '';
            this._lyrNext2.text = '';
        } else {
            this._lyrPrev2.text = shortText(this._state.media_lyric_prev2 || '', 32);
            this._lyrPrev.text = shortText(this._state.media_lyric_prev || '', 32);
            this._lyrCur.text = this._state.media_lyric_line || (hasTrack ? 'No synced lyrics found' : 'Lyrics appear while playing');
            this._lyrNext.text = shortText(this._state.media_lyric_next || '', 32);
            this._lyrNext2.text = shortText(this._state.media_lyric_next2 || '', 32);
        }
    }

    _syncToday() {
        const now = new Date();
        const todayKey = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
        const viewDate = new Date(now.getFullYear(), now.getMonth() + this._todayMonthOffset, 1);
        const vy = viewDate.getFullYear();
        const vm = viewDate.getMonth();

        this._todayWeekday.text = this._todayMonthOffset === 0 ? WEEKDAY_LONG[now.getDay()].toUpperCase() : `${vy}`;
        this._todayDateBig.text = this._todayMonthOffset === 0 ? `${now.getDate()} ${MONTH_LONG[vm]}` : MONTH_LONG[vm];

        let events = [];
        try { events = JSON.parse(this._state.today_events_json || '[]'); } catch { events = []; }
        if (!Array.isArray(events)) events = [];

        this._calBox.destroy_all_children();
        const hdr = new St.BoxLayout({ vertical: false, style: 'spacing: 2px;' });
        for (const ch of INITIALS) {
            const cell = new St.Bin({ style_class: 'cutie-cal-cell muted' });
            cell.set_child(new St.Label({ style_class: 'cutie-cal-lbl', text: ch, x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER }));
            hdr.add_child(cell);
        }
        this._calBox.add_child(hdr);

        const first = new Date(vy, vm, 1);
        const dowMon = (first.getDay() + 6) % 7;
        const start = new Date(vy, vm, 1 - dowMon);
        const activeKey = this._todayPickKey || (this._todayMonthOffset === 0 ? todayKey : `${vy}-${String(vm + 1).padStart(2, '0')}-01`);

        for (let w = 0; w < 6; w++) {
            const row = new St.BoxLayout({ vertical: false, style: 'spacing: 2px;' });
            let anyInMonth = false;
            for (let d = 0; d < 7; d++) {
                const cd = new Date(start.getFullYear(), start.getMonth(), start.getDate() + w * 7 + d);
                const inMonth = cd.getMonth() === vm && cd.getFullYear() === vy;
                if (!inMonth) {
                    row.add_child(new St.Bin({ style_class: 'cutie-cal-cell' }));
                    continue;
                }
                anyInMonth = true;
                const key = `${cd.getFullYear()}-${String(cd.getMonth() + 1).padStart(2, '0')}-${String(cd.getDate()).padStart(2, '0')}`;
                const isToday = key === todayKey;
                const hasEv = events.some(e => e.day === key);
                const cls = isToday ? 'cutie-cal-cell today' : (key === activeKey ? 'cutie-cal-cell active' : 'cutie-cal-cell');
                const btn = new St.Button({ style_class: cls, reactive: true, can_focus: true });
                const inner = new St.BoxLayout({ vertical: true, x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER });
                inner.add_child(new St.Label({ style_class: 'cutie-cal-lbl', text: `${cd.getDate()}`, x_align: Clutter.ActorAlign.CENTER }));
                if (hasEv)
                    inner.add_child(new St.Widget({ style_class: 'cutie-cal-dot', x_align: Clutter.ActorAlign.CENTER }));
                btn.set_child(inner);
                btn.connect('clicked', () => {
                    this._todayPickKey = key;
                    this._todayMode = 'events';
                    this._syncToday();
                });
                row.add_child(btn);
            }
            if (anyInMonth)
                this._calBox.add_child(row);
        }

        // Right body
        this._todayRightBody.destroy_all_children();
        const googleOn = Boolean(this._state.today_google_connected);
        const hasIcs = Boolean((this._state.today_ics_url || '').trim());

        if (this._todayMode === 'ics') {
            this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Calendar (.ics URL)' }));
            const entry = new St.Entry({ style_class: 'cutie-entry', text: this._state.today_ics_url || '', hint_text: 'https://calendar.google.com/.../basic.ics', can_focus: true });
            this._todayRightBody.add_child(entry);
            const row = new St.BoxLayout({ vertical: false, style: 'spacing: 6px;' });
            const save = new St.Button({ style_class: 'cutie-pill small primary', label: 'Save & Sync', reactive: true, can_focus: true });
            save.connect('clicked', () => {
                this._callbacks.onCommand?.('today.set_ics_url', { url: entry.text.trim() });
                this._todayMode = 'events';
            });
            const clear = new St.Button({ style_class: 'cutie-pill small', label: 'Clear', reactive: true, can_focus: true });
            clear.connect('clicked', () => {
                this._callbacks.onCommand?.('today.clear_ics', {});
                this._todayMode = 'events';
            });
            const cancel = new St.Button({ style_class: 'cutie-pill small', label: 'Cancel', reactive: true, can_focus: true });
            cancel.connect('clicked', () => { this._todayMode = 'events'; this._syncToday(); });
            row.add_child(save);
            row.add_child(clear);
            row.add_child(cancel);
            this._todayRightBody.add_child(row);
        } else if (this._todayMode === 'google') {
            if (googleOn) {
                this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Google Account' }));
                this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: this._state.today_google_email || 'Connected (Calendar & Gmail)' }));
                const row = new St.BoxLayout({ vertical: false, style: 'spacing: 6px;' });
                const sync = new St.Button({ style_class: 'cutie-pill small primary', label: 'Sync now', reactive: true, can_focus: true });
                sync.connect('clicked', () => this._callbacks.onCommand?.('today.google_sync', {}));
                const disc = new St.Button({ style_class: 'cutie-pill small', label: 'Disconnect', reactive: true, can_focus: true });
                disc.connect('clicked', () => { this._callbacks.onCommand?.('today.google_disconnect', {}); this._todayMode = 'events'; });
                const back = new St.Button({ style_class: 'cutie-pill small', label: 'Back', reactive: true, can_focus: true });
                back.connect('clicked', () => { this._todayMode = 'events'; this._syncToday(); });
                row.add_child(sync);
                row.add_child(disc);
                row.add_child(back);
                this._todayRightBody.add_child(row);
            } else {
                this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: 'Connect Google (Calendar & Gmail)' }));
                const cid = new St.Entry({ style_class: 'cutie-entry', text: this._state.today_google_cid || '', hint_text: 'Client ID (xxxx.apps.googleusercontent.com)', can_focus: true });
                const sec = new St.Entry({ style_class: 'cutie-entry', text: '', hint_text: 'Client Secret (GOCSPX-...)', can_focus: true });
                this._todayRightBody.add_child(cid);
                this._todayRightBody.add_child(sec);
                const row = new St.BoxLayout({ vertical: false, style: 'spacing: 6px;' });
                const go = new St.Button({ style_class: 'cutie-pill small primary', label: this._state.today_busy ? 'Waiting…' : 'Sign in with Google', reactive: true, can_focus: true });
                go.connect('clicked', () => this._callbacks.onCommand?.('today.google_connect', { client_id: cid.text.trim(), client_secret: sec.text.trim() }));
                const cancel = new St.Button({ style_class: 'cutie-pill small', label: 'Cancel', reactive: true, can_focus: true });
                cancel.connect('clicked', () => { this._todayMode = 'events'; this._syncToday(); });
                row.add_child(go);
                row.add_child(cancel);
                this._todayRightBody.add_child(row);
            }
        } else if (this._todayMode === 'mail' && googleOn) {
            let mail = [];
            try { mail = JSON.parse(this._state.today_mail_json || '[]'); } catch { mail = []; }
            this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-caption-strong', text: this._state.today_unread > 0 ? `INBOX · ${this._state.today_unread} UNREAD` : 'INBOX' }));
            if (mail.length === 0) {
                this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-dim', text: 'No inbox messages.' }));
            } else {
                for (const m of mail.slice(0, 4)) {
                    const card = new St.BoxLayout({ style_class: 'cutie-feature-card', vertical: true });
                    card.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: `${m.from || ''} — ${m.subject || ''}` }));
                    this._todayRightBody.add_child(card);
                }
            }
        } else {
            const [py, pm, pd] = activeKey.split('-').map(Number);
            const hdrRow = new St.BoxLayout({ vertical: false, x_expand: true });
            const title = activeKey === todayKey
                ? `TODAY · ${pd} ${MONTH_LONG[(pm || 1) - 1]} ${py}`.toUpperCase()
                : `${pd} ${MONTH_LONG[(pm || 1) - 1]} ${py}`;
            hdrRow.add_child(new St.Label({ style_class: 'cutie-ts-caption-strong', text: title, x_expand: true, y_align: Clutter.ActorAlign.CENTER }));
            if (activeKey !== todayKey || this._todayMonthOffset !== 0) {
                const back = new St.Button({ style_class: 'cutie-pill small', label: 'Today', reactive: true, can_focus: true });
                back.connect('clicked', () => { this._todayMonthOffset = 0; this._todayPickKey = null; this._syncToday(); });
                hdrRow.add_child(back);
            }
            this._todayRightBody.add_child(hdrRow);
            const matches = events.filter(e => e.day === activeKey);
            if (matches.length === 0) {
                this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-dim', text: 'No events on this day.' }));
            } else {
                for (const ev of matches.slice(0, 5)) {
                    const row = new St.BoxLayout({ vertical: false, style: 'spacing: 8px;' });
                    row.add_child(new St.Widget({ style_class: 'cutie-cal-dot', y_align: Clutter.ActorAlign.CENTER }));
                    row.add_child(new St.Label({ style_class: 'cutie-ts-body', text: ev.title || 'Event', x_expand: true }));
                    const tStr = ev.start_min == null ? 'All day' : `${String(Math.floor(ev.start_min / 60)).padStart(2, '0')}:${String(ev.start_min % 60).padStart(2, '0')}`;
                    row.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: tStr }));
                    this._todayRightBody.add_child(row);
                }
            }
        }
        if (this._state.today_error)
            this._todayRightBody.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: this._state.today_error }));

        // Footer buttons
        this._todayFooter.destroy_all_children();
        if (googleOn) {
            const mailBtn = new St.Button({ style_class: `cutie-pill small${this._todayMode === 'mail' ? ' primary' : ''}`, label: this._todayMode === 'mail' ? 'Calendar' : (this._state.today_unread > 0 ? `Mail (${this._state.today_unread})` : 'Mail'), reactive: true, can_focus: true });
            mailBtn.connect('clicked', () => { this._todayMode = this._todayMode === 'mail' ? 'events' : 'mail'; this._syncToday(); });
            const gBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Google', reactive: true, can_focus: true });
            gBtn.connect('clicked', () => { this._todayMode = 'google'; this._syncToday(); });
            const sBtn = new St.Button({ style_class: 'cutie-pill small', label: this._state.today_busy ? 'Syncing…' : 'Sync', reactive: true, can_focus: true });
            sBtn.connect('clicked', () => this._callbacks.onCommand?.('today.google_sync', {}));
            this._todayFooter.add_child(mailBtn);
            this._todayFooter.add_child(gBtn);
            this._todayFooter.add_child(sBtn);
        } else {
            const gBtn = new St.Button({ style_class: 'cutie-pill small', label: 'Connect Google', reactive: true, can_focus: true });
            gBtn.connect('clicked', () => { this._todayMode = 'google'; this._syncToday(); });
            const iBtn = new St.Button({ style_class: 'cutie-pill small', label: hasIcs ? 'Edit .ics' : '.ics', reactive: true, can_focus: true });
            iBtn.connect('clicked', () => { this._todayMode = 'ics'; this._syncToday(); });
            this._todayFooter.add_child(gBtn);
            this._todayFooter.add_child(iBtn);
            if (hasIcs) {
                const sBtn = new St.Button({ style_class: 'cutie-pill small', label: this._state.today_busy ? 'Syncing…' : 'Sync', reactive: true, can_focus: true });
                sBtn.connect('clicked', () => this._callbacks.onCommand?.('today.sync_ics', {}));
                this._todayFooter.add_child(sBtn);
            }
        }
    }

    _syncAi() {
        const busy = Boolean(this._state.usage_busy);
        const notices = Boolean(this._state.usage_notices);
        const nearPct = Math.max(5, Math.min(100, Number(this._state.usage_near_pct ?? 80)));

        this._aiNoticesSlot.set_child(makeSwitch(notices, () => {
            this._callbacks.onCommand?.('usage.set_notices', { enabled: !notices });
        }));
        this._aiUpdatedLbl.text = busy ? 'Checking…' : (this._state.usage_updated_text || '');
        this._aiRefreshIcon = this._icon('reset', 15, busy ? 'cutie-icon-dim' : 'cutie-icon');
        this._aiRefreshBtn.set_child(this._aiRefreshIcon);

        this._aiServicesBtn.get_child().style = this._aiServicesView ? 'spacing: 0px;' : 'spacing: 5px;';
        this._aiServicesIcon.visible = !this._aiServicesView;
        if (!this._aiServicesView) {
            const nextSliders = this._icon('sliders', 13, 'cutie-icon');
            nextSliders.y_align = Clutter.ActorAlign.CENTER;
            this._aiServicesBtn.get_child().replace_child(this._aiServicesIcon, nextSliders);
            this._aiServicesIcon = nextSliders;
        }
        this._aiServicesLbl.text = this._aiServicesView ? 'Done' : 'Services';

        const cardsJson = this._state.usage_cards_json || '[]';
        const servicesJson = this._state.usage_services_json || '[]';
        const sig = JSON.stringify([
            cardsJson,
            servicesJson,
            busy,
            this._aiServicesView,
            this._aiEditingId || '',
            this._iconVariant(),
            nearPct,
            this._expandedWidth(),
        ]);
        if (sig === this._aiRenderSig)
            return;

        // Do not destroy the key entry while the user is actively typing into it.
        const entryFocused = Boolean(
            this._aiServicesView &&
            this._aiEditingId &&
            this._aiKeyEntry &&
            typeof global !== 'undefined' &&
            global.stage?.key_focus === this._aiKeyEntry.clutter_text
        );
        if (entryFocused)
            return;

        this._aiRenderSig = sig;
        this._aiKeyEntry = null;
        this._aiList.destroy_all_children();

        let cards = [];
        let services = [];
        try { cards = JSON.parse(cardsJson); } catch { cards = []; }
        try { services = JSON.parse(servicesJson); } catch { services = []; }
        if (!Array.isArray(cards)) cards = [];
        if (!Array.isArray(services)) services = [];

        const look = this._look();

        if (this._aiServicesView) {
            this._aiList.add_child(new St.Label({
                style_class: 'cutie-ts-caption',
                text: 'Each sign-in is read on this computer and goes only to its own service.',
            }));
            for (let i = 0; i < services.length; i++) {
                const svc = services[i];
                if (i > 0)
                    this._aiList.add_child(new St.Widget({ style_class: 'cutie-rule', x_expand: true }));

                const row = new St.BoxLayout({ style_class: 'cutie-ai-svc-row', vertical: false, x_expand: true });
                const markIc = this._icon(svc.icon || 'ai', 18, svc.shown ? 'cutie-icon' : 'cutie-icon-dim');
                markIc.y_align = Clutter.ActorAlign.CENTER;
                row.add_child(markIc);

                const nameLbl = new St.Label({
                    style_class: svc.shown ? 'cutie-ts-body' : 'cutie-ts-dim',
                    text: svc.name || svc.id,
                    width: 112,
                    y_align: Clutter.ActorAlign.CENTER,
                });
                row.add_child(nameLbl);

                const statusLbl = new St.Label({
                    style_class: svc.status_warn ? 'cutie-ai-warn' : 'cutie-ts-footnote',
                    text: svc.status_text || '',
                    x_expand: true,
                    y_align: Clutter.ActorAlign.CENTER,
                });
                statusLbl.clutter_text.set_ellipsize(Pango.EllipsizeMode.END);
                row.add_child(statusLbl);

                if (svc.takes_key) {
                    const isEd = this._aiEditingId === svc.id;
                    const keyBtn = new St.Button({
                        style_class: 'cutie-pill small',
                        reactive: true,
                        can_focus: true,
                        y_align: Clutter.ActorAlign.CENTER,
                    });
                    if (isEd) {
                        keyBtn.label = 'Cancel';
                    } else if (svc.has_key) {
                        keyBtn.label = 'Change key';
                    } else {
                        const ki = new St.BoxLayout({ vertical: false, style: 'spacing: 4px;', y_align: Clutter.ActorAlign.CENTER });
                        ki.add_child(this._icon('plus', 12, 'cutie-icon'));
                        ki.add_child(new St.Label({ text: 'Add key', y_align: Clutter.ActorAlign.CENTER }));
                        keyBtn.set_child(ki);
                    }
                    keyBtn.connect('clicked', () => {
                        this._aiEditingId = isEd ? null : svc.id;
                        this._aiKeyDraft = '';
                        this._aiRenderSig = null;
                        this._syncAi();
                    });
                    row.add_child(keyBtn);
                }

                const sw = makeSwitch(Boolean(svc.shown), () => {
                    this._callbacks.onCommand?.(svc.shown ? 'usage.hide' : 'usage.show', { id: svc.id });
                });
                sw.y_align = Clutter.ActorAlign.CENTER;
                row.add_child(sw);
                this._aiList.add_child(row);

                if (this._aiEditingId === svc.id && svc.takes_key) {
                    const edBox = new St.BoxLayout({ style_class: 'cutie-ai-key-box', vertical: true, x_expand: true });
                    const edRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
                    const entry = new St.Entry({
                        style_class: 'cutie-entry',
                        text: this._aiKeyDraft || '',
                        hint_text: svc.key_hint || 'Paste API key',
                        can_focus: true,
                        x_expand: true,
                    });
                    entry.clutter_text.set_password_char('\u2022');
                    entry.clutter_text.connect('text-changed', () => {
                        this._aiKeyDraft = entry.text || '';
                    });
                    const submitKey = () => {
                        const val = (entry.text || '').trim();
                        if (!val)
                            return;
                        this._aiEditingId = null;
                        this._aiKeyDraft = '';
                        this._aiRenderSig = null;
                        this._callbacks.onCommand?.('usage.set_key', {
                            id: svc.id,
                            secret: svc.key_secret,
                            key: val,
                        });
                    };
                    entry.clutter_text.connect('activate', submitKey);
                    this._aiKeyEntry = entry;

                    const saveBtn = new St.Button({
                        style_class: 'cutie-pill small primary',
                        label: 'Save',
                        reactive: true,
                        can_focus: true,
                    });
                    saveBtn.connect('clicked', submitKey);
                    edRow.add_child(entry);
                    edRow.add_child(saveBtn);

                    if (svc.has_key) {
                        const remBtn = new St.Button({
                            style_class: 'cutie-pill small',
                            label: 'Remove',
                            reactive: true,
                            can_focus: true,
                        });
                        remBtn.connect('clicked', () => {
                            this._aiEditingId = null;
                            this._aiKeyDraft = '';
                            this._aiRenderSig = null;
                            this._callbacks.onCommand?.('usage.clear_key', { secret: svc.key_secret });
                        });
                        edRow.add_child(remBtn);
                    }
                    edBox.add_child(edRow);

                    if (svc.key_url) {
                        const linkBtn = new St.Button({
                            style_class: 'cutie-inline-btn',
                            label: `Make one at ${svc.key_host || 'provider website'}`,
                            reactive: true,
                            can_focus: true,
                            x_align: Clutter.ActorAlign.START,
                        });
                        linkBtn.connect('clicked', () => {
                            this._callbacks.onCommand?.('usage.open_url', { url: svc.key_url });
                        });
                        edBox.add_child(linkBtn);
                    }
                    this._aiList.add_child(edBox);
                }
            }
            return;
        }

        if (cards.length === 0) {
            const looking = busy || !this._state.usage_updated_at;
            const emptyRow = new St.BoxLayout({
                vertical: false,
                x_expand: true,
                y_expand: true,
                y_align: Clutter.ActorAlign.CENTER,
                style: 'spacing: 18px; padding: 12px 4px;',
            });
            const badge = new St.Bin({ style_class: 'cutie-ai-empty-badge', y_align: Clutter.ActorAlign.CENTER });
            badge.set_child(this._icon('ai', 24, 'cutie-icon-accent', 'accent'));
            emptyRow.add_child(badge);

            const copyCol = new St.BoxLayout({ vertical: true, x_expand: true, y_align: Clutter.ActorAlign.CENTER, style: 'spacing: 6px;' });
            copyCol.add_child(new St.Label({
                style_class: 'cutie-ts-headline',
                text: looking ? 'Looking for your AI tools…' : 'No AI plans found on this computer',
            }));
            const desc = new St.Label({
                style_class: 'cutie-ts-footnote',
                text: 'Cutie looks for Codex, Claude Code, OpenCode Go, Gemini CLI, Cursor and GitHub Copilot on this computer. Add a key for Kimi Code, Z.ai GLM, MiniMax or OpenRouter.',
            });
            desc.clutter_text.set_line_wrap(true);
            copyCol.add_child(desc);
            if (!looking) {
                const addKeyBtn = new St.Button({
                    style_class: 'cutie-pill small primary',
                    reactive: true,
                    can_focus: true,
                    x_align: Clutter.ActorAlign.START,
                });
                const akInner = new St.BoxLayout({ vertical: false, style: 'spacing: 5px;', y_align: Clutter.ActorAlign.CENTER });
                const primaryUsesDark = this._prefs.theme === 'diorama' && this._state.diorama_is_day === false;
                akInner.add_child(this._icon('plus', 13, primaryUsesDark ? 'cutie-icon-dark' : 'cutie-icon', primaryUsesDark ? 'dark' : 'default'));
                akInner.add_child(new St.Label({ text: 'Add a key', y_align: Clutter.ActorAlign.CENTER }));
                addKeyBtn.set_child(akInner);
                addKeyBtn.connect('clicked', () => {
                    const firstKeyed = services.find(s => s.takes_key);
                    this._aiServicesView = true;
                    this._aiEditingId = firstKeyed ? firstKeyed.id : null;
                    this._aiKeyDraft = '';
                    this._aiRenderSig = null;
                    this._syncAi();
                });
                copyCol.add_child(addKeyBtn);
            }
            emptyRow.add_child(copyCol);
            this._aiList.add_child(emptyRow);
            return;
        }

        // 2-column balanced masonry matching Windows pages/usage.rs.
        const colW = Math.floor((this._expandedWidth() - 2 * PAD - 12) / 2);
        const colsRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 8px;' });
        const leftCol = new St.BoxLayout({ vertical: true, width: colW, style: 'spacing: 8px;' });
        const rightCol = new St.BoxLayout({ vertical: true, width: colW, style: 'spacing: 8px;' });
        let hLeft = 0;
        let hRight = 0;

        for (const c of cards) {
            const wins = Array.isArray(c.windows) ? c.windows : [];
            const spends = Array.isArray(c.spend) ? c.spend : [];
            const days = Array.isArray(c.days) ? c.days : [];
            const estH = 38
                + wins.length * 28
                + (c.balance ? 26 : 0)
                + (spends.length > 0 ? 34 : 0)
                + (c.tokens_today ? 18 : 0)
                + (days.length >= 2 ? 26 : 0)
                + (c.note ? 16 : 0)
                + (c.trouble_title ? 62 : (c.warn_short ? 20 : 0));

            const card = new St.BoxLayout({ style_class: 'cutie-ai-card', vertical: true, x_expand: true });

            // Card header: mark icon + bold name + muted plan + masked account
            const head = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 6px;' });
            const logoIc = this._icon(c.icon || 'ai', 16, 'cutie-icon');
            logoIc.y_align = Clutter.ActorAlign.CENTER;
            head.add_child(logoIc);
            head.add_child(new St.Label({ style_class: 'cutie-ts-body-bold', text: c.name || c.id, y_align: Clutter.ActorAlign.CENTER }));
            if (c.plan)
                head.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: c.plan, y_align: Clutter.ActorAlign.CENTER }));
            head.add_child(new St.Widget({ x_expand: true }));
            if (c.account) {
                const acctLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: c.account, y_align: Clutter.ActorAlign.CENTER });
                acctLbl.clutter_text.set_ellipsize(Pango.EllipsizeMode.END);
                head.add_child(acctLbl);
            }
            card.add_child(head);

            if (c.status === 'trouble') {
                card.add_child(new St.Label({ style_class: 'cutie-ts-body', text: c.trouble_title || 'Unavailable' }));
                if (c.trouble_line || c.error) {
                    const lineLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: c.trouble_line || c.error });
                    lineLbl.clutter_text.set_line_wrap(true);
                    card.add_child(lineLbl);
                }
            } else {
                for (const win of wins) {
                    const wBox = new St.BoxLayout({ vertical: true, x_expand: true, reactive: true, track_hover: true, style: 'spacing: 4px;' });
                    const wTop = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 7px;' });
                    wTop.add_child(new St.Label({ style_class: 'cutie-ts-footnote-ink', text: win.label || '' }));
                    const resetLbl = new St.Label({ style_class: 'cutie-ts-footnote', text: win.resets_text || '', x_expand: true });
                    resetLbl.clutter_text.set_ellipsize(Pango.EllipsizeMode.END);
                    wTop.add_child(resetLbl);
                    const pctVal = Number(win.pct ?? 0);
                    wTop.add_child(new St.Label({
                        style_class: pctVal >= 100 ? 'cutie-ai-pct-over' : 'cutie-ts-footnote-bold',
                        text: win.right || `${pctVal}%`,
                    }));
                    wBox.add_child(wTop);

                    if (win.resets_hover) {
                        wBox.connect('notify::hover', () => {
                            resetLbl.text = wBox.hover ? win.resets_hover : (win.resets_text || '');
                        });
                    }

                    const bar = new St.DrawingArea({ height: 4, x_expand: true, x_align: Clutter.ActorAlign.FILL, reactive: false });
                    const fillCol = pctVal >= 100
                        ? look.red
                        : (pctVal >= nearPct ? look.orange : [look.ink[0], look.ink[1], look.ink[2], 0.86]);
                    bar.connect('repaint', area => {
                        const cr = area.get_context();
                        const [bw, bh] = area.get_surface_size();
                        drawUsageBar(cr, bw, bh, Number(win.used ?? 0), look.track, fillCol);
                        cr.$dispose();
                    });
                    wBox.add_child(bar);
                    card.add_child(wBox);
                }

                if (c.balance) {
                    const bRow = new St.BoxLayout({ vertical: false, style: 'spacing: 6px;' });
                    bRow.add_child(new St.Label({ style_class: 'cutie-ts-headline', text: c.balance }));
                    if (c.balance_word)
                        bRow.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: c.balance_word, y_align: Clutter.ActorAlign.CENTER }));
                    card.add_child(bRow);
                }

                if (spends.length > 0) {
                    const sRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 8px;' });
                    for (const sp of spends.slice(0, 3)) {
                        const col = new St.BoxLayout({ vertical: true, x_expand: true });
                        col.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: sp.label || '' }));
                        col.add_child(new St.Label({ style_class: 'cutie-ts-footnote-bold', text: sp.value || '' }));
                        sRow.add_child(col);
                    }
                    card.add_child(sRow);
                }

                if (c.tokens_today) {
                    const tRow = new St.BoxLayout({ vertical: false, x_expand: true });
                    tRow.add_child(new St.Label({ style_class: 'cutie-ts-footnote', text: 'Tokens today', x_expand: true }));
                    tRow.add_child(new St.Label({ style_class: 'cutie-ts-footnote-bold', text: c.tokens_today }));
                    card.add_child(tRow);
                }

                if (days.length >= 2) {
                    const dRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 10px;' });
                    dRow.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: `${days.length} days`, y_align: Clutter.ActorAlign.CENTER }));
                    const dBars = new St.DrawingArea({ height: 18, x_expand: true, x_align: Clutter.ActorAlign.FILL, reactive: false });
                    dBars.connect('repaint', area => {
                        const cr = area.get_context();
                        const [bw, bh] = area.get_surface_size();
                        drawDayBars(cr, bw, bh, days, look.ink);
                        cr.$dispose();
                    });
                    dRow.add_child(dBars);
                    card.add_child(dRow);
                }

                if (c.note)
                    card.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: c.note }));

                if (c.warn_short) {
                    const wRow = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 8px;' });
                    wRow.add_child(new St.Label({ style_class: 'cutie-ai-warn', text: c.warn_short, x_expand: true }));
                    if (c.action_label) {
                        const wAct = new St.Button({
                            style_class: 'cutie-inline-btn',
                            label: c.action_label,
                            reactive: true,
                            can_focus: true,
                        });
                        wAct.connect('clicked', () => this._runAiCardAction(c));
                        wRow.add_child(wAct);
                    }
                    card.add_child(wRow);
                }
            }

            if (c.status === 'trouble' && c.action_label) {
                const pillCls = c.action_does === 'key' ? 'cutie-pill small primary' : 'cutie-pill small';
                const actBtn = new St.Button({
                    style_class: pillCls,
                    label: c.action_label,
                    reactive: true,
                    can_focus: true,
                    x_align: Clutter.ActorAlign.START,
                });
                actBtn.connect('clicked', () => this._runAiCardAction(c));
                card.add_child(actBtn);
            }

            if (hLeft <= hRight) {
                leftCol.add_child(card);
                hLeft += estH + 8;
            } else {
                rightCol.add_child(card);
                hRight += estH + 8;
            }
        }

        colsRow.add_child(leftCol);
        colsRow.add_child(rightCol);
        this._aiList.add_child(colsRow);
    }

    _runAiCardAction(card) {
        if (!card)
            return;
        if (card.action_does === 'key') {
            this._aiServicesView = true;
            this._aiEditingId = card.id;
            this._aiKeyDraft = '';
            this._aiRenderSig = null;
            this._syncAi();
        } else if (card.action_does === 'refresh') {
            this._callbacks.onCommand?.('usage.refresh', {});
        } else if (card.action_does === 'url' && card.action_url) {
            this._callbacks.onCommand?.('usage.open_url', { url: card.action_url });
        }
    }

    _syncOyen() {
        const hour = new Date().getHours();
        const mood = (hour >= 0 && hour < 5)
            ? 'Cutie is asleep (00:00–05:00)'
            : (this._state.media_playing ? 'Cutie is vibing to your music' : 'Cutie is keeping an eye on things');
        this._oyenMoodLbl.text = mood;
        this._oyenCanvas?.queue_repaint();
    }

    _syncHealth() {
        const steps = Number(this._state.health_steps ?? 0);
        const goal = Number(this._state.health_goal ?? 8000);
        this._healthValLbl.text = `${steps.toLocaleString()} steps`;
        this._healthGoalLbl.text = `Goal: ${goal.toLocaleString()} (${Math.min(100, Math.round((steps / Math.max(1, goal)) * 100))}%)`;
        const on = Boolean(this._state.health_enabled);
        this._healthSyncBtn.label = on ? 'Stop Wi-Fi sync' : 'Start Wi-Fi sync';
        this._healthUrlLbl.text = on ? `Phone sync URL: ${this._state.health_url || ''}` : 'Enable Wi-Fi sync to receive steps from your phone.';
        this._healthRing?.queue_repaint();
    }

    _syncNotes() {
        this._notesRecBtn.label = this._state.notes_recording ? 'Stop' : 'Record';
        this._notesTxBtn.label = this._state.notes_busy ? 'Working…' : 'Transcribe';
        this._notesCfgBox.visible = Boolean(this._notesShowCfg);
        this._notesStatusLbl.text = this._state.notes_error || this._state.notes_status || `Backend: ${this._state.notes_backend || 'local'} (whisper-cli ${this._state.notes_whisper_available ? 'found' : 'not installed'})`;
        if (this._state.notes_transcript)
            this._notesTextLbl.text = this._state.notes_transcript;
    }

    _syncScript() {
        this._scriptWpmLbl.text = `${this._state.script_wpm ?? 175} wpm`;
        this._scriptReadBtn.label = this._state.script_speaking ? 'Stop' : 'Read';
        this._scriptStatusLbl.text = this._state.script_error || (this._state.script_available ? 'Ready (speech-dispatcher / spd-say)' : 'Install speech-dispatcher to enable read-aloud.');
    }

    _syncDownloads() {
        const q = this._state.dl_quality || 'best';
        for (const [id, btn] of this._dlQualityBtns.entries()) {
            if (id === q) btn.add_style_class_name('active');
            else btn.remove_style_class_name('active');
        }
        this._dlStartBtn.label = this._state.dl_busy ? 'Working…' : 'Download';
        this._dlStatusLbl.text = this._state.dl_error || this._state.dl_status || (this._state.dl_available ? 'Saves to ~/Downloads' : 'Install yt-dlp: sudo apt install yt-dlp');
    }

    _ensureMediaThumbnail(filePath) {
        if (!filePath || this._destroyed || this._thumbCache.has(filePath) || this._thumbInFlight.has(filePath))
            return null;
        const hash = GLib.compute_checksum_for_string(GLib.ChecksumType.MD5, filePath, -1);
        if (!hash)
            return null;
        const cacheDir = GLib.build_filenamev([GLib.get_user_cache_dir(), 'cutie', 'thumbs']);
        const outPath = GLib.build_filenamev([cacheDir, `${hash}.png`]);
        if (GLib.file_test(outPath, GLib.FileTest.IS_REGULAR)) {
            this._thumbCache.set(filePath, outPath);
            return outPath;
        }
        try {
            GLib.mkdir_with_parents(cacheDir, 0o700);
            const tmpPath = `${outPath}.tmp.png`;
            this._thumbInFlight.add(filePath);
            const proc = Gio.Subprocess.new(
                ['ffmpegthumbnailer', '-i', filePath, '-o', tmpPath, '-s', '128', '-m', '-c', 'png'],
                Gio.SubprocessFlags.STDERR_SILENCE | Gio.SubprocessFlags.STDOUT_SILENCE
            );
            proc.wait_check_async(null, (sub, res) => {
                this._thumbInFlight.delete(filePath);
                let ok = false;
                try {
                    ok = sub.wait_check_finish(res) && GLib.file_test(tmpPath, GLib.FileTest.IS_REGULAR);
                } catch (_err) {
                    ok = false;
                }
                if (ok) {
                    try {
                        Gio.File.new_for_path(tmpPath).move(
                            Gio.File.new_for_path(outPath),
                            Gio.FileCopyFlags.OVERWRITE,
                            null,
                            null
                        );
                        this._thumbCache.set(filePath, outPath);
                    } catch (_err) {
                        this._thumbCache.set(filePath, null);
                    }
                } else {
                    try {
                        GLib.unlink(tmpPath);
                    } catch (_err) {
                        // Ignore missing temp output.
                    }
                    this._thumbCache.set(filePath, null);
                }
                if (!this._destroyed && this._activePage === 'shelf' && ok)
                    this._syncShelf();
            });
        } catch (_err) {
            this._thumbInFlight.delete(filePath);
            this._thumbCache.set(filePath, null);
        }
        return null;
    }

    _populateShelfThumb(item, openBtn) {
        const path = item.path || '';
        const ext = String(item.ext || '').toLowerCase();
        if (item.is_image && path) {
            const fit = ext === 'svg'
                ? 'background-size: 44px 44px; background-repeat: no-repeat; background-position: center;'
                : 'background-size: cover; background-position: center;';
            openBtn.set_style(`background-image: url("${escapeCssUrl(path)}"); ${fit}`);
            return;
        }
        if (item.is_app && item.icon_name) {
            if (item.icon_name.startsWith('/'))
                openBtn.set_style(`background-image: url("${escapeCssUrl(item.icon_name)}"); background-size: 38px 38px; background-repeat: no-repeat; background-position: center;`);
            else
                openBtn.set_child(new St.Icon({ icon_name: item.icon_name, icon_size: 36 }));
            return;
        }

        const cachedThumb = this._thumbCache.get(path);
        if (typeof cachedThumb === 'string' && GLib.file_test(cachedThumb, GLib.FileTest.IS_REGULAR)) {
            openBtn.set_style(`background-image: url("${escapeCssUrl(cachedThumb)}"); background-size: cover; background-position: center;`);
            return;
        }

        let gicon = null;
        if (path) {
            try {
                const file = Gio.File.new_for_path(path);
                const info = file.query_info('standard::icon,thumbnail::path', Gio.FileQueryInfoFlags.NONE, null);
                const gnomeThumb = info.get_attribute_byte_string('thumbnail::path');
                if (gnomeThumb && GLib.file_test(gnomeThumb, GLib.FileTest.IS_REGULAR)) {
                    this._thumbCache.set(path, gnomeThumb);
                    openBtn.set_style(`background-image: url("${escapeCssUrl(gnomeThumb)}"); background-size: cover; background-position: center;`);
                    return;
                }
                gicon = info.get_icon();
            } catch (_err) {
                gicon = null;
            }
            if (!item.is_dir && THUMB_MEDIA_EXTS.has(ext) && !this._thumbCache.has(path)) {
                const readyThumb = this._ensureMediaThumbnail(path);
                if (readyThumb) {
                    openBtn.set_style(`background-image: url("${escapeCssUrl(readyThumb)}"); background-size: cover; background-position: center;`);
                    return;
                }
            }
        }

        if (gicon) {
            openBtn.set_child(new St.Icon({ gicon, icon_size: 36 }));
            return;
        }
        const iconId = item.is_dir ? 'folder' : (item.is_app ? 'open' : 'file');
        openBtn.set_child(this._icon(iconId, 24, 'cutie-icon-dim'));
    }

    _syncShelf() {
        const items = Array.isArray(this._state.shelf_items) ? this._state.shelf_items : [];
        const pdActive = Boolean(this._state.phonedrop_active);
        const pdStatus = this._state.phonedrop_status || '';
        this._shelfEmpty.visible = items.length === 0 && !pdActive;
        this._shelfScroll.visible = items.length > 0;
        this._shelfFooterLbl.text = `${items.length} item${items.length === 1 ? '' : 's'}`;
        if (this._phoneBtn) {
            this._phoneBtn.label = pdActive ? 'Stop QR' : 'Phone';
            if (pdActive)
                this._phoneBtn.add_style_class_name('blue');
            else
                this._phoneBtn.remove_style_class_name('blue');
        }

        this._shelfList.destroy_all_children();
        const cols = Math.max(4, Math.floor((this._expandedWidth() - 2 * PAD) / 96));
        let rowBox = null;
        for (let i = 0; i < items.length; i++) {
            if (i % cols === 0) {
                rowBox = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 12px;' });
                this._shelfList.add_child(rowBox);
            }
            const item = items[i];
            const tile = new St.BoxLayout({ style_class: 'cutie-shelf-tile', vertical: true, width: 84, style: 'spacing: 3px;' });

            const thumbHost = new St.Widget({ layout_manager: new Clutter.FixedLayout(), width: 62, height: 62, x_align: Clutter.ActorAlign.CENTER });
            const openBtn = new St.Button({
                style_class: 'cutie-shelf-thumb',
                width: 62,
                height: 62,
                reactive: true,
                can_focus: true,
                accessible_name: `${item.is_app ? 'Launch' : 'Open'} ${item.name || 'item'}`,
            });
            this._populateShelfThumb(item, openBtn);
            openBtn.connect('clicked', () => this._callbacks.onCommand?.('shelf.open', { path: item.path }));
            thumbHost.add_child(openBtn);

            const delBtn = new St.Button({
                style_class: 'cutie-shelf-del',
                width: 18,
                height: 18,
                reactive: true,
                can_focus: true,
                accessible_name: `Remove ${item.name || 'item'}`,
            });
            delBtn.set_child(this._icon('close', 10, 'cutie-icon', 'default'));
            delBtn.set_position(46, -2);
            delBtn.connect('clicked', () => this._callbacks.onCommand?.('shelf.remove', { path: item.path }));
            thumbHost.add_child(delBtn);

            const nameLbl = new St.Label({
                style_class: 'cutie-shelf-name',
                text: shortText(item.name || '', 13),
                x_align: Clutter.ActorAlign.CENTER,
            });
            const extLbl = new St.Label({
                style_class: 'cutie-shelf-ext',
                text: item.is_dir ? 'DIR' : (item.is_app ? 'APP' : (item.ext ? String(item.ext).toUpperCase() : 'FILE')),
                x_align: Clutter.ActorAlign.CENTER,
            });
            tile.add_child(thumbHost);
            tile.add_child(nameLbl);
            tile.add_child(extLbl);
            rowBox.add_child(tile);
        }

        const showCard = pdActive || Boolean(pdStatus);
        this._dropCard.visible = showCard;
        if (showCard) {
            const hasQr = Array.isArray(this._state.phonedrop_qr_rows) && this._state.phonedrop_qr_rows.length > 0;
            this._dropQr.visible = pdActive && hasQr;
            this._dropQr.queue_repaint();
            const askId = Number(this._state.phonedrop_ask_id ?? 0);
            if (askId > 0) {
                this._dropTitleLbl.text = this._state.phonedrop_ask_title || 'Phone wants to send files';
                this._dropDetailLbl.text = this._state.phonedrop_ask_detail || '';
                this._dropMetaLbl.text = this._state.phonedrop_ask_size || '';
                this._dropDeclineBtn.visible = true;
                this._dropAcceptBtn.visible = true;
                this._dropStopBtn.visible = false;
            } else {
                this._dropTitleLbl.text = pdActive ? 'Send files from your phone' : 'Phone Drop unavailable';
                this._dropDetailLbl.text = pdStatus || 'Scan with your phone on the same Wi-Fi';
                this._dropMetaLbl.text = pdActive ? (this._state.phonedrop_url || '') : '';
                this._dropDeclineBtn.visible = false;
                this._dropAcceptBtn.visible = false;
                this._dropStopBtn.visible = pdActive;
            }
        }
    }

    _syncTasks() {
        const done = this._state.tasks_done_today ?? 0;
        const total = this._state.tasks_total_today ?? 0;
        this._tasksFooterLbl.text = `${done}/${total} done today`;
        this._tasksRing.queue_repaint();

        this._tasksList.destroy_all_children();
        const items = Array.isArray(this._state.tasks_items) ? this._state.tasks_items : [];
        if (items.length === 0) {
            const empty = new St.BoxLayout({ vertical: true, x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER, style: 'padding-top: 24px; spacing: 4px;' });
            const ic = this._icon('list-checks', 24, 'cutie-icon-dim');
            ic.x_align = Clutter.ActorAlign.CENTER;
            empty.add_child(ic);
            empty.add_child(new St.Label({ style_class: 'cutie-ts-body', text: 'Nothing on your list', x_align: Clutter.ActorAlign.CENTER }));
            empty.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: 'Done tasks clear at the end of the day', x_align: Clutter.ActorAlign.CENTER }));
            this._tasksList.add_child(empty);
            return;
        }
        for (const item of items) {
            const row = new St.BoxLayout({ style_class: 'cutie-task-row', vertical: false, x_expand: true });
            const chk = new St.Button({ reactive: true, can_focus: true, y_align: Clutter.ActorAlign.CENTER, accessible_name: item.done ? 'Mark undone' : 'Mark done' });
            chk.set_child(this._icon(
                item.done ? 'check-circle' : 'circle',
                16,
                item.done ? 'cutie-icon-accent' : 'cutie-icon-dim',
                item.done ? 'accent' : null
            ));
            chk.connect('clicked', () => this._callbacks.onCommand?.('task.toggle', { id: item.id }));
            const lbl = new St.Label({
                style_class: item.done ? 'cutie-task-done' : 'cutie-ts-body',
                text: shortText(item.text || '', 56),
                x_expand: true,
                y_align: Clutter.ActorAlign.CENTER,
            });
            const del = new St.Button({ style_class: 'cutie-hdr-icon-btn', reactive: true, can_focus: true, accessible_name: 'Delete task' });
            del.set_child(this._icon('close', 13, 'cutie-icon-dim'));
            del.connect('clicked', () => this._callbacks.onCommand?.('task.remove', { id: item.id }));
            row.add_child(chk);
            row.add_child(lbl);
            row.add_child(del);
            this._tasksList.add_child(row);
        }
    }

    _syncFocus() {
        const phase = this._state.focus_phase || 'Focus';
        const isBreak = phase.toLowerCase().includes('break');
        const running = Boolean(this._state.focus_running);
        this._focusCountdown.text = this._state.focus_text || '25:00';
        this._focusEndLbl.text = running ? (this._state.focus_end_text || '') : (this._state.focus_active ? 'Paused' : phase);
        this._focusRing.queue_repaint();

        for (const [match, btn] of this._phaseBtns.entries()) {
            if (match === phase)
                btn.add_style_class_name('active');
            else
                btn.remove_style_class_name('active');
        }

        this._focusToggleBtn.style_class = `cutie-pill ${isBreak ? 'green' : 'orange'}`;
        const toggleUsesLightGlyph = this._prefs.theme === 'oyen'
            || (this._prefs.theme === 'diorama' && this._state.diorama_is_day !== false);
        this._focusToggleIcon = this._icon(
            running ? 'pause' : 'play',
            14,
            toggleUsesLightGlyph ? 'cutie-icon' : 'cutie-icon-dark',
            toggleUsesLightGlyph ? 'default' : 'dark'
        );
        const inner = this._focusToggleBtn.get_child();
        inner.remove_all_children();
        inner.add_child(this._focusToggleIcon);
        this._focusToggleLbl.text = running ? 'Pause' : (this._state.focus_active ? 'Resume' : 'Start');
        inner.add_child(this._focusToggleLbl);

        const sessions = Number(this._state.focus_sessions_today ?? 0);
        this._focusStatsLbl.text = `${sessions} session${sessions === 1 ? '' : 's'} today`;

        this._cycleDotsBox.destroy_all_children();
        const every = Math.max(1, Math.min(8, Number(this._state.focus_long_every ?? 4)));
        const done = Number(this._state.focus_cycle_done ?? 0);
        for (let i = 0; i < every; i++) {
            this._cycleDotsBox.add_child(new St.Widget({
                style_class: i < done ? 'cutie-cycle-dot done' : 'cutie-cycle-dot',
            }));
        }
    }

    _sysSeriesFor(modId) {
        const look = this._look();
        switch (modId) {
            case 'gpu':
                return {
                    vals: Array.isArray(this._state.sys_gpu_history) ? this._state.sys_gpu_history : [],
                    maxVal: 1.0,
                    color: look.blue,
                };
            case 'memory':
                return {
                    vals: Array.isArray(this._state.sys_mem_history) ? this._state.sys_mem_history : [],
                    maxVal: 1.0,
                    color: look.purple,
                };
            case 'disk': {
                const vals = Array.isArray(this._state.sys_disk_history) ? this._state.sys_disk_history : [];
                return { vals, maxVal: Math.max(1024 * 1024, ...vals), color: look.blue };
            }
            case 'network': {
                const vals = Array.isArray(this._state.sys_net_history) ? this._state.sys_net_history : [];
                return { vals, maxVal: Math.max(64 * 1024, ...vals), color: look.blue };
            }
            case 'battery': {
                const pct = Math.max(0, Math.min(1, Number(this._state.power_pct ?? 0) / 100));
                return { vals: [pct, pct], maxVal: 1.0, color: pct <= 0.2 ? look.red : look.green };
            }
            case 'audio': {
                const vol = this._state.audio_muted ? 0 : Math.min(1, Number(this._state.audio_volume_pct ?? 0) / 100);
                return { vals: [vol, vol], maxVal: 1.0, color: look.orange };
            }
            default:
                return {
                    vals: Array.isArray(this._state.sys_cpu_history) ? this._state.sys_cpu_history : [],
                    maxVal: 1.0,
                    color: look.blue,
                };
        }
    }

    _syncSystem() {
        const cpuText = this._state.sys_cpu_text || '--';
        const gpuText = this._state.sys_gpu_available ? `${Math.round(Number(this._state.sys_gpu_pct ?? 0) * 100)}%` : 'N/A';
        const memPct = this._state.sys_mem_pct ? `${Math.round(Number(this._state.sys_mem_pct) * 100)}%` : '--';
        const diskText = `${Math.round(Number(this._state.sys_disk_pct ?? 0) * 100)}%`;
        const netText = this._state.sys_net_text || '0 B/s';
        const batText = this._state.power_has_battery ? `${this._state.power_pct ?? 0}%` : 'AC';
        const audText = this._state.audio_available
            ? (this._state.audio_muted ? 'Muted' : `${this._state.audio_volume_pct ?? 0}%`)
            : 'N/A';

        const vals = {
            cpu: cpuText,
            gpu: gpuText,
            memory: memPct,
            disk: diskText,
            network: netText,
            battery: batText,
            audio: audText,
        };
        for (const [id, entry] of this._sysChips.entries()) {
            entry.val.text = vals[id] ?? '--';
            if (id === this._sysModule)
                entry.btn.add_style_class_name('active');
            else
                entry.btn.remove_style_class_name('active');
            entry.spark.queue_repaint();
        }

        this._sysChart.queue_repaint();

        const titles = {
            cpu: 'CPU USAGE',
            gpu: 'GPU USAGE',
            memory: 'MEMORY USAGE',
            disk: 'DISK THROUGHPUT',
            network: 'NETWORK THROUGHPUT',
            battery: 'BATTERY LEVEL',
            audio: 'AUDIO OUTPUT',
        };
        this._sysHistTitle.text = titles[this._sysModule] || 'USAGE';
        this._sysLeftTitle.text = this._sysModule.toUpperCase();

        const modPrimary = {
            cpu: cpuText,
            gpu: gpuText,
            memory: memPct,
            disk: `${Math.round(Number(this._state.sys_disk_pct ?? 0) * 100)}%`,
            network: netText,
            battery: batText,
            audio: audText,
        };
        this._sysPrimaryLbl.text = modPrimary[this._sysModule] || '--';

        const modDetail = {
            cpu: `${this._state.sys_cpu_cores ?? 0} threads${this._state.sys_cpu_temp_c > 0 ? ` | ${Math.round(this._state.sys_cpu_temp_c)}°C` : ''}`,
            gpu: this._state.sys_gpu_available ? (this._state.sys_gpu_name || 'GPU active') : 'No GPU telemetry found',
            memory: this._state.sys_mem_text || 'RAM usage',
            disk: this._state.sys_disk_text || 'Root disk',
            network: `Down ${this._state.sys_net_rx_text || '0 B/s'}\nUp ${this._state.sys_net_tx_text || '0 B/s'}`,
            battery: this._state.power_has_battery ? (this._state.power_status || 'Battery') : 'Desktop (AC power)',
            audio: 'Per-game FPS capture is not available on Wayland yet.',
        };
        this._sysDetailLbl.text = modDetail[this._sysModule] || '';
        this._sysUptimeLbl.text = this._state.sys_uptime_text ? `Uptime ${this._state.sys_uptime_text}` : 'Sampling on demand';

        const bt = Array.isArray(this._state.bt_devices) ? this._state.bt_devices : [];
        this._sysBtLbl.text = this._state.bt_available
            ? (bt.length > 0 ? `BT: ${bt.join(', ')}` : 'BT: none connected')
            : 'BT: unavailable';

        const rows = [
            ['CPU', cpuText],
            ['CPU temp', this._state.sys_cpu_temp_c > 0 ? `${Math.round(this._state.sys_cpu_temp_c)}°C` : '--'],
            ['GPU', gpuText],
            ['GPU temp', this._state.sys_gpu_temp_c > 0 ? `${Math.round(this._state.sys_gpu_temp_c)}°C` : '--'],
            ['VRAM', this._state.sys_gpu_vram_text || '--'],
            ['Cached', this._state.sys_mem_cached_text || '--'],
            ['Swap', this._state.sys_mem_swap_text || '--'],
        ];
        if (this._sysModule === 'network') {
            rows.splice(0, rows.length,
                ['Download', this._state.sys_net_rx_text || '--'],
                ['Upload', this._state.sys_net_tx_text || '--'],
                ['Total', netText],
                ['CPU', cpuText],
                ['Memory', memPct],
            );
        } else if (this._sysModule === 'disk') {
            rows.splice(0, rows.length,
                ['Throughput', this._state.sys_disk_rw_text || '--'],
                ['Root used', `${Math.round(Number(this._state.sys_disk_pct ?? 0) * 100)}%`],
                ['Disk', this._state.sys_disk_text || '--'],
                ['Memory', memPct],
                ['CPU', cpuText],
            );
        }
        this._sysTable.destroy_all_children();
        for (const [k, v] of rows) {
            const line = new St.BoxLayout({ vertical: false, x_expand: true });
            line.add_child(new St.Label({ style_class: 'cutie-ts-caption', text: k, x_expand: true }));
            line.add_child(new St.Label({ style_class: 'cutie-sys-tbl-val', text: v }));
            this._sysTable.add_child(line);
        }
    }

    _syncClipboard() {
        const items = this._clipboardItems;
        this._clipEmpty.visible = items.length === 0;
        this._clipScroll.visible = items.length > 0;
        this._clipStatusLbl.text = this._clipboardCopied
            ? 'Copied to clipboard'
            : `${items.length} item${items.length === 1 ? '' : 's'}`;

        this._clipList.destroy_all_children();
        for (let i = 0; i < items.length; i++) {
            const clip = items[i];
            const oneLine = clip.replace(/\s+/g, ' ').trim();
            const row = new St.BoxLayout({ style_class: 'cutie-clip-row', vertical: false, x_expand: true });
            const copyBtn = new St.Button({
                style_class: 'cutie-clip-btn',
                reactive: true,
                can_focus: true,
                x_expand: true,
                accessible_name: 'Copy item back to clipboard',
            });
            const btnInner = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 8px;' });
            btnInner.add_child(new St.Label({
                style_class: 'cutie-ts-body',
                text: shortText(oneLine, 60),
                x_expand: true,
                y_align: Clutter.ActorAlign.CENTER,
            }));
            btnInner.add_child(new St.Label({
                style_class: 'cutie-ts-caption',
                text: `${clip.length}`,
                y_align: Clutter.ActorAlign.CENTER,
            }));
            copyBtn.set_child(btnInner);
            copyBtn.connect('clicked', () => {
                try {
                    St.Clipboard.get_default().set_text(St.ClipboardType.CLIPBOARD, clip);
                    this._clipboardCopied = true;
                    if (this._clipboardCopiedTimerId !== 0)
                        GLib.source_remove(this._clipboardCopiedTimerId);
                    this._clipboardCopiedTimerId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 1400, () => {
                        this._clipboardCopiedTimerId = 0;
                        this._clipboardCopied = false;
                        this._syncClipboard();
                        return GLib.SOURCE_REMOVE;
                    });
                    this._syncClipboard();
                } catch (err) {
                    console.warn(`Cutie: failed to copy clipboard item: ${err.message}`);
                }
            });

            const delBtn = new St.Button({
                style_class: 'cutie-hdr-icon-btn',
                reactive: true,
                can_focus: true,
                accessible_name: 'Remove clipboard item',
                y_align: Clutter.ActorAlign.CENTER,
            });
            delBtn.set_child(this._icon('close', 12, 'cutie-icon-dim'));
            delBtn.connect('clicked', () => {
                this._clipboardItems.splice(i, 1);
                this._syncClipboard();
            });

            row.add_child(copyBtn);
            row.add_child(delBtn);
            this._clipList.add_child(row);
        }
    }

    _syncAddons() {
        this._addonsList.destroy_all_children();
        const lyricsOn = this._state.lyrics !== false;
        const clipOn = Boolean(this._prefs.clipboardHistory);
        const healthOn = Boolean(this._prefs.showHealthTab);
        const defs = [
            { label: 'AI Usage (Codex, Claude, OpenCode, Gemini…)', on: Boolean(this._prefs.showAiTab), toggle: () => { this._prefs.showAiTab = !this._prefs.showAiTab; if (this._prefs.showAiTab) this._callbacks.onCommand?.('usage.refresh', {}); this._syncAll(); } },
            { label: 'Health (local Wi-Fi /steps sync server)', on: healthOn, toggle: () => { this._prefs.showHealthTab = !healthOn; this._callbacks.onCommand?.(healthOn ? 'health.disable' : 'health.enable', {}); this._syncAll(); } },
            { label: 'Meeting notes (parecord + local Whisper / API)', on: Boolean(this._prefs.showNotesTab), toggle: () => { this._prefs.showNotesTab = !this._prefs.showNotesTab; this._syncAll(); } },
            { label: 'Script reader (spd-say read-aloud)', on: Boolean(this._prefs.showScriptTab), toggle: () => { this._prefs.showScriptTab = !this._prefs.showScriptTab; this._syncAll(); } },
            { label: 'Downloads (yt-dlp quality picker)', on: Boolean(this._prefs.showDownloadsTab), toggle: () => { this._prefs.showDownloadsTab = !this._prefs.showDownloadsTab; this._syncAll(); } },
            { label: 'Clipboard history (opt-in, memory only)', on: clipOn, toggle: () => this._callbacks.onPrefChanged?.('clipboard-history', !clipOn) },
            { label: 'System monitor (CPU, GPU, RAM, Disk, Network)', on: this._isTabVisible('system'), toggle: () => this._callbacks.onPrefChanged?.('show-system-tab', !this._isTabVisible('system')) },
            { label: 'Shelf & Phone Drop QR', on: this._isTabVisible('shelf'), toggle: () => this._callbacks.onPrefChanged?.('show-shelf-tab', !this._isTabVisible('shelf')) },
            { label: 'Caffeine tracker', on: this._isTabVisible('caffeine'), toggle: () => this._callbacks.onPrefChanged?.('show-caffeine-tab', !this._isTabVisible('caffeine')) },
            { label: 'Synced lyrics & YouTube captions', on: lyricsOn, toggle: () => this._callbacks.onCommand?.('settings.update', { lyrics: !lyricsOn }) },
        ];
        for (const d of defs) {
            const line = new St.BoxLayout({ style_class: 'cutie-settings-row', vertical: false, x_expand: true });
            line.add_child(new St.Label({ style_class: 'cutie-ts-body', text: d.label, x_expand: true, y_align: Clutter.ActorAlign.CENTER }));
            line.add_child(makeSwitch(d.on, d.toggle));
            this._addonsList.add_child(line);
        }
    }

    _syncCaffeine() {
        const mg = Math.round(Number(this._state.caffeine_in_body_mg ?? 0));
        this._cafMgLbl.text = `${mg} mg`;
        this._cafSubLbl.text = `${this._state.caffeine_count ?? 0} drink(s) logged`;
        this._cafChart.queue_repaint();
    }

    _syncSettings() {
        for (const [id, btn] of this._themeBtns.entries()) {
            if (this._prefs.theme === id)
                btn.add_style_class_name('active');
            else
                btn.remove_style_class_name('active');
        }
        const eyesLabel = this._prefs.theme === 'oyen' ? 'Oyen' : 'Eyes';
        for (const [id, btn] of this._idleBtns.entries()) {
            if (id === 'eyes')
                btn.set_label(eyesLabel);
            if (this._prefs.idleStyle === id)
                btn.add_style_class_name('active');
            else
                btn.remove_style_class_name('active');
        }

        const makeSwitchRow = (label, on, onToggle) => {
            const line = new St.BoxLayout({ style_class: 'cutie-settings-row', vertical: false, x_expand: true });
            line.add_child(new St.Label({
                style_class: 'cutie-ts-body',
                text: label,
                x_expand: true,
                y_align: Clutter.ActorAlign.CENTER,
            }));
            line.add_child(makeSwitch(on, onToggle));
            return line;
        };

        this._settingsLeftCol.destroy_all_children();
        const lyricsOn = this._state.lyrics !== false;
        const pronOn = this._state.lyrics_pronunciation !== false;
        const soundsOn = this._state.sounds !== false;
        this._settingsLeftCol.add_child(makeSwitchRow('Synced lyrics', lyricsOn, () => {
            this._callbacks.onCommand?.('settings.update', { lyrics: !lyricsOn });
        }));
        this._settingsLeftCol.add_child(makeSwitchRow('Lyrics pronunciation', pronOn, () => {
            this._callbacks.onCommand?.('settings.update', { lyrics_pronunciation: !pronOn });
        }));
        this._settingsLeftCol.add_child(makeSwitchRow('Sounds', soundsOn, () => {
            this._callbacks.onCommand?.('settings.update', { sounds: !soundsOn });
        }));

        this._settingsRightCol.destroy_all_children();

        // Row 1: Version + inline Check now
        const verRow = new St.BoxLayout({ style_class: 'cutie-settings-row', vertical: false, x_expand: true });
        const verLblBox = new St.BoxLayout({ vertical: false, x_expand: true, style: 'spacing: 5px;', y_align: Clutter.ActorAlign.CENTER });
        verLblBox.add_child(new St.Label({ style_class: 'cutie-ts-body', text: 'Version', y_align: Clutter.ActorAlign.CENTER }));
        verLblBox.add_child(new St.Label({ style_class: 'cutie-ts-dim', text: this._state.app_version || '0.2.34', y_align: Clutter.ActorAlign.CENTER }));
        verRow.add_child(verLblBox);
        if (this._state.update_available && this._state.update_version) {
            const updBtn = new St.Button({
                style_class: 'cutie-pill small blue',
                label: `Update v${this._state.update_version}`,
                reactive: true,
                can_focus: true,
                y_align: Clutter.ActorAlign.CENTER,
            });
            updBtn.connect('clicked', () => {
                this._callbacks.onCommand?.('settings.open_update', {});
            });
            verRow.add_child(updBtn);
        } else if (this._updateChecking) {
            verRow.add_child(new St.Label({
                style_class: 'cutie-ts-footnote',
                text: 'Checking...',
                y_align: Clutter.ActorAlign.CENTER,
            }));
        } else if (this._updateCheckText) {
            verRow.add_child(new St.Label({
                style_class: 'cutie-inline-status',
                text: this._updateCheckText,
                y_align: Clutter.ActorAlign.CENTER,
            }));
        } else {
            const checkBtn = new St.Button({
                style_class: 'cutie-inline-btn',
                label: 'Check now',
                reactive: true,
                can_focus: true,
                y_align: Clutter.ActorAlign.CENTER,
            });
            checkBtn.connect('clicked', () => {
                this._updateChecking = true;
                this._syncSettings();
                this._callbacks.onCommand?.('settings.check_update', {}, (ok, _code, msg) => {
                    this._updateChecking = false;
                    this._updateCheckText = ok ? (msg || 'Up to date') : (msg || 'Check failed');
                    if (this._pages.has('settings'))
                        this._syncSettings();
                });
            });
            verRow.add_child(checkBtn);
        }
        this._settingsRightCol.add_child(verRow);

        // Row 2: In full-screen apps picker
        const fsRow = new St.BoxLayout({ style_class: 'cutie-settings-row', vertical: false, x_expand: true });
        fsRow.add_child(new St.Label({
            style_class: 'cutie-ts-body',
            text: 'In full-screen apps',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        }));
        const fsTrack = new St.BoxLayout({ style_class: 'cutie-seg-track compact', vertical: false, y_align: Clutter.ActorAlign.CENTER });
        const hideFs = this._prefs.hideInFullscreen !== false;
        for (const opt of [
            { hide: true, label: 'Hide' },
            { hide: false, label: 'Stay on top' },
        ]) {
            const btn = new St.Button({
                style_class: hideFs === opt.hide ? 'cutie-seg-btn compact active' : 'cutie-seg-btn compact',
                label: opt.label,
                reactive: true,
                can_focus: true,
            });
            btn.connect('clicked', () => {
                this._callbacks.onPrefChanged?.('hide-in-fullscreen', opt.hide);
                this._callbacks.onCommand?.('settings.update', { hide_in_fullscreen: opt.hide });
            });
            fsTrack.add_child(btn);
        }
        fsRow.add_child(fsTrack);
        this._settingsRightCol.add_child(fsRow);

        // Row 3: Start at login
        const autostartOn = Boolean(this._state.autostart);
        this._settingsRightCol.add_child(makeSwitchRow('Start at login', autostartOn, () => {
            this._callbacks.onCommand?.('settings.set_autostart', { enabled: !autostartOn });
        }));

        // Tabs row chips: ONLY the 7 core tabs so every pill fits cleanly with full names.
        // Optional add-ons (AI, Health, Notes, Script, Downloads, Clipboard) live on Add-ons.
        this._settingsTabsRow.destroy_all_children();
        const showChipNames = this._expandedWidth() >= 580;
        for (const tab of TABS) {
            if (!CORE_SETTINGS_TABS.has(tab.id))
                continue;
            const on = this._isTabVisible(tab.id);
            const chip = new St.Button({
                style_class: on ? 'cutie-tab-chip on' : 'cutie-tab-chip off',
                reactive: true,
                can_focus: true,
                accessible_name: `${tab.label} tab ${on ? 'shown' : 'hidden'}`,
                y_align: Clutter.ActorAlign.CENTER,
            });
            const inner = new St.BoxLayout({ vertical: false, style: 'spacing: 4px;', y_align: Clutter.ActorAlign.CENTER });
            const ic = this._icon(tab.icon, 13, on ? 'cutie-icon' : 'cutie-icon-dim');
            ic.y_align = Clutter.ActorAlign.CENTER;
            inner.add_child(ic);
            if (showChipNames) {
                inner.add_child(new St.Label({
                    style_class: on ? 'cutie-tab-chip-lbl' : 'cutie-tab-chip-lbl off',
                    text: tab.label,
                    y_align: Clutter.ActorAlign.CENTER,
                }));
            }
            chip.set_child(inner);
            chip.connect('clicked', () => {
                const nextVis = !on;
                this._callbacks.onPrefChanged?.(TAB_SCHEMA_KEY[tab.id], nextVis);
                this._callbacks.onCommand?.('settings.update', {
                    hidden_tabs: this._hiddenTabsForBackend(tab.id, nextVis),
                });
            });
            this._settingsTabsRow.add_child(chip);
        }

        const advInner = this._advancedBtn.get_child();
        const newOpenIc = this._icon('open', 15, 'cutie-icon-dim');
        newOpenIc.y_align = Clutter.ActorAlign.CENTER;
        advInner.replace_child(this._advancedIcon, newOpenIc);
        this._advancedIcon = newOpenIc;
    }

    _onHoverChanged() {
        if (!this._expanded && !this._prefs.reducedMotion)
            this._updateMotionTarget(false);
        if (this.hover) {
            this._cancelClose();
            if (!this._expanded && this._openTimeoutId === 0) {
                this._openTimeoutId = GLib.timeout_add(
                    GLib.PRIORITY_DEFAULT,
                    this._prefs.hoverOpenDelayMs,
                    () => {
                        this._openTimeoutId = 0;
                        this._setExpanded(true);
                        return GLib.SOURCE_REMOVE;
                    }
                );
            }
        } else {
            this._cancelOpen();
            if (this._expanded && !this._pinned && this._closeTimeoutId === 0) {
                this._closeTimeoutId = GLib.timeout_add(
                    GLib.PRIORITY_DEFAULT,
                    this._prefs.collapseDelayMs,
                    () => {
                        this._closeTimeoutId = 0;
                        if (!this._pinned && !this.hover)
                            this._setExpanded(false);
                        return GLib.SOURCE_REMOVE;
                    }
                );
            }
        }
    }

    _setExpanded(expanded) {
        if (this._expanded === expanded)
            return;
        const fromKind = this._expanded ? 'expanded' : 'collapsed';
        if (expanded)
            this._cancelHud();
        this._expanded = expanded;
        this._updateMotionTarget(true, fromKind);
        this._syncTimers();
        this._callbacks.onExpandedChanged?.(expanded);
        if (expanded && this._activePage === 'system')
            this._callbacks.onCommand?.('system.refresh', {});
        else if (expanded && this._activePage === 'ai' && !this._state.usage_updated_at && !this._state.usage_busy && !this._aiAutoRequested) {
            this._aiAutoRequested = true;
            this._callbacks.onCommand?.('usage.refresh', {});
        }
    }

    // Active timers run ONLY when needed (equalizer while music plays collapsed,
    // System sampler every 2s only while System tab is open, eye blink only in Eyes/Oyen idle).
    _syncTimers() {
        const wantEq = !this._expanded && this._status === 'ready' && Boolean(this._state.media_playing) && this._state.show_media_activity !== false && !this._prefs.reducedMotion && !this._state.session_locked;
        if (wantEq && this._eqTimerId === 0) {
            this._eqTimerId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 40, () => {
                this._eqCanvas.queue_repaint();
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!wantEq && this._eqTimerId !== 0) {
            GLib.source_remove(this._eqTimerId);
            this._eqTimerId = 0;
        }

        const wantSys = this._expanded && this._activePage === 'system' && this._status === 'ready' && !this._state.session_locked;
        if (wantSys && this._sysTimerId === 0) {
            this._sysTimerId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 2, () => {
                this._callbacks.onCommand?.('system.refresh', {});
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!wantSys && this._sysTimerId !== 0) {
            GLib.source_remove(this._sysTimerId);
            this._sysTimerId = 0;
        }

        const wantBlink = !this._expanded && this._status === 'ready' && !this._state.focus_running && !this._state.media_playing && (this._prefs.idleStyle === 'eyes' || this._prefs.theme === 'oyen') && !this._state.session_locked;
        if (wantBlink && this._blinkTimerId === 0) {
            this._blinkTimerId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 4, () => {
                this._blinking = true;
                this._idleCanvas.queue_repaint();
                if (this._blinkEndTimerId !== 0)
                    GLib.source_remove(this._blinkEndTimerId);
                this._blinkEndTimerId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 140, () => {
                    this._blinkEndTimerId = 0;
                    this._blinking = false;
                    if (this._idleCanvas)
                        this._idleCanvas.queue_repaint();
                    return GLib.SOURCE_REMOVE;
                });
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!wantBlink && this._blinkTimerId !== 0) {
            GLib.source_remove(this._blinkTimerId);
            this._blinkTimerId = 0;
            if (this._blinkEndTimerId !== 0) {
                GLib.source_remove(this._blinkEndTimerId);
                this._blinkEndTimerId = 0;
            }
            this._blinking = false;
        }
    }

    _cancelOpen() {
        if (this._openTimeoutId !== 0) {
            GLib.source_remove(this._openTimeoutId);
            this._openTimeoutId = 0;
        }
    }

    _cancelClose() {
        if (this._closeTimeoutId !== 0) {
            GLib.source_remove(this._closeTimeoutId);
            this._closeTimeoutId = 0;
        }
    }

    _cleanup() {
        this._destroyed = true;
        this._stopAnimLoop();
        if (this._animTimeline && this._animFrameId !== 0) {
            this._animTimeline.disconnect(this._animFrameId);
            this._animFrameId = 0;
        }
        this._animTimeline = null;
        this._cancelOpen();
        this._cancelClose();
        this._cancelHud();
        if (this._eqTimerId !== 0) {
            GLib.source_remove(this._eqTimerId);
            this._eqTimerId = 0;
        }
        if (this._sysTimerId !== 0) {
            GLib.source_remove(this._sysTimerId);
            this._sysTimerId = 0;
        }
        if (this._clipboardCopiedTimerId !== 0) {
            GLib.source_remove(this._clipboardCopiedTimerId);
            this._clipboardCopiedTimerId = 0;
        }
        if (this._blinkTimerId !== 0) {
            GLib.source_remove(this._blinkTimerId);
            this._blinkTimerId = 0;
        }
        if (this._blinkEndTimerId !== 0) {
            GLib.source_remove(this._blinkEndTimerId);
            this._blinkEndTimerId = 0;
        }
        for (const [obj, id] of this._signals)
            obj.disconnect(id);
        this._signals = [];
    }
});
