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

use gtk4 as gtk;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;

use crate::components::system::{fan_osd, policy};
use crate::services::config::AppConfig;
use crate::services::dbus;
use crate::services::dbus::FanProfile;

/// Cycles Balanced → Performance → Quiet → Balanced. `LowPower` is treated as
/// `Quiet` for cycling purposes (TUF laptops); the daemon falls back internally.
fn next_profile(current: FanProfile) -> FanProfile {
    match current {
        FanProfile::Balanced => FanProfile::Performance,
        FanProfile::Performance => FanProfile::Quiet,
        FanProfile::Quiet | FanProfile::LowPower => FanProfile::Balanced,
    }
}

/// Returns `true` when two fan profiles represent the same UI option
/// (`Quiet` and `LowPower` share the Quiet radio button on TUF laptops).
fn profiles_equivalent(a: FanProfile, b: FanProfile) -> bool {
    matches!(
        (a, b),
        (FanProfile::Balanced, FanProfile::Balanced)
            | (FanProfile::Performance, FanProfile::Performance)
            | (
                FanProfile::Quiet | FanProfile::LowPower,
                FanProfile::Quiet | FanProfile::LowPower
            )
    )
}

/// State for the fan profile settings component.
pub struct FanModel {
    /// Whether the `asusd` daemon is reachable; disables all controls when `false`.
    panel: policy::Panel,
    rules: Option<policy::Rules>,
    busy: bool,
    saving: Option<bool>,
    asusd_available: bool,
    /// The currently active fan profile, used to suppress no-op toggle callbacks.
    current_profile: FanProfile,
    check_performance: gtk::CheckButton,
    check_balanced: gtk::CheckButton,
    check_quiet: gtk::CheckButton,
}

/// Input messages for the fan profile component.
#[derive(Debug)]
pub enum FanMsg {
    Rule(usize, u32),
    Saver(bool),
    /// Switch to the given fan profile and persist the choice.
    ChangeProfile(FanProfile),
    /// Apply a profile without saving (called when switching hardware profiles).
    LoadProfile(FanProfile),
    /// Cycle to the next profile (triggered by the FN+F global hotkey).
    CycleFromHotkey,
}

/// Async command results for the fan profile component.
#[derive(Debug)]
pub enum FanCommandOutput {
    PowerChanged(bool),
    Rules(Option<policy::Rules>),
    Poll(FanProfile, Option<bool>),
    /// Result of the initial `asusd` availability check.
    AsusdChecked(bool),
    /// Initial profile read on startup — sync state without showing the OSD.
    InitialProfile(FanProfile),
    /// Confirmation that the profile was successfully applied.
    ProfileSet(FanProfile),
    /// Setting the profile failed; carries the previous profile for rollback.
    SetError {
        previous: FanProfile,
        persist_rollback: bool,
        error: String,
    },
    /// An error message to forward as a toast notification.
    Error(String),
}

#[relm4::component(pub)]
impl Component for FanModel {
    type Init = ();
    type Input = FanMsg;
    type Output = String;
    type CommandOutput = FanCommandOutput;

