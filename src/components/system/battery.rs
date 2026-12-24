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

use gtk4::glib;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::prelude::*;
use rust_i18n::t;

use crate::services::commands::pkexec_write_sysfs;
use crate::services::config::AppConfig;
use crate::services::dbus;
use crate::sys_paths::SYS_MEM_SLEEP;

const DELAY_FLAG: &str = "/etc/ayuz-deep-after-10min";
const DELAY_HELPER: &str = "/usr/lib/ayuz/ayuz-sleep.py";

pub(crate) fn delay_available() -> bool {
    crate::services::numberpad::is_ux3405ca()
        && std::path::Path::new(DELAY_HELPER).is_file()
        && (std::path::Path::new(DELAY_FLAG).exists()
            || std::fs::read_to_string("/sys/class/rtc/rtc0/device/power/wakeup")
                .is_ok_and(|s| s.trim() == "enabled"))
}

/// State for the battery settings component.
pub struct BatteryModel {
    /// Whether the `asusd` daemon is reachable; disables charge controls when `false`.
    asusd_available: bool,
    charge: Charge,
    confirmed: Charge,
    writing: bool,
    epoch: u64,
    /// When `true`, suspend-to-RAM uses the `deep` sleep state instead of `s2idle`.
    deep_sleep_active: bool,
    /// When `true` the `deep_sleep` is supported by device.
    deep_sleep_supported: bool,
    delay_available: bool,
    choice: u32,
    delay_pending: bool,
    mode_pending: bool,
    /// Cancels the 24-hour full-charge revert timer when the user turns off full-charge mode early.
    timer_cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for BatteryModel {
    fn drop(&mut self) {
        if let Some(cancel) = self.timer_cancel.take() {
            let _ = cancel.send(());
        }
    }
}

/// Input messages for the battery component.
#[derive(Debug)]
pub enum BatteryMsg {
    /// Enable or disable the 80% charge maintenance mode.
    ToggleMaintenanceMode(bool),
    ChooseSixty(bool),
    /// Enable or disable the temporary 100% full-charge mode (auto-reverts after 24 h).
    ToggleFullCharge(bool),
    /// Switch suspend-to-RAM between `s2idle` (`false`) and `deep` (`true`).
    ToggleDeepSleep(bool),
    ToggleDelay(u32),
    /// Apply deep-sleep setting from a profile without saving.
    LoadProfile(bool),
}

/// Async command results for the battery component.
#[derive(Debug)]
pub enum BatteryCommandOutput {
    ChargeDone(Charge, Result<u8, String>),
    /// Deep-sleep write failed; carries previous state for rollback.
    DeepSleepError {
        previous: bool,
        persist_rollback: bool,
        error: String,
    },
    /// An error message to forward as a toast notification.
    Error(String),
    /// Fired after the 24-hour full-charge timer expires, triggering a revert to 80%.
    TimerElapsed(u64),
    /// Charge limit value read from `asusd` during initialisation.
    InitValue(u8),
    /// Deep-sleep state read from `/sys/power/mem_sleep` during initialisation.
    InitDeepSleep(bool),
    /// Confirmation that the `/sys/power/mem_sleep` write succeeded.
    DeepSleepSet(bool),
    /// Whether deep_sleep is supported by the device.
    DeepSleepSupported(bool),
    DelayResult(u32, Result<(), String>),
}

#[relm4::component(pub)]
impl Component for BatteryModel {
    type Init = ();
    type Input = BatteryMsg;
    type Output = String;
    type CommandOutput = BatteryCommandOutput;

