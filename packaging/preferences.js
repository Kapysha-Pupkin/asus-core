// SPDX-License-Identifier: GPL-3.0-or-later
// One GTK application per extension. Subsequent requests activate its window.
import Adw from 'gi://Adw?version=1';
import Gtk from 'gi://Gtk?version=4.0';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import System from 'system';

const entries = new Map([
    ['gclip@ayuz.local', ['Clipboard', 'Буфер обмена', 'Clipboard']],
    ['soft-brightness-plus@ayuz.local', ['Dimming', 'Программное затемнение', 'Software dimming']],
    ['brightness-restore@ayuz.local', ['Brightness', 'Восстановление яркости', 'Brightness restore']],
]);
const uuid = ARGV[0];
if (!entries.has(uuid))
    throw new Error('Unsupported settings page');
const [name, ru, en] = entries.get(uuid);
const title = GLib.get_language_names().some(l => l.startsWith('ru')) ? ru : en;
const path = '/usr/share/gnome-shell/extensions/' + uuid;
const app = new Adw.Application({application_id: 'de.guido.ayuz.Settings.' + name});
GLib.set_application_name('Ayuz');
const {default: Page} = await import(GLib.filename_to_uri(path + '/preferencesUi.js', null));
app.connect('activate', () => {
    let win = app.active_window;
    if (!win) {
        const schemas = Gio.SettingsSchemaSource.new_from_directory(path + '/schemas',
            Gio.SettingsSchemaSource.get_default(), false);
        const id = 'org.gnome.shell.extensions.' + uuid.split('@')[0];
        const settings = new Gio.Settings({settings_schema: schemas.lookup(id, false)});
        win = new Adw.PreferencesWindow({title, default_width: 660, default_height: 680});
        new Page().fillPreferencesWindow(win, settings);
        app.add_window(win);
    }
    win.unminimize();
    win.present();
});
System.exit(app.run([]));
