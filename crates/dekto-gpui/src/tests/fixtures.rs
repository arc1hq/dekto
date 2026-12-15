//! Trees shared by the behaviour tests and the differential oracle. Each fixture is a
//! sequence of batches applied in order; every node is attached under root `0`.
use super::*;

pub(crate) fn view(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(props),
    }
}

pub(super) fn text(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Text(props),
    }
}

pub(super) fn raw(node: u64, content: &str) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Raw(content.into()),
    }
}

pub(crate) fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

/// A `secure` `TextInput` that holds `text`, with the placeholder "Paste it here".
pub(crate) fn secure_input(text: &str, props: Props) -> Kind {
    Kind::TextInput(Box::new(dekto_core::TextInputProps {
        props,
        default_value: text.into(),
        placeholder: "Paste it here".into(),
        secure: true,
        ..dekto_core::TextInputProps::default()
    }))
}

pub(super) fn sized(width: f64, height: f64) -> Style {
    Style {
        width: Some(points(width)),
        height: Some(points(height)),
        ..Default::default()
    }
}

pub(super) fn pressable(style: Style) -> Props {
    Props {
        press: true,
        style: style.into(),
        ..Default::default()
    }
}

pub(super) fn styled(style: Style) -> Props {
    Props {
        style: style.into(),
        ..Default::default()
    }
}

pub(crate) fn number(value: f64) -> NonNegative {
    NonNegative::new(value).expect("fixture number")
}

/// A patch of `node`'s props.
pub(crate) fn patch(node: u64, props: dekto_core::PropsPatch) -> Op {
    Op::Patch {
        id: id(node),
        props,
    }
}

/// The ops of a batch that only patches `node`'s props.
pub(crate) fn one_patch(node: u64, props: dekto_core::PropsPatch) -> Vec<Op> {
    vec![patch(node, props)]
}

/// A patch that sets only `node`'s `hidden` prop.
pub(crate) fn hide(node: u64, hidden: bool) -> Op {
    patch(
        node,
        dekto_core::PropsPatch {
            hidden: dekto_core::Patch::Set(hidden),
            ..dekto_core::PropsPatch::default()
        },
    )
}

/// Detaches `child` from `parent` without destroying it.
pub(crate) fn remove(parent: u64, child: u64) -> Op {
    Op::Remove {
        parent: id(parent),
        child: id(child),
    }
}

/// A request to focus (`focused`) or blur `node`.
pub(crate) fn focus(node: u64, focused: bool) -> Op {
    Op::Focus(dekto_core::FocusRequest {
        id: id(node),
        focused,
    })
}

/// A style with only a background.
pub(crate) fn background(value: dekto_core::Color) -> Style {
    Style {
        background: Some(value.into()),
        ..Style::default()
    }
}

/// A focusable, pressable 80x30 view: the controls the layer focus tests move between.
pub(crate) fn control() -> Props {
    Props {
        focusable: true.into(),
        press: true,
        style: sized(80.0, 30.0).into(),
        ..Props::default()
    }
}

/// A modal layer with the default animation, open or closed.
pub(crate) fn modal(open: bool) -> Props {
    Props {
        view: dekto_core::Layer::Modal(dekto_core::ModalLayer {
            open,
            ..dekto_core::ModalLayer::default()
        })
        .into(),
        ..Props::default()
    }
}

pub(crate) fn sheet(open: bool) -> Props {
    Props {
        view: dekto_core::Layer::Sheet(dekto_core::SheetLayer { open }).into(),
        ..Props::default()
    }
}

fn finite(value: f64) -> dekto_core::Finite {
    dekto_core::Finite::new(value).expect("fixture margin")
}

fn opacity(value: f64) -> dekto_core::Opacity {
    dekto_core::Opacity::new(value).expect("fixture opacity")
}

/// A pressable 200x200 view holding a pressable 50x40 view, plus a detached view.
/// Then a rejected destroy, then a detach the frozen surface must ignore.
pub(super) fn click() -> Vec<Vec<Op>> {
    vec![
        vec![
            view(65536, pressable(sized(200.0, 200.0))),
            view(65537, pressable(sized(50.0, 40.0))),
            view(65538, Props::default()),
            append(65536, 65537),
            append(0, 65536),
        ],
        vec![Op::Destroy { id: id(65537) }],
        vec![Op::Remove {
            parent: id(0),
            child: id(65536),
        }],
    ]
}

/// A centred, padded row with a gap and two 25% wide children.
pub(super) fn row() -> Vec<Vec<Op>> {
    let child = styled(Style {
        width: Some(Length::Percent(number(25.0))),
        height: Some(points(20.0)),
        ..Default::default()
    });
    vec![vec![
        view(
            65536,
            styled(Style {
                direction: Some(dekto_core::Direction::Row),
                align: Some(dekto_core::Align::Center),
                padding: Some([number(10.0); 4].into()),
                gap: Some(number(20.0)),
                ..sized(200.0, 100.0)
            }),
        ),
        view(65537, child.clone()),
        view(65538, child),
        append(65536, 65537),
        append(65536, 65538),
        append(0, 65536),
    ]]
}

/// One pressable 50x40 view.
pub(super) fn button() -> Vec<Vec<Op>> {
    vec![vec![
        view(65536, pressable(sized(50.0, 40.0))),
        append(0, 65536),
    ]]
}

/// A pressable view with a 50pt font holding a pressable paragraph "é猫!" whose middle
/// character is a nested pressable span.
pub(super) fn inline_spans() -> Vec<Vec<Op>> {
    vec![vec![
        view(
            65536,
            pressable(Style {
                font_size: Some(number(50.0)),
                ..Default::default()
            }),
        ),
        text(65537, pressable(Style::default())),
        raw(65538, "é"),
        text(65539, pressable(Style::default())),
        raw(65540, "猫"),
        raw(65541, "!"),
        append(65539, 65540),
        append(65537, 65538),
        append(65537, 65539),
        append(65537, 65541),
        append(65536, 65537),
        append(0, 65536),
    ]]
}

