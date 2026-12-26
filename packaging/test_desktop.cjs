// SPDX-License-Identifier: GPL-3.0-or-later
// Run without a live GNOME session.
const assert = require('node:assert/strict');
const source = require('node:fs').readFileSync(__dirname + '/zenbook-oled/desktop.js', 'utf8')
    .replace(/^import .*$/gm, '').replace('export class Desktop', 'class Desktop');
class Signals {
    handlers = new Map();
    connect(name, cb) { this.handlers.set(name, cb); return name; }
    disconnect(id) { this.handlers.delete(id); }
    emit(name) { this.handlers.get(name)(); }
}
let next = 0;
const callbacks = new Map();
const laters = {
    add(_, fn) { callbacks.set(++next, fn); return next; },
    remove(id) { callbacks.delete(id); },
};
function tick() {
    assert.equal(callbacks.size, 1);
    const [[id, fn]] = callbacks;
    callbacks.delete(id);
    fn();
}
const GLib = {timeout_add: (_, delay, cb) => laters.add(delay, cb), Source: laters};
const Meta = {WindowType: {NORMAL: 1}, LaterType: {}};
const Clutter = {AnimationMode: {}, BrightnessContrastEffect: class {
    set_brightness(v) { assert.equal(v, -0.25); }
}};
const St = {Widget: class extends Signals {set_position() {} destroy() {}}};
const actors = Array.from({length: 3}, () => Object.assign(new Signals(), {
    meta_window: {get_transient_for: () => null, get_window_type: () => 1,
        located_on_workspace: () => true},
    add_effect(effect) { assert(!this.effect); this.effect = effect; },
    remove_effect(effect) { assert.equal(effect, this.effect); this.effect = null; },
}));
const global = {
    compositor: {get_laters: () => laters},
    display: new Signals(), window_manager: new Signals(), stage: new Signals(),
    workspace_manager: Object.assign(new Signals(), {get_active_workspace() {}}),
    get_window_actors: () => actors, get_pointer: () => [200, 200],
};
const panel = Object.assign(new Signals(), {
    menuManager: {}, style: 'color: white',
    ease({translation_y}) { this.translation_y = translation_y; },
    get_style() { return this.style; }, set_style(s) { this.style = s; },
    remove_transition() {},
});
const Main = {panel, overview: new Signals(), layoutManager: Object.assign(new Signals(), {
    panelBox: Object.assign(new Signals(), {height: 32}),
    primaryMonitor: {x: 0, y: 0, width: 1200},
    trackChrome(_, params) { this.reserve = params.affectsStruts; },
    untrackChrome() {}, addChrome() {}, removeChrome() {},
})};
const desktop = eval(source + ';new Desktop()');
desktop.update({hide_top_bar: true, transparent_top_bar: true});
assert.match(panel.style, /rgba/);
assert.equal(Main.layoutManager.reserve, false);
panel.menuManager.activeMenu = {};
tick();
assert(!desktop.bar.hidden);
panel.menuManager.activeMenu = null;
tick();
assert.equal(panel.translation_y, -32);
desktop.bar.edge.emit('enter-event');
assert.equal(panel.translation_y, 0);
global.display.focus_window = actors[0].meta_window;
desktop.update({dim_inactive: true});
assert.equal(panel.style, 'color: white');
assert.equal(Main.layoutManager.reserve, true);
tick();
assert(!actors[0].effect);
const previous = actors[2].effect;
assert(previous);
global.display.focus_window = {get_transient_for: () => actors[1].meta_window};
for (let i = 0; i < 50; i++)
    global.display.emit('notify::focus-window');
tick();
assert(actors[0].effect);
assert(!actors[1].effect);
assert.equal(actors[2].effect, previous);
Main.overview.emit('showing');
assert(actors.every(a => !a.effect));
Main.overview.emit('hidden');
tick();
assert(actors[2].effect);
global.window_manager.emit('map');
desktop.destroy();
assert.equal(callbacks.size, 0);
for (const obj of [panel, Main.overview, Main.layoutManager, global.display, global.stage,
    global.workspace_manager, global.window_manager, ...actors])
    assert.equal(obj.handlers.size, 0);
assert(actors.every(a => !a.effect));
console.log('Panel, focus, overview and cleanup checks passed');
