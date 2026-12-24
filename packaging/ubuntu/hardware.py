#!/usr/bin/python3 -I
"""Package hooks and explicit, interactive requests for the Ayuz certificate."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys

KERNEL = os.uname().release
BASE = Path('/usr/lib/ayuz/f10')
PREBUILT = '7.0.0-48-generic'
DKMS = 'ayuz-f10/1.0'
SYS = Path('/sys/class/dmi/id')
MODULE = Path('/sys/module/ayuz_f10')
EXTERNAL = ('/etc/systemd/system/asusd.service', '/usr/lib/systemd/system/asusd.service',
            '/usr/local/lib/systemd/system/asusd.service', '/run/systemd/system/asusd.service',
            '/usr/local/share/systemd/system/asusd.service')


def target():
    try:
        return all((SYS / key).read_text().strip() == expected for key, expected in (
            ('sys_vendor', 'ASUSTeK COMPUTER INC.'), ('board_name', 'UX3405CA'),
            ('product_name', 'ASUS Zenbook 14 UX3405CA_UX3405CA')))
    except OSError:
        return False


def external():
    return any(os.path.lexists(f) for f in EXTERNAL)


def run(*args, quiet=False):
    try:
        return subprocess.run(args, check=False,
                              stdout=subprocess.DEVNULL if quiet else None,
                              stderr=subprocess.DEVNULL if quiet else None).returncode == 0
    except OSError as exc:
        print('Ayuz:', exc, file=sys.stderr)
        return False


def listed(option):
    # mokutil 0.7.2 can return 1 even when it reports "already enrolled"
    # if it cannot access the kernel's trusted keyring. Match the exact public
    # fingerprint in the MOK list. The kernel still validates the module.
    try:
        result = subprocess.run(['/usr/bin/mokutil', option], check=False,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                env={'LC_ALL': 'C'}, timeout=10)
        if result.returncode:
            return None
        return b'SHA1 Fingerprint: eb:00:d4:f8:b9:c0:ec:c9:d2:28:81:aa:78:de:d4:44:a5:e7:e4:69' in result.stdout.splitlines()
    except (OSError, subprocess.TimeoutExpired):
        return None


def enrolled():
    return listed('--list-enrolled') is True


def certificate_status():
    if not Path('/sys/firmware/efi').exists():
        return 'no'
    state = listed('--list-enrolled')
    pending = listed('--list-delete' if state else '--list-new')
    if state is None or pending is None:
        return '?'
    if pending:
        return 'removing' if state else 'adding'
    return 'yes' if state else 'no'


def secure_boot():
    try:
        result = subprocess.run(['/usr/bin/mokutil', '--sb-state'], capture_output=True,
                                env={'LC_ALL': 'C'}, timeout=5)
        lines = result.stdout.splitlines()
        if result.returncode == 0 and b'SecureBoot disabled' in lines:
            return 'OFF'
        if result.returncode == 0 and b'SecureBoot enabled' in lines:
            return 'ON'
    except (OSError, subprocess.TimeoutExpired):
        pass
    return '?'


def can_build():
    if secure_boot() == 'OFF':
        return True
    # Never ask shim to create/enroll a key as part of Ayuz installation.
    for cert, key in [('/var/lib/shim-signed/mok/MOK.der', '/var/lib/shim-signed/mok/MOK.priv'),
                      ('/var/lib/dkms/mok.pub', '/var/lib/dkms/mok.key')]:
        if Path(cert).is_file() and Path(key).is_file() and run(
                '/usr/bin/mokutil', '--test-key', cert, quiet=True):
            return True
    return False


def request(action):
    if action != '--delete' or not target() or not sys.stdin.isatty():
        return False
    cert = BASE / 'Ayuz-F10.der'
    if hashlib.sha256(cert.read_bytes()).hexdigest() != 'efa12e292c85be5051ef35ab74c39c489f17540b18de3d321b79a371e51c8d41':
        return False
    if (action == '--delete') != enrolled():
        return False
    print('Ayuz F10 UX3405CA', action, flush=True)
    return run('/usr/bin/sudo', '/usr/bin/mokutil', action, str(cert))


def signed(kernel):
    return kernel == PREBUILT and (BASE / f"ayuz_f10-{kernel}.ko").is_file() and enrolled()


def register():
    if not can_build():
        return True
    if not Path('/var/lib/dkms', DKMS, 'source').is_symlink():
        if not run('/usr/sbin/dkms', 'add', DKMS):
            return False
    # The current kernel can be older than the most recently installed headers.
    kernels = {KERNEL}
    for path in Path('/lib/modules').glob('*/build/include/config/kernel.release'):
        if path.is_file() and run("/usr/bin/dpkg", "--compare-versions", path.parents[3].name, "gt", KERNEL):
            kernels.add(path.parents[3].name)
    ok = True
    for kernel in sorted(kernels):
        if signed(kernel):
            continue
        if not Path('/lib/modules', kernel, 'build/Makefile').is_file():
            print(f'Ayuz F10: missing linux-headers-{kernel}', file=sys.stderr)
            ok = False
            continue
        if not run('/usr/sbin/dkms', 'install', DKMS, '-k', kernel):
            ok = False
    return ok


def load():
    if MODULE.exists():
        return True
    if signed(KERNEL):
        if run('/usr/sbin/modprobe', 'asus_wmi') and run(
                '/usr/sbin/insmod', str(BASE / f'ayuz_f10-{PREBUILT}.ko')):
            return True
    if run('/usr/sbin/modprobe', 'ayuz_f10', quiet=True):
        return True
    if secure_boot() != 'OFF' and not signed(KERNEL):
        print('Ayuz F10 LED unavailable. Shortcut and OSD remain enabled.')
        return True
    return False


def main(action):
    if action == 'remove':
        if Path('/var/lib/dkms', DKMS, 'source').is_symlink():
            return run('/usr/sbin/dkms', 'remove', DKMS, '--all')
        return True
    if not target():
        return action == 'configure'
    if action == 'load':
        return load()
    if action == 'daemon':
        return not external() and not run('/usr/bin/busctl', '--system', '--auto-start=no',
                                          'status', 'xyz.ljones.Asusd', quiet=True)
    if action == 'configure':
        return register()
    return False


if __name__ == '__main__':
    if sys.argv[1:] == ['status']:
        print(secure_boot(), certificate_status(), KERNEL)
        raise SystemExit(0)
    if sys.argv[1:] in (['--import'], ['--delete']) and os.geteuid() != 0:
        ok = request(sys.argv[1])
        if sys.stdin.isatty():
            input(('Запрос отправлен. Подтвердите при перезагрузке. / Confirm at reboot.'
                   if ok else 'Запрос не выполнен. / Request failed.') + '  [Enter]')
        raise SystemExit(0 if ok else 1)
    if len(sys.argv) != 2 or os.geteuid() != 0:
        raise SystemExit(2)
    raise SystemExit(0 if main(sys.argv[1]) else 1)
