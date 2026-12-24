# SPDX-License-Identifier: GPL-3.0-or-later
"""No system commands, service changes, device writes or root access."""
import unittest
from unittest.mock import patch, call
import hardware as hw


class Hardware(unittest.TestCase):
    def setUp(self):
        for name in ('run', 'target', 'external', 'MODULE', 'enrolled', 'secure_boot'):
            setattr(self, name, self.enterContext(patch.object(hw, name)))
        self.target.return_value = True
        self.secure_boot.return_value = 'OFF'
        self.external.return_value = False
        self.MODULE.exists.return_value = False
        self.enterContext(patch.object(hw, 'KERNEL', hw.PREBUILT))

    def test_without_trust(self):
        self.enrolled.return_value = False
        self.secure_boot.return_value = 'ON'
        self.run.return_value = False
        with patch.object(hw, 'Path') as path:
            path.return_value.is_file.return_value = False
            self.assertTrue(hw.main('configure'))
        self.run.assert_not_called()
        self.assertTrue(hw.main('load'))
        self.run.assert_called_once_with('/usr/sbin/modprobe', 'ayuz_f10', quiet=True)

    def test_trusted_dkms(self):
        self.secure_boot.return_value = 'ON'
        with patch.object(hw, 'Path'):
            self.run.return_value = True
            self.assertTrue(hw.can_build())
            self.assertEqual(self.run.call_args.args[1], '--test-key')

    def test_specific_certificate(self):
        self.enrolled.return_value = True
        with patch.object(hw, 'BASE', hw.Path('target/ayuz-bundle')), patch.object(hw.sys.stdin, 'isatty', return_value=True):
            self.assertFalse(hw.request('--reset'))
            self.assertFalse(hw.request('--import'))
            self.run.assert_not_called()
            self.assertTrue(hw.request('--delete'))
            self.run.assert_called_once_with('/usr/bin/sudo','/usr/bin/mokutil','--delete','target/ayuz-bundle/Ayuz-F10.der')

    def test_removal_status(self):
        for state, pending, expected in [(True, False, 'yes'), (False, False, 'no'),
                (True, True, 'removing'), (False, True, 'adding'), (None, False, '?'), (True, None, '?')]:
            with patch.object(hw, 'Path'), patch.object(hw, 'listed', side_effect=[state, pending]):
                self.assertEqual(hw.certificate_status(), expected)

    def test_existing_daemon(self):
        self.external.return_value = True
        self.assertFalse(hw.main('daemon'))
        self.run.assert_not_called()

    def test_bus_owner(self):
        self.run.return_value = True
        self.assertFalse(hw.main('daemon'))
        self.run.return_value = False
        self.assertTrue(hw.main('daemon'))

    def test_other_model(self):
        self.target.return_value = False
        for action in ('configure', 'daemon', 'load'):
            hw.main(action)
        self.run.assert_not_called()

    @patch.object(hw, "signed", return_value=True)
    def test_signed_load_fallback(self, signed):
        self.run.side_effect = [True, False, True]
        self.assertTrue(hw.main('load'))
        self.assertEqual(self.run.call_args, call('/usr/sbin/modprobe','ayuz_f10', quiet=True))

    def test_running(self):
        self.MODULE.exists.return_value = True
        self.assertTrue(hw.main('load'))
        self.run.assert_not_called()

    @patch.object(hw, "signed", return_value=True)
    def test_trusted(self, signed):
        self.run.return_value = True
        self.assertTrue(hw.main('load'))
        self.assertEqual(self.run.call_args.args[0], '/usr/sbin/insmod')

    def test_untrusted(self):
        self.enrolled.return_value = False
        self.run.return_value = True
        self.assertTrue(hw.main('load'))
        self.assertEqual(self.run.call_args, call('/usr/sbin/modprobe','ayuz_f10', quiet=True))

    def test_new_kernel(self):
        with patch.object(hw, 'KERNEL', '7.1.0-test'):
            self.run.return_value = True
            self.assertTrue(hw.main('load'))
            self.run.assert_called_once_with('/usr/sbin/modprobe', 'ayuz_f10', quiet=True)

    def test_register(self):
        with patch.object(hw, 'Path') as path, patch.object(hw, 'signed', return_value=False):
            path.return_value.is_symlink.return_value = False
            path.return_value.glob.return_value = []
            self.run.return_value = True
            self.assertTrue(hw.main('configure'))
            self.assertEqual(self.run.call_args_list, [
                call('/usr/sbin/dkms','add',hw.DKMS),
                call('/usr/sbin/dkms','install',hw.DKMS,'-k',hw.KERNEL)])
            path.return_value.is_symlink.return_value = True
            self.assertTrue(hw.main('remove'))
            self.assertEqual(self.run.call_args, call('/usr/sbin/dkms','remove',hw.DKMS,'--all'))


if __name__ == '__main__':
    unittest.main()
