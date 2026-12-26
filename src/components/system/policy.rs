use super::fan::{FanModel, FanMsg};
use crate::services::dbus::{self, FanProfile};
use relm4::{ComponentSender, adw, adw::prelude::*, gtk};
use rust_i18n::t;
use std::cell::Cell;
use std::rc::Rc;

// AC, battery. The fourth choice keeps the current profile on a source change.
pub type Rules = [u32; 2];
const KEEP: u32 = 3;
const PRESETS: [Rules; 5] = [[1, 2], [0, 2], [0, 0], [2, 2], [KEEP, KEEP]];
fn preset(r: Rules) -> u32 {
    PRESETS
        .iter()
        .position(|v| *v == r)
        .unwrap_or(PRESETS.len()) as u32
}

pub struct Panel {
    pub row: adw::ExpanderRow,
    choices: [adw::ComboRow; 3],
    updating: Rc<Cell<bool>>,
    custom: Cell<bool>,
    pub saver: adw::SwitchRow,
}
impl Panel {
    pub fn new(sender: &ComponentSender<FanModel>, enabled: bool) -> Self {
        let row = adw::ExpanderRow::builder()
            .title(t!("policy_title").as_ref())
            .visible(false)
            .build();
        let updating = Rc::new(Cell::new(false));
        let choices = [t!("policy_preset"), t!("policy_ac"), t!("policy_bat")]
            .map(|title| adw::ComboRow::builder().title(title.as_ref()).build());
        choices[0].set_subtitle(t!("policy_order").as_ref());
        let modes = gtk::StringList::new(&[
            &t!("fan_balanced_title"),
            &t!("fan_performance_title"),
            &t!("fan_quiet_title"),
            &t!("policy_keep"),
        ]);
        choices[0].set_model(Some(&gtk::StringList::new(&[
            &t!("policy_fast"),
            &t!("policy_normal"),
            &t!("policy_balance"),
            &t!("policy_quiet"),
            &t!("policy_manual"),
            &t!("policy_custom"),
        ])));
        for (i, c) in choices.iter().enumerate() {
            if i > 0 {
                c.set_model(Some(&modes));
            }
            row.add_row(c);
            let lock = updating.clone();
            let tx = sender.clone();
            c.connect_selected_notify(move |c| {
                if !lock.get() {
                    tx.input(FanMsg::Rule(i, c.selected()));
                }
            });
        }
        let saver = adw::SwitchRow::builder()
            .title(t!("policy_saver").as_ref())
            .subtitle(t!("policy_hint").as_ref())
            .active(enabled)
            .build();
        row.add_row(&saver);
        let tx = sender.clone();
        saver.connect_active_notify(move |s| tx.input(FanMsg::Saver(s.is_active())));
        Self {
            row,
            choices,
            updating,
            custom: Cell::new(false),
            saver,
        }
    }
    pub fn select_preset(&self, index: u32) -> bool {
        let custom = index == PRESETS.len() as u32;
        self.custom.set(custom);
        for c in &self.choices[1..] {
            c.set_visible(custom);
        }
        custom
    }
    pub fn show(&self, r: Rules) {
        self.updating.set(true);
        let selected = if self.custom.get() {
            PRESETS.len() as u32
        } else {
            preset(r)
        };
        self.select_preset(selected);
        for (c, index) in self.choices.iter().zip([selected, r[0], r[1]]) {
            c.set_selected(index);
        }
        self.row.set_subtitle(&format!(
            "{} · {}",
            t!(
                "policy_ac_mode",
                mode = self.choices[1]
                    .selected_item()
                    .unwrap()
                    .downcast::<gtk::StringObject>()
                    .unwrap()
                    .string()
                    .to_string()
            ),
            t!(
                "policy_bat_mode",
                mode = self.choices[2]
                    .selected_item()
                    .unwrap()
                    .downcast::<gtk::StringObject>()
                    .unwrap()
                    .string()
                    .to_string()
            )
        ));
        self.row.set_visible(true);
        self.row.set_sensitive(true);
        self.updating.set(false);
    }
}
pub fn edit(mut r: Rules, i: usize, v: u32) -> Rules {
    if i == 0 {
        return PRESETS.get(v as usize).copied().unwrap_or(r);
    }
    if v <= KEEP {
        r[i - 1] = v;
    }
    r
}

async fn proxy() -> Result<zbus::Proxy<'static>, String> {
    let conn = dbus::system_bus_connection().await?;
    zbus::proxy::Builder::new(&conn)
        .destination(dbus::ASUSD_SERVICE)
        .unwrap()
        .path("/xyz/ljones")
        .unwrap()
        .interface("xyz.ljones.Platform")
        .unwrap()
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| e.to_string())
}
const MODE: [&str; 2] = ["PlatformProfileOnAc", "PlatformProfileOnBattery"];
const CHANGE: [&str; 2] = [
    "ChangePlatformProfileOnAc",
    "ChangePlatformProfileOnBattery",
];