/// A hidden pressable 200x200 view or paragraph over a pressable paragraph, beside a
/// visible 20x20 view; then the hidden node is revealed.
pub(super) fn hidden(paragraph: bool) -> Vec<Vec<Op>> {
    let props = Props {
        hidden: true,
        press: true,
        style: (sized(200.0, 200.0)).into(),
        ..Props::default()
    };
    vec![
        vec![
            if paragraph {
                text(65536, props)
            } else {
                view(65536, props)
            },
            text(65537, pressable(Style::default())),
            raw(65538, "hidden target"),
            view(65539, styled(sized(20.0, 20.0))),
            append(65537, 65538),
            append(65536, 65537),
            append(0, 65536),
            append(0, 65539),
        ],
        vec![Op::Patch {
            id: id(65536),
            props: dekto_core::PropsPatch {
                hidden: dekto_core::Patch::Reset,
                ..Default::default()
            },
        }],
    ]
}

/// A paragraph with a hidden pressable span before visible text.
pub(super) fn hidden_inline() -> Vec<Vec<Op>> {
    vec![vec![
        text(65536, Props::default()),
        text(
            65537,
            Props {
                hidden: true,
                press: true,
                ..Default::default()
            },
        ),
        raw(65538, "hidden"),
        raw(65539, "visible"),
        append(65537, 65538),
        append(65536, 65537),
        append(65536, 65539),
        append(0, 65536),
    ]]
}

/// A pressable paragraph "é猫!" whose middle run is a bold red pressable span.
pub(super) fn nested_utf8() -> Vec<Vec<Op>> {
    vec![vec![
        text(65536, pressable(Style::default())),
        raw(65537, "é"),
        text(
            65538,
            pressable(Style {
                font_weight: Some(dekto_core::FontWeight::Bold),
                color: Some([255, 0, 0, 255].into()),
                ..Default::default()
            }),
        ),
        raw(65539, "猫"),
        raw(65540, "!"),
        append(65538, 65539),
        append(65536, 65537),
        append(65536, 65538),
        append(65536, 65540),
        append(0, 65536),
    ]]
}

/// A paragraph whose middle span is red at half opacity.
pub(super) fn span_styles() -> Vec<Vec<Op>> {
    vec![vec![
        text(65536, Props::default()),
        raw(65537, "default"),
        text(
            65538,
            styled(Style {
                color: Some([255, 0, 0, 255].into()),
                opacity: Some(opacity(0.5)),
                ..Default::default()
            }),
        ),
        raw(65539, "styled"),
        raw(65540, "default again"),
        append(65536, 65537),
        append(65538, 65539),
        append(65536, 65538),
        append(65536, 65540),
        append(0, 65536),
    ]]
}

/// An underlined paragraph whose spans are italic, struck through in blue, and a nested
/// span that cancels the underline with `none`: under the probe every run still paints
/// one probe underline, and the italic run shapes in its own face.
pub(super) fn emphasis() -> Vec<Vec<Op>> {
    use dekto_core::{FontStyle, TextDecorationLine};
    vec![vec![
        text(
            65536,
            styled(Style {
                text_decoration_line: Some(TextDecorationLine::Underline),
                ..Default::default()
            }),
        ),
        raw(65537, "plain "),
        text(
            65538,
            styled(Style {
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            }),
        ),
        raw(65539, "italic "),
        text(
            65540,
            styled(Style {
                text_decoration_line: Some(TextDecorationLine::LineThrough),
                text_decoration_color: Some([0, 0, 255, 255].into()),
                ..Default::default()
            }),
        ),
        raw(65541, "struck "),
        text(
            65542,
            styled(Style {
                text_decoration_line: Some(TextDecorationLine::None),
                ..Default::default()
            }),
        ),
        raw(65543, "none"),
        append(65538, 65539),
        append(65540, 65541),
        append(65542, 65543),
        append(65540, 65542),
        append(65536, 65537),
        append(65536, 65538),
        append(65536, 65540),
        append(0, 65536),
    ]]
}

/// A tabular paragraph of digits holding a proportional span and a span that inherits
/// tabular: each run shapes with its own features under both renderers.
pub(super) fn tabular_numbers() -> Vec<Vec<Op>> {
    use dekto_core::FontNumericSpacing;
    let spacing = |spacing| {
        styled(Style {
            font_numeric_spacing: Some(spacing),
            ..Default::default()
        })
    };
    vec![vec![
        text(65536, spacing(FontNumericSpacing::Tabular)),
        raw(65537, "1,101 "),
        text(65538, spacing(FontNumericSpacing::Proportional)),
        raw(65539, "1,101 "),
        text(65540, Props::default()),
        raw(65541, "1,101"),
        append(65538, 65539),
        append(65540, 65541),
        append(65536, 65537),
        append(65536, 65538),
        append(65536, 65540),
        append(0, 65536),
    ]]
}

