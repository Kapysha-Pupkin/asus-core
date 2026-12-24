// SPDX-License-Identifier: GPL-3.0-or-later
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';
import Adw from 'gi://Adw';

import {tr as _} from './lang.js';

export default class BrightnessPreferences {
    fillPreferencesWindow(window, settings) {

        window.set_default_size(540, 300);
        window.search_enabled = false;
        const page = new Adw.PreferencesPage({title: _('Brightness')});
        const group = new Adw.PreferencesGroup();
        window.add(page);
        page.add(group);

        const restore = new Adw.SwitchRow({title: _('Restore on Startup')});
        settings.bind('restore-on-startup', restore, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(restore);

        const interval = new Adw.SpinRow({
            title: _('Update Interval (seconds)'),
            subtitle: _('Interval to debounce saving brightness'),
            adjustment: new Gtk.Adjustment({lower: 1, upper: 60, step_increment: 1, page_increment: 5}),
        });
        settings.bind('interval', interval, 'value', Gio.SettingsBindFlags.DEFAULT);
        group.add(interval);

        const row = new Adw.ActionRow({title: _('Brightness Level')});
        const scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1);
        scale.set_size_request(170, -1);
        scale.set_valign(Gtk.Align.CENTER);
        const label = new Gtk.Label({width_chars: 6});
        row.add_suffix(scale);
        row.add_suffix(label);
        group.add(row);

        let syncing = false;
        const sync = () => {
            const saved = settings.get_double('last-brightness');
            syncing = true;
            scale.set_value(Math.max(0, saved * 100));
            label.label = saved < 0 ? '—' : Math.round(saved * 100) + ' %';
            syncing = false;
        };
        sync();
        scale.connect('value-changed', () => {
            if (!syncing)
                settings.set_double('last-brightness', scale.get_value() / 100);
        });
        const id = settings.connect('changed::last-brightness', sync);
        window.connect('close-request', () => {
            settings.disconnect(id);
            return false;
        });
    }
}
