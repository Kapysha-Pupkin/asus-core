// SPDX-License-Identifier: GPL-3.0-or-later
use crate::services::config::AppConfig;
use gtk4::{self as gtk, gio, glib};
use relm4::adw::{self, prelude::*};
use rust_i18n::t;
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

fn read(dir: &Path, file: &str) -> Option<String> {
    Some(fs::read_to_string(dir.join(file)).ok()?.trim().to_owned())
}
fn num(dir: &Path, file: &str) -> Option<f64> {
    read(dir, file)?.parse().ok()
}
fn find(base: &str, field: &str, value: &str) -> Option<PathBuf> {
    fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| read(p, field).as_deref() == Some(value))
}
fn eta(energy: f64, power: f64) -> String {
    if power < 0.1 || energy <= 0.0 {
        return "—".into();
    }
    let mins = (60.0 * energy / power).round() as u64;
    format!("{}:{:02}", mins / 60, mins % 60)
}
fn ambient_kelvin() -> Option<u32> {
    for entry in fs::read_dir("/sys/bus/iio/devices").ok()?.flatten() {
        let p = entry.path();
        if let (Some(raw), Some(scale)) =
            (num(&p, "in_colortemp_raw"), num(&p, "in_colortemp_scale"))
        {
            let temp = (raw + num(&p, "in_colortemp_offset").unwrap_or(0.0)) * scale;
            if (1000.0..=15000.0).contains(&temp) {
                return Some(((temp / 100.).round() as u32 * 100).clamp(2700, 6500));
            }
        }
    }
    None
}

pub(super) fn snapshot(cpu: &str) -> [String; 6] {
    let mut values = std::array::from_fn(|_| "—".to_string());
    if let Some(b) = fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            read(p, "type").as_deref() == Some("Battery")
                && read(p, "scope").as_deref() != Some("Device")
        })
    {
        let wh = |file| num(&b, file).map(|v| v / 1e6);
        let full = wh("energy_full");
        let target = num(&b, "charge_control_end_threshold");
        let cycles = read(&b, "cycle_count").unwrap_or("—".into());
        if let (Some(f), Some(d)) = (full, wh("energy_full_design"))
            && d > 0.0
        {
            values[0] = format!(
                "{:.1}%  ·  {} {:.1}%  ·  {:.1} / {:.1} {}  ·  {} {}",
                100.0 * f / d,
                t!("zen_wear"),
                (100.0 - 100.0 * f / d).max(0.0),
                f,
                d,
                t!("zen_wh"),
                t!("zen_cycles"),
                cycles
            );
        }
        let status = read(&b, "status").unwrap_or_default();
        let state = match status.as_str() {
            "Charging" => t!("zen_charging"),
            "Discharging" => t!("zen_discharge"),
            "Full" | "Not charging" => t!("zen_idle"),
            _ => "—".into(),
        };
        let limit = target.map(|n| format!("{n:.0}%")).unwrap_or("—".into());
        values[1] = format!("{state}  ·  {} {limit}", t!("zen_cap"));
        if let (Some(now), Some(w), Some(f)) = (wh("energy_now"), wh("power_now"), full) {
            let remaining = match status.as_str() {
                "Charging" => f * target.unwrap_or(100.0) / 100.0 - now,
                "Discharging" => now,
                _ => 0.0,
            };
            values[1].push_str(&format!(
                "  ·  {w:.1} {}  ·  ≈ {}",
                t!("zen_w"),
                eta(remaining, w)
            ));
        }
    }
    let sensor = |name, field| num(&find("/sys/class/hwmon", "name", name)?, field);
    let temp = |name| {
        sensor(name, "temp1_input")
            .map(|v| format!("{:.0} °C", v / 1000.))
            .unwrap_or("—".into())
    };
    let rpm = |field| {
        sensor("asus", field)
            .map(|v| format!("{v:.0}"))
            .unwrap_or("—".into())
    };
    values[2] = format!("CPU  {cpu}  ·  SSD  {}", temp("nvme"));
    let profile = match read(Path::new("/sys/firmware/acpi"), "platform_profile").as_deref() {
        Some("quiet" | "low-power") => t!("fan_quiet_title"),
        Some("balanced") => t!("fan_balanced_title"),
        Some("performance") => t!("fan_performance_title"),
        _ => "—".into(),
    };
    let speed = rpm("fan1_input");
    values[3] = if speed == "—" {
        profile.to_string()
    } else {
        format!("{}  {speed} {}  ·  {profile}", t!("zen_fan"), t!("zen_rpm"))
    };
    let k = read(
        Path::new("/sys/class/leds/asus::kbd_backlight"),
        "brightness",
    )
    .unwrap_or("—".into());
    values[4] = format!("{}  {k}/3", t!("tab_keyboard"));
    if let Ok(dirs) = fs::read_dir("/sys/bus/iio/devices") {
        for dir in dirs.flatten() {
            let p = dir.path();
            for (key, unit) in [
                ("illuminance", t!("zen_lux").to_string()),
                ("colortemp", "K".into()),
            ] {
                if let (Some(raw), Some(scale)) = (
                    num(&p, &format!("in_{key}_raw")),
                    num(&p, &format!("in_{key}_scale")),
                ) {
                    let v = (raw + num(&p, &format!("in_{key}_offset")).unwrap_or(0.0)) * scale;
                    values[4].push_str(&format!("  ·  {v:.0} {unit}"));
                }
            }
        }
    }
    let checks = [
        ("/dev/uinput", "uinput"),
        ("/sys/class/backlight/intel_backlight", "Intel"),
        ("/usr/bin/wpctl", "PipeWire"),
        ("/usr/bin/easyeffects", "EasyEffects"),
        ("/usr/bin/brightnessctl", "brightnessctl"),
        ("/usr/bin/playerctl", "playerctl"),
    ];
    values[5] = checks
        .iter()
        .filter(|(path, _)| Path::new(path).exists())
        .map(|(_, title)| format!("✓ {title}"))
        .collect::<Vec<_>>()
        .join("   ");
    values
}