pub async fn read() -> Result<Rules, String> {
    let p = proxy().await?;
    let mut r = [KEEP; 2];
    for i in 0..2 {
        if p.get_property::<bool>(CHANGE[i])
            .await
            .map_err(|e| e.to_string())?
        {
            let v = p
                .get_property::<u32>(MODE[i])
                .await
                .map_err(|e| e.to_string())?;
            if v > 2 {
                return Err(format!("Unsupported profile {v}"));
            }
            r[i] = v;
        }
    }
    Ok(r)
}
fn source() -> Option<usize> {
    match std::fs::read_to_string("/sys/class/power_supply/AC0/online")
        .ok()?
        .trim()
    {
        "1" => Some(0),
        "0" => Some(1),
        _ => None,
    }
}
const POWER_BUS: &str = "org.freedesktop.UPower.PowerProfiles";
const POWER_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

pub async fn profile_sources() -> Result<(zbus::Proxy<'static>, zbus::Proxy<'static>), String> {
    let conn = dbus::system_bus_connection().await?;
    let platform = zbus::Proxy::new(
        &conn,
        dbus::ASUSD_SERVICE,
        "/xyz/ljones",
        "xyz.ljones.Platform",
    )
    .await
    .map_err(|e| e.to_string())?;
    let power = zbus::Proxy::new(&conn, POWER_BUS, POWER_PATH, POWER_BUS)
        .await
        .map_err(|e| e.to_string())?;
    Ok((platform, power))
}

fn target(old: Rules, new: Rules, src: usize, previous: FanProfile) -> FanProfile {
    if old[src] != new[src] && new[src] != KEEP {
        FanProfile::from(new[src])
    } else {
        previous
    }
}
// Each setter rewrites asusd.ron. Wait for the daemon to reload it before
// issuing the next write, and retry only settings still out of sync.
fn next_write(current: Rules, desired: Rules, src: usize) -> Option<usize> {
    [1 - src, src]
        .into_iter()
        .find(|&i| current[i] != desired[i])
}
async fn store_rules(new: Rules, src: usize) -> Result<(), String> {
    let p = proxy().await?;
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(180));
    for _ in 0..6 {
        let current = read().await?;
        let Some(i) = next_write(current, new, src) else {
            pause().await;
            if read().await? == new {
                return Ok(());
            }
            continue;
        };
        if new[i] != KEEP
            && p.get_property::<u32>(MODE[i])
                .await
                .map_err(|e| e.to_string())?
                != new[i]
        {
            p.set_property(MODE[i], new[i])
                .await
                .map_err(|e| e.to_string())?;
        } else {
            p.set_property(CHANGE[i], new[i] != KEEP)
                .await
                .map_err(|e| e.to_string())?;
        }
        pause().await;
    }
    let actual = read().await?;
    if actual == new {
        Ok(())
    } else {
        Err(format!("asusd expected {new:?}, returned {actual:?}"))
    }
}
pub async fn apply(new: Rules, preset: bool) -> Result<(), String> {
    let old = read().await?;
    let previous = dbus::get_fan_profile().await?;
    let src = source().ok_or_else(|| t!("policy_error").to_string())?;
    let result = store_rules(new, src).await;
    if result.is_err()
        && let Err(e) = store_rules(old, src).await
    {
        tracing::warn!("Restoring source profiles: {e}");
    }
    if source() == Some(src) {
        let desired = if result.is_err() {
            previous
        } else if preset && new[src] != KEEP {
            FanProfile::from(new[src])
        } else {
            target(old, new, src, previous)
        };
        if dbus::get_fan_profile().await? != desired {
            dbus::set_fan_profile(desired).await?;
        }
    }
    result
}
pub fn entering_saver(previous: Option<bool>, current: bool, enabled: bool) -> bool {
    enabled && current && previous != Some(true)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saver_does_not_override_later_manual_changes() {
        assert!(entering_saver(None, true, true));
        assert!(entering_saver(Some(false), true, true));
        assert!(!entering_saver(Some(true), true, true));
        assert!(!entering_saver(Some(true), false, true));
        assert!(!entering_saver(None, true, false));
    }
    #[test]
    fn retry_only_missing_settings() {
        assert_eq!(next_write([1, 2], [0, 0], 0), Some(1));
        assert_eq!(next_write([1, 0], [0, 0], 0), Some(0));
        assert_eq!(next_write([0, 2], [0, 0], 0), Some(1));
        assert_eq!(next_write([0, 0], [0, 0], 0), None);
    }
    #[test]
    fn presets_round_trip() {
        for (i, r) in PRESETS.iter().enumerate() {
            assert_eq!(preset(*r), i as u32);
            assert_eq!(edit([0, 1], 0, i as u32), *r);
        }
        assert_eq!(preset(edit([1, 2], 2, 0)), 5);
    }
    #[test]
    fn editing_offline_source_preserves_manual_choice() {
        assert_eq!(
            target([1, 2], [1, 0], 0, FanProfile::Quiet),
            FanProfile::Quiet
        );
        assert_eq!(
            target([1, 2], [0, 0], 1, FanProfile::Quiet),
            FanProfile::Balanced
        );
        assert_eq!(
            target([1, 2], [3, 3], 0, FanProfile::Performance),
            FanProfile::Performance
        );
    }
}
