// Cutie GNOME Shell Extension Preferences (GTK4 / Libadwaita).
// Shell-only modules (St, Clutter, Meta, Shell) must never be imported here.

import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';

import { ExtensionPreferences } from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

const THEMES = ['classic', 'oyen', 'glass', 'pill'];
const THEME_LABELS = ['Classic', 'Oyen', 'Glass', 'Pill'];
const IDLE_STYLES = ['clock', 'eyes', 'minimal', 'hidden'];
const IDLE_LABELS = ['Clock', 'Eyes', 'Minimal', 'Hidden'];

export default class CutiePreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();

        const page = new Adw.PreferencesPage({
            title: 'General',
            icon_name: 'preferences-system-symbolic',
        });

        const appearanceGroup = new Adw.PreferencesGroup({
            title: 'Appearance',
            description: 'Choose the theme and resting island appearance.',
        });

        const themeRow = new Adw.ComboRow({
            title: 'Theme',
            subtitle: 'Classic black, Oyen warm cream, Glass, or floating Pill',
            model: new Gtk.StringList({ strings: THEME_LABELS }),
        });
        const curTheme = Math.max(0, THEMES.indexOf(settings.get_string('theme')));
        themeRow.selected = curTheme;
        themeRow.connect('notify::selected', () => {
            settings.set_string('theme', THEMES[themeRow.selected] ?? 'classic');
        });
        appearanceGroup.add(themeRow);

        const idleRow = new Adw.ComboRow({
            title: 'Idle look',
            subtitle: 'What the collapsed island shows at rest',
            model: new Gtk.StringList({ strings: IDLE_LABELS }),
        });
        const curIdle = Math.max(0, IDLE_STYLES.indexOf(settings.get_string('idle-style')));
        idleRow.selected = curIdle;
        idleRow.connect('notify::selected', () => {
            settings.set_string('idle-style', IDLE_STYLES[idleRow.selected] ?? 'clock');
        });
        appearanceGroup.add(idleRow);

        const motionRow = new Adw.SwitchRow({
            title: 'Reduce motion',
            subtitle: 'Disable expand and collapse animations',
        });
        settings.bind('reduced-motion', motionRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        appearanceGroup.add(motionRow);

        page.add(appearanceGroup);

        const timingGroup = new Adw.PreferencesGroup({
            title: 'Hover Timing',
        });

        const openDelayRow = new Adw.SpinRow({
            title: 'Hover open delay (ms)',
            adjustment: new Gtk.Adjustment({
                lower: 50,
                upper: 2000,
                step_increment: 25,
                page_increment: 100,
            }),
        });
        settings.bind('hover-open-delay-ms', openDelayRow, 'value', Gio.SettingsBindFlags.DEFAULT);
        timingGroup.add(openDelayRow);

        const closeDelayRow = new Adw.SpinRow({
            title: 'Collapse delay (ms)',
            adjustment: new Gtk.Adjustment({
                lower: 100,
                upper: 2000,
                step_increment: 25,
                page_increment: 100,
            }),
        });
        settings.bind('collapse-delay-ms', closeDelayRow, 'value', Gio.SettingsBindFlags.DEFAULT);
        timingGroup.add(closeDelayRow);

        page.add(timingGroup);

        const tabsGroup = new Adw.PreferencesGroup({
            title: 'Visible Tabs',
        });

        const systemRow = new Adw.SwitchRow({ title: 'System tab' });
        settings.bind('show-system-tab', systemRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        tabsGroup.add(systemRow);

        const shelfRow = new Adw.SwitchRow({ title: 'Shelf tab' });
        settings.bind('show-shelf-tab', shelfRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        tabsGroup.add(shelfRow);

        const caffeineRow = new Adw.SwitchRow({ title: 'Caffeine tab' });
        settings.bind('show-caffeine-tab', caffeineRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        tabsGroup.add(caffeineRow);

        page.add(tabsGroup);

        const backendGroup = new Adw.PreferencesGroup({
            title: 'Backend Connection',
            description: 'Cutie connects to the separately installed Rust backend (poni) over session D-Bus (com.oyenza.Cutie). Clipboard watching is disabled by default.',
        });
        page.add(backendGroup);

        window.add(page);
    }
}
