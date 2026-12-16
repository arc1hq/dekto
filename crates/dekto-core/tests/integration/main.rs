//! dekto-core's integration tests: one module per area, all in one test binary so cargo
//! links it once.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]

mod support;

mod accessibility;

mod accessibility_value;

mod activity_indicator;

mod chevron;

mod civil;

mod combobox;

mod context_menu;

mod contract;

mod controlled_input;

mod drag_drop;

mod files;

mod focus_entry;

mod focus_group;

mod focus_group_columns;

mod focus_requests;

mod focus_ring;

mod host_api_policy;

mod image;

mod inactive_style;

mod input_debug;

mod layer;

mod layout_interests;

mod list_metadata;

mod list_scroll;

mod list_selection;

mod menu_bar;

mod numeric_json;

mod outline;

mod position;

mod reconciler;

mod searchbox;

mod secure_input;

mod selectable;

mod slider;

mod slider_snapping;

mod split;

mod split_state;

mod status_items;

mod stepper;

mod text_input;

mod text_line_limit;

mod toolbar;

mod tooltip;

mod transitions;

mod window_drag;

mod windowed_list;

mod windows;
