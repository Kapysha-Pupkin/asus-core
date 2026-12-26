// SPDX-License-Identifier: GPL-3.0-or-later
use gtk4::{self as gtk, gio, glib};
use relm4::adw::{self, prelude::*};
use std::{
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
static REMOVED: AtomicBool = AtomicBool::new(false);
pub fn removed() -> bool {
    REMOVED.load(Ordering::Acquire)
}
fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if rust_i18n::locale().starts_with("ru") {
        ru
    } else {
        en
    }
}
fn alert(title: &str, body: &str) -> adw::AlertDialog {
    let d = adw::AlertDialog::builder()
        .heading(title)
        .body(body)
        .build();
    d.add_response("cancel", tr("Закрыть", "Close"));
    d.set_close_response("cancel");
    d.set_default_response(Some("cancel"));
    d
}
fn action(title: &str, label: &str) -> (adw::ActionRow, gtk::Button) {
    let row = adw::ActionRow::builder().title(title).build();
    let b = gtk::Button::with_label(label);
    b.set_valign(gtk::Align::Center);
    row.add_suffix(&b);
    (row, b)
}
const REBOOT_MARKER: &str = "/run/ayuz-reboot-required";
pub fn reboot_pending() -> bool {
    std::path::Path::new(REBOOT_MARKER).exists()
}
pub fn reboot_banner() -> adw::Banner {
    banner_for(gio::File::for_path(REBOOT_MARKER))
}
fn banner_for(marker: gio::File) -> adw::Banner {
    let bar = adw::Banner::new(tr(
        "Чтобы все функции ASUS Core заработали, перезагрузите компьютер.",
        "Restart your computer to enable all ASUS Core features.",
    ));
    bar.set_button_label(Some(tr("Перезагрузить", "Restart")));
    bar.connect_button_clicked(|bar| {
        // GNOME prompts for confirmation and respects session inhibitors.
        match gio::Subprocess::newv(
            &["/usr/bin/gnome-session-quit".as_ref(), "--reboot".as_ref()],
            gio::SubprocessFlags::NONE,
        ) {
            Ok(proc) => {
                let weak = bar.downgrade();
                glib::spawn_future_local(async move {
                    if proc.wait_check_future().await.is_err()
                        && let Some(bar) = weak.upgrade()
                    {
                        reboot_failed(&bar);
                    }
                });
            }
            Err(_) => reboot_failed(bar),
        }
    });
    if let Ok(watch) = marker.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
        let weak = bar.downgrade();
        let file = marker.clone();
        watch.connect_changed(move |_, _, _, _| {
            if let Some(bar) = weak.upgrade() {
                bar.set_revealed(file.query_exists(gio::Cancellable::NONE));
            }
        });
        bar.connect_destroy(move |_| {
            watch.cancel();
        });
    }
    bar.set_revealed(marker.query_exists(gio::Cancellable::NONE));
    bar
}
fn reboot_failed(bar: &adw::Banner) {
    bar.set_title(tr(
        "Перезагрузите компьютер через системное меню Ubuntu.",
        "Restart your computer from the Ubuntu system menu.",
    ));
}
fn setup_terminal() -> Command {
    let mut cmd = if std::path::Path::new("/usr/bin/ptyxis").exists() {
        let mut c = Command::new("/usr/bin/ptyxis");
        c.args(["--standalone", "--"]);
        c
    } else {
        let mut c = Command::new("/usr/bin/x-terminal-emulator");
        c.arg("-e");
        c
    };
    cmd.args([
        "/usr/bin/python3",
        "-I",
        "-B",
        "/usr/lib/ayuz/hardware.py",
        "--setup-ui",
    ]);
    cmd
}

fn setup_button(row: &adw::ActionRow) -> gtk::Button {
    let setup = gtk::Button::with_label(tr("Настроить", "Set up"));
    setup.set_valign(gtk::Align::Center);
    setup.add_css_class("suggested-action");
    setup.set_tooltip_text(Some(tr(
        "Собрать драйвер в терминале и при необходимости запросить регистрацию ключа Ubuntu",
        "Build the driver in Terminal and request Ubuntu key enrollment if needed",
    )));
    setup.set_sensitive(!std::path::Path::new("/sys/module/ayuz_f10").exists());
    let weak = row.downgrade();
    setup.connect_clicked(move |button| {
        let button = button.clone();
        let weak = weak.clone();
        button.set_sensitive(false);
        button.set_label(tr("Настройка…", "Setting up…"));
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(|| setup_terminal().status()).await;
            button.set_label(tr("Настроить", "Set up"));
            let loaded = std::path::Path::new("/sys/module/ayuz_f10").exists();
            button.set_sensitive(!loaded);
            if let Some(row) = weak.upgrade() {
                if loaded {
                    row.set_subtitle(tr("Драйвер загружен", "Driver loaded"));
                } else if !matches!(result, Ok(Ok(status)) if status.success())
                    && button.root().is_some()
                {
                    alert(
                        tr("Настройка не завершена", "Setup incomplete"),
                        tr(
                            "Проверьте терминал или откройте инструкцию для ручной настройки.",
                            "Check Terminal or open the guide for manual setup.",
                        ),
                    )
                    .present(Some(&button));
                }
            }
        });
    });
    setup
}

