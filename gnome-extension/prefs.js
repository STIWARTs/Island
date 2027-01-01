// Cutie GNOME Shell Extension Preferences (GTK4 / Libadwaita).
// Note: Shell-only modules (St, Clutter, Meta, Shell) must never be imported here.

import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';

import { ExtensionPreferences } from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

export default class CutiePreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();

        const page = new Adw.PreferencesPage({
            title: 'General',
            icon_name: 'preferences-system-symbolic',
        });

        const behaviorGroup = new Adw.PreferencesGroup({
            title: 'Island Behavior',
            description: 'Control hover timing and motion preferences.',
        });

        const openDelayRow = new Adw.SpinRow({
            title: 'Hover open delay (ms)',
            subtitle: 'Time before the island expands on pointer hover',
            adjustment: new Gtk.Adjustment({
                lower: 50,
                upper: 2000,
                step_increment: 25,
                page_increment: 100,
            }),
        });
        settings.bind(
            'hover-open-delay-ms',
            openDelayRow,
            'value',
            Gio.SettingsBindFlags.DEFAULT
        );
        behaviorGroup.add(openDelayRow);

        const closeDelayRow = new Adw.SpinRow({
            title: 'Collapse delay (ms)',
            subtitle: 'Time before the island collapses after the pointer leaves',
            adjustment: new Gtk.Adjustment({
                lower: 100,
                upper: 2000,
                step_increment: 25,
                page_increment: 100,
            }),
        });
        settings.bind(
            'collapse-delay-ms',
            closeDelayRow,
            'value',
            Gio.SettingsBindFlags.DEFAULT
        );
        behaviorGroup.add(closeDelayRow);

        const motionRow = new Adw.SwitchRow({
            title: 'Reduce motion',
            subtitle: 'Disable island expand and collapse animations',
        });
        settings.bind(
            'reduced-motion',
            motionRow,
            'active',
            Gio.SettingsBindFlags.DEFAULT
        );
        behaviorGroup.add(motionRow);

        const themeModel = new Gtk.StringList({ strings: ['Classic', 'Minimal'] });
        const themeRow = new Adw.ComboRow({
            title: 'Theme',
            subtitle: 'Visual style of the resting and expanded island',
            model: themeModel,
        });
        const currentTheme = settings.get_string('theme');
        themeRow.selected = currentTheme === 'minimal' ? 1 : 0;
        themeRow.connect('notify::selected', () => {
            settings.set_string('theme', themeRow.selected === 1 ? 'minimal' : 'classic');
        });
        behaviorGroup.add(themeRow);

        page.add(behaviorGroup);

        const tabsGroup = new Adw.PreferencesGroup({
            title: 'Visible Tabs',
            description: 'Choose optional tabs shown inside the expanded island.',
        });

        const systemRow = new Adw.SwitchRow({
            title: 'System tab',
            subtitle: 'On-demand CPU, memory, disk, battery, audio, and Bluetooth status',
        });
        settings.bind(
            'show-system-tab',
            systemRow,
            'active',
            Gio.SettingsBindFlags.DEFAULT
        );
        tabsGroup.add(systemRow);

        const shelfRow = new Adw.SwitchRow({
            title: 'Shelf tab',
            subtitle: 'Saved file paths stored locally in data.json',
        });
        settings.bind(
            'show-shelf-tab',
            shelfRow,
            'active',
            Gio.SettingsBindFlags.DEFAULT
        );
        tabsGroup.add(shelfRow);

        page.add(tabsGroup);

        const backendGroup = new Adw.PreferencesGroup({
            title: 'Backend Connection',
            description: 'Cutie connects to the separately installed Rust backend (poni) over the user session D-Bus (com.oyenza.Cutie). Clipboard access is disabled by default.',
        });
        page.add(backendGroup);

        window.add(page);
    }
}
