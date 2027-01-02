// Cutie GNOME Shell Extension Advanced Settings (GTK4 / Libadwaita).
// Mirrors crates/poni/src/settings_window.rs sections and controls.
// Shell-only modules (St, Clutter, Meta, Shell) must never be imported here.

import Adw from 'gi://Adw';
import Gdk from 'gi://Gdk?version=4.0';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';

import { ExtensionPreferences } from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import { CutieDBusClient, loadInterfaceXml } from './dbusClient.js';
import {
    buildMonitorChoices,
    clampPositionX,
    findSelectedChoiceIndex,
} from './monitorHelpers.js';

const THEMES = ['classic', 'oyen', 'glass', 'pill', 'diorama'];
const THEME_LABELS = ['Classic', 'Oyen', 'Glass', 'Pill', 'Diorama'];
const IDLE_STYLES = ['clock', 'eyes', 'minimal', 'hidden'];
const IDLE_LABELS_DEFAULT = ['Clock', 'Eyes', 'Minimal', 'Hidden'];
const IDLE_LABELS_OYEN = ['Clock', 'Oyen', 'Minimal', 'Hidden'];
const FULLSCREEN_LABELS = ['Hide', 'Stay on top'];

const TAB_DEFS = [
    { id: 'music', schema: 'show-music-tab', title: 'Music', subtitle: 'Now playing and synced lyrics' },
    { id: 'today', schema: 'show-today-tab', title: 'Today', subtitle: 'Calendar and daily overview' },
    { id: 'shelf', schema: 'show-shelf-tab', title: 'Shelf', subtitle: 'Saved local file shelf' },
    { id: 'tasks', schema: 'show-tasks-tab', title: 'Tasks', subtitle: 'Daily task list' },
    { id: 'focus', schema: 'show-focus-tab', title: 'Focus', subtitle: 'Pomodoro focus timer' },
    { id: 'system', schema: 'show-system-tab', title: 'System', subtitle: 'CPU, memory, disk, battery, audio, Bluetooth' },
    { id: 'caffeine', schema: 'show-caffeine-tab', title: 'Caffeine', subtitle: 'Caffeine intake and last-call curve' },
];

const BEDTIME_MINUTES = [];
const BEDTIME_LABELS = [];
for (let m = 20 * 60; m <= 27 * 60; m += 15) {
    const norm = m % 1440;
    BEDTIME_MINUTES.push(norm);
    const hh = String(Math.floor(norm / 60)).padStart(2, '0');
    const mm = String(norm % 60).padStart(2, '0');
    BEDTIME_LABELS.push(`${hh}:${mm}`);
}

const HALF_LIVES = [2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 15.0];
const HALF_LIFE_LABELS = HALF_LIVES.map(h => (Number.isInteger(h) ? `${h} h` : `${h.toFixed(1)} h`));

function nearestIndex(list, value) {
    let bestIdx = 0;
    let bestDist = Infinity;
    for (let i = 0; i < list.length; i++) {
        const d = Math.abs(list[i] - value);
        if (d < bestDist) {
            bestDist = d;
            bestIdx = i;
        }
    }
    return bestIdx;
}

function makeSpinRow({ title, subtitle = null, lower, upper, step, page = step * 5 }) {
    const props = {
        title,
        adjustment: new Gtk.Adjustment({
            lower,
            upper,
            step_increment: step,
            page_increment: page,
        }),
    };
    if (subtitle)
        props.subtitle = subtitle;
    return new Adw.SpinRow(props);
}

function makeLinkButton(label, onClick) {
    const btn = new Gtk.Button({
        label,
        valign: Gtk.Align.CENTER,
    });
    btn.add_css_class('flat');
    btn.connect('clicked', onClick);
    return btn;
}