/// Per-side borders and per-corner radii (v63): a filled box with a bottom-only border,
/// one rounded only at the top, unequal widths on a rounded box holding a child that
/// fills its content box, a dashed one, and a paragraph box with a top-only border.
pub(super) fn per_side_borders() -> Vec<Vec<Op>> {
    let number = |value: f64| NonNegative::new(value).expect("test number");
    let zero = NonNegative::ZERO;
    let fill = Some(dekto_core::Color::from([200, 220, 255, 255]));
    let ink = Some(dekto_core::Color::from([20, 40, 200, 255]));
    let boxed = |widths: [f64; 4], radii: [f64; 4], style| {
        styled(Style {
            background: fill.map(Into::into),
            border_color: ink.map(Into::into),
            border_width: Some(widths.map(number).into()),
            border_radius: Some(dekto_core::Corners::from(radii.map(number))),
            border_style: style,
            ..sized(60.0, 30.0)
        })
    };
    let dashed = Some(dekto_core::BorderStyle::Dashed);
    vec![vec![
        view(
            65536,
            styled(Style {
                direction: Some(dekto_core::Direction::Row),
                flex_wrap: Some(dekto_core::FlexWrap::Wrap),
                gap: Some(number(6.0)),
                padding: Some(dekto_core::Edges::all(number(4.0))),
                ..Style::default()
            }),
        ),
        view(65537, boxed([0.0, 0.0, 2.0, 0.0], [0.0; 4], None)),
        view(65538, boxed([1.0; 4], [10.0, 10.0, 0.0, 0.0], None)),
        view(
            65539,
            boxed([1.0, 3.0, 5.0, 0.5], [12.0, 4.0, 20.0, 0.0], None),
        ),
        view(
            65540,
            styled(Style {
                grow: Some(number(1.0)),
                background: Some(dekto_core::Color::from([255, 0, 0, 128]).into()),
                ..Style::default()
            }),
        ),
        view(
            65541,
            boxed([2.0, 2.0, 2.0, 2.0], [6.0, 0.0, 6.0, 0.0], dashed),
        ),
        text(
            65542,
            styled(Style {
                border_color: ink.map(Into::into),
                border_width: Some(dekto_core::Edges::from([number(1.5), zero, zero, zero])),
                border_radius: Some(dekto_core::Corners::from([
                    number(3.0),
                    number(3.0),
                    zero,
                    zero,
                ])),
                ..Style::default()
            }),
        ),
        raw(65543, "Bordered paragraph"),
        append(65539, 65540),
        append(65542, 65543),
        append(65536, 65537),
        append(65536, 65538),
        append(65536, 65539),
        append(65536, 65541),
        append(65536, 65542),
        append(0, 65536),
    ]]
}

/// Drop shadows (v64): two overlapping cards, the second's shadow over the first's fill;
/// a box with per-corner radii and a sharp shadow; one cut by the window's left edge;
/// one whose box lies past the window's right edge while its moved box reaches in; a
/// transparent one, which draws nothing; one under a half-opaque parent; a paragraph
/// box's. Then a paint-only patch moves, recolours and removes some. The element renderer
/// has no clipping containers, so clipped culling is `tests/shadows.rs`'s.
#[expect(
    clippy::too_many_lines,
    reason = "one fixture: every node and its style declared together"
)]
pub(super) fn shadows() -> Vec<Vec<Op>> {
    let number = |value: f64| NonNegative::new(value).expect("test number");
    let shadow = |color: [u8; 4], x: f64, y: f64, blur: f64| {
        Some(dekto_core::Shadow {
            color: dekto_core::Color::from(color),
            offset_x: dekto_core::ShadowOffset::new(x).expect("test offset"),
            offset_y: dekto_core::ShadowOffset::new(y).expect("test offset"),
            blur: dekto_core::ShadowBlur::new(blur).expect("test blur"),
        })
    };
    let margins = |top: f64, left: f64| {
        Some(super::support::margins([
            finite(top),
            finite(0.0),
            finite(0.0),
            finite(left),
        ]))
    };
    let card = |fill: [u8; 4], top: f64, left: f64, cast| Style {
        background: Some(dekto_core::Color::from(fill).into()),
        border_radius: Some(dekto_core::Corners::all(number(8.0))),
        margin: margins(top, left),
        shadow: cast,
        ..sized(120.0, 60.0)
    };
    let first = card(
        [250, 250, 250, 255],
        0.0,
        0.0,
        shadow([0, 0, 0, 128], 0.0, 4.0, 6.0),
    );
    let second = card(
        [200, 220, 255, 255],
        -30.0,
        40.0,
        shadow([0, 0, 64, 200], 4.0, 4.0, 10.0),
    );
    let rounded = Style {
        background: Some(dekto_core::Color::from([255, 230, 200, 255]).into()),
        border_radius: Some(dekto_core::Corners::from(
            [16.0, 0.0, 16.0, 4.0].map(number),
        )),
        shadow: shadow([40, 0, 0, 255], 3.0, 3.0, 0.0),
        margin: margins(12.0, 0.0),
        ..sized(80.0, 40.0)
    };
    let cut = Style {
        background: Some(dekto_core::Color::from([220, 255, 220, 255]).into()),
        margin: margins(12.0, -50.0),
        shadow: shadow([0, 80, 0, 160], -10.0, 2.0, 8.0),
        ..sized(80.0, 30.0)
    };
    // Laid out in a row past the window's right edge; the moved box reaches 30 pt back.
    let outside = Style {
        background: Some(dekto_core::Color::from([255, 255, 0, 255]).into()),
        margin: margins(0.0, 650.0),
        shrink: Some(NonNegative::ZERO),
        shadow: shadow([90, 0, 90, 255], -40.0, 0.0, 4.0),
        ..sized(60.0, 20.0)
    };
    let transparent = Style {
        background: Some(dekto_core::Color::from([230, 230, 230, 255]).into()),
        shadow: shadow([0, 0, 0, 0], 5.0, 5.0, 5.0),
        margin: margins(8.0, 0.0),
        ..sized(40.0, 20.0)
    };
    let child = Style {
        background: Some(dekto_core::Color::from([255, 255, 255, 255]).into()),
        shadow: shadow([0, 0, 0, 255], 2.0, 2.0, 3.0),
        ..sized(30.0, 20.0)
    };
    let paragraph = Style {
        background: Some(dekto_core::Color::from([255, 250, 240, 255]).into()),
        shadow: shadow([20, 20, 20, 100], 0.0, -3.0, 3.0),
        margin: margins(8.0, 0.0),
        ..Style::default()
    };
    let restyle = |node: u64, style: Style| Op::Patch {
        id: id(node),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(style.into()),
            ..dekto_core::PropsPatch::default()
        },
    };
    let row = Style {
        direction: Some(dekto_core::Direction::Row),
        margin: margins(8.0, 0.0),
        ..Style::default()
    };
    vec![
        vec![
            view(
                65536,
                styled(Style {
                    padding: Some(dekto_core::Edges::all(number(12.0))),
                    ..Style::default()
                }),
            ),
            view(65537, styled(first.clone())),
            view(65538, styled(second.clone())),
            view(65539, styled(rounded)),
            view(65540, styled(cut)),
            view(65541, styled(row)),
            view(65542, styled(outside)),
            view(65543, styled(transparent)),
            view(
                65544,
                styled(Style {
                    opacity: Some(dekto_core::Opacity::new(0.5).expect("test opacity")),
                    margin: margins(8.0, 0.0),
                    ..Style::default()
                }),
            ),
            view(65545, styled(child)),
            text(65546, styled(paragraph)),
            raw(65547, "A paragraph with a shadow"),
            append(65541, 65542),
            append(65544, 65545),
            append(65546, 65547),
            append(65536, 65537),
            append(65536, 65538),
            append(65536, 65539),
            append(65536, 65540),
            append(65536, 65541),
            append(65536, 65543),
            append(65536, 65544),
            append(65536, 65546),
            append(0, 65536),
        ],
        vec![
            restyle(
                65537,
                Style {
                    shadow: shadow([0, 0, 0, 255], -6.0, -6.0, 0.0),
                    ..first
                },
            ),
            restyle(
                65538,
                Style {
                    shadow: None,
                    ..second
                },
            ),
        ],
    ]
}

