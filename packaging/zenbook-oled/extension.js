// SPDX-License-Identifier: GPL-3.0-or-later
import {Desktop} from "./desktop.js";
import {SwitchMonitorPopup} from 'resource:///org/gnome/shell/ui/switchMonitor.js';
import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Clutter from 'gi://Clutter';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';
import * as Layout from 'resource:///org/gnome/shell/ui/layout.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {ExtensionState} from 'resource:///org/gnome/shell/misc/extensionUtils.js';

const BRIGHTNESS = 'brightness-restore@DarkPhilosophy';
import {QuickSlider} from 'resource:///org/gnome/shell/ui/quickSettings.js';
import {getMixerControl} from 'resource:///org/gnome/shell/ui/status/volume.js';

export default class AyuzOLED extends Extension {
    enable() {
        this._showSignal = Gio.DBus.session.signal_subscribe(
            'de.guido.ayuz', 'de.guido.ayuz.Tray', 'ShowWindow',
            '/de/guido/ayuz', null, Gio.DBusSignalFlags.NONE, () => this._showWindow());
        this._desktop = new Desktop();
        this._installShortcuts();
        this._extensionWatch = Main.extensionManager.connect('extension-state-changed', (_, ext) => {
            if (ext.uuid === BRIGHTNESS)
                this._watchBrightness();
        });
        this._watchBrightness();
        this._file = Gio.File.new_for_path(GLib.build_filenamev([
            GLib.get_user_config_dir(), 'ayuz', 'config.json',
        ]));
        this._monitor = this._file.monitor_file(Gio.FileMonitorFlags.NONE, null);
        this._change = this._monitor.connect('changed', () => this._queue());
        this._queue();
    }

