// Exercise GNOME Shell notification handling without taking over the real desktop.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const source = fs.readFileSync(__dirname + '/zenbook-oled/extension.js', 'utf8')
    .replace(/^import .*$/gm, '').replace('export default class', 'class');
class Extension {}
class SwitchMonitorPopup {}
class InjectionManager {
    overrideMethod(proto, key, wrap) { proto[key] = wrap(proto[key]); }
}
class Actor {
    children = [];
    constructor(props) { Object.assign(this, props); }
    add_child(child) { this.children.push(child); }
    add_constraint() {}
    ease(props) { Object.assign(this, props); }
    destroy() { this.destroyed = true; }
}
const Clutter = {Actor, ActorAlign:{CENTER:0}, Orientation:{VERTICAL:1}, AnimationMode:{EASE_OUT_CUBIC:1}};
const St = {Label: Actor, BoxLayout: Actor, Icon: Actor};
const Layout = {MonitorConstraint: Actor};
let running=false;
const actions=[];
let appear, vanish;
const Gio = {BusType:{},BusNameWatcherFlags:{},bus_watch_name(_t,_n,_f,on,off){appear=on;vanish=off;},DBusActionGroup:{get:()=>({list_actions(){},has_action:()=>running,activate_action:name=>actions.push(name)})},FileIcon: Actor, File:{new_for_path: path => path}};
const timers = new Map();
let id = 0;
const GLib = {timeout_add: (_, delay, fn) => {
    assert.equal(delay, 1500);
    timers.set(++id, fn);
    return id;
}, Source:{remove: n => timers.delete(n)}};
const Shell = {ActionMode:{NORMAL:1}};
const Main = {layoutManager:{primaryIndex:0},actionMode:1, uiGroup:new Actor(),
    osdWindowManager:{_showOsdWindow(_m, _i, title) { return title; }}};
const app = eval(source + ';new AyuzOLED()');
app._installShortcuts();
app._ru = true;
const notify = (name, title) => Main.osdWindowManager._showOsdWindow(0, {get_names:()=>[name]}, title);
notify('microphone-sensitivity-muted-symbolic', 'Digital Microphone');
const first = app._micCards.get(0).actor;
assert.equal(first.children[0].children[1].text, 'Микрофон выкл.');
assert.match(first.children[0].children[0].gicon.file, /mic-off.svg$/);
notify('microphone-sensitivity-high-symbolic', 'Arrow Lake cAVS Digital Microphone');
assert.ok(first.destroyed);
assert.equal(timers.size, 1);
const second = app._micCards.get(0).actor;
assert.equal(second.children[0].children[1].text, 'Микрофон вкл.');
assert.match(second.children[0].children[0].gicon.file, /mic-on.svg$/);
timers.get(id)();
assert.ok(second.destroyed);
assert.equal(app._micCards.size, 0);
assert.equal(notify('audio-volume-high-symbolic', 'Speakers'), 'Speakers');
assert.equal(notify('microphone-sensitivity-high-symbolic', 'USB Mic'), 'USB Mic');
console.log('Microphone OSD checks passed');
assert.doesNotMatch(source, /add_idle_watch|showOverlays|BrightnessContrastEffect/);

running=true;
appear();
notify('microphone-sensitivity-muted-symbolic','Digital Microphone');
notify('microphone-sensitivity-high-symbolic','Ayuz Voice');
assert.deepEqual(actions,['osd-mic-off','osd-mic-on']);
assert.equal(app._micCards.size,0);

vanish();
notify('microphone-sensitivity-high-symbolic','Digital Microphone');
assert.equal(app._micCards.size,1);
appear();
notify('microphone-sensitivity-muted-symbolic','Digital Microphone');
assert.equal(app._micCards.size,0);
assert.equal(actions.at(-1),'osd-mic-off');

// The clipboard panel must work without the Ayuz hotkey extension.
const ExtensionState = {ACTIVE: 1};
const tr = () => 'История буфера обмена';
const clipSource = fs.readFileSync(__dirname + '/gnome/gclip@ayuz.local/extension.js','utf8')
    .replace(/^import .*$/gm,'').replace('export default class','class');
