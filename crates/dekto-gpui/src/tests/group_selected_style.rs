//! Protocol v49: `selected_style` on a focus group's selected cell applies natively
//! while the group holds focus in the active window, with no batch from JS.
use crate::selection_colors::{SelectionColors, TestReader};
use crate::tests::support::{TestWindow, test_window_harness};
use crate::tests::{fixtures::append, id, points};
use dekto_core::{
    Accessibility, AccessibilityState, Batch, Color, FocusGroup, FocusGroupActivation,
    FocusGroupOrientation, Kind, Modifiers, Op, Patch, Props, PropsPatch, Style,
};
use gpui::{Hsla, TestAppContext};
use std::{error::Error, rc::Rc};

type TestResult = Result<(), Box<dyn Error>>;

const GROUP: u64 = 65_536;
const CELL: u64 = 65_540;
const OUTSIDE: u64 = 65_550;
const LIST: u64 = 65_560;
const ROW: u64 = 65_561;
const INNER_GROUP: u64 = 65_562;
const INNER_CELL: u64 = 65_563;

const GREY: Color = Color {
    r: 220,
    g: 220,
    b: 220,
    a: 255,
};
const ACCENT: Color = Color {
    r: 41,
    g: 98,
    b: 217,
    a: 255,
};

fn create(value: u64, props: Props) -> Op {
    Op::Create {
        id: id(value),
        kind: Kind::View(props),
    }
}

fn grid() -> Props {
    Props {
        focus_group: Some(
            FocusGroup::new(
                FocusGroupOrientation::Both,
                false,
                FocusGroupActivation::Automatic,
            )
            .with_columns(3)
            .expect("three columns"),
        ),
        ..Props::default()
    }
}

fn accessibility(selected: bool) -> Accessibility {
    Accessibility {
        state: AccessibilityState {
            selected: selected.then_some(true),
            ..AccessibilityState::default()
        },
        ..Accessibility::default()
    }
}

/// A 10 × 10 grey cell whose overlay is an accent fill, as the calendar declares it.
fn cell(selected: bool) -> Props {
    Props {
        focusable: true.into(),
        press: true,
        accessibility: Some(Box::new(accessibility(selected))),
        style: Style {
            width: Some(points(10.0)),
            height: Some(points(10.0)),
            background: Some(GREY.into()),
            ..Style::default()
        }
        .into(),
        view: dekto_core::ViewDeclarations {
            selected_style: Style {
                background: Some(ACCENT.into()),
                ..Style::default()
            }
            .into(),
            ..dekto_core::ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

struct Harness {
    base: TestWindow,
}

test_window_harness!(Harness);

impl Harness {
    fn new() -> Self {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(TestReader(Rc::new(|_, _| SelectionColors::FALLBACK)));
        });
        Self {
            base: TestWindow::open_scaled(&mut app, 1.0),
        }
    }

    /// Three cells, the middle one selected, and a focusable node outside the group.
    fn calendar() -> Result<Self, Box<dyn Error>> {
        let mut harness = Self::new();
        harness.commit(vec![
            create(GROUP, grid()),
            append(0, GROUP),
            create(CELL, cell(false)),
            append(GROUP, CELL),
            create(CELL + 1, cell(true)),
            append(GROUP, CELL + 1),
            create(CELL + 2, cell(false)),
            append(GROUP, CELL + 2),
            create(
                OUTSIDE,
                Props {
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(0, OUTSIDE),
        ])?;
        harness.update(|renderer, tree| {
            renderer.window_active(tree, true);
            renderer.set_surface_focused(true);
        });
        Ok(harness)
    }

    fn focus(&mut self, node: u64) {
        self.update(|renderer, tree| renderer.change_focus(tree, Some(id(node)), false));
    }

    fn active(&mut self, node: u64) -> bool {
        self.read(|surface| {
            surface
                .renderer
                .interaction
                .selection_styles
                .active
                .contains(&id(node))
        })
    }

    fn quads(&mut self, color: Color) -> usize {
        let color: Hsla = crate::style::color(color);
        self.cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(color))
                .count()
        })
    }
}

