// SPDX-License-Identifier: GPL-3.0-or-later
use gtk4::{self as gtk, gdk, gio, glib};
use relm4::adw::{self, prelude::*};
use rust_i18n::t;
const MEDIA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const LIST: &str = "custom-keybindings";
const NEW: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/ayuz/";
pub const SOFT: &str = "soft-brightness-plus@ayuz.local";
pub const RESTORE: &str = "brightness-restore@ayuz.local";
const HOTKEYS: &str = "ayuz-oled@zenbook.local";
const CLIP: &str = "gclip@ayuz.local";

pub fn extension(uuid: &str) -> Option<gio::Settings> {
    let name = format!("org.gnome.shell.extensions.{}", uuid.split('@').next()?);
    let parent = gio::SettingsSchemaSource::default();
    for root in [glib::user_data_dir(), "/usr/share".into()] {
        let dir = root
            .join("gnome-shell/extensions")
            .join(uuid)
            .join("schemas");
        if let Ok(source) = gio::SettingsSchemaSource::from_directory(dir, parent.as_ref(), false)
            && let Some(schema) = source.lookup(&name, false)
        {
            return Some(gio::Settings::new_full(
                &schema,
                None::<&gio::SettingsBackend>,
                None,
            ));
        }
    }
    None
}

#[derive(Clone, Copy)]
struct Binding {
    path: &'static str,
    command: &'static str,
    name: &'static str,
}
const APP: Binding = Binding {
    path: NEW,
    command: "/usr/bin/ayuz",
    name: "ASUS Core",
};
const NOISE: Binding = Binding {
    path: "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/ayuz-voice/",
    command: "/usr/bin/gapplication action de.guido.ayuz toggle-noise",
    name: "Ayuz Voice",
};
impl Binding {
    fn own(self, item: &gio::Settings) -> bool {
        let cmd = item.string("command");
        cmd == self.command || (self.path == NEW && cmd == "ayuz")
    }
    fn current(self) -> String {
        let list = gio::Settings::new(MEDIA);
        for path in list.strv(LIST) {
            let item = gio::Settings::with_path(CUSTOM, &path);
            if self.own(&item) {
                return item.string("binding").to_string();
            }
        }
        String::new()
    }
    fn update(self, value: &str) -> bool {
        let list = gio::Settings::new(MEDIA);
        let mut paths: Vec<String> = list.strv(LIST).iter().map(|x| x.to_string()).collect();
        let mut target = None;
        for path in &paths {
            let item = gio::Settings::with_path(CUSTOM, path);
            if self.own(&item) {
                target.get_or_insert(item);
            } else if !value.is_empty()
                && gtk::accelerator_parse(item.string("binding")) == gtk::accelerator_parse(value)
            {
                return false;
            }
        }
        if let Some(item) = target {
            return item.set_string("binding", value).is_ok();
        }
        if value.is_empty() {
            return true;
        }
        let item = gio::Settings::with_path(CUSTOM, self.path);
        if !item.string("command").is_empty() && !self.own(&item) {
            return false;
        }
        paths.push(self.path.to_string());
        item.set_string("name", self.name).is_ok()
            && item.set_string("command", self.command).is_ok()
            && item.set_string("binding", value).is_ok()
            && list.set_strv(LIST, paths).is_ok()
    }
    fn restore(self) {
        // The launcher is unlisted while the package is absent.
        let item = gio::Settings::with_path(CUSTOM, self.path);
        if self.own(&item)
            && !gio::Settings::new(MEDIA)
                .strv(LIST)
                .iter()
                .any(|p| p.as_str() == self.path)
            && self.current().is_empty()
        {
            let value = item.string("binding");
            if !value.is_empty() {
                let _ = self.update(&value);
            }
        }
    }
}
fn launch(value: &str) -> bool {
    matches!(value, "Launch1" | "XF86Launch1")
}
fn describe(value: &str) -> String {
    if launch(value) {
        return "Fn + F12".into();
    }
    gtk::accelerator_parse(value)
        .map(|(k, m)| gtk::accelerator_get_label(k, m).to_string())
        .unwrap_or_else(|| t!("shortcut_pick").into_owned())
}

pub fn restore_launcher() {
    if let Some(source) = gio::SettingsSchemaSource::default()
        && source.lookup(MEDIA, true).is_some()
        && source.lookup(CUSTOM, true).is_some()
    {
        APP.restore();
    }
}

