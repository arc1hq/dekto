//! What moves a list, and whether it follows its end after that: every reveal, key and
//! request, each through the place in the renderer that carries it out.
use super::*;
use crate::retained::a11y::{AccessibilityAction, ActionTarget};
use dekto_core::{SelectionConfig, SelectionHighlight, SelectionMode};

impl Feed {
    /// Asserts whether the list follows its end, by its flag and by what rows that come do.
    #[track_caller]
    fn assert_follows(&mut self, follows: bool, context: &str) {
        let reading = self.reading;
        assert_eq!(self.end().1, follows, "{reading:?}: {context}");
        let read = self.read_row();
        self.push(&[100.0]);
        if follows {
            self.assert_at_end(context);
        } else {
            assert_eq!(self.read_row(), read, "{reading:?}: {context}");
        }
    }

    fn node(&self, row: usize) -> u64 {
        self.rows[row].node.expect("a mounted row")
    }
}

#[gpui::test]
fn a_focus_reveal_lets_go_towards_the_start_and_takes_hold_at_the_end(app: &mut TestAppContext) {
    for reading in mounted_readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        // In view already, it moves nothing.
        let last = feed.node(29);
        feed.window.commit(vec![focus(last, true)]).unwrap();
        feed.assert_follows(true, "its last row");

        // A reveal goes by the extents the list knows, and its last row has been measured.
        let (far, last) = (feed.node(3), feed.node(feed.rows.len() - 1));
        feed.window.commit(vec![focus(far, true)]).unwrap();
        feed.settle();
        assert!(feed.painted(3).is_some(), "{reading:?}: the row shows");
        assert_eq!(feed.end(), (false, false), "{reading:?}");
        feed.window.commit(vec![focus(last, true)]).unwrap();
        feed.settle();
        feed.assert_follows(true, "its last row again");

        feed.window.commit(vec![focus(far, true)]).unwrap();
        feed.settle();
        feed.assert_follows(false, "a row far above");

        // That added a row, which nothing has measured. Taken to be taller than the
        // viewport, it is revealed by its start.
        let last = feed.node(feed.rows.len() - 1);
        feed.window.commit(vec![focus(last, true)]).unwrap();
        feed.settle();
        let fits = reading.estimate.is_none_or(|estimate| estimate < VIEWPORT);
        assert_eq!(feed.end().1, fits, "{reading:?}: a row not measured yet");
    }
}

#[gpui::test]
fn the_keys_of_a_selectable_list_do_both(app: &mut TestAppContext) {
    let windowed = readings().filter(|reading| reading.windowed);
    for reading in windowed {
        let mut feed = Feed::closed(app, reading);
        feed.tune = |config| {
            config.selection = Some(SelectionConfig {
                mode: SelectionMode::Single,
                allow_empty: true,
                highlight: SelectionHighlight::None,
            });
        };
        feed.open(&[100.0; 30], true, vec![focus(LIST, true)]);
        feed.settle();
        feed.assert_follows(true, "nothing pressed");
        for (key, follows) in [
            ("home", false),
            ("end", true),
            ("pageup", false),
            // With what `assert_follows` added, two pages are not enough.
            ("pagedown", false),
            ("pagedown", true),
        ] {
            feed.window.key(key);
            feed.settle();
            feed.assert_follows(follows, key);
            feed.settle();
        }
        // The cursor starts at the first row and is revealed there.
        feed.window.key("down");
        feed.settle();
        assert!(feed.offset() < 1.0, "{reading:?}: {}", feed.offset());
        feed.assert_follows(false, "the cursor far above");
    }
}

#[gpui::test]
fn assistive_technology_lets_go_by_showing_a_row_that_js_has_not_mounted(app: &mut TestAppContext) {
    for reading in readings().filter(|reading| reading.windowed) {
        let mut feed = Feed::new(app, reading, &[100.0; 60]);
        feed.settle();
        let weak = feed.window.entity.downgrade();
        feed.window.cx.update(|window, cx| {
            crate::application::accessibility_request(
                &weak,
                ActionTarget::placeholder(id(LIST), 2),
                gpui::accesskit::Action::ScrollIntoView,
                None,
                window,
                cx,
            );
        });
        feed.settle();
        assert!(feed.painted(2).is_some(), "{reading:?}: the row shows");
        feed.assert_follows(false, "a placeholder far above");

        let last = feed.node(feed.mounted.end - 1);
        feed.window.act(last, AccessibilityAction::ScrollIntoView);
        feed.settle();
    }
}

