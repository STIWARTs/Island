// Integration test: drives CutieDBusClient in GJS against the live Rust backend.
// Covers protocol negotiation, snapshot, Focus, Tasks, StateChanged signals, and shutdown.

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
    focusStarted: false,
    taskAdded: false,
    taskToggled: false,
    taskRemoved: false,
    pingOk: false,
    offlineAfterQuit: false,
};

let step = 0;
let addedTaskId = null;
let quitSent = false;

const fail = msg => {
    printerr(`FAIL: ${msg}`);
    loop.quit();
    imports.system.exit(1);
};

const timeoutId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 10, () => {
    fail(`Timed out waiting for D-Bus flow. step=${step} seen=${JSON.stringify(seen)}`);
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
        print(`  snapshot: clock=${snapshot.clock_text} focus=${snapshot.focus_text} tasks=${snapshot.tasks_open}`);
        step = 1;
        client.setUiState('expanded', GLib.Variant.new_boolean(true));
    },
    onCapabilities: caps => {
        if (caps.clock !== true || caps.focus !== true || caps.tasks !== true || caps.media !== true)
            fail(`Unexpected capabilities: ${JSON.stringify(caps)}`);
        seen.capabilities = true;
    },
    onStateChanged: patch => {
        if (step === 1 && patch.expanded === true) {
            seen.statePatchExpanded = true;
            step = 2;
            client.executeCommand('focus.start', {}, (ok, code, msg) => {
                if (!ok)
                    fail(`focus.start failed: ${code} ${msg}`);
            });
        } else if (step === 2 && patch.focus_running === true) {
            seen.focusStarted = true;
            print(`  focus running: ${patch.focus_phase} ${patch.focus_text}`);
            step = 3;
            client.executeCommand('focus.reset', {});
            client.executeCommand('task.add', { text: 'Verify Linux tasks' }, (ok, code, msg) => {
                if (!ok)
                    fail(`task.add failed: ${code} ${msg}`);
            });
        } else if (step === 3 && Array.isArray(patch.tasks_items) && patch.tasks_items.length === 1) {
            addedTaskId = patch.tasks_items[0].id;
            seen.taskAdded = true;
            print(`  task added: id=${addedTaskId} text=${patch.tasks_items[0].text}`);
            step = 4;
            client.executeCommand('task.toggle', { id: addedTaskId }, (ok, code, msg) => {
                if (!ok)
                    fail(`task.toggle failed: ${code} ${msg}`);
            });
        } else if (step === 4 && Array.isArray(patch.tasks_items) && patch.tasks_items[0]?.done === true) {
            seen.taskToggled = true;
            print(`  task toggled: done_today=${patch.tasks_done_today}`);
            step = 5;
            client.executeCommand('task.remove', { id: addedTaskId }, (ok, code, msg) => {
                if (!ok)
                    fail(`task.remove failed: ${code} ${msg}`);
            });
        } else if (step === 5 && Array.isArray(patch.tasks_items) && patch.tasks_items.length === 0) {
            seen.taskRemoved = true;
            print('  task removed');
            step = 6;
            client.executeCommand('ping', {}, (ok, code, msg) => {
                if (!ok || code !== '' || msg !== 'pong')
                    fail(`ping failed: ok=${ok} code=${code} msg=${msg}`);
                seen.pingOk = true;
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
print('All GJS async core-features D-Bus checks passed.');