const clip = eval(clipSource + ';new GClipExtension()');
let showIcon = false, count = 0, opens = 0;
clip._settings = {get_boolean: () => showIcon};
clip._showPopup = () => opens++;
Main.extensionManager = {};
Main.panel = {addToStatusArea(role, button, position, box) {
    assert.equal(role, 'ayuz-clipboard');
    assert.equal(box, 'right');
    count++;
}};
const PanelMenu = {Button: class extends Actor {
    connect(_, cb) { this.key = cb; }
    add_action(action) { this.action = action; }
}};
Clutter.ClickGesture = class { connect(_, cb) { this.click = cb; } };
Clutter.KEY_Return = 13;
clip._syncClipboard();
assert.equal(count, 0);
showIcon = true;
clip._syncClipboard();
clip._syncClipboard();
assert.equal(count, 1);
const button = clip._clipButton;
assert.equal(button.accessible_name, 'История буфера обмена');
let position;
clip._popup = {remove_transition(){},set_scale(){},get_size: () => [400, 390], set_position: (x, y) => position = [x, y]};
let area = {x: 0, y: 32, width: 1440, height: 868};
Main.layoutManager.getWorkAreaForMonitor = () => area;
button.get_transformed_position = () => [1170, 0];
button.get_transformed_size = () => [48, 32];
button.action.click();
assert.deepEqual(position, [1030, 42]);

area = {x: -1280, y: 0, width: 1280, height: 800};
button.get_transformed_position = () => [-60, 0];
button.key(null, {get_key_symbol: () => 13});
assert.equal(opens, 2);
assert.deepEqual(position, [-410, 42]);
Main.actionMode = 0;
button.action.click();
assert.equal(opens, 2);
showIcon = false;
clip._syncClipboard();
assert.ok(button.destroyed);
assert.equal(clip._clipButton, null);
showIcon = true;
clip._syncClipboard();
assert.equal(count, 2);
console.log('Clipboard panel checks passed');


let styleChanged;
const makeLabel = () => ({visible:true,hide(){this.visible=false;},show(){this.visible=true;}});
const restore = {_settings:{connect_after(_, cb){styleChanged=cb;return 1;},disconnect(){}},
    _ui:{_indicator:makeLabel()}};
Main.extensionManager.lookup = () => ({state:1, stateObj:restore});
app._watchBrightness();
assert.equal(restore._ui._indicator.visible,false);
restore._ui = {_indicator:makeLabel()};
styleChanged();
assert.equal(restore._ui._indicator.visible,false);
app._clearBrightness();
assert.equal(restore._ui._indicator.visible,true);

// No audio devices or real session involved.
let row, visibilityChanged, mutedChanges = 0, writes = 0;
const sourceStream = {volume: 420, isMuted:true,
    push_volume(){writes++;}, change_is_muted(v){this.isMuted=v;mutedChanges++;},
    connectObject(){},disconnectObject(){}};
const nativeInput = {visible:false,connectObject(_,cb){visibilityChanged=cb;}};
Main.panel.statusArea = {quickSettings:{
    _volumeInput:{quickSettingsItems:[nativeInput]},
    menu:{insertItemBefore(item,sibling,n){
        assert.equal(sibling,nativeInput); assert.equal(n,2); row=item;
    }}
}};
const getMixerControl=()=>({get_default_source:()=>sourceStream,get_vol_max_norm:()=>1000,connectObject(){}});
GLib.get_language_names=()=>['ru_RU'];
class QuickSlider {
    slider={connect(_,cb){this.cb=cb;},get value(){return this.level;},set value(v){this.level=v; this.cb();}};
    connect(_,cb){this.click=cb;}
}
app._setMic(undefined);
assert.equal(row, undefined);
app._setMic(true);
assert.equal(row.slider.level,.42);
assert.equal(row.visible,true);
assert.equal(writes,0);
row.slider.value=.7;
assert.equal(sourceStream.volume,700);
assert.equal(mutedChanges,0);
row.click();
assert.equal(mutedChanges,1);
nativeInput.visible=true;
visibilityChanged();
assert.equal(row.visible,false);
row.destroy = () => { row.destroyed = true; };
app._setMic(false);
assert.ok(row.destroyed);
assert.equal(app._micRow, null);
console.log('Microphone slider tests passed');
