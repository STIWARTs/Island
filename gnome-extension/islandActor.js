// Cutie island actor for GNOME Shell 50 (St / Clutter).
// Thin presentation layer: all authoritative state lives in the Rust backend
// and arrives asynchronously over session D-Bus.

import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

const COLLAPSED_WIDTH = 176;
const COLLAPSED_HEIGHT = 32;
const EXPANDED_WIDTH = 560;
const EXPANDED_HEIGHT = 280;
const ANIM_MS = 180;

const TABS = [
    { id: 'clock', label: 'Clock' },
    { id: 'focus', label: 'Focus' },
    { id: 'tasks', label: 'Tasks' },
    { id: 'music', label: 'Music' },
    { id: 'system', label: 'System' },
    { id: 'shelf', label: 'Shelf' },
];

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

export const IslandActor = GObject.registerClass(
class CutieIslandActor extends St.BoxLayout {
    _init(callbacks) {
        super._init({
            style_class: 'cutie-island',
            vertical: true,
            reactive: true,
            can_focus: true,
            track_hover: true,
            accessible_name: 'Cutie Dynamic Island',
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.START,
        });

        this._callbacks = callbacks ?? {};
        this._expanded = false;
        this._pinned = false;
        this._status = 'offline';
        this._statusMessage = 'Cutie backend is not running';
        this._activePage = 'clock';
        this._state = {};
        this._capabilities = {};
        this._anchorCenterX = 0;
        this._anchorTopY = 0;
        this._collapsedHeight = COLLAPSED_HEIGHT;
        this._hoverOpenDelayMs = 250;
        this._collapseDelayMs = 300;
        this._reducedMotion = false;
        this._theme = 'classic';
        this._showSystemTab = true;
        this._showShelfTab = true;
        this._openTimeoutId = 0;
        this._closeTimeoutId = 0;
        this._hoverSignalId = 0;
        this._buttonPressSignalId = 0;
        this._keyPressSignalId = 0;
        this._destroySignalId = 0;
        this._tabButtons = new Map();
        this._pages = new Map();

        this.set_size(COLLAPSED_WIDTH, this._collapsedHeight);

        this._buildCollapsed();
        this._buildExpanded();
        this._syncView();

        this._hoverSignalId = this.connect('notify::hover', () => this._onHoverChanged());
        this._buttonPressSignalId = this.connect('button-press-event', (_actor, event) => {
            if (event.get_button() !== Clutter.BUTTON_PRIMARY)
                return Clutter.EVENT_PROPAGATE;
            if (!this._expanded) {
                this._cancelOpen();
                this._cancelClose();
                this._pinned = true;
                this._setExpanded(true);
                this.grab_key_focus();
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        });
        this._keyPressSignalId = this.connect('key-press-event', (_actor, event) => {
            if (this._expanded && event.get_key_symbol() === Clutter.KEY_Escape) {
                this._pinned = false;
                this._setExpanded(false);
                return Clutter.EVENT_STOP;
            }
            return Clutter.EVENT_PROPAGATE;
        });
        this._destroySignalId = this.connect('destroy', () => this._cleanup());
    }

    _buildCollapsed() {
        this._collapsedBox = new St.BoxLayout({
            style_class: 'cutie-collapsed-row',
            vertical: false,
            reactive: false,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.CENTER,
            y_expand: true,
        });

        this._statusDot = new St.Widget({
            style_class: 'cutie-status-dot offline',
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._collapsedLabel = new St.Label({
            style_class: 'cutie-collapsed-text',
            text: 'Cutie',
            reactive: false,
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._collapsedBox.add_child(this._statusDot);
        this._collapsedBox.add_child(this._collapsedLabel);
        this.add_child(this._collapsedBox);
    }

    _buildExpanded() {
        this._expandedBox = new St.BoxLayout({
            style_class: 'cutie-expanded-content',
            vertical: true,
            x_expand: true,
            y_expand: true,
            visible: false,
        });

        const header = new St.BoxLayout({
            style_class: 'cutie-header',
            vertical: false,
            x_expand: true,
        });

        const tabRow = new St.BoxLayout({
            style_class: 'cutie-tab-row',
            vertical: false,
            x_expand: true,
        });

        for (const tab of TABS) {
            const btn = new St.Button({
                style_class: 'cutie-tab',
                label: tab.label,
                reactive: true,
                can_focus: true,
            });
            btn.connect('clicked', () => this._selectPage(tab.id));
            this._tabButtons.set(tab.id, btn);
            tabRow.add_child(btn);
        }

        this._headerStatus = new St.Label({
            style_class: 'cutie-subtitle',
            text: 'offline',
            y_align: Clutter.ActorAlign.CENTER,
        });

        const closeBtn = new St.Button({
            style_class: 'cutie-btn small',
            label: 'Close',
            accessible_name: 'Close Cutie island',
            reactive: true,
            can_focus: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        closeBtn.connect('clicked', () => {
            this._pinned = false;
            this._setExpanded(false);
        });

        header.add_child(tabRow);
        header.add_child(this._headerStatus);
        header.add_child(closeBtn);
        this._expandedBox.add_child(header);

        this._offlineBox = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
        });
        this._hintTitle = new St.Label({
            style_class: 'cutie-body-text',
            text: 'Cutie Linux backend is not connected.',
        });
        this._hintCmd = new St.Label({
            style_class: 'cutie-mono',
            text: 'Start backend: poni',
        });
        this._offlineBox.add_child(this._hintTitle);
        this._offlineBox.add_child(this._hintCmd);
        this._expandedBox.add_child(this._offlineBox);

        this._pageHost = new St.BoxLayout({
            vertical: true,
            x_expand: true,
            y_expand: true,
            clip_to_allocation: true,
            visible: false,
        });
        this._expandedBox.add_child(this._pageHost);

        this._buildClockPage();
        this._buildFocusPage();
        this._buildTasksPage();
        this._buildMusicPage();
        this._buildSystemPage();
        this._buildShelfPage();

        this.add_child(this._expandedBox);
    }

    _buildClockPage() {
        const box = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
            y_expand: true,
        });
        this._clockDisplay = new St.Label({
            style_class: 'cutie-display',
            text: '--:--',
        });
        this._dateDisplay = new St.Label({
            style_class: 'cutie-subtitle',
            text: '',
        });
        this._clockSummary = new St.Label({
            style_class: 'cutie-body-text',
            text: '',
        });
        box.add_child(this._clockDisplay);
        box.add_child(this._dateDisplay);
        box.add_child(this._clockSummary);
        this._pages.set('clock', box);
        this._pageHost.add_child(box);
    }

    _buildFocusPage() {
        const box = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
            y_expand: true,
        });
        this._focusPhase = new St.Label({
            style_class: 'cutie-subtitle',
            text: 'Focus',
        });
        this._focusTimer = new St.Label({
            style_class: 'cutie-display',
            text: '25:00',
        });
        this._focusSessions = new St.Label({
            style_class: 'cutie-subtitle',
            text: 'Completed today: 0',
        });
        const controls = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
        });
        this._focusToggleBtn = new St.Button({
            style_class: 'cutie-btn primary',
            label: 'Start',
            reactive: true,
            can_focus: true,
        });
        this._focusToggleBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('focus.toggle', {});
        });
        const skipBtn = new St.Button({
            style_class: 'cutie-btn',
            label: 'Skip',
            reactive: true,
            can_focus: true,
        });
        skipBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('focus.skip', {});
        });
        const resetBtn = new St.Button({
            style_class: 'cutie-btn',
            label: 'Reset',
            reactive: true,
            can_focus: true,
        });
        resetBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('focus.reset', {});
        });
        controls.add_child(this._focusToggleBtn);
        controls.add_child(skipBtn);
        controls.add_child(resetBtn);

        box.add_child(this._focusPhase);
        box.add_child(this._focusTimer);
        box.add_child(controls);
        box.add_child(this._focusSessions);
        this._pages.set('focus', box);
        this._pageHost.add_child(box);
    }

    _buildTasksPage() {
        const box = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
            y_expand: true,
        });
        const addRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
            x_expand: true,
        });
        this._taskEntry = new St.Entry({
            style_class: 'cutie-entry',
            hint_text: 'Add a task...',
            x_expand: true,
            can_focus: true,
        });
        this._taskEntry.clutter_text.connect('activate', () => this._submitTask());

        const addBtn = new St.Button({
            style_class: 'cutie-btn primary',
            label: 'Add',
            reactive: true,
            can_focus: true,
        });
        addBtn.connect('clicked', () => this._submitTask());
        addRow.add_child(this._taskEntry);
        addRow.add_child(addBtn);

        const metaRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
            x_expand: true,
        });
        this._taskProgress = new St.Label({
            style_class: 'cutie-subtitle',
            text: '0 / 0 done today',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const clearBtn = new St.Button({
            style_class: 'cutie-btn small',
            label: 'Clear done',
            reactive: true,
            can_focus: true,
        });
        clearBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('task.clear_done', {});
        });
        metaRow.add_child(this._taskProgress);
        metaRow.add_child(clearBtn);

        this._taskScroll = new St.ScrollView({
            x_expand: true,
            y_expand: true,
            overlay_scrollbars: true,
        });
        this._taskListBox = new St.BoxLayout({
            style_class: 'cutie-task-list',
            vertical: true,
            x_expand: true,
        });
        this._taskScroll.set_child(this._taskListBox);

        box.add_child(addRow);
        box.add_child(metaRow);
        box.add_child(this._taskScroll);
        this._pages.set('tasks', box);
        this._pageHost.add_child(box);
    }

    _buildMusicPage() {
        const box = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
            y_expand: true,
        });

        const topRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
            x_expand: true,
        });
        this._artWidget = new St.Widget({
            style_class: 'cutie-art',
            y_align: Clutter.ActorAlign.START,
        });
        const metaCol = new St.BoxLayout({
            vertical: true,
            x_expand: true,
        });
        this._mediaTitle = new St.Label({
            style_class: 'cutie-title',
            text: 'No media player active',
        });
        this._mediaArtist = new St.Label({
            style_class: 'cutie-subtitle',
            text: '',
        });
        this._mediaLyric = new St.Label({
            style_class: 'cutie-lyric',
            text: '',
        });
        metaCol.add_child(this._mediaTitle);
        metaCol.add_child(this._mediaArtist);
        metaCol.add_child(this._mediaLyric);
        topRow.add_child(this._artWidget);
        topRow.add_child(metaCol);

        const controls = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
        });
        const prevBtn = new St.Button({
            style_class: 'cutie-btn',
            label: 'Prev',
            reactive: true,
            can_focus: true,
        });
        prevBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('media.previous', {});
        });
        this._playPauseBtn = new St.Button({
            style_class: 'cutie-btn primary',
            label: 'Play',
            reactive: true,
            can_focus: true,
        });
        this._playPauseBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('media.play_pause', {});
        });
        const nextBtn = new St.Button({
            style_class: 'cutie-btn',
            label: 'Next',
            reactive: true,
            can_focus: true,
        });
        nextBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('media.next', {});
        });
        controls.add_child(prevBtn);
        controls.add_child(this._playPauseBtn);
        controls.add_child(nextBtn);

        this._playerRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
        });

        box.add_child(topRow);
        box.add_child(controls);
        box.add_child(this._playerRow);
        this._pages.set('music', box);
        this._pageHost.add_child(box);
    }

    _buildSystemPage() {
        const box = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
            y_expand: true,
        });
        const headerRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
            x_expand: true,
        });
        this._sysHeadline = new St.Label({
            style_class: 'cutie-title',
            text: 'System',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const refreshBtn = new St.Button({
            style_class: 'cutie-btn small',
            label: 'Refresh',
            reactive: true,
            can_focus: true,
        });
        refreshBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('system.refresh', {});
            this._callbacks.onCommand?.('bluetooth.refresh', {});
        });
        headerRow.add_child(this._sysHeadline);
        headerRow.add_child(refreshBtn);

        this._sysCpuMem = new St.Label({
            style_class: 'cutie-body-text',
            text: 'Press Refresh to read CPU, memory, and disk.',
        });
        this._sysDiskPower = new St.Label({
            style_class: 'cutie-subtitle',
            text: '',
        });
        this._sysAudioBt = new St.Label({
            style_class: 'cutie-subtitle',
            text: '',
        });

        const audioRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
        });
        const muteBtn = new St.Button({
            style_class: 'cutie-btn small',
            label: 'Mute',
            reactive: true,
            can_focus: true,
        });
        muteBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('audio.toggle_mute', {});
        });
        audioRow.add_child(muteBtn);

        box.add_child(headerRow);
        box.add_child(this._sysCpuMem);
        box.add_child(this._sysDiskPower);
        box.add_child(this._sysAudioBt);
        box.add_child(audioRow);
        this._pages.set('system', box);
        this._pageHost.add_child(box);
    }

    _buildShelfPage() {
        const box = new St.BoxLayout({
            style_class: 'cutie-card',
            vertical: true,
            x_expand: true,
            y_expand: true,
        });
        const headerRow = new St.BoxLayout({
            style_class: 'cutie-button-row',
            vertical: false,
            x_expand: true,
        });
        this._shelfCount = new St.Label({
            style_class: 'cutie-subtitle',
            text: '0 items',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        const clearBtn = new St.Button({
            style_class: 'cutie-btn small',
            label: 'Clear',
            reactive: true,
            can_focus: true,
        });
        clearBtn.connect('clicked', () => {
            this._callbacks.onCommand?.('shelf.clear', {});
        });
        headerRow.add_child(this._shelfCount);
        headerRow.add_child(clearBtn);

        this._shelfScroll = new St.ScrollView({
            x_expand: true,
            y_expand: true,
            overlay_scrollbars: true,
        });
        this._shelfListBox = new St.BoxLayout({
            style_class: 'cutie-task-list',
            vertical: true,
            x_expand: true,
        });
        this._shelfScroll.set_child(this._shelfListBox);

        box.add_child(headerRow);
        box.add_child(this._shelfScroll);
        this._pages.set('shelf', box);
        this._pageHost.add_child(box);
    }

    _submitTask() {
        const text = (this._taskEntry.get_text() || '').trim();
        if (!text)
            return;
        this._taskEntry.set_text('');
        this._callbacks.onCommand?.('task.add', { text });
    }

    _selectPage(pageId) {
        if (!this._pages.has(pageId))
            return;
        this._activePage = pageId;
        this._syncPages();
        this._callbacks.onPageChanged?.(pageId);
        if (pageId === 'system')
            this._callbacks.onCommand?.('system.refresh', {});
    }

    applyPreferences(prefs) {
        if (typeof prefs.hoverOpenDelayMs === 'number')
            this._hoverOpenDelayMs = Math.max(50, Math.min(2000, prefs.hoverOpenDelayMs));
        if (typeof prefs.collapseDelayMs === 'number')
            this._collapseDelayMs = Math.max(100, Math.min(2000, prefs.collapseDelayMs));
        this._reducedMotion = Boolean(prefs.reducedMotion);
        this._theme = prefs.theme === 'minimal' ? 'minimal' : 'classic';
        this._showSystemTab = prefs.showSystemTab !== false;
        this._showShelfTab = prefs.showShelfTab !== false;

        if (this._theme === 'minimal')
            this.add_style_class_name('minimal');
        else
            this.remove_style_class_name('minimal');

        const sysBtn = this._tabButtons.get('system');
        if (sysBtn)
            sysBtn.visible = this._showSystemTab;
        const shelfBtn = this._tabButtons.get('shelf');
        if (shelfBtn)
            shelfBtn.visible = this._showShelfTab;

        if ((this._activePage === 'system' && !this._showSystemTab) ||
            (this._activePage === 'shelf' && !this._showShelfTab)) {
            this._activePage = 'clock';
        }
        this._syncPages();
    }

    setAnchor(centerX, topY, collapsedHeight = COLLAPSED_HEIGHT) {
        this._anchorCenterX = centerX;
        this._anchorTopY = topY;
        this._collapsedHeight = Math.max(24, Math.round(collapsedHeight));
        const targetWidth = this._expanded ? EXPANDED_WIDTH : COLLAPSED_WIDTH;
        const targetHeight = this._expanded ? EXPANDED_HEIGHT : this._collapsedHeight;
        this.set_size(targetWidth, targetHeight);
        this.set_position(Math.round(centerX - targetWidth / 2), Math.round(topY));
    }

    setStatus(status, message) {
        this._status = status || 'offline';
        this._statusMessage = message || '';
        this._syncView();
    }

    applySnapshot(snapshot) {
        this._state = { ...this._state, ...snapshot };
        if (typeof snapshot.hover_delay_ms === 'number')
            this._hoverOpenDelayMs = Math.max(50, Math.min(2000, snapshot.hover_delay_ms));
        if (typeof snapshot.collapse_delay_ms === 'number')
            this._collapseDelayMs = Math.max(100, Math.min(2000, snapshot.collapse_delay_ms));
        if (typeof snapshot.active_page === 'string' && this._pages.has(snapshot.active_page))
            this._activePage = snapshot.active_page;
        this._syncView();
    }

    setCapabilities(caps) {
        this._capabilities = { ...caps };
        this._syncView();
    }

    _syncPages() {
        for (const [id, btn] of this._tabButtons.entries()) {
            if (id === this._activePage)
                btn.add_style_class_name('active');
            else
                btn.remove_style_class_name('active');
        }
        for (const [id, page] of this._pages.entries())
            page.visible = (id === this._activePage);
    }

    _syncTasks() {
        this._taskListBox.destroy_all_children();
        const done = this._state.tasks_done_today ?? 0;
        const total = this._state.tasks_total_today ?? 0;
        this._taskProgress.text = `${done} / ${total} done today`;

        const items = Array.isArray(this._state.tasks_items) ? this._state.tasks_items : [];
        if (items.length === 0) {
            this._taskListBox.add_child(new St.Label({
                style_class: 'cutie-subtitle',
                text: 'No tasks yet.',
            }));
            return;
        }

        for (const item of items) {
            const row = new St.BoxLayout({
                style_class: 'cutie-task-row',
                vertical: false,
                x_expand: true,
            });
            const toggleBtn = new St.Button({
                style_class: 'cutie-btn small',
                label: item.done ? 'Undo' : 'Done',
                reactive: true,
                can_focus: true,
            });
            toggleBtn.connect('clicked', () => {
                this._callbacks.onCommand?.('task.toggle', { id: item.id });
            });
            const label = new St.Label({
                style_class: item.done ? 'cutie-task-done' : 'cutie-task-text',
                text: shortText(item.text || '', 48),
                x_expand: true,
                y_align: Clutter.ActorAlign.CENTER,
            });
            const delBtn = new St.Button({
                style_class: 'cutie-btn small',
                label: 'Remove',
                reactive: true,
                can_focus: true,
            });
            delBtn.connect('clicked', () => {
                this._callbacks.onCommand?.('task.remove', { id: item.id });
            });
            row.add_child(toggleBtn);
            row.add_child(label);
            row.add_child(delBtn);
            this._taskListBox.add_child(row);
        }
    }

    _syncMusic() {
        const hasTrack = Boolean(this._state.media_has_track);
        const playing = Boolean(this._state.media_playing);
        if (hasTrack) {
            this._mediaTitle.text = shortText(this._state.media_title || 'Unknown track', 42);
            const parts = [this._state.media_artist, this._state.media_album].filter(Boolean);
            this._mediaArtist.text = shortText(parts.join(' - '), 48);
            this._mediaLyric.text = shortText(this._state.media_lyric_line || '', 54);
        } else {
            this._mediaTitle.text = 'No media player active';
            this._mediaArtist.text = 'Start any MPRIS-compatible player';
            this._mediaLyric.text = '';
        }

        const artPath = this._state.media_art_path || '';
        if (artPath)
            this._artWidget.set_style(`background-image: url("${escapeCssUrl(artPath)}");`);
        else
            this._artWidget.set_style('');

        this._playPauseBtn.label = playing ? 'Pause' : 'Play';

        this._playerRow.destroy_all_children();
        const players = Array.isArray(this._state.media_players) ? this._state.media_players : [];
        if (players.length > 1) {
            for (const busName of players) {
                const btn = new St.Button({
                    style_class: busName === this._state.media_player
                        ? 'cutie-btn small primary'
                        : 'cutie-btn small',
                    label: friendlyPlayer(busName),
                    reactive: true,
                    can_focus: true,
                });
                btn.connect('clicked', () => {
                    this._callbacks.onCommand?.('media.select_player', { bus_name: busName });
                });
                this._playerRow.add_child(btn);
            }
        }
    }

    _syncView() {
        if (this._status !== 'ready') {
            this._statusDot.set_style_class_name(
                `cutie-status-dot ${this._status === 'offline' ? 'offline' : 'error'}`
            );
            this._collapsedLabel.text = this._status === 'incompatible' ? 'Cutie (!)' : 'Cutie';
            this._headerStatus.text = this._status;
            this._hintTitle.text = this._statusMessage || 'Cutie Linux backend is not connected.';
            this._offlineBox.visible = true;
            this._pageHost.visible = false;
            return;
        }

        this._offlineBox.visible = false;
        this._pageHost.visible = true;

        const focusRunning = Boolean(this._state.focus_running);
        const mediaPlaying = Boolean(this._state.media_playing);
        const clockText = this._state.clock_text || '--:--';

        if (focusRunning) {
            this._statusDot.set_style_class_name('cutie-status-dot focus');
            this._collapsedLabel.text = this._state.focus_text || clockText;
        } else if (mediaPlaying && this._state.media_title) {
            this._statusDot.set_style_class_name('cutie-status-dot media');
            this._collapsedLabel.text = shortText(this._state.media_title, 18);
        } else {
            this._statusDot.set_style_class_name('cutie-status-dot ready');
            this._collapsedLabel.text = clockText;
        }

        this._headerStatus.text = this._state.activity || 'idle';
        this._clockDisplay.text = clockText;
        this._dateDisplay.text = this._state.date_text || '';

        const summaryParts = [];
        if (focusRunning)
            summaryParts.push(`${this._state.focus_phase || 'Focus'} ${this._state.focus_text || ''}`);
        if (mediaPlaying && this._state.media_title)
            summaryParts.push(`Playing ${shortText(this._state.media_title, 28)}`);
        if ((this._state.tasks_open ?? 0) > 0)
            summaryParts.push(`${this._state.tasks_open} open task(s)`);
        const cafMg = Number(this._state.caffeine_in_body_mg ?? 0);
        if (cafMg >= 1)
            summaryParts.push(`Caffeine ${Math.round(cafMg)} mg`);
        this._clockSummary.text = summaryParts.join(' | ') || 'Idle';

        this._focusPhase.text = this._state.focus_phase || 'Focus';
        this._focusTimer.text = this._state.focus_text || '25:00';
        this._focusToggleBtn.label = focusRunning ? 'Pause' : 'Start';
        this._focusSessions.text = `Completed today: ${this._state.focus_sessions_today ?? 0}`;

        this._syncTasks();
        this._syncMusic();
        this._syncSystem();
        this._syncShelf();
        this._syncPages();
    }

    _syncSystem() {
        const cpu = this._state.sys_cpu_text || '--';
        const mem = this._state.sys_mem_text || '--';
        const up = this._state.sys_uptime_text || '';
        const gpu = this._state.sys_gpu_available
            ? ` | GPU ${Math.round((this._state.sys_gpu_pct || 0) * 100)}%`
            : '';
        this._sysCpuMem.text = `CPU ${cpu} | RAM ${mem}${gpu}`;

        const disk = this._state.sys_disk_text ? `Disk ${this._state.sys_disk_text}` : '';
        const bat = this._state.power_has_battery
            ? `Battery ${this._state.power_pct ?? 0}% (${this._state.power_status || 'unknown'})`
            : 'AC desktop';
        this._sysDiskPower.text = [disk, bat, up ? `Up ${up}` : ''].filter(Boolean).join(' | ');

        const audio = this._state.audio_available
            ? `Audio ${this._state.audio_volume_pct ?? 0}%${this._state.audio_muted ? ' (muted)' : ''}`
            : 'Audio unavailable';
        const btDevices = Array.isArray(this._state.bt_devices) ? this._state.bt_devices : [];
        const bt = this._state.bt_available
            ? (btDevices.length > 0 ? `BT: ${btDevices.join(', ')}` : 'BT ready')
            : 'BT unavailable';
        this._sysAudioBt.text = `${audio} | ${bt}`;
    }

    _syncShelf() {
        this._shelfListBox.destroy_all_children();
        const items = Array.isArray(this._state.shelf_items) ? this._state.shelf_items : [];
        this._shelfCount.text = `${items.length} item(s)`;
        if (items.length === 0) {
            this._shelfListBox.add_child(new St.Label({
                style_class: 'cutie-subtitle',
                text: 'Shelf is empty.',
            }));
            return;
        }
        for (const item of items) {
            const row = new St.BoxLayout({
                style_class: 'cutie-task-row',
                vertical: false,
                x_expand: true,
            });
            const label = new St.Label({
                style_class: 'cutie-task-text',
                text: shortText(item.name || item.path || '', 44),
                x_expand: true,
                y_align: Clutter.ActorAlign.CENTER,
            });
            const delBtn = new St.Button({
                style_class: 'cutie-btn small',
                label: 'Remove',
                reactive: true,
                can_focus: true,
            });
            delBtn.connect('clicked', () => {
                this._callbacks.onCommand?.('shelf.remove', { path: item.path });
            });
            row.add_child(label);
            row.add_child(delBtn);
            this._shelfListBox.add_child(row);
        }
    }

    _onHoverChanged() {
        if (this.hover) {
            this._cancelClose();
            if (!this._expanded && this._openTimeoutId === 0) {
                this._openTimeoutId = GLib.timeout_add(
                    GLib.PRIORITY_DEFAULT,
                    this._hoverOpenDelayMs,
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
                    this._collapseDelayMs,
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
        this._expanded = expanded;

        const targetW = expanded ? EXPANDED_WIDTH : COLLAPSED_WIDTH;
        const targetH = expanded ? EXPANDED_HEIGHT : this._collapsedHeight;
        const targetX = Math.round(this._anchorCenterX - targetW / 2);

        if (expanded) {
            this.add_style_class_name('expanded');
            this._collapsedBox.visible = false;
            this._expandedBox.visible = true;
        } else {
            this.remove_style_class_name('expanded');
            this._expandedBox.visible = false;
            this._collapsedBox.visible = true;
        }

        const shellAnims = St.Settings.get()?.enable_animations !== false;
        const duration = (this._reducedMotion || !shellAnims) ? 0 : ANIM_MS;

        this.ease({
            x: targetX,
            y: Math.round(this._anchorTopY),
            width: targetW,
            height: targetH,
            duration,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });

        this._callbacks.onExpandedChanged?.(expanded);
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
        this._cancelOpen();
        this._cancelClose();

        if (this._hoverSignalId !== 0) {
            this.disconnect(this._hoverSignalId);
            this._hoverSignalId = 0;
        }
        if (this._buttonPressSignalId !== 0) {
            this.disconnect(this._buttonPressSignalId);
            this._buttonPressSignalId = 0;
        }
        if (this._keyPressSignalId !== 0) {
            this.disconnect(this._keyPressSignalId);
            this._keyPressSignalId = 0;
        }
        if (this._destroySignalId !== 0) {
            this.disconnect(this._destroySignalId);
            this._destroySignalId = 0;
        }
    }
});
