// Ayuz - Unofficial Control Center for Asus Laptops
// Copyright (C) 2026 Guido Philipp
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see https://www.gnu.org/licenses/.

//! Native ASUS NumberPad backend.
//!
//! Two responsibilities, tied together in [`run_loop`]:
//!
//! 1. **LED control** - the NumberPad LEDs are toggled by writing a 13-byte
//!    "magic packet" to the touchpad's I2C slave (`0x15` or `0x38`). The
//!    bus number is discovered by parsing `/proc/bus/input/devices`.
//! 2. **Touch interception** - while in *Active* mode the touchpad is
//!    `EVIOCGRAB`-ed, and taps are translated to numeric-keypad **keycodes**
//!    (`KEY_KP0`..`KEY_KPENTER`) emitted through a `uinput` virtual device.
//!    Emitting *keycodes*, not characters, lets the compositor apply the
//!    user's keyboard layout (German, Lithuanian, ...) natively. Touches that
//!    turn out to be drags, gestures or clicks go back to the compositor via
//!    [`crate::services::numberpad_pointer`], so the cursor keeps working
//!    while the grid is lit, as it does on the ASUS firmware.
//!
//! Activation is two-tiered (matches the UI):
//! - `shutdown` (one channel): when fired, the loop exits and ungrabs.
//! - `active_rx` (another channel): toggled at runtime via the IPC socket
//!   (`ayuz --toggle-numberpad`). `false` = Idle (LEDs off, no grab),
//!   `true` = Active (LEDs on, grab, emit keys).

use std::fs;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsoluteAxisCode, AttributeSet, Device, EventSummary, EventType, InputEvent, KeyCode,
    SynchronizationCode,
};
use tokio::sync::{mpsc, watch};

use crate::services::evdev_runner::{find_touchpad, open_event_stream, touchpad_abs_bounds};
use crate::services::numberpad_layouts::{self, Layout};
use crate::services::numberpad_pointer::PointerRelay;
use crate::sys_paths::{DEV_UINPUT, PROC_BUS_INPUT_DEVICES, SYS_PRODUCT_NAME};

/// Linux ioctl request number for `I2C_SLAVE_FORCE` (set slave address even
/// if another kernel driver currently holds the device). The plain
/// `I2C_SLAVE` ioctl (`0x0703`) fails with `EBUSY` because `i2c_hid` is
/// permanently bound to the touchpad. The vendor LED register we target
/// lives outside the HID conversation, so taking the slot by force is safe
/// and matches what the upstream Python `asus-numberpad-driver` does.
const I2C_SLAVE_FORCE: libc::c_ulong = 0x0706;

/// The 13-byte LED-control packet. Bytes 0..11 are constant, byte 11 is the
/// state, byte 12 is the terminator `0xad`.
const PACKET_HEADER: [u8; 11] = [
    0x05, 0x00, 0x3d, 0x03, 0x06, 0x00, 0x07, 0x00, 0x0d, 0x14, 0x03,
];
const PACKET_TERMINATOR: u8 = 0xad;

/// Sent once on activation to unlock the controller before the enable byte.
const STATE_UNLOCK: u8 = 0x60;
/// LEDs on.
const STATE_ENABLE: u8 = 0x01;
/// LEDs off.
const STATE_DISABLE: u8 = 0x00;

// Confirmed on the UX3405CA with ASUF1415 2808:0224. These are levels,
// not a photometric calibration of the printed digits.
fn brightness(layout: &Layout, dim: bool) -> Option<u8> {
    layout.ux3405ca.then_some(if dim { 0x44 } else { 0x48 })
}
pub enum Feedback {
    Active(bool),
    ToggleDim,
    BrightnessFailed,
}

/// Result of a startup hardware probe. The component renders different UI
/// for each variant.
#[derive(Debug, Clone)]
pub enum NumberpadStatus {
    /// Hardware is present and accessible; the feature can be enabled.
    Ok,
    /// No ELAN/ASUE/ASUP/ASUF touchpad was found in `/proc/bus/input/devices`.
    NoHardware,
    /// I2C bus could not be opened. Usually `i2c-dev` module is not loaded.
    I2cUnavailable(String),
    /// Either `/dev/i2c-N` or `/dev/uinput` is not writable by the current
    /// user. The string names the offending device path so the UI can render
    /// an actionable hint.
    PermissionDenied { device: String },
}

pub fn is_ux3405ca() -> bool {
    numberpad_layouts::for_product(&read_product_name()).ux3405ca
}

fn target_pad(name: &str) -> bool {
    name.starts_with("ASUF1415:") && name.ends_with(" 2808:0224 Touchpad")
}

