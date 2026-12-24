// Run the packaged popup against synthetic Shell actors and history only.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const code = fs.readFileSync(__dirname + '/gnome/gclip@ayuz.local/clipboardPopup.js', 'utf8')
    .replace(/^import .*$/gm, '').replace('export const ClipboardPopup', 'var ClipboardPopup');
let pending, grab;
const inside = {};
const shell = {
    GObject: {registerClass: cls => cls}, St: {Widget: class {}},
    global: {stage: {set_key_focus() {}, get_event_actor: e => e.target}},
    Main: {
        pushModal(actor) { assert.ok(!grab); return grab = {actor}; },
        popModal(token) { assert.equal(token, grab); grab = null; },
    },
    Clutter: {AnimationMode: {}, EventType: {BUTTON_PRESS: 1, TOUCH_BEGIN: 2},
        EVENT_PROPAGATE: false, EVENT_STOP: true},
    GLib: {
        idle_add(_, cb) { assert.ok(!pending); pending = cb; return 1; },
        Source: {remove() { pending = null; }},
        SOURCE_CONTINUE: true, SOURCE_REMOVE: false,
    },
};
vm.runInNewContext(code, shell);
for (const type of [1, 2]) {
    const popup = Object.assign(new shell.ClipboardPopup(), {
        _selectedIndex: 0,
        _listBox: {destroy_all_children() {}, add_child() {}},
        _createItemWidget: (_, index) => index, _updateSelection() {},
        show() {}, set_pivot_point() {}, set_scale() {}, contains: a => a === inside,
        ease: opts => opts.onComplete?.(), destroy() { this.closed = true; },
    });
    const rows = Array.from({length: 100}, (_, index) => ({index}));
    popup._renderRows(rows);
    assert.equal(popup._items.length, 10);
    assert.equal(pending(), true);
    assert.equal(popup._items.length, 18);
    popup._renderRows(rows.slice(50, 52));
    assert.deepEqual([...popup._items], [50, 51]);
    assert.ok(!pending);
    popup._renderRows(rows);
    while (pending()) {}
    pending = null;
    assert.deepEqual([...popup._items], rows.map(r => r.index));
    popup._renderRows(rows);
    popup.open();
    const press = target => popup._onCapturedEvent(popup, {type: () => type, target});
    assert.equal(press(inside), false);
    assert.equal(grab.actor, popup);
    assert.equal(press({}), true);
    assert.ok(popup.closed && !grab && !pending);
    popup.close();
}
console.log('Clipboard popup checks passed');

// Simulate session bus ownership without accessing a user's clipboard.
{
    const source = fs.readFileSync(__dirname + '/gnome/gclip@ayuz.local/extension.js', 'utf8')
        .replace(/^import .*$/gm, '').replace('export default class GClipExtension', 'var GClipExtension = class');
    let appear, vanish, watched = false, managers = 0, closed = 0, icons = 0;
    const bindings = new Set(), signals = new Set();
    const settings = {
        connect(name) { signals.add(name); return name; },
        disconnect(name) { assert.ok(signals.delete(name)); },
        get_string() { return ''; },
    };
    const env = {
        Gio: {BusType:{SESSION:1},BusNameWatcherFlags:{NONE:0},
            bus_watch_name(bus,name,flags,on,off) {
                assert.deepEqual([bus,name,flags],[1,'de.guido.ayuz',0]);
                watched = true; appear = on; vanish = off; return 3;
            },
            bus_unwatch_name(id) { assert.equal(id,3); watched = false; }},
        Extension: class { getSettings() {return settings;} },
        ClipboardManager: class { constructor(){managers++;} destroy(){managers--;} },
        Meta:{KeyBindingFlags:{NONE:0}},Shell:{ActionMode:{NORMAL:0}},
        Main:{wm:{addKeybinding(id){bindings.add(id);},removeKeybinding(id){assert.ok(bindings.delete(id));}}},
    };
    vm.runInNewContext(source, env);
    const ext = new env.GClipExtension();
    ext._syncClipboard = () => { icons++; ext._clipButton = {destroy(){icons--;}}; };
    const check = n => assert.deepEqual([managers,icons,bindings.size,signals.size],[n,n,n*2,n*2]);
    ext.enable();
    vanish(); check(0);
    appear(); appear(); check(1);
    ext._popup = {close(){closed++;}};
    vanish(); vanish(); check(0);
    assert.equal(closed,1);
    appear(); check(1);
    ext.disable(); check(0);
    assert.equal(watched,false);
    appear(); check(0);
    ext.enable(); appear(); check(1);
    ext.disable(); check(0);
    console.log('Ayuz clipboard lifecycle checks passed');
}