#[test]
fn selected_cell_is_accent_only_while_its_group_holds_focus_in_the_active_window() -> TestResult {
    let mut harness = Harness::calendar()?;
    // Focus elsewhere: the grey (unemphasized) form, as in the overlay.
    harness.focus(OUTSIDE);
    assert!(!harness.active(CELL + 1));
    assert_eq!(harness.quads(ACCENT), 0);
    assert_eq!(harness.quads(GREY), 3);

    // Focus on a sibling cell is focus in the group: the selected cell goes accent.
    harness.focus(CELL);
    assert!(harness.active(CELL + 1));
    assert!(
        !harness.active(CELL),
        "an unselected cell never takes the overlay"
    );
    assert_eq!(harness.quads(ACCENT), 1);
    assert_eq!(harness.quads(GREY), 2);

    // A native arrow moves focus inside the group; emphasis stays, still no batch.
    harness.update(|renderer, tree| {
        renderer.key(tree, "right", Modifiers::default(), true, false);
    });
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.focus.target),
        Some(id(CELL + 1))
    );
    assert!(harness.active(CELL + 1));

    // Deactivation and reactivation flip it with no batch in between.
    harness.update(|renderer, tree| renderer.window_active(tree, false));
    assert!(!harness.active(CELL + 1));
    assert_eq!(harness.quads(ACCENT), 0);
    harness.update(|renderer, tree| renderer.window_active(tree, true));
    assert!(harness.active(CELL + 1));
    assert_eq!(harness.quads(ACCENT), 1);

    // The surface losing GPUI focus counts as losing focus too.
    harness.cx.update(gpui::Window::blur);
    harness.update(|_, _| {});
    assert!(!harness.active(CELL + 1));
    let handle = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).focus_handle.clone());
    harness.cx.update(|window, cx| window.focus(&handle, cx));
    harness.update(|_, _| {});
    assert!(harness.active(CELL + 1));

    // Blur out of the group.
    harness.focus(OUTSIDE);
    assert!(!harness.active(CELL + 1));
    assert_eq!(harness.quads(ACCENT), 0);
    Ok(())
}