/// Locates the `/dev/i2c-N` bus and the slave address for the ASUS-family
/// touchpad on this system, by parsing `/proc/bus/input/devices`.
///
/// We can't derive this from the `evdev::Device` returned by
/// `find_touchpad()` because the evdev API doesn't expose the device's
/// underlying sysfs path. The two pieces of information come from different
/// kernel surfaces, so we keep this private parser focused on the i2c side
/// and let `find_touchpad()` handle the evdev side.
fn detect_i2c_target() -> Option<(PathBuf, u16)> {
    let contents = fs::read_to_string(PROC_BUS_INPUT_DEVICES).ok()?;

    let ca = is_ux3405ca();
    // A block in /proc/bus/input/devices is separated by blank lines and
    // contains lines like:
    //   I: Bus=0018 Vendor=04f3 Product=...
    //   N: Name="ASUE140D:00 04F3:319F Touchpad"
    //   S: Sysfs=/devices/pci0000:00/.../i2c-7/...
    for block in contents.split("\n\n") {
        let mut name_line: Option<&str> = None;
        let mut sysfs_line: Option<&str> = None;
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("N: ") {
                name_line = Some(rest);
            } else if let Some(rest) = line.strip_prefix("S: ") {
                sysfs_line = Some(rest);
            }
        }

        let name = match name_line {
            Some(n) => n,
            None => continue,
        };
        if ca && !target_pad(name.trim_start_matches("Name=").trim_matches('"')) {
            continue;
        }
        if !name.contains("Touchpad") {
            continue;
        }
        // ASUS NumberPad-capable controllers identify themselves via these
        // family prefixes inside the device name string.
        let family_match = name.contains("ASUE")
            || name.contains("ELAN")
            || name.contains("ASUP")
            || name.contains("ASUF");
        if !family_match {
            continue;
        }
        // Upstream Python driver excludes these explicitly as false positives.
        if name.contains("9009") || name.contains("9008") {
            continue;
        }

        // Pick I2C address. The handful of ASUF models the upstream driver
        // recognises use a non-default slave address.
        let i2c_addr: u16 = if name.contains("ASUF1416")
            || name.contains("ASUF1205")
            || name.contains("ASUF1204")
        {
            0x38
        } else {
            0x15
        };

        // Extract the i2c bus number from the Sysfs path (e.g. ".../i2c-7/...").
        let bus = sysfs_line.and_then(parse_i2c_bus)?;
        let i2c_path = PathBuf::from(format!("/dev/i2c-{}", bus));

        return Some((i2c_path, i2c_addr));
    }
    None
}

/// Parses `i2c-N` from a sysfs path. Returns the bus number `N`.
fn parse_i2c_bus(sysfs: &str) -> Option<u32> {
    // Walk segments separated by `/` and pick the last `i2c-<digits>` one.
    sysfs
        .split('/')
        .filter_map(|seg| {
            seg.strip_prefix("i2c-")
                .and_then(|rest| rest.parse::<u32>().ok())
        })
        .next_back()
}

/// Verifies write access to the given path without modifying it.
fn is_writable(path: &Path) -> bool {
    // Returns true only if open(O_WRONLY) succeeds. We do not actually
    // write anything; the file is closed on drop.
    fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .is_ok()
}

/// Inspects the system to decide whether the NumberPad feature is available.
/// Cheap enough to call on every UI start.
pub async fn probe() -> NumberpadStatus {
    let Some((i2c_path, _)) = detect_i2c_target() else {
        return NumberpadStatus::NoHardware;
    };

    if !i2c_path.exists() {
        return NumberpadStatus::I2cUnavailable(i2c_path.display().to_string());
    }
    if !is_writable(&i2c_path) {
        return NumberpadStatus::PermissionDenied {
            device: i2c_path.display().to_string(),
        };
    }
    if !Path::new(DEV_UINPUT).exists() {
        return NumberpadStatus::I2cUnavailable(DEV_UINPUT.to_string());
    }
    if !is_writable(Path::new(DEV_UINPUT)) {
        return NumberpadStatus::PermissionDenied {
            device: DEV_UINPUT.to_string(),
        };
    }

    NumberpadStatus::Ok
}

/// Writes one 13-byte LED-control packet to the touchpad's I2C slave.
fn i2c_send(i2c_path: &Path, addr: u16, state: u8) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).open(i2c_path)?;
    // SAFETY: I2C_SLAVE_FORCE just stores the address in the kernel-side fd
    // state, even when another driver (here: i2c_hid) has claimed the device.
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), I2C_SLAVE_FORCE, addr as libc::c_int) };
    if rc < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut packet = [0u8; 13];
    packet[..11].copy_from_slice(&PACKET_HEADER);
    packet[11] = state;
    packet[12] = PACKET_TERMINATOR;
    file.write_all(&packet)?;
    Ok(())
}

