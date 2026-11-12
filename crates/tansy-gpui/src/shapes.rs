//! Deterministic benchmark trees, shared by `render_timing`, the differential tests and
//! the memory test so they all measure the same shapes.
use tansy_core::{
    Batch, Color, Edges, Kind, NodeId, NonNegative, Op, Overlay, PROTOCOL_VERSION, Patch, Props,
    PropsPatch, Scroll, Style, ValueError,
};

/// Tree layouts with different reflow behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Views directly under the root, with one paragraph second to last.
    Siblings,
    /// Views nested up to eight deep, with a paragraph in most views.
    App,
    /// A column of padded rows with backgrounds, each holding a wrapping paragraph.
    /// Lengthening the first paragraph's text adds a line and moves every later row.
    Reflow,
}

impl Shape {
    /// Stable lowercase name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Siblings => "siblings",
            Self::App => "app",
            Self::Reflow => "reflow",
        }
    }
}

/// A mounted shape: the mount batch and the nodes its updates target.
pub struct Mounted {
    /// Creates `count` nodes (give or take one paragraph) and attaches them to the root.
    pub batch: Batch,
    /// A raw string whose replacement changes measured text width.
    pub label: NodeId,
    /// A view whose background-only patch changes no layout.
    pub tile: NodeId,
    /// `tile`'s style after the mount; `recolour` keeps every other field of it.
    pub tile_style: Style,
}

/// Text of `Mounted::label` after the mount.
pub const SHORT_LABEL: &str = "Short label";

/// A replacement for `Mounted::label` that is wider but still fits on one line.
pub const WIDER_LABEL: &str = "A slightly wider label";

/// A replacement for `Mounted::label` that wraps onto a second line in a 640pt window.
pub const LONG_LABEL: &str = "Updated label that is long enough to wrap onto a second line in a six hundred and forty point wide window, which moves every following row";

/// Node `65_536 + offset`.
///
/// # Errors
/// Returns an identity error when the offset leaves the JS identity range.
pub fn node(offset: usize) -> Result<NodeId, ValueError> {
    // usize is at most 64 bits on every supported target; saturation then fails `new`.
    let offset = u64::try_from(offset).unwrap_or(u64::MAX);
    NodeId::new(offset.saturating_add(tansy_core::FIRST_NODE_ID))
}

/// Whether paragraphs repeat one string or each carry their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labels {
    /// Every paragraph reads `SHORT_LABEL`; shaping caches serve all but the first.
    Repeated,
    /// Every paragraph's text differs, so each must be shaped.
    Distinct,
}

/// Builds the mount batch for `shape` with about `count` nodes under `root`, with
/// repeated labels except in `Shape::Reflow`, whose rows are numbered.
///
/// # Errors
/// Returns an identity error when `count` leaves the JS identity range.
pub fn mount(shape: Shape, count: usize, root: NodeId) -> Result<Mounted, ValueError> {
    let labels = match shape {
        Shape::Siblings | Shape::App => Labels::Repeated,
        Shape::Reflow => Labels::Distinct,
    };
    mount_labelled(shape, count, root, labels)
}

/// `mount` with an explicit label policy.
///
/// # Errors
/// Returns an identity error when `count` leaves the JS identity range.
pub fn mount_labelled(
    shape: Shape,
    count: usize,
    root: NodeId,
    labels: Labels,
) -> Result<Mounted, ValueError> {
    mount_from(shape, count, root, labels, 0)
}

/// `mount_labelled` with identities starting at `node(base)`, so one surface can mount
/// the same shape repeatedly: JS identities never repeat.
///
/// # Errors
/// Returns an identity error when the identities leave the JS identity range.
pub fn mount_from(
    shape: Shape,
    count: usize,
    root: NodeId,
    labels: Labels,
    base: usize,
) -> Result<Mounted, ValueError> {
    let ids = Ids(base);
    match shape {
        Shape::Siblings => nested(ids, count, false, root, labels),
        Shape::App => nested(ids, count, true, root, labels),
        Shape::Reflow => reflow(ids, count, root, labels),
    }
}