fn group(title: &str) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(title);
    group
}
fn row(parent: &adw::PreferencesGroup, title: &str) -> adw::ActionRow {
    let r = adw::ActionRow::new();
    r.set_title(title);
    r.set_use_markup(false);
    parent.add(&r);
    r
}
fn switch(
    parent: &adw::PreferencesGroup,
    title: &str,
    hint: &str,
    on: bool,
    f: impl Fn(bool) + 'static,
) {
    let s = adw::SwitchRow::new();
    s.set_title(title);
    s.set_subtitle(hint);
    s.set_active(on);
    s.connect_active_notify(move |s| f(s.is_active()));
    parent.add(&s);
}
fn setting(parent: &adw::PreferencesGroup, schema: &str, key: &str, title: &str) {
    if gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup(schema, true))
        .is_some_and(|s| s.has_key(key))
    {
        let r = adw::SwitchRow::new();
        r.set_title(title);
        gio::Settings::new(schema).bind(key, &r, "active").build();
        parent.add(&r);
    }
}
fn run(action: &str, status: &adw::ActionRow) {
    let Ok(proc) = gio::Subprocess::newv(
        &[
            "/usr/bin/python3".as_ref(),
            "-I".as_ref(),
            "-B".as_ref(),
            "/usr/share/ayuz/zenbook.py".as_ref(),
            action.as_ref(),
        ],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    ) else {
        status.set_subtitle(&t!("zen_failed"));
        return;
    };
    let status = status.clone();
    status.set_sensitive(false);
    status.set_subtitle(&t!("home_loading"));
    glib::spawn_future_local(async move {
        let result = proc.communicate_utf8_future(None).await;
        status.set_sensitive(true);
        if let Ok((Some(msg), _)) = result
            && proc.is_successful()
        {
            status.set_subtitle(msg.trim());
        } else {
            status.set_subtitle(&t!("zen_failed"));
        }
    });
}
fn buttons(
    parent: &adw::PreferencesGroup,
    title: &str,
    items: &[(&str, &'static str)],
) -> adw::ActionRow {
    let r = row(parent, title);
    let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    box_.add_css_class("linked");
    box_.set_valign(gtk::Align::Center);
    for &(label, action) in items {
        let b = gtk::Button::with_label(label);
        let button = b.downgrade();
        let value = label.to_owned();
        r.connect_subtitle_notify(move |row| {
            if let Some(b) = button.upgrade() {
                let active = row
                    .subtitle()
                    .is_some_and(|s| s == value.as_str() || s.as_str() == format!("⌨  {value}/3"));
                if active {
                    b.add_css_class("suggested-action");
                } else {
                    b.remove_css_class("suggested-action");
                }
            }
        });
        let weak = r.downgrade();
        b.connect_clicked(move |_| {
            if let Some(r) = weak.upgrade() {
                run(action, &r)
            }
        });
        box_.append(&b);
    }
    r.add_suffix(&box_);
    r
}

pub(super) fn monitor() -> (adw::PreferencesGroup, [adw::ActionRow; 6]) {
    let monitor = group(&t!("zen_monitor"));
    let rows = [
        t!("zen_health"),
        t!("zen_flow"),
        t!("zen_temp"),
        t!("zen_fans"),
        t!("zen_light"),
        t!("zen_diag"),
    ]
    .map(|s| row(&monitor, &s));
    for (r, icon) in rows.iter().zip([
        "battery-level-80-symbolic",
        "power-profile-balanced-symbolic",
        "computer-symbolic",
        "power-profile-performance-symbolic",
        "weather-clear-symbolic",
        "preferences-system-symbolic",
    ]) {
        let image = gtk::Image::from_icon_name(icon);
        image.add_css_class("dim-label");
        r.add_prefix(&image);
    }
    (monitor, rows)
}

const EFFECT_LED: &str = "ayuz::mic_effect";

fn effect_request(leds: &Path, on: bool) -> Option<glib::Variant> {
    let dir = leds.join(EFFECT_LED);
    if read(&dir, "max_brightness").as_deref() != Some("1") || !dir.join("brightness").exists() {
        return None;
    }
    Some(("leds", EFFECT_LED, u32::from(on)).to_variant())
}

// Only mirror confirmed TDFB changes. Never touch micmute.
fn set_effect_led(on: bool) {
    let Some(args) = effect_request(Path::new("/sys/class/leds"), on) else {
        return;
    };
    let result = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).and_then(|bus| {
        bus.call_sync(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
    });
    if let Err(e) = result {
        tracing::warn!("F10 LED: {e}");
    }
}

// A single consumer serializes rapid presses and verifies the hardware state
// before updating either the direction selector or the F10 indicator.
fn beam_controls(audio: &adw::PreferencesPage, cycle: bool) -> relm4::Sender<String> {
    let group = group(&t!("beam_title"));
    group.set_visible(false);
    let direction = adw::ComboRow::new();
    direction.set_title(&t!("beam_angle"));
    direction.set_subtitle(&t!("beam_hint"));
    let names = gtk::StringList::new(&[&t!("beam_off")]);
    for angle in (-90_i32..=90).step_by(15) {
        let text = if angle == 0 {
            t!("beam_front").to_string()
        } else {
            let side = if angle < 0 {
                t!("beam_left")
            } else {
                t!("beam_right")
            };
            format!("{side} {}°", angle.abs())
        };
        names.append(&text);
    }
    direction.set_model(Some(&names));
    group.add(&direction);
    switch(
        &group,
        &t!("beam_cycle"),
        &t!("beam_cycle_hint"),
        cycle,
        |v| {
            AppConfig::update(|c| c.zen_beam_cycle = v);
        },
    );
    audio.add(&group);
    let (tx, rx) = relm4::channel::<String>();
    let syncing = Rc::new(std::cell::Cell::new(false));
    let guard = syncing.clone();
    let select = tx.clone();
    direction.connect_selected_notify(move |s| {
        if !guard.get() && s.selected() <= 13 {
            select.emit(s.selected().to_string());
        }
    });
    let refresh = tx.clone();
    audio.connect_map(move |_| refresh.emit("read".into()));
    tx.emit("read".into());
    let weak = direction.downgrade();
    let group = group.downgrade();
    glib::spawn_future_local(async move {
        let mut last = 0;
        while let Some(action) = rx.recv().await {
            let (Some(row), Some(group)) = (weak.upgrade(), group.upgrade()) else {
                break;
            };
            let change = action != "read";
            let result = gio::spawn_blocking(move || {
                let out = std::process::Command::new("/usr/bin/python3")
                    .args(["-I", "-B", "/usr/share/ayuz/beam.py", &action])
                    .output()
                    .ok()?;
                if !out.status.success() {
                    return None;
                }
                std::str::from_utf8(&out.stdout)
                    .ok()?
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|v| *v <= 13)
            })
            .await
            .ok()
            .flatten();
            if let Some(value) = result {
                last = value;
                group.set_visible(true);
                // A boot-time module load starts with the LED off. Mirror the
                // confirmed mixer state on startup as well as after each change.
                let on = value != 0;
                if change
                    || read(&Path::new("/sys/class/leds").join(EFFECT_LED), "brightness")
                        .is_some_and(|level| level != if on { "1" } else { "0" })
                {
                    set_effect_led(on);
                }
            } else if !change {
                group.set_visible(false);
            }
            syncing.set(true);
            row.set_selected(last);
            syncing.set(false);
            if change {
                crate::components::system::fan_osd::show_beam(result);
            }
        }
    });
    tx
}

fn dock_mode(group: &adw::PreferencesGroup) {
    let Some(schema) = gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup("org.gnome.shell.extensions.dash-to-dock", true))
    else {
        return;
    };
    let keys = ["dock-fixed", "autohide", "intellihide", "manualhide"];
    if !keys.iter().all(|k| schema.has_key(k)) {
        return;
    }
    let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
    settings.delay();
    let row = adw::ComboRow::new();
    row.set_title(&t!("dock_mode"));
    row.set_subtitle(&t!("dock_mode_hint"));
    let names = gtk::StringList::new(&[&t!("dock_fixed"), &t!("dock_smart"), &t!("dock_edge")]);
    row.set_model(Some(&names));
    let busy = Rc::new(std::cell::Cell::new(false));
    let weak = row.downgrade();
    let updating = busy.clone();
    let refresh = move |s: &gio::Settings| {
        let Some(row) = weak.upgrade() else { return };
        updating.set(true);
        let mode = match keys.map(|k| s.boolean(k)) {
            [true, _, _, false] => 0,
            [false, true, true, false] => 1,
            [false, true, false, false] => 2,
            _ => 3,
        };
        if mode == 3 && names.n_items() == 3 {
            names.append(&t!("dock_custom"));
        } else if mode != 3 && names.n_items() > 3 {
            names.remove(3);
        }
        row.set_selected(mode);
        row.set_sensitive(keys.iter().all(|k| s.is_writable(k)));
        updating.set(false);
    };
    refresh(&settings);
    let sync = refresh.clone();
    settings.connect_changed(None, move |s, key| {
        if keys.contains(&key) && !s.has_unapplied() {
            sync(s);
        }
    });
    row.connect_selected_notify(move |row| {
        let mode = row.selected();
        if busy.get() || mode > 2 {
            return;
        }
        let values = [mode == 0, true, mode == 1, false];
        if keys
            .iter()
            .zip(values)
            .all(|(k, v)| settings.set_boolean(k, v).is_ok())
        {
            settings.apply();
        } else {
            settings.revert();
        }
        refresh(&settings);
    });
    group.add(&row);
}