/// Builds the virtual uinput keyboard that emits numpad keycodes.
fn build_virtual_device() -> std::io::Result<VirtualDevice> {
    let keys: AttributeSet<KeyCode> = AttributeSet::from_iter([
        KeyCode::KEY_KP0,
        KeyCode::KEY_KP1,
        KeyCode::KEY_KP2,
        KeyCode::KEY_KP3,
        KeyCode::KEY_KP4,
        KeyCode::KEY_KP5,
        KeyCode::KEY_KP6,
        KeyCode::KEY_KP7,
        KeyCode::KEY_KP8,
        KeyCode::KEY_KP9,
        KeyCode::KEY_KPDOT,
        KeyCode::KEY_KPENTER,
        KeyCode::KEY_KPPLUS,
        KeyCode::KEY_KPMINUS,
        KeyCode::KEY_KPASTERISK,
        KeyCode::KEY_KPSLASH,
        KeyCode::KEY_BACKSPACE,
        KeyCode::KEY_NUMLOCK,
        KeyCode::KEY_KPEQUAL,
        KeyCode::KEY_LEFTSHIFT,
        KeyCode::KEY_5,
    ]);
    VirtualDevice::builder()?
        .name("Ayuz NumberPad")
        .with_keys(&keys)?
        .build()
}