pub fn group() -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder()
        .title(tr("Обслуживание ASUS Core", "ASUS Core maintenance"))
        .build();
    if std::fs::read_to_string("/sys/class/dmi/id/board_name").is_ok_and(|s| s.trim() == "UX3405CA")
    {
        let (row, b) = action(
            tr("Индикатор Fn + F10", "Fn + F10 LED"),
            tr("Инструкция", "Guide"),
        );
        row.set_subtitle(if std::path::Path::new("/sys/module/ayuz_f10").exists() {
            tr("Драйвер загружен", "Driver loaded")
        } else {
            tr(
                "Драйвер не загружен. Клавиша и уведомления работают отдельно.",
                "Driver inactive. The shortcut and notifications work independently.",
            )
        });
        let owner = row.downgrade();
        b.connect_clicked(move |b| {
            let Some(row) = owner.upgrade() else { return };
            let parent = b.clone();
            parent.set_sensitive(false);
            glib::spawn_future_local(async move {
                guide(&parent, status().await, Some(&row)).await;
                parent.set_sensitive(true);
            });
        });
        g.add(&row);
    }
    let (row, b) = action(
        tr("Удаление ASUS Core", "Uninstall ASUS Core"),
        tr("Удалить", "Uninstall"),
    );
    b.add_css_class("destructive-action");
    b.connect_clicked(|b| {
        let parent = b.clone();
        parent.set_sensitive(false);
        glib::spawn_future_local(async move {
            uninstall(&parent).await;
            parent.set_sensitive(true);
        });
    });
    g.add(&row);
    g
}
fn valid(text: &str) -> bool {
    text == "delete"
}
static FULL: AtomicBool = AtomicBool::new(false);

struct Sheet {
    dialog: adw::Dialog,
    body: gtk::Box,
    submit: gtk::Button,
    buttons: gtk::Box,
}
impl Sheet {
    fn new(title: &str, button: &str, height: i32) -> Self {
        let dialog = adw::Dialog::builder()
            .title(title)
            .content_width(660)
            .content_height(height)
            .build();
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
        body.set_margin_start(24);
        body.set_margin_end(24);
        body.set_margin_top(12);
        body.set_margin_bottom(12);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&body)
            .build();
        toolbar.set_content(Some(&scroll));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        buttons.set_halign(gtk::Align::End);
        buttons.set_margin_end(24);
        buttons.set_margin_bottom(18);
        buttons.set_margin_top(10);
        let cancel = gtk::Button::with_label(tr("Закрыть", "Close"));
        let weak = dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(d) = weak.upgrade() {
                d.close();
            }
        });
        let submit = gtk::Button::with_label(button);
        submit.set_visible(!button.is_empty());
        buttons.append(&cancel);
        buttons.append(&submit);
        toolbar.add_bottom_bar(&buttons);
        dialog.set_child(Some(&toolbar));
        Self {
            dialog,
            body,
            submit,
            buttons,
        }
    }
    fn note(&self, title: &str, text: &str) {
        let block = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for (string, style) in [(title, "heading"), (text, "body")] {
            let l = gtk::Label::builder()
                .label(string)
                .wrap(true)
                .xalign(0.)
                .build();
            l.add_css_class(style);
            block.append(&l);
        }
        self.body.append(&block);
    }
    fn divider(&self) {
        self.body
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    async fn run(self, parent: &gtk::Button) -> bool {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::cell::RefCell::new(Some(tx));
        let accepted = std::rc::Rc::new(std::cell::Cell::new(false));
        let choice = accepted.clone();
        let weak = self.dialog.downgrade();
        self.submit.connect_clicked(move |b| {
            if b.is_sensitive()
                && b.is_visible()
                && let Some(d) = weak.upgrade()
            {
                choice.set(true);
                d.close();
            }
        });
        self.dialog.connect_closed(move |_| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(accepted.get());
            }
        });
        self.dialog.present(Some(parent));
        rx.await.unwrap_or(false)
    }
}
async fn status() -> (String, String, String) {
    let result = gio::spawn_blocking(|| {
        Command::new("/usr/bin/python3")
            .args(["-I", "-B", "/usr/lib/ayuz/hardware.py", "status"])
            .output()
    })
    .await;
    if let Ok(Ok(out)) = result
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        let tokens: Vec<_> = text.split_whitespace().collect();
        if let [sb, key, kernel] = tokens.as_slice() {
            return (sb.to_string(), key.to_string(), kernel.to_string());
        }
    }
    ("?".into(), "?".into(), "?".into())
}
fn mok_steps(remove: bool) -> [(&'static str, &'static str); 6] {
    [
        (
            "Shim UEFI key management",
            tr(
                "При надписи «Press any key» сразу нажмите пробел, пока идёт обратный отсчёт.",
                "At “Press any key”, press Space before the countdown ends.",
            ),
        ),
        (
            "Perform MOK management",
            if remove {
                tr(
                    "Выберите Delete MOK → Enter. Это запрос на удаление ключа.",
                    "Select Delete MOK → Enter to remove the key.",
                )
            } else {
                tr(
                    "Выберите Enroll MOK → Enter. Это запрос на добавление ключа.",
                    "Select Enroll MOK → Enter to add the key.",
                )
            },
        ),
        (
            "View key 0 → Continue",
            tr(
                "Откройте View key 0. В обоих полях должно быть одно и то же имя.\n[Issuer]\nCN=Ayuz F10 UX3405CA 7.0.0-48-generic\n[Subject]\nCN=Ayuz F10 UX3405CA 7.0.0-48-generic\nНажмите Esc, чтобы выйти из View key 0 и вернуться к списку. Если оба поля совпадают и ключ один, выберите Continue → Enter. Иначе не подтверждайте запрос.",
                "Open View key 0. Both fields must show the same name.\n[Issuer]\nCN=Ayuz F10 UX3405CA 7.0.0-48-generic\n[Subject]\nCN=Ayuz F10 UX3405CA 7.0.0-48-generic\nPress Esc to leave View key 0 and return to the list. Select Continue → Enter only if both fields match and there is just one key.",
            ),
        ),
        (
            if remove {
                "Delete the key(s)?"
            } else {
                "Enroll the key(s)?"
            },
            tr(
                "Если проверили ключ и действие, выберите Yes → Enter. При сомнениях выберите No.",
                "After checking the key and action, select Yes → Enter. If unsure, choose No.",
            ),
        ),
        (
            "Password",
            tr(
                "Введите временный пароль MOK, заданный в терминале, и нажмите Enter. При вводе поле может оставаться пустым.",
                "Type the temporary MOK password set in the terminal and press Enter. The field may stay blank.",
            ),
        ),
        (
            "Reboot",
            tr(
                "Выберите Reboot → Enter. Дождитесь загрузки Ubuntu.",
                "Select Reboot → Enter and wait for Ubuntu to start.",
            ),
        ),
    ]
}

