//! Every mode's deterministic gates under `cargo test`. Each test runs one mode exactly
//! as its flag does, at the test sizes [`scaled`](crate::frames::scaled) picks, and fails
//! when a gate fails: frame counts, restyles, request and answer counts, work budgets.
//! The CSV rows go to the captured stdout; no test reads a timing.

use crate::bench::Result;
use crate::{
    a11y, drag, existing, focus_groups, layout_events, list_measured, list_scroll, list_windowed,
    menus_pickers, placement, selection, steppers_dates, sticky, sticky_focus, tables, text_input,
    toolbars, window, window_commit, wrap_grid,
};

/// The default run: existing shapes, scroll, hover, the lists and focus siblings.
#[test]
fn default_run() -> Result<()> {
    existing::report_existing_shapes(false, true)
}

#[test]
fn a11y() -> Result<()> {
    a11y::report_accessibility()
}

#[test]
fn modal_only() -> Result<()> {
    text_input::report_modal_input()
}

#[test]
fn multiline_only() -> Result<()> {
    text_input::report_multiline()
}

#[test]
fn list_measured_only() -> Result<()> {
    list_measured::report_measured_lists()
}

/// `DEKTO_PROFILE_MEASURED=<frames>`.
#[test]
fn profile_measured() -> Result<()> {
    list_measured::profile_measured(3)
}

#[test]
fn windowed_only() -> Result<()> {
    list_windowed::report_windowed_lists()
}

/// Runs in debug too: the tree-visit bound counts the root read each logical descent's
/// debug assertion adds (`list_scroll::tree_bound`).
#[test]
fn list_scroll_only() -> Result<()> {
    list_scroll::report_list_scroll()
}

#[test]
fn sticky_only() -> Result<()> {
    sticky::report_sticky_lists()
}

#[test]
fn sticky_focus_only() -> Result<()> {
    sticky_focus::report_sticky_focus()
}

#[test]
fn position_only() -> Result<()> {
    placement::report_position()
}

#[test]
fn popover_only() -> Result<()> {
    placement::report_popovers()
}

#[test]
fn sheet_only() -> Result<()> {
    placement::report_sheets()
}

#[test]
fn outline_only() -> Result<()> {
    placement::report_outlines()
}

#[test]
fn menu_keys_only() -> Result<()> {
    menus_pickers::report_menu_keys(false, false)
}

#[test]
fn menu_typeahead_only() -> Result<()> {
    menus_pickers::report_menu_keys(true, false)
}

#[test]
fn menu_typeahead_text_only() -> Result<()> {
    menus_pickers::report_menu_keys(true, true)
}

#[test]
fn menu_open_only() -> Result<()> {
    menus_pickers::report_menu_open()
}

#[test]
fn menu_mount_only() -> Result<()> {
    menus_pickers::report_menu_mount()
}

#[test]
fn picker_only() -> Result<()> {
    menus_pickers::report_pickers()
}

#[test]
fn stepper_only() -> Result<()> {
    steppers_dates::report_steppers()
}

#[test]
fn date_keys_only() -> Result<()> {
    steppers_dates::report_date_keys()
}

#[test]
fn calendar_keys_only() -> Result<()> {
    steppers_dates::report_calendar_keys()
}

#[test]
fn group_keys_only() -> Result<()> {
    focus_groups::report_group_navigation(false)
}

#[test]
fn group_tab_only() -> Result<()> {
    focus_groups::report_group_navigation(true)
}

#[test]
fn window_drag_only() -> Result<()> {
    window::report_window_drag()
}

#[test]
fn window_commit_only() -> Result<()> {
    window_commit::report_window_commits()
}

#[test]
fn selection_only() -> Result<()> {
    selection::report_selection()
}

#[test]
fn drag_only() -> Result<()> {
    drag::report_drag()
}

#[test]
fn table_only() -> Result<()> {
    tables::report_tables()
}

#[test]
fn wrap_grid_only() -> Result<()> {
    wrap_grid::report_wrap_grid()
}

#[test]
fn toolbar_only() -> Result<()> {
    toolbars::report_toolbars()
}

#[test]
fn layout_events_only() -> Result<()> {
    layout_events::report_layout_events()
}
