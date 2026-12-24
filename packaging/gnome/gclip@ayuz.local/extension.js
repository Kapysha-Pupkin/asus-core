import St from 'gi://St';
import Clutter from 'gi://Clutter';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import {tr} from './lang.js';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import {ClipboardManager} from './clipboardManager.js';
import {ClipboardPopup} from './clipboardPopup.js';

const PRIVATE_ICON = 'view-conceal-symbolic';

export default class GClipExtension extends Extension {
    enable() {
        // Watch without activating Ayuz. A hidden tray window still owns this name.
        this._appWatch = Gio.bus_watch_name(Gio.BusType.SESSION, 'de.guido.ayuz',
            Gio.BusNameWatcherFlags.NONE, () => this._start(), () => this._stop());
    }

    disable() {
        if (this._appWatch) {
            Gio.bus_unwatch_name(this._appWatch);
            this._appWatch = 0;
        }
        this._stop();
    }

    _start() {
        if (!this._appWatch || this._clipboardManager)
            return;
        this._settings = this.getSettings();
        this._clipboardManager = new ClipboardManager(this._settings);

        this._clearId = this._settings.connect('changed::clear-token', () => {
            this._clipboardManager.clearHistory(true);
            this._popup?.destroy();
            this._popup = null;
        });
        this._settings.get_string('clear-token');

        // Registrar keybinding (Super+V por defecto)
        Main.wm.addKeybinding(
            'show-clipboard-popup',
            this._settings,
            Meta.KeyBindingFlags.NONE,
            Shell.ActionMode.NORMAL,
            () => this._showPopup()
        );

        // Atajo global para el modo privado (sin asignar por defecto)
        Main.wm.addKeybinding(
            'toggle-private-mode',
            this._settings,
            Meta.KeyBindingFlags.NONE,
            Shell.ActionMode.NORMAL,
            () => this._togglePrivateMode()
        );

        this._panelId = this._settings.connect('changed::show-panel-icon', () => this._syncClipboard());
        this._syncClipboard();
    }

    _syncClipboard() {
        if (!this._settings.get_boolean('show-panel-icon')) {
            this._clipButton?.destroy();
            this._clipButton = null;
            return;
        }
        if (this._clipButton)
            return;

        const button = new PanelMenu.Button(0, 'Clipboard history', true);
        button.add_child(new St.Icon({
            icon_name: 'edit-paste-symbolic',
            style_class: 'system-status-icon',
        }));
        const open = () => {
            const clip = this;
            if (!clip || Main.actionMode !== Shell.ActionMode.NORMAL)
                return;
            clip._showPopup();
            // GClip positions at the pointer. Only panel launches should
            // follow the button, leaving the keyboard shortcut unchanged.
            if (clip._popup?.get_size && clip._popup?.set_position)
                this._placeClipboard(clip._popup, button);
        };
        const click = new Clutter.ClickGesture();
        click.connect('recognize', open);
        button.add_action(click);
        button.connect('key-press-event', (_, event) => {
            if (![Clutter.KEY_Return, Clutter.KEY_KP_Enter, Clutter.KEY_space]
                .includes(event.get_key_symbol()))
                return Clutter.EVENT_PROPAGATE;
            open();
            return Clutter.EVENT_STOP;
        });
        Main.panel.addToStatusArea('ayuz-clipboard', button, 0, 'right');
        this._clipButton = button;
        this._updateClipboardLabel();
    }

    _placeClipboard(popup, button) {
        const layout = Main.layoutManager;
        const area = layout.getWorkAreaForMonitor(layout.primaryIndex);
        const [, by] = button.get_transformed_position();
        const [, bh] = button.get_transformed_size();
        const [width, height] = popup.get_size();
        const margin = 10;
        // Match the top and right insets on the panel monitor.
        const top = Math.max(area.y, by + bh);
        const left = Math.max(area.x + margin,
            area.x + area.width - width - margin);
        const y = Math.max(top, Math.min(top + margin, area.y + area.height - height - margin));
        popup.set_position(Math.round(left), Math.round(y));
    }

    _updateClipboardLabel() {
        if (this._clipButton)
            this._clipButton.accessible_name = tr('Clipboard history');
    }

    _stop() {
        if (!this._clipboardManager)
            return;
        this._settings.disconnect(this._panelId);
        this._clipButton?.destroy();
        this._clipButton = null;
        this._settings.disconnect(this._clearId);
        Main.wm.removeKeybinding('show-clipboard-popup');
        Main.wm.removeKeybinding('toggle-private-mode');

        this._popup?.close();
        this._popup = null;
        this._clipboardManager.destroy();
        this._clipboardManager = null;

        this._settings = null;

        console.debug('Ayuz clipboard stopped');
    }

    _showPopup() {
        if (this._popup) {
            this._popup.destroy();
        }

        const history = this._clipboardManager.getHistory();
        this._popup = new ClipboardPopup(history, this._clipboardManager,
            this._settings, () => Gio.Subprocess.new([
                '/usr/bin/gjs', '-m', '/usr/share/ayuz/preferences.js', this.uuid,
            ], Gio.SubprocessFlags.NONE));
        const popup = this._popup;
        popup.connect('destroy', () => {
            if (popup === this._popup)
                this._popup = null;
        });
        popup.open();
    }

    _togglePrivateMode() {
        const active = !this._settings.get_boolean('private-mode');
        this._settings.set_boolean('private-mode', active);

        const icon = Gio.ThemedIcon.new(PRIVATE_ICON);
        const label = active ? tr('Private mode on') : tr('Private mode off');
        const osd = Main.osdWindowManager;
        // showAll() existe en versiones recientes; show(monitor, ...) en las antiguas
        if (osd.showAll)
            osd.showAll(icon, label);
        else
            osd.show(-1, icon, label);
    }
}