/// Identity allocation for one mount: offset `n` is `node(base + n)`.
#[derive(Clone, Copy)]
struct Ids(usize);

impl Ids {
    fn get(self, offset: usize) -> Result<NodeId, ValueError> {
        node(self.0.saturating_add(offset))
    }
}

fn label_text(labels: Labels, index: usize) -> String {
    match labels {
        Labels::Repeated => SHORT_LABEL.into(),
        Labels::Distinct => format!("{SHORT_LABEL} {index}"),
    }
}

// The original `render_timing` generator, kept bit for bit so numbers stay comparable.
fn nested(
    ids: Ids,
    count: usize,
    realistic: bool,
    root: NodeId,
    labels: Labels,
) -> Result<Mounted, ValueError> {
    let mut ops = Vec::new();
    let mut cursor = 0;
    let mut parents = vec![(root, 0_usize)];
    let mut label = root;
    let mut tile = None;
    while cursor < count {
        let parent_index = if realistic {
            (cursor * 7919 + 17) % parents.len()
        } else {
            0
        };
        let (parent, depth) = parents.get(parent_index).copied().unwrap_or((root, 0));
        let view = ids.get(cursor)?;
        tile.get_or_insert(view);
        ops.push(Op::Create {
            id: view,
            kind: Kind::View(Props {
                press: if realistic {
                    cursor % 20 < 3
                } else {
                    cursor % 10 == 0
                },
                ..Default::default()
            }),
        });
        ops.push(Op::Append {
            parent,
            child: view,
        });
        if realistic && depth < 7 {
            parents.push((view, depth + 1));
        }
        cursor += 1;
        if cursor + 1 < count && (realistic || cursor + 2 == count) {
            let text = ids.get(cursor)?;
            label = ids.get(cursor + 1)?;
            ops.push(Op::Create {
                id: text,
                kind: Kind::Text(Props {
                    press: cursor % 20 < 3,
                    ..Default::default()
                }),
            });
            ops.push(Op::Create {
                id: label,
                kind: Kind::Raw(label_text(labels, cursor)),
            });
            ops.push(Op::Append {
                parent: text,
                child: label,
            });
            ops.push(Op::Append {
                parent: if realistic { view } else { root },
                child: text,
            });
            cursor += 2;
        }
    }
    Ok(Mounted {
        batch: Batch {
            version: PROTOCOL_VERSION,
            ops,
        },
        label,
        tile: tile.unwrap_or(root),
        tile_style: Style::default(),
    })
}

fn reflow(ids: Ids, count: usize, root: NodeId, labels: Labels) -> Result<Mounted, ValueError> {
    let four = NonNegative::new(4.0)?;
    let row_style = |shade: u8| Style {
        padding: Some(Edges::from([four; 4])),
        background: Some(Color::from([230, 236, 255 - shade, 255])),
        ..Default::default()
    };
    let mut ops = Vec::new();
    let mut label = None;
    let mut tile = None;
    for row in 0..count.div_ceil(3) {
        let (view, text, raw) = (
            ids.get(3 * row)?,
            ids.get(3 * row + 1)?,
            ids.get(3 * row + 2)?,
        );
        tile.get_or_insert(view);
        label.get_or_insert(raw);
        let shade = u8::try_from(row % 64).unwrap_or(0) * 2;
        ops.extend([
            Op::Create {
                id: view,
                kind: Kind::View(Props {
                    press: row % 5 == 0,
                    style: (row_style(shade)).into(),
                    ..Default::default()
                }),
            },
            Op::Create {
                id: text,
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: raw,
                kind: Kind::Raw(label_text(labels, row)),
            },
            Op::Append {
                parent: text,
                child: raw,
            },
            Op::Append {
                parent: view,
                child: text,
            },
            Op::Append {
                parent: root,
                child: view,
            },
        ]);
    }
    Ok(Mounted {
        batch: Batch {
            version: PROTOCOL_VERSION,
            ops,
        },
        label: label.unwrap_or(root),
        tile: tile.unwrap_or(root),
        tile_style: row_style(0),
    })
}