/// Reads `SYS_PRODUCT_NAME` for layout lookup, trimming whitespace.
fn read_product_name() -> String {
    fs::read_to_string(SYS_PRODUCT_NAME)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Fractional bounds of the top-right corner activation zone, expressed
/// relative to the touchpad's absolute X / Y range. Proportional so the
/// same values work across touchpads with different reported resolutions.
const TOP_RIGHT_ZONE_X_MIN_FRAC: f64 = 0.85;
const TOP_RIGHT_ZONE_Y_MAX_FRAC: f64 = 0.15;

/// Top-right corner activation zone. Tuned to match what a user can hit
/// without precision: rightmost 15 % horizontally and topmost 15 % vertically.
fn in_top_right_zone(x: i32, y: i32, x_max: i32, y_max: i32, layout: &Layout) -> bool {
    if layout.ux3405ca {
        return (WIDTH - ICON..=WIDTH).contains(&x) && (0..=ICON).contains(&y);
    }
    (x as f64) > (x_max as f64) * TOP_RIGHT_ZONE_X_MIN_FRAC
        && (y as f64) < (y_max as f64) * TOP_RIGHT_ZONE_Y_MAX_FRAC
}

#[derive(Copy, Clone, PartialEq, Debug)]
enum HoldAction {
    Brightness,
    Toggle,
}

impl HoldAction {
    fn at(layout: &Layout, x: i32, y: i32, xmax: i32, ymax: i32, grabbed: bool) -> Option<Self> {
        if in_top_right_zone(x, y, xmax, ymax, layout) {
            return Some(Self::Toggle);
        }
        if grabbed && layout.ux3405ca {
            if (0..=ICON).contains(&x) && (0..=ICON).contains(&y) {
                return Some(Self::Brightness);
            }
        }
        None
    }
}

#[derive(Copy, Clone)]
enum HoldTimer {
    Idle,
    Tracking {
        deadline: tokio::time::Instant,
        action: HoldAction,
    },
}

/// How long the user must hold a finger in the top-right zone to trigger
/// the activation flip.
fn hold_duration(layout: &Layout) -> std::time::Duration {
    std::time::Duration::from_millis(if layout.ux3405ca { 500 } else { 1000 })
}

/// How far a finger may drift, as a fraction of each axis' range, before its
/// touch counts as pointing instead of as a key tap. ~4 % is a few
/// millimetres: above the jitter of a deliberate tap, well below a cursor
/// move.
const DRAG_SLOP_FRAC: f64 = 0.04;

/// What the finger on the pad is doing while we own the touchpad. A touch
/// landing on a key starts as a candidate tap and is demoted to `Pointer`
/// once it drags, gains a second finger or clicks - which is what lets taps
/// type digits while drags still move the cursor.
#[derive(Copy, Clone)]
enum Touch {
    /// No finger on the pad.
    None,
    /// Single finger resting on `cell`, so far without moving.
    Key {
        cell: usize,
        start_x: i32,
        start_y: i32,
    },
    /// Committed to pointing: frames go through to the virtual touchpad.
    Pointer,
}

/// Whether a finger has drifted far enough from where it landed to count as
/// a drag rather than a tap.
fn dragged(dx: i32, dy: i32, x_max: i32, y_max: i32) -> bool {
    (dx.abs() as f64) > (x_max as f64) * DRAG_SLOP_FRAC
        || (dy.abs() as f64) > (y_max as f64) * DRAG_SLOP_FRAC
}

// ASUF1415 axis spans measured on UX3405CA. The up5401ea profile in
// asus-numberpad-driver gives the insets and icon size in these units.
const WIDTH: i32 = 4097;
const HEIGHT: i32 = 2299;
const ICON: i32 = 250;

#[derive(Clone, Copy)]
struct Axis {
    min: i32,
    max: i32,
}

impl Axis {
    fn project(self, value: i32, span: i32) -> i32 {
        if self.max <= self.min || !(self.min..=self.max).contains(&value) {
            return -1;
        }
        let range = i64::from(self.max) - i64::from(self.min);
        (((i64::from(value) - i64::from(self.min)) * i64::from(span) + range / 2) / range) as i32
    }
}

/// Computes a cell index from a touch point. Returns `None` if either axis
/// has zero range (defensive: would otherwise divide by zero) or the
/// resulting cell has no key.
fn cell_for(x: i32, y: i32, x_max: i32, y_max: i32, layout: &Layout) -> Option<usize> {
    if x_max <= 0 || y_max <= 0 {
        return None;
    }
    let (x, y, x_max, y_max) = if layout.ux3405ca {
        if !(200..WIDTH - 200).contains(&x)
            || !(200..HEIGHT - 80).contains(&y)
            || (y <= ICON && (x <= ICON || x >= WIDTH - ICON))
        {
            return None;
        }
        (x - 200, y - 200, WIDTH - 400, HEIGHT - 280)
    } else {
        (x, y, x_max, y_max)
    };
    let cols = layout.cols as i32;
    let rows = layout.rows as i32;
    let col = ((x as i64 * cols as i64) / x_max as i64).clamp(0, (cols - 1) as i64) as usize;
    let row = ((y as i64 * rows as i64) / y_max as i64).clamp(0, (rows - 1) as i64) as usize;
    let idx = row * cols as usize + col;
    layout.cells.get(idx).copied().flatten().map(|_| idx)
}

/// Checks whether *any* connected evdev device currently reports the NumLock
/// LED as on. Iterating across all devices (not just the first keyboard) is
/// deliberate: on some laptops only one of several input devices exposes the
/// LED state, and a wrong `false` here would flip the user's NumLock to OFF.
fn is_numlock_on() -> bool {
    // A seat-scoped user can read LED state without access to the keyboard.
    if std::fs::read_dir("/sys/class/leds").is_ok_and(|nodes| {
        nodes.flatten().any(|entry| {
            entry.file_name().to_string_lossy().ends_with("::numlock")
                && std::fs::read_to_string(entry.path().join("brightness"))
                    .is_ok_and(|level| level.trim() == "1")
        })
    }) {
        return true;
    }
    for (_, dev) in evdev::enumerate() {
        if let Ok(leds) = dev.get_led_state()
            && leds.contains(evdev::LedCode::LED_NUML)
        {
            return true;
        }
    }
    false
}

/// Ensures NumLock is on so that emitted `KEY_KP*` codes are interpreted as
/// digits, not navigation keys. Without NumLock, KEY_KP1..9 become End/Down/
/// PgDn/Left/Begin/Right/Home/Up/PgUp (operators are NumLock-independent and
/// keep working either way).
///
/// Called only on Idle→Active transitions; on deactivation we deliberately
/// leave NumLock on, because we cannot know whether the user originally had
/// it on themselves and an idempotent "always on after Ayuz" is less
/// surprising than a state we silently restore.
async fn ensure_numlock_on(virt: &mut VirtualDevice) {
    let on = tokio::task::spawn_blocking(is_numlock_on)
        .await
        .unwrap_or(false);
    if !on {
        emit_tap(virt, &[KeyCode::KEY_NUMLOCK]);
    }
}

/// Main NumberPad event loop. Spawn via `tokio::spawn`; exit by sending a
/// new value on `shutdown`. `active_rx` flips Idle/Active without exiting.
/// `feedback_tx` notifies the component when the active state was toggled
/// from inside this loop (i.e. by the on-touchpad corner-tap gesture).
pub async fn run_loop(
    mut shutdown: watch::Receiver<bool>,
    mut active_rx: watch::Receiver<bool>,
    mut dim_rx: watch::Receiver<bool>,
    feedback_tx: mpsc::UnboundedSender<Feedback>,
) {
    let Some((i2c_path, i2c_addr)) = detect_i2c_target() else {
        tracing::warn!("NumberPad: no i2c target detected at run_loop start");
        return;
    };

    let layout = numberpad_layouts::for_product(&read_product_name());
    let device = if layout.ux3405ca {
        evdev::enumerate().map(|(_, d)| d).find(|d| {
            target_pad(d.name().unwrap_or_default())
                && d.supported_keys()
                    .is_some_and(|k| k.contains(KeyCode::BTN_TOUCH))
                && d.supported_absolute_axes().is_some_and(|a| {
                    a.contains(AbsoluteAxisCode::ABS_X) && a.contains(AbsoluteAxisCode::ABS_Y)
                })
        })
    } else {
        find_touchpad()
    };
    let Some(device) = device else {
        tracing::warn!("NumberPad: no touchpad evdev device found");
        return;
    };

    // Use the primary contact consistently. MT slots for additional fingers
    // must not overwrite one coordinate of the primary contact.
    let mut cur_x = 0;
    let mut cur_y = 0;
    let mut axes = None;
    let (x_max, y_max) = if layout.ux3405ca {
        let Ok(state) = device.get_abs_state() else {
            return;
        };
        let axis = |code: AbsoluteAxisCode| {
            let a = state[code.0 as usize];
            (
                Axis {
                    min: a.minimum,
                    max: a.maximum,
                },
                a.value,
            )
        };
        let (x, vx) = axis(AbsoluteAxisCode::ABS_X);
        let (y, vy) = axis(AbsoluteAxisCode::ABS_Y);
        if x.max <= x.min || y.max <= y.min {
            return;
        }
        cur_x = x.project(vx, WIDTH);
        cur_y = y.project(vy, HEIGHT);
        axes = Some((x, y));
        (WIDTH, HEIGHT)
    } else {
        let Some(bounds) = touchpad_abs_bounds(&device) else {
            return;
        };
        bounds
    };

    let mut virt = match build_virtual_device() {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("NumberPad: uinput device creation failed: {}", e);
            return;
        }
    };

    // Losing this only costs pointing while the grid is lit, so a failure
    // here must not take the whole feature down with it.
    let mut relay = match PointerRelay::new(&device) {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::warn!("NumberPad: pointer relay unavailable: {}", e);
            None
        }
    };

    let Some(mut stream) = open_event_stream(device) else {
        return;
    };

    // Local state. The LEDs follow `active` at once; `grabbed` lags behind
    // while a finger is on the pad - see `reconcile_grab`.
    let mut active = *active_rx.borrow();
    let mut grabbed = false;
    let mut touch_down = false;
    let mut frame_open = false;
    let mut touch_ended = false;
    let mut pending_down = None;
    let mut touch = Touch::None;
    let mut hold = HoldTimer::Idle;

    let mut level = brightness(layout, *dim_rx.borrow_and_update());
    // Apply the initial state (LEDs + grab) if we entered Active immediately.
    if active {
        set_leds(&i2c_path, i2c_addr, true, level, &feedback_tx).await;
        reconcile_grab(stream.device_mut(), &mut virt, true, &mut grabbed).await;
    }

    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            changed = dim_rx.changed() => {
                if changed.is_err(){break;}
                level=brightness(layout,*dim_rx.borrow_and_update());
                if active && let Some(byte)=level {
                    let path=i2c_path.clone();
                    if !matches!(tokio::task::spawn_blocking(move || i2c_send(&path,i2c_addr,byte)).await,Ok(Ok(()))){
                        let _=feedback_tx.send(Feedback::BrightnessFailed);
                    }
                }
            }
            changed = active_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let new_active = *active_rx.borrow();
                if new_active != active {
                    hold = HoldTimer::Idle;
                    touch = Touch::None;
                    active = new_active;
                    set_leds(&i2c_path, i2c_addr, active,level,&feedback_tx).await;
                }
            }
            ev = stream.next_event() => {
                let event = match ev {
                    Ok(e) => e,
                    Err(e) => {
                        tracing::warn!("NumberPad: event read failed: {}", e);
                        break;
                    }
                };
                if event.event_type() != EventType::SYNCHRONIZATION {
                    frame_open = true;
                }
                // Feed the relay first; it withholds the frame until the
                // verdict below says where it belongs.
                if grabbed && let Some(relay) = relay.as_mut() {
                    relay.push(event);
                }
                let report = matches!(event.destructure(),
                    EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _));
                // BTN_TOUCH can precede both axes. Classify the press only
                // after the full frame, never at the previous tap's position.
                let current = if report { pending_down.take().unwrap_or(event) } else { event };
                match current.destructure() {
                    EventSummary::Key(_, KeyCode::BTN_TOUCH, 1) if layout.ux3405ca && !report => {
                        pending_down = Some(event);
                    }
                    EventSummary::Key(_, KeyCode::BTN_TOUCH, 1) => {
                        // Arm only once per contact, after both axes are known.
                        touch_down = true;
                        if let Some(action) = HoldAction::at(layout,cur_x,cur_y,x_max,y_max,grabbed && active) {
                            hold = HoldTimer::Tracking {
                                deadline: tokio::time::Instant::now() + hold_duration(layout), action,
                            };
                        }
                        if grabbed {
                            // Reserve the brightness icon so a hold cannot click
                            // through the pointer relay or select text.
                            touch = match cell_for(cur_x, cur_y, x_max, y_max, layout) {
                                Some(cell) => Touch::Key { cell, start_x: cur_x, start_y: cur_y },
                                None if matches!(hold,HoldTimer::Tracking{action:HoldAction::Brightness,..}) => Touch::None,
                                None => Touch::Pointer,
                            };
                            if matches!(touch, Touch::Pointer)
                                && let Some(relay) = relay.as_mut()
                            {
                                relay.commit();
                            }
                        }
                    }
                    EventSummary::Key(_, KeyCode::BTN_TOUCH, 0) => {
                        // Finger lifted. Cancel any pending hold (fast taps in
                        // the corner still emit normally via the cell logic
                        // below because hold cancellation happens *before* the
                        // gesture-fire branch could win the select).
                        pending_down = None;
                        touch_down = false;
                        touch_ended = true;
                        hold = HoldTimer::Idle;
                        if grabbed
                            && let Touch::Key { cell, .. } = touch
                            && cell_for(cur_x, cur_y, x_max, y_max, layout) == Some(cell)
                            && let Some(c) = layout.cells[cell]
                        {
                            emit_tap(&mut virt, c.keys);
                        }
                        touch = Touch::None;
                    }
                    // A second finger or a physical click: the user is
                    // pointing, not typing.
                    EventSummary::Key(
                        _,
                        KeyCode::BTN_TOOL_DOUBLETAP
                        | KeyCode::BTN_TOOL_TRIPLETAP
                        | KeyCode::BTN_TOOL_QUADTAP
                        | KeyCode::BTN_TOOL_QUINTTAP
                        | KeyCode::BTN_LEFT,
                        1,
                    ) => {
                        pending_down = None;
                        hold = HoldTimer::Idle;
                        if grabbed {
                            touch = Touch::Pointer;
                            if let Some(relay) = relay.as_mut() {
                                relay.commit();
                            }
                        }
                    }
                    EventSummary::AbsoluteAxis(_, axis, value) => {
                        if let Some((x,y)) = axes {
                            match axis {
                                AbsoluteAxisCode::ABS_X => cur_x = x.project(value, WIDTH),
                                AbsoluteAxisCode::ABS_Y => cur_y = y.project(value, HEIGHT),
                                _ => {}
                            }
                        } else {
                            match axis {
                                AbsoluteAxisCode::ABS_X | AbsoluteAxisCode::ABS_MT_POSITION_X => cur_x = value,
                                AbsoluteAxisCode::ABS_Y | AbsoluteAxisCode::ABS_MT_POSITION_Y => cur_y = value,
                                _ => {}
                            }
                        }
                        if let HoldTimer::Tracking { action, .. } = hold
                            && Some(action) != HoldAction::at(layout,cur_x,cur_y,x_max,y_max,grabbed && active)
                        {
                            if action == HoldAction::Brightness && grabbed {
                                touch = Touch::Pointer;
                                if let Some(relay)=relay.as_mut(){relay.commit();}
                            }
                            hold = HoldTimer::Idle;
                        }
                        if let Touch::Key { start_x, start_y, .. } = touch
                            && dragged(cur_x - start_x, cur_y - start_y, x_max, y_max)
                        {
                            hold = HoldTimer::Idle;
                            touch = Touch::Pointer;
                            if let Some(relay) = relay.as_mut() {
                                relay.commit();
                            }
                        }
                    }
                    _ => {}
                }
                if report {
                    frame_open = false;
                    if let Some(relay) = relay.as_mut() {
                        relay.end_frame();
                        if touch_ended {
                            relay.reset();
                        }
                    }
                    touch_ended = false;
                }
            }
            // Fourth branch: fires when the hold timer's deadline elapses.
            // `std::future::pending` is the canonical "never resolves" future,
            // used here so the branch is inert when no hold is in progress.
            () = async {
                match hold {
                    HoldTimer::Tracking { deadline, .. } => tokio::time::sleep_until(deadline).await,
                    HoldTimer::Idle => std::future::pending::<()>().await,
                }
            } => {
                if let HoldTimer::Tracking {action:HoldAction::Brightness,..}=hold {
                    hold=HoldTimer::Idle;
                    touch=Touch::None;
                    if active && grabbed {
                        let _=feedback_tx.send(Feedback::ToggleDim);
                    }
                    continue;
                }
                active = !active;
                // The gesture has no other feedback, so light the grid on the
                // hold itself rather than on release.
                set_leds(&i2c_path, i2c_addr, active,level,&feedback_tx).await;
                hold = HoldTimer::Idle;
                // Suppress the cell emit that would otherwise fire on the
                // upcoming BTN_TOUCH=0: the corner hold has consumed this touch.
                touch = Touch::None;
                let _ = feedback_tx.send(Feedback::Active(active));
            }
        }

        // The grab half of the flip lands here, not inline: it may only
        // happen between touches - see `reconcile_grab`.
        if !touch_down && !frame_open {
            reconcile_grab(stream.device_mut(), &mut virt, active, &mut grabbed).await;
        }
    }

    // Clean up: LEDs off, ungrab. Mirror the Idle transition regardless of
    // whichever state we were in when the shutdown fired.
    if grabbed {
        if let Err(e) = stream.device_mut().ungrab() {
            tracing::warn!("NumberPad: evdev ungrab failed: {}", e);
        }
    }
    if active {
        set_leds(&i2c_path, i2c_addr, false, level, &feedback_tx).await;
    }
}

