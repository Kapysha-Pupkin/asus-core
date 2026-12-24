# SPDX-License-Identifier: GPL-3.0-or-later
"""All device and suspend operations use mocks."""
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('sleep_policy', Path(__file__).with_name('ayuz-sleep.py'))
p = importlib.util.module_from_spec(spec)
spec.loader.exec_module(p)


class SleepPolicy(unittest.TestCase):
    def setUp(self):
        for name in ('KBD', 'FLAG', 'MODE', 'supported', 'lid_state', 'sleep_once',
                     'save_flag', 'asleep_seconds', 'os', 'subprocess'):
            mock = self.enterContext(patch.object(p, name))
            setattr(self, name, mock)
        self.enterContext(patch.object(p.time, 'sleep'))
        self.KBD.read_text.return_value = '3'
        self.FLAG.is_file.return_value = True
        self.FLAG.read_text.return_value = ''
        self.supported.return_value = True
        self.lid_state.return_value = 'closed'
        self.asleep_seconds.side_effect = [20, 620]
        self.sleep_once.return_value = 0
        self.os.timerfd_create.return_value = 31
        self.os.read.return_value = bytes(8)
        self.current = 's2idle'
        self.MODE.read_text.side_effect = lambda: f'[{self.current}]'
        self.MODE.write_text.side_effect = lambda v: setattr(self, 'current', v)

    def test_keyboard_only_for_deep_stage(self):
        actions = []
        self.KBD.write_text.side_effect = actions.append
        self.sleep_once.side_effect = lambda: actions.append(self.current) or 0
        self.assertEqual(p.suspend(), 0)
        self.assertEqual(actions, ['s2idle', '0', 'deep', '3'])

    def test_keyboard_restore_after_error(self):
        self.FLAG.read_text.return_value = '0'
        self.KBD.read_text.return_value = '2'
        self.sleep_once.return_value = 1
        self.assertEqual(p.suspend(), 1)
        self.KBD.write_text.assert_called_with('2')

    def test_no_keyboard_on_early_wake(self):
        self.os.read.side_effect = BlockingIOError
        self.assertEqual(p.suspend(), 0)
        self.KBD.write_text.assert_not_called()

    def test_keyboard_retry_does_not_repeat_sleep(self):
        self.FLAG.read_text.return_value = '0'
        self.KBD.write_text.side_effect = [None, OSError('busy'), None]
        self.assertEqual(p.suspend(), 0)
        self.assertEqual(self.KBD.write_text.call_count, 3)
        self.sleep_once.assert_called_once()

    def test_no_keyboard_interface(self):
        self.KBD.read_text.side_effect = FileNotFoundError()
        self.assertEqual(p.suspend(), 0)
        self.assertEqual(self.sleep_once.call_count, 2)
        self.KBD.write_text.assert_not_called()

    def test_lid_reopens_during_led_delay(self):
        self.lid_state.side_effect = ['closed','closed','closed','open']
        self.assertEqual(p.suspend(), 0)
        self.sleep_once.assert_called_once()
        self.KBD.write_text.assert_called_with('3')
        self.assertEqual(self.current, 's2idle')

    def test_ten_minutes(self):
        stages = []
        self.sleep_once.side_effect = lambda: stages.append(self.current) or 0
        self.assertEqual(p.suspend(), 0)
        self.assertEqual(stages, ['s2idle', 'deep'])
        self.assertEqual(self.current, 's2idle')
        self.os.timerfd_create.assert_called_once_with(9, flags=self.os.TFD_NONBLOCK)
        self.os.timerfd_settime.assert_called_once_with(31, initial=600)
        self.os.close.assert_called_once_with(31)

    def test_immediate(self):
        self.FLAG.read_text.return_value = '0'
        self.sleep_once.side_effect = lambda: self.assertEqual(self.current, 'deep') or 0
        self.assertEqual(p.suspend(), 0)
        self.os.timerfd_create.assert_not_called()
        self.assertEqual(self.current, 's2idle')

    def test_restore_failure_does_not_suspend_again(self):
        self.FLAG.read_text.return_value = '0'
        self.MODE.write_text.side_effect = [None, OSError('restore failed')]
        with self.assertRaises(OSError):
            p.suspend()
        self.sleep_once.assert_called_once()

    def test_choices(self):
        for minutes in (5, 10, 15):
            self.FLAG.read_text.return_value = str(minutes)
            self.asleep_seconds.side_effect = [0, minutes * 60]
            self.sleep_once.reset_mock()
            self.assertEqual(p.suspend(), 0)
            self.os.timerfd_settime.assert_called_with(31, initial=minutes * 60)
            self.assertEqual(self.sleep_once.call_count, 2)

    def test_open_lid_manual_suspend(self):
        self.lid_state.return_value = 'open'
        self.assertEqual(p.suspend(), 0)
        self.assertEqual(self.sleep_once.call_count, 2)

    def test_early_wake(self):
        self.os.read.side_effect = BlockingIOError
        self.assertEqual(p.suspend(), 0)
        self.os.close.assert_called_once_with(31)
        self.MODE.write_text.assert_not_called()
        self.sleep_once.assert_called_once()

    def test_lid_opened(self):
        self.lid_state.side_effect = ['closed', 'open']
        self.assertEqual(p.suspend(), 0)
        self.MODE.write_text.assert_not_called()
        self.sleep_once.assert_called_once()

    def test_lid_changed_before_second_suspend(self):
        self.lid_state.side_effect = ['closed', 'closed', 'open']
        self.assertEqual(p.suspend(), 0)
        self.assertEqual(self.current, 's2idle')
        self.sleep_once.assert_called_once()

    def test_late_post_hook(self):
        self.asleep_seconds.side_effect = [20, 150]
        self.assertEqual(p.suspend(), 0)
        self.sleep_once.assert_called_once()

    def test_disabled(self):
        self.FLAG.is_file.return_value = False
        self.assertEqual(p.suspend(), 0)
        self.os.timerfd_create.assert_not_called()
        self.sleep_once.assert_called_once()

    def test_existing_deep_untouched(self):
        self.current = 'deep'
        self.assertEqual(p.suspend(), 0)
        self.os.timerfd_create.assert_not_called()
        self.MODE.write_text.assert_not_called()

    def test_no_alarm(self):
        self.os.timerfd_settime.side_effect = OSError('unsupported RTC')
        self.assertEqual(p.suspend(), 0)
        self.os.close.assert_called_once_with(31)
        self.sleep_once.assert_called_once()

    def test_first_failure(self):
        self.sleep_once.return_value = 1
        self.assertEqual(p.suspend(), 1)
        self.sleep_once.assert_called_once()
        self.MODE.write_text.assert_not_called()
        self.os.close.assert_called_once_with(31)

    def test_second_failure(self):
        self.sleep_once.side_effect = [0, 1]
        self.assertEqual(p.suspend(), 1)
        self.assertEqual(self.current, 's2idle')

    def test_reload_failure_rolls_back(self):
        self.subprocess.SubprocessError = RuntimeError
        self.subprocess.run.side_effect = RuntimeError('reload failed')
        with self.assertRaises(RuntimeError):
            p.configure('5')
        self.save_flag.assert_called_with('')

    def test_on_off(self):
        p.configure('5')
        self.save_flag.assert_called_once_with('5')
        self.os.close.assert_called_once_with(31)
        p.configure('disable')
        self.save_flag.assert_called_with(None)
        self.sleep_once.assert_not_called()


if __name__ == '__main__':
    unittest.main()