    view! {
        adw::PreferencesGroup {
            #[watch]
            set_visible: crate::components::show_feature(model.asusd_available),
            #[watch]
            set_sensitive: !model.busy,
            set_title: &t!("fan_group_title"),
            set_description: Some(&t!("fan_group_desc")),

            add = &model.panel.row.clone(),
            #[template]
            add = &crate::components::widgets::DaemonWarningLabel {
                #[watch]
                set_visible: !model.asusd_available,
                set_label: &t!("asusd_missing_warning"),
            },

            add = &adw::ActionRow {
                set_title: &t!("fan_performance_title"),
                set_subtitle: &t!("fan_performance_subtitle"),
                add_prefix = &model.check_performance.clone(),
                set_activatable_widget: Some(&model.check_performance),
                #[watch]
                set_sensitive: model.asusd_available,
            },

            add = &adw::ActionRow {
                set_title: &t!("fan_balanced_title"),
                set_subtitle: &t!("fan_balanced_subtitle"),
                add_prefix = &model.check_balanced.clone(),
                set_activatable_widget: Some(&model.check_balanced),
                #[watch]
                set_sensitive: model.asusd_available,
            },

            add = &adw::ActionRow {
                set_title: &t!("fan_quiet_title"),
                set_subtitle: &t!("fan_quiet_subtitle"),
                add_prefix = &model.check_quiet.clone(),
                set_activatable_widget: Some(&model.check_quiet),
                #[watch]
                set_sensitive: model.asusd_available,
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let check_performance = gtk::CheckButton::new();
        let check_balanced = gtk::CheckButton::new();
        let check_quiet = gtk::CheckButton::new();

        check_balanced.set_group(Some(&check_performance));
        check_quiet.set_group(Some(&check_performance));

        let config = AppConfig::load();
        let saved_profile = FanProfile::from(config.active_profile().fan_profile);
        match saved_profile {
            FanProfile::Performance => check_performance.set_active(true),
            FanProfile::Balanced => check_balanced.set_active(true),
            FanProfile::Quiet | FanProfile::LowPower => check_quiet.set_active(true),
        }

        for (btn, profile) in [
            (&check_performance, FanProfile::Performance),
            (&check_balanced, FanProfile::Balanced),
            (&check_quiet, FanProfile::Quiet),
        ] {
            let sender = sender.clone();
            btn.connect_toggled(move |b| {
                if b.is_active() {
                    sender.input(FanMsg::ChangeProfile(profile));
                }
            });
        }

        let model = FanModel {
            panel: policy::Panel::new(&sender, config.quiet_on_saver),
            rules: None,
            busy: false,
            saving: None,
            asusd_available: false,
            current_profile: saved_profile,
            check_performance,
            check_balanced,
            check_quiet,
        };

        let widgets = view_output!();

        if crate::services::numberpad::is_ux3405ca() {
            sender.command(|out, shutdown| {
                shutdown
                    .register(async move {
                        use futures_util::StreamExt;
                        let mut previous = None;
                        loop {
                            if let Ok(conn) = dbus::system_bus_connection().await
                                && let Ok(proxy) = zbus::Proxy::new(
                                    &conn,
                                    "org.freedesktop.UPower",
                                    "/org/freedesktop/UPower",
                                    "org.freedesktop.UPower",
                                )
                                .await
                            {
                                let mut stream =
                                    proxy.receive_property_changed::<bool>("OnBattery").await;
                                while let Some(event) = stream.next().await {
                                    if let Some(value) =
                                        power_change(&mut previous, event.get().await.ok())
                                    {
                                        out.emit(FanCommandOutput::PowerChanged(value));
                                    }
                                }
                            }
                            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                        }
                    })
                    .drop_on_shutdown()
            });
        }

        let (mapped, mut visible) = tokio::sync::watch::channel(root.is_mapped());
        let shown = mapped.clone();
        root.connect_map(move |_| {
            shown.send_replace(true);
        });
        root.connect_unmap(move |_| {
            mapped.send_replace(false);
        });

        sender.command(move |out, shutdown| {
            shutdown
                .register(async move {
                    let available = dbus::check_asusd_available().await;
                    out.emit(FanCommandOutput::AsusdChecked(available));

                    if !available {
                        return;
                    }

                    if std::fs::read_to_string("/sys/class/dmi/id/board_name")
                        .is_ok_and(|v| v.trim() == "UX3405CA")
                    {
                        out.emit(FanCommandOutput::Rules(policy::read().await.ok()));
                        observe_profiles(&mut visible, |profile, saver| {
                            out.emit(FanCommandOutput::Poll(profile, saver));
                        })
                        .await;
                        return;
                    }
                    match dbus::get_fan_profile().await {
                        Ok(current) if profiles_equivalent(current, saved_profile) => {
                            out.emit(FanCommandOutput::InitialProfile(current));
                        }
                        Ok(_) => match dbus::set_fan_profile(saved_profile).await {
                            // Use InitialProfile on startup sync so the OSD does not flash on launch.
                            Ok(p) => out.emit(FanCommandOutput::InitialProfile(p)),
                            Err(e) => out.emit(FanCommandOutput::Error(e)),
                        },
                        Err(e) => out.emit(FanCommandOutput::Error(e)),
                    }
                })
                .drop_on_shutdown()
        });

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: FanMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        if self.busy {
            return;
        }
        match msg {
            FanMsg::Rule(i, v) => {
                let Some(old) = self.rules else { return };
                if i == 0 && self.panel.select_preset(v) {
                    return;
                }
                let new = policy::edit(old, i, v);
                if old == new {
                    self.panel.show(old);
                    return;
                }
                self.busy = true;

                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            if let Err(e) = policy::apply(new, i == 0).await {
                                tracing::warn!("{e}");
                                out.emit(FanCommandOutput::Error(t!("policy_error").to_string()));
                            }
                            out.emit(FanCommandOutput::Rules(policy::read().await.ok()));
                            if let Ok(p) = dbus::get_fan_profile().await {
                                out.emit(FanCommandOutput::InitialProfile(p));
                            }
                        })
                        .drop_on_shutdown()
                });
            }
            FanMsg::Saver(enabled) => {
                AppConfig::update(|c| c.quiet_on_saver = enabled);
                if enabled {
                    self.saving = None;
                }
            }
            FanMsg::ChangeProfile(profile) => {
                if !self.asusd_available || profiles_equivalent(profile, self.current_profile) {
                    return;
                }
                let previous = self.current_profile;
                self.current_profile = profile;
                AppConfig::update(|c| c.active_profile_mut().fan_profile = profile as u32);

                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            match dbus::set_fan_profile(profile).await {
                                Ok(p) => out.emit(FanCommandOutput::ProfileSet(p)),
                                Err(error) => out.emit(FanCommandOutput::SetError {
                                    previous,
                                    persist_rollback: true,
                                    error,
                                }),
                            }
                        })
                        .drop_on_shutdown()
                });
            }
            FanMsg::CycleFromHotkey => {
                if !self.asusd_available {
                    return;
                }
                let previous = self.current_profile;
                let target = next_profile(self.current_profile);
                self.current_profile = target;
                AppConfig::update(|c| c.active_profile_mut().fan_profile = target as u32);

                self.sync_radio_buttons(target);

                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            match dbus::set_fan_profile(target).await {
                                Ok(p) => out.emit(FanCommandOutput::ProfileSet(p)),
                                Err(error) => out.emit(FanCommandOutput::SetError {
                                    previous,
                                    persist_rollback: true,
                                    error,
                                }),
                            }
                        })
                        .drop_on_shutdown()
                });
            }
            FanMsg::LoadProfile(profile) => {
                if !self.asusd_available || profiles_equivalent(profile, self.current_profile) {
                    return;
                }
                let previous = self.current_profile;
                self.current_profile = profile;
                self.sync_radio_buttons(profile);

                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            match dbus::set_fan_profile(profile).await {
                                Ok(p) => out.emit(FanCommandOutput::ProfileSet(p)),
                                Err(error) => out.emit(FanCommandOutput::SetError {
                                    previous,
                                    persist_rollback: false,
                                    error,
                                }),
                            }
                        })
                        .drop_on_shutdown()
                });
            }
        }
    }

    fn update_cmd(
        &mut self,
        msg: FanCommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            FanCommandOutput::PowerChanged(on_battery) => fan_osd::show_power(on_battery),
            FanCommandOutput::Rules(rules) => {
                self.busy = false;
                self.rules = rules;
                if let Some(r) = rules {
                    self.panel.show(r);
                } else {
                    self.panel.row.set_visible(false);
                }
            }
            FanCommandOutput::Poll(profile, saving) => {
                if self.busy {
                    return;
                }
                if self.current_profile != profile {
                    self.current_profile = profile;
                    self.sync_radio_buttons(profile);
                }
                if let Some(on) = saving {
                    if policy::entering_saver(self.saving, on, self.panel.saver.is_active())
                        && self.rules.is_some()
                        && !profiles_equivalent(profile, FanProfile::Quiet)
                    {
                        sender.input(FanMsg::LoadProfile(FanProfile::Quiet));
                    }
                    self.saving = Some(on);
                }
            }
            FanCommandOutput::AsusdChecked(available) => {
                self.asusd_available = available;
            }
            FanCommandOutput::InitialProfile(profile) => {
                self.current_profile = profile;
                self.sync_radio_buttons(profile);
            }
            FanCommandOutput::ProfileSet(profile) => {
                let name = match profile {
                    FanProfile::Balanced => "Balanced",
                    FanProfile::Performance => "Performance",
                    FanProfile::Quiet => "Quiet",
                    FanProfile::LowPower => "LowPower",
                };
                tracing::info!("{}", t!("fan_profile_set", profile = name));
                self.current_profile = profile;
                self.sync_radio_buttons(profile);
                fan_osd::show(profile, AppConfig::load().fan_osd_enabled);
            }
            FanCommandOutput::SetError {
                previous,
                persist_rollback,
                error,
            } => {
                self.current_profile = previous;
                self.sync_radio_buttons(previous);
                if persist_rollback {
                    AppConfig::update(|c| c.active_profile_mut().fan_profile = previous as u32);
                }
                let _ = sender.output(error);
            }
            FanCommandOutput::Error(e) => {
                let _ = sender.output(e);
            }
        }
    }
}