/// Replaces `label`'s text.
#[must_use]
pub fn relabel(label: NodeId, text: &str) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Text {
            id: label,
            text: text.into(),
        }],
    }
}

/// Sets `mounted.tile`'s background to a colour selected by `shade`, keeping every
/// layout field, so the change is paint-only.
#[must_use]
pub fn recolour(mounted: &Mounted, shade: u8) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Patch {
            id: mounted.tile,
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        background: Some(Color::from([shade, 64, 128, 255])),
                        ..mounted.tile_style.clone()
                    })
                    .into(),
                ),
                ..Default::default()
            },
        }],
    }
}

/// A mounted vertical scroll list: a window-filling scroll container holding one content
/// view that never shrinks, which holds the rows.
pub struct ScrollList {
    /// Create the list and attach it to the root, in order; split so that no batch
    /// exceeds core's operation budget.
    pub batches: Vec<Batch>,
    /// The scroll container.
    pub viewport: NodeId,
    /// The view holding the rows.
    pub content: NodeId,
    /// Each row's view, in order.
    pub rows: Vec<NodeId>,
}

/// Builds a scroll list of `rows` padded rows under `root`, each a pressable view with a
/// numbered one-line paragraph, as a `ScrollView` renders: three nodes per row, plus the
/// scroll container and its content view. Identities start at `node(base)`.
///
/// # Errors
/// Returns an identity error when the identities leave the JS identity range.
pub fn scroll_list(rows: usize, root: NodeId, base: usize) -> Result<ScrollList, ValueError> {
    hover_list(rows, root, base, &RowOverlays::default())
}

/// Hover and pressed overlays every row of a `hover_list` declares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowOverlays {
    /// Applied while the pointer is over a row.
    pub hover: Style,
    /// Applied while a press on a row is held.
    pub pressed: Style,
}

impl RowOverlays {
    /// A hover background and a pressed background, both paint-only.
    #[must_use]
    pub fn paint_only() -> Self {
        Self {
            hover: Style {
                background: Some(HOVER_BACKGROUND),
                ..Style::default()
            },
            pressed: Style {
                background: Some(PRESSED_BACKGROUND),
                ..Style::default()
            },
        }
    }

    /// A hover overlay that grows the row's padding from 4 to 8 points, which moves
    /// every later row.
    ///
    /// # Errors
    /// Propagates a padding construction error, which this constant cannot produce.
    pub fn layout() -> Result<Self, ValueError> {
        Ok(Self {
            hover: Style {
                padding: Some(Edges::from([NonNegative::new(8.0)?; 4])),
                ..Style::default()
            },
            pressed: Style::default(),
        })
    }
}

/// Row background a `RowOverlays::paint_only` hover paints.
pub const HOVER_BACKGROUND: Color = Color {
    r: 255,
    g: 214,
    b: 102,
    a: 255,
};

/// Row background a `RowOverlays::paint_only` press paints.
pub const PRESSED_BACKGROUND: Color = Color {
    r: 214,
    g: 51,
    b: 108,
    a: 255,
};

