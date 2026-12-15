//! Checks the `AppKit` status item code on the main thread, where `AppKit` objects live and
//! no libtest test runs; `tests/platform_status_menu.rs` starts this process and reads its
//! lines (TRAY-1).
//!
//! It builds real, unattached `NSMenu`s and `NSButton`s through the production code
//! (`dekto_gpui::status_probe`), never an `NSStatusItem`, so nothing shows in the menu
//! bar. It checks each menu against the model's rows (titles, checkmarks, enabled
//! states, tags and nesting), chooses every row with `performActionForItemAtIndex:` and
//! reads what the menu target offered, overfills the selection queue, and reads back the
//! image, title, image position, tooltip and accessibility label a button shows. It loads
//! dekto-assets' fixture icons with `load_icon` and reads back the size, template flag and
//! pixels of the image a button builds from them, and which symbols it finds unknown.
//!
//! It also builds Dekto's "Quit Anyway" alert (`dekto_gpui::alert_probe`), lays it out
//! without ever beginning it, and reads back its buttons, their keys and the button the
//! keyboard focus starts on (QUIT-2): Space presses that one.
//!
//! Prints `ok <check>` for each check that holds and `FAIL <check>: <detail>` for each
//! that does not, and exits with failure if any failed.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    let failures = checks::run();
    if failures == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// Status items are macOS-only; elsewhere there is nothing to check.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod checks {
    use dekto_core::{
        MenuItemToken, MenuSeparator, StatusIcon, StatusItem, StatusItems, StatusMenuItem,
        StatusRole,
    };
    use dekto_gpui::alert_probe;
    use dekto_gpui::headless::{StatusRow, StatusTag};
    use dekto_gpui::status_probe::{SELECTION_QUEUE, StatusItemProbe};
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{
        NSAccessibility as _, NSApplication, NSBitmapImageRep, NSButton, NSCellImagePosition,
        NSControlStateValueOn, NSImage, NSMenu,
    };

    const APP: &str = "Probe";

    /// The rows a menu shows, read back from `AppKit` in the model's flat order.
    #[derive(Debug, PartialEq, Eq)]
    enum Shown {
        Item {
            label: String,
            checked: bool,
            enabled: bool,
            tag: isize,
        },
        Separator,
        SubmenuStart {
            label: String,
        },
        SubmenuEnd,
    }

    /// Counts and prints the checks.
    #[derive(Default)]
    struct Report {
        failures: usize,
    }

    impl Report {
        fn expect(&mut self, check: &str, outcome: Result<(), String>) {
            if let Err(detail) = outcome {
                self.failures += 1;
                println!("FAIL {check}: {detail}");
            } else {
                println!("ok {check}");
            }
        }
    }

    fn equal<T: PartialEq + std::fmt::Debug>(actual: &T, expected: &T) -> Result<(), String> {
        if actual == expected {
            Ok(())
        } else {
            Err(format!("got {actual:?}, expected {expected:?}"))
        }
    }

    fn token(value: u64) -> Result<MenuItemToken, String> {
        MenuItemToken::new(value).map_err(|error| format!("{error:?}"))
    }

    fn command(
        item: u64,
        label: &str,
        checked: bool,
        disabled: bool,
    ) -> Result<StatusMenuItem, String> {
        Ok(StatusMenuItem::Command {
            item: token(item)?,
            label: label.to_owned(),
            checked,
            disabled,
            activates: false,
        })
    }

    fn symbol(name: &str) -> StatusIcon {
        StatusIcon::Symbol {
            symbol: name.to_owned(),
        }
    }

    /// Item 0 has every kind of row and every piece of chrome; item 1 an unknown symbol
    /// and no menu; item 2 an asset icon.
    fn declaration() -> Result<StatusItems, String> {
        let menu = vec![
            command(1, "Open Inbox", false, false)?,
            command(2, "Mute", true, false)?,
            command(3, "Archive", false, true)?,
            StatusMenuItem::Separator {
                separator: MenuSeparator,
            },
            StatusMenuItem::Submenu {
                label: "More".to_owned(),
                items: vec![
                    command(4, "Refresh", true, false)?,
                    StatusMenuItem::Submenu {
                        label: "Deeper".to_owned(),
                        items: vec![command(5, "Deepest", false, false)?],
                    },
                ],
            },
            StatusMenuItem::Role {
                role: StatusRole::Open,
            },
            StatusMenuItem::Role {
                role: StatusRole::Quit,
            },
        ];
        let items = StatusItems {
            items: vec![
                StatusItem {
                    icon: Some(symbol("star.fill")),
                    title: Some("3".to_owned()),
                    tooltip: Some("Unread".to_owned()),
                    label: Some("Unread mail".to_owned()),
                    menu,
                },
                StatusItem {
                    icon: Some(symbol("dekto.no.such.symbol")),
                    title: None,
                    tooltip: None,
                    label: None,
                    menu: Vec::new(),
                },
                StatusItem {
                    icon: Some(StatusIcon::Bundle {
                        bundle: "icons/tray.png".to_owned(),
                        template: true,
                    }),
                    title: None,
                    tooltip: None,
                    label: None,
                    menu: Vec::new(),
                },
            ],
        };
        items.validate().map_err(|error| format!("{error:?}"))?;
        Ok(items)
    }

    /// `menu`'s items and their submenus, depth first, as flat rows.
    fn shown(menu: &NSMenu) -> Vec<Shown> {
        let mut rows = Vec::new();
        for index in 0..menu.numberOfItems() {
            let Some(item) = menu.itemAtIndex(index) else {
                continue;
            };
            let label = item.title().to_string();
            if item.isSeparatorItem() {
                rows.push(Shown::Separator);
            } else if let Some(submenu) = item.submenu() {
                rows.push(Shown::SubmenuStart { label });
                rows.extend(shown(&submenu));
                rows.push(Shown::SubmenuEnd);
            } else {
                rows.push(Shown::Item {
                    label,
                    checked: item.state() == NSControlStateValueOn,
                    enabled: item.isEnabled(),
                    tag: item.tag(),
                });
            }
        }
        rows
    }

    fn native_tag(tag: StatusTag) -> isize {
        isize::try_from(tag.get()).unwrap_or(-1)
    }

    /// The rows the model asks for, as `AppKit` should show them: a row with a tag is
    /// enabled and carries it, one without is disabled with tag 0.
    fn expected(rows: &[StatusRow]) -> Vec<Shown> {
        rows.iter()
            .map(|row| match row {
                StatusRow::Item {
                    label,
                    checked,
                    tag,
                } => Shown::Item {
                    label: label.clone(),
                    checked: *checked,
                    enabled: tag.is_some(),
                    tag: tag.map_or(0, native_tag),
                },
                StatusRow::Separator => Shown::Separator,
                StatusRow::SubmenuStart { label } => Shown::SubmenuStart {
                    label: label.clone(),
                },
                StatusRow::SubmenuEnd => Shown::SubmenuEnd,
            })
            .collect()
    }

    /// Every menu in `menu`'s tree with each of its items' indices, depth first.
    fn menus(menu: &Retained<NSMenu>) -> Vec<Retained<NSMenu>> {
        let mut all = vec![menu.clone()];
        for index in 0..menu.numberOfItems() {
            if let Some(submenu) = menu.itemAtIndex(index).and_then(|item| item.submenu()) {
                all.extend(menus(&submenu));
            }
        }
        all
    }

    fn check_menu(report: &mut Report, probe: &StatusItemProbe, mtm: MainThreadMarker) {
        let (Some(menu), Some(rows)) = (probe.menu(0, mtm), probe.rows(0)) else {
            report.expect("the menu has the model's rows", Err("no menu".to_owned()));
            return;
        };
        report.expect(
            "the menu has the model's rows",
            equal(&shown(&menu), &expected(&rows)),
        );
        let all = menus(&menu);
        report.expect(
            "every menu leaves enabling to the declaration",
            equal(
                &all.iter().map(|menu| menu.autoenablesItems()).collect(),
                &vec![false; 3],
            ),
        );
        let mut enabled = Vec::new();
        let mut disabled = Vec::new();
        for menu in &all {
            for index in 0..menu.numberOfItems() {
                let Some(item) = menu.itemAtIndex(index) else {
                    continue;
                };
                if item.isSeparatorItem() || item.hasSubmenu() {
                    continue;
                }
                menu.performActionForItemAtIndex(index);
                let offered = probe.take_offered();
                if item.isEnabled() {
                    enabled.push((
                        item.title().to_string(),
                        equal(&offered.len(), &1).and_then(|()| {
                            equal(
                                &offered.iter().copied().map(native_tag).collect(),
                                &vec![item.tag()],
                            )
                        }),
                    ));
                } else {
                    disabled.push((item.title().to_string(), offered));
                }
            }
        }
        let failed: Vec<String> = enabled
            .iter()
            .filter_map(|(title, outcome)| {
                outcome
                    .as_ref()
                    .err()
                    .map(|error| format!("{title}: {error}"))
            })
            .collect();
        report.expect(
            "choosing each enabled row offers its tag once",
            if enabled.len() == 6 && failed.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "{} enabled rows, failures {failed:?}",
                    enabled.len()
                ))
            },
        );
        report.expect(
            "choosing a disabled row offers nothing",
            equal(&disabled, &vec![("Archive".to_owned(), Vec::new())]),
        );
        for _ in 0..SELECTION_QUEUE + 4 {
            menu.performActionForItemAtIndex(0);
        }
        report.expect(
            "a full selection queue drops further choices",
            equal(&probe.take_offered().len(), &SELECTION_QUEUE),
        );
        report.expect(
            "an item without a menu gets none",
            equal(&probe.menu(1, mtm).is_none(), &true),
        );
    }

    /// What a button shows, read back from `AppKit`.
    #[derive(Debug, PartialEq, Eq)]
    struct Chrome {
        image: bool,
        template: bool,
        title: String,
        position: NSCellImagePosition,
        tooltip: Option<String>,
        label: Option<String>,
    }

    fn chrome(button: &NSButton) -> Chrome {
        let image = button.image();
        Chrome {
            image: image.is_some(),
            template: image.is_some_and(|image| image.isTemplate()),
            title: button.title().to_string(),
            position: button.imagePosition(),
            tooltip: button.toolTip().map(|text| text.to_string()),
            label: button.accessibilityLabel().map(|text| text.to_string()),
        }
    }

    fn text_only(title: &str) -> Chrome {
        Chrome {
            image: false,
            template: false,
            title: title.to_owned(),
            position: NSCellImagePosition::NoImage,
            tooltip: None,
            label: None,
        }
    }

    fn check_buttons(report: &mut Report, items: &StatusItems, mtm: MainThreadMarker) {
        let probe = StatusItemProbe::new(items, APP, mtm);
        let applied = |slot: usize, button: &NSButton| {
            if probe.apply_chrome(slot, button).is_some() {
                Ok(chrome(button))
            } else {
                Err(format!("no item {slot}"))
            }
        };
        let button = NSButton::new(mtm);
        report.expect(
            "a symbol shows as a template image before the title, with the tooltip and label",
            applied(0, &button).and_then(|shown| {
                equal(
                    &shown,
                    &Chrome {
                        image: true,
                        template: true,
                        title: "3".to_owned(),
                        position: NSCellImagePosition::ImageLeading,
                        tooltip: Some("Unread".to_owned()),
                        label: Some("Unread mail".to_owned()),
                    },
                )
            }),
        );
        report.expect(
            "new chrome replaces every part of the old",
            applied(1, &button).and_then(|shown| equal(&shown, &text_only(APP))),
        );
        report.expect(
            "an unknown symbol shows the app's name",
            applied(1, &NSButton::new(mtm)).and_then(|shown| equal(&shown, &text_only(APP))),
        );
        report.expect(
            "an asset icon shows the app's name until it loads",
            applied(2, &NSButton::new(mtm)).and_then(|shown| equal(&shown, &text_only(APP))),
        );
        let nameless = StatusItemProbe::new(items, "", mtm);
        let button = NSButton::new(mtm);
        report.expect(
            "without an app name a button is never empty",
            if nameless.apply_chrome(1, &button).is_some() {
                equal(&chrome(&button).title, &"Dekto".to_owned())
            } else {
                Err("no item 1".to_owned())
            },
        );
        let symbol_only = StatusItems {
            items: vec![StatusItem {
                icon: Some(symbol("star.fill")),
                title: None,
                tooltip: None,
                label: None,
                menu: Vec::new(),
            }],
        };
        let button = NSButton::new(mtm);
        report.expect(
            "a symbol without a title shows the image alone",
            if StatusItemProbe::new(&symbol_only, APP, mtm)
                .apply_chrome(0, &button)
                .is_some()
            {
                let shown = chrome(&button);
                equal(
                    &(shown.image, shown.title, shown.position),
                    &(true, String::new(), NSCellImagePosition::ImageOnly),
                )
            } else {
                Err("no item 0".to_owned())
            },
        );
    }

    /// An item showing only the bundle icon at `path`.
    fn bundle_item(path: &str, template: bool) -> StatusItem {
        StatusItem {
            icon: Some(StatusIcon::Bundle {
                bundle: path.to_owned(),
                template,
            }),
            title: None,
            tooltip: None,
            label: Some("Sync".to_owned()),
            menu: Vec::new(),
        }
    }

    /// The fixture icon `name`, loaded from dekto-assets' fixtures as the session loads an
    /// app's icons.
    fn fixture(name: &str) -> Result<(String, dekto_assets::DecodedImage), String> {
        let roots = dekto_assets::Roots {
            assets: Some(
                dekto_assets::AssetRoot::new(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../dekto-assets/tests/fixtures"
                ))
                .map_err(|error| error.to_string())?,
            ),
            files: None,
        };
        let image = dekto_assets::load_icon(name, &roots).map_err(|error| error.to_string())?;
        Ok((name.to_owned(), image))
    }

    /// What a button's bundle icon image is, read back from `AppKit`.
    #[derive(Debug, PartialEq)]
    struct Icon {
        points: (f64, f64),
        pixels: (isize, isize),
        template: bool,
        label: Option<String>,
    }

    fn icon(image: &NSImage) -> Result<(Icon, Retained<NSBitmapImageRep>), String> {
        let reps = image.representations();
        let rep = reps.firstObject().ok_or("no representation")?;
        let bitmap = rep
            .downcast::<NSBitmapImageRep>()
            .map_err(|_| "not a bitmap".to_owned())?;
        let size = image.size();
        Ok((
            Icon {
                points: (size.width, size.height),
                pixels: (bitmap.pixelsWide(), bitmap.pixelsHigh()),
                template: image.isTemplate(),
                label: image
                    .accessibilityDescription()
                    .map(|text| text.to_string()),
            },
            bitmap,
        ))
    }

    /// Whether `bitmap`'s pixel at `x`, `y` is `expected`, straight RGBA, within rounding.
    fn pixel(
        bitmap: &NSBitmapImageRep,
        (x, y): (isize, isize),
        expected: [u8; 4],
    ) -> Result<(), String> {
        let colour = bitmap
            .colorAtX_y(x, y)
            .ok_or_else(|| format!("no colour at {x}, {y}"))?;
        let actual = [
            colour.redComponent(),
            colour.greenComponent(),
            colour.blueComponent(),
            colour.alphaComponent(),
        ];
        let close = actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - f64::from(expected) / 255.0).abs() < 0.5 / 255.0);
        if close {
            Ok(())
        } else {
            Err(format!("{x}, {y}: {actual:?} is not {expected:?}"))
        }
    }

    fn check_icons(report: &mut Report, mtm: MainThreadMarker) {
        let items = StatusItems {
            items: vec![
                bundle_item("status-template-36.png", true),
                bundle_item("status-colour-72x36.png", false),
                StatusItem {
                    icon: Some(symbol("star.fill")),
                    ..bundle_item("unused.png", true)
                },
                StatusItem {
                    icon: Some(symbol("dekto.no.such.symbol")),
                    ..bundle_item("unused.png", true)
                },
            ],
        };
        let probe = match (
            fixture("status-template-36.png"),
            fixture("status-colour-72x36.png"),
        ) {
            (Ok(template), Ok(colour)) => {
                StatusItemProbe::with_icons(&items, APP, vec![template, colour], mtm)
            }
            (Err(error), _) | (_, Err(error)) => {
                report.expect("the fixture icons load", Err(error));
                return;
            }
        };
        let shown = |slot: usize| {
            let button = NSButton::new(mtm);
            match probe.apply_chrome(slot, &button) {
                Some(true) => {}
                Some(false) => return Err(format!("item {slot}'s symbol is unknown")),
                None => return Err(format!("no item {slot}")),
            }
            let image = button.image().ok_or("no image")?;
            equal(&button.imagePosition(), &NSCellImagePosition::ImageOnly)?;
            icon(&image)
        };
        report.expect(
            "a 36 px template icon is an 18-point template image of its pixels, 2x sharp",
            shown(0).and_then(|(icon, bitmap)| {
                equal(
                    &icon,
                    &Icon {
                        points: (18.0, 18.0),
                        pixels: (36, 36),
                        template: true,
                        label: Some("Sync".to_owned()),
                    },
                )?;
                pixel(&bitmap, (17, 4), [0, 0, 0, 255])?;
                pixel(&bitmap, (17, 17), [0, 0, 0, 0])
            }),
        );
        report.expect(
            "an icon with template false keeps its colours, as wide as its aspect",
            shown(1).and_then(|(icon, bitmap)| {
                equal(
                    &icon,
                    &Icon {
                        points: (36.0, 18.0),
                        pixels: (72, 36),
                        template: false,
                        label: Some("Sync".to_owned()),
                    },
                )?;
                pixel(&bitmap, (0, 0), [255, 128, 0, 255])?;
                pixel(&bitmap, (71, 35), [0, 64, 255, 255])
            }),
        );
        let button = NSButton::new(mtm);
        report.expect(
            "an unknown symbol is reported and a known one is not",
            equal(
                &(
                    probe.apply_chrome(2, &button),
                    probe.apply_chrome(3, &button),
                ),
                &(Some(true), Some(false)),
            ),
        );
    }

    /// The alert as it is built, and as `AppKit` lays it out, which is when it would move
    /// the first focus or give a button a key of its own. Without a focus of our own it
    /// picks one only then, so the one read before shows that the alert sets it.
    fn check_quit_alert(report: &mut Report, mtm: MainThreadMarker) {
        let alert = alert_probe::quit_alert(APP, mtm);
        let focused = || {
            alert
                .window()
                .initialFirstResponder()
                .and_then(|view| view.downcast::<NSButton>().ok())
                .map(|button| button.title().to_string())
        };
        let built = focused();
        alert.layout();
        report.expect(
            "the keyboard focus of the quit alert starts on Cancel",
            equal(
                &[built.as_deref(), focused().as_deref()],
                &[Some("Cancel"), Some("Cancel")],
            ),
        );
        let keys: Vec<(String, String)> = alert
            .buttons()
            .iter()
            .map(|button| {
                (
                    button.title().to_string(),
                    button.keyEquivalent().to_string(),
                )
            })
            .collect();
        report.expect(
            "Escape is the quit alert's only key and belongs to Cancel",
            equal(
                &keys,
                &vec![
                    ("Cancel".to_owned(), "\u{1b}".to_owned()),
                    ("Quit Anyway".to_owned(), String::new()),
                ],
            ),
        );
    }

    /// Runs every check and returns how many failed.
    pub(super) fn run() -> usize {
        let mut report = Report::default();
        let Some(mtm) = MainThreadMarker::new() else {
            println!("FAIL main thread: not on the main thread");
            return 1;
        };
        // `performActionForItemAtIndex:` sends the action through the shared application.
        let _app = NSApplication::sharedApplication(mtm);
        match declaration() {
            Ok(items) => {
                check_menu(&mut report, &StatusItemProbe::new(&items, APP, mtm), mtm);
                check_buttons(&mut report, &items, mtm);
                check_icons(&mut report, mtm);
            }
            Err(error) => report.expect("the declaration validates", Err(error)),
        }
        check_quit_alert(&mut report, mtm);
        report.failures
    }
}