fn desktop_controls(page: &adw::PreferencesPage, cfg: &AppConfig) {
    let controls = group(&t!("desktop_group"));
    controls.set_description(Some(&t!("desktop_hint")));
    switch(
        &controls,
        &t!("hide_bar"),
        &t!("hide_bar_hint"),
        cfg.hide_top_bar,
        |on| AppConfig::update(|c| c.hide_top_bar = on),
    );
    dock_mode(&controls);
    switch(
        &controls,
        &t!("glass_bar"),
        &t!("glass_bar_hint"),
        cfg.transparent_top_bar,
        |on| AppConfig::update(|c| c.transparent_top_bar = on),
    );
    switch(
        &controls,
        &t!("dim_others"),
        &t!("dim_others_hint"),
        cfg.dim_inactive,
        |on| AppConfig::update(|c| c.dim_inactive = on),
    );
    page.add(&controls);
}

pub fn start_audio(
    audio: &adw::PreferencesPage,
    shortcuts: relm4::Receiver<crate::services::fan_hotkey::Shortcut>,
) {
    let cfg = AppConfig::load();
    let voice = super::mic_gain::add(audio);
    let beam = beam_controls(audio, cfg.zen_beam_cycle);
    let mic = adw::SwitchRow::new();
    mic.set_title(&t!("zen_mic"));
    mic.set_subtitle(&t!("zen_mic_hint"));
    let process = Rc::new(RefCell::new(None::<gio::Subprocess>));
    mic.connect_active_notify(move |s| {
        if let Some(child) = process.borrow_mut().take() {
            child.force_exit();
        }
        if !s.is_active() {
            return;
        }
        let Ok(child) = gio::Subprocess::newv(
            &[
                "/usr/bin/pipewire".as_ref(),
                "-c".as_ref(),
                "/usr/share/ayuz/voice.conf".as_ref(),
            ],
            gio::SubprocessFlags::STDERR_SILENCE,
        ) else {
            s.set_active(false);
            return;
        };
        s.set_subtitle(&t!("zen_mic_hint"));
        process.replace(Some(child.clone()));
        let weak = s.downgrade();
        let process = process.clone();
        glib::spawn_future_local(async move {
            let _ = child.wait_future().await;
            if process.borrow().as_ref() == Some(&child)
                && let Some(s) = weak.upgrade()
            {
                process.take();
                s.set_active(false);
                s.set_subtitle(&t!("zen_failed"));
                crate::components::system::fan_osd::voice_error();
            }
        });
    });
    let weak = mic.downgrade();
    relm4::main_application().connect_shutdown(move |_| {
        if let Some(m) = weak.upgrade() {
            m.set_active(false)
        }
    });
    mic.set_visible(
        [
            "/usr/bin/pipewire",
            "/usr/lib/x86_64-linux-gnu/pipewire-0.3/libpipewire-module-echo-cancel.so",
            "/usr/lib/x86_64-linux-gnu/spa-0.2/aec/libspa-aec-webrtc.so",
        ]
        .iter()
        .all(|p| Path::new(p).exists()),
    );
    if mic.is_visible() {
        super::shortcuts::noise(&mic);
    }
    voice.add(&mic);

    glib::spawn_future_local(async move {
        use crate::services::fan_hotkey::Shortcut;
        while let Some(action) = shortcuts.recv().await {
            match action {
                Shortcut::Voice => {
                    let action = if AppConfig::load().zen_beam_cycle {
                        "cycle"
                    } else {
                        "toggle"
                    };
                    beam.emit(action.into());
                }
                Shortcut::Display | Shortcut::Emoji => {
                    let args: &[&str] = if action == Shortcut::Display {
                        &["/usr/bin/gnome-control-center", "display"]
                    } else {
                        &["/usr/bin/gnome-characters"]
                    };
                    let args: Vec<&std::ffi::OsStr> = args.iter().map(|s| s.as_ref()).collect();
                    if let Err(e) = gio::Subprocess::newv(&args, gio::SubprocessFlags::NONE) {
                        tracing::warn!("Zenbook shortcut: {e}");
                    }
                }
            }
        }
    });
}