pub fn add(group: &adw::PreferencesGroup) {
    let Some(source) = gio::SettingsSchemaSource::default() else {
        return;
    };
    if source.lookup(MEDIA, true).is_none() || source.lookup(CUSTOM, true).is_none() {
        return;
    }
    let custom = adw::ActionRow::new();
    custom.set_title(&t!("shortcut_fn"));
    custom.set_subtitle(&t!("shortcut_help"));
    let pick = gtk::ToggleButton::with_label(&describe(&APP.current()));
    let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
    reset.set_tooltip_text(Some(&t!("fn_restore")));
    let clear = gtk::Button::from_icon_name("edit-clear-symbolic");
    clear.set_tooltip_text(Some(&t!("shortcut_clear")));
    for w in [
        pick.upcast_ref::<gtk::Widget>(),
        reset.upcast_ref(),
        clear.upcast_ref(),
    ] {
        w.set_valign(gtk::Align::Center);
        custom.add_suffix(w);
    }
    group.add(&custom);
    capture(
        &pick,
        || describe(&APP.current()),
        |binding| {
            !extension(CLIP).is_some_and(|s| s.strv(POPUP).iter().any(|k| same(k, binding)))
                && APP.update(binding)
        },
    );
    for (button, value) in [(reset, "Launch1"), (clear, "")] {
        let pick = pick.clone();
        button.connect_clicked(move |_| {
            pick.set_active(false);
            if APP.update(value) {
                pick.set_label(&describe(&APP.current()));
            } else {
                pick.set_label(&t!("shortcut_error"));
            }
        });
    }
}

pub fn noise(row: &adw::SwitchRow) {
    let Some(source) = gio::SettingsSchemaSource::default() else {
        return;
    };
    if source.lookup(MEDIA, true).is_none() || source.lookup(CUSTOM, true).is_none() {
        return;
    }
    NOISE.restore();
    let action = gio::SimpleAction::new("toggle-noise", None);
    let weak = row.downgrade();
    action.connect_activate(move |_, _| {
        if let Some(row) = weak.upgrade() {
            row.set_active(!row.is_active());
        }
    });
    relm4::main_application().add_action(&action);
    let pick = gtk::ToggleButton::with_label(&describe(&NOISE.current()));
    pick.set_tooltip_text(Some(&t!("noise_shortcut")));
    pick.set_valign(gtk::Align::Center);
    row.add_suffix(&pick);
    let clear = gtk::Button::from_icon_name("edit-clear-symbolic");
    clear.set_tooltip_text(Some(&t!("shortcut_clear")));
    clear.set_valign(gtk::Align::Center);
    row.add_suffix(&clear);
    capture(
        &pick,
        || describe(&NOISE.current()),
        |key| {
            !extension(CLIP).is_some_and(|s| {
                [POPUP, "toggle-private-mode"].iter().any(|name| {
                    s.settings_schema()
                        .is_some_and(|schema| schema.has_key(name))
                        && s.strv(name).iter().any(|k| same(k, key))
                })
            }) && NOISE.update(key)
        },
    );
    clear.connect_clicked(move |_| {
        pick.set_active(false);
        if NOISE.update("") {
            pick.set_label(&describe(""));
        } else {
            pick.set_label(&t!("shortcut_error"));
        }
    });
}