#[test]
fn mok_guide_actions_match() {
    for (remove, action, confirm) in [
        (true, "Delete MOK", "Delete the key(s)?"),
        (false, "Enroll MOK", "Enroll the key(s)?"),
    ] {
        let steps = mok_steps(remove);
        assert!(steps[1].1.contains(action));
        for field in ["Issuer", "Subject"] {
            assert!(
                steps[2]
                    .1
                    .contains(&format!("[{field}]\nCN=Ayuz F10 UX3405CA 7.0.0-48-generic"))
            );
        }
        assert!(steps[2].1.contains("Esc"));
        assert_eq!(steps[3].0, confirm);
        assert_eq!(steps[4].0, "Password");
        assert_eq!(steps[5].0, "Reboot");
    }
}
fn show_steps(page: &Sheet, steps_data: [(&str, &str); 6]) {
    let steps = gtk::ListBox::new();
    steps.set_selection_mode(gtk::SelectionMode::None);
    steps.add_css_class("boxed-list");
    for (index, (title, body)) in steps_data.into_iter().enumerate() {
        let step = adw::ActionRow::builder()
            .title(title)
            .subtitle(body)
            .build();
        let number = gtk::Label::new(Some(&(index + 1).to_string()));
        number.add_css_class("title-3");
        number.add_css_class("accent");
        number.set_width_chars(2);
        step.add_prefix(&number);
        steps.append(&step);
    }
    page.body.append(&steps);
}

fn dkms_steps() -> [(&'static str, &'static str); 6] {
    let mut steps = mok_steps(false);
    steps[2].1 = tr(
        "Откройте View key 0. Сверьте имя и отпечаток с теми, что сохранили в Ubuntu. Нажмите Esc. Выберите Continue только при точном совпадении и отсутствии других ключей.",
        "Open View key 0. Compare the name and fingerprint with the details saved in Ubuntu. Press Esc. Choose Continue only for a single matching key.",
    );
    steps
}

#[test]
fn ubuntu_enrollment_uses_local_key() {
    let steps = dkms_steps();
    assert!(steps[1].1.contains("Enroll MOK"));
    assert!(steps[2].1.contains("Esc"));
    assert!(!steps[2].1.contains("CN=Ayuz"));
    assert_eq!(steps[3].0, "Enroll the key(s)?");
    assert_eq!(steps[5].0, "Reboot");
}