#[test]
fn the_overlay_follows_the_declared_selected_state_and_its_removal() -> TestResult {
    let mut harness = Harness::calendar()?;
    harness.focus(CELL);
    assert!(harness.active(CELL + 1));
    let patch = |node: u64, selected: bool| Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(accessibility(selected)))),
            ..PropsPatch::default()
        },
    };
    harness.commit(vec![patch(CELL + 1, false), patch(CELL + 2, true)])?;
    assert!(!harness.active(CELL + 1));
    assert!(harness.active(CELL + 2));
    assert_eq!(harness.quads(ACCENT), 1);

    // Dropping the group declaration releases its cells.
    harness.commit(vec![Op::Patch {
        id: id(GROUP),
        props: PropsPatch {
            view: dekto_core::ViewPatch {
                focus_group: Patch::Reset,
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert!(!harness.active(CELL + 2));
    assert_eq!(harness.quads(ACCENT), 0);
    harness.commit(vec![Op::Patch {
        id: id(GROUP),
        props: PropsPatch {
            view: dekto_core::ViewPatch {
                focus_group: Patch::Set(grid().focus_group.ok_or("grid")?),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert!(harness.active(CELL + 2));
    Ok(())
}

#[test]
fn tab_onto_a_declared_entry_keeps_the_accent_on_the_selected_cell() -> TestResult {
    // v52: the grid enters on its third cell while the second keeps `selected`, as a
    // paged calendar's value does.
    let mut harness = Harness::calendar()?;
    harness.commit(vec![Op::Patch {
        id: id(GROUP),
        props: PropsPatch {
            view: dekto_core::ViewPatch {
                focus_entry: Patch::Set(2),
                ..dekto_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    harness.focus(OUTSIDE);
    assert_eq!(harness.quads(ACCENT), 0);
    let target = |harness: &mut Harness| {
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.focus.target)
    };
    for reverse in [true, false] {
        harness.update(|renderer, tree| {
            let modifiers = Modifiers {
                shift: reverse,
                ..Modifiers::default()
            };
            renderer.key(tree, "tab", modifiers, true, false);
            renderer.key(tree, "tab", modifiers, false, false);
        });
        assert_eq!(target(&mut harness), Some(id(CELL + 2)));
        assert!(harness.active(CELL + 1));
        assert!(!harness.active(CELL + 2));
        assert_eq!(harness.quads(ACCENT), 1);
        harness.focus(OUTSIDE);
        assert_eq!(harness.quads(ACCENT), 0);
    }
    // Setting and resetting the entry while the group holds focus re-owns its cells
    // (the shared focus-group change bit) and keeps the accent and the layout.
    harness.focus(CELL);
    for entry in [Patch::Set(0), Patch::Reset, Patch::Set(2)] {
        harness.commit(vec![Op::Patch {
            id: id(GROUP),
            props: PropsPatch {
                view: dekto_core::ViewPatch {
                    focus_entry: entry,
                    ..dekto_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        }])?;
        let layout_dirty = harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.layout_dirty());
        assert!(!layout_dirty);
        assert_eq!(target(&mut harness), Some(id(CELL)));
        assert!(harness.active(CELL + 1));
        assert_eq!(harness.quads(ACCENT), 1);
    }
    Ok(())
}

#[test]
fn a_group_cell_inside_a_list_row_is_owned_by_the_nearer_group() -> TestResult {
    let mut harness = Harness::new();
    let list = dekto_core::ListConfig {
        outline: false,
        axis: dekto_core::ListAxis::Vertical,
        windowed: false,
        reorder: false,
        selection: Some(dekto_core::SelectionConfig {
            mode: dekto_core::SelectionMode::Single,
            allow_empty: true,
            highlight: dekto_core::SelectionHighlight::None,
        }),
        extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(20.0)?),
        overscan: None,
        row_metadata: dekto_core::ListMetadata::default(),
        stick_to_end: false,
    };
    harness.commit(vec![
        create(
            LIST,
            Props {
                list: Some(Box::new(list)),
                focusable: true.into(),
                style: Style {
                    width: Some(points(100.0)),
                    height: Some(points(100.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
        // The row's own overlay shows the list owns it: same overlay, no group between.
        create(
            ROW,
            Props {
                view: cell(false).view,
                ..Props::default()
            },
        ),
        append(LIST, ROW),
        create(INNER_GROUP, grid()),
        append(ROW, INNER_GROUP),
        create(INNER_CELL, cell(false)),
        append(INNER_GROUP, INNER_CELL),
        Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
            id(LIST),
            1,
            1,
            vec![dekto_core::ListRun { start: 0, count: 1 }].into(),
            vec![dekto_core::ListSplice {
                at: 0,
                remove: 0,
                insert: 1,
            }]
            .into(),
        )?)),
    ])?;
    harness.update(|renderer, tree| {
        renderer.window_active(tree, true);
        renderer.set_surface_focused(true);
        renderer.change_focus(tree, Some(id(LIST)), false);
        renderer.replace_selection(
            tree,
            id(LIST),
            vec![dekto_core::SelectionRange { start: 0, count: 1 }],
            None,
            None,
        );
    });
    assert!(
        harness.active(ROW),
        "the list row is selected and emphasized"
    );
    // The overlay's nearest row is the unselected group cell, so it stays off.
    assert!(!harness.active(INNER_CELL));
    Ok(())
}

#[test]
fn a_tree_that_never_declares_the_overlay_builds_no_table() -> TestResult {
    let mut harness = Harness::new();
    let mut plain = cell(true);
    plain.view = dekto_core::ViewDeclarations::default().into();
    harness.commit(vec![
        create(GROUP, grid()),
        append(0, GROUP),
        create(CELL, plain),
        append(GROUP, CELL),
    ])?;
    harness.focus(CELL);
    let (declared, rows) = harness.base.cx.update(|_, cx| {
        let styles = &harness
            .base
            .entity
            .read(cx)
            .renderer
            .interaction
            .selection_styles;
        (styles.declared, styles.rows.len())
    });
    assert!(!declared);
    assert_eq!(rows, 0);
    Ok(())
}

const WHITE: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

const INK: Color = Color {
    r: 34,
    g: 34,
    b: 34,
    a: 255,
};

/// The calendar's real cell shape: a pressable Text that is itself the row, with a
/// grey fill and ink, whose overlay sets both the fill and the text colour.
fn text_cell(selected: bool) -> Props {
    Props {
        focusable: true.into(),
        press: true,
        accessibility: Some(Box::new(accessibility(selected))),
        style: Style {
            background: Some(GREY.into()),
            color: Some(INK.into()),
            ..Style::default()
        }
        .into(),
        view: dekto_core::ViewDeclarations {
            selected_style: Style {
                background: Some(ACCENT.into()),
                color: Some(WHITE.into()),
                ..Style::default()
            }
            .into(),
            ..dekto_core::ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

#[test]
fn a_text_cell_flips_its_text_colour_and_fill_with_emphasis() -> TestResult {
    let mut harness = Harness::new();
    let text = |value: u64, props: Props| Op::Create {
        id: id(value),
        kind: Kind::Text(props),
    };
    harness.commit(vec![
        create(GROUP, grid()),
        append(0, GROUP),
        text(CELL, text_cell(false)),
        append(GROUP, CELL),
        text(CELL + 1, text_cell(true)),
        append(GROUP, CELL + 1),
        Op::Create {
            id: id(CELL + 3),
            kind: Kind::Raw("16".into()),
        },
        append(CELL, CELL + 3),
        Op::Create {
            id: id(CELL + 4),
            kind: Kind::Raw("17".into()),
        },
        append(CELL + 1, CELL + 4),
        create(
            OUTSIDE,
            Props {
                focusable: true.into(),
                ..Props::default()
            },
        ),
        append(0, OUTSIDE),
    ])?;
    harness.update(|renderer, tree| {
        renderer.window_active(tree, true);
        renderer.set_surface_focused(true);
    });
    let ink = |harness: &mut Harness| {
        harness.base.cx.update(|_, cx| {
            let surface = harness.base.entity.read(cx);
            let paragraph = crate::paragraph::styled(
                surface.tree(cx).get(id(CELL + 1)).expect("test paragraph"),
                &crate::fonts::SessionFonts::default(),
                crate::selection_colors::TextInks::LIGHT.label,
                &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
                |node| surface.renderer.interaction.activity(node),
            );
            paragraph.runs.first().map(|run| run.color)
        })
    };
    harness.focus(CELL);
    assert_eq!(ink(&mut harness), Some(crate::style::color(WHITE)));
    assert_eq!(harness.quads(ACCENT), 1);
    harness.update(|renderer, tree| renderer.window_active(tree, false));
    assert_eq!(ink(&mut harness), Some(crate::style::color(INK)));
    assert_eq!(harness.quads(ACCENT), 0);
    assert_eq!(harness.quads(GREY), 2);
    harness.update(|renderer, tree| renderer.window_active(tree, true));
    assert_eq!(ink(&mut harness), Some(crate::style::color(WHITE)));
    harness.focus(OUTSIDE);
    assert_eq!(ink(&mut harness), Some(crate::style::color(INK)));
    assert_eq!(harness.quads(ACCENT), 0);
    Ok(())
}

#[test]
fn a_group_cell_change_keeps_an_unrelated_lists_stamp() -> TestResult {
    let mut harness = Harness::calendar()?;
    let list = dekto_core::ListConfig {
        outline: false,
        axis: dekto_core::ListAxis::Vertical,
        windowed: false,
        reorder: false,
        selection: Some(dekto_core::SelectionConfig {
            mode: dekto_core::SelectionMode::Single,
            allow_empty: true,
            highlight: dekto_core::SelectionHighlight::None,
        }),
        extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(20.0)?),
        overscan: None,
        row_metadata: dekto_core::ListMetadata::default(),
        stick_to_end: false,
    };
    harness.commit(vec![
        create(
            LIST,
            Props {
                list: Some(Box::new(list)),
                focusable: true.into(),
                style: Style {
                    width: Some(points(100.0)),
                    height: Some(points(100.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
        create(
            ROW,
            Props {
                view: cell(false).view,
                ..Props::default()
            },
        ),
        append(LIST, ROW),
        Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
            id(LIST),
            1,
            1,
            vec![dekto_core::ListRun { start: 0, count: 1 }].into(),
            vec![dekto_core::ListSplice {
                at: 0,
                remove: 0,
                insert: 1,
            }]
            .into(),
        )?)),
    ])?;
    harness.focus(CELL);
    let stamped = |harness: &mut Harness, owner: super::RowOwner| {
        harness.base.cx.update(|_, cx| {
            harness
                .base
                .entity
                .read(cx)
                .renderer
                .interaction
                .selection_styles
                .observed
                .contains_key(&owner)
        })
    };
    assert!(stamped(&mut harness, super::RowOwner::List(id(LIST))));
    // Moving the group's selection rebuilds only the group's rows: applied straight
    // to the renderer and read before any frame's sync could restamp.
    let patch = |node: u64, selected: bool| Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(accessibility(selected)))),
            ..PropsPatch::default()
        },
    };
    let mut kept = None;
    harness.update(|renderer, tree| {
        let changes = tree
            .apply(Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops: vec![patch(CELL + 1, false), patch(CELL + 2, true)],
            })
            .expect("valid patch");
        renderer.apply(tree, &changes);
        let observed = &renderer.interaction.selection_styles.observed;
        kept = Some((
            observed.contains_key(&super::RowOwner::List(id(LIST))),
            observed.contains_key(&super::RowOwner::Group(id(GROUP))),
        ));
    });
    assert_eq!(kept, Some((true, false)));
    harness.update(|_, _| {});
    assert!(harness.active(CELL + 2));
    Ok(())
}
