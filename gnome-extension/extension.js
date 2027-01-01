// Cutie GNOME Shell 50 Extension (Wayland).
// Mounts the island on Main.layoutManager chrome above the top panel and
// connects asynchronously to the Cutie Rust backend over session D-Bus.

import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import St from 'gi://St';

import { Extension } from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import { CutieDBusClient, loadInterfaceXml } from './dbusClient.js';
import { IslandActor } from './islandActor.js';
import {
    clampPositionX,
    computeIslandCenterX,
    resolveMonitor,
} from './monitorHelpers.js';

export default class CutieExtension extends Extension {
    constructor(metadata) {
        super(metadata);
        this._island = null;
        this._client = null;
        this._settings = null;
        this._settingsChangedId = 0;
        this._monitorsChangedId = 0;
        this._workareasChangedId = 0;
        this._selectionChangedId = 0;
        this._clipboardEnabled = false;
        this._chromeAdded = false;
        this._trackFullscreen = true;
        this._monitorPrefs = {
            mode: 'primary',
            connector: '',
            center: '',
            positionX: 0.5,
        };
    }

    enable() {
        this._settings = this.getSettings();
        this._trackFullscreen = this._settings.get_boolean('hide-in-fullscreen');

        this._island = new IslandActor(this.dir, {
            onExpandedChanged: expanded => {
                this._client?.setUiState('expanded', GLib.Variant.new_boolean(expanded));
            },
            onPageChanged: page => {
                this._client?.setUiState('active_page', GLib.Variant.new_string(page));
            },
            onCommand: (command, args, callback) => {
                this._client?.executeCommand(command, args, callback);
            },
            onOpenSettings: () => {
                try {
                    this.openPreferences();
                } catch (err) {
                    console.error(`Cutie: failed to open preferences: ${err.message}`);
                }
            },
            onPrefChanged: (key, value) => {
                if (!this._settings)
                    return;
                if (typeof value === 'boolean')
                    this._settings.set_boolean(key, value);
                else if (typeof value === 'string')
                    this._settings.set_string(key, value);
                else if (typeof value === 'number')
                    this._settings.set_int(key, Math.trunc(value));
            },
        });

        this._applyPreferences();
        this._settingsChangedId = this._settings.connect(
            'changed',
            () => this._applyPreferences()
        );

        Main.layoutManager.addChrome(this._island, {
            affectsStruts: false,
            trackFullscreen: this._trackFullscreen,
        });
        this._chromeAdded = true;

        this._placeIsland();
        Main.layoutManager.uiGroup.set_child_above_sibling(this._island, null);

        this._monitorsChangedId = Main.layoutManager.connect(
            'monitors-changed',
            () => this._placeIsland()
        );
        this._workareasChangedId = global.display.connect(
            'workareas-changed',
            () => this._placeIsland()
        );

        try {
            const xml = loadInterfaceXml(this.dir);
            this._client = new CutieDBusClient(xml, {
                onStatus: (status, message) => this._island?.setStatus(status, message),
                onSnapshot: snapshot => {
                    this._hydrateMonitorFromBackend(snapshot);
                    this._island?.applySnapshot(snapshot);
                },
                onStateChanged: patch => this._island?.applySnapshot(patch),
                onCapabilities: caps => this._island?.setCapabilities(caps),
            });
            this._client.start();
        } catch (err) {
            console.error(`Cutie: failed to initialize D-Bus client: ${err.message}`);
            this._island.setStatus('error', 'Failed to load D-Bus interface');
        }
    }

    disable() {
        if (this._settings && this._settingsChangedId !== 0) {
            this._settings.disconnect(this._settingsChangedId);
            this._settingsChangedId = 0;
        }
        this._settings = null;

        if (this._monitorsChangedId !== 0) {
            Main.layoutManager.disconnect(this._monitorsChangedId);
            this._monitorsChangedId = 0;
        }
        if (this._workareasChangedId !== 0) {
            global.display.disconnect(this._workareasChangedId);
            this._workareasChangedId = 0;
        }
        this._setClipboardWatch(false);

        if (this._client) {
            this._client.destroy();
            this._client = null;
        }

        if (this._island) {
            if (this._chromeAdded) {
                Main.layoutManager.removeChrome(this._island);
                this._chromeAdded = false;
            }
            this._island.destroy();
            this._island = null;
        }
    }

