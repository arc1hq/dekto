use crate::{
    overlay::{self, Activity},
    style,
};
use gpui::{Font, TextRun, black};
use std::ops::Range;
use tansy_core::{Kind, NodeId, NodeKind, NodeRef};

/// One `Text` node and its nested `Text`/raw descendants flattened into styled runs.
/// Runs carry span colour times nested span opacity; the paragraph's own opacity and
/// its ancestors' are applied by the painter, as GPUI applies element opacity.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Paragraph {
    pub(crate) content: String,
    pub(crate) runs: Vec<TextRun>,
    /// Sorted, disjoint byte ranges of `content` owned by a pressable span.
    pub(crate) ranges: Vec<Range<usize>>,
    /// Innermost pressable `Text` for the range at the same index.
    pub(crate) targets: Vec<NodeId>,
    /// Sorted, disjoint byte ranges of `content` owned by a span that hover can change,
    /// one with a hover overlay or a cursor (`overlay::hover_relevant`).
    pub(crate) hover_ranges: Vec<Range<usize>>,
    /// Innermost such span for the range at the same index.
    pub(crate) hover_targets: Vec<NodeId>,
}

struct Span<'a> {
    node: NodeRef<'a>,
    color: gpui::Hsla,
    weight: gpui::FontWeight,
    target: Option<NodeId>,
    hover: Option<NodeId>,
    opacity: f32,
}

/// Builds the paragraph rooted at `node` with no node hovered or pressed.
#[cfg(test)]
pub(crate) fn paragraph(node: NodeRef<'_>) -> Paragraph {
    styled(node, |_| Activity::IDLE)
}

/// Builds the paragraph rooted at `node`, drawing each span with the effective style of
/// its `activity`, which is asked only of spans that declare an overlay. Hidden spans
/// contribute nothing; the walk uses an explicit stack, so nesting depth costs heap,
/// not native stack.
pub(crate) fn styled(node: NodeRef<'_>, activity: impl Fn(NodeId) -> Activity) -> Paragraph {
    let mut paragraph = Paragraph {
        content: String::new(),
        runs: Vec::new(),
        ranges: Vec::new(),
        targets: Vec::new(),
        hover_ranges: Vec::new(),
        hover_targets: Vec::new(),
    };
    let paragraph_id = node.id();
    let mut pending = vec![Span {
        node,
        color: black(),
        weight: gpui::FontWeight::NORMAL,
        target: None,
        hover: None,
        opacity: 1.0,
    }];
    while let Some(span) = pending.pop() {
        let node = span.node;
        match node.kind() {
            NodeKind::Element(Kind::Text(props)) => {
                if props.hidden {
                    continue;
                }
                let active = if overlay::has_overlays(props) {
                    activity(node.id())
                } else {
                    Activity::IDLE
                };
                let color = overlay::field(props, active, |style| style.color)
                    .map_or(span.color, style::color);
                let weight = overlay::field(props, active, |style| style.font_weight)
                    .map_or(span.weight, |value| style::weight(Some(value)));
                let target = if props.press {
                    Some(node.id())
                } else {
                    span.target
                };
                // The paragraph itself is hovered through its own region, not a range.
                let hover = if node.id() != paragraph_id && overlay::hover_relevant(props) {
                    Some(node.id())
                } else {
                    span.hover
                };
                let opacity = if node.id() == paragraph_id {
                    span.opacity
                } else {
                    span.opacity
                        * style::number(
                            overlay::field(props, active, |style| style.opacity)
                                .map_or(1.0, tansy_core::Opacity::get),
                        )
                };
                pending.extend(node.children().rev().map(|child| Span {
                    node: child,
                    color,
                    weight,
                    target,
                    hover,
                    opacity,
                }));
            }
            NodeKind::Element(Kind::Raw(content)) => {
                let start = paragraph.content.len();
                paragraph.content.push_str(content);
                paragraph.runs.push(TextRun {
                    len: content.len(),
                    color: span.color.opacity(span.opacity),
                    font: Font {
                        weight: span.weight,
                        ..Default::default()
                    },
                    #[cfg(test)]
                    underline: crate::tests::probe::underline(),
                    ..Default::default()
                });
                if let Some(target) = span.target {
                    paragraph.ranges.push(start..paragraph.content.len());
                    paragraph.targets.push(target);
                }
                if let Some(hover) = span.hover {
                    paragraph.hover_ranges.push(start..paragraph.content.len());
                    paragraph.hover_targets.push(hover);
                }
            }
            NodeKind::Root
            | NodeKind::Element(
                Kind::View(_)
                | Kind::TextInput(_)
                | Kind::Image(_)
                | Kind::ActivityIndicator(_)
                | Kind::Slider(_),
            ) => {
                unreachable!("core enforces text children")
            }
        }
    }
    paragraph
}