fn capture(
    pick: &gtk::ToggleButton,
    label: impl Fn() -> String + 'static,
    save: impl Fn(&str) -> bool + 'static,
) {
    pick.connect_toggled(move |b| {
        if b.is_active() {
            b.grab_focus();
            b.set_label(&t!("shortcut_wait"));
        } else {
            b.set_label(&label());
        }
    });
    pick.connect_has_focus_notify(|b| {
        if !b.has_focus() {
            b.set_active(false)
        }
    });
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let button = pick.downgrade();
    controller.connect_key_pressed(move |_, key, _, state| {
        let Some(b) = button.upgrade().filter(|b| b.is_active()) else {
            return glib::Propagation::Proceed;
        };
        if key == gdk::Key::Escape {
            b.set_active(false);
            return glib::Propagation::Stop;
        }
        let mods = state & gtk::accelerator_get_default_mod_mask();
        if mods.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        ) && gtk::accelerator_valid(key, mods)
            && key != gdk::Key::Menu
        {
            let binding = gtk::accelerator_name(key, mods);
            if save(&binding) {
                b.set_active(false);
            } else {
                b.set_label(&t!("shortcut_error"));
            }
        }
        glib::Propagation::Stop
    });
    pick.add_controller(controller);
}
const POPUP: &str = "show-clipboard-popup";
fn same(a: &str, b: &str) -> bool {
    a == b || gtk::accelerator_parse(a).is_some_and(|k| Some(k) == gtk::accelerator_parse(b))
}
const PAIRS: [(&str, &str); 3] = [
    (RESTORE, "brightness-restore@DarkPhilosophy"),
    (CLIP, "gclip@Geomoon.dev"),
    (SOFT, "soft-brightness-plus@joelkitching.com"),
];
fn change_extension(id: &str, on: bool) -> bool {
    std::process::Command::new("/usr/bin/gnome-extensions")
        .args([if on { "enable" } else { "disable" }, id])
        .output()
        .is_ok_and(|o| o.status.success())
}
fn enable_own(id: &str, old: &str, ids: &[String]) {
    let replace = ids.iter().any(|s| s == old);
    if replace && !change_extension(old, false) {
        return;
    }
    if !change_extension(id, true) || !active_extensions().iter().any(|s| s == id) {
        if replace {
            change_extension(old, true);
        }
    }
}
fn active_extensions() -> Vec<String> {
    std::process::Command::new("/usr/bin/gnome-extensions")
        .args(["list", "--active"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
fn preferences(panel: &adw::PreferencesGroup, title: &str, uuid: &'static str) -> gtk::Switch {
    let line = adw::ActionRow::new();
    line.set_title(title);
    {
        let button = gtk::Button::with_label(&t!("ext_open"));
        button.set_valign(gtk::Align::Center);
        button.set_tooltip_text(Some(title));
        let weak = line.downgrade();
        button.connect_clicked(move |_| {
            let Some(line) = weak.upgrade() else { return };
            let ctx = gtk::prelude::WidgetExt::display(&line).app_launch_context();
            let launch = gio::AppInfo::create_from_commandline(
                format!("/usr/bin/gjs -m /usr/share/ayuz/preferences.js {uuid}"),
                Some("ASUS Core"),
                gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION,
            )
            .and_then(|app| app.launch(&[], Some(&ctx)));
            if launch.is_ok() {
                line.set_subtitle("");
            } else {
                line.set_subtitle(&t!("ext_open_failed"));
            }
        });
        line.add_suffix(&button);
    }
    let toggle = gtk::Switch::new();
    toggle.set_valign(gtk::Align::Center);
    toggle.set_sensitive(false);
    toggle.set_tooltip_text(Some(title));
    line.add_suffix(&toggle);
    panel.add(&line);
    toggle
}
// Persist the helper even if this session has not discovered the new files yet.
// Respect GNOME's global extension policy and the three optional switches.
pub fn ensure_hotkeys() {
    let shell = gio::Settings::new("org.gnome.shell");
    for (key, wanted) in [("disabled-extensions", false), ("enabled-extensions", true)] {
        let mut ids: Vec<String> = shell.strv(key).iter().map(ToString::to_string).collect();
        if ids.iter().any(|id| id == HOTKEYS) == wanted {
            continue;
        }
        if wanted {
            ids.push(HOTKEYS.into());
        } else {
            ids.retain(|id| id != HOTKEYS);
        }
        if let Err(e) = shell.set_strv(key, ids) {
            tracing::warn!("GNOME hotkeys: {e}");
        }
    }
}

pub fn display(page: &adw::PreferencesPage) {
    let panel = adw::PreferencesGroup::new();
    panel.set_title(&t!("ext_group"));
    panel.set_description(Some(&t!("ext_hint")));
    let toggles = [
        (RESTORE, preferences(&panel, &t!("ayuz_restore"), RESTORE)),
        (CLIP, preferences(&panel, &t!("ayuz_clip"), CLIP)),
        (SOFT, preferences(&panel, &t!("ayuz_soft"), SOFT)),
    ];
    page.add(&panel);
    let switches = toggles.clone().map(|(id, w)| (id, w.downgrade()));

    let busy = std::rc::Rc::new(std::cell::Cell::new(false));
    let refresh = move |change: Option<(&'static str, bool)>| {
        if busy.replace(true) {
            return;
        }
        let busy = busy.clone();
        let switches = switches.clone();
        for (_, w) in &switches {
            if let Some(w) = w.upgrade() {
                w.set_sensitive(false);
            }
        }

        glib::spawn_future_local(async move {
            let ids = gio::spawn_blocking(move || {
                if let Some((id, on)) = change {
                    let ids = active_extensions();
                    if let Some((new, old)) = PAIRS.iter().copied().find(|(new, _)| *new == id) {
                        if on {
                            enable_own(new, old, &ids);
                        } else {
                            change_extension(new, false);
                        }
                    }
                }
                active_extensions()
            })
            .await
            .unwrap_or_default();
            let has = |id: &str| ids.iter().any(|v| v == id);
            for (id, w) in switches {
                if let Some(w) = w.upgrade() {
                    w.set_active(has(id));
                    w.set_sensitive(true);
                    if let Some(parent) = w
                        .ancestor(adw::ActionRow::static_type())
                        .and_downcast::<adw::ActionRow>()
                    {
                        let failed =
                            change.is_some_and(|(target, on)| target == id && has(id) != on);
                        if failed {
                            if crate::maintenance::reboot_pending() {
                                parent.set_subtitle(&t!("ext_pending"));
                            } else {
                                parent.set_subtitle(&t!("ext_failed"));
                            }
                        } else {
                            parent.set_subtitle("");
                        }
                    }
                }
            }
            busy.set(false);
        });
    };
    for (id, sw) in toggles {
        let update = refresh.clone();
        sw.connect_active_notify(move |s| update(Some((id, s.is_active()))));
    }
    let check = refresh.clone();
    page.connect_map(move |_| check(None));
}

#[cfg(test)]
pub fn smoke() {
    assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("memory"));
    let shell = gio::Settings::new("org.gnome.shell");
    shell
        .set_strv("disabled-extensions", [HOTKEYS, SOFT])
        .unwrap();
    shell.set_strv("enabled-extensions", [CLIP]).unwrap();
    ensure_hotkeys();
    ensure_hotkeys();
    assert_eq!(shell.strv("enabled-extensions").to_vec(), [CLIP, HOTKEYS]);
    assert_eq!(shell.strv("disabled-extensions").to_vec(), [SOFT]);
    let group = adw::PreferencesGroup::new();
    add(&group);
    assert!(APP.update("Launch1"));
    assert!(launch(&APP.current()));
    assert!(APP.update("<Control><Alt>a"));
    assert_eq!(APP.current(), "<Control><Alt>a");
    assert!(!NOISE.update("<Control><Alt>a"));
    assert!(NOISE.update("<Control><Alt>m"));
    assert!(!APP.update("<Control><Alt>m"));
    cleanup(false);
    assert_eq!(NOISE.current(), "");
    NOISE.restore();
    assert_eq!(NOISE.current(), "<Control><Alt>m");
    assert!(NOISE.update(""));
    assert_eq!(NOISE.current(), "");
    assert!(NOISE.update("<Control><Alt>m"));
    assert_eq!(APP.current(), "");
    APP.restore();
    assert_eq!(APP.current(), "<Control><Alt>a");
    cleanup(true);
    NOISE.restore();
    assert!(NOISE.current().is_empty());
    APP.restore();
    assert_eq!(APP.current(), "");
    assert!(APP.update(""));
    assert!(APP.current().is_empty());
    for uuid in [CLIP, SOFT, RESTORE] {
        let source = gio::SettingsSchemaSource::from_directory(
            format!("packaging/gnome/{uuid}/schemas"),
            None,
            false,
        )
        .unwrap();
        let schema = source
            .lookup(
                &format!(
                    "org.gnome.shell.extensions.{}",
                    uuid.split('@').next().unwrap()
                ),
                false,
            )
            .unwrap();
        let s = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
        match uuid {
            CLIP => {
                assert!(s.boolean("show-panel-icon"));
                assert_eq!(s.strv(POPUP)[0], "Menu");
            }
            RESTORE => assert!(s.settings_schema().unwrap().has_key("restore-on-startup")),
            _ => assert!(s.settings_schema().unwrap().has_key("current-brightness")),
        }
    }
}

pub fn extension_settings() -> Vec<gio::Settings> {
    [CLIP, RESTORE, SOFT]
        .into_iter()
        .filter_map(extension)
        .collect()
}
pub fn cleanup(full: bool) {
    let shell = gio::Settings::new("org.gnome.shell");
    for key in ["enabled-extensions", "disabled-extensions"] {
        if !full && key == "disabled-extensions" {
            continue;
        }
        let ids: Vec<String> = shell
            .strv(key)
            .iter()
            .filter(|s| ![HOTKEYS, CLIP, RESTORE, SOFT].contains(&s.as_str()))
            .map(ToString::to_string)
            .collect();
        let _ = shell.set_strv(key, ids);
    }
    let list = gio::Settings::new(MEDIA);
    for binding in [APP, NOISE] {
        let item = gio::Settings::with_path(CUSTOM, binding.path);
        if binding.own(&item) {
            let paths: Vec<String> = list
                .strv(LIST)
                .iter()
                .filter(|s| s.as_str() != binding.path)
                .map(ToString::to_string)
                .collect();
            let _ = list.set_strv(LIST, paths);
            if full {
                for key in ["command", "binding", "name"] {
                    item.reset(key);
                }
            }
        }
    }
    gio::Settings::sync();
}