/// Half opacity on a view, its paragraph and a nested span.
pub(super) fn opacity_chain() -> Vec<Vec<Op>> {
    let half = || {
        styled(Style {
            opacity: Some(opacity(0.5)),
            ..Default::default()
        })
    };
    vec![vec![
        view(65536, half()),
        text(65537, half()),
        raw(65538, "a"),
        text(65539, half()),
        raw(65540, "b"),
        append(65539, 65540),
        append(65537, 65538),
        append(65537, 65539),
        append(65536, 65537),
        append(0, 65536),
    ]]
}

/// Every numeric field at the protocol's magnitude bound on a view and a paragraph.
pub(super) fn extreme(font: f64, negative_margin: bool) -> Vec<Vec<Op>> {
    let huge = number(dekto_core::MAX_MAGNITUDE);
    let margin = dekto_core::Finite::new(if negative_margin {
        -dekto_core::MAX_MAGNITUDE
    } else {
        dekto_core::MAX_MAGNITUDE
    })
    .expect("fixture margin");
    let props = styled(Style {
        width: Some(Length::Points(huge)),
        height: Some(Length::Percent(huge)),
        gap: Some(huge),
        padding: Some([huge; 4].into()),
        margin: Some(super::support::margins([margin; 4])),
        grow: Some(huge),
        shrink: Some(huge),
        border_width: Some(dekto_core::Edges::all(huge)),
        border_radius: Some(dekto_core::Corners::all(huge)),
        font_size: Some(number(font)),
        line_height: Some(number(font)),
        ..Default::default()
    });
    vec![vec![
        view(65536, props.clone()),
        text(65537, props),
        raw(65538, "extreme"),
        append(65537, 65538),
        append(65536, 65537),
        append(0, 65536),
    ]]
}

/// A chain of views at the depth limit, each with maximal percentages and spacing.
pub(super) fn percent_chain() -> Vec<Vec<Op>> {
    let huge = number(dekto_core::MAX_MAGNITUDE);
    let mut ops = Vec::new();
    for offset in 0..dekto_core::MAX_DEPTH as u64 {
        ops.push(view(
            65536 + offset,
            styled(Style {
                width: Some(Length::Percent(huge)),
                height: Some(Length::Percent(huge)),
                gap: Some(huge),
                padding: Some([huge; 4].into()),
                grow: Some(huge),
                shrink: Some(huge),
                ..Default::default()
            }),
        ));
        ops.push(append(
            if offset == 0 { 0 } else { 65535 + offset },
            65536 + offset,
        ));
    }
    vec![ops]
}

/// A chain of `depth` views, or of nested text ending in a raw string.
pub(super) fn chain(depth: u64, paragraph: bool) -> Vec<Vec<Op>> {
    let mut ops = Vec::new();
    for offset in 0..depth {
        let node = 65536 + offset;
        ops.push(if paragraph && offset + 1 == depth {
            raw(node, "leaf")
        } else if paragraph {
            text(node, Props::default())
        } else {
            view(node, Props::default())
        });
        ops.push(append(if offset == 0 { 0 } else { 65535 + offset }, node));
    }
    vec![ops]
}

/// A view moves out of a parent that is destroyed in the same commit.
pub(super) fn move_from_destroyed() -> Vec<Vec<Op>> {
    vec![
        vec![
            view(65536, styled(sized(100.0, 100.0))),
            view(65537, styled(sized(30.0, 30.0))),
            view(65538, styled(sized(10.0, 10.0))),
            append(65536, 65537),
            append(65537, 65538),
            append(0, 65536),
        ],
        vec![
            Op::Remove {
                parent: id(65536),
                child: id(65537),
            },
            append(0, 65537),
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Destroy { id: id(65536) },
        ],
    ]
}

/// The depth-limit percentage chain, then growth changes halfway down: dropping the
/// percentages there lowers every deeper node's bound, and restoring them raises it.
pub(super) fn growth_changes() -> Vec<Vec<Op>> {
    let huge = number(dekto_core::MAX_MAGNITUDE);
    let middle = 65536 + dekto_core::MAX_DEPTH as u64 / 2;
    let restyle = |width: Length| Op::Patch {
        id: id(middle),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(
                (Style {
                    width: Some(width),
                    height: Some(Length::Percent(huge)),
                    gap: Some(huge),
                    padding: Some([huge; 4].into()),
                    grow: Some(huge),
                    shrink: Some(huge),
                    ..Default::default()
                })
                .into(),
            ),
            ..Default::default()
        },
    };
    let mut fixture = percent_chain();
    fixture.push(vec![restyle(Length::Auto)]);
    fixture.push(vec![restyle(Length::Percent(huge))]);
    fixture
}

