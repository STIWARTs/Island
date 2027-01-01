// Cutie D-Bus client for the user session bus.
// Event-driven via Gio.bus_watch_name; performs no polling and spawns no processes.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

export const DBUS_NAME = 'com.oyenza.Cutie';
export const DBUS_PATH = '/com/oyenza/Cutie';
export const DBUS_IFACE = 'com.oyenza.Cutie1';
export const EXPECTED_PROTOCOL_MAJOR = 1;
const CALL_TIMEOUT_MS = 3000;

/**
 * Load the interface introspection XML bundled in the extension directory.
 */
export function loadInterfaceXml(extensionDir) {
    const xmlFile = extensionDir.get_child('dbus').get_child('com.oyenza.Cutie1.xml');
    const [ok, bytes] = xmlFile.load_contents(null);
    if (!ok)
        throw new Error('Failed to load D-Bus introspection XML');
    const decoder = new TextDecoder('utf-8');
    return decoder.decode(bytes);
}

/**
 * Recursively unpack a GLib.Variant dictionary (a{sv}) into a plain JS object.
 */
export function unpackDictValues(raw) {
    const out = {};
    if (!raw)
        return out;
    if (typeof raw.recursiveUnpack === 'function')
        return raw.recursiveUnpack();
    for (const [key, value] of Object.entries(raw)) {
        out[key] = value && typeof value.recursiveUnpack === 'function'
            ? value.recursiveUnpack()
            : value;
    }
    return out;
}

export class CutieDBusClient {
    constructor(interfaceXml, callbacks) {
        this._xml = interfaceXml;
        this._proxyWrapper = Gio.DBusProxy.makeProxyWrapper(interfaceXml);
        this._callbacks = callbacks;

        this._watchId = 0;
        this._proxy = null;
        this._cancellable = null;
        this._startCancellable = null;
        this._signalIds = [];
        this._destroyed = false;
        this._generation = 0;
    }

