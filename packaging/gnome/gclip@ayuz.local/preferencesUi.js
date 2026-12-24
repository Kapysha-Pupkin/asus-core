import {tr} from './lang.js';
import {clearSaved} from './storage.js';
import GLib from 'gi://GLib';
import Gdk from 'gi://Gdk';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';
import Adw from 'gi://Adw';


// Valores de la clave popup-theme, en el orden en que se muestran
const POPUP_THEMES = [
    ['system', tr('Follow System')],
    ['light', tr('Light')],
    ['dark', tr('Dark')],
    ['darker', tr('Darker')]
];

export default class GClipPreferences {
    fillPreferencesWindow(window, settings) {


        // Página principal
        const page = new Adw.PreferencesPage();
        window.add(page);

        // Grupo de configuración general
        const generalGroup = new Adw.PreferencesGroup({
            title: tr('General Settings'),

        });
        page.add(generalGroup);

        // Max history items
        const maxItemsRow = new Adw.SpinRow({
            title: tr('Maximum History Items'),
            subtitle: tr('Number of items to keep in clipboard history'),
            adjustment: new Gtk.Adjustment({
                lower: 10,
                upper: 1000,
                step_increment: 10,
                page_increment: 100,
                value: settings.get_int('max-history-items')
            })
        });

        maxItemsRow.connect('notify::value', (widget) => {
            settings.set_int('max-history-items', widget.value);
        });

        generalGroup.add(maxItemsRow);

        // Private mode
        const privateRow = new Adw.SwitchRow({
            title: tr('Private Mode'),
            subtitle: tr('While enabled, nothing you copy is saved to the history')
        });
        settings.bind('private-mode', privateRow, 'active',
            Gio.SettingsBindFlags.DEFAULT);
        generalGroup.add(privateRow);

        const panel = new Adw.SwitchRow({title: tr('Show clipboard icon in top bar')});
        settings.bind('show-panel-icon', panel, 'active', Gio.SettingsBindFlags.DEFAULT);
        generalGroup.add(panel);

        // Appearance
        const appearanceGroup = new Adw.PreferencesGroup({
            title: tr('Appearance')
        });
        page.add(appearanceGroup);

        const themeRow = new Adw.ComboRow({
            title: tr('Popup Theme'),
            subtitle: tr('Colors used by the clipboard popup'),
            model: Gtk.StringList.new(POPUP_THEMES.map(([, label]) => label))
        });
        themeRow.selected = Math.max(0, POPUP_THEMES.findIndex(
            ([value]) => value === settings.get_string('popup-theme')));
        themeRow.connect('notify::selected', (widget) => {
            settings.set_string('popup-theme', POPUP_THEMES[widget.selected][0]);
        });
        appearanceGroup.add(themeRow);

        // Keyboard shortcut
        const shortcutGroup = new Adw.PreferencesGroup({
            title: tr('Keyboard Shortcut'),
            description: tr('Shortcut to open clipboard popup')
        });
        page.add(shortcutGroup);

        this._addShortcutRow(window, shortcutGroup, settings,
            'show-clipboard-popup', tr('Show Clipboard Popup'));
        this._addShortcutRow(window, shortcutGroup, settings,
            'toggle-private-mode', tr('Toggle Private Mode'));

        // Storage group
        const storageGroup = new Adw.PreferencesGroup({
            title: tr('Storage'),
            description: tr('Manage clipboard history data')
        });
        page.add(storageGroup);

        const clearButton = new Gtk.Button({
            label: tr('Clear All History'),
            valign: Gtk.Align.CENTER,
            css_classes: ['destructive-action']
        });

        clearButton.connect('clicked', () => {
            // Mostrar diálogo de confirmación
            const dialog = new Gtk.MessageDialog({
                transient_for: window,
                modal: true,
                buttons: Gtk.ButtonsType.YES_NO,
                message_type: Gtk.MessageType.WARNING,
                text: tr('Clear all clipboard history?'),
                secondary_text: tr('This will delete all saved clipboard items including images. This action cannot be undone.')
            });

            dialog.connect('response', (dialog, response) => {
                if (response === Gtk.ResponseType.YES) {
                    try {
                        clearSaved();
                        settings.set_string('clear-token', GLib.uuid_string_random());
                        clearRow.set_subtitle(tr('History cleared'));
                    } catch {
                        clearRow.set_subtitle(tr('Could not clear history'));
                    }
                }
                dialog.destroy();
            });

            dialog.show();
        });

        const clearRow = new Adw.ActionRow({
            title: tr('Clear History'),
            subtitle: tr('Delete all clipboard history and images')
        });
        clearRow.add_suffix(clearButton);
        storageGroup.add(clearRow);
    }