fn dkms_guide(page: &Sheet, sb: &str) {
    let command = |text: &str| {
        let line = gtk::Label::builder()
            .label(text)
            .selectable(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.)
            .build();
        line.add_css_class("monospace");
        page.body.append(&line);
    };
    page.note(tr("Драйвер DKMS", "DKMS driver"),tr(
        "Для индикатора нужен драйвер. Клавиша и уведомления работают отдельно. Если драйвер уже загружен, ничего делать не нужно. Для DKMS в Ubuntu поле «Ayuz MOK» может оставаться пустым.",
        "Only the LED requires the driver. If it is loaded, no action is needed. Ubuntu DKMS works independently of the Ayuz MOK status."));
    if sb != "OFF" {
        page.note(tr("Проверьте ключ Ubuntu", "Check the Ubuntu key"),tr(
            "В терминале проверьте статус. Если ключ уже зарегистрирован (already enrolled), переходите к сборке драйвера. Если файла нет, создайте ключ второй командой.",
            "Check the status in Terminal. If already enrolled, skip to the driver build. Only run the second command if the file is missing."));
        command("sudo mokutil --test-key /var/lib/shim-signed/mok/MOK.der");
        command("sudo update-secureboot-policy --new-key");
        page.note(tr("Регистрация ключа", "Key enrollment"),tr(
            "Сохраните имя и отпечаток ключа. Если запрос уже отправлен, пропустите вторую команду. Иначе задайте временный пароль MOK при её выполнении. Сфотографируйте шаги ниже и перезагрузите ноутбук.",
            "Save the key name and fingerprint. Skip the second command if enrollment is pending. Otherwise set a temporary MOK password when prompted. Photograph the steps below and restart."));
        command(
            "sudo openssl x509 -inform DER -in /var/lib/shim-signed/mok/MOK.der -noout -subject -fingerprint -sha1",
        );
        command("sudo update-secureboot-policy --enroll-key");
        show_steps(page, dkms_steps());
        page.note(tr("После входа в Ubuntu", "After signing in"),tr(
            "Повторите проверку ключа первой командой. Если меню не появилось и ключ не зарегистрирован, проверьте запрос через sudo mokutil --list-new. Продолжайте только после регистрации.",
            "Repeat the first check. If no menu appeared and the key is not enrolled, check sudo mokutil --list-new. Continue only after enrollment."));
    }
    page.divider();
    page.note(tr("Сборка драйвера", "Build the driver"),tr(
        "Выполните команды по очереди. При ошибке остановитесь. Если отсутствуют заголовки ядра, установите их командой sudo apt install linux-headers-$(uname -r) и повторите сборку.",
        "Run each command in order. Stop on errors. For missing headers, run sudo apt install linux-headers-$(uname -r) and retry."));
    command("sudo /usr/bin/python3 -I -B /usr/lib/ayuz/hardware.py configure");
    command("sudo modprobe ayuz_f10");
    page.note(tr("Проверка", "Verify"),tr(
        "Снова откройте «Система» → «Индикатор Fn + F10». Проверьте статус «Драйвер загружен» и нажмите Fn + F10.",
        "Reopen System → Fn + F10 LED. Check for “Driver loaded” and press Fn + F10."));
}

