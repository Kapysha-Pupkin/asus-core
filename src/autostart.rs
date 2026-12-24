// Ayuz - Unofficial ASUS laptop control center for Ubuntu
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

use directories::BaseDirs;
use std::path::PathBuf;

const DESKTOP_FILENAME: &str = "de.guido.ayuz.desktop";

fn autostart_path() -> Option<PathBuf> {
    BaseDirs::new().map(|d| d.config_dir().join("autostart").join(DESKTOP_FILENAME))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Off,
    Background,
    Window,
}

fn read(path: &std::path::Path) -> Mode {
    let Ok(data) = std::fs::read_to_string(path) else {
        return Mode::Off;
    };
    let mut mode = Mode::Off;
    for line in data.lines().map(str::trim) {
        if matches!(line, "Hidden=true" | "X-GNOME-Autostart-enabled=false") {
            return Mode::Off;
        }
        if let Some(cmd) = line.strip_prefix("Exec=") {
            mode = if cmd.split_whitespace().any(|arg| arg == "--hidden") {
                Mode::Background
            } else {
                Mode::Window
            };
        }
    }
    mode
}
fn effective(user: &std::path::Path, system: &std::path::Path) -> Mode {
    if user.exists() {
        read(user)
    } else {
        read(system)
    }
}

pub fn current() -> Mode {
    let system = PathBuf::from("/etc/xdg/autostart").join(DESKTOP_FILENAME);
    autostart_path().map_or_else(|| read(&system), |user| effective(&user, &system))
}

pub fn clear_override() -> std::io::Result<()> {
    let path = autostart_path().ok_or_else(|| std::io::Error::other("Missing config directory"))?;
    match std::fs::remove_file(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn set(mode: Mode) -> std::io::Result<()> {
    let path = autostart_path().ok_or_else(|| std::io::Error::other("Missing config directory"))?;
    write_mode(&path, mode)
}

fn write_mode(path: &std::path::Path, mode: Mode) -> std::io::Result<()> {
    // XDG uses the same filename for the user override and the system entry.
    // Removing the user file would re-enable the system default.
    let command = if mode == Mode::Background {
        "ayuz --hidden"
    } else {
        "ayuz"
    };
    let hidden = mode == Mode::Off;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=ASUS Core\nExec={command}\nHidden={hidden}\nStartupNotify=false\nX-GNOME-Autostart-enabled={}\n",
        !hidden
    );
    gtk4::glib::file_set_contents(path, entry.as_bytes()).map_err(std::io::Error::other)
}

#[test]
fn startup_modes() {
    let path = PathBuf::from("target").join(format!("startup-{}.desktop", std::process::id()));
    let system = std::path::Path::new("packaging/ayuz-login.desktop");
    let missing = path.with_extension("absent");
    assert_eq!(effective(&path, system), Mode::Background);
    assert_eq!(effective(&path, &missing), Mode::Off);
    std::fs::write(&path, "[Desktop Entry]\nExec=ayuz --hidden\nHidden=false\n").unwrap();
    assert_eq!(effective(&path, &missing), Mode::Background);
    for mode in [Mode::Off, Mode::Background, Mode::Window, Mode::Off] {
        write_mode(&path, mode).unwrap();
        assert_eq!(effective(&path, system), mode);
        assert_eq!(effective(&path, &missing), mode);
        let data = std::fs::read_to_string(&path).unwrap();
        assert_eq!(data.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
        assert_eq!(data.contains("--hidden"), mode == Mode::Background);
        assert_eq!(data.contains("Hidden=true"), mode == Mode::Off);
    }
    std::fs::remove_file(path).unwrap();
}
