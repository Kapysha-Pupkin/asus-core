import unittest
from beam import apply, SWITCH, ANGLE


class BeamTest(unittest.TestCase):
    def setUp(self):
        self.values = {SWITCH: 0, ANGLE: 6}
        self.writes = []

    def control(self, key, value=None):
        if value is not None:
            self.writes.append((key, value))
            self.values[key] = value
        return self.values[key]

    def test_read_only(self):
        self.assertEqual(apply(self.control, 'read'), 0)
        self.assertFalse(self.writes)

    def test_modes(self):
        self.assertEqual([apply(self.control, 'cycle') for _ in range(5)], [7, 4, 10, 0, 7])

    def test_all_angles(self):
        for target in range(1, 14):
            self.assertEqual(apply(self.control, str(target)), target)
            self.assertEqual(apply(self.control, 'toggle'), 0)
            self.assertEqual(apply(self.control, 'toggle'), target)

    def test_invalid(self):
        for arg in ('14', '-1', 'invalid'):
            with self.assertRaises(ValueError):
                apply(self.control, arg)
        self.assertFalse(self.writes)

    def test_failed_switch_restores_angle(self):
        def fail(key, val=None):
            if key == SWITCH and val == 1:
                raise OSError()
            return self.control(key, val)
        with self.assertRaises(OSError):
            apply(fail, '4')
        self.assertEqual(self.values, {SWITCH: 0, ANGLE: 6})


if __name__ == '__main__':
    unittest.main()
