use crate::{
    overlay::{self, Activity},
    retained::declares_disabled,
    style,
    system_colors::SystemColors,
};
use dekto_core::{Kind, NodeId, NodeKind, NodeRef};
use gpui::TextRun;
use std::ops::Range;

/// One `Text` node and its nested `Text`/raw descendants flattened into styled runs.
/// Runs carry span colour times nested span opacity; the paragraph's own opacity and
/// its ancestors' are applied by the painter, as GPUI applies element opacity.
#[derive(Debug, Clone, Default, PartialEq)]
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
    /// Sorted, disjoint byte ranges of `content` owned by a span declaring
    /// `context_menu`, the paragraph root included.
    pub(crate) context_menu_ranges: Vec<Range<usize>>,
    /// Innermost such `Text` for the range at the same index.
    pub(crate) context_menu_targets: Vec<NodeId>,
    /// Sorted, disjoint byte ranges of `content` in a span whose accessibility state is
    /// `disabled`. The paragraph root's own state is no range: all of its box is disabled.
    pub(crate) disabled_ranges: Vec<Range<usize>>,
    /// Innermost such span for the range at the same index.
    pub(crate) disabled_targets: Vec<NodeId>,
}

struct Span<'a> {
    node: NodeRef<'a>,
    color: gpui::Hsla,
    /// Inherited span by span; `None` is normal.
    weight: Option<dekto_core::FontWeight>,
    /// Inherited like `weight`; `None` is the system family.
    family: Option<dekto_core::FontFamily>,
    /// Inherited like `weight`; `None` is the upright face.
    face: Option<dekto_core::FontStyle>,
    /// Inherited like `weight`; `None` is proportional digits.
    spacing: Option<dekto_core::FontNumericSpacing>,
    /// Inherited whole, so a nested `None` line cancels its parent's.
    decoration: Option<dekto_core::TextDecorationLine>,
    /// Inherited apart from the line, before span opacity; `None` strokes in the run's colour.
    decoration_color: Option<gpui::Hsla>,
    target: Option<NodeId>,
    hover: Option<NodeId>,
    context_menu: Option<NodeId>,
    disabled: Option<NodeId>,
    opacity: f32,
}

/// Builds the paragraph rooted at `node` with no node hovered or pressed, in the
/// measured Light colours.
#[cfg(test)]
pub(crate) fn paragraph(node: NodeRef<'_>) -> Paragraph {
    styled(
        node,
        &crate::fonts::SessionFonts::default(),
        crate::selection_colors::TextInks::LIGHT.label,
        &SystemColors::measured(dekto_core::ColorScheme::Light),
        |_| Activity::IDLE,
    )
}

/// Builds the paragraph rooted at `node`, drawing each span with the effective style of
/// its `activity`, which is asked only of spans that declare an overlay. A span with no
/// colour takes its parent span's; the root, which has none to inherit, takes `ink`,
/// the window's label colour, so only the root of an unset chain follows the system
/// and an explicit ancestor colour, black included, always wins. A colour pair and a
/// system colour's name draw as `system`, the window's colours, has them. A span's family
/// resolves through `fonts`, the session's declared families, as `style::font` does.
/// Hidden spans contribute nothing; the walk uses an explicit stack, so nesting depth
/// costs heap, not native stack.
pub(crate) fn styled(
    node: NodeRef<'_>,
    fonts: &crate::fonts::SessionFonts,
    ink: gpui::Hsla,
    system: &SystemColors,
    activity: impl Fn(NodeId) -> Activity,
) -> Paragraph {
    let mut paragraph = Paragraph::default();
    let paragraph_id = node.id();
    let mut pending = vec![Span {
        node,
        color: ink,
        weight: None,
        family: None,
        face: None,
        spacing: None,
        decoration: None,
        decoration_color: None,
        target: None,
        hover: None,
        context_menu: None,
        disabled: None,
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
                    .map_or(span.color, |color| style::resolve(color, system));
                let weight =
                    overlay::field(props, active, |style| style.font_weight).or(span.weight);
                let family =
                    overlay::field(props, active, |style| style.font_family).or(span.family);
                let face = overlay::field(props, active, |style| style.font_style).or(span.face);
                let spacing = overlay::field(props, active, |style| style.font_numeric_spacing)
                    .or(span.spacing);
                let decoration = overlay::field(props, active, |style| style.text_decoration_line)
                    .or(span.decoration);
                let decoration_color =
                    overlay::field(props, active, |style| style.text_decoration_color)
                        .map(|color| style::resolve(color, system))
                        .or(span.decoration_color);
                let target = innermost(props.press, node.id(), span.target);
                let context_menu = innermost(props.context_menu, node.id(), span.context_menu);
                let disabled = innermost(
                    node.id() != paragraph_id && declares_disabled(props),
                    node.id(),
                    span.disabled,
                );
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
                                .map_or(1.0, dekto_core::Opacity::get),
                        )
                };
                pending.extend(node.children().rev().map(|child| Span {
                    node: child,
                    color,
                    weight,
                    family,
                    face,
                    spacing,
                    decoration,
                    decoration_color,
                    target,
                    hover,
                    context_menu,
                    disabled,
                    opacity,
                }));
            }
            NodeKind::Element(Kind::Raw(content)) => paragraph.push_run(&span, content, fonts),
            NodeKind::Root
            | NodeKind::Element(
                Kind::View(_)
                | Kind::TextInput(_)
                | Kind::Image(_)
                | Kind::ActivityIndicator(_)
                | Kind::Slider(_)
                | Kind::Stepper(_),
            ) => {
                unreachable!("core enforces text children")
            }
        }
    }
    paragraph
}

impl Paragraph {
    /// Appends one raw run drawn as `span`, and its range to every interest the span
    /// carries.
    fn push_run(&mut self, span: &Span<'_>, content: &str, fonts: &crate::fonts::SessionFonts) {
        let start = self.content.len();
        self.content.push_str(content);
        let (underline, strikethrough) = style::decorations(
            span.decoration,
            span.decoration_color
                .map(|color| color.opacity(span.opacity)),
        );
        // The oracle's probe replaces every declared stroke with its own underline.
        #[cfg(test)]
        let (underline, strikethrough) = crate::tests::probe::strokes(underline, strikethrough);
        self.runs.push(TextRun {
            len: content.len(),
            color: span.color.opacity(span.opacity),
            font: style::font(fonts, span.family, span.weight, span.face, span.spacing),
            background_color: None,
            underline,
            strikethrough,
        });
        let range = start..self.content.len();
        let interests = [
            (span.target, &mut self.ranges, &mut self.targets),
            (span.hover, &mut self.hover_ranges, &mut self.hover_targets),
            (
                span.context_menu,
                &mut self.context_menu_ranges,
                &mut self.context_menu_targets,
            ),
            (
                span.disabled,
                &mut self.disabled_ranges,
                &mut self.disabled_targets,
            ),
        ];
        for (target, ranges, targets) in interests {
            if let Some(target) = target {
                ranges.push(range.clone());
                targets.push(target);
            }
        }
    }
}

/// `node` when it declares the interest itself, else the enclosing span that does.
fn innermost(declares: bool, node: NodeId, enclosing: Option<NodeId>) -> Option<NodeId> {
    if declares { Some(node) } else { enclosing }
}