/// Grabs or releases the touchpad to match `desired`, and does nothing when
/// it already does.
///
/// Callers must only reach here with no finger on the pad and no event frame
/// half-read. `EVIOCGRAB` diverts events the instant it takes effect, so
/// grabbing mid-touch leaves the compositor with a touch that never ends:
/// libinput keeps the slot alive and, since the corner press that turns the
/// NumberPad on sits in its right-edge palm zone, keeps it as a palm forever.
/// Later single-finger touches reuse that slot and are written off as the
/// same palm, killing pointing until the device is recreated at reboot.
async fn reconcile_grab(
    device: &mut Device,
    virt: &mut VirtualDevice,
    desired: bool,
    grabbed: &mut bool,
) {
    if desired == *grabbed {
        return;
    }
    let result = if desired {
        device.grab()
    } else {
        device.ungrab()
    };
    match result {
        Ok(()) => {
            *grabbed = desired;
            if desired {
                ensure_numlock_on(virt).await;
            }
        }
        Err(e) => {
            tracing::warn!("NumberPad: evdev grab({}) failed: {}", desired, e);
        }
    }
}

/// Drives the NumberPad LEDs. The controller wants an unlock packet before it
/// accepts the enable byte. Logs and continues on failure - a dark grid
/// should not stop the keys from working.
///
/// Separate from the grab above because the two are applied at different
/// moments: the LEDs follow the user's toggle immediately.
async fn set_leds(
    i2c_path: &Path,
    i2c_addr: u16,
    on: bool,
    level: Option<u8>,
    tx: &mpsc::UnboundedSender<Feedback>,
) {
    let tx = tx.clone();
    let path = i2c_path.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || {
        if on {
            if let Err(e) = i2c_send(&path, i2c_addr, STATE_UNLOCK) {
                tracing::warn!("NumberPad: i2c unlock failed: {}", e);
            }
            if let Err(e) = i2c_send(&path, i2c_addr, STATE_ENABLE) {
                tracing::warn!("NumberPad: i2c enable failed: {}", e);
            } else if let Some(byte) = level {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if i2c_send(&path, i2c_addr, byte).is_err() {
                    let _ = tx.send(Feedback::BrightnessFailed);
                }
            }
        } else if let Err(e) = i2c_send(&path, i2c_addr, STATE_DISABLE) {
            tracing::warn!("NumberPad: i2c disable failed: {}", e);
        }
    })
    .await;
}