impl FanModel {
    fn sync_radio_buttons(&self, profile: FanProfile) {
        self.check_performance
            .set_active(profile == FanProfile::Performance);
        self.check_balanced
            .set_active(profile == FanProfile::Balanced);
        self.check_quiet
            .set_active(profile == FanProfile::Quiet || profile == FanProfile::LowPower);
    }
}

// Keep Fn+F and the quiet-on-saver policy current even without a window.
// Only the mapped System page needs a periodic fallback refresh.
async fn observe_profiles(
    visible: &mut tokio::sync::watch::Receiver<bool>,
    mut publish: impl FnMut(FanProfile, Option<bool>),
) {
    use std::time::Duration;

    loop {
        if let Ok((platform, power)) = policy::profile_sources().await {
            let mut profiles = platform
                .receive_property_changed::<u32>("PlatformProfile")
                .await;
            let mut savers = power
                .receive_property_changed::<String>("ActiveProfile")
                .await;
            loop {
                visible.borrow_and_update();
                if let Ok(current) = dbus::get_fan_profile().await {
                    let saver = power
                        .get_property::<String>("ActiveProfile")
                        .await
                        .ok()
                        .map(|name| name == "power-saver");
                    publish(current, saver);
                }
                if !wait_for_refresh(visible, &mut profiles, &mut savers).await {
                    break;
                }
            }
        }
        // Reconnect after bus errors without spinning.
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

async fn wait_for_refresh(
    visible: &mut tokio::sync::watch::Receiver<bool>,
    profiles: &mut (impl futures_util::Stream + Unpin),
    savers: &mut (impl futures_util::Stream + Unpin),
) -> bool {
    use futures_util::StreamExt;
    loop {
        let shown = *visible.borrow();
        tokio::select! {
            event = visible.changed() => {
                if event.is_err() { return false; }
                if *visible.borrow() { return true; }
            }
            _ = tokio::time::sleep(std::time::Duration::from_secs(2)), if shown => return true,
            event = profiles.next() => return event.is_some(),
            event = savers.next() => return event.is_some(),
        }
    }
}

#[tokio::test]
async fn hidden_profile_waits_for_events() {
    use futures_util::stream::{iter, pending};
    use tokio::time::{Duration, timeout};
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let mut silent = pending::<()>();
    let mut idle = pending::<()>();
    assert!(
        timeout(
            Duration::from_millis(2200),
            wait_for_refresh(&mut rx, &mut silent, &mut idle)
        )
        .await
        .is_err()
    );
    assert!(wait_for_refresh(&mut rx, &mut silent, &mut iter([()])).await);
    assert!(wait_for_refresh(&mut rx, &mut iter([()]), &mut idle).await);
    tx.send_replace(true);
    assert!(
        timeout(
            Duration::from_millis(200),
            wait_for_refresh(&mut rx, &mut silent, &mut idle)
        )
        .await
        .unwrap()
    );
    assert!(
        timeout(
            Duration::from_secs(3),
            wait_for_refresh(&mut rx, &mut silent, &mut idle)
        )
        .await
        .unwrap()
    );
}

// Ignore initial state, unreadable samples and repeated UPower notifications.
fn power_change(previous: &mut Option<bool>, sample: Option<bool>) -> Option<bool> {
    let current = sample?;
    let old = previous.replace(current)?;
    (old != current).then_some(current)
}

#[test]
fn power_notifications_only_on_source_changes() {
    for initial in [false, true] {
        let mut previous = None;
        for value in [None, Some(initial), None, Some(initial)] {
            assert_eq!(power_change(&mut previous, value), None);
        }
        assert_eq!(power_change(&mut previous, Some(!initial)), Some(!initial));
        assert_eq!(power_change(&mut previous, Some(!initial)), None);
        assert_eq!(power_change(&mut previous, Some(initial)), Some(initial));
    }
}
