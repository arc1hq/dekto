//! Deterministic benchmark trees, shared by `render_timing`, the differential tests and
//! the memory test so they all measure the same shapes.
use dekto_core::{
    Batch, Color, Edges, Kind, NodeId, NonNegative, Op, Overlay, PROTOCOL_VERSION, Patch, Props,
    PropsPatch, Scroll, Style, ValueError,
};
use std::{cell::Cell, rc::Rc};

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
    NodeId::new(offset.saturating_add(dekto_core::FIRST_NODE_ID))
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
        background: Some(Color::from([230, 236, 255 - shade, 255]).into()),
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
                        background: Some(Color::from([shade, 64, 128, 255]).into()),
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

/// Positioned-row distribution in the paint-culling benchmark.
#[derive(Clone, Copy, Debug)]
pub enum PositionedRows {
    /// Every row participates in flow.
    Plain,
    /// Only the middle row is pinned to the content's top right.
    OneAbsolute,
    /// Every hundredth row is pinned to the content's top right.
    ManyAbsolute,
}

/// Builds the scroll benchmark with positioned rows, preserving identities and tree order.
///
/// # Errors
/// Returns an identity or numeric value error if the requested shape cannot be represented.
pub fn position_list(
    rows: usize,
    root: NodeId,
    mode: PositionedRows,
) -> Result<ScrollList, ValueError> {
    let mut list = scroll_list(rows, root, 0)?;
    let targets: std::collections::HashSet<_> = list
        .rows
        .iter()
        .enumerate()
        .filter(|(index, _)| match mode {
            PositionedRows::Plain => false,
            PositionedRows::OneAbsolute => *index == rows / 2,
            PositionedRows::ManyAbsolute => index % 100 == 0,
        })
        .map(|(_, &id)| id)
        .collect();
    let zero = dekto_core::SignedLength::Points(dekto_core::Finite::new(0.0)?);
    for batch in &mut list.batches {
        for operation in &mut batch.ops {
            if let Op::Create {
                id,
                kind: Kind::View(props),
            } = operation
                && targets.contains(id)
            {
                let mut style = (*props.style).clone();
                style.position = Some(dekto_core::Position::Absolute);
                style.inset = Some(Edges {
                    top: zero,
                    right: zero,
                    bottom: dekto_core::SignedLength::Auto,
                    left: dekto_core::SignedLength::Auto,
                });
                props.style = style.into();
            }
        }
    }
    Ok(list)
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
                background: Some(HOVER_BACKGROUND.into()),
                ..Style::default()
            },
            pressed: Style {
                background: Some(PRESSED_BACKGROUND.into()),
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
                        background: Some(Color::from([240 - shade, 242, 246, 255]).into()),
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
        .chunks(dekto_core::MAX_OPS)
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

/// How a `wrap_grid` places its tiles. Both put every tile in the same place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridLayout {
    /// One content row that wraps its tiles onto lines (`flex_wrap: wrap`).
    Wrap,
    /// A column of single-line rows of `GRID_COLUMNS` tiles each: the grid an app built
    /// before wrapping existed.
    Rows,
}

impl GridLayout {
    /// Stable lowercase name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Wrap => "wrap",
            Self::Rows => "rows",
        }
    }
}

/// Tiles per line of a `wrap_grid` in a 640pt window: ten 60pt tiles and nine 4pt gaps
/// take 636pt, and an eleventh would need 700pt.
pub const GRID_COLUMNS: usize = 10;