/// A 200 by 150 wrapping row, 8pt apart, of five 60pt children, some with their own
/// cross alignment and one a paragraph. Then the row stops wrapping, then wraps again
/// with its items centred.
pub(super) fn wrapping_row() -> Vec<Vec<Op>> {
    let restyle = |style: Style| Op::Patch {
        id: id(65536),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(style.into()),
            ..Default::default()
        },
    };
    let row = |wrap, align| Style {
        direction: Some(dekto_core::Direction::Row),
        flex_wrap: Some(wrap),
        align,
        gap: Some(number(8.0)),
        ..sized(200.0, 150.0)
    };
    let item = |align_self, height: Option<f64>| {
        styled(Style {
            align_self,
            width: Some(points(60.0)),
            height: height.map(points),
            ..Default::default()
        })
    };
    vec![
        vec![
            view(65536, styled(row(dekto_core::FlexWrap::Wrap, None))),
            view(65537, item(None, Some(20.0))),
            view(65538, item(Some(dekto_core::AlignSelf::End), Some(10.0))),
            view(65539, item(Some(dekto_core::AlignSelf::Stretch), None)),
            view(65540, item(Some(dekto_core::AlignSelf::Center), Some(30.0))),
            text(65541, item(Some(dekto_core::AlignSelf::Start), None)),
            raw(65542, "Wrapped"),
            append(65541, 65542),
            append(65536, 65537),
            append(65536, 65538),
            append(65536, 65539),
            append(65536, 65540),
            append(65536, 65541),
            append(0, 65536),
        ],
        vec![restyle(row(dekto_core::FlexWrap::NoWrap, None))],
        vec![restyle(row(
            dekto_core::FlexWrap::Wrap,
            Some(dekto_core::Align::Center),
        ))],
    ]
}

/// A 200 by 150 wrapping row of five 60pt-wide children of different heights (one
/// auto), spaced 4pt apart in a line and 10pt between lines, through every
/// `align_content`; then `gap` alone, a wrapping
/// column whose specific gaps swap axes, and a single line that declares packing.
pub(super) fn wrapping_lines() -> Vec<Vec<Op>> {
    let restyle = |style: Style| {
        vec![Op::Patch {
            id: id(65536),
            props: dekto_core::PropsPatch {
                style: dekto_core::Patch::Set(style.into()),
                ..Default::default()
            },
        }]
    };
    let lines =
        |direction, wrap, align_content, row_gap: Option<f64>, column_gap: Option<f64>| Style {
            direction: Some(direction),
            flex_wrap: Some(wrap),
            align_content,
            gap: Some(number(1.0)),
            row_gap: row_gap.map(number),
            column_gap: column_gap.map(number),
            ..sized(200.0, 150.0)
        };
    let row = |align_content| {
        lines(
            dekto_core::Direction::Row,
            dekto_core::FlexWrap::Wrap,
            align_content,
            Some(10.0),
            Some(4.0),
        )
    };
    let mut steps = vec![vec![
        view(65536, styled(row(None))),
        view(65537, styled(sized(60.0, 20.0))),
        view(65538, styled(sized(60.0, 30.0))),
        view(65539, styled(sized(60.0, 10.0))),
        view(
            65540,
            styled(Style {
                width: Some(points(60.0)),
                ..Default::default()
            }),
        ),
        view(65541, styled(sized(60.0, 25.0))),
        append(65536, 65537),
        append(65536, 65538),
        append(65536, 65539),
        append(65536, 65540),
        append(65536, 65541),
        append(0, 65536),
    ]];
    for align_content in [
        dekto_core::AlignContent::Start,
        dekto_core::AlignContent::Center,
        dekto_core::AlignContent::End,
        dekto_core::AlignContent::Stretch,
        dekto_core::AlignContent::SpaceBetween,
        dekto_core::AlignContent::SpaceAround,
        dekto_core::AlignContent::SpaceEvenly,
    ] {
        steps.push(restyle(row(Some(align_content))));
    }
    steps.push(restyle(lines(
        dekto_core::Direction::Row,
        dekto_core::FlexWrap::Wrap,
        Some(dekto_core::AlignContent::Center),
        None,
        None,
    )));
    steps.push(restyle(lines(
        dekto_core::Direction::Column,
        dekto_core::FlexWrap::Wrap,
        Some(dekto_core::AlignContent::SpaceBetween),
        Some(10.0),
        Some(4.0),
    )));
    steps.push(restyle(lines(
        dekto_core::Direction::Row,
        dekto_core::FlexWrap::NoWrap,
        Some(dekto_core::AlignContent::End),
        Some(10.0),
        Some(4.0),
    )));
    steps
}

fn ratio(value: f64) -> dekto_core::AspectRatio {
    dekto_core::AspectRatio::new(value).expect("a fixture ratio is in range")
}

/// Ratios deriving a height from a stretched or percentage width, a width from a
/// stretched height, and a Text box's height; then the ratios change and go.
pub(super) fn aspect_ratios() -> Vec<Vec<Op>> {
    let restyle = |node: u64, style: Style| Op::Patch {
        id: id(node),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(style.into()),
            ..Default::default()
        },
    };
    let wide = |aspect_ratio: f64| Style {
        width: Some(Length::Percent(number(100.0))),
        aspect_ratio: Some(ratio(aspect_ratio)),
        ..Default::default()
    };
    let row = Style {
        direction: Some(dekto_core::Direction::Row),
        height: Some(points(40.0)),
        ..Default::default()
    };
    vec![
        vec![
            view(65536, styled(sized(300.0, 600.0))),
            view(65537, styled(wide(16.0 / 9.0))),
            view(65538, styled(row.clone())),
            view(
                65539,
                styled(Style {
                    aspect_ratio: Some(ratio(2.0)),
                    ..Default::default()
                }),
            ),
            text(
                65540,
                styled(Style {
                    aspect_ratio: Some(ratio(4.0)),
                    ..Default::default()
                }),
            ),
            raw(65541, "Ratio"),
            append(65540, 65541),
            append(65538, 65539),
            append(65536, 65537),
            append(65536, 65538),
            append(65536, 65540),
            append(0, 65536),
        ],
        vec![restyle(65537, wide(0.5))],
        vec![
            restyle(65537, Style::default()),
            restyle(65538, Style::default()),
        ],
    ]
}

