// Cutie GNOME Shell 50 Extension (Wayland).
// Mounts the island actor on Main.layoutManager chrome so the top panel layout
// is never distorted, and connects asynchronously to the Cutie Rust backend
// over the user session D-Bus.

import GLib from 'gi://GLib';

import { Extension } from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import { CutieDBusClient, loadInterfaceXml } from './dbusClient.js';
import { IslandActor } from './islandActor.js';

export default class CutieExtension extends Extension {
    constructor(metadata) {
        super(metadata);
        this._island = null;
        this._client = null;
        this._settings = null;
        this._settingsChangedId = 0;
        this._monitorsChangedId = 0;
        this._workareasChangedId = 0;
    }

    enable() {
        this._settings = this.getSettings();

        this._island = new IslandActor({
            onExpandedChanged: expanded => {
                this._client?.setUiState('expanded', GLib.Variant.new_boolean(expanded));
            },
            onPageChanged: page => {
                this._client?.setUiState('active_page', GLib.Variant.new_string(page));
            },
            onCommand: (command, args) => {
                this._client?.executeCommand(command, args);
            },
        });

        this._applyPreferences();
        this._settingsChangedId = this._settings.connect(
            'changed',
            () => this._applyPreferences()
        );

        Main.layoutManager.addChrome(this._island, {
            affectsStruts: false,
            trackFullscreen: true,
        });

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
                onSnapshot: snapshot => this._island?.applySnapshot(snapshot),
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

        if (this._client) {
            this._client.destroy();
            this._client = null;
        }

        if (this._island) {
            Main.layoutManager.removeChrome(this._island);
            this._island.destroy();
            this._island = null;
        }
    }

    _applyPreferences() {
        if (!this._settings || !this._island)
            return;
        this._island.applyPreferences({
            hoverOpenDelayMs: this._settings.get_int('hover-open-delay-ms'),
            collapseDelayMs: this._settings.get_int('collapse-delay-ms'),
            reducedMotion: this._settings.get_boolean('reduced-motion'),
            theme: this._settings.get_string('theme'),
            showSystemTab: this._settings.get_boolean('show-system-tab'),
            showShelfTab: this._settings.get_boolean('show-shelf-tab'),
        });
    }

    _placeIsland() {
        if (!this._island)
            return;
        const monitor = Main.layoutManager.primaryMonitor;
        if (!monitor)
            return;
        const panelHeight = Main.panel && Main.panel.height > 0
            ? Math.round(Main.panel.height)
            : 32;
        const centerX = monitor.x + monitor.width / 2;
        const topY = monitor.y;
        this._island.setAnchor(centerX, topY, panelHeight);
        Main.layoutManager.uiGroup.set_child_above_sibling(this._island, null);
    }
}