/// Builds a window-filling vertical scroll container whose content holds `tiles` 60 by
/// 40pt tiles, 4pt apart on both axes, laid out by `layout`. Tile `i` sits at
/// `(64 * (i % GRID_COLUMNS), 44 * (i / GRID_COLUMNS))` in the content either way.
/// `ScrollList::rows` holds the tiles in order. Identities start at `node(0)` and
/// increase in creation order.
///
/// # Errors
/// Returns an identity error when the identities leave the JS identity range.
pub fn wrap_grid(tiles: usize, root: NodeId, layout: GridLayout) -> Result<ScrollList, ValueError> {
    let mut created = 0;
    let mut fresh = || {
        created += 1;
        node(created - 1)
    };
    let (viewport, content) = (fresh()?, fresh()?);
    let gap = Some(NonNegative::new(4.0)?);
    let line = |wrap| Style {
        direction: Some(dekto_core::Direction::Row),
        flex_wrap: wrap,
        gap,
        ..Style::default()
    };
    let content_style = Style {
        shrink: Some(NonNegative::new(0.0)?),
        ..match layout {
            GridLayout::Wrap => line(Some(dekto_core::FlexWrap::Wrap)),
            GridLayout::Rows => Style {
                gap,
                ..Style::default()
            },
        }
    };
    let viewport_style = Style {
        grow: Some(NonNegative::new(1.0)?),
        ..Style::default()
    };
    let mut ops = vec![
        Op::Create {
            id: viewport,
            kind: Kind::View(Props {
                style: viewport_style.into(),
                scroll: Scroll::Vertical,
                ..Props::default()
            }),
        },
        Op::Create {
            id: content,
            kind: Kind::View(Props {
                style: content_style.into(),
                ..Props::default()
            }),
        },
    ];
    let mut tile_ids = Vec::with_capacity(tiles);
    let mut parent = content;
    for tile in 0..tiles {
        if layout == GridLayout::Rows && tile % GRID_COLUMNS == 0 {
            parent = fresh()?;
            ops.extend(view_in(parent, line(None), content));
        }
        let id = fresh()?;
        tile_ids.push(id);
        let shade = u8::try_from(tile % 8).unwrap_or(0) * 24;
        let tile_style = Style {
            width: Some(dekto_core::Length::Points(NonNegative::new(60.0)?)),
            height: Some(dekto_core::Length::Points(NonNegative::new(40.0)?)),
            background: Some(Color::from([shade, 120, 200, 255]).into()),
            ..Style::default()
        };
        ops.extend(view_in(id, tile_style, parent));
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
        .chunks(dekto_core::MAX_OPS)
        .map(|chunk| Batch {
            version: PROTOCOL_VERSION,
            ops: chunk.to_vec(),
        })
        .collect();
    Ok(ScrollList {
        batches,
        viewport,
        content,
        rows: tile_ids,
    })
}

/// Creates View `id` styled `style` and appends it to `parent`.
fn view_in(id: NodeId, style: Style, parent: NodeId) -> [Op; 2] {
    [
        Op::Create {
            id,
            kind: Kind::View(Props {
                style: style.into(),
                ..Props::default()
            }),
        },
        Op::Append { parent, child: id },
    ]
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
                    props.list = Some(Box::new(dekto_core::ListConfig {
                        outline: false,
                        row_metadata: dekto_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: false,
                        axis: dekto_core::ListAxis::Vertical,
                        extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(25.0)?),
                        overscan: None,
                        stick_to_end: false,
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
                    .map(|width| NonNegative::new(width).map(dekto_core::Length::Points))
                    .transpose()?,
                ..Style::default()
            }
            .into(),
            list: Some(Box::new(dekto_core::ListConfig {
                outline: false,
                row_metadata: dekto_core::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: false,
                axis: dekto_core::ListAxis::Vertical,
                extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(
                    contents.item_extent,
                )?),
                overscan: None,
                stick_to_end: false,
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
                    focusable: contents.focusable.into(),
                    style: Style {
                        height: Some(dekto_core::Length::Points(height)),
                        background: Some(Color::from([240 - shade, 242, 246, 255]).into()),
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
            .chunks(dekto_core::MAX_OPS)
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
                    props.accessibility = Some(Box::new(dekto_core::Accessibility {
                        label: dekto_core::AccessibilityText::new("Labelled row".into())?,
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
                    view: dekto_core::Layer::Modal(dekto_core::ModalLayer::default()).into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: layer,
            },
            Op::Create {
                id: input,
                kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                    value: Some(String::new()),
                    ..dekto_core::TextInputProps::default()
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

/// How a windowed benchmark list sizes its logical rows.
#[derive(Clone, Copy, Debug)]
pub enum WindowedExtent {
    /// Every row takes this fixed `item_extent`, so native stores nothing per row.
    Fixed(f64),
    /// Rows measure `extent(row)` points; rows never measured take `estimate`.
    Measured {
        /// The list's `estimated_item_extent`.
        estimate: f64,
        /// Each mounted row's explicit height, by logical row at mount time.
        extent: RowExtent,
    },
}

/// A windowed native list declared with logical rows and none mounted, beside the
/// scripted responder that mounts the rows native asks for.
pub struct WindowedList {
    /// Creates the list, attaches it to the root and declares its rows at revision 1.
    pub batch: Batch,
    /// The list view.
    pub list: NodeId,
    /// Answers the list's range requests with the mount batches JS would commit.
    pub responder: WindowedResponder,
}

/// Builds `lists` vertical windowed lists of `count` logical rows each, none mounted,
/// that share `root`'s space. List `i` is `node(base + i)`. Their responders share one
/// row identity allocator starting at `node(base + lists)`, so identities rise across
/// the surface as core requires, and none is reused. Submit every list's batch before
/// applying any answer.
///
/// # Errors
/// Returns identity errors, or a value error for an invalid extent or a count above
/// the protocol's logical row cap.
pub fn windowed_lists(
    count: u32,
    lists: usize,
    root: NodeId,
    base: usize,
    extent: WindowedExtent,
) -> Result<Vec<WindowedList>, ValueError> {
    let identities = Rc::new(Cell::new(base.saturating_add(lists)));
    (0..lists)
        .map(|list| {
            windowed_list(
                count,
                root,
                node(base.saturating_add(list))?,
                extent,
                &identities,
            )
        })
        .collect()
}

fn windowed_list(
    count: u32,
    root: NodeId,
    list: NodeId,
    extent: WindowedExtent,
    identities: &Rc<Cell<usize>>,
) -> Result<WindowedList, ValueError> {
    let (config_extent, row_extent): (dekto_core::ListExtent, RowExtent) = match extent {
        WindowedExtent::Fixed(item_extent) => (
            dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(item_extent)?),
            uniform_extent,
        ),
        WindowedExtent::Measured { estimate, extent } => (
            dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(estimate)?),
            extent,
        ),
    };
    let fixed = match extent {
        WindowedExtent::Fixed(item_extent) => Some(item_extent),
        WindowedExtent::Measured { .. } => None,
    };
    let declare = dekto_core::ListRowsRequest::new(
        list,
        1,
        count,
        Box::new([]),
        Box::new([dekto_core::ListSplice {
            at: 0,
            remove: 0,
            insert: count,
        }]),
    )?;
    let batch = Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: list,
                kind: Kind::View(Props {
                    style: Style {
                        grow: Some(NonNegative::new(1.0)?),
                        ..Style::default()
                    }
                    .into(),
                    list: Some(Box::new(dekto_core::ListConfig {
                        outline: false,
                        row_metadata: dekto_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: true,
                        axis: dekto_core::ListAxis::Vertical,
                        extent: config_extent,
                        overscan: None,
                        stick_to_end: false,
                    })),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: list,
            },
            Op::ListRows(Box::new(declare)),
        ],
    };
    Ok(WindowedList {
        batch,
        list,
        responder: WindowedResponder {
            list,
            fixed,
            extent: row_extent,
            revision: 1,
            count,
            mounted: Vec::new(),
            identities: identities.clone(),
            pending: None,
            held: false,
            stats: ResponderStats::default(),
        },
    })
}

/// Counts kept by a `WindowedResponder`; posts and deliveries are separate because
/// native may post many requests while JS is busy and JS sees only the latest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResponderStats {
    /// `list_range` events native posted for this list.
    pub posts: usize,
    /// Requests JS took: the latest pending one, each time JS was free to take it.
    pub deliveries: usize,
    /// Deliveries answered with a mount batch; the rest were stale, out of range or
    /// equal to the committed window, and JS commits nothing for them.
    pub answers: usize,
    /// Row views created by answers.
    pub created: usize,
    /// Row views destroyed by answers.
    pub destroyed: usize,
}

/// One mounted row: its logical index and its view.
#[derive(Clone, Copy, Debug)]
struct MountedRow {
    row: u32,
    id: NodeId,
}

/// In-process stand-in for the JS windowed `List`: it keeps the latest posted
/// `list_range` as the `range` latest channel does, and answers it with what JS would
/// commit, in one batch: row creates and destroys plus one `list_rows` at the same
/// revision mounting exactly `start..end` and the pin. While held it answers nothing,
/// as JS does while its thread is busy.
pub struct WindowedResponder {
    list: NodeId,
    /// The fixed item extent, which every row's explicit height then matches.
    fixed: Option<f64>,
    extent: RowExtent,
    revision: u64,
    count: u32,
    /// Mounted rows in ascending logical order, which is also their child order.
    mounted: Vec<MountedRow>,
    /// Offset of the next row identity, shared by the responders of one surface.
    identities: Rc<Cell<usize>>,
    pending: Option<dekto_core::ListRange>,
    held: bool,
    stats: ResponderStats,
}

impl WindowedResponder {
    /// Records every `list_range` event for this list; a later one replaces an
    /// undelivered earlier one. Events for other nodes are ignored.
    pub fn observe(&mut self, events: &[dekto_core::Event]) {
        for event in events {
            if let dekto_core::EventKind::ListRange(range) = event.kind
                && event.node == self.list
            {
                self.stats.posts += 1;
                self.pending = Some(range);
            }
        }
    }

    /// Holds or releases the responder. A held responder delivers nothing and keeps
    /// only the latest posted request.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Whether a posted request waits for delivery.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Takes the pending request, unless held, and returns the batch JS would commit
    /// for it. Returns `None` when held, when nothing is pending, and for a delivered
    /// request JS ignores: another revision, a range or pin past the count, or a
    /// window equal to the committed one.
    ///
    /// # Errors
    /// Returns an identity error when row identities leave the JS identity range.
    pub fn answer(&mut self) -> Result<Option<Batch>, ValueError> {
        if self.held {
            return Ok(None);
        }
        let Some(range) = self.pending.take() else {
            return Ok(None);
        };
        self.stats.deliveries += 1;
        if range.revision() != self.revision
            || range.end() > self.count
            || range.focus().is_some_and(|pin| pin >= self.count)
        {
            return Ok(None);
        }
        let mut desired: Vec<u32> = (range.start()..range.end()).collect();
        if let Some(pin) = range.focus()
            && !(range.start()..range.end()).contains(&pin)
        {
            desired.insert(desired.partition_point(|&row| row < pin), pin);
        }
        if desired.len() == self.mounted.len()
            && desired
                .iter()
                .zip(&self.mounted)
                .all(|(&row, mounted)| row == mounted.row)
        {
            return Ok(None);
        }
        self.mount(&desired).map(Some)
    }

    /// The batch that mounts exactly `desired`, ascending logical rows, committed to
    /// the responder's state only when the whole batch was built.
    fn mount(&mut self, desired: &[u32]) -> Result<Batch, ValueError> {
        let mut ops = Vec::new();
        let mut destroyed = 0;
        let mut destroy = |ops: &mut Vec<Op>, id: NodeId| {
            ops.extend([
                Op::Remove {
                    parent: self.list,
                    child: id,
                },
                Op::Destroy { id },
            ]);
            destroyed += 1;
        };
        // Each desired row with its kept view, or `None` when it must be created.
        let mut next: Vec<(u32, Option<NodeId>)> = Vec::with_capacity(desired.len());
        let mut old = self.mounted.iter().peekable();
        for &row in desired {
            while let Some(mounted) = old.next_if(|mounted| mounted.row < row) {
                destroy(&mut ops, mounted.id);
            }
            next.push((
                row,
                old.next_if(|mounted| mounted.row == row)
                    .map(|kept| kept.id),
            ));
        }
        for mounted in old {
            destroy(&mut ops, mounted.id);
        }
        // Back to front, each new row goes before its successor, so creation order
        // never depends on later inserts.
        let mut successor = None;
        let mut identity = self.identities.get();
        let mut created = 0;
        let mut mounted = Vec::with_capacity(next.len());
        for &(row, kept) in next.iter().rev() {
            let id = if let Some(id) = kept {
                id
            } else {
                let id = node(identity)?;
                identity = identity.saturating_add(1);
                ops.push(Op::Create {
                    id,
                    kind: Kind::View(self.row_props(row)?),
                });
                ops.push(match successor {
                    Some(before) => Op::Insert {
                        parent: self.list,
                        child: id,
                        before,
                    },
                    None => Op::Append {
                        parent: self.list,
                        child: id,
                    },
                });
                created += 1;
                id
            };
            successor = Some(id);
            mounted.push(MountedRow { row, id });
        }
        mounted.reverse();
        let request = dekto_core::ListRowsRequest::new(
            self.list,
            self.revision,
            self.count,
            runs(&mounted),
            Box::new([]),
        )?;
        ops.push(Op::ListRows(Box::new(request)));
        self.mounted = mounted;
        self.identities.set(identity);
        self.stats.created += created;
        self.stats.destroyed += destroyed;
        self.stats.answers += 1;
        Ok(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
    }

    /// The data edit JS commits when `rows` rows are prepended: the next revision, one
    /// splice at 0, and the mounted window mapped through it, with no row view changed.
    ///
    /// # Errors
    /// Returns a value error, leaving the responder unchanged, when the new count
    /// exceeds the protocol's logical row cap.
    pub fn prepend(&mut self, rows: u32) -> Result<Batch, ValueError> {
        let shifted = |row: u32| row.saturating_add(rows);
        let runs: Vec<dekto_core::ListRun> = runs(&self.mounted)
            .iter()
            .map(|run| dekto_core::ListRun {
                start: shifted(run.start),
                count: run.count,
            })
            .collect();
        let request = dekto_core::ListRowsRequest::new(
            self.list,
            self.revision + 1,
            self.count.saturating_add(rows),
            runs.into_boxed_slice(),
            Box::new([dekto_core::ListSplice {
                at: 0,
                remove: 0,
                insert: rows,
            }]),
        )?;
        self.revision = request.revision();
        self.count = request.count();
        for mounted in &mut self.mounted {
            mounted.row = shifted(mounted.row);
        }
        Ok(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::ListRows(Box::new(request))],
        })
    }

    /// Mounted row views in logical order, which is their child order.
    pub fn mounted(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.mounted.iter().map(|mounted| mounted.id)
    }

    /// Logical index of the first mounted row.
    #[must_use]
    pub fn first_mounted(&self) -> Option<u32> {
        self.mounted.first().map(|mounted| mounted.row)
    }

    /// The committed logical count.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Counts so far.
    #[must_use]
    pub fn stats(&self) -> ResponderStats {
        self.stats
    }

    fn row_props(&self, row: u32) -> Result<Props, ValueError> {
        let index = usize::try_from(row).unwrap_or(usize::MAX);
        let height = self.fixed.unwrap_or_else(|| (self.extent)(index));
        let shade = u8::from(row % 2 == 1) * 16;
        Ok(Props {
            style: Style {
                height: Some(dekto_core::Length::Points(NonNegative::new(height)?)),
                background: Some(Color::from([240 - shade, 242, 246, 255]).into()),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        })
    }
}

/// `mounted` rows as ascending runs of consecutive logical indices.
fn runs(mounted: &[MountedRow]) -> Box<[dekto_core::ListRun]> {
    let mut runs: Vec<dekto_core::ListRun> = Vec::new();
    for mounted in mounted {
        match runs.last_mut() {
            Some(run) if run.start + run.count == mounted.row => run.count += 1,
            _ => runs.push(dekto_core::ListRun {
                start: mounted.row,
                count: 1,
            }),
        }
    }
    runs.into_boxed_slice()
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
