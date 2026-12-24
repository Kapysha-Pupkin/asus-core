# SPDX-License-Identifier: GPL-3.0-or-later
"""One-shot GNOME and UPower calls for the Zenbook controls."""
from pathlib import Path
import math
import sys
import time
from gi.repository import Gio, GLib

DISPLAY = 'org.gnome.Mutter.DisplayConfig'
KEYS = 'org.freedesktop.UPower.KbdBacklight'


def call(service, method, args=None):
    display = service == DISPLAY
    bus = Gio.bus_get_sync(Gio.BusType.SESSION if display else Gio.BusType.SYSTEM, None)
    destination = DISPLAY if display else 'org.freedesktop.UPower'
    return bus.call_sync(destination, '/' + service.replace('.', '/'), service, method,
                         args, None, Gio.DBusCallFlags.NONE, 2200, None).unpack()


def plan(state, hz):
    serial, monitors, logical, props = state
    # Do not rewrite a multi-display or mirrored layout.
    if len(logical) != 1 or len(logical[0][5]) != 1:
        raise ValueError('external layout')
    x, y, scale, transform, primary, specs, _ = logical[0]
    spec = specs[0]
    if not spec[0].startswith('eDP'):
        raise ValueError('not the built-in panel')
    _, modes, metadata = next(m for m in monitors if m[0] == spec)
    active = next(m for m in modes if m[-1].get('is-current'))
    if hz is None or math.isclose(active[3], hz, abs_tol=0.5):
        return active[3], None
    target = next(m for m in modes if m[1:3] == active[1:3]
                  and abs(m[3]-hz) < 0.5 and scale in m[5]
                  and m[-1].get('refresh-rate-mode') == active[-1].get('refresh-rate-mode'))
    extra = {}
    if 'color-mode' in metadata:
        extra['color-mode'] = GLib.Variant('u', metadata['color-mode'])
    layout = [(x, y, scale, transform, primary, [(spec[0], target[0], extra)])]
    options = {}
    if props.get('supports-changing-layout-mode') and 'layout-mode' in props:
        options['layout-mode'] = GLib.Variant('u', props['layout-mode'])
    return active[3], (serial, layout, options)


def refresh(hz):
    current, request = plan(call(DISPLAY, 'GetCurrentState'), hz)
    if request:
        serial, layout, options = request
        for method in (0, 1):  # verify, then apply for this session
            args = GLib.Variant('(uua(iiduba(ssa{sv}))a{sv})', (serial, method, layout, options))
            call(DISPLAY, 'ApplyMonitorsConfig', args)
        time.sleep(0.25)
        current, _ = plan(call(DISPLAY, 'GetCurrentState'), None)
        if abs(current-hz) > 0.5:
            raise ValueError('rate not applied')
    return f'{current:.0f} Hz'


def keyboard(action):
    path = Path(GLib.get_user_runtime_dir()) / 'ayuz-keyboard-before-battery'
    current, = call(KEYS, 'GetBrightness')
    level = current
    if action == 'battery':
        if not path.exists():
            path.write_text(str(current))
        level = min(1, current)
    elif action in ('ac', 'restore') and path.is_file():
        if current == 1:
            level = int(path.read_text())
    elif action.startswith('kbd') and action != 'kbd':
        level = int(action[3:])
    if level != current:
        if not 0 <= level <= 3:
            raise ValueError('invalid level')
        call(KEYS, 'SetBrightness', GLib.Variant('(i)', (level,)))
        current, = call(KEYS, 'GetBrightness')
        if current != level:
            raise ValueError('brightness not applied')
    if action not in ('battery', 'kbd'):
        path.unlink(missing_ok=True)
    return f'⌨  {current}/3'


def main(action):
    if action in ('ac', 'battery'):
        result = []
        for fn, arg in ((refresh, 120 if action == 'ac' else 60), (keyboard, action)):
            try:
                result.append(fn(arg))
            except (GLib.Error, ValueError, OSError, StopIteration):
                result.append('Hz —' if fn == refresh else '⌨ —')
        print('  ·  '.join(result))
    elif action in ('rate', '60', '120'):
        print(refresh(None if action == 'rate' else int(action)))
    elif action in ('kbd','kbd0','kbd1','kbd2','kbd3','restore'):
        print(keyboard(action))
    else:
        raise ValueError('unknown action')


if __name__ == '__main__':
    main(sys.argv[1])