fn guide_page(sb: &str, key: &str, kernel: &str, full: bool) -> Sheet {
    let delete = key == "yes";
    let add = false; // Public packages only use DKMS.
    let button = if delete {
        tr("Убрать доверие к Ayuz", "Remove Ayuz trust")
    } else if add {
        tr("Добавить сертификат", "Enroll certificate")
    } else {
        ""
    };
    let page = Sheet::new(
        tr("Индикатор F10 и Secure Boot", "F10 LED and Secure Boot"),
        button,
        650,
    );
    page.dialog.set_content_width(740);
    page.submit.add_css_class(if delete {
        "destructive-action"
    } else {
        "suggested-action"
    });
    let boot = match sb {
        "ON" => tr("включён", "on"),
        "OFF" => tr("выключен", "off"),
        _ => "?",
    };
    let trust = match key {
        "yes" => tr("зарегистрирован", "enrolled"),
        "no" => tr("отсутствует", "absent"),
        "removing" | "adding" => tr("ожидает перезагрузки", "restart pending"),
        _ => "?",
    };
    let row = adw::ActionRow::builder()
        .title(format!("Secure Boot  ·  {boot}"))
        .subtitle(format!("Ayuz MOK  ·  {trust}     Linux  ·  {kernel}"))
        .build();
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.append(&row);
    page.body.append(&list);
    if key == "no" {
        if !full {
            dkms_guide(&page, sb);
        }
        return page;
    }
    if full && key == "adding" {
        page.note(tr("Ожидается добавление ключа","Enrollment pending"),tr("Перезагрузите ноутбук и пропустите Enroll MOK. Затем снова выберите полное удаление.","Restart without enrolling the key, then select full removal again."));
        return page;
    }
    if full && key != "?" {
        page.note(tr("Сначала удалите сертификат","Remove the certificate first"),tr("После перезагрузки снова выберите полное удаление. Пока приложение и данные останутся на месте.","After restarting, select full removal again. The app and data stay in place until then."));
    } else {
        page.note(tr("Для чего нужен ключ","Why the key matters"),tr("При включённом Secure Boot ключ разрешает загрузить драйвер индикатора F10 для ядра 7.0.0-48-generic. Без ключа клавиша и уведомления продолжат работать.","The key allows the F10 LED driver to load with Secure Boot on. The shortcut and notifications work without it."));
    }
    if key == "yes" && !full {
        page.note(tr("Ключ уже зарегистрирован","Already enrolled"), tr("Этот ключ относится к предыдущей сборке. Следующие шаги нужны только для удаления доверия.","This key belongs to a previous build. Follow the remaining steps only to revoke trust."));
    }
    if key == "?" {
        page.note(
            tr("Статус недоступен", "Status unavailable"),
            tr(
                "Не удалось проверить ключи MOK. Повторите проверку позже.",
                "Could not check the MOK list. Try again later.",
            ),
        );
        return page;
    }
    if !(delete || add || key == "removing" || key == "adding") {
        page.note(tr("Что делать","Next step"),if sb=="OFF"{tr("Ничего. Драйвер загружается автоматически, если он собран для вашего ядра.","Nothing. The driver loads automatically if built for your kernel.")}else{tr("Сертификат Ayuz подходит для 7.0.0-48-generic. Для другого ядра нужен модуль DKMS с доверенной подписью.","The Ayuz certificate covers 7.0.0-48-generic. Other kernels require a trusted DKMS signature.")});
        return page;
    }
    page.divider();
    let remove = delete || key == "removing";
    if delete || add {
        page.note(tr("До перезагрузки", "Before restarting"), if remove {
            tr("Нажмите «Убрать доверие к Ayuz». Это отменит доверие к сертификату. Сам драйвер удаляется вместе с пакетом Ayuz.", "Click “Remove Ayuz trust” to revoke the certificate. The driver is removed with the Ayuz package.")
        } else {
            tr("Драйвер уже входит в пакет. Нажмите «Добавить сертификат», чтобы разрешить его загрузку при включённом Secure Boot.", "The package includes the driver. Click “Enroll certificate” to allow it to load with Secure Boot enabled.")
        });
        page.note(tr("В терминале Ubuntu", "In the Ubuntu terminal"),tr("Если sudo попросит пароль, введите пароль Ubuntu и нажмите Enter. Затем придумайте временный пароль MOK из латинских букв и цифр. Введите его дважды, каждый раз нажимая Enter. Символы могут не отображаться. Дождитесь сообщения «Запрос отправлен». При ошибке остановитесь.", "If sudo prompts you, enter your Ubuntu password and press Enter. Choose a temporary MOK password using Latin letters and digits. Enter it twice, pressing Enter each time. Input may be hidden. Wait for confirmation that the request was sent. Stop on error."));
    } else {
        page.note(tr("Запрос уже отправлен","Request pending"),tr("Используйте временный пароль MOK, который задали в терминале. Повторно отправлять запрос не нужно.","Use the temporary MOK password set in the terminal. No further request is needed."));
    }
    page.note(tr("Сфотографируйте шаги перед перезагрузкой","Take a photo before restarting"),tr("Сохраните работу и перезагрузите компьютер. Синее меню появится до запуска Ubuntu. Выбирайте стрелками ↑ ↓ и подтверждайте клавишей Enter.","Save your work and restart. The blue menu appears before Ubuntu starts. Use ↑ ↓ to select and Enter to confirm."));
    show_steps(&page, mok_steps(remove));
    page.note(tr("Если меню не появилось","If the menu did not appear"),tr("Вернитесь в эту инструкцию и проверьте статус. Если запрос ещё ожидает подтверждения, перезагрузитесь снова. Если запрос исчез и статус не изменился, создайте его заново. Не выбирайте Reset MOK или пункты from disk.","Check the status here. If the request is pending, restart again. If it disappeared without changing the status, submit it again. Avoid Reset MOK and the from disk options."));
    page.divider();
    page.note(tr("После входа в Ubuntu","After signing in"),if remove {
        tr("Снова откройте инструкцию. У Ayuz MOK должно быть указано «отсутствует». Для полного удаления вернитесь в «Удаление ASUS Core» и снова выберите «Удалить полностью».","Reopen the guide. Ayuz MOK should read “absent”. For full removal, return to Uninstall ASUS Core and select Remove completely again.")
    } else {
        tr("Откройте «Система» → «Индикатор Fn + F10». Проверьте надпись «Драйвер загружен» и статус «зарегистрирован» в инструкции. Нажмите Fn + F10 для проверки индикатора. Если ключ уже зарегистрирован, а драйвер не загружен, проверьте версию ядра. Удалять ключ не нужно.","Open System → Fn + F10 LED. Check for “Driver loaded” and “enrolled” in the guide. Press Fn + F10 to test the LED. If enrolled but inactive, check the kernel version. Keep the key.")
    });
    page
}
fn guide_for_row(sb: &str, key: &str, kernel: &str, row: Option<&adw::ActionRow>) -> Sheet {
    let page = guide_page(sb, key, kernel, row.is_none());
    if let Some(row) = row {
        page.buttons.prepend(&setup_button(row));
    }
    page
}