/// `scroll_list` whose rows declare `overlays`.
///
/// # Errors
/// Returns an identity error when the identities leave the JS identity range.
pub fn hover_list(
    rows: usize,
    root: NodeId,
    base: usize,
    overlays: &RowOverlays,
) -> Result<ScrollList, ValueError> {
    let ids = Ids(base);
    let viewport = ids.get(0)?;
    let content = ids.get(1)?;
    let four = NonNegative::new(4.0)?;
    let mut ops = vec![
        Op::Create {
            id: viewport,
            kind: Kind::View(Props {
                style: Style {
                    grow: Some(NonNegative::new(1.0)?),
                    ..Style::default()
                }
                .into(),
                scroll: Scroll::Vertical,
                ..Props::default()
            }),
        },
        Op::Create {
            id: content,
            kind: Kind::View(Props {
                style: Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
    ];
    let mut row_ids = Vec::with_capacity(rows);
    for row in 0..rows {
        let (view, text, raw) = (
            ids.get(2 + 3 * row)?,
            ids.get(3 + 3 * row)?,
            ids.get(4 + 3 * row)?,
        );
        row_ids.push(view);
        let shade = u8::try_from(row % 2).unwrap_or(0) * 16;
        ops.extend([
            Op::Create {
                id: view,
                kind: Kind::View(Props {
                    press: true,
                    style: Style {
                        padding: Some(Edges::from([four; 4])),
                        background: Some(Color::from([240 - shade, 242, 246, 255])),
                        ..Style::default()
                    }
                    .into(),
                    hover_style: Overlay::new(overlays.hover.clone()),
                    pressed_style: Overlay::new(overlays.pressed.clone()),
                    ..Props::default()
                }),
            },
            Op::Create {
                id: text,
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: raw,
                kind: Kind::Raw(format!("Row {row}")),
            },
            Op::Append {
                parent: text,
                child: raw,
            },
            Op::Append {
                parent: view,
                child: text,
            },
            Op::Append {
                parent: content,
                child: view,
            },
        ]);
    }
    ops.extend([
        Op::Append {
            parent: viewport,
            child: content,
        },
        Op::Append {
            parent: root,
            child: viewport,
        },
    ]);
    let batches = ops
        .chunks(tansy_core::MAX_OPS)
        .map(|chunk| Batch {
            version: PROTOCOL_VERSION,
            ops: chunk.to_vec(),
        })
        .collect();
    Ok(ScrollList {
        batches,
        viewport,
        content,
        rows: row_ids,
    })
}

/// Fixed-extent native list with the scroll benchmark's row contents.
///
/// # Errors
/// Returns invalid identity or constant measurement errors.
pub fn list(rows: usize, root: NodeId, base: usize) -> Result<ScrollList, ValueError> {
    let mut shape = scroll_list(rows, root, base)?;
    let content = shape.content;
    for batch in &mut shape.batches {
        batch.ops.retain(|op| {
            !matches!(op, Op::Create { id, .. } if *id == content)
                && !matches!(op, Op::Append { child, .. } if *child == content)
        });
        for op in &mut batch.ops {
            match op {
                Op::Create {
                    id,
                    kind: Kind::View(props),
                } if *id == shape.viewport => {
                    props.scroll = Scroll::None;
                    props.list = Some(Box::new(tansy_core::ListConfig {
                        windowed: false,
                        axis: tansy_core::ListAxis::Vertical,
                        extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(25.0)?),
                        overscan: None,
                    }));
                }
                Op::Append { parent, .. } if *parent == content => *parent = shape.viewport,
                _ => {}
            }
        }
    }
    shape.content = shape.viewport;
    Ok(shape)
}

/// Row main extent, in points, of a lean list row at a given index.
pub type RowExtent = fn(usize) -> f64;

/// Every row 25 points: the fixed benchmark's item extent.
#[must_use]
pub fn uniform_extent(_row: usize) -> f64 {
    25.0
}

/// Rows alternate 20 and 100 points, starting with 20.
#[must_use]
pub fn alternating_extent(row: usize) -> f64 {
    if row.is_multiple_of(2) { 20.0 } else { 100.0 }
}

/// Deterministic fractional extents from 20 to 29 points in quarter-point steps,
/// so prefix sums far down a 50k list carry fractions.
#[must_use]
pub fn varied_extent(row: usize) -> f64 {
    // `row * 7919 % 37` is below 37, so the conversion is exact.
    20.0 + f64::from(u8::try_from(row.wrapping_mul(7919) % 37).unwrap_or(0)) * 0.25
}

/// Row contents and list configuration of a `lean_list`.
#[derive(Clone, Copy, Debug)]
pub struct LeanRows {
    /// The list's fixed item extent, which estimated mode replaces.
    pub item_extent: f64,
    /// Each row's explicit height, by row index.
    pub extent: RowExtent,
    /// The list's explicit width; `None` stretches it across the window.
    pub cross: Option<f64>,
    /// Whether every row takes Tab focus.
    pub focusable: bool,
}

impl LeanRows {
    /// Stretched, unfocusable rows with heights from `extent` and item extent 25.
    #[must_use]
    pub fn new(extent: RowExtent) -> Self {
        Self {
            item_extent: 25.0,
            extent,
            cross: None,
            focusable: false,
        }
    }
}

/// Vertical native list of `rows` single-View rows under `root`: one node per row plus
/// the list itself, so 50k rows stay well inside core's node cap. Identities start at
/// `node(base)`; row `i` is `node(base + 1 + i)`. The list grows to fill `root`.
///
/// # Errors
/// Returns identity errors, or a value error when an extent is not a valid length.
pub fn lean_list(
    rows: usize,
    root: NodeId,
    base: usize,
    contents: &LeanRows,
) -> Result<ScrollList, ValueError> {
    let ids = Ids(base);
    let viewport = ids.get(0)?;
    let mut ops = vec![Op::Create {
        id: viewport,
        kind: Kind::View(Props {
            style: Style {
                grow: Some(NonNegative::new(1.0)?),
                width: contents
                    .cross
                    .map(|width| NonNegative::new(width).map(tansy_core::Length::Points))
                    .transpose()?,
                ..Style::default()
            }
            .into(),
            list: Some(Box::new(tansy_core::ListConfig {
                windowed: false,
                axis: tansy_core::ListAxis::Vertical,
                extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(
                    contents.item_extent,
                )?),
                overscan: None,
            })),
            ..Props::default()
        }),
    }];
    let mut row_ids = Vec::with_capacity(rows);
    for row in 0..rows {
        let id = ids.get(1 + row)?;
        row_ids.push(id);
        let shade = u8::try_from(row % 2).unwrap_or(0) * 16;
        let height = NonNegative::new((contents.extent)(row))?;
        ops.extend([
            Op::Create {
                id,
                kind: Kind::View(Props {
                    focusable: contents.focusable,
                    style: Style {
                        height: Some(tansy_core::Length::Points(height)),
                        background: Some(Color::from([240 - shade, 242, 246, 255])),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: viewport,
                child: id,
            },
        ]);
    }
    ops.push(Op::Append {
        parent: root,
        child: viewport,
    });
    Ok(ScrollList {
        batches: ops
            .chunks(tansy_core::MAX_OPS)
            .map(|chunk| Batch {
                version: PROTOCOL_VERSION,
                ops: chunk.to_vec(),
            })
            .collect(),
        viewport,
        content: viewport,
        rows: row_ids,
    })
}

/// Deterministic paragraph for rich row `row`: one to four sentences, so rows wrap
/// to different line counts in a 640-point window.
#[must_use]
pub fn wrapped_text(row: usize) -> String {
    let sentences = 1 + row.wrapping_mul(7919) % 4;
    let mut text = format!("Row {row}.");
    for sentence in 0..sentences {
        text.push_str(if sentence % 2 == 0 {
            " A deterministic sentence that is long enough to wrap in a narrow window."
        } else {
            " Another clause adds a second width so line breaks differ between rows."
        });
    }
    text
}

/// The fixed native `list` with every paragraph replaced by `wrapped_text`: three
/// nodes per row, so 20k rows stay inside core's node cap. Raw text of row `i` is
/// `node(base + 4 + 3 * i)`.
///
/// # Errors
/// Returns invalid identity or constant measurement errors.
pub fn wrapped_list(rows: usize, root: NodeId, base: usize) -> Result<ScrollList, ValueError> {
    let mut shape = list(rows, root, base)?;
    let first_raw = node(base.saturating_add(4))?.get();
    for batch in &mut shape.batches {
        for op in &mut batch.ops {
            if let Op::Create {
                id,
                kind: Kind::Raw(text),
            } = op
                && let Some(offset) = id.get().checked_sub(first_raw)
                && offset % 3 == 0
            {
                *text = wrapped_text(usize::try_from(offset / 3).unwrap_or(usize::MAX));
            }
        }
    }
    Ok(shape)
}

/// Explicit headless accessibility publication measurements; no platform adapter work.
#[cfg(feature = "test-support")]
pub use crate::retained::a11y::measurement::{
    Harness as AccessibilityHarness, Sample as AccessibilitySample,
};

/// Benchmark shape with a scroll target and a raw-text update target.
#[cfg(feature = "test-support")]
pub struct AccessibilityShape {
    /// Batches mounted in order before measurement.
    pub batches: Vec<Batch>,
    /// Raw node in a row near the initial middle position, or the app's usual label.
    pub label: NodeId,
    /// Initial wheel delta to place the viewport near the middle.
    pub middle: f32,
}

/// Builds the D1 native list, labelled `ScrollView` or existing nested app workload.
/// The `ScrollView` has 5,000 semantic row nodes plus its clip (raw strings excluded).
///
/// # Errors
/// Returns invalid benchmark identities or constant dimensions.
#[cfg(feature = "test-support")]
pub fn accessibility_shape(name: &str) -> Result<AccessibilityShape, ValueError> {
    let root = NodeId::new(0)?;
    if name == "app" {
        let viewport = node(0)?;
        let mounted = mount_from(Shape::App, 5_000, viewport, Labels::Distinct, 1)?;
        let mut ops = vec![
            Op::Create {
                id: viewport,
                kind: Kind::View(Props {
                    scroll: Scroll::Vertical,
                    style: Style {
                        grow: Some(NonNegative::new(1.0)?),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: viewport,
            },
        ];
        ops.extend(mounted.batch.ops);
        return Ok(AccessibilityShape {
            batches: vec![Batch {
                version: PROTOCOL_VERSION,
                ops,
            }],
            label: mounted.label,
            middle: -1_000.0,
        });
    }
    let native = name == "list";
    let mut shape = if native {
        list(20_000, root, 0)?
    } else {
        scroll_list(2_500, root, 0)?
    };
    if !native {
        for batch in &mut shape.batches {
            for op in &mut batch.ops {
                if let Op::Create {
                    id,
                    kind: Kind::View(props),
                } = op
                    && *id != shape.viewport
                    && *id != shape.content
                {
                    props.accessibility = Some(Box::new(tansy_core::Accessibility {
                        label: tansy_core::AccessibilityText::new("Labelled row".into())?,
                        ..Default::default()
                    }));
                }
            }
        }
    }
    let row = if native { 10_000 } else { 1_250 };
    Ok(AccessibilityShape {
        batches: shape.batches,
        label: node(4 + 3 * row)?,
        middle: if native { -250_000.0 } else { -31_250.0 },
    })
}

/// A controlled modal field over a fixed 10,000-row list; edits leave list layout cached.
pub struct ModalInput {
    /// List mounting batches followed by the modal mount.
    pub batches: Vec<Batch>,
    /// The controlled field targeted by per-keystroke state requests.
    pub input: NodeId,
}

/// Builds the modal typing benchmark with a 10,000-row native list underneath.
///
/// # Errors
/// Returns identity or constant measurement errors.
pub fn modal_input(root: NodeId) -> Result<ModalInput, ValueError> {
    let mut list = list(10_000, root, 0)?;
    let layer = node(40_000)?;
    let input = node(40_001)?;
    list.batches.push(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: layer,
                kind: Kind::View(Props {
                    layer: Some(Box::new(tansy_core::Layer::Modal(
                        tansy_core::ModalLayer::default(),
                    ))),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: layer,
            },
            Op::Create {
                id: input,
                kind: Kind::TextInput(Box::new(tansy_core::TextInputProps {
                    value: Some(String::new()),
                    ..tansy_core::TextInputProps::default()
                })),
            },
            Op::Append {
                parent: layer,
                child: input,
            },
        ],
    });
    Ok(ModalInput {
        batches: list.batches,
        input,
    })
}

#[cfg(test)]
mod tests {
    use super::{LeanRows, lean_list, uniform_extent, wrapped_list, wrapped_text};
    use crate::headless::{EstimatedApplyError, Headless};
    use std::error::Error;
    use tansy_core::{MAX_NODES, MAX_OPS, NodeId, Op};

    type TestResult = Result<(), Box<dyn Error>>;

    fn created(list: &super::ScrollList) -> usize {
        list.batches
            .iter()
            .flat_map(|batch| &batch.ops)
            .filter(|op| matches!(op, Op::Create { .. }))
            .count()
    }

    #[test]
    fn large_benchmark_lists_fit_core_limits() -> TestResult {
        let root = NodeId::new(0)?;
        let lean = lean_list(50_000, root, 0, &LeanRows::new(uniform_extent))?;
        assert_eq!(created(&lean), 50_001);
        let wrapped = wrapped_list(20_000, root, 0)?;
        assert_eq!(created(&wrapped), 60_001);
        for list in [&lean, &wrapped] {
            assert!(created(list) < MAX_NODES);
            assert!(list.batches.iter().all(|batch| batch.ops.len() <= MAX_OPS));
        }
        Ok(())
    }

    #[test]
    fn wrapped_rows_carry_distinct_deterministic_text() {
        assert_eq!(wrapped_text(3), wrapped_text(3));
        let lengths: std::collections::HashSet<_> =
            (0..8).map(|row| wrapped_text(row).len() / 64).collect();
        assert!(lengths.len() >= 3, "rows wrap to different line counts");
    }

    fn mount(window: &mut Headless, list: &super::ScrollList, estimate: f64) -> TestResult {
        let (final_batch, earlier) = list.batches.split_last().ok_or("a batch")?;
        for batch in earlier {
            window.handle().submit(batch.clone())?;
            window.apply_next()?;
        }
        window.handle().submit(final_batch.clone())?;
        window.apply_next_estimated(list.viewport, estimate)?;
        Ok(())
    }

    #[test]
    fn uniform_estimated_window_is_ready_after_one_continuation() -> TestResult {
        let mut window = Headless::new()?;
        let list = lean_list(2_000, window.root(), 0, &LeanRows::new(uniform_extent))?;
        let before = window.frames();
        mount(&mut window, &list, 25.0)?;
        assert_eq!(window.frames(), before + 1);
        let first = window.list_window(list.viewport).ok_or("list state")?;
        assert!(first.estimated);
        assert_eq!(first.computations, 32, "one frame's shared budget");
        assert_eq!(window.next_frame(), 1);
        assert_eq!(window.next_frame(), 0, "ready after one continuation");
        let ready = window.list_window(list.viewport).ok_or("list state")?;
        // 480 viewport points plus one viewport of overscan below the top.
        assert_eq!(
            (ready.measured, ready.realized, ready.candidates),
            (39, 39, 39)
        );
        assert_eq!(ready.computations, 39);
        Ok(())
    }

    #[test]
    fn zero_cross_estimated_list_never_requests_a_continuation() -> TestResult {
        let mut window = Headless::new()?;
        let list = lean_list(
            100,
            window.root(),
            0,
            &LeanRows {
                cross: Some(0.0),
                focusable: true,
                ..LeanRows::new(uniform_extent)
            },
        )?;
        mount(&mut window, &list, 25.0)?;
        assert_eq!(window.next_frame(), 0);
        window.native_key_frame("tab");
        assert_eq!(window.next_frame(), 0, "focus inside schedules no work");
        let state = window.list_window(list.viewport).ok_or("list state")?;
        assert_eq!(
            (state.realized, state.candidates, state.computations),
            (0, 0, 0)
        );
        Ok(())
    }

    #[test]
    fn estimated_selection_rejects_bad_estimates_and_non_lists() -> TestResult {
        let mut window = Headless::new()?;
        let list = lean_list(10, window.root(), 0, &LeanRows::new(uniform_extent))?;
        for estimate in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.0e9] {
            assert!(matches!(
                window.apply_next_estimated(list.viewport, estimate),
                Err(EstimatedApplyError::Estimate(_))
            ));
        }
        for batch in &list.batches {
            window.handle().submit(batch.clone())?;
        }
        let row = *list.rows.first().ok_or("a row")?;
        assert!(matches!(
            window.apply_next_estimated(row, 25.0),
            Err(EstimatedApplyError::NotList(id)) if id == row
        ));
        let state = window.list_window(list.viewport).ok_or("list state")?;
        assert!(!state.estimated, "the commit applied but stayed fixed");
        assert!(matches!(
            window.apply_next_estimated(list.viewport, 25.0),
            Err(EstimatedApplyError::Apply(_))
        ));
        Ok(())
    }
}
