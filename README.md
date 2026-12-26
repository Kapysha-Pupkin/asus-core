# ASUS Core for Ubuntu

**English** · [Русский](README.ru.md)

ASUS Core is an unofficial control center for ASUS laptops running Ubuntu. It combines the [Ayuz](https://github.com/Traciges/Ayuz) interface with [asusctl](https://github.com/OpenGamingCollective/asusctl) hardware controls. The project is independent of ASUS.

## Screenshots

| Home | Display |
| --- | --- |
| [![Home](screenshots/Homepage.png)](screenshots/Homepage.png) | [![Display](screenshots/Display.png)](screenshots/Display.png) |

| Touchpad | Keyboard |
| --- | --- |
| [![Touchpad](screenshots/Touchpad.png)](screenshots/Touchpad.png) | [![Keyboard](screenshots/Keyboard.png)](screenshots/Keyboard.png) |

| Audio | System |
| --- | --- |
| [![Audio](screenshots/Audio.png)](screenshots/Audio.png) | [![System](screenshots/System.png)](screenshots/System.png) |

| Profiles | GNOME extensions |
| --- | --- |
| [![Profiles](screenshots/Profiles.png)](screenshots/Profiles.png) | [![GNOME extensions](screenshots/Extensions.png)](screenshots/Extensions.png) |

## Features

- Use the touchpad NumberPad with a saved brightness level. Hold the top-right icon for half a second to toggle the keypad. Hold the top-left icon to change brightness.
- Set a battery charge limit, choose performance and sound profiles, and control the microphone.
- Configure the GNOME top bar, Ubuntu Dock and inactive windows on the UX3405CA.
- Optionally enable clipboard history, brightness restoration and software dimming. These extensions start disabled. Clipboard history stores copied content on disk when enabled.

On a fresh installation, ASUS Core starts in the background and enables NumberPad support. The bundled asusd service defaults to Balanced on both AC and battery. Upgrades preserve existing preferences. **When the sound profile is None, ASUS Core closes EasyEffects while running**, including instances you start manually.

## Tested devices

The target system is Ubuntu 26.04 LTS with GNOME on amd64.

| Laptop | Test status |
| --- | --- |
| ASUS Zenbook 14 UX3405CA | Developer's laptop. Package installation and application startup have been tested. This model has a dedicated NumberPad layout. Full keypad, F10 LED, resume and desktop effect checks are pending for the latest build. |

### Models awaiting confirmation

| Model | Current support |
| --- | --- |
| UX3405MA, UM3402, B3302 | A 5×4 NumberPad layout is available. Key alignment needs testing on each model. |
| Other ASUS laptops | Detected NumberPads use a fallback 4×4 grid. Touch zones may differ from the printed symbols. |

The bundled asusd service and F10 LED driver run only on the UX3405CA. On other models, ASUS Core can use an existing system asusd service.

[Report device compatibility](https://github.com/Kapysha-Pupkin/asus-core/issues/new?template=device.yml) with your exact model, Ubuntu release, kernel, ASUS Core version and results for each feature. Both successful tests and failures help us update the table.

## Installation

Download the matching .deb and .sha256 files from [Releases](https://github.com/Kapysha-Pupkin/asus-core/releases). Quit ASUS Core or Ayuz from the system tray. Keep your previous package for rollback. For version 1.1.3, open a terminal in the folder containing both files and run

```bash
sha256sum -c asus-core_1.1.3_amd64.deb.sha256 && sudo apt install ./asus-core_1.1.3_amd64.deb
```

Restart and look for **ASUS Core** in the application menu. The Debian package and launch command retain the name `ayuz` so this package replaces an existing Ayuz installation. To roll back, run `sudo apt install --allow-downgrades ./previous-package.deb` using the previous file's actual name.

The optional F10 LED driver builds locally with DKMS. Secure Boot requires a trusted DKMS signing key. The microphone shortcut and on-screen notifications work independently.

On the UX3405CA, open **System → Fn + F10 LED → Guide → Set up**. The terminal builds the driver for the running kernel. If Ubuntu requests key enrollment, save the fingerprint and confirm it in MOK Manager after restarting. The setup prompts are in Russian.

## GNOME panels and windows

On the UX3405CA, open **Display → GNOME panels and windows**. Sign out and back in after upgrading to load the updated ASUS Core Hotkeys extension. The new effects start disabled.

- **Auto-hide the top bar** gives windows more room. Move the pointer to the top edge to reveal the bar over your windows. It stays visible while its menu is open.
- **Ubuntu Dock** can stay visible, dodge windows or hide until the pointer reaches its edge. Changes apply to Ubuntu Dock system settings and persist after ASUS Core closes.
- **Translucent top bar** shows the background behind the panel. The clock and icons remain opaque and stationary.
- **Dim inactive windows** keeps the focused window and related dialogs bright. The overview restores normal brightness. Check window switching and video playback on your GPU.

## Software dimming

Open **Display → ASUS Core extensions → Software dimming**. In the extension settings, the independent brightness slider moves in steps of 1. At 0 the overlay is darkest. At 100 it disappears. The overlay does not control panel PWM.

## Build from source

On Ubuntu, install Git, Bash, Rust with edition 2024 and let chains support (tested with 1.93), Cargo, cargo-deb, GCC, pkg-config, dpkg-dev, binutils, Python 3, udev, glib-compile-schemas and development libraries for GTK 4, libadwaita, gtk4-layer-shell, D-Bus and libudev. The first build downloads Rust dependencies and the pinned asusctl revision.

Run these commands from the repository root as a regular user. The build script runs tests and writes the package to `dist/`.

```bash
bash build-deb.sh
sha256sum -c dist/*.deb.sha256
```

## Credits and licenses

[Guido Philipp's Ayuz](https://github.com/Traciges/Ayuz/tree/7a7b430a987fa7e1095e225252bfcb46769e8c80) provides the interface, profiles and NumberPad support. [Kapysha-Pupkin](https://github.com/Kapysha-Pupkin) adapted the layout and backlight for the UX3405CA and added Ubuntu integration, GNOME controls and F10 LED support. ASUS Core is licensed under [GPL-3.0-or-later](LICENSE).

The bundled [asusctl 6.5.0](https://github.com/OpenGamingCollective/asusctl/tree/32dea9ab01b43c1c050ccd3d2354e67696b8590c) tools and asusd service handle supported performance profiles and charge limits under MPL-2.0. See [ASUS-SOURCE](packaging/ubuntu/ASUS-SOURCE) for the default configuration changes. A legacy public certificate remains for trust removal. No private signing keys are included.

GNOME integrations adapt [Brightness Restore](https://github.com/DarkPhilosophy/brightness-restore), [GClip](https://github.com/Geomoon/gclip) and [Soft Brightness Plus](https://github.com/jkitching/soft-brightness-plus). Individual credits remain in the source files.
