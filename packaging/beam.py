# SPDX-License-Identifier: GPL-3.0-or-later
"""Read or change only the two Intel SOF beamformer mixer controls. No PCM access."""
import ctypes as c
from contextlib import ExitStack
from pathlib import Path
import sys

SWITCH = b'Dmic0 Capture TDFB beam switch'
ANGLE = b'Dmic0 Capture TDFB angle set enum'
DEGREES = tuple(range(-90, 91, 15))


class Mixer:
    def __init__(self, resources):
        self.lib = c.CDLL('libasound.so.2')
        self.handle = c.c_void_p()
        self.check(self.lib.snd_ctl_open(c.byref(self.handle), b'hw:sofhdadsp', 0))
        resources.callback(self.lib.snd_ctl_close, self.handle)
        self.info = c.c_void_p()
        self.check(self.lib.snd_ctl_elem_info_malloc(c.byref(self.info)))
        resources.callback(self.lib.snd_ctl_elem_info_free, self.info)
        self.value = c.c_void_p()
        self.check(self.lib.snd_ctl_elem_value_malloc(c.byref(self.value)))
        resources.callback(self.lib.snd_ctl_elem_value_free, self.value)
        self.lib.snd_ctl_elem_info_get_item_name.restype = c.c_char_p
        self.select(SWITCH, 1)
        self.select(ANGLE, 3)
        if self.lib.snd_ctl_elem_info_get_items(self.info) != len(DEGREES):
            raise ValueError('unsupported TDFB angles')
        for index, degrees in enumerate(DEGREES):
            self.lib.snd_ctl_elem_info_set_item(self.info, index)
            self.check(self.lib.snd_ctl_elem_info(self.handle, self.info))
            if self.lib.snd_ctl_elem_info_get_item_name(self.info) != str(degrees).encode():
                raise ValueError('unexpected TDFB order')

    @staticmethod
    def check(result):
        if result < 0:
            raise OSError('SOF mixer control unavailable')

    def select(self, name, kind):
        lib = self.lib
        lib.snd_ctl_elem_info_clear(self.info)
        lib.snd_ctl_elem_info_set_interface(self.info, 2)  # SND_CTL_ELEM_IFACE_MIXER
        lib.snd_ctl_elem_info_set_name(self.info, name)
        self.check(lib.snd_ctl_elem_info(self.handle, self.info))
        if (lib.snd_ctl_elem_info_get_type(self.info) != kind or
                lib.snd_ctl_elem_info_get_count(self.info) != 1 or
                not lib.snd_ctl_elem_info_is_writable(self.info)):
            raise ValueError('unexpected mixer type')

    def control(self, name, target=None):
        lib = self.lib
        lib.snd_ctl_elem_value_clear(self.value)
        lib.snd_ctl_elem_value_set_interface(self.value, 2)
        lib.snd_ctl_elem_value_set_name(self.value, name)
        self.check(lib.snd_ctl_elem_read(self.handle, self.value))
        is_angle = name == ANGLE
        if target is not None:
            if is_angle:
                lib.snd_ctl_elem_value_set_enumerated(self.value, 0, target)
            else:
                lib.snd_ctl_elem_value_set_boolean(self.value, 0, target)
            self.check(lib.snd_ctl_elem_write(self.handle, self.value))
            self.check(lib.snd_ctl_elem_read(self.handle, self.value))
        get = lib.snd_ctl_elem_value_get_enumerated if is_angle else lib.snd_ctl_elem_value_get_boolean
        result = get(self.value, 0)
        if target is not None and target != result:
            raise OSError('mixer setting not applied')
        return result


def apply(control, action):
    on, index = control(SWITCH), control(ANGLE)
    if index not in range(13) or on not in (0, 1):
        raise ValueError('invalid mixer state')
    current = index + 1 if on else 0
    if action == 'read':
        return current
    if action == 'toggle':
        target = 0 if on else index + 1
    elif action == 'cycle':
        # Front, left, right, then bypass. Retain the selected angle when off.
        target = {0: 7, 7: 4, 4: 10, 10: 0}.get(current, 0)
    else:
        target = int(action)
        if target not in range(14):
            raise ValueError('invalid direction')
    if target == current:
        return current
    try:
        if target and target != index + 1:
            control(ANGLE, target - 1)
        if bool(target) != bool(on):
            control(SWITCH, int(bool(target)))
        if apply(control, 'read') != target:
            raise OSError('beam state mismatch')
    except OSError:
        if control(SWITCH) != on:
            control(SWITCH, on)
        if control(ANGLE) != index:
            control(ANGLE, index)
        raise
    return target


if __name__ == '__main__':
    if Path('/sys/class/dmi/id/board_name').read_text().strip() != 'UX3405CA':
        raise SystemExit(1)
    with ExitStack() as stack:
        print(apply(Mixer(stack).control, sys.argv[1]))
