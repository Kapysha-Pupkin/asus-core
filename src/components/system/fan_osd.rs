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

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk4 as gtk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{Layer, LayerShell};
use rust_i18n::t;

use crate::services::commands::is_cosmic_desktop;
use crate::services::dbus::FanProfile;

struct OsdState {
    window: gtk::Window,
    panel: gtk::Stack,
    started: Rc<Cell<Option<std::time::Instant>>>,
    timeout: Option<glib::SourceId>,
}

thread_local! {
    static OSD: RefCell<Option<OsdState>> = const { RefCell::new(None) };
}

fn page(profile: FanProfile) -> &'static str {
    match profile {
        FanProfile::Performance => "performance",
        FanProfile::Balanced => "balanced",
        FanProfile::Quiet | FanProfile::LowPower => "quiet",
    }
}

fn frame(panel: &gtk::Stack, progress: f64) {
    // Exchange equal amounts of top and bottom space. The surface never
    // resizes, so even a compositor without layer-shell keeps its centre.
    let remaining = (1.0 - progress).powi(3);
    let offset = (10.0 * remaining).round() as i32;
    panel.set_margin_top(24 + offset);
    panel.set_margin_bottom(24 - offset);
    panel.set_opacity((progress * 1.6).min(1.0));
}

impl OsdState {
    fn replay(&self, name: &str) {
        self.panel.set_visible_child_name(name);
        if !self.panel.settings().is_gtk_enable_animations() {
            self.started.set(None);
            frame(&self.panel, 1.0);
            return;
        }
        frame(&self.panel, 0.0);
        // Rapid presses restart the same frame callback from zero.
        if self
            .started
            .replace(Some(std::time::Instant::now()))
            .is_some()
        {
            return;
        }
        let started = self.started.clone();
        self.panel.add_tick_callback(move |panel, _| {
            let Some(start) = started.get() else {
                return glib::ControlFlow::Break;
            };
            let progress = (start.elapsed().as_secs_f64() / 0.16).min(1.0);
            frame(panel, progress);
            if progress >= 1.0 {
                started.set(None);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }
}

fn build() -> OsdState {
    let window = gtk::Window::new();
    window.set_decorated(false);
    window.set_resizable(false);
    window.set_focusable(false);
    window.set_can_target(false);
    window.add_css_class("fan-osd-window");

    if gtk4_layer_shell::is_supported() {
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_namespace(Some("ayuz-osd"));
        window.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::None);
    }

    let panel = gtk::Stack::new();
    panel.set_hhomogeneous(true);
    panel.set_vhomogeneous(true);
    panel.add_css_class("fan-osd");
    for (name, title) in [
        ("ac-connected", t!("osd_ac_connected")),
        ("on-battery", t!("osd_on_battery")),
        ("mic-off", t!("osd_mic_off")),
        ("mic-on", t!("osd_mic_on")),
        ("performance", t!("osd_performance")),
        ("balanced", t!("osd_balanced")),
        ("quiet", t!("osd_quiet")),
        ("beam-off", t!("osd_beam_off")),
        ("beam-front", t!("osd_beam_front")),
        ("beam-left", t!("osd_beam_left")),
        ("beam-right", t!("osd_beam_right")),
        ("error", t!("osd_beam_error")),
        ("voice-error", t!("zen_voice_error")),
    ] {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
        row.set_size_request(272, 272);
        let symbol = if name == "voice-error" { "error" } else { name };
        let icon = gtk::Image::from_file(format!("/usr/share/ayuz/osd/{symbol}.svg"));
        icon.set_pixel_size(144);
        icon.set_margin_top(35);
        icon.set_halign(gtk::Align::Center);
        let label = gtk::Label::new(Some(&title));
        label.add_css_class("fan-osd-label");
        label.set_justify(gtk::Justification::Center);
        label.set_wrap(true);
        label.set_max_width_chars(21);
        label.set_margin_start(10);
        label.set_margin_end(10);
        label.set_size_request(-1, 76);
        row.append(&icon);
        row.append(&label);
        panel.add_named(&row, Some(name));
    }
    window.set_child(Some(&panel));

    OsdState {
        window,
        panel,
        started: Rc::new(Cell::new(None)),
        timeout: None,
    }
}

/// Display a transient on-screen indicator showing the active fan profile.
///
/// Auto-dismisses after 1.5 s. Subsequent calls reuse the same window and
/// reset the dismiss timer. The caller is responsible for honouring the
/// `fan_osd_enabled` user preference via `enabled`. No-ops silently when the
/// GTK display is not yet initialised.
pub fn show(profile: FanProfile, enabled: bool) {
    if enabled {
        show_page(page(profile));
    }
}

pub fn show_beam(value: Option<u32>) {
    show_page(match value {
        Some(0) => "beam-off",
        Some(7) => "beam-front",
        Some(1..=6) => "beam-left",
        Some(8..=13) => "beam-right",
        _ => "error",
    });
}

pub fn show_power(on_battery: bool) {
    show_page(if on_battery {
        "on-battery"
    } else {
        "ac-connected"
    });
}

pub fn voice_error() {
    show_page("voice-error");
}

pub fn register_mic_actions() {
    for page in ["mic-off", "mic-on"] {
        let action = gtk::gio::SimpleAction::new(&format!("osd-{page}"), None);
        action.connect_activate(move |_, _| show_page(page));
        relm4::main_application().add_action(&action);
    }
}

fn show_page(name: &str) {
    if gtk::gdk::Display::default().is_none() {
        return;
    }

    OSD.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(build());
        }
        let state = slot.as_mut().unwrap();

        state.replay(name);
        state.window.set_opacity(1.0);
        state.window.set_visible(true);
        if gtk4_layer_shell::is_supported() {
            state.window.present();
        }

        if let Some(id) = state.timeout.take() {
            id.remove();
        }
        state.timeout = Some(glib::timeout_add_local_once(
            Duration::from_millis(1500),
            move || {
                OSD.with(|cell| {
                    if let Some(s) = cell.borrow_mut().as_mut() {
                        if is_cosmic_desktop() {
                            // Keep the layer-shell surface mapped to avoid a
                            // wl_surface.leave-after-destroy race on COSMIC.
                            s.window.set_opacity(0.0);
                        } else {
                            s.window.set_visible(false);
                        }
                        s.timeout = None;
                    }
                });
            },
        ));
    });
}