// Only keep a sensor timer while both switches are enabled.
pub struct NightLight {
    settings: gio::Settings,
    wake: Rc<tokio::sync::watch::Sender<()>>,
}

impl NightLight {
    pub fn new() -> Self {
        let settings = gio::Settings::new("org.gnome.settings-daemon.plugins.color");
        let (wake, mut changes) = tokio::sync::watch::channel(());
        let wake = Rc::new(wake);
        let signal = Rc::downgrade(&wake);
        settings.connect_changed(Some("night-light-enabled"), move |_, _| {
            if let Some(tx) = signal.upgrade() {
                tx.send_replace(());
            }
        });
        let color = settings.clone();
        glib::spawn_future_local(async move {
            use futures_util::FutureExt;
            loop {
                changes.borrow_and_update();
                if color.boolean("night-light-enabled")
                    && AppConfig::load().zen_saved_kelvin.is_some()
                {
                    if let Ok(Some(v)) = gio::spawn_blocking(ambient_kelvin).await
                        && matches!(changes.has_changed(), Ok(false))
                        && color.boolean("night-light-enabled")
                        && AppConfig::load().zen_saved_kelvin.is_some()
                        && color.uint("night-light-temperature").abs_diff(v) >= 200
                    {
                        let _ = color.set_uint("night-light-temperature", v);
                    }
                    futures_util::select! {
                        _ = glib::timeout_future(Duration::from_secs(32)).fuse() => (),
                        r = changes.changed().fuse() => if r.is_err() { break; },
                    }
                } else if changes.changed().await.is_err() {
                    break;
                }
            }
        });
        Self { settings, wake }
    }
}