export default class CutiePreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        window.set_default_size(840, 580);
        window.search_enabled = true;

        const settings = this.getSettings();
        let syncing = false;
        let connected = false;
        let lastHiddenTabs = [];
        const backendWidgets = [];
        const bindings = new Map();
        const tabRows = new Map();

        let client = null;
        const sendSetting = (key, value) => {
            if (syncing || !connected)
                return;
            client?.executeCommand('settings.update', { [key]: value });
        };

        const computeHiddenTabs = () => {
            const known = new Set(TAB_DEFS.map(t => t.id));
            const unknown = lastHiddenTabs.filter(k => !known.has(k));
            const hidden = [...unknown];
            for (const def of TAB_DEFS) {
                const row = tabRows.get(def.id);
                const active = row ? row.active : settings.get_boolean(def.schema);
                if (!active)
                    hidden.push(def.id);
            }
            return hidden;
        };

        const setBackendSensitive = ready => {
            connected = ready;
            for (const w of backendWidgets)
                w.sensitive = ready;
        };

        const trackBackend = w => {
            w.sensitive = false;
            backendWidgets.push(w);
            return w;
        };

        // ---- General ----
        const generalPage = new Adw.PreferencesPage({
            title: 'General',
            icon_name: 'preferences-system-symbolic',
        });

        const versionGroup = new Adw.PreferencesGroup({ title: 'Cutie' });
        const statusRow = new Adw.ActionRow({
            title: 'Version 0.2.34',
            subtitle: 'Connecting to Cutie backend (com.oyenza.Cutie)...',
        });
        const checkBtn = makeLinkButton('Check now', () => {
            if (!connected) {
                statusRow.subtitle = 'Backend offline. Start cutie.service and try again.';
                return;
            }
            client?.executeCommand('settings.check_update', {}, (ok, _code, msg) => {
                statusRow.subtitle = ok
                    ? `Backend connected  |  ${msg || 'Manual updates'}`
                    : (msg || 'Status check failed');
            });
        });
        statusRow.add_suffix(checkBtn);
        statusRow.activatable_widget = checkBtn;
        versionGroup.add(statusRow);
        generalPage.add(versionGroup);

        const generalGroup = new Adw.PreferencesGroup({ title: 'Startup and behavior' });

        const autostartRow = trackBackend(new Adw.SwitchRow({
            title: 'Start at login',
            subtitle: 'Opens Cutie when you log in (~/.config/autostart/cutie.desktop)',
        }));
        autostartRow.connect('notify::active', () => {
            if (!syncing && connected)
                client?.executeCommand('settings.set_autostart', { enabled: autostartRow.active });
        });
        bindings.set('autostart', v => {
            autostartRow.active = Boolean(v);
        });
        generalGroup.add(autostartRow);

        const soundsRow = trackBackend(new Adw.SwitchRow({
            title: 'Sounds',
            subtitle: 'A soft sound for timers, drops and reminders',
        }));
        soundsRow.connect('notify::active', () => sendSetting('sounds', soundsRow.active));
        bindings.set('sounds', v => {
            soundsRow.active = Boolean(v);
        });
        generalGroup.add(soundsRow);

        const clock24Row = trackBackend(new Adw.SwitchRow({
            title: '24-hour clock',
            subtitle: 'Show times in 24-hour format',
        }));
        clock24Row.connect('notify::active', () => sendSetting('use_24h', clock24Row.active));
        bindings.set('use_24h', v => {
            clock24Row.active = Boolean(v);
        });
        generalGroup.add(clock24Row);

        const sysHistRow = trackBackend(new Adw.SwitchRow({
            title: 'Keep System page history',
            subtitle: 'Keep the last minute of chart samples in memory',
        }));
        sysHistRow.connect('notify::active', () => sendSetting('system_history', sysHistRow.active));
        bindings.set('system_history', v => {
            sysHistRow.active = Boolean(v);
        });
        generalGroup.add(sysHistRow);

        const motionRow = new Adw.SwitchRow({
            title: 'Reduce motion',
            subtitle: 'Disable expand, collapse, and equalizer animations',
        });
        settings.bind('reduced-motion', motionRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        generalGroup.add(motionRow);

        generalPage.add(generalGroup);
        window.add(generalPage);

        // ---- Appearance ----
        const appearancePage = new Adw.PreferencesPage({
            title: 'Appearance',
            icon_name: 'preferences-desktop-appearance-symbolic',
        });
        const appearanceGroup = new Adw.PreferencesGroup({
            title: 'Look and rest state',
            description: 'Changes apply immediately to the GNOME Shell island.',
        });

        const idleRow = new Adw.ComboRow({
            title: 'Idle look',
            subtitle: 'What the closed island shows at rest',
            model: new Gtk.StringList({
                strings: settings.get_string('theme') === 'oyen' ? IDLE_LABELS_OYEN : IDLE_LABELS_DEFAULT,
            }),
        });

        const themeRow = new Adw.ComboRow({
            title: 'Theme',
            subtitle: 'Classic black, Oyen warm cream, frosted Glass, floating Pill, or pixel-art Diorama',
            model: new Gtk.StringList({ strings: THEME_LABELS }),
        });
        themeRow.selected = Math.max(0, THEMES.indexOf(settings.get_string('theme')));
        themeRow.connect('notify::selected', () => {
            const theme = THEMES[themeRow.selected] ?? 'classic';
            const keepIdle = idleRow.selected;
            idleRow.model = new Gtk.StringList({
                strings: theme === 'oyen' ? IDLE_LABELS_OYEN : IDLE_LABELS_DEFAULT,
            });
            idleRow.selected = keepIdle;
            if (!syncing) {
                settings.set_string('theme', theme);
                sendSetting('theme', theme);
            }
        });
        appearanceGroup.add(themeRow);

        idleRow.selected = Math.max(0, IDLE_STYLES.indexOf(settings.get_string('idle-style')));
        idleRow.connect('notify::selected', () => {
            const style = IDLE_STYLES[idleRow.selected] ?? 'clock';
            if (!syncing) {
                settings.set_string('idle-style', style);
                sendSetting('idle_style', style);
            }
        });
        appearanceGroup.add(idleRow);

        const widthRow = makeSpinRow({
            title: 'Width when open',
            subtitle: 'Wider gives the pages more room (480 to 900 px)',
            lower: 480,
            upper: 900,
            step: 20,
            page: 40,
        });
        settings.bind('expanded-width', widthRow, 'value', Gio.SettingsBindFlags.DEFAULT);
        widthRow.connect('notify::value', () => {
            sendSetting('expanded_width', Math.round(widthRow.value));
        });
        appearanceGroup.add(widthRow);

        appearancePage.add(appearanceGroup);
        window.add(appearancePage);

        // ---- Island ----
        const islandPage = new Adw.PreferencesPage({
            title: 'Island',
            icon_name: 'preferences-desktop-display-symbolic',
        });

        const timingGroup = new Adw.PreferencesGroup({ title: 'Opening and closing' });

        const openDelayRow = makeSpinRow({
            title: 'Opens after (ms)',
            subtitle: 'Quick 120 ms, Normal 220 ms, Slow 450 ms',
            lower: 50,
            upper: 2000,
            step: 10,
            page: 50,
        });
        settings.bind('hover-open-delay-ms', openDelayRow, 'value', Gio.SettingsBindFlags.DEFAULT);
        openDelayRow.connect('notify::value', () => {
            sendSetting('hover_delay_ms', Math.round(openDelayRow.value));
        });
        timingGroup.add(openDelayRow);

        const closeDelayRow = makeSpinRow({
            title: 'Closes after (ms)',
            subtitle: '0 ms closes at once when the pointer leaves',
            lower: 0,
            upper: 5000,
            step: 50,
            page: 200,
        });
        settings.bind('collapse-delay-ms', closeDelayRow, 'value', Gio.SettingsBindFlags.DEFAULT);
        closeDelayRow.connect('notify::value', () => {
            sendSetting('collapse_delay_ms', Math.round(closeDelayRow.value));
        });
        timingGroup.add(closeDelayRow);

        islandPage.add(timingGroup);

        const showGroup = new Adw.PreferencesGroup({ title: 'Where it shows' });

        let monitorChoices = [];
        let updatingMonitors = false;
        let monitorList = null;
        let monitorChangedId = 0;

        const readConnectedMonitors = () => {
            const out = [];
            try {
                const display = Gdk.Display.get_default();
                monitorList = display ? display.get_monitors() : null;
                if (!monitorList)
                    return out;
                const count = monitorList.get_n_items();
                for (let i = 0; i < count; i++) {
                    const mon = monitorList.get_item(i);
                    if (!mon)
                        continue;
                    const geo = mon.get_geometry();
                    out.push({
                        connector: mon.get_connector() || '',
                        model: mon.get_model() || '',
                        description: mon.get_description?.() || '',
                        x: geo.x,
                        y: geo.y,
                        width: geo.width,
                        height: geo.height,
                    });
                }
            } catch (_err) {
                return out;
            }
            return out;
        };

        const displayRow = new Adw.ComboRow({
            title: 'Display',
            subtitle: 'Moves to the saved external monitor automatically when connected and after restart',
            model: new Gtk.StringList({ strings: ['Main display', 'External monitor (auto)'] }),
        });

        const refreshMonitorChoices = () => {
            updatingMonitors = true;
            try {
                const connected = readConnectedMonitors();
                const savedMode = settings.get_string('monitor-mode');
                const savedConnector = settings.get_string('monitor-connector');
                const savedCenter = settings.get_string('monitor-center');
                monitorChoices = buildMonitorChoices(connected, savedMode, savedConnector, savedCenter);
                displayRow.model = new Gtk.StringList({
                    strings: monitorChoices.map(c => c.label),
                });
                displayRow.selected = Math.max(0, findSelectedChoiceIndex(monitorChoices, savedMode, savedConnector));
            } finally {
                updatingMonitors = false;
            }
        };

        refreshMonitorChoices();
        if (monitorList)
            monitorChangedId = monitorList.connect('items-changed', () => refreshMonitorChoices());

        displayRow.connect('notify::selected', () => {
            if (updatingMonitors || syncing)
                return;
            const choice = monitorChoices[displayRow.selected];
            if (!choice)
                return;
            settings.set_string('monitor-mode', choice.mode);
            settings.set_string('monitor-connector', choice.connector);
            settings.set_string('monitor-center', choice.center);
            if (connected) {
                client?.executeCommand('settings.update', {
                    monitor: 'primary',
                    island_monitor: choice.center,
                });
            }
        });
        showGroup.add(displayRow);

        const posXRow = makeSpinRow({
            title: 'Horizontal position (%)',
            subtitle: '0% left edge, 50% center, 100% right edge',
            lower: 0,
            upper: 100,
            step: 5,
            page: 10,
        });
        posXRow.value = Math.round(clampPositionX(settings.get_double('island-position-x')) * 100);
        posXRow.connect('notify::value', () => {
            if (syncing)
                return;
            const frac = clampPositionX(posXRow.value / 100);
            settings.set_double('island-position-x', frac);
            sendSetting('island_x', frac);
        });
        showGroup.add(posXRow);

        const fullscreenRow = new Adw.ComboRow({
            title: 'In full-screen apps',
            subtitle: 'Games and videos that fill the screen',
            model: new Gtk.StringList({ strings: FULLSCREEN_LABELS }),
        });
        fullscreenRow.selected = settings.get_boolean('hide-in-fullscreen') ? 0 : 1;
        fullscreenRow.connect('notify::selected', () => {
            const hide = fullscreenRow.selected === 0;
            if (!syncing) {
                settings.set_boolean('hide-in-fullscreen', hide);
                sendSetting('hide_in_fullscreen', hide);
            }
        });
        showGroup.add(fullscreenRow);
        islandPage.add(showGroup);
        window.add(islandPage);

        // ---- Music and lyrics ----
        const musicPage = new Adw.PreferencesPage({
            title: 'Music and lyrics',
            icon_name: 'audio-x-generic-symbolic',
        });

        const lyricsGroup = new Adw.PreferencesGroup({ title: 'Lyrics' });

        const lyricsRow = trackBackend(new Adw.SwitchRow({
            title: 'Synced lyrics',
            subtitle: 'Show synced lyrics from local .lrc files and cache',
        }));
        lyricsRow.connect('notify::active', () => sendSetting('lyrics', lyricsRow.active));
        bindings.set('lyrics', v => {
            lyricsRow.active = Boolean(v);
        });
        lyricsGroup.add(lyricsRow);

        const pronRow = trackBackend(new Adw.SwitchRow({
            title: 'Lyrics pronunciation',
            subtitle: 'Romaji, pinyin, and Korean under the lines when available',
        }));
        pronRow.connect('notify::active', () => sendSetting('lyrics_pronunciation', pronRow.active));
        bindings.set('lyrics_pronunciation', v => {
            pronRow.active = Boolean(v);
        });
        lyricsGroup.add(pronRow);

        const offsetRow = trackBackend(makeSpinRow({
            title: 'Timing offset (ms)',
            subtitle: 'Positive shifts lines earlier; negative shows them later',
            lower: -5000,
            upper: 5000,
            step: 100,
            page: 500,
        }));
        offsetRow.connect('notify::value', () => sendSetting('lyrics_offset_ms', Math.round(offsetRow.value)));
        bindings.set('lyrics_offset_ms', v => {
            offsetRow.value = Math.max(-5000, Math.min(5000, Number(v) || 0));
        });
        lyricsGroup.add(offsetRow);
        musicPage.add(lyricsGroup);

        const closedMusicGroup = new Adw.PreferencesGroup({ title: 'Closed island' });
        const mediaActivityRow = trackBackend(new Adw.SwitchRow({
            title: 'Show what is playing',
            subtitle: 'Album cover and equalizer on the collapsed island',
        }));
        mediaActivityRow.connect('notify::active', () => sendSetting('show_media_activity', mediaActivityRow.active));
        bindings.set('show_media_activity', v => {
            mediaActivityRow.active = Boolean(v);
        });
        closedMusicGroup.add(mediaActivityRow);
        musicPage.add(closedMusicGroup);
        window.add(musicPage);

        // ---- Pop-ups ----
        const popupsPage = new Adw.PreferencesPage({
            title: 'Pop-ups',
            icon_name: 'audio-volume-high-symbolic',
        });
        const popupsGroup = new Adw.PreferencesGroup({
            title: 'The island shows a pop-up for',
            description: 'Preferences are stored in settings.json for parity with Windows and macOS. Overlay pop-ups are not yet active on GNOME Shell.',
        });

        const hudVolRow = trackBackend(new Adw.SwitchRow({
            title: 'Volume',
            subtitle: 'When you change the volume or mute',
        }));
        hudVolRow.connect('notify::active', () => sendSetting('hud_volume', hudVolRow.active));
        bindings.set('hud_volume', v => {
            hudVolRow.active = Boolean(v);
        });
        popupsGroup.add(hudVolRow);

        const hudPowerRow = trackBackend(new Adw.SwitchRow({
            title: 'Charger and battery',
            subtitle: 'When you plug in, unplug, or run low',
        }));
        hudPowerRow.connect('notify::active', () => sendSetting('hud_power', hudPowerRow.active));
        bindings.set('hud_power', v => {
            hudPowerRow.active = Boolean(v);
        });
        popupsGroup.add(hudPowerRow);

        const hudBtRow = trackBackend(new Adw.SwitchRow({
            title: 'Bluetooth',
            subtitle: 'When headphones and other devices connect',
        }));
        hudBtRow.connect('notify::active', () => sendSetting('hud_bluetooth', hudBtRow.active));
        bindings.set('hud_bluetooth', v => {
            hudBtRow.active = Boolean(v);
        });
        popupsGroup.add(hudBtRow);

        popupsPage.add(popupsGroup);
        window.add(popupsPage);

        // ---- Tabs ----
        const tabsPage = new Adw.PreferencesPage({
            title: 'Tabs',
            icon_name: 'view-grid-symbolic',
        });

        const openPageGroup = new Adw.PreferencesGroup({ title: 'When the island opens' });
        const startPageRow = trackBackend(new Adw.ComboRow({
            title: 'Opens on',
            subtitle: 'Default tab when not remembering the last page',
            model: new Gtk.StringList({ strings: TAB_DEFS.map(t => t.title) }),
        }));
        const rememberRow = trackBackend(new Adw.SwitchRow({
            title: 'Open where you left off',
            subtitle: 'Restore the page you last had open',
        }));
        rememberRow.connect('notify::active', () => {
            startPageRow.sensitive = connected && !rememberRow.active;
            sendSetting('remember_page', rememberRow.active);
        });
        startPageRow.connect('notify::selected', () => {
            const def = TAB_DEFS[startPageRow.selected];
            if (def)
                sendSetting('start_page', def.id);
        });
        bindings.set('remember_page', v => {
            rememberRow.active = Boolean(v);
            startPageRow.sensitive = connected && !rememberRow.active;
        });
        bindings.set('start_page', v => {
            const idx = TAB_DEFS.findIndex(t => t.id === v);
            if (idx >= 0)
                startPageRow.selected = idx;
        });
        openPageGroup.add(rememberRow);
        openPageGroup.add(startPageRow);
        tabsPage.add(openPageGroup);

        const tabsGroup = new Adw.PreferencesGroup({ title: 'Tabs in the island' });
        for (const def of TAB_DEFS) {
            const row = new Adw.SwitchRow({
                title: def.title,
                subtitle: def.subtitle,
            });
            tabRows.set(def.id, row);
            settings.bind(def.schema, row, 'active', Gio.SettingsBindFlags.DEFAULT);
            row.connect('notify::active', () => {
                sendSetting('hidden_tabs', computeHiddenTabs());
            });
            tabsGroup.add(row);
        }
        bindings.set('hidden_tabs', v => {
            if (Array.isArray(v))
                lastHiddenTabs = v.map(String);
        });
        const clipboardRow = new Adw.SwitchRow({
            title: 'Clipboard history',
            subtitle: 'Opt-in, memory-only text clipboard history while unlocked',
        });
        settings.bind('clipboard-history', clipboardRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        tabsGroup.add(clipboardRow);
        tabsPage.add(tabsGroup);
        window.add(tabsPage);

        // ---- Focus ----
        const focusPage = new Adw.PreferencesPage({
            title: 'Focus',
            icon_name: 'alarm-symbolic',
        });

        const lengthsGroup = new Adw.PreferencesGroup({ title: 'Lengths' });

        const focusMinRow = trackBackend(makeSpinRow({
            title: 'Focus (min)',
            lower: 1,
            upper: 180,
            step: 5,
            page: 10,
        }));
        focusMinRow.connect('notify::value', () => sendSetting('focus_cfg_focus_min', Math.round(focusMinRow.value)));
        bindings.set('focus_cfg_focus_min', v => {
            focusMinRow.value = Math.max(1, Math.min(180, Number(v) || 25));
        });
        lengthsGroup.add(focusMinRow);

        const shortMinRow = trackBackend(makeSpinRow({
            title: 'Short break (min)',
            lower: 1,
            upper: 60,
            step: 1,
            page: 5,
        }));
        shortMinRow.connect('notify::value', () => sendSetting('focus_cfg_short_min', Math.round(shortMinRow.value)));
        bindings.set('focus_cfg_short_min', v => {
            shortMinRow.value = Math.max(1, Math.min(60, Number(v) || 5));
        });
        lengthsGroup.add(shortMinRow);

        const longMinRow = trackBackend(makeSpinRow({
            title: 'Long break (min)',
            lower: 1,
            upper: 120,
            step: 5,
            page: 10,
        }));
        longMinRow.connect('notify::value', () => sendSetting('focus_cfg_long_min', Math.round(longMinRow.value)));
        bindings.set('focus_cfg_long_min', v => {
            longMinRow.value = Math.max(1, Math.min(120, Number(v) || 15));
        });
        lengthsGroup.add(longMinRow);

        const longEveryRow = trackBackend(makeSpinRow({
            title: 'Long break after (sessions)',
            subtitle: 'Focus sessions before a long break (0 disables long breaks)',
            lower: 0,
            upper: 12,
            step: 1,
            page: 2,
        }));
        longEveryRow.connect('notify::value', () => sendSetting('focus_long_every', Math.round(longEveryRow.value)));
        bindings.set('focus_long_every', v => {
            longEveryRow.value = Math.max(0, Math.min(12, Number(v) || 4));
        });
        lengthsGroup.add(longEveryRow);
        focusPage.add(lengthsGroup);

        const autoGroup = new Adw.PreferencesGroup({ title: 'Starting by itself' });
        const autoBreaksRow = trackBackend(new Adw.SwitchRow({
            title: 'Breaks',
            subtitle: 'A break starts when a focus session ends',
        }));
        autoBreaksRow.connect('notify::active', () => sendSetting('focus_auto_breaks', autoBreaksRow.active));
        bindings.set('focus_auto_breaks', v => {
            autoBreaksRow.active = Boolean(v);
        });
        autoGroup.add(autoBreaksRow);

        const autoFocusRow = trackBackend(new Adw.SwitchRow({
            title: 'Focus sessions',
            subtitle: 'The next session starts when a break ends',
        }));
        autoFocusRow.connect('notify::active', () => sendSetting('focus_auto_focus', autoFocusRow.active));
        bindings.set('focus_auto_focus', v => {
            autoFocusRow.active = Boolean(v);
        });
        autoGroup.add(autoFocusRow);
        focusPage.add(autoGroup);
        window.add(focusPage);

        // ---- Caffeine ----
        const caffeinePage = new Adw.PreferencesPage({
            title: 'Caffeine',
            icon_name: 'my-caffeine-on-symbolic',
        });

        const lastCallGroup = new Adw.PreferencesGroup({ title: 'Last call' });

        const bedtimeRow = trackBackend(new Adw.ComboRow({
            title: 'Bedtime',
            subtitle: 'When you usually go to sleep',
            model: new Gtk.StringList({ strings: BEDTIME_LABELS }),
        }));
        bedtimeRow.connect('notify::selected', () => {
            const min = BEDTIME_MINUTES[bedtimeRow.selected];
            if (min !== undefined)
                sendSetting('caffeine_bedtime_min', min);
        });
        bindings.set('caffeine_bedtime_min', v => {
            const idx = nearestIndex(BEDTIME_MINUTES, Number(v) || 23 * 60);
            bedtimeRow.selected = idx;
        });
        lastCallGroup.add(bedtimeRow);

        const halfLifeRow = trackBackend(new Adw.ComboRow({
            title: 'Half-life',
            subtitle: 'Most adults: 2 to 10 hours',
            model: new Gtk.StringList({ strings: HALF_LIFE_LABELS }),
        }));
        halfLifeRow.connect('notify::selected', () => {
            const h = HALF_LIVES[halfLifeRow.selected];
            if (h !== undefined)
                sendSetting('caffeine_half_life', h);
        });
        bindings.set('caffeine_half_life', v => {
            halfLifeRow.selected = nearestIndex(HALF_LIVES, Number(v) || 5.0);
        });
        lastCallGroup.add(halfLifeRow);

        const bedLimitRow = trackBackend(makeSpinRow({
            title: 'Left at bedtime (mg)',
            subtitle: 'Last call triggers when more than this remains at bedtime',
            lower: 10,
            upper: 80,
            step: 5,
            page: 10,
        }));
        bedLimitRow.connect('notify::value', () => sendSetting('caffeine_bed_limit_mg', Math.round(bedLimitRow.value)));
        bindings.set('caffeine_bed_limit_mg', v => {
            bedLimitRow.value = Math.max(10, Math.min(80, Number(v) || 35));
        });
        lastCallGroup.add(bedLimitRow);

        const remindRow = trackBackend(new Adw.SwitchRow({
            title: 'Remind me before last call',
            subtitle: 'On the island, 30 minutes before',
        }));
        remindRow.connect('notify::active', () => sendSetting('caffeine_remind', remindRow.active));
        bindings.set('caffeine_remind', v => {
            remindRow.active = Boolean(v);
        });
        lastCallGroup.add(remindRow);
        caffeinePage.add(lastCallGroup);

        const dayLimitGroup = new Adw.PreferencesGroup();
        const dayLimitRow = trackBackend(makeSpinRow({
            title: 'Day limit (mg)',
            subtitle: '400 mg a day for healthy adults, 200 mg in pregnancy',
            lower: 100,
            upper: 1000,
            step: 50,
            page: 100,
        }));
        dayLimitRow.connect('notify::value', () => sendSetting('caffeine_day_limit_mg', Math.round(dayLimitRow.value)));
        bindings.set('caffeine_day_limit_mg', v => {
            dayLimitRow.value = Math.max(100, Math.min(1000, Number(v) || 400));
        });
        dayLimitGroup.add(dayLimitRow);
        caffeinePage.add(dayLimitGroup);
        window.add(caffeinePage);

        // ---- About ----
        const aboutPage = new Adw.PreferencesPage({
            title: 'About',
            icon_name: 'dialog-information-symbolic',
        });

        const infoGroup = new Adw.PreferencesGroup({
            title: 'Cutie for Linux',
            description: 'Independent Linux port for Ubuntu / GNOME Wayland. Originally built for Windows and macOS by Jatevo Labs (Oyenza Studio / Oyen Poni) under the MIT License; modified and maintained for Linux by Stiwart.',
        });
        const aboutVersionRow = new Adw.ActionRow({
            title: 'Version',
            subtitle: '0.2.34 (Protocol v1.0)',
        });
        const aboutCheckBtn = trackBackend(makeLinkButton('Check now', () => {
            aboutCheckBtn.label = 'Checking...';
            aboutCheckBtn.sensitive = false;
            client?.executeCommand('settings.check_update', {}, (ok, _code, msg) => {
                aboutCheckBtn.sensitive = connected;
                aboutCheckBtn.label = ok ? 'Check now' : 'Retry';
                aboutVersionRow.subtitle = msg || (ok ? 'Up to date' : 'Could not check GitHub');
            });
        }));
        bindings.set('update_status', v => {
            if (typeof v === 'string' && v)
                aboutVersionRow.subtitle = v;
        });
        aboutVersionRow.add_suffix(aboutCheckBtn);
        infoGroup.add(aboutVersionRow);

        const upstreamRow = new Adw.ActionRow({
            title: 'Original project (Windows / macOS)',
            subtitle: 'Created by Jatevo Labs (studio.oyenza.com)',
        });
        const upstreamBtn = makeLinkButton('GitHub', () => {
            Gio.AppInfo.launch_default_for_uri('https://github.com/lucacadalora/oyenza-studio', null);
        });
        upstreamRow.add_suffix(upstreamBtn);
        upstreamRow.activatable_widget = upstreamBtn;
        infoGroup.add(upstreamRow);

        const linuxPortRow = new Adw.ActionRow({
            title: 'Linux port (maintained by Stiwart)',
            subtitle: 'Ubuntu / GNOME Shell Wayland releases and source',
        });
        const linuxPortBtn = makeLinkButton('GitHub', () => {
            Gio.AppInfo.launch_default_for_uri('https://github.com/STIWARTs/Island', null);
        });
        linuxPortRow.add_suffix(linuxPortBtn);
        linuxPortRow.activatable_widget = linuxPortBtn;
        infoGroup.add(linuxPortRow);

        const licenseRow = new Adw.ActionRow({
            title: 'License',
            subtitle: 'MIT License — Copyright (c) 2026 Jatevo Labs; Copyright (c) 2026 Stiwart',
        });
        const licenseBtn = makeLinkButton('MIT', () => {
            Gio.AppInfo.launch_default_for_uri('https://github.com/STIWARTs/Island/blob/main/LICENSE', null);
        });
        licenseRow.add_suffix(licenseBtn);
        licenseRow.activatable_widget = licenseBtn;
        infoGroup.add(licenseRow);

        const notesRow = new Adw.ActionRow({
            title: 'Release notes',
            subtitle: 'Linux releases and changes on GitHub',
        });
        const notesBtn = makeLinkButton('Open', () => {
            Gio.AppInfo.launch_default_for_uri('https://github.com/STIWARTs/Island/releases', null);
        });
        notesRow.add_suffix(notesBtn);
        notesRow.activatable_widget = notesBtn;
        infoGroup.add(notesRow);

        const lrclibRow = new Adw.ActionRow({
            title: 'Lyrics',
            subtitle: 'Synced lyrics format compatible with LRCLIB',
        });
        const lrclibBtn = makeLinkButton('lrclib.net', () => {
            Gio.AppInfo.launch_default_for_uri('https://lrclib.net', null);
        });
        lrclibRow.add_suffix(lrclibBtn);
        lrclibRow.activatable_widget = lrclibBtn;
        infoGroup.add(lrclibRow);
        aboutPage.add(infoGroup);

        const filesGroup = new Adw.PreferencesGroup({ title: 'Files' });
        const settingsFileRow = trackBackend(new Adw.ActionRow({
            title: 'Settings file',
            subtitle: 'settings.json, the same settings as a file',
        }));
        const openSettingsBtn = makeLinkButton('Open', () => {
            client?.executeCommand('settings.open_config', {});
        });
        settingsFileRow.add_suffix(openSettingsBtn);
        settingsFileRow.activatable_widget = openSettingsBtn;
        filesGroup.add(settingsFileRow);

        const dataDirRow = trackBackend(new Adw.ActionRow({
            title: 'Data folder',
            subtitle: 'Tasks, the Shelf, and Focus history',
        }));
        const openDataBtn = makeLinkButton('Open', () => {
            client?.executeCommand('settings.open_data', {});
        });
        dataDirRow.add_suffix(openDataBtn);
        dataDirRow.activatable_widget = openDataBtn;
        filesGroup.add(dataDirRow);
        aboutPage.add(filesGroup);
        window.add(aboutPage);

        // ---- Connect to backend over session D-Bus ----
        const applyPatch = patch => {
            syncing = true;
            try {
                for (const [k, v] of Object.entries(patch)) {
                    const fn = bindings.get(k);
                    if (fn)
                        fn(v);
                }
            } finally {
                syncing = false;
            }
        };

        try {
            const xml = loadInterfaceXml(this.dir);
            client = new CutieDBusClient(xml, {
                onStatus: (status, message) => {
                    if (status === 'ready') {
                        setBackendSensitive(true);
                        statusRow.subtitle = 'Connected to Cutie backend';
                    } else {
                        setBackendSensitive(false);
                        statusRow.subtitle = message || 'Backend offline (start cutie.service)';
                    }
                },
                onSnapshot: snapshot => {
                    setBackendSensitive(true);
                    statusRow.title = `Version ${snapshot.app_version || '0.2.34'}`;
                    statusRow.subtitle = `Connected  |  Protocol v${snapshot.protocol_major ?? 1}.${snapshot.protocol_minor ?? 0}`;
                    applyPatch(snapshot);
                    startPageRow.sensitive = connected && !rememberRow.active;
                },
                onStateChanged: patch => {
                    applyPatch(patch);
                },
            });
            client.start();
        } catch (err) {
            statusRow.subtitle = `D-Bus unavailable: ${err.message}`;
        }

        window.connect('close-request', () => {
            if (monitorList && monitorChangedId !== 0) {
                monitorList.disconnect(monitorChangedId);
                monitorChangedId = 0;
            }
            if (client) {
                client.destroy();
                client = null;
            }
            return false;
        });
    }
}
