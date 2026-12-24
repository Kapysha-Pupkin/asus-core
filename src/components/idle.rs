// SPDX-License-Identifier: GPL-3.0-or-later
use gtk4::{self as gtk, gio};
use relm4::adw::{self, prelude::*};
use rust_i18n::t;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
const POWER: &str = "org.gnome.settings-daemon.plugins.power";
const SESSION: &str = "org.gnome.desktop.session";
const OTHER: u32 = u32::MAX;

fn duration(n: u32) -> String {
    match n {
        OTHER => t!("other_action").into_owned(),
        0 => t!("timer_off").into_owned(),
        1..60 => format!("{n} {}", t!("timer_sec")),
        _ if n % 60 == 0 => format!("{} {}", n / 60, t!("timer_min")),
        _ => format!(
            "{} {} {} {}",
            n / 60,
            t!("timer_min"),
            n % 60,
            t!("timer_sec")
        ),
    }
}
// GNOME 50 gsd-power-manager.c and gsd-power-constants.h.
fn dim_delay(blank: u32) -> u32 {
    if blank == 0 {
        60
    } else if blank < 20 {
        0
    } else {
        blank / 2
    }
}
fn hint(r: &adw::SwitchRow, blank: u32) {
    let seconds = dim_delay(blank);
    let text = if r.is_active() && seconds > 0 {
        t!("idle_dim_hint", delay = duration(seconds))
    } else {
        t!("idle_dim_off")
    };
    r.set_subtitle(&text);
}
#[derive(Clone, Copy)]
enum Timer {
    Blank,
    Sleep(&'static str),
}
impl Timer {
    fn read(self, s: &gio::Settings) -> u32 {
        match self {
            Self::Blank => s.uint("idle-delay"),
            Self::Sleep(src) => match s.string(&format!("sleep-inactive-{src}-type")).as_str() {
                "nothing" => 0,
                "suspend" => s.int(&format!("sleep-inactive-{src}-timeout")).max(0) as u32,
                _ => OTHER,
            },
        }
    }
    fn write(self, s: &gio::Settings, seconds: u32) {
        if seconds == OTHER {
            return;
        }
        match self {
            Self::Blank => {
                let _ = s.set_uint("idle-delay", seconds);
            }
            Self::Sleep(src) => {
                let action = format!("sleep-inactive-{src}-type");
                if seconds == 0 {
                    let _ = s.set_string(&action, "nothing");
                } else {
                    // Commit action and timeout together without changing the shared settings object.
                    let pending = gio::Settings::new(POWER);
                    pending.delay();
                    if pending
                        .set_int(&format!("sleep-inactive-{src}-timeout"), seconds as i32)
                        .is_ok()
                        && pending.set_string(&action, "suspend").is_ok()
                    {
                        pending.apply();
                    } else {
                        pending.revert();
                    }
                }
            }
        }
    }
    fn values(self, current: u32) -> Vec<u32> {
        let mut list = match self {
            Self::Blank => vec![0, 60, 120, 180, 240, 300, 480, 600, 720, 900, 1800, 3600],
            Self::Sleep(_) => vec![
                0, 300, 600, 900, 1200, 1500, 1800, 2700, 3600, 4800, 5400, 6000, 7200,
            ],
        };
        if !list.contains(&current) {
            list.push(current);
        }
        list
    }
}
fn timer(
    group: &adw::PreferencesGroup,
    title: &str,
    kind: Timer,
    s: &gio::Settings,
) -> gtk::DropDown {
    let line = adw::ActionRow::new();
    line.set_title(title);
    if matches!(kind, Timer::Blank) {
        line.set_subtitle(&t!("blank_hint"));
    }
    let choices = Rc::new(RefCell::new(kind.values(kind.read(s))));
    let names = gtk::StringList::new(&[]);
    for &seconds in choices.borrow().iter() {
        names.append(&duration(seconds));
    }
    let menu = gtk::DropDown::new(Some(names.clone()), None::<gtk::Expression>);
    menu.set_valign(gtk::Align::Center);
    menu.set_width_request(108);
    line.add_suffix(&menu);
    group.add(&line);
    let busy = Rc::new(Cell::new(false));
    let guard = busy.clone();
    let weak = menu.downgrade();
    let options = choices.clone();
    let sync = move |s: &gio::Settings| {
        let Some(menu) = weak.upgrade() else { return };
        let now = kind.read(s);
        guard.set(true);
        // Keep the model stable during selection notifications, including synchronous
        // GSettings echoes. Append custom timeouts from other GNOME settings clients.
        let index = options.borrow().iter().position(|&x| x == now);
        let index = index.unwrap_or_else(|| {
            options.borrow_mut().push(now);
            names.append(&duration(now));
            options.borrow().len() - 1
        });
        if menu.selected() != index as u32 {
            menu.set_selected(index as u32);
        }
        guard.set(false);
    };
    sync(s);
    let refresh = sync.clone();
    s.connect_changed(None, move |s, key| {
        if match kind {
            Timer::Blank => key == "idle-delay",
            Timer::Sleep(src) => key.starts_with(&format!("sleep-inactive-{src}-")),
        } {
            refresh(s);
        }
    });
    let settings = s.clone();
    menu.connect_selected_notify(move |m| {
        if busy.get() {
            return;
        }
        let current = kind.read(&settings);
        let next = choices.borrow().get(m.selected() as usize).copied();
        if let Some(next) = next
            && next != current
        {
            kind.write(&settings, next);
            if kind.read(&settings) != next {
                sync(&settings);
            }
        }
    });
    menu
}
pub fn install(page: &adw::PreferencesPage) {
    let power = gio::Settings::new(POWER);
    let session = gio::Settings::new(SESSION);
    let group = adw::PreferencesGroup::new();
    group.set_title(&t!("idle_group"));
    group.set_description(Some(&t!("idle_note")));
    let dim = adw::SwitchRow::new();
    dim.set_title(&t!("zen_idle_dim"));
    power.bind("idle-dim", &dim, "active").build();
    hint(&dim, session.uint("idle-delay"));
    let clock = session.clone();
    dim.connect_active_notify(move |r| hint(r, clock.uint("idle-delay")));
    let weak = dim.downgrade();
    session.connect_changed(Some("idle-delay"), move |s, _| {
        if let Some(r) = weak.upgrade() {
            hint(&r, s.uint("idle-delay"));
        }
    });
    group.add(&dim);
    timer(&group, &t!("blank_title"), Timer::Blank, &session);
    timer(&group, &t!("sleep_bat"), Timer::Sleep("battery"), &power);
    timer(&group, &t!("sleep_ac"), Timer::Sleep("ac"), &power);
    let saver = adw::SwitchRow::new();
    saver.set_title(&t!("low_saver"));
    power
        .bind("power-saver-profile-on-low-battery", &saver, "active")
        .build();
    group.add(&saver);
    page.add(&group);
}
#[test]
fn dim_intervals() {
    assert_eq!(dim_delay(0), 60);
    assert_eq!(dim_delay(300), 150);
    assert_eq!(dim_delay(60), 30);
    assert_eq!(dim_delay(19), 0);
}
#[cfg(test)]
pub fn smoke() {
    assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("memory"));
    let group = adw::PreferencesGroup::new();
    let session = gio::Settings::new(SESSION);
    let power = gio::Settings::new(POWER);
    let blank = timer(&group, "blank", Timer::Blank, &session);
    session.set_uint("idle-delay", 300).unwrap();
    assert_eq!(blank.selected(), 5);
    blank.set_selected(0);
    assert_eq!(session.uint("idle-delay"), 0);
    let bat = timer(&group, "bat", Timer::Sleep("battery"), &power);
    let ac = timer(&group, "ac", Timer::Sleep("ac"), &power);
    bat.set_selected(3);
    assert_eq!(Timer::Sleep("battery").read(&power), 900);
    ac.set_selected(1);
    assert_eq!(Timer::Sleep("ac").read(&power), 300);
    bat.set_selected(0);
    assert_eq!(power.string("sleep-inactive-battery-type"), "nothing");
    assert_eq!(power.int("sleep-inactive-battery-timeout"), 900);
    power.set_int("sleep-inactive-ac-timeout", 777).unwrap();
    assert_eq!(
        ac.selected() as usize,
        Timer::Sleep("ac").values(777).len() - 1
    );
    assert_eq!(Timer::Sleep("ac").read(&power), 777);
}