pub fn install(
    display: &adw::PreferencesPage,
    keyboard: &adw::PreferencesPage,
    controller: &NightLight,
) {
    let cfg = AppConfig::load();
    let screen = group("GNOME · Zenbook");
    let rate = buttons(
        &screen,
        &t!("zen_rate"),
        &[("60 Hz", "60"), ("120 Hz", "120")],
    );

    setting(
        &screen,
        "org.gnome.settings-daemon.plugins.power",
        "ambient-enabled",
        &t!("zen_ambient"),
    );
    let color = controller.settings.clone();
    let temp = row(&screen, &t!("zen_night"));
    temp.set_subtitle(&t!("zen_warm"));
    let night = gtk::Switch::new();
    night.set_valign(gtk::Align::Center);
    night.set_tooltip_text(Some(&t!("zen_night")));
    color.bind("night-light-enabled", &night, "active").build();
    let spin = gtk::SpinButton::with_range(1700., 6500., 100.);
    spin.set_valign(gtk::Align::Center);
    spin.set_value(color.uint("night-light-temperature") as f64);
    spin.set_sensitive(cfg.zen_saved_kelvin.is_none());
    let settings = color.clone();
    spin.connect_value_changed(move |s| {
        if s.is_sensitive() {
            let _ = settings.set_uint("night-light-temperature", s.value_as_int() as u32);
        }
    });
    temp.add_suffix(&spin);
    temp.add_suffix(&night);
    let weak = spin.downgrade();
    color.connect_changed(Some("night-light-temperature"), move |settings, _| {
        if let Some(spin) = weak.upgrade()
            && !spin.is_sensitive()
        {
            spin.set_value(settings.uint("night-light-temperature") as f64);
        }
    });
    let wake = controller.wake.clone();
    let picker = spin.clone();
    let settings = color.clone();
    switch(
        &screen,
        &t!("zen_kelvin"),
        &t!("zen_kelvin_hint"),
        cfg.zen_saved_kelvin.is_some(),
        move |on| {
            let old = AppConfig::load().zen_saved_kelvin;
            let saved = on.then(|| settings.uint("night-light-temperature"));
            AppConfig::update(|c| c.zen_saved_kelvin = saved);
            if !on && let Some(v) = old {
                let _ = settings.set_uint("night-light-temperature", v);
                picker.set_value(v as f64);
            }
            picker.set_sensitive(!on);
            wake.send_replace(());
        },
    );
    screen.set_visible(crate::services::commands::is_gnome_desktop());
    display.add(&screen);
    if crate::services::commands::is_gnome_desktop() {
        desktop_controls(display, &cfg);
        super::idle::install(display);
        super::shortcuts::display(display);
    }
    let keys = group("Zenbook");
    if Path::new("/usr/bin/gnome-characters").exists()
        && crate::services::commands::is_gnome_desktop()
    {
        switch(
            &keys,
            &t!("zen_emoji"),
            &t!("zen_emoji_hint"),
            cfg.zen_fn8,
            |on| AppConfig::update(|c| c.zen_fn8 = on),
        );
    }
    let light = buttons(
        &keys,
        &t!("zen_keys"),
        &[("0", "kbd0"), ("1", "kbd1"), ("2", "kbd2"), ("3", "kbd3")],
    );

    keys.set_visible(Path::new("/sys/class/leds/asus::kbd_backlight/brightness").exists());
    keyboard.add(&keys);
    // Re-read the hardware state when opening a settings tab.
    rate.connect_map(|r| run("rate", r));
    light.connect_map(|r| run("kbd", r));
}
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires an isolated GTK display and in-memory settings"]
    fn dashboard_smoke() {
        use super::*;
        assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("memory"));
        adw::init().unwrap();
        rust_i18n::set_locale("ru");
        assert_eq!(t!("tab_home").as_ref(), "Главная");
        fn highlighted(widget: &gtk::Widget) -> Vec<String> {
            let mut labels = Vec::new();
            if let Some(button) = widget.downcast_ref::<gtk::Button>()
                && button.has_css_class("suggested-action")
            {
                labels.push(button.label().unwrap().to_string());
            }
            let mut child = widget.first_child();
            while let Some(w) = child {
                labels.extend(highlighted(&w));
                child = w.next_sibling();
            }
            labels
        }
        fn find_dock(widget: &gtk::Widget) -> Option<adw::ComboRow> {
            if let Some(row) = widget.downcast_ref::<adw::ComboRow>() {
                return Some(row.clone());
            }
            let mut child = widget.first_child();
            while let Some(w) = child {
                if let Some(row) = find_dock(&w) {
                    return Some(row);
                }
                child = w.next_sibling();
            }
            None
        }
        let dock = group("Dock");
        dock_mode(&dock);
        if let Some(row) = find_dock(dock.upcast_ref()) {
            let settings = gio::Settings::new("org.gnome.shell.extensions.dash-to-dock");
            for mode in [0, 2, 1, 0] {
                row.set_selected(mode);
                assert_eq!(settings.boolean("dock-fixed"), mode == 0);
                assert!(settings.boolean("autohide"));
                if mode != 0 {
                    assert_eq!(settings.boolean("intellihide"), mode == 1);
                }
            }
        }
        crate::maintenance::smoke();
        super::super::shortcuts::smoke();
        super::super::idle::smoke();
        let group = group("Test");
        let rate = buttons(&group, "Hz", &[("60 Hz", "60"), ("120 Hz", "120")]);
        for hz in ["120 Hz", "60 Hz"] {
            rate.set_subtitle(hz);
            assert_eq!(highlighted(rate.upcast_ref()), [hz]);
        }
        rate.set_subtitle("—");
        assert!(highlighted(rate.upcast_ref()).is_empty());
        let home = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (monitor, _) = monitor();
        home.append(&monitor);
        let display = adw::PreferencesPage::new();
        install(&display, &adw::PreferencesPage::new(), &NightLight::new());
        assert!(monitor.parent().is_some());
        assert!(display.first_child().is_some());
    }

    #[test]
    fn f10_never_targets_micmute() {
        use super::*;
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("led-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for name in ["platform::micmute", EFFECT_LED] {
            let led = dir.join(name);
            fs::create_dir(&led).unwrap();
            fs::write(led.join("brightness"), "0").unwrap();
            fs::write(led.join("max_brightness"), "1\n").unwrap();
            if name != EFFECT_LED {
                assert!(effect_request(&dir, true).is_none());
            }
        }
        for on in [true, false] {
            let args = effect_request(&dir, on).unwrap();
            assert_eq!(
                args.get::<(String, String, u32)>().unwrap(),
                ("leds".into(), "ayuz::mic_effect".into(), u32::from(on))
            );
        }
        fs::write(dir.join(EFFECT_LED).join("max_brightness"), "3").unwrap();
        assert!(effect_request(&dir, true).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_settings_are_manual() {
        let cfg: super::AppConfig = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(!cfg.zen_sixty);
        assert!(!cfg.hide_top_bar && !cfg.transparent_top_bar && !cfg.dim_inactive);
        assert!(cfg.zen_saved_kelvin.is_none());
        assert!(cfg.zen_fn8);
        let disabled: super::AppConfig = serde_json::from_str(r#"{"zen_fn8":false}"#).unwrap();
        assert!(!disabled.zen_fn8);
        assert_eq!(cfg.language, "en");
    }

    #[test]
    fn estimates() {
        assert_eq!(super::eta(30., 12.), "2:30");
        assert_eq!(super::eta(0., 10.), "—");
        assert_eq!(super::eta(10., 0.), "—");
    }
}