/// A chain of views at the depth limit whose ratios alternate between the maximum
/// and the minimum while their directions alternate, so each stretched axis is the
/// one its parent derived: without the growth bound every level multiplies sizes by
/// 2^24. With `percentages`, every level also sizes the axis its ratio reads by the
/// largest percentage.
pub(super) fn ratio_chain(percentages: bool) -> Vec<Vec<Op>> {
    let huge = Length::Percent(number(dekto_core::MAX_MAGNITUDE));
    let mut ops = Vec::new();
    for offset in 0..dekto_core::MAX_DEPTH as u64 {
        // A row child stretches to its parent's height and derives its width; a column
        // child stretches to its parent's width and derives its height.
        let parent_row = offset % 2 == 1;
        ops.push(view(
            65536 + offset,
            styled(Style {
                direction: Some(if parent_row {
                    dekto_core::Direction::Column
                } else {
                    dekto_core::Direction::Row
                }),
                aspect_ratio: Some(ratio(if parent_row {
                    dekto_core::MAX_ASPECT_RATIO
                } else {
                    dekto_core::MIN_ASPECT_RATIO
                })),
                width: (percentages && !parent_row).then_some(huge),
                height: (percentages && parent_row).then_some(huge),
                shrink: Some(NonNegative::ZERO),
                ..Default::default()
            }),
        ));
        ops.push(append(
            if offset == 0 { 0 } else { 65535 + offset },
            65536 + offset,
        ));
    }
    vec![ops]
}

/// Two start-aligned boxes, each holding a row whose only item declares `width: 0` and
/// `basis: 0%` around a paragraph: `" "` in the first, `"ab"` in the second. The
/// percentage basis cannot resolve in the row's indefinite width, so the row's size
/// comes from the item's content measured at max-content, after the item's own 0pt
/// width has measured the paragraph wrapped at 0pt.
pub(super) fn percent_basis_text() -> Vec<Vec<Op>> {
    let zero = || {
        styled(Style {
            width: Some(points(0.0)),
            basis: Some(Length::Percent(number(0.0))),
            ..Default::default()
        })
    };
    let start = || {
        styled(Style {
            align_self: Some(dekto_core::AlignSelf::Start),
            ..Default::default()
        })
    };
    let row = || {
        styled(Style {
            direction: Some(dekto_core::Direction::Row),
            ..Default::default()
        })
    };
    let mut ops = Vec::new();
    for (first, content) in [(65536, " "), (65541, "ab")] {
        ops.extend([
            view(first, start()),
            view(first + 1, row()),
            view(first + 2, zero()),
            text(first + 3, Props::default()),
            raw(first + 4, content),
            append(first + 3, first + 4),
            append(first + 2, first + 3),
            append(first + 1, first + 2),
            append(first, first + 1),
            append(0, first),
        ]);
    }
    vec![ops]
}

/// The colour of `ink_below_line_box`'s tight paragraph.
pub(super) const TIGHT_INK: [u8; 4] = [9, 0, 0, 255];

/// The border colour of `ink_below_line_box`'s tight paragraph.
pub(super) const TIGHT_BORDER: [u8; 4] = [7, 0, 0, 255];

/// The background of `ink_below_line_box`'s later sibling.
pub(super) const LATER_BACKGROUND: [u8; 4] = [200, 0, 0, 255];

/// A paragraph whose 0.5pt line height leaves its run's ink (the probe underline) far
/// below its line box, with a 0.25pt border, followed by a sibling View with a
/// background, holding a paragraph whose leaf covers that ink. The underline overlaps
/// the sibling's background but not the line box GPUI orders the line's primitives by.
pub(super) fn ink_below_line_box() -> Vec<Vec<Op>> {
    let tight = Style {
        line_height: Some(number(0.5)),
        border_width: Some(dekto_core::Edges::all(number(0.25))),
        border_color: Some(dekto_core::Color::from(TIGHT_BORDER).into()),
        color: Some(dekto_core::Color::from(TIGHT_INK).into()),
        ..Default::default()
    };
    let later = Style {
        background: Some(dekto_core::Color::from(LATER_BACKGROUND).into()),
        ..Default::default()
    };
    vec![vec![
        text(65536, styled(tight)),
        raw(65537, "a"),
        append(65536, 65537),
        append(0, 65536),
        view(65538, styled(later)),
        text(65539, Props::default()),
        raw(65540, "a"),
        append(65539, 65540),
        append(65538, 65539),
        append(0, 65538),
    ]]
}

/// The colour of `small_text_between_quads`'s paragraph.
pub(super) const SMALL_INK: [u8; 4] = [11, 0, 0, 255];

/// The background of the View holding `small_text_between_quads`'s paragraph.
pub(super) const UNDER_BACKGROUND: [u8; 4] = [0, 200, 0, 255];

/// The background of `small_text_between_quads`'s later sibling.
pub(super) const OVER_BACKGROUND: [u8; 4] = [0, 0, 200, 255];