    _addShortcutRow(window, group, settings, key, title) {
        const shortcutRow = new Adw.ActionRow({title});
        const shortcutButton = new Gtk.Button({valign: Gtk.Align.CENTER});
        const reset = new Gtk.Button({
            icon_name: 'edit-undo-symbolic', tooltip_text: tr('Reset'), valign: Gtk.Align.CENTER,
        });
        reset.connect('clicked', () => settings.reset(key));
        const clear = new Gtk.Button({
            icon_name: 'edit-clear-symbolic', tooltip_text: tr('Remove shortcut'), valign: Gtk.Align.CENTER,
        });
        clear.connect('clicked', () => settings.set_strv(key, []));
        const sync = () => {
            const values = settings.get_strv(key);
            clear.sensitive = values.length > 0;
            const value = values.includes('Menu') ? 'Menu' : values[0] ?? '';
            const [ok, code, mods] = Gtk.accelerator_parse(value);
            shortcutButton.label = value === 'Menu' ? 'Fn + Copilot'
                : ok && code ? Gtk.accelerator_get_label(code, mods).replace(/\+/g, ' + ') : tr('Not set');
        };
        sync();
        const signal = settings.connect(`changed::${key}`, sync);
        shortcutRow.connect('destroy', () => settings.disconnect(signal));

        shortcutButton.connect('clicked', () => {
            const dialog = new Gtk.Window({
                title: tr('Set Keyboard Shortcut'),
                transient_for: window,
                modal: true,
                default_width: 320,
                default_height: 140,
                resizable: false
            });

            const box = new Gtk.Box({
                orientation: Gtk.Orientation.VERTICAL,
                spacing: 12,
                margin_top: 24,
                margin_bottom: 24,
                margin_start: 24,
                margin_end: 24,
                halign: Gtk.Align.CENTER,
                valign: Gtk.Align.CENTER
            });

            box.append(new Gtk.Label({
                label: tr('<b>Press a key combination...</b>'),
                use_markup: true
            }));
            box.append(new Gtk.Label({
                label: tr('Escape to cancel, Backspace to clear'),
                css_classes: ['dim-label']
            }));

            dialog.set_child(box);

            const keyController = new Gtk.EventControllerKey();
            keyController.connect('key-pressed', (_ctrl, keyval, _keycode, state) => {
                if (keyval === Gdk.KEY_Escape) {
                    dialog.close();
                    return true;
                }

                if (keyval === Gdk.KEY_BackSpace) {
                    settings.set_strv(key, []);
                    dialog.close();
                    return true;
                }

                const mods = state & Gtk.accelerator_get_default_mod_mask();
                if (!Gtk.accelerator_valid(keyval, mods)) return false;

                const accelerator = Gtk.accelerator_name(keyval, mods);
                if (accelerator) {
                    const values = settings.get_strv(key);
                    values.splice(Math.max(0, values.indexOf('Menu')), 1);
                    settings.set_strv(key, [accelerator, ...values.filter(v => v !== accelerator)]);
                    dialog.close();
                }
                return true;
            });

            dialog.add_controller(keyController);
            dialog.present();
        });

        shortcutRow.add_suffix(shortcutButton);
        shortcutRow.add_suffix(reset);
        shortcutRow.add_suffix(clear);
        group.add(shortcutRow);
    }
}
