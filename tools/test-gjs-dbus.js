// Integration test: drives CutieDBusClient in GJS against the live Rust backend.
// Run under dbus-run-session via tools/test-linux-extension.sh.

import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import { CutieDBusClient, loadInterfaceXml } from '../gnome-extension/dbusClient.js';

const extDir = Gio.File.new_for_path('gnome-extension');
const xml = loadInterfaceXml(extDir);

const loop = new GLib.MainLoop(null, false);
const seen = {
    ready: false,
    snapshot: false,
    capabilities: false,
    statePatchExpanded: false,
    pingOk: false,
    offlineAfterQuit: false,
};

let quitSent = false;
const fail = msg => {
    printerr(`FAIL: ${msg}`);
    loop.quit();
    imports.system.exit(1);
};

const timeoutId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 8, () => {
    fail(`Timed out waiting for D-Bus flow. seen=${JSON.stringify(seen)}`);
    return GLib.SOURCE_REMOVE;
});

const client = new CutieDBusClient(xml, {
    onStatus: (status, message) => {
        print(`  status: ${status}${message ? ` (${message})` : ''}`);
        if (status === 'ready')
            seen.ready = true;
        if (status === 'offline' && quitSent) {
            seen.offlineAfterQuit = true;
            GLib.source_remove(timeoutId);
            client.destroy();
            loop.quit();
        }
    },
    onSnapshot: snapshot => {
        if (!snapshot.clock_text || snapshot.protocol_major !== 1)
            fail(`Invalid snapshot: ${JSON.stringify(snapshot)}`);
        seen.snapshot = true;
        print(`  snapshot: clock=${snapshot.clock_text} date=${snapshot.date_text}`);
        client.setUiState('expanded', GLib.Variant.new_boolean(true));
    },
    onCapabilities: caps => {
        if (caps.clock !== true)
            fail(`Expected clock capability true, got ${JSON.stringify(caps)}`);
        seen.capabilities = true;
    },
    onStateChanged: patch => {
        print(`  stateChanged: ${JSON.stringify(patch)}`);
        if (patch.expanded === true) {
            seen.statePatchExpanded = true;
            client.executeCommand('ping', {}, (ok, code, msg) => {
                if (!ok || code !== '' || msg !== 'pong')
                    fail(`ping failed: ok=${ok} code=${code} msg=${msg}`);
                seen.pingOk = true;
                print('  ping: pong');
                quitSent = true;
                client.executeCommand('quit', {});
            });
        }
    },
});

client.start();
loop.run();

for (const [k, v] of Object.entries(seen)) {
    if (!v)
        fail(`Missing check: ${k}`);
}
print('All GJS async D-Bus client checks passed.');
