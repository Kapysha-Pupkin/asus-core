# SPDX-License-Identifier: GPL-3.0-or-later
import json
import re
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import zenbook as z


def fixture():
    spec = ('eDP-1', 'TEST', 'Panel', '0')
    modes = [
        ('current', 2880, 1800, 60.001, 1, [1.5], {'is-current': True}),
        ('vrr', 2880, 1800, 120, 1, [1.5], {'refresh-rate-mode': 'variable'}),
        ('wrong-resolution', 1920, 1080, 120, 1, [1.5], {}),
        ('target', 2880, 1800, 120.002, 1, [1.5], {}),
    ]
    return (5, [(spec, modes, {'color-mode': 0})],
            [(0, 0, 1.5, 0, True, [spec], {})], {'layout-mode': 1})


class Zenbook(unittest.TestCase):
    def test_select_rate(self):
        state = fixture()
        self.assertIsNone(z.plan(state, 60)[1])
        serial, layout, opts = z.plan(state, 120)[1]
        self.assertEqual(serial, 5)
        self.assertEqual(layout[0][:5], state[2][0][:5])
        self.assertEqual(layout[0][5][0][:2], ('eDP-1', 'target'))
        self.assertEqual(opts, {})
        z.GLib.Variant('(uua(iiduba(ssa{sv}))a{sv})', (serial, 0, layout, opts))

    def test_external_layout_untouched(self):
        state = fixture()
        state[2].append(state[2][0])
        with self.assertRaises(ValueError):
            z.plan(state, 120)

    def test_check_before_switch(self):
        before = fixture()
        after = fixture()
        after[1][0][1][0][-1].clear()
        after[1][0][1][3][-1]['is-current'] = True
        with patch.object(z, 'call', side_effect=[before, (), (), after]) as bus:
            self.assertEqual(z.refresh(120), '120 Hz')
            self.assertEqual([x.args[2].unpack()[1] for x in bus.call_args_list[1:3]], [0, 1])

    def test_keyboard_restore(self):
        with tempfile.TemporaryDirectory() as d, patch.object(z.GLib, 'get_user_runtime_dir', return_value=d):
            with patch.object(z, 'call', side_effect=[(3,), (), (1,), (1,), (1,), (), (3,)]):
                self.assertEqual(z.keyboard('battery'), '⌨  1/3')
                z.keyboard('battery')
                self.assertEqual(z.keyboard('ac'), '⌨  3/3')
            with patch.object(z, 'call', return_value=(0,)) as bus:
                self.assertEqual(z.keyboard('battery'), '⌨  0/3')
                z.keyboard('ac')
                self.assertEqual(bus.call_count, 2)

    def test_translation(self):
        def keys(code):
            result = {}
            for line in (Path(__file__).parent.parent / 'locales' / (code+'.yml')).read_text().splitlines():
                if not line or line.startswith('#'):
                    continue
                key, value = line.split(':', 1)
                self.assertNotIn(key, result)
                result[key] = sorted(re.findall(r'%\{[^}]+\}', value))
                if code == 'ru':
                    self.assertTrue(json.loads(value))
            return result
        self.assertEqual(keys('en'), keys('ru'))


if __name__ == '__main__':
    unittest.main()