async fn guide(
    parent: &gtk::Button,
    state: (String, String, String),
    row: Option<&adw::ActionRow>,
) {
    let (sb, key, kernel) = state;
    if guide_for_row(&sb, &key, &kernel, row).run(parent).await {
        let option = if key == "yes" { "--delete" } else { "--import" };
        if Command::new("/usr/bin/x-terminal-emulator")
            .args([
                "-e",
                "/usr/bin/python3",
                "-I",
                "-B",
                "/usr/lib/ayuz/hardware.py",
                option,
            ])
            .spawn()
            .is_err()
        {
            alert(
                tr("Откройте терминал", "Open Terminal"),
                &format!("sudo mokutil {option} /usr/lib/ayuz/f10/Ayuz-F10.der"),
            )
            .present(Some(parent));
        }
    }
}
fn options() -> (Sheet, gtk::CheckButton) {
    let page = Sheet::new(
        tr("Удалить ASUS Core?", "Uninstall ASUS Core?"),
        tr("Продолжить", "Continue"),
        500,
    );
    page.note(tr("В обоих случаях","Both options remove"),tr("Удалятся приложение, службы Ayuz, драйвер F10, встроенные расширения и запуск при входе.","The app, Ayuz services, F10 driver, bundled extensions and autostart will be removed."));
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let keep = gtk::CheckButton::new();
    let full = gtk::CheckButton::new();
    full.set_group(Some(&keep));
    keep.set_active(true);
    for (check, title, text) in [
        (
            &keep,
            tr(
                "Сохранить настройки и сертификат",
                "Keep settings and certificate",
            ),
            tr(
                "Для переустановки останутся настройки asusd, профили, настройки расширений, история буфера с закладками и доверие к ключу Ayuz.",
                "Keep asusd settings, profiles, extension preferences, clipboard history, bookmarks and Ayuz trust for reinstallation.",
            ),
        ),
        (
            &full,
            tr("Удалить полностью", "Remove completely"),
            tr(
                "Стереть настройки ASUS Core и asusd, профили, историю и закладки, включая общие данные GClip и расширений яркости. Ключ Ayuz удаляется через перезагрузку.",
                "Erase ASUS Core and asusd settings, profiles, history and bookmarks, including shared GClip and brightness preferences. Removing the Ayuz key requires a restart.",
            ),
        ),
    ] {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(text)
            .activatable_widget(check)
            .build();
        row.add_prefix(check);
        list.append(&row);
    }
    page.body.append(&list);
    (page, full)
}

// The entry is read-only to GTK. Only direct key presses can edit its buffer.
fn type_confirmation(
    e: &gtk::Entry,
    key: gtk::gdk::Key,
    mods: gtk::gdk::ModifierType,
) -> glib::Propagation {
    use gtk::gdk::{Key, ModifierType};
    if mods.intersects(
        ModifierType::CONTROL_MASK
            | ModifierType::ALT_MASK
            | ModifierType::SUPER_MASK
            | ModifierType::META_MASK,
    ) {
        return glib::Propagation::Proceed;
    }
    let mut chars: Vec<char> = e.text().chars().collect();
    let cursor = e.position();
    let (a, b) = e.selection_bounds().unwrap_or((cursor, cursor));
    let (mut start, mut end) = (a.min(b) as usize, a.max(b) as usize);
    let insert = match key {
        Key::BackSpace => {
            if start == end {
                start = start.saturating_sub(1);
            }
            None
        }
        Key::Delete | Key::KP_Delete => {
            if start == end {
                end = (end + 1).min(chars.len());
            }
            None
        }
        _ => match key.to_unicode() {
            Some(c) if !c.is_control() => Some(c),
            _ => return glib::Propagation::Proceed,
        },
    };
    chars.splice(start..end, insert);
    e.buffer().set_text(chars.into_iter().collect::<String>());
    e.set_position(start as i32 + i32::from(insert.is_some()));
    glib::Propagation::Stop
}

