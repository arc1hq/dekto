//! Checks the `AppKit` status item code on the main thread, where `AppKit` objects live and
//! no libtest test runs; `tests/platform_status_menu.rs` starts this process and reads its
//! lines (TRAY-1).
//!
//! It builds real, unattached `NSMenu`s and `NSButton`s through the production code
//! (`dekto_gpui::status_probe`), never an `NSStatusItem`, so nothing shows in the menu
//! bar. It checks each menu against the model's rows (titles, checkmarks, enabled
//! states, tags and nesting), chooses every row with `performActionForItemAtIndex:` and
//! reads what the menu target offered, overfills the selection queue, and reads back the
//! image, title, image position, tooltip and accessibility label a button shows.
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
    use dekto_gpui::headless::{StatusRow, StatusTag};
    use dekto_gpui::status_probe::{SELECTION_QUEUE, StatusItemProbe};
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{
        NSAccessibility as _, NSApplication, NSButton, NSCellImagePosition, NSControlStateValueOn,
        NSMenu,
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
            if probe.apply_chrome(slot, button) {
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
            if nameless.apply_chrome(1, &button) {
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
            if StatusItemProbe::new(&symbol_only, APP, mtm).apply_chrome(0, &button) {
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
            }
            Err(error) => report.expect("the declaration validates", Err(error)),
        }
        report.failures
    }
}