/// Emits a press-then-release sequence for `keys` through the virtual device.
/// Presses fire in order, releases fire in reverse — so for `[Shift, 5]` the
/// timeline is Shift-down, 5-down, 5-up, Shift-up, which is the textbook
/// modifier ordering. `emit` auto-appends a `SYN_REPORT` per call.
fn emit_tap(virt: &mut VirtualDevice, keys: &[KeyCode]) {
    for key in keys {
        let press = InputEvent::new(evdev::EventType::KEY.0, key.0, 1);
        if let Err(e) = virt.emit(&[press]) {
            tracing::warn!("NumberPad: emit press failed: {}", e);
            return;
        }
    }
    for key in keys.iter().rev() {
        let release = InputEvent::new(evdev::EventType::KEY.0, key.0, 0);
        if let Err(e) = virt.emit(&[release]) {
            tracing::warn!("NumberPad: emit release failed: {}", e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use numberpad_layouts::for_product;

    const PRODUCT: &str = "ASUS Zenbook 14 UX3405CA_UX3405CA";

    fn hit(x: i32, y: i32) -> Option<usize> {
        cell_for(x, y, WIDTH, HEIGHT, for_product(PRODUCT))
    }

    #[test]
    fn brightness_corner_is_active_only_and_never_types() {
        let ca = for_product(PRODUCT);
        for (x, y) in [(0, 0), (130, 140), (250, 250)] {
            assert_eq!(
                HoldAction::at(ca, x, y, WIDTH, HEIGHT, true),
                Some(HoldAction::Brightness)
            );
            assert_eq!(HoldAction::at(ca, x, y, WIDTH, HEIGHT, false), None);
            assert_eq!(hit(x, y), None);
        }
        for (x, y) in [(-1, 20), (20, -1), (251, 200), (200, 251)] {
            assert_eq!(HoldAction::at(ca, x, y, WIDTH, HEIGHT, true), None);
        }
        let ma = for_product("UX3405MA");
        assert_eq!(HoldAction::at(ma, 100, 100, WIDTH, HEIGHT, true), None);
        assert_eq!(brightness(ma, true), None);
        assert_eq!(brightness(ca, true), Some(0x44));
        assert_eq!(brightness(ca, false), Some(0x48));
    }

    #[test]
    fn equals_is_always_a_plain_key() {
        let ca = for_product(PRODUCT);
        let at = |x, y, active| HoldAction::at(ca, x, y, WIDTH, HEIGHT, active);
        assert_eq!(at(3527, 1967, true), None);
        assert_eq!(
            ca.cells[hit(3527, 1967).unwrap()].unwrap().keys,
            [KeyCode::KEY_KPEQUAL]
        );
        assert_eq!(at(3527, 1967, false), None);
        assert_eq!(at(2788, 1967, true), None);
        assert_eq!(at(4000, 100, false), Some(HoldAction::Toggle));
        assert_eq!(
            HoldAction::at(for_product("UX3405MA"), 3527, 1967, WIDTH, HEIGHT, true),
            None
        );
    }

    #[test]
    fn toggle_duration() {
        assert_eq!(hold_duration(for_product(PRODUCT)).as_millis(), 500);
        assert_eq!(hold_duration(for_product("UX3405MA")).as_millis(), 1000);
        assert_eq!(hold_duration(for_product("Other")).as_millis(), 1000);
    }

    #[test]
    fn product_and_controller() {
        let grid = for_product(PRODUCT);
        assert!(grid.ux3405ca);
        assert_eq!((grid.cols, grid.rows), (5, 4));
        for model in ["UX3405MA", "UM3402", "B3302", "Other"] {
            let other = for_product(model);
            assert!(!other.ux3405ca);
            assert_eq!(other.cols, if model == "Other" { 4 } else { 5 });
            assert_eq!(cell_for(0, 0, WIDTH, HEIGHT, other), Some(0));
        }
        assert!(target_pad("ASUF1415:00 2808:0224 Touchpad"));
        assert!(!target_pad("ASUF1415:00 2808:0224 Mouse"));
        assert!(!target_pad("ASUF1415:00 2808:0224 Keyboard"));
    }

    #[test]
    fn all_legends() {
        let grid = for_product(PRODUCT);
        let expected: [&[KeyCode]; 20] = [
            &[KeyCode::KEY_KP7],
            &[KeyCode::KEY_KP8],
            &[KeyCode::KEY_KP9],
            &[KeyCode::KEY_KPSLASH],
            &[KeyCode::KEY_BACKSPACE],
            &[KeyCode::KEY_KP4],
            &[KeyCode::KEY_KP5],
            &[KeyCode::KEY_KP6],
            &[KeyCode::KEY_KPASTERISK],
            &[KeyCode::KEY_BACKSPACE],
            &[KeyCode::KEY_KP1],
            &[KeyCode::KEY_KP2],
            &[KeyCode::KEY_KP3],
            &[KeyCode::KEY_KPMINUS],
            &[KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_5],
            &[KeyCode::KEY_KP0],
            &[KeyCode::KEY_KPDOT],
            &[KeyCode::KEY_KPENTER],
            &[KeyCode::KEY_KPPLUS],
            &[KeyCode::KEY_KPEQUAL],
        ];
        for (r, y) in [452, 957, 1462, 1967].into_iter().enumerate() {
            for (c, x) in [570, 1309, 2049, 2788, 3527].into_iter().enumerate() {
                let idx = hit(x, y).unwrap();
                assert_eq!(grid.cells[idx].unwrap().keys, expected[5 * r + c]);
            }
        }
        assert_eq!(
            grid.cells[hit(3527, 705).unwrap()].unwrap().keys,
            &[KeyCode::KEY_BACKSPACE]
        );
    }

    #[test]
    fn six_plus_equal_and_multiply() {
        for (x, y, key) in [
            (2048, 960, KeyCode::KEY_KP6),
            (2788, 1960, KeyCode::KEY_KPPLUS),
            (3527, 1960, KeyCode::KEY_KPEQUAL),
            (2788, 960, KeyCode::KEY_KPASTERISK),
        ] {
            assert_eq!(
                for_product(PRODUCT).cells[hit(x, y).unwrap()].unwrap().keys,
                &[key]
            );
        }
    }

    #[test]
    fn boundaries_and_icons() {
        for (i, x) in [940, 1679, 2419, 3158].into_iter().enumerate() {
            assert_eq!(hit(x - 1, 450), Some(i));
            assert_eq!(hit(x, 450), Some(i + 1));
        }
        for (i, y) in [705, 1210, 1715].into_iter().enumerate() {
            assert_eq!(hit(570, y - 1), Some(i * 5));
            assert_eq!(hit(570, y), Some((i + 1) * 5));
        }
        for (x, y) in [
            (199, 500),
            (3897, 500),
            (500, 199),
            (500, 2219),
            (250, 250),
            (3847, 250),
            (0, 0),
            (WIDTH, HEIGHT),
            (-1, 500),
        ] {
            assert_eq!(hit(x, y), None);
        }
        assert_eq!(hit(200, 500), Some(0));
        assert_eq!(hit(3896, 2218), Some(19));
        assert_eq!(hit(500, 200), Some(0));
        assert!(in_top_right_zone(
            3847,
            250,
            WIDTH,
            HEIGHT,
            for_product(PRODUCT)
        ));
        assert!(!in_top_right_zone(
            3527,
            452,
            WIDTH,
            HEIGHT,
            for_product(PRODUCT)
        ));
    }

    #[test]
    fn shifted_and_scaled_axes() {
        let x = Axis {
            min: 100,
            max: 8294,
        };
        let y = Axis {
            min: -50,
            max: 4548,
        };
        assert_eq!(
            hit(x.project(4196, WIDTH), y.project(1870, HEIGHT)),
            Some(7)
        );
        assert_eq!(x.project(99, WIDTH), -1);
        assert_eq!(x.project(8294, WIDTH), WIDTH);
        assert_eq!(Axis { min: 0, max: 0 }.project(0, WIDTH), -1);
    }
}
