// SPDX-License-Identifier: GPL-3.0-or-later
use gtk4::{self as gtk, gio, glib};
use relm4::adw::{self, prelude::*};
use rust_i18n::t;
use std::{cell::Cell, rc::Rc, time::Duration};
const INPUT: &str = "@DEFAULT_AUDIO_SOURCE@";

fn volume(text: &str) -> Option<(f64, bool)> {
    let value = text
        .strip_prefix("Volume: ")?
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()?;
    value
        .is_finite()
        .then_some(((value * 100.).round(), text.contains("[MUTED]")))
}

pub fn add(page: &adw::PreferencesPage) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(&t!("mic_title"));
    let row = adw::ActionRow::new();
    row.set_title(&t!("mic_gain"));
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., 100., 1.);
    slider.set_width_request(165);
    slider.set_valign(gtk::Align::Center);
    slider.set_sensitive(false);
    let value = gtk::Label::new(None);
    value.set_width_chars(6);
    row.add_suffix(&slider);
    row.add_suffix(&value);
    group.add(&row);
    if crate::services::commands::is_gnome_desktop() {
        let quick = adw::SwitchRow::new();
        quick.set_title(&t!("mic_quick"));
        quick.set_subtitle(&t!("mic_quick_hint"));
        quick.set_active(crate::services::config::AppConfig::load().mic_quick);
        quick.connect_active_notify(|w| {
            crate::services::config::AppConfig::update(|c| c.mic_quick = w.is_active())
        });
        group.add(&quick);
    }
    page.add(&group);
    let pending = Rc::new(Cell::new(None::<u32>));
    let sync = Rc::new(Cell::new(false));
    let write = pending.clone();
    let busy = sync.clone();
    let label = value.downgrade();
    slider.connect_value_changed(move |s| {
        if !busy.get() {
            let pct = s.value().round() as u32;
            write.set(Some(pct));
            if let Some(l) = label.upgrade() {
                l.set_text(&format!("{pct} %"));
            }
        }
    });
    let weak = slider.downgrade();
    let line = row.downgrade();
    glib::spawn_future_local(async move {
        let mut ticks = 0;
        while let Some(s) = weak.upgrade() {
            let request = pending.take();
            if request.is_some() || (s.is_mapped() && ticks % 10 == 0) {
                let result = gio::spawn_blocking(move || {
                    if let Some(v) = request {
                        let _ = std::process::Command::new("/usr/bin/wpctl")
                            .args(["set-volume", INPUT, &format!("{v}%")])
                            .output();
                    }
                    let out = std::process::Command::new("/usr/bin/wpctl")
                        .env("LC_ALL", "C")
                        .args(["get-volume", INPUT])
                        .output()
                        .ok()?;
                    volume(std::str::from_utf8(&out.stdout).ok()?)
                })
                .await
                .ok()
                .flatten();
                if pending.get().is_none() {
                    s.set_sensitive(result.is_some());
                    if let Some((pct, muted)) = result {
                        sync.set(true);
                        s.set_value(pct);
                        sync.set(false);
                        value.set_text(&format!("{pct} %"));
                        if let Some(r) = line.upgrade() {
                            r.set_subtitle(&if muted {
                                t!("mic_muted")
                            } else {
                                t!("mic_device")
                            });
                        }
                    } else {
                        value.set_text("—");
                    }
                }
            }
            drop(s);
            ticks = (ticks + 1) % 10;
            glib::timeout_future(Duration::from_millis(100)).await;
        }
    });
    group
}
#[test]
fn volume_state() {
    assert_eq!(volume("Volume: 0.63 [MUTED]"), Some((63., true)));
    assert_eq!(volume("Volume: 1.00"), Some((100., false)));
    assert_eq!(volume(""), None);
}
