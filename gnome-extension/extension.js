// Cutie GNOME Shell Extension
// Dynamic Island for GNOME Shell 50+

import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';
import Gio from 'gi://Gio';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';

const DBUS_NAME = 'com.oyenza.Cutie';
const DBUS_PATH = '/com/oyenza/Cutie';
const DBUS_IFACE = 'com.oyenza.Cutie1';

// D-Bus interface XML
const CutieInterface = `
<node>
  <interface name="com.oyenza.Cutie1">
    <method name="GetVersion">
      <arg name="major" type="u" direction="out"/>
      <arg name="minor" type="u" direction="out"/>
      <arg name="patch" type="u" direction="out"/>
    </method>
    <method name="GetState">
      <arg name="state" type="a{sv}" direction="out"/>
    </method>
    <method name="ExecuteCommand">
      <arg name="command" type="s" direction="in"/>
      <arg name="args" type="a{sv}" direction="in"/>
      <arg name="success" type="b" direction="out"/>
      <arg name="error" type="s" direction="out"/>
    </method>
    <method name="SetExpanded">
      <arg name="expanded" type="b" direction="in"/>
    </method>
    <signal name="StateChanged">
      <arg name="changes" type="a{sv}"/>
    </signal>
    <signal name="ActivityChanged">
      <arg name="activity" type="s"/>
      <arg name="data" type="a{sv}"/>
    </signal>
    <property name="IsRunning" type="b" access="read"/>
    <property name="CurrentActivity" type="s" access="read"/>
    <property name="IsExpanded" type="b" access="readwrite"/>
  </interface>
</node>
`;

const CutieProxy = Gio.DBusProxy.makeProxyWrapper(CutieInterface);

// Island actor widget
const IslandActor = GObject.registerClass(
class IslandActor extends St.BoxLayout {
    _init() {
        super._init({
            style_class: 'cutie-island',
            vertical: false,
            reactive: true,
            can_focus: true,
            track_hover: true,
        });

        // Initial size (collapsed)
        this.set_width(120);
        this.set_height(38);

        // Create content
        this._label = new St.Label({
            text: 'Cutie',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this.add_child(this._label);

        // Track expansion state
        this._expanded = false;
        this._hoverTimeout = null;
        this._closeTimeout = null;

        // Connect hover events
        this.connect('enter-event', this._onEnter.bind(this));
        this.connect('leave-event', this._onLeave.bind(this));
    }

    _onEnter() {
        // Cancel any pending close
        if (this._closeTimeout) {
            GLib.source_remove(this._closeTimeout);
            this._closeTimeout = null;
        }

        // Schedule expansion after hover delay
        if (!this._expanded && !this._hoverTimeout) {
            this._hoverTimeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 500, () => {
                this._expand();
                this._hoverTimeout = null;
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    _onLeave() {
        // Cancel pending expansion
        if (this._hoverTimeout) {
            GLib.source_remove(this._hoverTimeout);
            this._hoverTimeout = null;
        }

        // Schedule collapse after close delay
        if (this._expanded && !this._closeTimeout) {
            this._closeTimeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 300, () => {
                this._collapse();
                this._closeTimeout = null;
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    _expand() {
        if (this._expanded)
            return;

        this._expanded = true;
        
        // Animate expansion
        this.ease({
            width: 620,
            height: 400,
            duration: 200,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });

        this._label.text = 'Cutie (Expanded)';
    }

    _collapse() {
        if (!this._expanded)
            return;

        this._expanded = false;

        // Animate collapse
        this.ease({
            width: 120,
            height: 38,
            duration: 200,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });

        this._label.text = 'Cutie';
    }

    updateState(state) {
        // Update island based on backend state
        const activity = state['activity']?.unpack() || 'idle';
        const running = state['running']?.unpack() || false;

        if (!this._expanded) {
            if (running) {
                this._label.text = `Cutie: ${activity}`;
            } else {
                this._label.text = 'Cutie (Backend offline)';
            }
        }
    }

    destroy() {
        // Clean up timers
        if (this._hoverTimeout) {
            GLib.source_remove(this._hoverTimeout);
            this._hoverTimeout = null;
        }
        if (this._closeTimeout) {
            GLib.source_remove(this._closeTimeout);
            this._closeTimeout = null;
        }

        super.destroy();
    }
});

// Main extension class
export default class CutieExtension {
    constructor() {
        this._island = null;
        this._proxy = null;
        this._stateChangedId = null;
        this._updateTimeout = null;
    }

    enable() {
        log('Cutie: Enabling extension');

        // Create island actor
        this._island = new IslandActor();

        // Add to top center of panel
        Main.panel._centerBox.insert_child_at_index(this._island, 0);

        // Connect to D-Bus
        this._connectDBus();

        // Start periodic updates
        this._scheduleUpdate();

        log('Cutie: Extension enabled');
    }

    disable() {
        log('Cutie: Disabling extension');

        // Remove periodic updates
        if (this._updateTimeout) {
            GLib.source_remove(this._updateTimeout);
            this._updateTimeout = null;
        }

        // Disconnect D-Bus
        if (this._stateChangedId) {
            this._proxy.disconnectSignal(this._stateChangedId);
            this._stateChangedId = null;
        }
        this._proxy = null;

        // Remove island from panel
        if (this._island) {
            this._island.destroy();
            this._island = null;
        }

        log('Cutie: Extension disabled');
    }

    _connectDBus() {
        try {
            this._proxy = new CutieProxy(
                Gio.DBus.session,
                DBUS_NAME,
                DBUS_PATH,
                (proxy, error) => {
                    if (error) {
                        log(`Cutie: Failed to connect to backend: ${error.message}`);
                        return;
                    }

                    log('Cutie: Connected to backend');

                    // Listen for state changes
                    this._stateChangedId = this._proxy.connectSignal(
                        'StateChanged',
                        this._onStateChanged.bind(this)
                    );

                    // Get initial state
                    this._updateState();
                }
            );
        } catch (e) {
            log(`Cutie: Error connecting to D-Bus: ${e.message}`);
        }
    }

    _updateState() {
        if (!this._proxy)
            return;

        try {
            this._proxy.GetStateRemote((result, error) => {
                if (error) {
                    log(`Cutie: Failed to get state: ${error.message}`);
                    return;
                }

                const [state] = result;
                if (this._island)
                    this._island.updateState(state);
            });
        } catch (e) {
            log(`Cutie: Error getting state: ${e.message}`);
        }
    }

    _onStateChanged(proxy, sender, [changes]) {
        log('Cutie: State changed');
        if (this._island)
            this._island.updateState(changes);
    }

    _scheduleUpdate() {
        // Update state every 5 seconds
        this._updateTimeout = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 5, () => {
            this._updateState();
            return GLib.SOURCE_CONTINUE;
        });
    }
}