    _applyPreferences() {
        if (!this._settings || !this._island)
            return;
        const hideFullscreen = this._settings.get_boolean('hide-in-fullscreen');
        if (this._chromeAdded && hideFullscreen !== this._trackFullscreen) {
            this._trackFullscreen = hideFullscreen;
            Main.layoutManager.removeChrome(this._island);
            Main.layoutManager.addChrome(this._island, {
                affectsStruts: false,
                trackFullscreen: this._trackFullscreen,
            });
            Main.layoutManager.uiGroup.set_child_above_sibling(this._island, null);
        }
        this._monitorPrefs = {
            mode: this._settings.get_string('monitor-mode'),
            connector: this._settings.get_string('monitor-connector'),
            center: this._settings.get_string('monitor-center'),
            positionX: clampPositionX(this._settings.get_double('island-position-x')),
        };
        this._island.applyPreferences({
            hoverOpenDelayMs: this._settings.get_int('hover-open-delay-ms'),
            collapseDelayMs: this._settings.get_int('collapse-delay-ms'),
            expandedWidth: this._settings.get_int('expanded-width'),
            hideInFullscreen: hideFullscreen,
            reducedMotion: this._settings.get_boolean('reduced-motion'),
            theme: this._settings.get_string('theme'),
            idleStyle: this._settings.get_string('idle-style'),
            showMusicTab: this._settings.get_boolean('show-music-tab'),
            showTodayTab: this._settings.get_boolean('show-today-tab'),
            showShelfTab: this._settings.get_boolean('show-shelf-tab'),
            showTasksTab: this._settings.get_boolean('show-tasks-tab'),
            showFocusTab: this._settings.get_boolean('show-focus-tab'),
            showSystemTab: this._settings.get_boolean('show-system-tab'),
            showCaffeineTab: this._settings.get_boolean('show-caffeine-tab'),
            clipboardHistory: this._settings.get_boolean('clipboard-history'),
        });
        this._setClipboardWatch(this._settings.get_boolean('clipboard-history'));
        this._placeIsland();
    }

    _setClipboardWatch(enabled) {
        const want = Boolean(enabled);
        if (want === this._clipboardEnabled)
            return;
        this._clipboardEnabled = want;
        const selection = global.display?.get_selection?.();
        if (!selection)
            return;
        if (want) {
            this._selectionChangedId = selection.connect(
                'owner-changed',
                (_sel, selectionType, _source) => {
                    if (selectionType !== Meta.SelectionType.SELECTION_CLIPBOARD)
                        return;
                    if (!this._clipboardEnabled || Main.sessionMode.isLocked)
                        return;
                    St.Clipboard.get_default().get_text(
                        St.ClipboardType.CLIPBOARD,
                        (_clip, text) => {
                            if (!this._clipboardEnabled || Main.sessionMode.isLocked)
                                return;
                            const val = (text || '').trim();
                            if (val && val.length <= 4096)
                                this._island?.pushClipboardItem(val);
                        }
                    );
                }
            );
        } else {
            if (this._selectionChangedId !== 0) {
                selection.disconnect(this._selectionChangedId);
                this._selectionChangedId = 0;
            }
            this._island?.clearClipboardHistory();
        }
    }

    _hydrateMonitorFromBackend(snapshot) {
        if (!this._settings || !snapshot)
            return;
        const mode = this._settings.get_string('monitor-mode');
        const center = this._settings.get_string('monitor-center');
        if (mode === 'primary' && !center && typeof snapshot.island_monitor === 'string' && snapshot.island_monitor.trim()) {
            this._settings.set_string('monitor-center', snapshot.island_monitor.trim());
            this._settings.set_string('monitor-mode', 'connector');
            if (typeof snapshot.island_x === 'number' && Number.isFinite(snapshot.island_x))
                this._settings.set_double('island-position-x', clampPositionX(snapshot.island_x));
        }
    }

    _getMonitorForConnector(connector) {
        if (!connector)
            return -1;
        try {
            const manager = global.backend?.get_monitor_manager?.();
            if (manager && typeof manager.get_monitor_for_connector === 'function')
                return manager.get_monitor_for_connector(connector);
        } catch (_err) {
            // Fall back to saved center matching in resolveMonitor.
        }
        return -1;
    }

    _placeIsland() {
        if (!this._island)
            return;
        const monitors = Main.layoutManager.monitors || [];
        const primaryIndex = Main.layoutManager.primaryIndex ?? 0;
        let pointer = null;
        if (this._monitorPrefs.mode === 'cursor') {
            try {
                const [px, py] = global.get_pointer();
                pointer = { x: px, y: py };
            } catch (_err) {
                pointer = null;
            }
        }
        const monitor = resolveMonitor(
            monitors,
            primaryIndex,
            this._monitorPrefs,
            conn => this._getMonitorForConnector(conn),
            pointer
        ) || Main.layoutManager.primaryMonitor;
        if (!monitor)
            return;
        const panelHeight = Main.panel && Main.panel.height > 0
            ? Math.round(Main.panel.height)
            : 30;
        const bounds = { x: monitor.x, y: monitor.y, width: monitor.width, height: monitor.height };
        const centerX = computeIslandCenterX(bounds, this._monitorPrefs.positionX, 84);
        const topY = monitor.y;
        this._island.setAnchor(centerX, topY, panelHeight, bounds, this._monitorPrefs.positionX);
        Main.layoutManager.uiGroup.set_child_above_sibling(this._island, null);
    }
}