#[gpui::test]
fn tabbing_to_a_row_that_js_has_not_mounted_lets_go(app: &mut TestAppContext) {
    for reading in readings().filter(|reading| reading.windowed) {
        let mut feed = Feed::closed(app, reading);
        let ops = {
            feed.open(&[], true, Vec::new());
            feed.splice(0, 0, &[100.0; 30], 28..30)
        };
        feed.window.commit(ops).unwrap();
        let first = feed.node(28);
        feed.window.commit(vec![focus(first, true)]).unwrap();
        assert_eq!(feed.end(), (true, true), "{reading:?}: it is in view");
        // The row above is a placeholder. Taken to be 10 points, it is in view already, and
        // it lets go once it turns out to be longer.
        feed.window.key_with(
            "tab",
            gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        let in_view = reading.estimate == Some(10.0);
        assert_eq!(feed.end().1, in_view, "{reading:?}: while JS is blocked");
        feed.settle();
        assert_eq!(
            feed.window.focus_target(),
            feed.rows[27].node.map(id),
            "{reading:?}"
        );
        feed.assert_follows(false, "the row above");
    }
}

#[gpui::test]
fn a_drag_held_at_the_viewports_edge_does_both(app: &mut TestAppContext) {
    for reading in mounted_readings() {
        let mut feed = Feed::closed(app, reading);
        feed.tune = |config| config.reorder = true;
        feed.open(&[100.0; 30], true, Vec::new());
        feed.settle();
        let viewport = feed.window.bounds(LIST).unwrap();
        let at = |y: f32| viewport.origin + point(px(50.0), px(y));
        feed.window.press(at(200.0));
        feed.window.drag(at(120.0));
        feed.window.drag(at(5.0));
        for _ in 0..20 {
            feed.window.step(16);
        }
        assert!(!feed.end().1, "{reading:?}: up");
        feed.window.drag(at(245.0));
        for _ in 0..200 {
            feed.window.step(16);
        }
        assert_eq!(feed.end(), (true, true), "{reading:?}: down");
        feed.window.release(at(245.0));
    }
}

#[gpui::test]
fn a_request_decides_by_where_it_lands(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        // Each step adds one row.
        let last = to_row(feed.rows.len() + 5);
        for (context, request, follows) in [
            ("an offset", to_offset(400.0), false),
            ("its end", to_end(), true),
            ("a row", to_row(4), false),
            ("an offset past its end", to_offset(1.0e9), true),
            ("its end, where it is", to_end(), true),
            ("its start", to_offset(0.0), false),
            ("its last row", last, true),
        ] {
            feed.window.commit(vec![request]).unwrap();
            feed.settle();
            feed.assert_follows(follows, context);
            feed.settle();
        }

        // Put on its end by a clamp, it does not follow until it is asked to.
        feed.wheel(100.0);
        feed.pop(2);
        feed.settle();
        assert_eq!(feed.end(), (true, false), "{reading:?}");
        feed.window.commit(vec![to_end()]).unwrap();
        feed.assert_follows(true, "asked for its end where it is");
    }
}

/// The request is older than the rows that come while it settles.
#[gpui::test]
fn a_row_that_a_request_holds_wins_over_the_end(app: &mut TestAppContext) {
    for reading in MEASURED {
        let mut feed = Feed::closed(app, reading);
        // As `initialScrollIndex` asks, in the batch that creates the list.
        feed.open(&[100.0; 60], true, vec![to_row(20)]);
        feed.settle();
        assert_eq!(feed.painted(20), Some((0.0, 100.0)), "{reading:?}");
        feed.assert_follows(false, "opened at row 20");
    }
}

/// With rows taken to be far shorter than they are, the request first lands on the end there
/// seems to be. The rows it then measures put the real end further down.
#[gpui::test]
fn a_row_just_above_the_end_is_not_mistaken_for_it(app: &mut TestAppContext) {
    for reading in MEASURED {
        let mut feed = Feed::new(app, reading, &[100.0; 60]);
        feed.window.commit(vec![to_offset(0.0)]).unwrap();
        feed.settle();
        assert_eq!(feed.end(), (false, false), "{reading:?}: at its start");
        feed.window.commit(vec![to_row(56)]).unwrap();
        feed.settle();
        assert_eq!(feed.painted(56), Some((0.0, 100.0)), "{reading:?}");
        feed.assert_follows(false, "a row four above the end");
    }
}