    view! {
        adw::PreferencesGroup {
            #[watch]
            set_visible: crate::components::show_feature(model.asusd_available || model.deep_sleep_supported),
            set_title: &glib::markup_escape_text(&t!("battery_group_title")),
            set_description: Some(&t!("battery_group_desc")),

            #[template]
            add = &crate::components::widgets::DaemonWarningLabel {
                #[watch]
                set_visible: crate::components::show_feature(false) && !model.asusd_available,
                set_label: &t!("asusd_missing_warning"),
            },

            add = &adw::ActionRow {
                #[watch]
                set_visible: crate::components::show_feature(model.asusd_available),
                set_title: &t!("battery_maintenance_title"),
                set_subtitle: &t!("battery_maintenance_subtitle"),

                add_suffix = &gtk::DropDown::from_strings(&["80 %", "60 %"]) {
                    set_valign: gtk::Align::Center,
                    set_width_request: 108,
                    #[watch]
                    set_selected: u32::from(model.charge.sixty),
                    #[watch]
                    set_sensitive: model.asusd_available && model.charge.maintenance && !model.charge.full,
                    connect_selected_notify[sender] => move |s| {
                        sender.input(BatteryMsg::ChooseSixty(s.selected() == 1));
                    },
                },
                add_suffix = &gtk::Switch {
                    set_valign: gtk::Align::Center,
                    set_tooltip_text: Some(&t!("battery_maintenance_title")),
                    #[watch]
                    set_active: model.charge.maintenance,
                    #[watch]
                    set_sensitive: model.asusd_available,
                    connect_active_notify[sender] => move |switch| {
                        sender.input(BatteryMsg::ToggleMaintenanceMode(switch.is_active()));
                    },
                },
            },

            add = &adw::SwitchRow {
                #[watch]
                set_visible: crate::components::show_feature(model.asusd_available),
                set_title: &t!("battery_full_charge_title"),
                set_subtitle: &t!("battery_full_charge_subtitle"),

                #[watch]
                set_active: model.charge.full,

                #[watch]
                set_sensitive: model.asusd_available && model.charge.maintenance,

                connect_active_notify[sender] => move |switch| {
                    sender.input(BatteryMsg::ToggleFullCharge(switch.is_active()));
                },
            },

            add = &adw::SwitchRow {
                #[watch]
                set_visible: !model.delay_available && crate::components::show_feature(model.deep_sleep_supported),
                set_title: &t!("battery_deep_sleep_title"),
                #[watch]
                set_subtitle: &if model.deep_sleep_supported {
                    t!("battery_deep_sleep_subtitle")
                } else {
                    t!("battery_deep_sleep_not_supported")
                },
                #[watch]
                set_sensitive: model.deep_sleep_supported && !model.delay_pending && !model.mode_pending,
                #[watch]
                set_active: model.deep_sleep_active,

                connect_active_notify[sender] => move |switch| {
                    sender.input(BatteryMsg::ToggleDeepSleep(switch.is_active()));
                },
            },
            add = &adw::ActionRow {
                #[watch]
                set_visible: model.delay_available && (model.deep_sleep_supported || model.choice != 0),
                set_title: &t!("battery_delay_title"),
                set_subtitle: &t!("battery_delay_hint"),
                add_suffix = &gtk::DropDown::from_strings(&[&t!("sleep_off"),&t!("sleep_now"),&t!("sleep_5"),&t!("sleep_10"),&t!("sleep_15")]) {
                    set_valign: gtk::Align::Center,
                    set_width_request: 108,
                    #[watch]
                    set_sensitive: !model.delay_pending && !model.mode_pending,
                    #[watch]
                    set_selected: model.choice,
                    connect_selected_notify[sender] => move |s| {
                        sender.input(BatteryMsg::ToggleDelay(s.selected()));
                    },
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        _root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = BatteryModel {
            asusd_available: false,
            charge: Charge::default(),
            confirmed: Charge::default(),
            writing: false,
            epoch: 0,
            deep_sleep_active: false,
            deep_sleep_supported: false,
            delay_available: delay_available(),
            choice: sleep_choice(),
            delay_pending: false,
            mode_pending: false,
            timer_cancel: None,
        };
        let widgets = view_output!();

        sender.command(|out, shutdown| {
            shutdown
                .register(async move {
                    let available = dbus::check_asusd_available().await;

                    if !available {
                        return;
                    }

                    match dbus::get_charge_limit().await {
                        Ok(val) => out.emit(BatteryCommandOutput::InitValue(val)),
                        Err(e) => out.emit(BatteryCommandOutput::Error(e)),
                    }
                })
                .drop_on_shutdown()
        });

        sender.command(|out, shutdown| {
            shutdown
                .register(async move {
                    match tokio::fs::read_to_string(SYS_MEM_SLEEP).await {
                        Ok(content) => {
                            let active = content.contains("[deep]");
                            let supported = content.contains("deep");

                            out.emit(BatteryCommandOutput::InitDeepSleep(active));
                            out.emit(BatteryCommandOutput::DeepSleepSupported(supported));
                        }
                        Err(e) => {
                            out.emit(BatteryCommandOutput::Error(
                                t!("error_mem_sleep_read", error = e.to_string()).to_string(),
                            ));
                        }
                    }
                })
                .drop_on_shutdown()
        });

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: BatteryMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            BatteryMsg::ChooseSixty(sixty) => {
                if !self.asusd_available
                    || self.charge.full
                    || !self.charge.maintenance
                    || self.charge.sixty == sixty
                {
                    return;
                }
                self.charge.sixty = sixty;
                self.commit(&sender);
            }
            BatteryMsg::ToggleMaintenanceMode(active) => {
                if !self.asusd_available || active == self.charge.maintenance {
                    return;
                }
                self.charge.maintenance = active;
                if !active {
                    self.charge.full = false;
                }
                self.commit(&sender);
            }
            BatteryMsg::ToggleFullCharge(active) => {
                if !self.asusd_available || !self.charge.maintenance || active == self.charge.full {
                    return;
                }
                self.charge.full = active;
                self.commit(&sender);
            }
            BatteryMsg::ToggleDelay(active) => {
                if active == self.choice
                    || active > 4
                    || !self.delay_available
                    || self.delay_pending
                    || self.mode_pending
                    || (active != 0 && !self.deep_sleep_supported)
                {
                    return;
                }
                self.delay_pending = true;
                self.choice = active;
                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            let arg = ["disable", "immediate", "5", "10", "15"][active as usize];
                            let result = crate::services::commands::run_command_blocking(
                                "/usr/bin/pkexec",
                                &[DELAY_HELPER, arg],
                            )
                            .await;
                            out.emit(BatteryCommandOutput::DelayResult(sleep_choice(), result));
                        })
                        .drop_on_shutdown()
                });
            }
            BatteryMsg::ToggleDeepSleep(active) => {
                if self.delay_available || self.delay_pending || self.mode_pending {
                    return;
                }
                if active && !self.deep_sleep_supported {
                    let _ = sender.output(t!("battery_deep_sleep_not_supported").to_string());
                    return;
                }
                if active == self.deep_sleep_active {
                    return;
                }

                self.mode_pending = true;
                let previous = self.deep_sleep_active;
                self.deep_sleep_active = active;
                AppConfig::update(|c| c.active_profile_mut().battery_deep_sleep_active = active);

                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            let value = if active { "deep" } else { "s2idle" };
                            match pkexec_write_sysfs(SYS_MEM_SLEEP, value).await {
                                Ok(()) => out.emit(BatteryCommandOutput::DeepSleepSet(active)),
                                Err(error) => out.emit(BatteryCommandOutput::DeepSleepError {
                                    previous,
                                    persist_rollback: true,
                                    error,
                                }),
                            }
                        })
                        .drop_on_shutdown()
                });
            }
            BatteryMsg::LoadProfile(active) => {
                if self.delay_available || self.delay_pending || self.mode_pending {
                    return;
                }
                if self.deep_sleep_active == active || !self.deep_sleep_supported {
                    return;
                }
                self.mode_pending = true;
                let previous = self.deep_sleep_active;
                self.deep_sleep_active = active;
                sender.command(move |out, shutdown| {
                    shutdown
                        .register(async move {
                            let value = if active { "deep" } else { "s2idle" };
                            match pkexec_write_sysfs(SYS_MEM_SLEEP, value).await {
                                Ok(()) => out.emit(BatteryCommandOutput::DeepSleepSet(active)),
                                Err(error) => out.emit(BatteryCommandOutput::DeepSleepError {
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
        msg: BatteryCommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            BatteryCommandOutput::InitValue(val) => {
                self.asusd_available = true;
                self.charge = Charge {
                    maintenance: val != 100,
                    full: false,
                    sixty: val == 60 || (val == 100 && AppConfig::load().zen_sixty),
                };
                self.confirmed = self.charge;
                if val != 100 {
                    AppConfig::update(|c| c.zen_sixty = val == 60);
                }
            }
            BatteryCommandOutput::InitDeepSleep(active) => {
                self.deep_sleep_active = active;
                if active && self.choice == 0 {
                    self.choice = 1;
                }
            }
            BatteryCommandOutput::DeepSleepSupported(supported) => {
                self.deep_sleep_supported = supported;

                if !supported {
                    self.deep_sleep_active = false;
                }
            }
            BatteryCommandOutput::DelayResult(enabled, result) => {
                self.delay_pending = false;
                self.choice = enabled;
                if let Err(error) = result {
                    let _ = sender.output(error);
                }
            }
            BatteryCommandOutput::DeepSleepSet(active) => {
                self.mode_pending = false;
                let value = if active && self.deep_sleep_supported {
                    "deep"
                } else {
                    "s2idle"
                };
                tracing::info!("{}", t!("battery_deep_sleep_set", value = value));
            }
            BatteryCommandOutput::ChargeDone(request, result) => {
                self.writing = false;
                if let Err(error) = result {
                    if self.charge == request {
                        self.charge = self.confirmed;
                        let _ = sender.output(error);
                        return;
                    }
                } else {
                    self.confirmed = request;
                    AppConfig::update(|c| c.zen_sixty = request.sixty);
                    self.epoch += 1;
                    self.timer_cancel.take();
                    if request.full {
                        let epoch = self.epoch;
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        self.timer_cancel = Some(tx);
                        sender.command(move |out,shutdown|shutdown.register(async move {
                            tokio::select!{
                                _=tokio::time::sleep(std::time::Duration::from_secs(86400))=>out.emit(BatteryCommandOutput::TimerElapsed(epoch)),
                                _=rx=>{}
                            }
                        }).drop_on_shutdown());
                    }
                }
                if self.charge != request {
                    self.commit(&sender);
                }
            }
            BatteryCommandOutput::DeepSleepError {
                previous,
                persist_rollback,
                error,
            } => {
                self.mode_pending = false;
                self.deep_sleep_active = previous;
                if persist_rollback {
                    AppConfig::update(|c| {
                        c.active_profile_mut().battery_deep_sleep_active = previous
                    });
                }
                let _ = sender.output(error);
            }
            BatteryCommandOutput::Error(e) => {
                let _ = sender.output(e);
            }
            BatteryCommandOutput::TimerElapsed(epoch) => {
                if self.epoch == epoch && self.charge.full {
                    sender.input(BatteryMsg::ToggleFullCharge(false));
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Charge {
    maintenance: bool,
    full: bool,
    sixty: bool,
}
impl Charge {
    fn limit(self) -> u8 {
        if self.full || !self.maintenance {
            100
        } else if self.sixty {
            60
        } else {
            80
        }
    }
}
impl BatteryModel {
    // Coalesce changes while the controller is acknowledging the preceding write.
    fn commit(&mut self, sender: &ComponentSender<Self>) {
        if self.writing {
            return;
        }
        self.writing = true;
        let request = self.charge;
        sender.command(move |out, shutdown| {
            shutdown
                .register(async move {
                    out.emit(BatteryCommandOutput::ChargeDone(
                        request,
                        dbus::set_charge_limit(request.limit()).await,
                    ));
                })
                .drop_on_shutdown()
        });
    }
}
fn sleep_choice() -> u32 {
    match std::fs::read_to_string(DELAY_FLAG)
        .as_deref()
        .map(str::trim)
    {
        Ok("0") => 1,
        Ok("5") => 2,
        Ok("" | "10") => 3,
        Ok("15") => 4,
        _ => u32::from(std::fs::read_to_string(SYS_MEM_SLEEP).is_ok_and(|s| s.contains("[deep]"))),
    }
}
#[test]
fn cancel_full_preserves_threshold() {
    for sixty in [false, true] {
        let mut c = Charge {
            maintenance: true,
            full: false,
            sixty,
        };
        c.full = true;
        assert_eq!(c.limit(), 100);
        c.full = false;
        assert_eq!(c.limit(), if sixty { 60 } else { 80 });
    }
}