fn confirmation(full: bool) -> (Sheet, gtk::Entry) {
    let page = Sheet::new(
        tr("Подтверждение удаления", "Confirm removal"),
        tr("Удалить ASUS Core", "Uninstall ASUS Core"),
        285,
    );
    page.note(if full{tr("Полное удаление","Full removal")}else{tr("Сохранить настройки и сертификат","Keep settings and certificate")},if full{tr("Профили, история буфера, изображения и закладки будут стёрты. Настройки asusd удалятся для всех пользователей компьютера.","Profiles, clipboard history, images and bookmarks will be permanently erased. This also removes asusd settings for all users.")}else{tr("Настройки asusd, ваши профили, история и ключ Ayuz останутся на компьютере.","Your asusd settings, profiles, history and Ayuz key will remain.")});
    let e = gtk::Entry::new();
    e.set_placeholder_text(Some(tr(
        "Наберите delete вручную и нажмите Enter",
        "Type delete manually and press Enter",
    )));
    e.set_editable(false);
    e.connect_insert_text(|entry, _, _| entry.stop_signal_emission_by_name("insert-text"));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak_entry = e.downgrade();
    let weak_submit = page.submit.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(entry) = weak_entry.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter) {
            if valid(&entry.text())
                && let Some(button) = weak_submit.upgrade()
                && button.is_sensitive()
            {
                button.emit_clicked();
            }
            return glib::Propagation::Stop;
        }
        type_confirmation(&entry, key, mods)
    });
    e.add_controller(keys);
    page.body.append(&e);
    page.submit.add_css_class("destructive-action");
    page.submit.set_sensitive(false);
    page.dialog.set_default_widget(Some(&page.submit));
    page.dialog.set_focus(Some(&e));
    let weak = page.submit.downgrade();
    e.buffer().connect_text_notify(move |e| {
        if let Some(b) = weak.upgrade() {
            b.set_sensitive(valid(&e.text()));
        }
    });
    (page, e)
}
#[cfg(test)]
pub fn smoke() {
    let path = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("reboot-test-{}", std::process::id()));
    let file = gio::File::for_path(&path);
    let banner = banner_for(file.clone());
    assert!(!banner.is_revealed());
    std::fs::write(&path, "").unwrap();
    assert!(banner_for(file).is_revealed());
    for state in [true, false] {
        if !state {
            std::fs::remove_file(&path).unwrap();
        }
        for _ in 0..100 {
            if banner.is_revealed() == state {
                break;
            }
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(banner.is_revealed(), state);
    }
    let _group = group();
    let parent = gtk::Button::new();
    let window = adw::Window::builder()
        .default_width(940)
        .default_height(740)
        .content(&parent)
        .build();
    window.present();
    let ctx = glib::MainContext::default();
    for mode in [false, true] {
        let (p, full) = options();
        assert!(!full.is_active());
        assert_eq!(p.dialog.content_width(), 660);
        full.set_active(mode);
        let b = p.submit.clone();
        let dialog = p.dialog.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            assert!(dialog.width() >= 600);
            b.emit_clicked();
        });
        assert!(ctx.block_on(p.run(&parent)));
        assert_eq!(full.is_active(), mode);
    }
    for (key, enabled) in [
        ("yes", true),
        ("no", false),
        ("?", false),
        ("removing", false),
        ("adding", false),
    ] {
        let p = guide_page("ON", key, "7.0.0-48-generic", false);
        assert_eq!(p.submit.is_visible(), enabled);
    }
    window.destroy();
    for full in [false, true] {
        let (p, e) = confirmation(full);
        use gtk::gdk::{Key, ModifierType};
        assert!(!e.is_editable());
        for v in ["d", "delete", "other text"] {
            e.insert_text(v, &mut 0);
            assert!(e.text().is_empty());
        }
        let _ = type_confirmation(&e, Key::v, ModifierType::CONTROL_MASK);
        let _ = type_confirmation(&e, Key::Insert, ModifierType::SHIFT_MASK);
        assert!(e.text().is_empty());
        for k in [Key::d, Key::e, Key::l, Key::e, Key::t, Key::e] {
            assert!(!p.submit.is_sensitive());
            let _ = type_confirmation(&e, k, ModifierType::empty());
        }
        assert_eq!(e.text().as_str(), "delete");
        assert!(p.submit.is_sensitive());
        let _ = type_confirmation(&e, Key::BackSpace, ModifierType::empty());
        assert_eq!(e.text().as_str(), "delet");
        assert!(!p.submit.is_sensitive());
    }
}
async fn uninstall(parent: &gtk::Button) {
    let (dialog, choice) = options();
    if !dialog.run(parent).await {
        return;
    }
    let full = choice.is_active();
    if full {
        let state = status().await;
        if state.1 != "no" {
            guide(parent, state, None).await;
            return;
        }
    }
    let (d, e) = confirmation(full);
    if !d.run(parent).await || !valid(&e.text()) {
        return;
    }
    let settings = if full {
        crate::components::shortcuts::extension_settings()
    } else {
        Vec::new()
    };
    let app = relm4::main_application();
    let _hold = app.hold();
    let result = gio::spawn_blocking(move || {
        Command::new("/usr/bin/pkexec")
            .args([
                "/usr/bin/dpkg",
                if full { "--purge" } else { "--remove" },
                "ayuz",
            ])
            .status()
    })
    .await;
    if matches!(result,Ok(Ok(status)) if status.success()) {
        FULL.store(full, Ordering::Release);
        REMOVED.store(true, Ordering::Release);
        let autostart_removed = crate::autostart::clear_override().is_ok();
        crate::components::shortcuts::cleanup(full);
        let mut ok = true;
        if full {
            for settings in settings {
                if let Some(schema) = settings.settings_schema() {
                    for k in schema.list_keys() {
                        settings.reset(&k);
                    }
                }
            }
            gio::Settings::sync();
            ok = clear_cache(&glib::user_cache_dir().join("gclip@usuario.dev"));
        }
        let message = if !autostart_removed {
            tr(
                "Не удалось убрать ASUS Core из автозапуска.",
                "Could not remove ASUS Core from startup.",
            )
        } else if !ok {
            tr(
                "Не удалось полностью очистить историю GClip. Проверьте права на каталог кэша.",
                "Could not clear all GClip history. Check cache permissions.",
            )
        } else if full {
            tr(
                "Закройте окно для завершения очистки и перезагрузите ноутбук.",
                "Close to finish cleanup and restart your laptop.",
            )
        } else {
            tr(
                "Настройки и сертификаты сохранены. Перезагрузите ноутбук.",
                "Settings and certificates retained. Restart your laptop.",
            )
        };
        alert(
            tr("Пакет ASUS Core удалён", "ASUS Core package removed"),
            message,
        )
        .choose_future(Some(parent))
        .await;
        app.quit();
    } else {
        alert(
            tr(
                "Удаление отменено или не завершено",
                "Removal cancelled or incomplete",
            ),
            tr(
                "Пользовательские настройки сохранены. Проверьте, не занят ли диспетчер пакетов.",
                "User settings retained. Check whether the package manager is busy.",
            ),
        )
        .present(Some(parent));
    }
}
fn clear_cache(dir: &std::path::Path) -> bool {
    if dir.is_symlink() || !dir.ends_with("gclip@usuario.dev") {
        return false;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    let mut ok = true;
    for entry in entries {
        let Ok(entry) = entry else {
            ok = false;
            continue;
        };
        let name = entry.file_name();
        let n = name.to_string_lossy();
        if n == "clipboard-history.json" || n.bytes().all(|c| c.is_ascii_digit()) {
            ok &= std::fs::remove_file(entry.path()).is_ok();
        }
    }
    let _ = std::fs::remove_dir(dir);
    ok
}
pub fn cleanup() {
    if !FULL.load(Ordering::Acquire) {
        return;
    }

    if let Some(dir) = crate::services::config::AppConfig::config_dir() {
        if dir.ends_with("ayuz")
            && let Err(err) = std::fs::remove_dir_all(dir)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("ASUS Core cleanup: {err}");
        }
    }
}
#[test]
fn exact_confirmation() {
    assert!(valid("delete"));
    for s in ["", "DELETE", "delete ", " delete", "удалить"] {
        assert!(!valid(s));
    }
}