/// A 10pt paragraph at its default line height, whose probe underline ends within a
/// device pixel of its row's bottom, inside a View with a background, followed by a
/// sibling View whose background a negative margin pulls up over the paragraph's
/// underline and line box.
pub(super) fn small_text_between_quads() -> Vec<Vec<Op>> {
    let under = Style {
        background: Some(dekto_core::Color::from(UNDER_BACKGROUND).into()),
        ..Default::default()
    };
    let small = Style {
        font_size: Some(number(10.0)),
        color: Some(dekto_core::Color::from(SMALL_INK).into()),
        ..Default::default()
    };
    let over = Style {
        background: Some(dekto_core::Color::from(OVER_BACKGROUND).into()),
        margin: Some(super::support::margins([
            finite(-4.0),
            finite(0.0),
            finite(0.0),
            finite(0.0),
        ])),
        height: Some(points(6.0)),
        ..Default::default()
    };
    vec![vec![
        view(65536, styled(under)),
        text(65537, styled(small)),
        raw(65538, "a"),
        append(65537, 65538),
        append(65536, 65537),
        append(0, 65536),
        view(65539, styled(over)),
        append(0, 65539),
    ]]
}

/// The background of `clipped_to_one_strip`'s clipped View in its first step.
pub(super) const CLIPPED_FILL: [u8; 4] = [0, 0, 90, 255];

/// The border colour of `clipped_to_one_strip`'s clipped View from its second step.
pub(super) const CLIPPED_BORDER: [u8; 4] = [0, 0, 7, 255];

/// The background of `clipped_to_one_strip`'s later sibling.
pub(super) const OVERLAPPING_FILL: [u8; 4] = [0, 7, 0, 255];

/// A paragraph; then an 800x600pt View at x -80 whose top lies 8pt down, in the
/// paragraph's line box, so the window clips away all of its box but its top edge; then a
/// later sibling whose background overlaps the clipped View's box 200pt below that edge.
/// GPUI draws a quad without a fill as its edge strips, each masked to its strip, so the
/// clipped View is drawn as its top strip alone. Step 0: the clipped View has a
/// background under opacity 0. Step 1: no background, a visible 0.5pt border. Step 2: the
/// later sibling moves up over the top strip. Step 3: the bordered View shrinks to
/// 100x100pt at x 20, inside the window, so all four strips are drawn, and the later
/// sibling, still over its top strip, also crosses its side strips.
pub(super) fn clipped_to_one_strip() -> Vec<Vec<Op>> {
    let clipped = |style: Style| Style {
        margin: Some(super::support::margins([
            finite(-9.0),
            finite(0.0),
            finite(0.0),
            finite(-80.0),
        ])),
        width: Some(points(800.0)),
        height: Some(points(600.0)),
        ..style
    };
    let border = Style {
        border_width: Some(dekto_core::Edges::all(number(0.5))),
        border_color: Some(dekto_core::Color::from(CLIPPED_BORDER).into()),
        ..Default::default()
    };
    let overlapping = |top: f64| Style {
        background: Some(dekto_core::Color::from(OVERLAPPING_FILL).into()),
        margin: Some(super::support::margins([
            finite(top),
            finite(0.0),
            finite(0.0),
            finite(0.0),
        ])),
        height: Some(points(20.0)),
        ..Default::default()
    };
    let restyle = |node: u64, style: Style| Op::Patch {
        id: id(node),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(style.into()),
            ..Default::default()
        },
    };
    vec![
        vec![
            text(65536, Props::default()),
            raw(65537, "a"),
            append(65536, 65537),
            append(0, 65536),
            view(
                65538,
                styled(clipped(Style {
                    background: Some(dekto_core::Color::from(CLIPPED_FILL).into()),
                    opacity: Some(opacity(0.0)),
                    ..Default::default()
                })),
            ),
            append(0, 65538),
            view(65539, styled(overlapping(-400.0))),
            append(0, 65539),
        ],
        vec![restyle(65538, clipped(border.clone()))],
        vec![restyle(65539, overlapping(-600.0))],
        vec![
            restyle(
                65538,
                Style {
                    margin: Some(super::support::margins([
                        finite(-9.0),
                        finite(0.0),
                        finite(0.0),
                        finite(20.0),
                    ])),
                    width: Some(points(100.0)),
                    height: Some(points(100.0)),
                    ..border
                },
            ),
            restyle(65539, overlapping(-100.0)),
        ],
    ]
}

/// A margin from clockwise edges, `None` for auto.
pub(super) fn auto_margin(edges: [Option<f64>; 4]) -> dekto_core::Edges<dekto_core::MarginEdge> {
    edges
        .map(|edge| edge.map_or(dekto_core::MarginEdge::Auto, |points| finite(points).into()))
        .into()
}

/// An auto edge in the margin arrays `auto_margin` takes.
pub(super) const AUTO: Option<f64> = None;
const ZERO: Option<f64> = Some(0.0);

/// A rigid `width` by `height` child with `margin`.
fn auto_child(width: f64, height: f64, margin: [Option<f64>; 4]) -> Style {
    Style {
        margin: Some(auto_margin(margin)),
        shrink: Some(number(0.0)),
        ..sized(width, height)
    }
}

/// A 200-point wide row `height` points high.
fn auto_row(height: f64) -> Style {
    Style {
        direction: Some(dekto_core::Direction::Row),
        ..sized(200.0, height)
    }
}

/// View 65536 styled `container` under the root, holding views styled `children` in
/// order from 65537.
fn auto_container(container: Style, children: Vec<Style>) -> Vec<Op> {
    let mut ops = vec![view(65536, styled(container))];
    for (node, style) in (65537..).zip(children) {
        ops.extend([view(node, styled(style)), append(65536, node)]);
    }
    ops.push(append(0, 65536));
    ops
}

