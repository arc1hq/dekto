//! Release CPU benchmark of the retained renderer over deterministic headless shapes:
//! `cargo run --release -p dekto-gpui --features test-support --example render_timing`,
//! optionally followed by one mode flag. Rows are CSV on stdout, one header row per
//! table. Each module's header states what its mode times and which gates fail the run.
//!
//! - no flag: [`existing`] shapes (mount, paint-only, text and unchanged frames), then
//!   scroll, hover and focus frames and the [`lists`] shapes. `--existing-only` skips the
//!   lists; `--platform-text` runs only the `app` shape with platform text.
//! - `--focus-only`, `--list-only`: those parts of the default run alone.
//! - `--a11y`: [`a11y`] snapshot build and publication.
//! - `--modal-only`, `--multiline-only`: [`text_input`].
//! - `--list-measured-only` (and `DEKTO_PROFILE_MEASURED=<frames>`): [`list_measured`].
//! - `--windowed-only`: [`list_windowed`].
//! - `--list-scroll-only`: [`list_scroll`].
//! - `--sticky-only`, `--sticky-extra-row`: [`sticky`]; `--sticky-focus-only`:
//!   [`sticky_focus`].
//! - `--position-only`, `--popover-only`, `--sheet-only`, `--outline-only`: [`placement`].
//! - `--menu-keys-only`, `--menu-typeahead-only`, `--menu-typeahead-text-only`,
//!   `--menu-open-only`, `--menu-mount-only`, `--picker-only`: [`menus_pickers`].
//! - `--stepper-only`, `--date-keys-only`, `--calendar-keys-only`: [`steppers_dates`].
//! - `--group-keys-only`, `--group-tab-only`: [`focus_groups`].
//! - `--window-drag-only`: [`window`].
//! - `--window-commit-only`: [`window_commit`].
//! - `--selection-only`: [`selection`]; `--drag-only`: [`drag`].
//! - `--table-only`: [`tables`].
//! - `--wrap-grid-only`: [`wrap_grid`].
//! - `--toolbar-only`: [`toolbars`].
//! - `--layout-events-only`: [`layout_events`].
//!
//! [`frames`] states what one timed frame covers; [`bench`] holds the statistics that
//! `tooltip_timing` shares. Timing is observational: no mode asserts a duration.
//!
//! `cargo test` runs every mode's gates ([`tests`]) at the smaller sizes that
//! [`frames::scaled`] gives the test build; the benchmark binary keeps its sizes.

mod a11y;
mod bench;
mod drag;
mod existing;
mod focus_groups;
mod frames;
mod layout_events;
mod list_measured;
mod list_scroll;
mod list_windowed;
mod lists;
mod menus_pickers;
mod placement;
mod selection;
mod steppers_dates;
mod sticky;
mod sticky_focus;
mod tables;
mod text_input;
mod toolbars;
mod window;
mod window_commit;
mod wrap_grid;

#[cfg(test)]
mod tests;

use crate::bench::Result;

fn main() -> Result<()> {
    if std::env::args().any(|argument| argument == "--drag-only") {
        return drag::report_drag();
    }
    if std::env::args().any(|argument| argument == "--selection-only") {
        return selection::report_selection();
    }
    if std::env::args().any(|argument| argument == "--group-keys-only") {
        return focus_groups::report_group_navigation(false);
    }
    if std::env::args().any(|argument| argument == "--group-tab-only") {
        return focus_groups::report_group_navigation(true);
    }
    if std::env::args().any(|argument| argument == "--list-scroll-only") {
        return list_scroll::report_list_scroll();
    }
    if std::env::args().any(|argument| argument == "--table-only") {
        return tables::report_tables();
    }
    if std::env::args().any(|argument| argument == "--wrap-grid-only") {
        return wrap_grid::report_wrap_grid();
    }
    if std::env::args().any(|argument| argument == "--toolbar-only") {
        return toolbars::report_toolbars();
    }
    if std::env::args().any(|argument| argument == "--layout-events-only") {
        return layout_events::report_layout_events();
    }
    if std::env::args().any(|argument| argument == "--stepper-only") {
        return steppers_dates::report_steppers();
    }
    if std::env::args().any(|argument| argument == "--date-keys-only") {
        return steppers_dates::report_date_keys();
    }
    if std::env::args().any(|argument| argument == "--calendar-keys-only") {
        return steppers_dates::report_calendar_keys();
    }
    if std::env::args().any(|argument| argument == "--window-commit-only") {
        return window_commit::report_window_commits();
    }
    if std::env::args().any(|argument| argument == "--window-drag-only") {
        return window::report_window_drag();
    }
    run_existing_shapes()
}

