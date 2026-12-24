#!/usr/bin/python3 -I
"""Optional two-stage suspend for the UX3405CA. Called only by systemd or pkexec."""
import os
from pathlib import Path
import subprocess
import sys
import time
import tempfile

OPTIONS = {"enable": "10", "disable": None, "immediate": "0", "5": "5", "10": "10", "15": "15"}
CLOCK_BOOTTIME_ALARM = 9  # Linux UAPI. Unlike an RTC sysfs alarm, owned by this fd.
MODE = Path('/sys/power/mem_sleep')
FLAG = Path('/etc/ayuz-deep-after-10min')
LIDS = Path('/proc/acpi/button/lid')
RTC = Path('/sys/class/rtc/rtc0/device/power/wakeup')
KBD = Path('/sys/class/leds/asus::kbd_backlight/brightness')
SLEEP = ('/usr/lib/systemd/systemd-sleep', 'suspend')


def supported():
    return (Path('/sys/class/dmi/id/board_name').read_text().strip() == 'UX3405CA'
            and RTC.read_text().strip() == 'enabled'
            and {'s2idle', 'deep'} <= set(MODE.read_text().replace('[', '').replace(']', '').split()))


def lid_state():
    states = [p.read_text().split()[-1] for p in LIDS.glob('*/state')]
    if len(states) != 1 or states[0] not in ('open', 'closed'):
        raise ValueError('unknown lid state')
    return states[0]


def sleep_once():
    return subprocess.run(SLEEP, check=False).returncode


def arm(seconds):
    fd = os.timerfd_create(CLOCK_BOOTTIME_ALARM, flags=os.TFD_NONBLOCK)
    try:
        os.timerfd_settime(fd, initial=seconds)
        return fd
    except BaseException:
        os.close(fd)
        raise


def expired(fd):
    try:
        return len(os.read(fd, 8)) == 8
    except BlockingIOError:
        return False


def asleep_seconds():
    return time.clock_gettime(time.CLOCK_BOOTTIME) - time.monotonic()


def deep_once(expected_lid=None):
    """Quiesce only the UX3405CA keyboard LED before S3, while WMI still works."""
    saved = None
    try:
        try:
            level = KBD.read_text().strip()
            if level in ('0', '1', '2', '3'):
                KBD.write_text('0')
                saved = level
                # Allow the asynchronous asus-wmi LED work to complete.
                time.sleep(0.15)
        except OSError as error:
            print(f'Ayuz: keyboard preparation skipped ({error})', file=sys.stderr)
        if expected_lid is not None and lid_state() != expected_lid:
            return 0
        return sleep_once()
    finally:
        if saved is not None:
            # Give the firmware time to finish wake-up before restoring the level.
            for delay in (0.35, 0.65):
                time.sleep(delay)
                try:
                    KBD.write_text(saved)
                    print(f'Ayuz: keyboard level {saved} requested after S3', flush=True)
                    break
                except OSError as error:
                    print(f'Ayuz: keyboard restore failed ({error})', file=sys.stderr)


def suspend():
    try:
        if not FLAG.is_file() or not supported() or '[s2idle]' not in MODE.read_text():
            return sleep_once()
        minutes = FLAG.read_text().strip() or '10'
    except (OSError, ValueError) as error:
        print(f'Ayuz: using normal suspend ({error})', file=sys.stderr)
        return sleep_once()

    # Never retry suspend on a failure restoring s2idle after wake.
    if minutes == '0':
        MODE.write_text('deep')
        try:
            return deep_once()
        finally:
            MODE.write_text('s2idle')

    try:
        if minutes not in ('5', '10', '15'):
            return sleep_once()
        seconds = int(minutes) * 60
        lid = lid_state()
        before = asleep_seconds()
        fd = arm(seconds)
    except (OSError, ValueError, AttributeError) as error:
        print(f'Ayuz: using normal suspend ({error})', file=sys.stderr)
        return sleep_once()

    try:
        result = sleep_once()
        if result or not expired(fd):
            return result
        # A long resume hook can expire a timer after a manual wake.
        # Allow only a small margin for time spent preparing the first suspend.
        if asleep_seconds() - before < seconds - 3:
            return 0
    finally:
        os.close(fd)

    try:
        if lid_state() != lid or not FLAG.is_file() or '[s2idle]' not in MODE.read_text():
            return 0
        MODE.write_text('deep')
        try:
            if '[deep]' not in MODE.read_text() or lid_state() != lid:
                return 0
            print(f'Ayuz: entering deep sleep after {minutes} minutes', flush=True)
            return deep_once(lid)
        finally:
            MODE.write_text('s2idle')
    except (OSError, ValueError) as error:
        print(f'Ayuz: second suspend failed ({error})', file=sys.stderr)
        return 1


def save_flag(value):
    if value is None:
        FLAG.unlink(missing_ok=True)
        return
    with tempfile.NamedTemporaryFile(mode='w', dir=FLAG.parent, delete=False) as out:
        path = Path(out.name)
        try:
            out.write(value)
            out.flush()
            path.chmod(0o644)
            path.replace(FLAG)
        finally:
            path.unlink(missing_ok=True)


def configure(option):
    value = OPTIONS[option]
    previous = FLAG.read_text() if FLAG.is_file() else None
    if value is not None and not supported():
        raise SystemExit('Sleep mode unavailable')
    if value not in (None, '0'):
        os.close(arm(int(value) * 60))
    was_deep = '[deep]' in MODE.read_text()
    if was_deep:
        MODE.write_text('s2idle')
    try:
        save_flag(value)
        subprocess.run(['/usr/bin/systemctl', 'daemon-reload'], check=True, timeout=30)
    except (OSError, subprocess.SubprocessError):
        save_flag(previous)
        if was_deep:
            MODE.write_text('deep')
        raise


if __name__ == '__main__':
    if os.geteuid() != 0:
        raise SystemExit('Requires system privileges')
    if sys.argv[1:] == ['suspend']:
        raise SystemExit(suspend())
    if len(sys.argv) != 2 or sys.argv[1] not in OPTIONS:
        raise SystemExit('Unknown sleep setting')
    configure(sys.argv[1])
