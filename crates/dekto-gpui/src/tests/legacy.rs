//! The element renderer this crate shipped before the retained renderer, kept as a
//! differential oracle: it maps the whole tree into GPUI `div`s every frame. Its
//! paragraphs are GPUI's `StyledText` without that element's measurement cache (`text`).
use crate::{paragraph::paragraph, style};
use dekto_core::{self as core, Event, EventKind, Kind, NodeId, NodeKind, NodeRef, Tree};
use gpui::{
    AlignContent, AlignItems, AnyElement, ClickEvent, Context, Display, FlexDirection, FlexWrap,
    JustifyContent, Length, MouseButton, StyleRefinement, TextAlign, TextStyleRefinement, Window,
    black, div, prelude::*, px, relative,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

mod text;

type EventSink = Rc<dyn Fn(Event, &mut gpui::App)>;

thread_local! {
    /// Text layouts of the last legacy frame by paragraph, for comparing wrapped lines.
    static LAYOUTS: RefCell<HashMap<NodeId, text::Layout>> = RefCell::new(HashMap::new());
}

/// The text layout the legacy renderer painted for paragraph `node` in its last frame.
pub(super) fn text_layout(node: NodeId) -> Option<text::Layout> {
    LAYOUTS.with(|layouts| layouts.borrow().get(&node).cloned())
}

pub(super) struct LegacySurface {
    pub(super) tree: Tree,
    pub(super) root: NodeId,
    pub(super) background: core::Color,
    /// Set by the first rejected batch; later batches are ignored, as on `Surface`.
    pub(super) failed: bool,
    pub(super) event: Rc<dyn Fn(Event)>,
}

fn length(value: Option<core::Length>) -> Length {
    match value {
        None | Some(core::Length::Auto) => Length::Auto,
        Some(core::Length::Points(value)) => px(style::number(value.get())).into(),
        Some(core::Length::Percent(value)) => relative(style::number(value.get() / 100.0)).into(),
    }
}

/// The tests that render through it stay in Light.
fn light(color: core::ColorValue) -> gpui::Hsla {
    style::resolve(
        color,
        &crate::system_colors::SystemColors::measured(core::ColorScheme::Light),
    )
}

pub(super) fn text(style: &core::Style) -> TextStyleRefinement {
    TextStyleRefinement {
        color: Some(style.color.map_or_else(black, light)),
        font_size: Some(
            px(style::number(
                style.font_size.map_or(14.0, core::NonNegative::get),
            ))
            .into(),
        ),
        font_weight: Some(style::weight(style.font_weight)),
        font_family: Some(
            style::font(
                &crate::fonts::SessionFonts::default(),
                style.font_family,
                None,
                None,
                None,
            )
            .family,
        ),
        font_style: Some(style::font_of(&crate::fonts::SessionFonts::default(), style).style),
        font_features: Some(style::font_of(&crate::fonts::SessionFonts::default(), style).features),
        line_height: Some(style.line_height.map_or_else(
            || relative(1.2),
            |value| px(style::number(value.get())).into(),
        )),
        text_align: Some(match style.text_align {
            None | Some(core::TextAlign::Start) => TextAlign::Left,
            Some(core::TextAlign::Center) => TextAlign::Center,
            Some(core::TextAlign::End) => TextAlign::Right,
        }),
        ..Default::default()
    }
}

/// One margin edge as GPUI's element renderer takes it: points, or GPUI's auto margin.
fn margin_edge(edge: core::MarginEdge) -> Length {
    match edge {
        core::MarginEdge::Points(value) => px(style::number(value.get())).into(),
        core::MarginEdge::Auto => Length::Auto,
    }
}

/// The element style of a node with `style`. `wraps` is whether its kind may wrap its
/// children, as `retained::layout::Flow` decides: a wrapping container packs its lines
/// as its `align_content` says, at its cross start by default.
pub(super) fn layout(style: &core::Style, wraps: bool) -> StyleRefinement {
    let wrapping = wraps && style.flex_wrap == Some(core::FlexWrap::Wrap);
    let mut result = StyleRefinement {
        display: Some(Display::Flex),
        flex_direction: Some(match style.direction {
            Some(core::Direction::Row) => FlexDirection::Row,
            None | Some(core::Direction::Column) => FlexDirection::Column,
        }),
        justify_content: Some(match style.justify {
            None | Some(core::Justify::Start) => JustifyContent::FlexStart,
            Some(core::Justify::Center) => JustifyContent::Center,
            Some(core::Justify::End) => JustifyContent::FlexEnd,
            Some(core::Justify::SpaceBetween) => JustifyContent::SpaceBetween,
            Some(core::Justify::SpaceAround) => JustifyContent::SpaceAround,
            Some(core::Justify::SpaceEvenly) => JustifyContent::SpaceEvenly,
        }),
        align_items: Some(match style.align {
            None | Some(core::Align::Stretch) => AlignItems::Stretch,
            Some(core::Align::Start) => AlignItems::FlexStart,
            Some(core::Align::Center) => AlignItems::Center,
            Some(core::Align::End) => AlignItems::FlexEnd,
        }),
        align_self: match style.align_self {
            None | Some(core::AlignSelf::Auto) => None,
            Some(core::AlignSelf::Start) => Some(AlignItems::FlexStart),
            Some(core::AlignSelf::Center) => Some(AlignItems::Center),
            Some(core::AlignSelf::End) => Some(AlignItems::FlexEnd),
            Some(core::AlignSelf::Stretch) => Some(AlignItems::Stretch),
        },
        aspect_ratio: style.aspect_ratio.map(|ratio| style::number(ratio.get())),
        align_content: wrapping.then_some(match style.align_content {
            None | Some(core::AlignContent::Start) => AlignContent::FlexStart,
            Some(core::AlignContent::Center) => AlignContent::Center,
            Some(core::AlignContent::End) => AlignContent::FlexEnd,
            Some(core::AlignContent::Stretch) => AlignContent::Stretch,
            Some(core::AlignContent::SpaceBetween) => AlignContent::SpaceBetween,
            Some(core::AlignContent::SpaceAround) => AlignContent::SpaceAround,
            Some(core::AlignContent::SpaceEvenly) => AlignContent::SpaceEvenly,
        }),
        flex_wrap: Some(if wrapping {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        }),
        flex_grow: Some(style::number(
            style.grow.map_or(0.0, core::NonNegative::get),
        )),
        flex_shrink: Some(style::number(
            style.shrink.map_or(1.0, core::NonNegative::get),
        )),
        flex_basis: Some(length(style.basis)),
        background: style.background.map(|color| light(color).into()),
        border_color: style.border_color.map(light),
        border_style: Some(match style.border_style {
            None | Some(core::BorderStyle::Solid) => gpui::BorderStyle::Solid,
            Some(core::BorderStyle::Dashed) => gpui::BorderStyle::Dashed,
        }),
        opacity: Some(style::number(style.opacity.map_or(1.0, core::Opacity::get))),
        box_shadow: Some(style.shadow.iter().filter_map(style::shadow).collect()),
        ..Default::default()
    };
    result.size.width = Some(length(style.width));
    result.size.height = Some(length(style.height));
    result.min_size.width = Some(length(style.min_width));
    result.min_size.height = Some(length(style.min_height));
    result.max_size.width = Some(length(style.max_width));
    result.max_size.height = Some(length(style.max_height));
    let gap = |specific: Option<core::NonNegative>| {
        px(style::number(
            specific.or(style.gap).map_or(0.0, core::NonNegative::get),
        ))
        .into()
    };
    result.gap.width = Some(gap(style.column_gap));
    result.gap.height = Some(gap(style.row_gap));
    if let Some(edges) = style.padding {
        result.padding.top = Some(px(style::number(edges.top.get())).into());
        result.padding.right = Some(px(style::number(edges.right.get())).into());
        result.padding.bottom = Some(px(style::number(edges.bottom.get())).into());
        result.padding.left = Some(px(style::number(edges.left.get())).into());
    }
    if let Some(edges) = style.margin {
        result.margin.top = Some(margin_edge(edges.top));
        result.margin.right = Some(margin_edge(edges.right));
        result.margin.bottom = Some(margin_edge(edges.bottom));
        result.margin.left = Some(margin_edge(edges.left));
    }
    let points = |value: core::NonNegative| Some(px(style::number(value.get())).into());
    let zero = core::NonNegative::ZERO;
    let widths = style.border_width.unwrap_or(core::Edges::all(zero));
    result.border_widths.top = points(widths.top);
    result.border_widths.right = points(widths.right);
    result.border_widths.bottom = points(widths.bottom);
    result.border_widths.left = points(widths.left);
    let radii = style.border_radius.unwrap_or(core::Corners::all(zero));
    result.corner_radii.top_left = points(radii.top_left);
    result.corner_radii.top_right = points(radii.top_right);
    result.corner_radii.bottom_left = points(radii.bottom_left);
    result.corner_radii.bottom_right = points(radii.bottom_right);
    result
}

#[expect(
    clippy::too_many_lines,
    reason = "this exhaustive test oracle keeps each native leaf kind visible in one match"
)]
fn element(node: NodeRef<'_>, event: &EventSink) -> AnyElement {
    // An explicit postorder stack keeps untrusted nesting off the Rust call stack.
    enum Work<'a> {
        Enter(NodeRef<'a>, usize, f64),
        Exit(NodeRef<'a>, usize, f64),
    }
    let mut work = vec![Work::Enter(node, 0, 1.0)];
    let mut built = Vec::new();
    while let Some(next) = work.pop() {
        match next {
            Work::Enter(node, depth, growth) => {
                debug_assert!(depth <= dekto_core::MAX_DEPTH);
                if matches!(node.kind(), NodeKind::Element(Kind::View(props) | Kind::Text(props)) if props.hidden)
                {
                    continue;
                }
                let start = built.len();
                work.push(Work::Exit(node, start, growth));
                if !matches!(node.kind(), NodeKind::Element(Kind::Text(_))) {
                    let next_growth = match node.kind() {
                        NodeKind::Element(Kind::View(props)) => {
                            style::bounded_percentages(&props.style, growth).1
                        }
                        _ => growth,
                    };
                    work.extend(
                        node.children()
                            .rev()
                            .map(|child| Work::Enter(child, depth + 1, next_growth)),
                    );
                }
            }
            Work::Exit(node, start, growth) => {
                let children = built.drain(start..).collect::<Vec<_>>();
                let mut view = div();
                match node.kind() {
                    NodeKind::Element(Kind::Stepper(stepper)) => {
                        *view.style() = layout(
                            &style::bounded_percentages(&stepper.props.style, growth).0,
                            true,
                        );
                    }
                    NodeKind::Element(Kind::Slider(slider)) => {
                        *view.style() = layout(
                            &style::bounded_percentages(&slider.props.style, growth).0,
                            true,
                        );
                    }
                    NodeKind::Root => {
                        view = view.flex().flex_col().size_full().children(children);
                    }
                    NodeKind::Element(Kind::View(props) | Kind::Text(props)) => {
                        let paragraph = matches!(node.kind(), NodeKind::Element(Kind::Text(_)));
                        *view.style() = layout(
                            &style::bounded_percentages(&props.style, growth).0,
                            !paragraph,
                        );
                        if paragraph {
                            view.style().text = text(&props.style);
                            built.push(finish(
                                paragraph_view(view, node, props.press, event),
                                node.id(),
                            ));
                            continue;
                        }
                        view = view.children(children);
                        if props.press && matches!(node.kind(), NodeKind::Element(Kind::View(_))) {
                            let callback = event.clone();
                            let target = node.id();
                            built.push(finish(
                                view.id(node.id().get())
                                    .on_click(move |click, _, cx| {
                                        let ClickEvent::Mouse(click) = click else {
                                            return;
                                        };
                                        if click.down.button != MouseButton::Left
                                            || click.up.button != MouseButton::Left
                                        {
                                            return;
                                        }
                                        cx.stop_propagation();
                                        callback(
                                            Event {
                                                node: target,
                                                kind: EventKind::Press,
                                            },
                                            cx,
                                        );
                                    })
                                    .into_any_element(),
                                node.id(),
                            ));
                            continue;
                        }
                    }
                    NodeKind::Element(Kind::TextInput(input)) => {
                        *view.style() = layout(
                            &style::bounded_percentages(&input.props.style, growth).0,
                            false,
                        );
                    }
                    NodeKind::Element(Kind::Image(_) | Kind::ActivityIndicator(_)) => {
                        let props = crate::retained::props(node).expect("leaf has props");
                        *view.style() =
                            layout(&style::bounded_percentages(&props.style, growth).0, true);
                    }
                    NodeKind::Element(Kind::Raw(_)) => {
                        unreachable!("raw nodes belong to paragraphs")
                    }
                }
                built.push(finish(view.into_any_element(), node.id()));
            }
        }
    }
    match built.pop() {
        Some(element) => element,
        None => unreachable!("one root produces one element"),
    }
}

fn paragraph_view(
    view: gpui::Div,
    node: NodeRef<'_>,
    press: bool,
    event: &EventSink,
) -> AnyElement {
    let paragraph = paragraph(node);
    let callback = event.clone();
    let target = press.then_some(node.id());
    let text = text::Paragraph::new(paragraph.content.into(), paragraph.runs);
    let layout = text.layout().clone();
    LAYOUTS.with(|layouts| layouts.borrow_mut().insert(node.id(), layout.clone()));
    let view = view.child(text);
    if !press && paragraph.targets.is_empty() {
        return view.into_any_element();
    }
    view.id(node.id().get())
        .on_click(move |click, _, cx| {
            let ClickEvent::Mouse(click) = click else {
                return;
            };
            if click.down.button != MouseButton::Left || click.up.button != MouseButton::Left {
                return;
            }
            let resolve = |position| {
                let index = layout.index_for_position(position).ok()?;
                let slot = paragraph.ranges.partition_point(|range| range.end <= index);
                paragraph
                    .ranges
                    .get(slot)
                    .filter(|range| range.contains(&index))
                    .and_then(|_| paragraph.targets.get(slot))
                    .copied()
            };
            let down = resolve(click.down.position).or(target);
            let up = resolve(click.up.position).or(target);
            if let Some(target) = down.filter(|_| down == up) {
                cx.stop_propagation();
                callback(
                    Event {
                        node: target,
                        kind: EventKind::Press,
                    },
                    cx,
                );
            }
        })
        .into_any_element()
}

fn finish(element: AnyElement, node: NodeId) -> AnyElement {
    super::bounds::observe(element, node)
}

impl gpui::Render for LegacySurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        super::bounds::begin_frame();
        LAYOUTS.with(|layouts| layouts.borrow_mut().clear());
        let entity = cx.entity().downgrade();
        let callback = self.event.clone();
        let event: EventSink = Rc::new(move |event, cx| {
            let live = entity.upgrade().is_some_and(|entity| {
                let surface = entity.read(cx);
                surface.tree.get(event.node).is_some_and(|node| {
                    let interested = matches!(node.kind(), NodeKind::Element(Kind::View(props) | Kind::Text(props)) if props.press);
                    let mut ancestor = Some(node);
                    while let Some(node) = ancestor {
                        if matches!(node.kind(), NodeKind::Element(Kind::View(props) | Kind::Text(props)) if props.hidden) { return false; }
                        if node.id() == surface.root { return interested; }
                        ancestor = node.parent();
                    }
                    false
                })
            });
            // End the entity read before user code can enqueue or otherwise re-enter.
            if live {
                callback(event);
            }
        });
        match self.tree.get(self.root) {
            Some(root) => div()
                .size_full()
                .bg(style::color(self.background))
                .child(element(root, &event))
                .into_any_element(),
            None => unreachable!("native root cannot be removed"),
        }
    }
}