/// A row whose last child an auto left margin pushes to the end; then that margin is
/// 8 points, then auto again.
pub(super) fn auto_push() -> Vec<Vec<Op>> {
    let last = |left| auto_child(30.0, 20.0, [ZERO, ZERO, ZERO, left]);
    let restyle = |style: Style| Op::Patch {
        id: id(65538),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(style.into()),
            ..Default::default()
        },
    };
    vec![
        auto_container(
            auto_row(40.0),
            vec![auto_child(30.0, 20.0, [ZERO; 4]), last(AUTO)],
        ),
        vec![restyle(last(Some(8.0)))],
        vec![restyle(last(AUTO))],
    ]
}

/// Auto margins on every edge centre a box on both axes of its row.
pub(super) fn auto_centre() -> Vec<Vec<Op>> {
    vec![auto_container(
        auto_row(100.0),
        vec![auto_child(80.0, 20.0, [AUTO; 4])],
    )]
}

/// An auto cross margin stops a column child stretching: one holding a paragraph takes
/// its width at the end, an empty one is zero wide at the start.
pub(super) fn auto_without_stretch() -> Vec<Vec<Op>> {
    let content_sized = |margin, height: Option<f64>| Style {
        margin: Some(auto_margin(margin)),
        height: height.map(points),
        ..Style::default()
    };
    let mut ops = auto_container(
        sized(200.0, 100.0),
        vec![
            content_sized([ZERO, ZERO, ZERO, AUTO], None),
            content_sized([ZERO, AUTO, ZERO, ZERO], Some(10.0)),
        ],
    );
    ops.extend([
        text(65539, Props::default()),
        raw(65540, "Auto"),
        append(65539, 65540),
        append(65537, 65539),
    ]);
    vec![ops]
}

/// An item thicker than its line with both cross margins auto is centred on it and
/// overflows both sides (Taffy does not clamp the start margin at zero).
pub(super) fn auto_overflowing_item() -> Vec<Vec<Op>> {
    vec![auto_container(
        auto_row(20.0),
        vec![auto_child(40.0, 50.0, [AUTO, ZERO, AUTO, ZERO])],
    )]
}

/// A growing sibling takes the free space first, so the auto margin beside it is zero.
pub(super) fn auto_beside_growth() -> Vec<Vec<Op>> {
    let growing = Style {
        grow: Some(number(1.0)),
        height: Some(points(20.0)),
        ..Style::default()
    };
    vec![auto_container(
        auto_row(40.0),
        vec![growing, auto_child(30.0, 20.0, [ZERO, ZERO, ZERO, AUTO])],
    )]
}

/// Auto margins take free space per line of a wrapping row, on both axes.
pub(super) fn auto_wrapped() -> Vec<Vec<Op>> {
    let row = Style {
        flex_wrap: Some(dekto_core::FlexWrap::Wrap),
        ..auto_row(100.0)
    };
    vec![auto_container(
        row,
        vec![
            auto_child(60.0, 20.0, [ZERO; 4]),
            auto_child(60.0, 20.0, [ZERO; 4]),
            auto_child(60.0, 20.0, [ZERO, ZERO, ZERO, AUTO]),
            auto_child(60.0, 30.0, [ZERO, AUTO, ZERO, ZERO]),
            auto_child(60.0, 10.0, [AUTO, ZERO, AUTO, AUTO]),
        ],
    )]
}

/// Main auto margins in an overflowing row are zero, so `justify` applies.
pub(super) fn auto_overflowing_row() -> Vec<Vec<Op>> {
    let row = Style {
        justify: Some(dekto_core::Justify::Center),
        ..auto_row(40.0)
    };
    vec![auto_container(
        row,
        vec![
            auto_child(80.0, 20.0, [ZERO; 4]),
            auto_child(80.0, 20.0, [ZERO, AUTO, ZERO, AUTO]),
            auto_child(80.0, 20.0, [ZERO; 4]),
        ],
    )]
}

/// Every fixture above with a name for failure messages.
pub(super) fn all() -> Vec<(&'static str, Vec<Vec<Op>>)> {
    vec![
        ("click", click()),
        ("row", row()),
        ("button", button()),
        ("inline_spans", inline_spans()),
        ("hidden view", hidden(false)),
        ("hidden paragraph", hidden(true)),
        ("hidden_inline", hidden_inline()),
        ("nested_utf8", nested_utf8()),
        ("span_styles", span_styles()),
        ("opacity_chain", opacity_chain()),
        ("emphasis", emphasis()),
        ("tabular_numbers", tabular_numbers()),
        ("per_side_borders", per_side_borders()),
        ("shadows", shadows()),
        ("extreme 0", extreme(0.0, false)),
        ("extreme max", extreme(dekto_core::MAX_MAGNITUDE, false)),
        ("extreme 0 negative", extreme(0.0, true)),
        (
            "extreme max negative",
            extreme(dekto_core::MAX_MAGNITUDE, true),
        ),
        ("percent_chain", percent_chain()),
        ("growth_changes", growth_changes()),
        ("move_from_destroyed", move_from_destroyed()),
        ("wrapping_row", wrapping_row()),
        ("wrapping_lines", wrapping_lines()),
        ("percent_basis_text", percent_basis_text()),
        ("ink_below_line_box", ink_below_line_box()),
        ("small_text_between_quads", small_text_between_quads()),
        ("clipped_to_one_strip", clipped_to_one_strip()),
        ("aspect_ratios", aspect_ratios()),
        ("ratio_chain", ratio_chain(false)),
        ("ratio_chain percentages", ratio_chain(true)),
        ("view chain", chain(dekto_core::MAX_DEPTH as u64, false)),
        ("text chain", chain(dekto_core::MAX_DEPTH as u64, true)),
        ("auto margin push", auto_push()),
        ("auto margin centre", auto_centre()),
        ("auto cross margin without stretch", auto_without_stretch()),
        (
            "auto cross margins on an overflowing item",
            auto_overflowing_item(),
        ),
        ("auto margin beside growth", auto_beside_growth()),
        ("auto margins per wrapped line", auto_wrapped()),
        ("auto margins in an overflowing row", auto_overflowing_row()),
    ]
}