#[test]
fn scoped_clipboard_cleanup() {
    use std::fs;
    let base = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("cleanup-test-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let cache = base.join("gclip@usuario.dev");
    fs::create_dir(&cache).unwrap();
    for file in ["clipboard-history.json", "1234", "other.txt"] {
        fs::write(cache.join(file), "test").unwrap();
    }
    assert!(clear_cache(&cache));
    assert!(!cache.join("1234").exists() && !cache.join("clipboard-history.json").exists());
    assert!(cache.join("other.txt").exists());
    fs::remove_dir_all(&cache).unwrap();
    std::os::unix::fs::symlink(&base, &cache).unwrap();
    assert!(!clear_cache(&cache));
    fs::remove_dir_all(base).unwrap();
}

#[test]
#[ignore = "requires a GTK display"]
fn f10_guide_dialog() {
    adw::init().unwrap();
    rust_i18n::set_locale("ru");
    let (row, guide) = action("F10", "Инструкция");
    assert!(guide.is_ancestor(&row));
    let removal = guide_for_row("ON", "yes", "7.0.0-48-generic", None);
    assert_eq!(
        removal
            .buttons
            .first_child()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .label()
            .as_deref(),
        Some("Закрыть")
    );
    assert_eq!(setup_terminal().get_args().last().unwrap(), "--setup-ui");
    for (boot, expected) in [("ON", 6), ("OFF", 0)] {
        let page = guide_for_row(boot, "no", "7.0.0-48-generic", Some(&row));
        let setup = page
            .buttons
            .first_child()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap();
        let close = setup
            .next_sibling()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(setup.label().as_deref(), Some("Настроить"));
        assert_eq!(close.label().as_deref(), Some("Закрыть"));
        assert!(!setup.is_ancestor(&row));
        assert_eq!(page.buttons.halign(), gtk::Align::End);
        assert!(!page.submit.is_visible());
        let mut rows = 0;
        let mut commands = Vec::new();
        let mut child = page.body.first_child();
        while let Some(widget) = child {
            if let Some(list) = widget.downcast_ref::<gtk::ListBox>()
                && list.has_css_class("boxed-list")
            {
                if list.row_at_index(1).is_none() {
                    child = widget.next_sibling();
                    continue;
                }
                while list.row_at_index(rows).is_some() {
                    rows += 1;
                }
            }
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                assert!(label.is_selectable());
                commands.push(label.text().to_string());
            }
            child = widget.next_sibling();
        }
        assert_eq!(rows, expected);
        assert!(commands.iter().any(|c| c.contains("--enroll-key")) == (boot == "ON"));
        assert_eq!(commands.last().unwrap(), "sudo modprobe ayuz_f10");
    }
}
