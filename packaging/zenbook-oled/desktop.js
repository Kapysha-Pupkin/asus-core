// SPDX-License-Identifier: GPL-3.0-or-later
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

class Connections {
    signals = [];

    watch(obj, name, fn) {
        this.signals.push([obj, obj.connect(name, fn)]);
    }

    destroy() {
        for (const [obj, id] of this.signals)
            obj.disconnect(id);
        this.signals = [];
    }
}

class AutoHide extends Connections {
    constructor() {
        super();
        const layout = Main.layoutManager;
        const box = layout.panelBox;
        this.clip = box.clip_to_allocation;
        box.clip_to_allocation = true;
        // Reserve no space even during reveal. Maximized windows never resize on hover.
        layout.untrackChrome(box);
        layout.trackChrome(box, {affectsStruts: false, trackFullscreen: true});
        this.edge = new St.Widget({reactive: false, height: 1});
        layout.addChrome(this.edge, {trackFullscreen: true});
        this.watch(this.edge, 'enter-event', () => {
            this.show();
            this.defer();
            return Clutter.EVENT_PROPAGATE;
        });
        this.watch(Main.panel, 'enter-event', () => {
            this.cancel();
            return Clutter.EVENT_PROPAGATE;
        });
        this.watch(Main.panel, 'leave-event', () => {
            this.defer();
            return Clutter.EVENT_PROPAGATE;
        });
        this.watch(Main.overview, 'showing', () => this.show());
        this.watch(Main.overview, 'hidden', () => this.defer());
        this.watch(global.stage, 'notify::key-focus', () => {
            if (this.hasFocus())
                this.show();
            else
                this.defer();
        });
        this.watch(layout, 'monitors-changed', () => this.place());
        this.watch(box, 'notify::height', () => this.place());
        this.place();
        this.defer();
    }

    place() {
        const monitor = Main.layoutManager.primaryMonitor;
        if (!monitor)
            return;
        this.edge.set_position(monitor.x, monitor.y);
        this.edge.width = monitor.width;
        if (this.hidden)
            Main.panel.translation_y = -Main.layoutManager.panelBox.height;
    }

    hasFocus() {
        const focus = global.stage.key_focus;
        return focus && Main.panel.contains(focus);
    }

    cancel() {
        if (this.timer)
            GLib.Source.remove(this.timer);
        this.timer = 0;
    }

    show() {
        this.cancel();
        this.hidden = false;
        this.edge.reactive = false;
        Main.panel.ease({translation_y: 0, duration: 130, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
    }

    defer() {
        this.cancel();
        if (this.hidden)
            return;
        this.timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 320, () => {
            this.timer = 0;
            const monitor = Main.layoutManager.primaryMonitor;
            const [x, y] = global.get_pointer();
            const over = monitor && x >= monitor.x && x < monitor.x + monitor.width &&
                y >= monitor.y && y < monitor.y + Main.layoutManager.panelBox.height;
            if (Main.panel.menuManager.activeMenu)
                this.defer();
            else if (!over && !this.hasFocus() && !Main.overview.visible) {
                this.hidden = true;
                this.edge.reactive = true;
                Main.panel.ease({translation_y: -Main.layoutManager.panelBox.height,
                    duration: 150, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
            }
            return GLib.SOURCE_REMOVE;
        });
    }

    destroy() {
        super.destroy();
        this.cancel();
        const layout = Main.layoutManager;
        layout.removeChrome(this.edge);
        this.edge.destroy();
        Main.panel.remove_transition('translation-y');
        Main.panel.translation_y = 0;
        layout.panelBox.clip_to_allocation = this.clip;
        layout.untrackChrome(layout.panelBox);
        layout.trackChrome(layout.panelBox, {affectsStruts: true, trackFullscreen: true});
    }
}

function rootWindow(win) {
    for (let parent = win?.get_transient_for(); parent; parent = win.get_transient_for())
        win = parent;
    return win;
}

class FocusDim extends Connections {
    constructor() {
        super();
        this.effects = new Map();
        this.laters = global.compositor.get_laters();
        const queue = () => this.queue();
        this.watch(global.display, 'notify::focus-window', queue);
        this.watch(global.window_manager, 'map', queue);
        this.watch(global.window_manager, 'unminimize', queue);
        this.watch(global.workspace_manager, 'active-workspace-changed', queue);
        this.watch(Main.overview, 'showing', () => this.clear());
        this.watch(Main.overview, 'hidden', queue);
        this.queue();
    }

    queue() {
        if (this.pending || Main.overview.visible)
            return;
        this.pending = this.laters.add(Meta.LaterType.BEFORE_REDRAW, () => {
            this.pending = 0;
            if (!Main.overview.visible)
                this.sync();
            return GLib.SOURCE_REMOVE;
        });
    }

    sync() {
        const focus = rootWindow(global.display.focus_window);
        const workspace = global.workspace_manager.get_active_workspace();
        const wanted = new Set();
        if (focus?.get_window_type() === Meta.WindowType.NORMAL) {
            for (const actor of global.get_window_actors()) {
                const win = actor.meta_window;
                if (win && !win.minimized && win.get_window_type() === Meta.WindowType.NORMAL &&
                    win.located_on_workspace(workspace) && rootWindow(win) !== focus)
                    wanted.add(actor);
            }
        }
        // Keep unchanged windows' offscreen buffers. Never touch Shell's opacity animations.
        for (const actor of this.effects.keys()) {
            if (!wanted.has(actor))
                this.remove(actor);
        }
        for (const actor of wanted) {
            if (this.effects.has(actor))
                continue;
            const effect = new Clutter.BrightnessContrastEffect();
            effect.set_brightness(-0.25);
            actor.add_effect(effect);
            const id = actor.connect('destroy', () => this.effects.delete(actor));
            this.effects.set(actor, {effect, id});
        }
    }

    remove(actor) {
        const {id, effect} = this.effects.get(actor);
        actor.disconnect(id);
        actor.remove_effect(effect);
        this.effects.delete(actor);
    }

    clear() {
        if (this.pending)
            this.laters.remove(this.pending);
        this.pending = 0;
        for (const actor of this.effects.keys())
            this.remove(actor);
    }

    destroy() {
        super.destroy();
        this.clear();
    }
}

const background = 'background-color: rgba(15, 15, 18, 0.60);';

export class Desktop {
    update(options) {
        if (options.transparent_top_bar === true && !this.style) {
            const original = Main.panel.get_style();
            const applied = original ? original + '; ' + background : background;
            this.style = {original, applied};
            Main.panel.set_style(applied);
        } else if (!options.transparent_top_bar && this.style) {
            const current = Main.panel.get_style();
            if (current === this.style.applied)
                Main.panel.set_style(this.style.original);
            else if (current?.includes(background))
                Main.panel.set_style(current.replace(background, ''));
            this.style = null;
        }
        if (options.hide_top_bar === true)
            this.bar ??= new AutoHide();
        else {
            this.bar?.destroy();
            this.bar = null;
        }
        if (options.dim_inactive === true)
            this.dim ??= new FocusDim();
        else {
            this.dim?.destroy();
            this.dim = null;
        }
    }

    destroy() {
        this.update({});
    }
}