fn run_existing_shapes() -> Result<()> {
    if std::env::args().any(|argument| argument == "--sticky-focus-only") {
        return sticky_focus::report_sticky_focus();
    }
    if std::env::args()
        .any(|argument| matches!(argument.as_str(), "--sticky-only" | "--sticky-extra-row"))
    {
        return sticky::report_sticky_lists();
    }
    if placement_benchmark_requested() {
        return report_placement_benchmarks();
    }
    if std::env::args().any(|argument| argument == "--multiline-only") {
        return text_input::report_multiline();
    }
    if std::env::args().any(|argument| argument == "--modal-only") {
        return text_input::report_modal_input();
    }
    if std::env::args().any(|argument| argument == "--a11y") {
        return a11y::report_accessibility();
    }
    if let Ok(frames) = std::env::var("DEKTO_PROFILE_MEASURED") {
        return list_measured::profile_measured(frames.parse()?);
    }
    if std::env::args().any(|argument| argument == "--list-measured-only") {
        return list_measured::report_measured_lists();
    }
    if std::env::args().any(|argument| argument == "--windowed-only") {
        return list_windowed::report_windowed_lists();
    }
    if std::env::args().any(|argument| argument == "--list-only") {
        return lists::report_lists();
    }
    if std::env::args().any(|argument| argument == "--focus-only") {
        return existing::report_focus();
    }
    existing::report_existing_shapes(
        std::env::args().any(|argument| argument == "--platform-text"),
        !std::env::args().any(|argument| argument == "--existing-only"),
    )
}

fn report_placement_benchmarks() -> Result<()> {
    if std::env::args().any(|argument| argument == "--popover-only") {
        placement::report_popovers()
    } else if std::env::args().any(|argument| argument == "--outline-only") {
        placement::report_outlines()
    } else if std::env::args().any(|argument| argument == "--sheet-only") {
        placement::report_sheets()
    } else if std::env::args().any(|argument| argument == "--menu-keys-only") {
        menus_pickers::report_menu_keys(false, false)
    } else if std::env::args().any(|argument| argument == "--menu-typeahead-only") {
        menus_pickers::report_menu_keys(true, false)
    } else if std::env::args().any(|argument| argument == "--menu-typeahead-text-only") {
        menus_pickers::report_menu_keys(true, true)
    } else if std::env::args().any(|argument| argument == "--picker-only") {
        menus_pickers::report_pickers()
    } else if std::env::args().any(|argument| argument == "--menu-mount-only") {
        menus_pickers::report_menu_mount()
    } else if std::env::args().any(|argument| argument == "--menu-open-only") {
        menus_pickers::report_menu_open()
    } else {
        placement::report_position()
    }
}

/// Whether a flag selects one of the placement, menu or picker modes.
fn placement_benchmark_requested() -> bool {
    std::env::args().any(|argument| {
        matches!(
            argument.as_str(),
            "--position-only"
                | "--popover-only"
                | "--outline-only"
                | "--sheet-only"
                | "--menu-keys-only"
                | "--menu-typeahead-only"
                | "--menu-typeahead-text-only"
                | "--menu-open-only"
                | "--menu-mount-only"
                | "--picker-only"
        )
    })
}