    _showWindow() {
        if (this._showTimer)
            GLib.Source.remove(this._showTimer);
        // Wait for the indicator menu to release its grab and GTK to map the window.
        let attempts = 0;
        this._showTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 90, () => {
            const win = global.get_window_actors().map(actor => actor.meta_window)
                .find(w => w?.get_window_type() === Meta.WindowType.NORMAL &&
                    w.get_gtk_application_id() === 'de.guido.ayuz');
            if (!Main.sessionMode.isLocked && win) {
                if (win.minimized)
                    win.unminimize();
                Main.activateWindow(win, global.get_current_time());
            } else if (!Main.sessionMode.isLocked && ++attempts < 6) {
                return GLib.SOURCE_CONTINUE;
            }
            this._showTimer = 0;
            return GLib.SOURCE_REMOVE;
        });
    }

    _setMic(enabled) {
        if (!enabled) {
            this._micRow?.destroy();
            this._micRow = null;
        } else if (!this._micRow) {
            this._installMic();
        }
    }

    _installMic() {
        const qs = Main.panel.statusArea.quickSettings;
        const native = qs._volumeInput?.quickSettingsItems[0];
        if (!native)
            return;
        // The native row controls GNOME's privacy indicator. Leave it intact
        // and show our extra row only while GNOME hides its own slider.
        const row = new QuickSlider({icon_reactive: true});
        this._micRow = row;
        row.menuEnabled = false;
        row.slider.accessible_name = GLib.get_language_names().some(l => l.startsWith('ru'))
            ? 'Громкость микрофона' : 'Microphone volume';
        qs.menu.insertItemBefore(row, native, 2);
        const mixer = getMixerControl();
        let source = null;
        let syncing = false;
        const refresh = () => {
            row.visible = Boolean(source) && !native.visible;
            if (!source)
                return;
            syncing = true;
            row.iconName = source.isMuted ? 'microphone-sensitivity-muted-symbolic'
                : 'microphone-sensitivity-high-symbolic';
            row.slider.value = Math.min(1, source.volume / mixer.get_vol_max_norm());
            syncing = false;
        };
        const bind = () => {
            source?.disconnectObject(row);
            source = mixer.get_default_source();
            source?.connectObject('notify::volume', refresh, 'notify::is-muted', refresh, row);
            refresh();
        };
        row.slider.connect('notify::value', () => {
            if (!source || syncing)
                return;
            source.volume = Math.round(row.slider.value * mixer.get_vol_max_norm());
            source.push_volume();
        });
        row.connect('icon-clicked', () => {
            if (source)
                source.change_is_muted(!source.isMuted);
        });
        native.connectObject('notify::visible', refresh, row);
        mixer.connectObject('default-source-changed', bind, 'state-changed', bind, row);
        bind();
    }

    _clearBrightness() {
        if (this._brightnessSignal)
            this._brightnessSettings.disconnect(this._brightnessSignal);
        this._brightnessSignal = 0;
        this._brightnessSettings = null;
        if (this._hiddenLabel && this._brightness?._ui && [this._brightness._ui, this._brightness._ui._indicator].includes(this._hiddenLabel))
            this._hiddenLabel.show();
        this._hiddenLabel = this._brightness = null;
    }

    _watchBrightness() {
        this._clearBrightness();
        const ext = Main.extensionManager.lookup(BRIGHTNESS);
        if (ext?.state !== ExtensionState.ACTIVE || !ext.stateObj?._settings)
            return;
        this._brightness = ext.stateObj;
        const hide = () => {
            const label = this._brightness._ui?._indicator ?? this._brightness._ui;
            this._hiddenLabel = label?.visible ? label : null;
            this._hiddenLabel?.hide();
        };
        // Brightness Restore rebuilds its indicator synchronously on style changes.
        this._brightnessSettings = ext.stateObj._settings;
        this._brightnessSignal = this._brightnessSettings.connect_after('changed::indicator-style', hide);
        hide();
    }

    _installShortcuts() {
        this._injections = new InjectionManager();
        const extension = this;
        // The firmware sends Super+P. Leave the actual monitor chooser to GNOME.
        this._injections.overrideMethod(SwitchMonitorPopup.prototype, 'show',
            original => function (...args) {
                if (Main.actionMode === Shell.ActionMode.NORMAL &&
                    !global.backend.get_monitor_manager().can_switch_config() &&
                    GLib.file_test('/usr/bin/gnome-control-center', GLib.FileTest.IS_EXECUTABLE)) {
                    Gio.Subprocess.new(['/usr/bin/gnome-control-center', 'display'],
                        Gio.SubprocessFlags.NONE);
                    return false;
                }
                return original.apply(this, args);
            });
        this._micCards = new Map();
        this._appWatch = Gio.bus_watch_name(Gio.BusType.SESSION, 'de.guido.ayuz',
            Gio.BusNameWatcherFlags.NONE, (connection, _name, owner) => {
                this._actions = Gio.DBusActionGroup.get(connection, owner, '/de/guido/ayuz');
                this._actions.list_actions();
            }, () => { this._actions = null; });
        this._injections.overrideMethod(Main.osdWindowManager, '_showOsdWindow',
            original => function (monitor, icon, label, ...args) {
                const names = icon?.get_names?.() ?? [];
                const mic = names.some(n => n.startsWith('microphone-sensitivity-'));
                if (mic && Main.actionMode === Shell.ActionMode.NORMAL &&
                    (label === 'Ayuz Voice' || /^(?:.* )?Digital Microphone$/i.test(label ?? ''))) {
                    const muted = names.some(n => n.includes('microphone-sensitivity-muted'));
                    try {
                        extension._showMic(monitor, muted);
                        this._osdWindows?.[monitor]?.cancel();
                        return;
                    } catch (error) {
                        console.warn('Ayuz microphone OSD', error);
                    }
                }
                extension._hideMic(monitor);
                return original.call(this, monitor, icon, label, ...args);
            });
    }

    _hideMic(monitor) {
        const card = this._micCards.get(monitor);
        if (!card)
            return;
        this._micCards.delete(monitor);
        if (card.timer)
            GLib.Source.remove(card.timer);
        card.actor.destroy();
    }

    _showMic(monitor, muted) {
        this._hideMic(monitor);
        const action = muted ? 'osd-mic-off' : 'osd-mic-on';
        if (this._actions?.has_action(action)) {
            if (monitor === Main.layoutManager.primaryIndex)
                this._actions.activate_action(action, null);
            return;
        }
        const actor = new Clutter.Actor({
            x_expand: true, y_expand: true,
            x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER,
            opacity: 0, reactive: false,
        });
        actor.add_constraint(new Layout.MonitorConstraint({index: monitor}));
        const box = new St.BoxLayout({
            orientation: Clutter.Orientation.VERTICAL,
            style: 'width: 270px; height: 270px; border-radius: 8px; border: 1px solid rgba(255,255,255,0.15); background-color: rgba(5,9,18,0.91); box-shadow: 0 3px 8px rgba(0,0,0,0.35);',
        });
        const path = '/usr/share/ayuz/osd/' + (muted ? 'mic-off.svg' : 'mic-on.svg');
        const image = new St.Icon({
            gicon: new Gio.FileIcon({file: Gio.File.new_for_path(path)}),
            icon_size: 144,
            x_align: Clutter.ActorAlign.CENTER,
            style: 'margin-top: 34px;',
        });
        box.add_child(image);
        const text = this._ru
            ? (muted ? 'Микрофон выкл.' : 'Микрофон вкл.')
            : (muted ? 'Microphone off' : 'Microphone on');
        box.add_child(new St.Label({
            text, x_align: Clutter.ActorAlign.CENTER,
            style: 'font-size: 21px; font-weight: normal; color: white; margin-top: 24px;',
        }));
        actor.add_child(box);
        Main.uiGroup.add_child(actor);
        actor.translation_y = 10;
        actor.ease({opacity: 255, translation_y: 0, duration: 160, mode: Clutter.AnimationMode.EASE_OUT_CUBIC});
        const card = {actor, timer: 0};
        this._micCards.set(monitor, card);
        card.timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 1500, () => {
            card.timer = 0;
            this._hideMic(monitor);
            return GLib.SOURCE_REMOVE;
        });
    }

    _emoji(enabled) {
        if (enabled === Boolean(this._accelerator))
            return;
        if (!enabled) {
            global.display.disconnect(this._activation);
            global.display.ungrab_accelerator(this._accelerator);
            this._accelerator = 0;
            return;
        }
        // Never replace an accelerator already owned by another application.
        const id = global.display.grab_accelerator('<Super>period', Meta.KeyBindingFlags.NONE);
        if (!id)
            return;
        this._accelerator = id;
        Main.wm.allowKeybinding(Meta.external_binding_name_for_action(id), Shell.ActionMode.NORMAL);
        this._activation = global.display.connect('accelerator-activated', (_d, action) => {
            if (action === id && Main.actionMode === Shell.ActionMode.NORMAL)
                Gio.Subprocess.new(['/usr/bin/gnome-characters'], Gio.SubprocessFlags.NONE);
        });
    }

    _queue() {
        if (this._timer)
            return;
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 90, () => {
            this._timer = 0;
            try {
                const [, bytes] = this._file.load_contents(null);
                const options = JSON.parse(new TextDecoder().decode(bytes));
                this._ru = options.language === 'ru';
                this._desktop.update(options);
                this._setMic(options.mic_quick === true);
                this._emoji(options.zen_fn8 !== false &&
                    GLib.file_test('/usr/bin/gnome-characters', GLib.FileTest.IS_EXECUTABLE));
            } catch {
                this._emoji(false);
            }
            return GLib.SOURCE_REMOVE;
        });
    }

    disable() {
        Gio.DBus.session.signal_unsubscribe(this._showSignal);
        if (this._showTimer)
            GLib.Source.remove(this._showTimer);
        this._showTimer = 0;
        this._desktop.destroy();
        this._desktop = null;
        Main.extensionManager.disconnect(this._extensionWatch);
        this._clearBrightness();
        Gio.bus_unwatch_name(this._appWatch);
        this._actions = null;
        this._micRow?.destroy();
        this._micRow = null;
        for (const monitor of this._micCards.keys())
            this._hideMic(monitor);
        this._injections.clear();
        this._injections = null;
        this._emoji(false);
        if (this._timer)
            GLib.Source.remove(this._timer);
        this._timer = 0;
        this._monitor.disconnect(this._change);
        this._monitor.cancel();
        this._monitor = this._file = null;
    }
}