    start() {
        if (this._watchId !== 0 || this._destroyed)
            return;

        this._watchId = Gio.bus_watch_name(
            Gio.BusType.SESSION,
            DBUS_NAME,
            Gio.BusNameWatcherFlags.NONE,
            () => this._onNameAppeared(),
            () => this._onNameVanished()
        );

        // Request standard D-Bus activation once if the backend is installed
        // as an activatable session service and not yet running.
        this._startCancellable = new Gio.Cancellable();
        Gio.DBus.session.call(
            'org.freedesktop.DBus',
            '/org/freedesktop/DBus',
            'org.freedesktop.DBus',
            'StartServiceByName',
            new GLib.Variant('(su)', [DBUS_NAME, 0]),
            new GLib.VariantType('(u)'),
            Gio.DBusCallFlags.NONE,
            CALL_TIMEOUT_MS,
            this._startCancellable,
            (_conn, res) => {
                if (this._destroyed)
                    return;
                try {
                    _conn.call_finish(res);
                } catch (err) {
                    if (!err.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                        console.debug(`Cutie: D-Bus activation unavailable: ${err.message}`);
                }
            }
        );
    }

    destroy() {
        this._destroyed = true;
        this._generation++;

        if (this._startCancellable) {
            this._startCancellable.cancel();
            this._startCancellable = null;
        }

        if (this._watchId !== 0) {
            Gio.bus_unwatch_name(this._watchId);
            this._watchId = 0;
        }

        this._teardownProxy();
    }

    _teardownProxy() {
        if (this._cancellable) {
            this._cancellable.cancel();
            this._cancellable = null;
        }

        if (this._proxy) {
            for (const id of this._signalIds)
                this._proxy.disconnectSignal(id);
            this._signalIds = [];
            this._proxy = null;
        }
    }

    _onNameAppeared() {
        if (this._destroyed)
            return;

        this._teardownProxy();
        const gen = ++this._generation;
        const cancellable = new Gio.Cancellable();
        this._cancellable = cancellable;

        this._proxyWrapper(
            Gio.DBus.session,
            DBUS_NAME,
            DBUS_PATH,
            (proxy, error) => {
                if (this._destroyed || gen !== this._generation)
                    return;

                if (error) {
                    this._callbacks.onStatus?.('error', `D-Bus proxy failed: ${error.message}`);
                    return;
                }

                this._proxy = proxy;
                this._proxy.set_default_timeout(CALL_TIMEOUT_MS);
                this._connectSignals(proxy, gen);
                this._negotiateProtocol(proxy, gen, cancellable);
            },
            cancellable
        );
    }

    _onNameVanished() {
        if (this._destroyed)
            return;

        this._generation++;
        this._teardownProxy();
        this._callbacks.onStatus?.('offline', 'Cutie backend is not running');
    }

    _connectSignals(proxy, gen) {
        this._signalIds.push(
            proxy.connectSignal('StateChanged', (_p, _sender, [patchRaw]) => {
                if (this._destroyed || gen !== this._generation)
                    return;
                this._callbacks.onStateChanged?.(unpackDictValues(patchRaw));
            })
        );

        this._signalIds.push(
            proxy.connectSignal('BackendStatus', (_p, _sender, [status, message]) => {
                if (this._destroyed || gen !== this._generation)
                    return;
                this._callbacks.onStatus?.(status, message);
            })
        );

        this._signalIds.push(
            proxy.connectSignal('FeatureAvailabilityChanged', (_p, _sender, [features]) => {
                if (this._destroyed || gen !== this._generation)
                    return;
                this._callbacks.onCapabilities?.(features ?? {});
            })
        );
    }

    _negotiateProtocol(proxy, gen, cancellable) {
        proxy.GetProtocolVersionRemote((result, error) => {
            if (this._destroyed || gen !== this._generation)
                return;

            if (error) {
                this._callbacks.onStatus?.('error', `Version check failed: ${error.message}`);
                return;
            }

            const [major, minor] = result;
            if (major !== EXPECTED_PROTOCOL_MAJOR) {
                this._callbacks.onStatus?.(
                    'incompatible',
                    `Backend protocol v${major}.${minor} is incompatible with extension v${EXPECTED_PROTOCOL_MAJOR}.x`
                );
                return;
            }

            this._callbacks.onStatus?.('ready', '');
            this.fetchSnapshot(gen, cancellable);
            this.fetchCapabilities(gen, cancellable);
        }, cancellable);
    }

    fetchSnapshot(gen = this._generation, cancellable = this._cancellable) {
        if (!this._proxy || this._destroyed)
            return;

        this._proxy.GetSnapshotRemote((result, error) => {
            if (this._destroyed || gen !== this._generation)
                return;
            if (error) {
                this._callbacks.onStatus?.('error', `Snapshot failed: ${error.message}`);
                return;
            }
            const [raw] = result;
            this._callbacks.onSnapshot?.(unpackDictValues(raw));
        }, cancellable);
    }

    fetchCapabilities(gen = this._generation, cancellable = this._cancellable) {
        if (!this._proxy || this._destroyed)
            return;

        this._proxy.GetCapabilitiesRemote((result, error) => {
            if (this._destroyed || gen !== this._generation)
                return;
            if (error)
                return;
            const [caps] = result;
            this._callbacks.onCapabilities?.(caps ?? {});
        }, cancellable);
    }

    setUiState(key, valueVariant) {
        if (!this._proxy || this._destroyed)
            return;

        this._proxy.SetUiStateRemote(key, valueVariant, (_result, error) => {
            if (error && !this._destroyed && !error.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                console.warn(`Cutie: SetUiState(${key}) failed: ${error.message}`);
        }, this._cancellable);
    }

    executeCommand(command, args = {}, callback = null) {
        if (!this._proxy || this._destroyed) {
            callback?.(false, 'offline', 'Backend is not running');
            return;
        }

        const packedArgs = {};
        for (const [k, v] of Object.entries(args)) {
            if (v instanceof GLib.Variant)
                packedArgs[k] = v;
            else if (typeof v === 'boolean')
                packedArgs[k] = GLib.Variant.new_boolean(v);
            else if (typeof v === 'number')
                packedArgs[k] = Number.isInteger(v)
                    ? GLib.Variant.new_int64(v)
                    : GLib.Variant.new_double(v);
            else if (typeof v === 'string')
                packedArgs[k] = GLib.Variant.new_string(v);
            else if (Array.isArray(v))
                packedArgs[k] = GLib.Variant.new_strv(v.map(item => String(item)));
        }

        this._proxy.ExecuteCommandRemote(command, packedArgs, (result, error) => {
            if (this._destroyed)
                return;
            if (error) {
                callback?.(false, 'dbus_error', error.message);
                return;
            }
            const [accepted, errorCode, message] = result;
            callback?.(accepted, errorCode, message);
        }, this._cancellable);
    }
}
