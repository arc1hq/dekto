use rquickjs::{Atom, Ctx, Object, Persistent, Value};
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, AccessibilityValue,
    Acknowledgement, Align, Batch, Checked, Color, Cursor, Direction, Edges, Finite, FocusGroup,
    FocusGroupActivation, FocusGroupOrientation, FontWeight, ItemExtent, Justify, Kind, Layer,
    LayerAnimation, Length, ListAxis, ListConfig, MAX_ACCESSIBILITY_TEXT_BYTES,
    MAX_BATCH_TEXT_BYTES, MAX_OPS, MAX_TEXT_BYTES, ModalLayer, NodeId, NonNegative, Op, Opacity,
    Overflow, Overlay, Overscan, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
    PopoverLayer, PopoverNavigation, PopoverSide, Position, Props, PropsPatch, Scroll,
    SignedLength, Style, TextAlign, TextInputPatch, TextSelection, TransitionDuration,
    TransitionEasing, ValueError, editing::Utf16Offset,
};

/// One presence bit per key of a scan list, in list order. The props patch list has
/// 34 keys, so the mask is wider than 32 bits.
type Presence = u64;

#[derive(Debug)]
enum Segment {
    Field(&'static str),
    Index(usize),
    Key(String),
}

#[derive(Debug)]
pub(crate) enum Budget {
    StringBytes,
    ImageBytes,
    BatchImageBytes,
    TextBytes,
    BatchTextBytes,
    ArrayEntries,
    BatchListMetadataEntries,
}
impl std::fmt::Display for Budget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ImageBytes => "image_bytes",
            Self::BatchImageBytes => "batch_image_bytes",
            Self::StringBytes => "string bytes",
            Self::TextBytes => "text_bytes",
            Self::BatchTextBytes => "batch_text_bytes",
            Self::ArrayEntries => "array entries",
            Self::BatchListMetadataEntries => "batch_list_metadata_entries",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Reason {
    #[error(transparent)]
    Menu(#[from] tansy_core::MenuBarError),
    #[error(transparent)]
    Alert(#[from] tansy_core::AlertValidationError),
    #[error(transparent)]
    Scroll(#[from] tansy_core::ScrollError),
    #[error("expected {0}")]
    Type(&'static str),
    #[error(transparent)]
    Multiline(#[from] tansy_core::MultilineError),
    #[error(transparent)]
    FocusGroup(#[from] tansy_core::FocusGroupError),
    #[error("expected nonnegative safe integer")]
    Integer,
    #[error(transparent)]
    Range(#[from] ValueError),
    #[error(transparent)]
    AccessibilityValue(#[from] tansy_core::AccessibilityValueError),
    #[error("unknown field")]
    UnknownField,
    #[error("unknown variant")]
    UnknownVariant,
    #[error("{0} budget exceeded")]
    Budget(Budget),
    #[error("engine property/conversion exception: {0}")]
    Engine(rquickjs::Error),
    #[error("expected exactly one variant")]
    VariantCount,
    #[error("expected four tuple entries, got {0}")]
    TupleLength(usize),
    #[error("missing required field")]
    MissingField,
}

#[derive(Debug)]
pub(crate) struct DecodeError {
    path: Vec<Segment>,
    reason: Reason,
}
impl std::error::Error for DecodeError {}
impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, segment) in self.path.iter().rev().enumerate() {
            match segment {
                Segment::Field(name) => {
                    if index != 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(name)?;
                }
                Segment::Key(name) => {
                    if index != 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(name)?;
                }
                Segment::Index(index) => write!(formatter, "[{index}]")?,
            }
        }
        write!(formatter, ": {}", self.reason)
    }
}
fn fail(reason: Reason) -> DecodeError {
    DecodeError {
        path: Vec::new(),
        reason,
    }
}
trait At<T> {
    fn field(self, name: &'static str) -> Result<T, DecodeError>;
    fn index(self, index: usize) -> Result<T, DecodeError>;
}
impl<T> At<T> for Result<T, DecodeError> {
    fn field(self, name: &'static str) -> Self {
        self.map_err(|mut error| {
            error.path.push(Segment::Field(name));
            error
        })
    }
    fn index(self, index: usize) -> Self {
        self.map_err(|mut error| {
            error.path.push(Segment::Index(index));
            error
        })
    }
}
fn engine(error: rquickjs::Error) -> DecodeError {
    fail(Reason::Engine(error))
}

pub(crate) struct Keys {
    array_is_array: Persistent<rquickjs::Function<'static>>,
    root: Persistent<Atom<'static>>,
    title: Persistent<Atom<'static>>,
    message: Persistent<Atom<'static>>,
    buttons: Persistent<Atom<'static>>,
    level: Persistent<Atom<'static>>,
    accessibility: Persistent<Atom<'static>>,
    role: Persistent<Atom<'static>>,
    label: Persistent<Atom<'static>>,
    hint: Persistent<Atom<'static>>,
    tooltip: Persistent<Atom<'static>>,
    state: Persistent<Atom<'static>>,
    disabled: Persistent<Atom<'static>>,
    selected: Persistent<Atom<'static>>,
    checked: Persistent<Atom<'static>>,
    expanded: Persistent<Atom<'static>>,
    busy: Persistent<Atom<'static>>,

    stepper: Persistent<Atom<'static>>,
    set_stepper_value: Persistent<Atom<'static>>,
    wraps: Persistent<Atom<'static>>,
    date: Persistent<Atom<'static>>,
    arrows: Persistent<Atom<'static>>,
    autorepeat: Persistent<Atom<'static>>,
    slider: Persistent<Atom<'static>>,
    now: Persistent<Atom<'static>>,
    min: Persistent<Atom<'static>>,
    max: Persistent<Atom<'static>>,
    step: Persistent<Atom<'static>>,
    value_change: Persistent<Atom<'static>>,
    slide: Persistent<Atom<'static>>,
    track_color: Persistent<Atom<'static>>,
    fill_color: Persistent<Atom<'static>>,
    thumb_color: Persistent<Atom<'static>>,
    activity_indicator: Persistent<Atom<'static>>,
    animating: Persistent<Atom<'static>>,
    image: Persistent<Atom<'static>>,
    source: Persistent<Atom<'static>>,
    request: Persistent<Atom<'static>>,
    bundle: Persistent<Atom<'static>>,
    file: Persistent<Atom<'static>>,
    data: Persistent<Atom<'static>>,
    resize_mode: Persistent<Atom<'static>>,
    load_start: Persistent<Atom<'static>>,
    load: Persistent<Atom<'static>>,
    error: Persistent<Atom<'static>>,

    row_metadata: Persistent<Atom<'static>>,
    sticky: Persistent<Atom<'static>>,
    index: Persistent<Atom<'static>>,
    menu_bar: Persistent<Atom<'static>>,
    window: Persistent<Atom<'static>>,
    menu: Persistent<Atom<'static>>,
    edited: Persistent<Atom<'static>>,
    app_items: Persistent<Atom<'static>>,
    menus: Persistent<Atom<'static>>,
    standard: Persistent<Atom<'static>>,
    items: Persistent<Atom<'static>>,
    item: Persistent<Atom<'static>>,
    shortcut: Persistent<Atom<'static>>,
    key: Persistent<Atom<'static>>,
    mods: Persistent<Atom<'static>>,
    separator: Persistent<Atom<'static>>,
    scroll_list: Persistent<Atom<'static>>,
    view_position: Persistent<Atom<'static>>,
    view_offset: Persistent<Atom<'static>>,
    end: Persistent<Atom<'static>>,
    list_rows: Persistent<Atom<'static>>,
    windowed: Persistent<Atom<'static>>,
    mounted: Persistent<Atom<'static>>,
    splices: Persistent<Atom<'static>>,
    count: Persistent<Atom<'static>>,
    start: Persistent<Atom<'static>>,
    at: Persistent<Atom<'static>>,
    create: Persistent<Atom<'static>>,
    patch: Persistent<Atom<'static>>,
    append: Persistent<Atom<'static>>,
    insert: Persistent<Atom<'static>>,
    remove: Persistent<Atom<'static>>,
    destroy: Persistent<Atom<'static>>,
    set_slider_value: Persistent<Atom<'static>>,
    set_input_state: Persistent<Atom<'static>>,
    revision: Persistent<Atom<'static>>,
    expected_revision: Persistent<Atom<'static>>,
    selection: Persistent<Atom<'static>>,
    anchor: Persistent<Atom<'static>>,
    head: Persistent<Atom<'static>>,

    version: Persistent<Atom<'static>>,
    ops: Persistent<Atom<'static>>,
    length: Persistent<Atom<'static>>,
    op: Persistent<Atom<'static>>,
    id: Persistent<Atom<'static>>,
    kind: Persistent<Atom<'static>>,
    props: Persistent<Atom<'static>>,
    text: Persistent<Atom<'static>>,
    parent: Persistent<Atom<'static>>,
    child: Persistent<Atom<'static>>,
    before: Persistent<Atom<'static>>,
    view: Persistent<Atom<'static>>,
    text_input: Persistent<Atom<'static>>,
    default_value: Persistent<Atom<'static>>,
    placeholder: Persistent<Atom<'static>>,
    editable: Persistent<Atom<'static>>,
    max_length_utf16: Persistent<Atom<'static>>,
    value: Persistent<Atom<'static>>,
    change_text: Persistent<Atom<'static>>,
    multiline: Persistent<Atom<'static>>,
    combobox: Persistent<Atom<'static>>,
    button: Persistent<Atom<'static>>,
    enter: Persistent<Atom<'static>>,
    min_lines: Persistent<Atom<'static>>,
    max_lines: Persistent<Atom<'static>>,
    submit: Persistent<Atom<'static>>,
    raw: Persistent<Atom<'static>>,
    style: Persistent<Atom<'static>>,
    focus_style: Persistent<Atom<'static>>,
    focusable: Persistent<Atom<'static>>,
    hover_style: Persistent<Atom<'static>>,
    pressed_style: Persistent<Atom<'static>>,
    hidden: Persistent<Atom<'static>>,
    press: Persistent<Atom<'static>>,
    context_menu: Persistent<Atom<'static>>,
    selectable: Persistent<Atom<'static>>,
    number_of_lines: Persistent<Atom<'static>>,
    ellipsize_mode: Persistent<Atom<'static>>,
    list: Persistent<Atom<'static>>,
    window_drag: Persistent<Atom<'static>>,
    drop: Persistent<Atom<'static>>,
    files: Persistent<Atom<'static>>,
    selected_style: Persistent<Atom<'static>>,
    inactive_style: Persistent<Atom<'static>>,
    split: Persistent<Atom<'static>>,
    outline: Persistent<Atom<'static>>,
    outline_row: Persistent<Atom<'static>>,
    table: Persistent<Atom<'static>>,
    table_cell: Persistent<Atom<'static>>,
    chevron: Persistent<Atom<'static>>,
    focus_entry: Persistent<Atom<'static>>,
    alternating: Persistent<Atom<'static>>,
    column: Persistent<Atom<'static>>,
    expandable: Persistent<Atom<'static>>,
    split_pane: Persistent<Atom<'static>>,
    thickness: Persistent<Atom<'static>>,
    divider_color: Persistent<Atom<'static>>,
    split_change: Persistent<Atom<'static>>,
    drag: Persistent<Atom<'static>>,
    divider_inset: Persistent<Atom<'static>>,
    priority: Persistent<Atom<'static>>,
    collapsible: Persistent<Atom<'static>>,
    default_size: Persistent<Atom<'static>>,
    default_collapsed: Persistent<Atom<'static>>,
    set_split_pane: Persistent<Atom<'static>>,
    size: Persistent<Atom<'static>>,
    collapsed: Persistent<Atom<'static>>,
    set_list_selection: Persistent<Atom<'static>>,
    ranges: Persistent<Atom<'static>>,
    allow_empty: Persistent<Atom<'static>>,
    highlight: Persistent<Atom<'static>>,
    mode: Persistent<Atom<'static>>,
    drop_style: Persistent<Atom<'static>>,
    reorder: Persistent<Atom<'static>>,
    dropped: Persistent<Atom<'static>>,
    live: Persistent<Atom<'static>>,
    focus_group: Persistent<Atom<'static>>,
    orientation: Persistent<Atom<'static>>,
    wrap: Persistent<Atom<'static>>,
    activation: Persistent<Atom<'static>>,
    columns: Persistent<Atom<'static>>,
    layer: Persistent<Atom<'static>>,
    popover: Persistent<Atom<'static>>,
    point: Persistent<Atom<'static>>,
    side: Persistent<Atom<'static>>,
    offset: Persistent<Atom<'static>>,
    match_width: Persistent<Atom<'static>>,
    navigation: Persistent<Atom<'static>>,
    initial_focus: Persistent<Atom<'static>>,
    node: Persistent<Atom<'static>>,
    sheet: Persistent<Atom<'static>>,
    modal: Persistent<Atom<'static>>,
    animation: Persistent<Atom<'static>>,
    open: Persistent<Atom<'static>>,
    axis: Persistent<Atom<'static>>,
    estimated_item_extent: Persistent<Atom<'static>>,
    item_extent: Persistent<Atom<'static>>,
    overscan: Persistent<Atom<'static>>,
    scroll: Persistent<Atom<'static>>,
    set: Persistent<Atom<'static>>,
    points: Persistent<Atom<'static>>,
    percent: Persistent<Atom<'static>>,
    direction: Persistent<Atom<'static>>,
    justify: Persistent<Atom<'static>>,
    align: Persistent<Atom<'static>>,
    gap: Persistent<Atom<'static>>,
    padding: Persistent<Atom<'static>>,
    margin: Persistent<Atom<'static>>,
    position: Persistent<Atom<'static>>,
    inset: Persistent<Atom<'static>>,
    width: Persistent<Atom<'static>>,
    height: Persistent<Atom<'static>>,
    min_width: Persistent<Atom<'static>>,
    min_height: Persistent<Atom<'static>>,
    max_width: Persistent<Atom<'static>>,
    max_height: Persistent<Atom<'static>>,
    basis: Persistent<Atom<'static>>,
    grow: Persistent<Atom<'static>>,
    shrink: Persistent<Atom<'static>>,
    border_width: Persistent<Atom<'static>>,
    border_radius: Persistent<Atom<'static>>,
    font_size: Persistent<Atom<'static>>,
    line_height: Persistent<Atom<'static>>,
    background: Persistent<Atom<'static>>,
    border_color: Persistent<Atom<'static>>,
    color: Persistent<Atom<'static>>,
    opacity: Persistent<Atom<'static>>,
    font_weight: Persistent<Atom<'static>>,
    text_align: Persistent<Atom<'static>>,
    overflow: Persistent<Atom<'static>>,
    transition_duration: Persistent<Atom<'static>>,
    transition_easing: Persistent<Atom<'static>>,
    cursor: Persistent<Atom<'static>>,
}
fn persistent_key(ctx: &Ctx<'_>, name: &str) -> rquickjs::Result<Persistent<Atom<'static>>> {
    Ok(Persistent::save(ctx, Atom::from_str(ctx.clone(), name)?))
}

impl Keys {
    // Keep all interned wire keys in one auditable schema table.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        let key = |name: &str| persistent_key(ctx, name);
        Ok(Self {
            array_is_array: Persistent::save(
                ctx,
                ctx.eval::<rquickjs::Function, _>("Array.isArray")?,
            ),
            root: key("root")?,
            title: key("title")?,
            message: key("message")?,
            buttons: key("buttons")?,
            level: key("level")?,
            accessibility: key("accessibility")?,
            role: key("role")?,
            label: key("label")?,
            hint: key("hint")?,
            tooltip: key("tooltip")?,
            state: key("state")?,
            disabled: key("disabled")?,
            selected: key("selected")?,
            checked: key("checked")?,
            expanded: key("expanded")?,
            busy: key("busy")?,

            stepper: key("stepper")?,
            set_stepper_value: key("set_stepper_value")?,
            wraps: key("wraps")?,
            date: key("date")?,
            arrows: key("arrows")?,
            autorepeat: key("autorepeat")?,
            slider: key("slider")?,
            now: key("now")?,
            min: key("min")?,
            max: key("max")?,
            step: key("step")?,
            value_change: key("value_change")?,
            slide: key("slide")?,
            track_color: key("track_color")?,
            fill_color: key("fill_color")?,
            thumb_color: key("thumb_color")?,
            activity_indicator: key("activity_indicator")?,
            animating: key("animating")?,
            image: key("image")?,
            source: key("source")?,
            request: key("request")?,
            bundle: key("bundle")?,
            file: key("file")?,
            data: key("data")?,
            resize_mode: key("resize_mode")?,
            load_start: key("load_start")?,
            load: key("load")?,
            error: key("error")?,

            row_metadata: key("row_metadata")?,
            sticky: key("sticky")?,
            index: key("index")?,
            menu_bar: key("menu_bar")?,
            window: key("window")?,
            menu: key("menu")?,
            edited: key("edited")?,
            app_items: key("app_items")?,
            menus: key("menus")?,
            standard: key("standard")?,
            items: key("items")?,
            item: key("item")?,
            shortcut: key("shortcut")?,
            key: key("key")?,
            mods: key("mods")?,
            separator: key("separator")?,
            scroll_list: key("scroll_list")?,
            view_position: key("view_position")?,
            view_offset: key("view_offset")?,
            end: key("end")?,
            list_rows: key("list_rows")?,
            windowed: key("windowed")?,
            mounted: key("mounted")?,
            splices: key("splices")?,
            count: key("count")?,
            start: key("start")?,
            at: key("at")?,
            create: key("create")?,
            patch: key("patch")?,
            append: key("append")?,
            insert: key("insert")?,
            remove: key("remove")?,
            destroy: key("destroy")?,
            set_slider_value: key("set_slider_value")?,
            set_input_state: key("set_input_state")?,
            revision: key("revision")?,
            expected_revision: key("expected_revision")?,
            selection: key("selection")?,
            anchor: key("anchor")?,
            head: key("head")?,

            version: key("version")?,
            ops: key("ops")?,
            length: key("length")?,
            op: key("op")?,
            id: key("id")?,
            kind: key("kind")?,
            props: key("props")?,
            text: key("text")?,
            parent: key("parent")?,
            child: key("child")?,
            before: key("before")?,
            view: key("view")?,
            text_input: key("text_input")?,
            default_value: key("default_value")?,
            placeholder: key("placeholder")?,
            editable: key("editable")?,
            max_length_utf16: key("max_length_utf16")?,
            value: key("value")?,
            change_text: key("change_text")?,
            multiline: key("multiline")?,
            combobox: key("combobox")?,
            button: key("button")?,
            enter: key("enter")?,
            min_lines: key("min_lines")?,
            max_lines: key("max_lines")?,
            submit: key("submit")?,
            raw: key("raw")?,
            style: key("style")?,
            focus_style: key("focus_style")?,
            focusable: key("focusable")?,
            hover_style: key("hover_style")?,
            pressed_style: key("pressed_style")?,
            hidden: key("hidden")?,
            press: key("press")?,
            context_menu: key("context_menu")?,
            selectable: key("selectable")?,
            number_of_lines: key("number_of_lines")?,
            ellipsize_mode: key("ellipsize_mode")?,
            list: key("list")?,
            window_drag: key("window_drag")?,
            drop: key("drop")?,
            files: key("files")?,
            selected_style: key("selected_style")?,
            inactive_style: key("inactive_style")?,
            split: key("split")?,
            outline: key("outline")?,
            outline_row: key("outline_row")?,
            table: key("table")?,
            table_cell: key("table_cell")?,
            chevron: key("chevron")?,
            focus_entry: key("focus_entry")?,
            alternating: key("alternating")?,
            column: key("column")?,
            expandable: key("expandable")?,
            split_pane: key("split_pane")?,
            thickness: key("thickness")?,
            divider_color: key("divider_color")?,
            split_change: key("split_change")?,
            drag: key("drag")?,
            divider_inset: key("divider_inset")?,
            priority: key("priority")?,
            collapsible: key("collapsible")?,
            default_size: key("default_size")?,
            default_collapsed: key("default_collapsed")?,
            set_split_pane: key("set_split_pane")?,
            size: key("size")?,
            collapsed: key("collapsed")?,
            set_list_selection: key("set_list_selection")?,
            ranges: key("ranges")?,
            allow_empty: key("allow_empty")?,
            highlight: key("highlight")?,
            mode: key("mode")?,
            drop_style: key("drop_style")?,
            reorder: key("reorder")?,
            dropped: key("dropped")?,
            live: key("live")?,
            focus_group: key("focus_group")?,
            orientation: key("orientation")?,
            wrap: key("wrap")?,
            activation: key("activation")?,
            columns: key("columns")?,
            layer: key("layer")?,
            popover: key("popover")?,
            point: key("point")?,
            side: key("side")?,
            offset: key("offset")?,
            match_width: key("match_width")?,
            navigation: key("navigation")?,
            initial_focus: key("initial_focus")?,
            node: key("node")?,
            sheet: key("sheet")?,
            modal: key("modal")?,
            animation: key("animation")?,
            open: key("open")?,
            axis: key("axis")?,
            item_extent: key("item_extent")?,
            estimated_item_extent: key("estimated_item_extent")?,
            overscan: key("overscan")?,
            scroll: key("scroll")?,
            set: key("set")?,
            points: key("points")?,
            percent: key("percent")?,
            direction: key("direction")?,
            justify: key("justify")?,
            align: key("align")?,
            gap: key("gap")?,
            padding: key("padding")?,
            margin: key("margin")?,
            position: key("position")?,
            inset: key("inset")?,
            width: key("width")?,
            height: key("height")?,
            min_width: key("min_width")?,
            min_height: key("min_height")?,
            max_width: key("max_width")?,
            max_height: key("max_height")?,
            basis: key("basis")?,
            grow: key("grow")?,
            shrink: key("shrink")?,
            border_width: key("border_width")?,
            border_radius: key("border_radius")?,
            font_size: key("font_size")?,
            line_height: key("line_height")?,
            background: key("background")?,
            border_color: key("border_color")?,
            color: key("color")?,
            opacity: key("opacity")?,
            font_weight: key("font_weight")?,
            text_align: key("text_align")?,
            overflow: key("overflow")?,
            transition_duration: key("transition_duration")?,
            transition_easing: key("transition_easing")?,
            cursor: key("cursor")?,
        })
    }
}
/// Whether a props shape includes the View-only `scroll` key.
#[derive(Clone, Copy)]
enum Scrollable {
    Yes,
    No,
}
struct Decoder<'keys, const STRICT: bool = true> {
    keys: &'keys Keys,
    text_left: usize,
    image_left: usize,
    metadata_left: std::cell::Cell<usize>,
}
fn object(value: Value<'_>) -> Result<Object<'_>, DecodeError> {
    if value.is_array() || value.is_function() {
        return Err(fail(Reason::Type("object")));
    }
    value
        .into_object()
        .ok_or_else(|| fail(Reason::Type("object")))
}
// All scalar decoders share an owning signature for tuple/patch composition.
#[allow(clippy::needless_pass_by_value)]
fn integer(value: Value<'_>) -> Result<u64, DecodeError> {
    let number = value
        .as_number()
        .ok_or_else(|| fail(Reason::Type("number")))?;
    if !number.is_finite()
        || number.fract() != 0.0
        || !(0.0..=9_007_199_254_740_991.0).contains(&number)
    {
        return Err(fail(Reason::Integer));
    }
    // The checked safe-integer range makes both casts exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(number as u64)
}
fn version(value: Value<'_>) -> Result<u32, DecodeError> {
    u32::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
}
/// A focus group's entry position: any `u32`, like serde's.
fn focus_entry(value: Value<'_>) -> Result<u32, DecodeError> {
    u32::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
}
fn id(value: Value<'_>) -> Result<NodeId, DecodeError> {
    NodeId::new(integer(value)?).map_err(|error| fail(error.into()))
}
// All scalar decoders share an owning signature for tuple/patch composition.
#[allow(clippy::needless_pass_by_value)]
fn boolean(value: Value<'_>) -> Result<bool, DecodeError> {
    value.as_bool().ok_or_else(|| fail(Reason::Type("boolean")))
}
// All scalar decoders share an owning signature for tuple/patch composition.
#[allow(clippy::needless_pass_by_value)]
fn number(value: Value<'_>) -> Result<f64, DecodeError> {
    value
        .as_number()
        .ok_or_else(|| fail(Reason::Type("number")))
}
fn nonnegative(value: Value<'_>) -> Result<NonNegative, DecodeError> {
    NonNegative::new(number(value)?).map_err(|error| fail(error.into()))
}
fn finite(value: Value<'_>) -> Result<Finite, DecodeError> {
    Finite::new(number(value)?).map_err(|error| fail(error.into()))
}
fn opacity(value: Value<'_>) -> Result<Opacity, DecodeError> {
    Opacity::new(number(value)?).map_err(|error| fail(error.into()))
}
fn text(value: Value<'_>, limit: usize) -> Result<String, DecodeError> {
    let string = value
        .into_string()
        .ok_or_else(|| fail(Reason::Type("string")))?;
    if string.clone().to_cstring().map_err(engine)?.len() > limit {
        return Err(fail(Reason::Budget(Budget::StringBytes)));
    }
    // rquickjs 0.14 CString::as_str assumes UTF-8, which lone surrogates violate.
    // Use its checked conversion until upstream exposes checked borrowed bytes.
    string.to_string().map_err(engine)
}
impl<const STRICT: bool> Decoder<'_, STRICT> {
    // Stateless field access keeps call sites uniform with schema readers.
    #[allow(clippy::unused_self)]
    fn get<'js>(
        &self,
        object: &Object<'js>,
        key: &Persistent<Atom<'static>>,
    ) -> Result<Value<'js>, DecodeError> {
        object
            .get(key.clone().restore(object.ctx()).map_err(engine)?)
            .map_err(engine)
    }
    fn scan<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        self.scan_object(object(value)?, allowed)
    }
    // The STRICT const selects schema enforcement without runtime branching.
    #[allow(clippy::unused_self)]
    fn scan_object<'js>(
        &self,
        object: Object<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        debug_assert!(
            allowed.len() <= Presence::BITS as usize,
            "a scan list must fit the presence mask"
        );
        let mut present = 0;
        for key in object.own_keys::<Atom>(rquickjs::Filter::new().string().symbol()) {
            let key = Persistent::save(object.ctx(), key.map_err(engine)?);
            if let Some(index) = allowed.iter().position(|allowed| **allowed == key) {
                present |= 1 << index;
            } else if STRICT {
                let atom = key.restore(object.ctx()).map_err(engine)?;
                let name = text(atom.to_js_string().map_err(engine)?.into_value(), 32)?;
                let mut error = fail(Reason::UnknownField);
                error.path.push(Segment::Key(name));
                return Err(error);
            }
        }
        Ok((object, present))
    }
    fn fields<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Object<'js>, DecodeError> {
        self.fields_object(object(value)?, allowed)
    }
    fn fields_object<'js>(
        &self,
        object: Object<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Object<'js>, DecodeError> {
        if !STRICT {
            return Ok(object);
        }
        let (object, present) = self.scan_object(object, allowed)?;
        if let Some((index, key)) = allowed
            .iter()
            .enumerate()
            .find(|(index, _)| present & (1 << index) == 0)
        {
            debug_assert!(index < allowed.len());
            let mut error = fail(Reason::MissingField);
            error.path.push(Segment::Key(
                (*key)
                    .clone()
                    .restore(object.ctx())
                    .map_err(engine)?
                    .to_string()
                    .map_err(engine)?,
            ));
            return Err(error);
        }
        Ok(object)
    }
    fn array<'js>(
        &self,
        value: Value<'js>,
        cap: usize,
    ) -> Result<(Object<'js>, usize), DecodeError> {
        if !value.is_array() {
            return Err(fail(Reason::Type("array")));
        }
        let object = value
            .into_object()
            .ok_or_else(|| fail(Reason::Type("array")))?;
        let length = usize::try_from(integer(
            self.get(&object, &self.keys.length).field("length")?,
        )?)
        .map_err(|_| fail(Reason::Integer))?;
        if length > cap {
            return Err(fail(Reason::Budget(Budget::ArrayEntries)));
        }
        Ok((object, length))
    }
    fn raw(&mut self, value: Value<'_>) -> Result<String, DecodeError> {
        let limit = MAX_TEXT_BYTES.min(self.text_left);
        let text = text(value, limit).map_err(|mut error| {
            if matches!(error.reason, Reason::Budget(_)) {
                error.reason = Reason::Budget(if self.text_left < MAX_TEXT_BYTES {
                    Budget::BatchTextBytes
                } else {
                    Budget::TextBytes
                });
            }
            error
        })?;
        self.text_left -= text.len();
        Ok(text)
    }
    fn op(&mut self, value: Value<'_>) -> Result<Op, DecodeError> {
        let object = object(value)?;
        let tag_value = self.get(&object, &self.keys.op).field("op")?;
        if !tag_value.is_string() {
            return Err(fail(Reason::Type("string")));
        }
        let tag = Persistent::save(
            object.ctx(),
            Atom::from_value(object.ctx().clone(), &tag_value).map_err(engine)?,
        );
        match tag {
            tag if tag == self.keys.create => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.kind])?;
                Ok(Op::Create {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                    kind: self
                        .kind(self.get(&object, &self.keys.kind).field("kind")?)
                        .field("kind")?,
                })
            }
            tag if tag == self.keys.patch => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.props])?;
                Ok(Op::Patch {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                    props: self
                        .props_patch(self.get(&object, &self.keys.props).field("props")?)
                        .field("props")?,
                })
            }
            tag if tag == self.keys.text => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.text])?;
                Ok(Op::Text {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                    text: self
                        .raw(self.get(&object, &self.keys.text).field("text")?)
                        .field("text")?,
                })
            }
            tag if tag == self.keys.append => {
                let object = self.fields_object(
                    object,
                    &[&self.keys.op, &self.keys.parent, &self.keys.child],
                )?;
                Ok(Op::Append {
                    parent: id(self.get(&object, &self.keys.parent).field("parent")?)
                        .field("parent")?,
                    child: id(self.get(&object, &self.keys.child).field("child")?)
                        .field("child")?,
                })
            }
            tag if tag == self.keys.insert => {
                let object = self.fields_object(
                    object,
                    &[
                        &self.keys.op,
                        &self.keys.parent,
                        &self.keys.child,
                        &self.keys.before,
                    ],
                )?;
                Ok(Op::Insert {
                    parent: id(self.get(&object, &self.keys.parent).field("parent")?)
                        .field("parent")?,
                    child: id(self.get(&object, &self.keys.child).field("child")?)
                        .field("child")?,
                    before: id(self.get(&object, &self.keys.before).field("before")?)
                        .field("before")?,
                })
            }
            tag if tag == self.keys.remove => {
                let object = self.fields_object(
                    object,
                    &[&self.keys.op, &self.keys.parent, &self.keys.child],
                )?;
                Ok(Op::Remove {
                    parent: id(self.get(&object, &self.keys.parent).field("parent")?)
                        .field("parent")?,
                    child: id(self.get(&object, &self.keys.child).field("child")?)
                        .field("child")?,
                })
            }
            tag if tag == self.keys.destroy => {
                let object = self.fields_object(object, &[&self.keys.op, &self.keys.id])?;
                Ok(Op::Destroy {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                })
            }
            tag if tag == self.keys.menu_bar => self.menu_bar(object),
            tag if tag == self.keys.window => self.window(object),
            tag if tag == self.keys.scroll_list => self.scroll_list(object),
            tag if tag == self.keys.list_rows => self.list_rows(object),
            tag if tag == self.keys.set_list_selection => self.list_selection(object),
            tag if tag == self.keys.set_split_pane => self.split_pane_request(object),
            tag if tag == self.keys.set_stepper_value => self.stepper_value(object),
            tag if tag == self.keys.set_slider_value => self.slider_value(object),
            tag if tag == self.keys.set_input_state => self.input_state(object),
            _ => Err(fail(Reason::UnknownVariant)).field("op"),
        }
    }

    fn window(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        let object = self.fields_object(
            object,
            &[
                &self.keys.op,
                &self.keys.root,
                &self.keys.title,
                &self.keys.edited,
            ],
        )?;
        Ok(Op::Window {
            root: id(self.get(&object, &self.keys.root)?)?,
            title: {
                let title = self.get(&object, &self.keys.title)?;
                if title.is_null() {
                    None
                } else {
                    Some(text(title, 1024)?)
                }
            },
            edited: boolean(self.get(&object, &self.keys.edited)?)?,
        })
    }

    fn menu_bar(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        use tansy_core::{Menu, MenuBar, StandardMenu};
        let object =
            self.fields_object(object, &[&self.keys.op, &self.keys.root, &self.keys.menu])?;
        let root = id(self.get(&object, &self.keys.root)?)?;
        let menu = self.get(&object, &self.keys.menu)?;
        if menu.is_null() {
            return Ok(Op::MenuBar { root, menu: None });
        }
        let menu = self.fields(menu, &[&self.keys.app_items, &self.keys.menus])?;
        let mut count = 0;
        let mut label_bytes = 0;
        let app_items = self.menu_items(
            self.get(&menu, &self.keys.app_items)?,
            1,
            &mut count,
            &mut label_bytes,
        )?;
        let (menus, length) = self.array(self.get(&menu, &self.keys.menus)?, 16)?;
        let mut decoded = Vec::with_capacity(length);
        for index in 0..length {
            let value: Value<'_> = menus
                .get(u32::try_from(index).map_err(|_| fail(Reason::Integer))?)
                .map_err(engine)?;
            let (object, present) = self.scan(
                value,
                &[&self.keys.standard, &self.keys.label, &self.keys.items],
            )?;
            decoded.push(if present == 1 {
                let standard = text(self.get(&object, &self.keys.standard)?, 16)?;
                Menu::Standard {
                    standard: match standard.as_str() {
                        "edit" => StandardMenu::Edit,
                        "window" => StandardMenu::Window,
                        _ => return Err(fail(Reason::UnknownVariant)),
                    },
                }
            } else if present == 6 {
                Menu::Custom {
                    label: menu_label(self.get(&object, &self.keys.label)?, &mut label_bytes)?,
                    items: self.menu_items(
                        self.get(&object, &self.keys.items)?,
                        1,
                        &mut count,
                        &mut label_bytes,
                    )?,
                }
            } else {
                return Err(fail(Reason::VariantCount));
            });
        }
        let menu = MenuBar {
            app_items,
            menus: decoded,
        };
        menu.validate().map_err(|error| fail(Reason::Menu(error)))?;
        Ok(Op::MenuBar {
            root,
            menu: Some(Box::new(menu)),
        })
    }

    fn menu_items(
        &self,
        value: Value<'_>,
        depth: usize,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<Vec<tansy_core::MenuItem>, DecodeError> {
        use tansy_core::{MenuBarError, MenuItem, MenuRole};
        if depth > 4 {
            return Err(fail(Reason::Menu(MenuBarError::Depth)));
        }
        let (array, length) = self.array(value, 1000usize.saturating_sub(*count))?;
        *count += length;
        let mut items = Vec::with_capacity(length);
        for index in 0..length {
            let value: Value<'_> = array
                .get(u32::try_from(index).map_err(|_| fail(Reason::Integer))?)
                .map_err(engine)?;
            let (object, present) = self.scan(
                value,
                &[
                    &self.keys.item,
                    &self.keys.label,
                    &self.keys.shortcut,
                    &self.keys.checked,
                    &self.keys.disabled,
                    &self.keys.role,
                    &self.keys.separator,
                    &self.keys.items,
                ],
            )?;
            let decoded = if present == 32 {
                let role = text(self.get(&object, &self.keys.role)?, 16)?;
                MenuItem::Role {
                    role: match role.as_str() {
                        "about" => MenuRole::About,
                        "hide" => MenuRole::Hide,
                        "hideOthers" => MenuRole::HideOthers,
                        "showAll" => MenuRole::ShowAll,
                        "quit" => MenuRole::Quit,
                        "undo" => MenuRole::Undo,
                        "redo" => MenuRole::Redo,
                        "cut" => MenuRole::Cut,
                        "copy" => MenuRole::Copy,
                        "paste" => MenuRole::Paste,
                        "selectAll" => MenuRole::SelectAll,
                        "minimize" => MenuRole::Minimize,
                        "zoom" => MenuRole::Zoom,
                        "close" => MenuRole::Close,
                        "services" => MenuRole::Services,
                        _ => return Err(fail(Reason::UnknownVariant)),
                    },
                }
            } else if present == 64 {
                if !boolean(self.get(&object, &self.keys.separator)?)? {
                    return Err(fail(Reason::UnknownVariant));
                }
                MenuItem::Separator {
                    separator: tansy_core::MenuSeparator,
                }
            } else if present == 130 {
                MenuItem::Submenu {
                    label: menu_label(self.get(&object, &self.keys.label)?, label_bytes)?,
                    items: self.menu_items(
                        self.get(&object, &self.keys.items)?,
                        depth + 1,
                        count,
                        label_bytes,
                    )?,
                }
            } else if present & 3 == 3 && present & !31 == 0 {
                MenuItem::Command {
                    item: tansy_core::MenuItemToken::new(integer(
                        self.get(&object, &self.keys.item)?,
                    )?)
                    .map_err(|error| fail(error.into()))?,
                    label: menu_label(self.get(&object, &self.keys.label)?, label_bytes)?,
                    shortcut: if present & 4 != 0 {
                        Some(self.menu_shortcut(self.get(&object, &self.keys.shortcut)?)?)
                    } else {
                        None
                    },
                    checked: present & 8 != 0 && boolean(self.get(&object, &self.keys.checked)?)?,
                    disabled: present & 16 != 0
                        && boolean(self.get(&object, &self.keys.disabled)?)?,
                }
            } else {
                return Err(fail(Reason::VariantCount));
            };
            items.push(decoded);
        }
        Ok(items)
    }

    fn menu_shortcut(&self, value: Value<'_>) -> Result<tansy_core::MenuShortcut, DecodeError> {
        use tansy_core::{MenuModifier, MenuShortcut};
        let object = self.fields(value, &[&self.keys.key, &self.keys.mods])?;
        let key = text(self.get(&object, &self.keys.key)?, 16)?;
        let (array, length) = self.array(self.get(&object, &self.keys.mods)?, 4)?;
        let mut mods = Vec::with_capacity(length);
        for index in 0..length {
            let value: Value<'_> = array
                .get(u32::try_from(index).map_err(|_| fail(Reason::Integer))?)
                .map_err(engine)?;
            mods.push(match text(value, 8)?.as_str() {
                "cmd" => MenuModifier::Cmd,
                "ctrl" => MenuModifier::Ctrl,
                "alt" => MenuModifier::Alt,
                "shift" => MenuModifier::Shift,
                _ => return Err(fail(Reason::UnknownVariant)),
            });
        }
        Ok(MenuShortcut { key, mods })
    }

    /// Decodes `scroll_list`: an identity and exactly one of `index` (with optional
    /// alignment), `offset` or `end: true`, each bounded by the core constructors.
    fn scroll_list(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        // Bits follow the allowed-key slice passed to `scan_object` below.
        const INDEX: Presence = 1 << 2;
        const VIEW_POSITION: Presence = 1 << 3;
        const VIEW_OFFSET: Presence = 1 << 4;
        const OFFSET: Presence = 1 << 5;
        const END: Presence = 1 << 6;
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.index,
                &self.keys.view_position,
                &self.keys.view_offset,
                &self.keys.offset,
                &self.keys.end,
            ],
        )?;
        let target_id = id(self.get(&object, &self.keys.id).field("id")?).field("id")?;
        let targets = present & (INDEX | OFFSET | END);
        if targets.count_ones() != 1
            || (targets != INDEX && present & (VIEW_POSITION | VIEW_OFFSET) != 0)
        {
            return Err(fail(Reason::VariantCount));
        }
        let target = if targets == INDEX {
            let row = list_integer(self.get(&object, &self.keys.index)?).field("index")?;
            let position = if present & VIEW_POSITION != 0 {
                number(self.get(&object, &self.keys.view_position)?).field("view_position")?
            } else {
                0.0
            };
            let offset = if present & VIEW_OFFSET != 0 {
                number(self.get(&object, &self.keys.view_offset)?).field("view_offset")?
            } else {
                0.0
            };
            let target = tansy_core::IndexTarget::new(row, position, offset)
                .map_err(|error| fail(error.into()));
            let field = match &target {
                Err(DecodeError {
                    reason: Reason::Scroll(tansy_core::ScrollError::Row),
                    ..
                }) => "index",
                Err(DecodeError {
                    reason: Reason::Scroll(tansy_core::ScrollError::ViewPosition),
                    ..
                }) => "view_position",
                _ => "view_offset",
            };
            tansy_core::ScrollTarget::Index(target.field(field)?)
        } else if targets == OFFSET {
            tansy_core::ScrollTarget::Offset(
                tansy_core::ScrollOffset::new(
                    number(self.get(&object, &self.keys.offset)?).field("offset")?,
                )
                .map_err(|error| fail(error.into()))
                .field("offset")?,
            )
        } else {
            if !boolean(self.get(&object, &self.keys.end)?).field("end")? {
                return Err(fail(Reason::VariantCount)).field("end");
            }
            tansy_core::ScrollTarget::End
        };
        Ok(Op::ScrollList(tansy_core::ListScroll {
            id: target_id,
            target,
        }))
    }

    /// Decodes `list_rows` with required identity, revision, count and mounted runs,
    /// plus optional splices; rejects unknown fields and unbounded collections.
    fn list_rows(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.revision,
                &self.keys.count,
                &self.keys.mounted,
                &self.keys.splices,
            ],
        )?;
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision = integer(self.get(&object, &self.keys.revision)?).field("revision")?;
        let count = list_integer(self.get(&object, &self.keys.count)?).field("count")?;
        if count > tansy_core::MAX_LIST_COUNT {
            return Err(fail(Reason::Range(ValueError::ListRows))).field("count");
        }
        let (array, length) = self
            .array(
                self.get(&object, &self.keys.mounted)?,
                tansy_core::MAX_LIST_RUNS,
            )
            .field("mounted")?;
        let mut mounted = Vec::with_capacity(length);
        for index in 0..length {
            let index = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
            let run = self.fields(
                array.get(index).map_err(engine)?,
                &[&self.keys.start, &self.keys.count],
            )?;
            let start = list_integer(self.get(&run, &self.keys.start)?).field("start")?;
            let count = list_integer(self.get(&run, &self.keys.count)?).field("count")?;
            if count == 0 {
                return Err(fail(Reason::Range(ValueError::ListRows)));
            }
            mounted.push(tansy_core::ListRun { start, count });
        }
        let mut splices = Vec::new();
        if present & (1 << 5) != 0 {
            let (array, length) = self
                .array(
                    self.get(&object, &self.keys.splices)?,
                    tansy_core::MAX_LIST_SPLICES,
                )
                .field("splices")?;
            if length == 0 {
                return Err(fail(Reason::Range(ValueError::ListRows))).field("splices");
            }
            splices.reserve(length);
            for index in 0..length {
                let index = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
                let splice = self.fields(
                    array.get(index).map_err(engine)?,
                    &[&self.keys.at, &self.keys.remove, &self.keys.insert],
                )?;
                splices.push(tansy_core::ListSplice {
                    at: list_integer(self.get(&splice, &self.keys.at)?).field("at")?,
                    remove: list_integer(self.get(&splice, &self.keys.remove)?).field("remove")?,
                    insert: list_integer(self.get(&splice, &self.keys.insert)?).field("insert")?,
                });
            }
        }
        tansy_core::ListRowsRequest::new(
            target,
            revision,
            count,
            mounted.into_boxed_slice(),
            splices.into_boxed_slice(),
        )
        .map(|request| Op::ListRows(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    fn selection_config(
        &self,
        value: Value<'_>,
    ) -> Result<tansy_core::SelectionConfig, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.mode,
                &self.keys.allow_empty,
                &self.keys.highlight,
            ],
        )?;
        let mode = match text(self.get(&object, &self.keys.mode)?, 32)?.as_str() {
            "single" => tansy_core::SelectionMode::Single,
            "multiple" => tansy_core::SelectionMode::Multiple,
            _ => return Err(fail(Reason::UnknownVariant)),
        };
        let allow_empty = if present & 2 != 0 {
            boolean(self.get(&object, &self.keys.allow_empty)?)?
        } else {
            true
        };
        let highlight = if present & 4 != 0 {
            match text(self.get(&object, &self.keys.highlight)?, 32)?.as_str() {
                "native" => tansy_core::SelectionHighlight::Native,
                "none" => tansy_core::SelectionHighlight::None,
                _ => return Err(fail(Reason::UnknownVariant)),
            }
        } else {
            tansy_core::SelectionHighlight::Native
        };
        Ok(tansy_core::SelectionConfig {
            mode,
            allow_empty,
            highlight,
        })
    }

    fn list_selection(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.expected_revision,
                &self.keys.ranges,
                &self.keys.anchor,
                &self.keys.cursor,
            ],
        )?;
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision =
            integer(self.get(&object, &self.keys.expected_revision)?).field("expected_revision")?;
        let (array, length) = self
            .array(
                self.get(&object, &self.keys.ranges)?,
                tansy_core::MAX_SELECTION_RANGES,
            )
            .field("ranges")?;
        let mut ranges = Vec::with_capacity(length);
        let mut previous_end = None;
        for index in 0..length {
            let index = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
            let range = self.fields(
                array.get(index).map_err(engine)?,
                &[&self.keys.start, &self.keys.count],
            )?;
            let start = list_integer(self.get(&range, &self.keys.start)?)?;
            let count = list_integer(self.get(&range, &self.keys.count)?)?;
            if count == 0 || previous_end.is_some_and(|end| u64::from(start) <= end) {
                return Err(fail(Reason::Range(ValueError::ListSelection)));
            }
            previous_end = Some(u64::from(start) + u64::from(count));
            ranges.push(tansy_core::SelectionRange { start, count });
        }
        let anchor = if present & (1 << 4) != 0 {
            Some(list_integer(self.get(&object, &self.keys.anchor)?)?)
        } else {
            None
        };
        let cursor = if present & (1 << 5) != 0 {
            Some(list_integer(self.get(&object, &self.keys.cursor)?)?)
        } else {
            None
        };
        tansy_core::ListSelectionRequest::new(
            target,
            revision,
            ranges.into_boxed_slice(),
            anchor,
            cursor,
        )
        .map(|request| Op::SetListSelection(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    fn split_pane_request(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.size,
                &self.keys.collapsed,
            ],
        )?;
        if present & (1 << 1) == 0 {
            return Err(fail(Reason::MissingField)).field("id");
        }
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let size = if present & (1 << 2) != 0 {
            Some(nonnegative(self.get(&object, &self.keys.size)?).field("size")?)
        } else {
            None
        };
        let collapsed = if present & (1 << 3) != 0 {
            Some(boolean(self.get(&object, &self.keys.collapsed)?).field("collapsed")?)
        } else {
            None
        };
        tansy_core::SplitPaneRequest::new(target, size, collapsed)
            .map(Op::SetSplitPane)
            .map_err(|error| fail(error.into()))
    }

    fn split(&self, value: Value<'_>) -> Result<tansy_core::Split, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.direction,
                &self.keys.thickness,
                &self.keys.divider_color,
                &self.keys.split_change,
                &self.keys.drag,
                &self.keys.divider_inset,
            ],
        )?;
        let mut split = tansy_core::Split::default();
        if present & 1 != 0 {
            split.direction =
                direction(self.get(&object, &self.keys.direction)?).field("direction")?;
        }
        if present & 2 != 0 {
            split.thickness =
                split_thickness(self.get(&object, &self.keys.thickness)?).field("thickness")?;
        }
        if present & 4 != 0 {
            split.divider_color = self
                .color(self.get(&object, &self.keys.divider_color)?)
                .field("divider_color")?;
        }
        if present & 8 != 0 {
            split.split_change =
                boolean(self.get(&object, &self.keys.split_change)?).field("split_change")?;
        }
        if present & 16 != 0 {
            split.drag = divider_drag(self.get(&object, &self.keys.drag)?).field("drag")?;
        }
        if present & 32 != 0 {
            split.divider_inset =
                nonnegative(self.get(&object, &self.keys.divider_inset)?).field("divider_inset")?;
        }
        Ok(split)
    }

    fn split_pane(&self, value: Value<'_>) -> Result<tansy_core::SplitPane, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.min,
                &self.keys.max,
                &self.keys.priority,
                &self.keys.collapsible,
                &self.keys.default_size,
                &self.keys.default_collapsed,
            ],
        )?;
        let mut pane = tansy_core::SplitPane::default();
        if present & 1 != 0 {
            pane.min = nonnegative(self.get(&object, &self.keys.min)?).field("min")?;
        }
        if present & 2 != 0 {
            pane.max = Some(nonnegative(self.get(&object, &self.keys.max)?).field("max")?);
        }
        if present & 4 != 0 {
            pane.priority =
                split_priority(self.get(&object, &self.keys.priority)?).field("priority")?;
        }
        if present & 8 != 0 {
            pane.collapsible =
                boolean(self.get(&object, &self.keys.collapsible)?).field("collapsible")?;
        }
        if present & 16 != 0 {
            pane.default_size = Some(
                nonnegative(self.get(&object, &self.keys.default_size)?).field("default_size")?,
            );
        }
        if present & 32 != 0 {
            pane.default_collapsed = boolean(self.get(&object, &self.keys.default_collapsed)?)
                .field("default_collapsed")?;
        }
        Ok(pane)
    }

    fn slider_value(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.expected_revision,
                &self.keys.value,
            ],
        )?;
        for (bit, name) in [(1, "id"), (2, "expected_revision"), (3, "value")] {
            if present & (1 << bit) == 0 {
                return Err(fail(Reason::MissingField)).field(name);
            }
        }
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision =
            integer(self.get(&object, &self.keys.expected_revision)?).field("expected_revision")?;
        let value = slider_number(self.get(&object, &self.keys.value)?).field("value")?;
        tansy_core::SliderValueRequest::new(target, revision, value)
            .map(|request| Op::SetSliderValue(Box::new(request)))
            .map_err(|error| fail(error.into()))
    }

    fn stepper_value(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.expected_revision,
                &self.keys.value,
            ],
        )?;
        for (bit, name) in [(1, "id"), (2, "expected_revision"), (3, "value")] {
            if present & (1 << bit) == 0 {
                return Err(fail(Reason::MissingField)).field(name);
            }
        }
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision =
            integer(self.get(&object, &self.keys.expected_revision)?).field("expected_revision")?;
        let value = slider_number(self.get(&object, &self.keys.value)?).field("value")?;
        tansy_core::StepperValueRequest::new(target, revision, value)
            .map(|request| Op::SetStepperValue(Box::new(request)))
            .map_err(|error| fail(error.into()))
    }

    fn input_state(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        let (object, present) = self.scan_object(
            object,
            &[
                &self.keys.op,
                &self.keys.id,
                &self.keys.expected_revision,
                &self.keys.text,
                &self.keys.selection,
            ],
        )?;
        let required = |bit: u32, name: &'static str| {
            if present & (1 << bit) == 0 {
                Err(fail(Reason::MissingField)).field(name)
            } else {
                Ok(())
            }
        };
        required(1, "id")?;
        required(2, "expected_revision")?;
        let target = id(self.get(&object, &self.keys.id).field("id")?).field("id")?;
        let expected_revision = integer(
            self.get(&object, &self.keys.expected_revision)
                .field("expected_revision")?,
        )
        .field("expected_revision")?;
        let text = if present & (1 << 3) != 0 {
            Some(
                self.raw(self.get(&object, &self.keys.text).field("text")?)
                    .field("text")?,
            )
        } else {
            None
        };
        let selection = if present & (1 << 4) != 0 {
            Some(
                self.text_selection(self.get(&object, &self.keys.selection).field("selection")?)
                    .field("selection")?,
            )
        } else {
            None
        };
        tansy_core::InputStateRequest::new(target, expected_revision, text, selection)
            .map(Op::SetInputState)
            .map_err(|error| fail(error.into()))
    }

    fn text_selection(&self, value: Value<'_>) -> Result<TextSelection, DecodeError> {
        let object = self.fields(value, &[&self.keys.anchor, &self.keys.head])?;
        let offset = |value| -> Result<Utf16Offset, DecodeError> {
            usize::try_from(integer(value)?)
                .map(Utf16Offset)
                .map_err(|_| fail(Reason::Integer))
        };
        Ok(TextSelection {
            anchor: offset(self.get(&object, &self.keys.anchor).field("anchor")?)
                .field("anchor")?,
            head: offset(self.get(&object, &self.keys.head).field("head")?).field("head")?,
        })
    }

    fn kind(&mut self, value: Value<'_>) -> Result<Kind, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.view,
                &self.keys.text,
                &self.keys.raw,
                &self.keys.text_input,
                &self.keys.image,
                &self.keys.activity_indicator,
                &self.keys.slider,
                &self.keys.stepper,
            ],
        )?;
        let kind = match present {
            128 => self
                .stepper(self.get(&object, &self.keys.stepper)?)
                .map(|stepper| Kind::Stepper(Box::new(stepper)))
                .field("stepper"),
            64 => self
                .slider(self.get(&object, &self.keys.slider)?)
                .map(|slider| Kind::Slider(Box::new(slider)))
                .field("slider"),
            32 => self
                .indicator(self.get(&object, &self.keys.activity_indicator)?)
                .map(|indicator| Kind::ActivityIndicator(Box::new(indicator)))
                .field("activity_indicator"),
            16 => self
                .image(self.get(&object, &self.keys.image)?)
                .map(|image| Kind::Image(Box::new(image)))
                .field("image"),
            1 => Ok(Kind::View(
                self.props(
                    self.get(&object, &self.keys.view).field("view")?,
                    Scrollable::Yes,
                )
                .field("view")?,
            )),
            2 => Ok(Kind::Text(
                self.props(
                    self.get(&object, &self.keys.text).field("text")?,
                    Scrollable::No,
                )
                .field("text")?,
            )),
            8 => self
                .input(
                    self.get(&object, &self.keys.text_input)
                        .field("text_input")?,
                )
                .map(|input| Kind::TextInput(Box::new(input)))
                .field("text_input"),
            4 => Ok(Kind::Raw(
                self.raw(self.get(&object, &self.keys.raw).field("raw")?)
                    .field("raw")?,
            )),
            _ => Err(fail(Reason::VariantCount)),
        }?;
        let props = match &kind {
            Kind::View(props) | Kind::Text(props) => props,
            Kind::Image(props) => &props.props,
            Kind::Slider(props) => &props.props,
            Kind::Stepper(props) => &props.props,
            Kind::ActivityIndicator(props) => &props.props,
            Kind::TextInput(_) | Kind::Raw(_) => return Ok(kind),
        };
        if props
            .accessibility
            .as_ref()
            .and_then(|declaration| declaration.role)
            == Some(AccessibilityRole::SearchBox)
        {
            return Err(fail(Reason::Type("searchbox role requires TextInput")));
        }
        Ok(kind)
    }

    /// The View props scan list. Keys shared with Text come first, so their presence
    /// bits agree between the two shapes; rare declarations follow at bits 16..=24.
    fn view_keys(&self) -> [&Persistent<Atom<'static>>; 25] {
        [
            &self.keys.style,
            &self.keys.hover_style,
            &self.keys.pressed_style,
            &self.keys.press,
            &self.keys.hidden,
            &self.keys.focus_style,
            &self.keys.focusable,
            &self.keys.scroll,
            &self.keys.list,
            &self.keys.accessibility,
            &self.keys.layer,
            &self.keys.context_menu,
            &self.keys.focus_group,
            &self.keys.drop,
            &self.keys.drop_style,
            &self.keys.selected_style,
            &self.keys.split,
            &self.keys.split_pane,
            &self.keys.outline_row,
            &self.keys.table,
            &self.keys.table_cell,
            &self.keys.window_drag,
            &self.keys.chevron,
            &self.keys.focus_entry,
            &self.keys.inactive_style,
        ]
    }

    /// Decodes View or Text props. Text's shape has no `scroll` key, so a Text that
    /// names one fails as an unknown field.
    fn props(&mut self, value: Value<'_>, scrollable: Scrollable) -> Result<Props, DecodeError> {
        let view_keys = self.view_keys();
        let text_keys = [
            &self.keys.style,
            &self.keys.hover_style,
            &self.keys.pressed_style,
            &self.keys.press,
            &self.keys.hidden,
            &self.keys.focus_style,
            &self.keys.focusable,
            &self.keys.accessibility,
            &self.keys.context_menu,
            &self.keys.selectable,
            &self.keys.selected_style,
            &self.keys.number_of_lines,
            &self.keys.ellipsize_mode,
            &self.keys.inactive_style,
        ];
        // Presence bits of `accessibility`, `context_menu` and `inactive_style` in each
        // shape's list.
        let (allowed, accessibility, context_menu, inactive): (&[_], u32, u32, u32) =
            match scrollable {
                Scrollable::Yes => (&view_keys, 9, 11, 24),
                Scrollable::No => (&text_keys, 7, 8, 13),
            };
        let (object, present) = self.scan(value, allowed)?;
        let mut props = self.common_props(&object, present, scrollable, false)?;
        props.accessibility = self.declaration(&object, present, accessibility)?;
        if matches!(scrollable, Scrollable::No) && present & (1 << 9) != 0 {
            props.selectable = boolean(
                self.get(&object, &self.keys.selectable)
                    .field("selectable")?,
            )
            .field("selectable")?;
        }
        if matches!(scrollable, Scrollable::No) {
            if present & (1 << 11) != 0 {
                props.number_of_lines = Some(
                    number_of_lines(self.get(&object, &self.keys.number_of_lines)?)
                        .field("number_of_lines")?,
                );
            }
            if present & (1 << 12) != 0 {
                props.ellipsize_mode =
                    ellipsize_mode(self.get(&object, &self.keys.ellipsize_mode)?)
                        .field("ellipsize_mode")?;
            }
        }
        if present & (1 << context_menu) != 0 {
            props.context_menu = boolean(
                self.get(&object, &self.keys.context_menu)
                    .field("context_menu")?,
            )
            .field("context_menu")?;
        }
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 10) != 0 {
            props.layer = Some(Box::new(
                self.layer(self.get(&object, &self.keys.layer).field("layer")?)
                    .field("layer")?,
            ));
        }
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 12) != 0 {
            props.focus_group = Some(
                self.focus_group(
                    self.get(&object, &self.keys.focus_group)
                        .field("focus_group")?,
                )
                .field("focus_group")?,
            );
        }
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 13) != 0 {
            props.drop = Some(
                self.drop(self.get(&object, &self.keys.drop).field("drop")?)
                    .field("drop")?,
            );
        }
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 14) != 0 {
            props.drop_style = self
                .overlay(
                    self.get(&object, &self.keys.drop_style)
                        .field("drop_style")?,
                )
                .field("drop_style")?;
        }
        let selected_bit = if matches!(scrollable, Scrollable::Yes) {
            15
        } else {
            10
        };
        if present & (1 << selected_bit) != 0 {
            props.selected_style = self
                .overlay(self.get(&object, &self.keys.selected_style)?)
                .field("selected_style")?;
        }
        self.inactive_style(&object, present, inactive, &mut props)?;
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 21) != 0 {
            props.window_drag =
                true_only(self.get(&object, &self.keys.window_drag)?).field("window_drag")?;
        }
        if matches!(scrollable, Scrollable::Yes) {
            self.view_declarations(&object, present, &mut props)?;
        }
        Ok(props)
    }

    /// Decodes rare View declarations at presence bits 16 through 20, 22 and 23.
    fn view_declarations(
        &self,
        object: &Object<'_>,
        present: Presence,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if present & (1 << 16) != 0 {
            props.split = Some(
                self.split(self.get(object, &self.keys.split)?)
                    .field("split")?,
            );
        }
        if present & (1 << 17) != 0 {
            props.split_pane = Some(
                self.split_pane(self.get(object, &self.keys.split_pane)?)
                    .field("split_pane")?,
            );
        }
        if present & (1 << 18) != 0 {
            props.outline_row = Some(
                self.outline_row(self.get(object, &self.keys.outline_row)?)
                    .field("outline_row")?,
            );
        }
        if present & (1 << 19) != 0 {
            props.table = Some(
                self.table(self.get(object, &self.keys.table)?)
                    .field("table")?,
            );
        }
        if present & (1 << 20) != 0 {
            props.table_cell = Some(
                self.table_cell(self.get(object, &self.keys.table_cell)?)
                    .field("table_cell")?,
            );
        }
        if present & (1 << 22) != 0 {
            props.chevron = Some(
                self.chevron(self.get(object, &self.keys.chevron)?)
                    .field("chevron")?,
            );
        }
        if present & (1 << 23) != 0 {
            props.focus_entry =
                Some(focus_entry(self.get(object, &self.keys.focus_entry)?).field("focus_entry")?);
        }
        Ok(())
    }

    fn table(&self, value: Value<'_>) -> Result<tansy_core::Table, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.alternating])?;
        let mut table = tansy_core::Table::default();
        if present & 1 != 0 {
            table.alternating =
                boolean(self.get(&object, &self.keys.alternating)?).field("alternating")?;
        }
        Ok(table)
    }

    fn table_cell(&self, value: Value<'_>) -> Result<tansy_core::TableCell, DecodeError> {
        let object = self.fields(value, &[&self.keys.column])?;
        let column = list_integer(self.get(&object, &self.keys.column)?).field("column")?;
        tansy_core::TableCell::new(column)
            .map_err(|error| fail(error.into()))
            .field("column")
    }

    /// A `{direction?, color}` object: `color` is required, `direction` defaults to
    /// `down`.
    fn chevron(&self, value: Value<'_>) -> Result<tansy_core::Chevron, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.direction, &self.keys.color])?;
        if present & 2 == 0 {
            return Err(fail(Reason::MissingField)).field("color");
        }
        let direction = if present & 1 != 0 {
            chevron_direction(self.get(&object, &self.keys.direction)?).field("direction")?
        } else {
            tansy_core::ChevronDirection::Down
        };
        let color = self
            .color(self.get(&object, &self.keys.color)?)
            .field("color")?;
        Ok(tansy_core::Chevron { direction, color })
    }

    fn outline_row(&self, value: Value<'_>) -> Result<tansy_core::OutlineRow, DecodeError> {
        let object = self.fields(
            value,
            &[&self.keys.level, &self.keys.expandable, &self.keys.expanded],
        )?;
        let level = list_integer(self.get(&object, &self.keys.level)?).field("level")?;
        let expandable = boolean(self.get(&object, &self.keys.expandable)?).field("expandable")?;
        let expanded = boolean(self.get(&object, &self.keys.expanded)?).field("expanded")?;
        tansy_core::OutlineRow::new(level, expandable, expanded)
            .map_err(Reason::from)
            .map_err(fail)
    }

    fn drop(&self, value: Value<'_>) -> Result<tansy_core::Drop, DecodeError> {
        let object = self.fields(value, &[&self.keys.files])?;
        if !boolean(self.get(&object, &self.keys.files).field("files")?).field("files")? {
            return Err(fail(Reason::UnknownVariant)).field("files");
        }
        Ok(tansy_core::Drop { files: true })
    }

    fn focus_group(&self, value: Value<'_>) -> Result<FocusGroup, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.orientation,
                &self.keys.wrap,
                &self.keys.activation,
                &self.keys.columns,
            ],
        )?;
        let mut orientation = FocusGroupOrientation::default();
        let mut wrap = true;
        let mut activation = FocusGroupActivation::default();
        if present & 1 != 0 {
            orientation =
                (|| match text(self.get(&object, &self.keys.orientation)?, 32)?.as_str() {
                    "horizontal" => Ok(FocusGroupOrientation::Horizontal),
                    "vertical" => Ok(FocusGroupOrientation::Vertical),
                    "both" => Ok(FocusGroupOrientation::Both),
                    _ => Err(fail(Reason::UnknownVariant)),
                })()
                .field("orientation")?;
        }
        if present & 2 != 0 {
            wrap = boolean(self.get(&object, &self.keys.wrap).field("wrap")?).field("wrap")?;
        }
        if present & 4 != 0 {
            activation = (|| match text(self.get(&object, &self.keys.activation)?, 32)?.as_str() {
                "manual" => Ok(FocusGroupActivation::Manual),
                "automatic" => Ok(FocusGroupActivation::Automatic),
                _ => Err(fail(Reason::UnknownVariant)),
            })()
            .field("activation")?;
        }
        let group = FocusGroup::new(orientation, wrap, activation);
        if present & 8 == 0 {
            return Ok(group);
        }
        (|| {
            // Out-of-range integers share the range error with 0 and 1025.
            let columns = u16::try_from(integer(self.get(&object, &self.keys.columns)?)?)
                .map_err(|_| fail(tansy_core::FocusGroupError::ColumnsRange.into()))?;
            group
                .with_columns(columns)
                .map_err(|error| fail(error.into()))
        })()
        .field("columns")
    }

    /// Decodes the `accessibility` field at presence bit `bit` of a props shape into
    /// its canonical form: an empty declaration is `None`.
    fn declaration(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        bit: u32,
    ) -> Result<Option<Box<Accessibility>>, DecodeError> {
        if present & (1 << bit) == 0 {
            return Ok(None);
        }
        let declaration = self
            .accessibility(
                self.get(object, &self.keys.accessibility)
                    .field("accessibility")?,
            )
            .field("accessibility")?;
        Ok((!declaration.is_empty()).then(|| Box::new(declaration)))
    }

    fn accessibility(&mut self, value: Value<'_>) -> Result<Accessibility, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.role,
                &self.keys.label,
                &self.keys.hint,
                &self.keys.hidden,
                &self.keys.state,
                &self.keys.tooltip,
                &self.keys.value,
                &self.keys.live,
            ],
        )?;
        let mut result = Accessibility::default();
        if present & (1 << 0) != 0 {
            result.role =
                Some(role(self.get(&object, &self.keys.role).field("role")?).field("role")?);
        }
        if present & (1 << 1) != 0 {
            result.label = self
                .accessibility_text(self.get(&object, &self.keys.label).field("label")?)
                .field("label")?;
        }
        if present & (1 << 2) != 0 {
            result.hint = self
                .accessibility_text(self.get(&object, &self.keys.hint).field("hint")?)
                .field("hint")?;
        }
        if present & (1 << 3) != 0 {
            result.hidden =
                boolean(self.get(&object, &self.keys.hidden).field("hidden")?).field("hidden")?;
        }
        if present & (1 << 4) != 0 {
            result.state = self
                .accessibility_state(self.get(&object, &self.keys.state).field("state")?)
                .field("state")?;
        }
        if present & (1 << 5) != 0 {
            result.tooltip = self
                .accessibility_text(self.get(&object, &self.keys.tooltip).field("tooltip")?)
                .field("tooltip")?;
        }
        if present & (1 << 6) != 0 {
            result.value = self
                .accessibility_value(self.get(&object, &self.keys.value).field("value")?)
                .field("value")?;
        }
        if present & (1 << 7) != 0 {
            result.live = Some(
                match text(self.get(&object, &self.keys.live).field("live")?, 16)
                    .field("live")?
                    .as_str()
                {
                    "polite" => tansy_core::AccessibilityLive::Polite,
                    "assertive" => tansy_core::AccessibilityLive::Assertive,
                    _ => return Err(fail(Reason::UnknownVariant)).field("live"),
                },
            );
        }
        Ok(result)
    }

    /// Decodes the bounded text and complete validated numeric range.
    fn accessibility_value(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<Box<AccessibilityValue>>, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.text,
                &self.keys.now,
                &self.keys.min,
                &self.keys.max,
            ],
        )?;
        let text = if present & 1 != 0 {
            self.accessibility_text(self.get(&object, &self.keys.text).field("text")?)
                .field("text")?
        } else {
            None
        };
        let now = if present & 2 != 0 {
            Some(number(self.get(&object, &self.keys.now).field("now")?).field("now")?)
        } else {
            None
        };
        let min = if present & 4 != 0 {
            Some(number(self.get(&object, &self.keys.min).field("min")?).field("min")?)
        } else {
            None
        };
        let max = if present & 8 != 0 {
            Some(number(self.get(&object, &self.keys.max).field("max")?).field("max")?)
        } else {
            None
        };
        AccessibilityValue::new(text, now, min, max)
            .map_err(|error| fail(Reason::AccessibilityValue(error)))
    }

    fn accessibility_state(&self, value: Value<'_>) -> Result<AccessibilityState, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.disabled,
                &self.keys.selected,
                &self.keys.checked,
                &self.keys.expanded,
                &self.keys.busy,
            ],
        )?;
        let mut result = AccessibilityState::default();
        if present & (1 << 0) != 0 {
            result.disabled = boolean(self.get(&object, &self.keys.disabled).field("disabled")?)
                .field("disabled")?;
        }
        if present & (1 << 1) != 0 {
            result.selected = Some(
                boolean(self.get(&object, &self.keys.selected).field("selected")?)
                    .field("selected")?,
            );
        }
        if present & (1 << 2) != 0 {
            result.checked = Some(
                checked(self.get(&object, &self.keys.checked).field("checked")?)
                    .field("checked")?,
            );
        }
        if present & (1 << 3) != 0 {
            result.expanded = Some(
                boolean(self.get(&object, &self.keys.expanded).field("expanded")?)
                    .field("expanded")?,
            );
        }
        if present & (1 << 4) != 0 {
            result.busy =
                boolean(self.get(&object, &self.keys.busy).field("busy")?).field("busy")?;
        }
        Ok(result)
    }

    /// A label, hint, tooltip or value text: the length is checked against the per-string cap and the
    /// remaining batch text budget before the string is copied out of the engine.
    fn accessibility_text(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<AccessibilityText>, DecodeError> {
        let limit = MAX_ACCESSIBILITY_TEXT_BYTES.min(self.text_left);
        let string = text(value, limit).map_err(|mut error| {
            if matches!(error.reason, Reason::Budget(_)) {
                error.reason = Reason::Budget(if self.text_left < MAX_ACCESSIBILITY_TEXT_BYTES {
                    Budget::BatchTextBytes
                } else {
                    Budget::StringBytes
                });
            }
            error
        })?;
        self.text_left -= string.len();
        AccessibilityText::new(string).map_err(|error| fail(error.into()))
    }

    fn common_props(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        scrollable: Scrollable,
        focusable: bool,
    ) -> Result<Props, DecodeError> {
        let mut result = Props {
            focusable,
            ..Props::default()
        };
        if present & (1 << 0) != 0 {
            result.style = self
                .style(self.get(object, &self.keys.style).field("style")?)
                .map(Into::into)
                .field("style")?;
        }
        if present & (1 << 1) != 0 {
            result.hover_style = self
                .overlay(
                    self.get(object, &self.keys.hover_style)
                        .field("hover_style")?,
                )
                .field("hover_style")?;
        }
        if present & (1 << 2) != 0 {
            result.pressed_style = self
                .overlay(
                    self.get(object, &self.keys.pressed_style)
                        .field("pressed_style")?,
                )
                .field("pressed_style")?;
        }
        if present & (1 << 3) != 0 {
            result.press =
                boolean(self.get(object, &self.keys.press).field("press")?).field("press")?;
        }
        if present & (1 << 4) != 0 {
            result.hidden =
                boolean(self.get(object, &self.keys.hidden).field("hidden")?).field("hidden")?;
        }
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 7) != 0 {
            result.scroll =
                scroll(self.get(object, &self.keys.scroll).field("scroll")?).field("scroll")?;
        }
        if present & (1 << 5) != 0 {
            result.focus_style = self
                .overlay(
                    self.get(object, &self.keys.focus_style)
                        .field("focus_style")?,
                )
                .field("focus_style")?;
        }
        if present & (1 << 6) != 0 {
            result.focusable = boolean(self.get(object, &self.keys.focusable).field("focusable")?)
                .field("focusable")?;
        }
        if matches!(scrollable, Scrollable::Yes) && present & (1 << 8) != 0 {
            result.list = Some(
                self.list(self.get(object, &self.keys.list).field("list")?)
                    .field("list")?,
            );
        }
        Ok(result)
    }
    fn image_source(&mut self, value: Value<'_>) -> Result<tansy_core::ImageRequest, DecodeError> {
        let object = self.fields(value, &[&self.keys.request, &self.keys.value])?;
        let request =
            tansy_core::ImageRequestId::new(integer(self.get(&object, &self.keys.request)?)?)
                .map_err(|error| fail(error.into()))?;
        let (source, present) = self.scan(
            self.get(&object, &self.keys.value)?,
            &[
                &self.keys.bundle,
                &self.keys.file,
                &self.keys.data,
                &self.keys.dropped,
            ],
        )?;
        if present == 8 {
            let raw = integer(self.get(&source, &self.keys.dropped)?)?;
            let handle = u32::try_from(raw)
                .ok()
                .and_then(tansy_core::DroppedFileHandle::new)
                .ok_or_else(|| fail(Reason::Integer))?;
            return Ok(tansy_core::ImageRequest {
                request,
                value: tansy_core::ImageSource::Dropped(handle),
            });
        }
        let (key, cap) = match present {
            1 => (&self.keys.bundle, tansy_core::MAX_IMAGE_PATH_BYTES),
            2 => (&self.keys.file, tansy_core::MAX_IMAGE_PATH_BYTES),
            4 => (&self.keys.data, tansy_core::MAX_IMAGE_DATA_BYTES),
            _ => return Err(fail(Reason::VariantCount)),
        };
        let source =
            text(self.get(&source, key)?, cap.min(self.image_left)).map_err(|mut error| {
                if matches!(error.reason, Reason::Budget(_)) {
                    error.reason = Reason::Budget(if self.image_left < cap {
                        Budget::BatchImageBytes
                    } else {
                        Budget::ImageBytes
                    });
                }
                error
            })?;
        self.image_left -= source.len();
        let value = match present {
            1 => tansy_core::ImageSource::Bundle(source),
            2 => tansy_core::ImageSource::File(source),
            _ => tansy_core::ImageSource::Data(source),
        };
        Ok(tansy_core::ImageRequest { request, value })
    }

    fn resize_mode(value: Value<'_>) -> Result<tansy_core::ResizeMode, DecodeError> {
        match text(value, 16)?.as_str() {
            "contain" => Ok(tansy_core::ResizeMode::Contain),
            "cover" => Ok(tansy_core::ResizeMode::Cover),
            "stretch" => Ok(tansy_core::ResizeMode::Stretch),
            "center" => Ok(tansy_core::ResizeMode::Center),
            _ => Err(fail(Reason::UnknownVariant)),
        }
    }

    fn slider(&mut self, value: Value<'_>) -> Result<tansy_core::SliderProps, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.style,
                &self.keys.hover_style,
                &self.keys.pressed_style,
                &self.keys.press,
                &self.keys.hidden,
                &self.keys.focus_style,
                &self.keys.focusable,
                &self.keys.accessibility,
                &self.keys.default_value,
                &self.keys.min,
                &self.keys.max,
                &self.keys.step,
                &self.keys.disabled,
                &self.keys.value_change,
                &self.keys.slide,
                &self.keys.track_color,
                &self.keys.fill_color,
                &self.keys.thumb_color,
                &self.keys.value,
            ],
        )?;
        let mut result = tansy_core::SliderProps {
            props: self.common_props(&object, present, Scrollable::No, true)?,
            ..Default::default()
        };
        if present & (1 << 18) != 0 {
            result.value =
                Some(slider_number(self.get(&object, &self.keys.value)?).field("value")?);
        }
        result.props.accessibility = self.declaration(&object, present, 7)?;
        if present & (1 << 8) != 0 {
            result.default_value = Some(
                slider_number(self.get(&object, &self.keys.default_value)?)
                    .field("default_value")?,
            );
        }
        if present & (1 << 9) != 0 {
            result.min = slider_number(self.get(&object, &self.keys.min)?).field("min")?;
        }
        if present & (1 << 10) != 0 {
            result.max = slider_number(self.get(&object, &self.keys.max)?).field("max")?;
        }
        if present & (1 << 11) != 0 {
            result.step = slider_step(self.get(&object, &self.keys.step)?).field("step")?;
        }
        if present & (1 << 12) != 0 {
            result.disabled = boolean(self.get(&object, &self.keys.disabled)?).field("disabled")?;
        }
        if present & (1 << 13) != 0 {
            result.value_change =
                boolean(self.get(&object, &self.keys.value_change)?).field("value_change")?;
        }
        if present & (1 << 14) != 0 {
            result.slide = boolean(self.get(&object, &self.keys.slide)?).field("slide")?;
        }
        if present & (1 << 15) != 0 {
            result.track_color = Some(
                self.color(self.get(&object, &self.keys.track_color)?)
                    .field("track_color")?,
            );
        }
        if present & (1 << 16) != 0 {
            result.fill_color = Some(
                self.color(self.get(&object, &self.keys.fill_color)?)
                    .field("fill_color")?,
            );
        }
        if present & (1 << 17) != 0 {
            result.thumb_color = Some(
                self.color(self.get(&object, &self.keys.thumb_color)?)
                    .field("thumb_color")?,
            );
        }
        Ok(result)
    }

    fn stepper(&mut self, value: Value<'_>) -> Result<tansy_core::StepperProps, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.style,
                &self.keys.hover_style,
                &self.keys.pressed_style,
                &self.keys.press,
                &self.keys.hidden,
                &self.keys.focus_style,
                &self.keys.focusable,
                &self.keys.accessibility,
                &self.keys.default_value,
                &self.keys.min,
                &self.keys.max,
                &self.keys.step,
                &self.keys.disabled,
                &self.keys.value_change,
                &self.keys.wraps,
                &self.keys.autorepeat,
                &self.keys.value,
                &self.keys.date,
            ],
        )?;
        if present & (1 << 3) != 0 {
            return Err(fail(Reason::UnknownField)).field("press");
        }
        let mut result = tansy_core::StepperProps {
            props: self.common_props(&object, present, Scrollable::No, true)?,
            ..Default::default()
        };
        if present & (1 << 17) != 0 {
            result.date = Some(
                self.date_mode(self.get(&object, &self.keys.date)?)
                    .field("date")?,
            );
            result.min = -719_162.0;
            result.max = 2_932_896.0;
        }
        if present & (1 << 16) != 0 {
            result.value =
                Some(slider_number(self.get(&object, &self.keys.value)?).field("value")?);
        }
        result.props.accessibility = self.declaration(&object, present, 7)?;
        if present & (1 << 8) != 0 {
            result.default_value = Some(
                slider_number(self.get(&object, &self.keys.default_value)?)
                    .field("default_value")?,
            );
        }
        if present & (1 << 9) != 0 {
            result.min = slider_number(self.get(&object, &self.keys.min)?).field("min")?;
        }
        if present & (1 << 10) != 0 {
            result.max = slider_number(self.get(&object, &self.keys.max)?).field("max")?;
        }
        if present & (1 << 11) != 0 {
            result.step = slider_step(self.get(&object, &self.keys.step)?).field("step")?;
            if result.step <= 0.0 {
                return Err(fail(Reason::UnknownVariant)).field("step");
            }
        }
        if present & (1 << 12) != 0 {
            result.disabled = boolean(self.get(&object, &self.keys.disabled)?).field("disabled")?;
        }
        if present & (1 << 13) != 0 {
            result.value_change =
                boolean(self.get(&object, &self.keys.value_change)?).field("value_change")?;
        }
        if present & (1 << 14) != 0 {
            result.wraps = boolean(self.get(&object, &self.keys.wraps)?).field("wraps")?;
        }
        if present & (1 << 15) != 0 {
            result.autorepeat =
                boolean(self.get(&object, &self.keys.autorepeat)?).field("autorepeat")?;
        }
        Ok(result)
    }

    fn date_mode(&mut self, value: Value<'_>) -> Result<Box<tansy_core::DateMode>, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.arrows])?;
        Ok(Box::new(tansy_core::DateMode {
            arrows: if present & 1 != 0 {
                boolean(self.get(&object, &self.keys.arrows)?).field("arrows")?
            } else {
                true
            },
        }))
    }

    fn indicator(
        &mut self,
        value: Value<'_>,
    ) -> Result<tansy_core::ActivityIndicatorProps, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.style,
                &self.keys.hover_style,
                &self.keys.pressed_style,
                &self.keys.press,
                &self.keys.hidden,
                &self.keys.focus_style,
                &self.keys.focusable,
                &self.keys.animating,
                &self.keys.accessibility,
            ],
        )?;
        let mut props = self.common_props(&object, present, Scrollable::No, false)?;
        props.accessibility = self.declaration(&object, present, 8)?;
        Ok(tansy_core::ActivityIndicatorProps {
            props,
            animating: if present & (1 << 7) != 0 {
                boolean(self.get(&object, &self.keys.animating)?).field("animating")?
            } else {
                true
            },
        })
    }

    fn image(&mut self, value: Value<'_>) -> Result<tansy_core::ImageProps, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.style,
                &self.keys.hover_style,
                &self.keys.pressed_style,
                &self.keys.press,
                &self.keys.hidden,
                &self.keys.focus_style,
                &self.keys.focusable,
                &self.keys.source,
                &self.keys.resize_mode,
                &self.keys.load_start,
                &self.keys.load,
                &self.keys.error,
                &self.keys.accessibility,
                &self.keys.inactive_style,
            ],
        )?;
        if present & (1 << 7) == 0 {
            return Err(fail(Reason::MissingField)).field("source");
        }
        let mut props = self.common_props(&object, present, Scrollable::No, false)?;
        props.accessibility = self.declaration(&object, present, 12)?;
        self.inactive_style(&object, present, 13, &mut props)?;
        Ok(tansy_core::ImageProps {
            props,
            source: std::sync::Arc::new(
                self.image_source(self.get(&object, &self.keys.source)?)
                    .field("source")?,
            ),
            resize_mode: if present & (1 << 8) != 0 {
                Self::resize_mode(self.get(&object, &self.keys.resize_mode)?)?
            } else {
                tansy_core::ResizeMode::default()
            },
            load_start: present & (1 << 9) != 0
                && boolean(self.get(&object, &self.keys.load_start)?)?,
            load: present & (1 << 10) != 0 && boolean(self.get(&object, &self.keys.load)?)?,
            error: present & (1 << 11) != 0 && boolean(self.get(&object, &self.keys.error)?)?,
        })
    }

    fn input(&mut self, value: Value<'_>) -> Result<tansy_core::TextInputProps, DecodeError> {
        let input_keys = [
            &self.keys.style,
            &self.keys.hover_style,
            &self.keys.pressed_style,
            &self.keys.press,
            &self.keys.hidden,
            &self.keys.focus_style,
            &self.keys.focusable,
            &self.keys.default_value,
            &self.keys.placeholder,
            &self.keys.editable,
            &self.keys.max_length_utf16,
            &self.keys.value,
            &self.keys.change_text,
            &self.keys.submit,
            &self.keys.accessibility,
            &self.keys.multiline,
            &self.keys.combobox,
            &self.keys.inactive_style,
        ];
        let (object, present) = self.scan(value, &input_keys)?;
        let mut props = self.common_props(&object, present, Scrollable::No, true)?;
        props.accessibility = self.declaration(&object, present, 14)?;
        self.inactive_style(&object, present, 17, &mut props)?;
        let mut result = tansy_core::TextInputProps {
            props,
            ..tansy_core::TextInputProps::default()
        };
        if present & (1 << 7) != 0 {
            result.default_value = self
                .raw(
                    self.get(&object, &self.keys.default_value)
                        .field("default_value")?,
                )
                .field("default_value")?;
        }
        if present & (1 << 8) != 0 {
            result.placeholder = self
                .raw(
                    self.get(&object, &self.keys.placeholder)
                        .field("placeholder")?,
                )
                .field("placeholder")?;
        }
        if present & (1 << 9) != 0 {
            result.editable = boolean(self.get(&object, &self.keys.editable).field("editable")?)
                .field("editable")?;
        }
        if present & (1 << 10) != 0 {
            result.max_length_utf16 = Some(
                usize::try_from(
                    integer(
                        self.get(&object, &self.keys.max_length_utf16)
                            .field("max_length_utf16")?,
                    )
                    .field("max_length_utf16")?,
                )
                .map_err(|_| fail(Reason::Integer))
                .field("max_length_utf16")?,
            );
        }
        if present & (1 << 11) != 0 {
            result.value = Some(
                self.raw(self.get(&object, &self.keys.value).field("value")?)
                    .field("value")?,
            );
        }
        if present & (1 << 12) != 0 {
            result.change_text = boolean(
                self.get(&object, &self.keys.change_text)
                    .field("change_text")?,
            )
            .field("change_text")?;
        }
        if present & (1 << 13) != 0 {
            result.submit =
                boolean(self.get(&object, &self.keys.submit).field("submit")?).field("submit")?;
        }
        if present & (1 << 15) != 0 {
            result.multiline = Some(
                self.multiline(self.get(&object, &self.keys.multiline)?)
                    .field("multiline")?,
            );
        }
        if present & (1 << 16) != 0 {
            result.combobox = Some(
                self.combobox(self.get(&object, &self.keys.combobox)?)
                    .field("combobox")?,
            );
        }
        Ok(result)
    }

    fn combobox(&mut self, value: Value<'_>) -> Result<Box<tansy_core::Combobox>, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.list, &self.keys.button])?;
        Ok(Box::new(tansy_core::Combobox {
            list: if present & 1 != 0 {
                Some(id(self.get(&object, &self.keys.list)?).field("list")?)
            } else {
                None
            },
            button: if present & 2 != 0 {
                Some(id(self.get(&object, &self.keys.button)?).field("button")?)
            } else {
                None
            },
        }))
    }

    fn multiline(&mut self, value: Value<'_>) -> Result<tansy_core::Multiline, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[&self.keys.enter, &self.keys.min_lines, &self.keys.max_lines],
        )?;
        let enter = if present & 1 == 0 {
            tansy_core::InputEnter::Newline
        } else {
            match text(self.get(&object, &self.keys.enter).field("enter")?, 16)
                .field("enter")?
                .as_str()
            {
                "newline" => tansy_core::InputEnter::Newline,
                "submit" => tansy_core::InputEnter::Submit,
                _ => return Err(fail(Reason::UnknownVariant)),
            }
        };
        let minimum = if present & 2 == 0 {
            1
        } else {
            integer(self.get(&object, &self.keys.min_lines).field("min_lines")?)
                .field("min_lines")?
        };
        let maximum = if present & 4 == 0 {
            None
        } else {
            Some(
                integer(self.get(&object, &self.keys.max_lines).field("max_lines")?)
                    .field("max_lines")?,
            )
        };
        tansy_core::Multiline::new(enter, minimum, maximum)
            .map_err(|error| fail(Reason::Multiline(error)))
    }

    /// Exact variant shapes keep live and serde decoding in agreement.
    fn layer(&self, value: Value<'_>) -> Result<Layer, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[&self.keys.modal, &self.keys.popover, &self.keys.sheet],
        )?;
        match present {
            1 => self
                .modal_layer(self.get(&object, &self.keys.modal)?)
                .map(Layer::Modal)
                .field("modal"),
            2 => self
                .popover_layer(self.get(&object, &self.keys.popover)?)
                .map(Layer::Popover)
                .field("popover"),
            4 => self
                .sheet_layer(self.get(&object, &self.keys.sheet)?)
                .map(Layer::Sheet)
                .field("sheet"),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_anchor(&self, value: Value<'_>) -> Result<PopoverAnchor, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.node, &self.keys.point])?;
        match present {
            1 => id(self.get(&object, &self.keys.node)?)
                .map(PopoverAnchor::Node)
                .field("node"),
            2 => {
                let (point, length) = self
                    .array(self.get(&object, &self.keys.point)?, 2)
                    .field("point")?;
                if length != 2 {
                    return Err(fail(Reason::TupleLength(length)));
                }
                Ok(PopoverAnchor::Point([
                    finite(point.get(0_u32).map_err(engine)?)
                        .index(0)
                        .field("point")?,
                    finite(point.get(1_u32).map_err(engine)?)
                        .index(1)
                        .field("point")?,
                ]))
            }
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_layer(&self, value: Value<'_>) -> Result<PopoverLayer, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.anchor,
                &self.keys.side,
                &self.keys.align,
                &self.keys.offset,
                &self.keys.match_width,
                &self.keys.navigation,
                &self.keys.initial_focus,
            ],
        )?;
        let anchor = self
            .popover_anchor(self.get(&object, &self.keys.anchor).field("anchor")?)
            .field("anchor")?;
        let mut result = PopoverLayer {
            anchor,
            side: PopoverSide::default(),
            align: PopoverAlign::default(),
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::default(),
            initial_focus: PopoverInitialFocus::default(),
        };
        if present & (1 << 1) != 0 {
            result.side =
                popover_side(self.get(&object, &self.keys.side).field("side")?).field("side")?;
        }
        if present & (1 << 2) != 0 {
            result.align = popover_align(self.get(&object, &self.keys.align).field("align")?)
                .field("align")?;
        }
        if present & (1 << 3) != 0 {
            result.offset = nonnegative(self.get(&object, &self.keys.offset)?).field("offset")?;
        }
        if present & (1 << 4) != 0 {
            result.match_width =
                boolean(self.get(&object, &self.keys.match_width)?).field("match_width")?;
        }
        if present & (1 << 5) != 0 {
            result.navigation = popover_navigation(
                self.get(&object, &self.keys.navigation)
                    .field("navigation")?,
            )
            .field("navigation")?;
        }
        if present & (1 << 6) != 0 {
            result.initial_focus = popover_initial_focus(
                self.get(&object, &self.keys.initial_focus)
                    .field("initial_focus")?,
            )
            .field("initial_focus")?;
        }
        Ok(result)
    }

    fn sheet_layer(&self, value: Value<'_>) -> Result<tansy_core::SheetLayer, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.open])?;
        let mut result = tansy_core::SheetLayer::default();
        if present != 0 {
            result.open = boolean(self.get(&object, &self.keys.open)?).field("open")?;
        }
        Ok(result)
    }

    fn modal_layer(&self, value: Value<'_>) -> Result<ModalLayer, DecodeError> {
        let (object, present) = self.scan(value, &[&self.keys.animation, &self.keys.open])?;
        let mut result = ModalLayer::default();
        if present & (1 << 0) != 0 {
            result.animation =
                layer_animation(self.get(&object, &self.keys.animation)?).field("animation")?;
        }
        if present & (1 << 1) != 0 {
            result.open = boolean(self.get(&object, &self.keys.open)?).field("open")?;
        }
        Ok(result)
    }

    fn list(&self, value: Value<'_>) -> Result<Box<ListConfig>, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.axis,
                &self.keys.item_extent,
                &self.keys.overscan,
                &self.keys.estimated_item_extent,
                &self.keys.windowed,
                &self.keys.row_metadata,
                &self.keys.reorder,
                &self.keys.selection,
                &self.keys.outline,
            ],
        )?;
        let axis = match text(self.get(&object, &self.keys.axis).field("axis")?, 32)?.as_str() {
            "vertical" => ListAxis::Vertical,
            "horizontal" => ListAxis::Horizontal,
            _ => return Err(fail(Reason::UnknownVariant)),
        };
        let extent = match (present & (1 << 1) != 0, present & (1 << 3) != 0) {
            (true, false) => tansy_core::ListExtent::Fixed(
                ItemExtent::new(number(
                    self.get(&object, &self.keys.item_extent)
                        .field("item_extent")?,
                )?)
                .map_err(Reason::from)
                .map_err(fail)
                .field("item_extent")?,
            ),
            (false, true) => tansy_core::ListExtent::Estimated(
                tansy_core::EstimatedItemExtent::new(number(
                    self.get(&object, &self.keys.estimated_item_extent)
                        .field("estimated_item_extent")?,
                )?)
                .map_err(Reason::from)
                .map_err(fail)
                .field("estimated_item_extent")?,
            ),
            _ => return Err(fail(Reason::VariantCount)),
        };
        let overscan = if present & (1 << 2) != 0 {
            Some(
                Overscan::new(number(
                    self.get(&object, &self.keys.overscan).field("overscan")?,
                )?)
                .map_err(Reason::from)
                .map_err(fail)
                .field("overscan")?,
            )
        } else {
            None
        };
        let selection = if present & (1 << 7) != 0 {
            Some(
                self.selection_config(self.get(&object, &self.keys.selection)?)
                    .field("selection")?,
            )
        } else {
            None
        };
        Ok(Box::new(ListConfig {
            outline: if present & (1 << 8) != 0 {
                if !boolean(self.get(&object, &self.keys.outline)?).field("outline")? {
                    return Err(fail(Reason::UnknownVariant)).field("outline");
                }
                true
            } else {
                false
            },
            selection,
            row_metadata: if present & (1 << 5) != 0 {
                self.metadata(self.get(&object, &self.keys.row_metadata)?)
                    .field("row_metadata")?
            } else {
                tansy_core::ListMetadata::default()
            },
            windowed: if present & (1 << 4) != 0 {
                if !boolean(self.get(&object, &self.keys.windowed)?).field("windowed")? {
                    return Err(fail(Reason::UnknownVariant)).field("windowed");
                }
                true
            } else {
                false
            },
            reorder: if present & (1 << 6) != 0 {
                if !boolean(self.get(&object, &self.keys.reorder)?).field("reorder")? {
                    return Err(fail(Reason::UnknownVariant)).field("reorder");
                }
                true
            } else {
                false
            },
            axis,
            extent,
            overscan,
        }))
    }
    fn metadata(&self, value: Value<'_>) -> Result<tansy_core::ListMetadata, DecodeError> {
        let (array, length) = self.array(value, tansy_core::MAX_LIST_METADATA_ENTRIES)?;
        let remaining = self
            .metadata_left
            .get()
            .checked_sub(length)
            .ok_or_else(|| fail(Reason::Budget(Budget::BatchListMetadataEntries)))?;
        self.metadata_left.set(remaining);
        let mut entries = Vec::with_capacity(length);
        for position in 0..length {
            let decode = || {
                let position_u32 = u32::try_from(position).map_err(|_| fail(Reason::Integer))?;
                let (object, present) = self.scan(
                    array.get(position_u32).map_err(engine)?,
                    &[&self.keys.index, &self.keys.kind, &self.keys.sticky],
                )?;
                let index = list_integer(self.get(&object, &self.keys.index)?).field("index")?;
                let kind =
                    match text(self.get(&object, &self.keys.kind).field("kind")?, 32)?.as_str() {
                        "item" => tansy_core::ListRowKind::Item,
                        "header" => tansy_core::ListRowKind::Header,
                        "decoration" => tansy_core::ListRowKind::Decoration,
                        _ => return Err(fail(Reason::UnknownVariant)).field("kind"),
                    };
                let sticky = if present & (1 << 2) != 0 {
                    if !boolean(self.get(&object, &self.keys.sticky)?).field("sticky")? {
                        return Err(fail(Reason::UnknownVariant)).field("sticky");
                    }
                    true
                } else {
                    false
                };
                tansy_core::ListRowMetadata::new(index, kind, sticky)
                    .map_err(Reason::from)
                    .map_err(fail)
            };
            entries.push(decode().index(position)?);
        }
        tansy_core::ListMetadata::new(&entries)
            .map_err(Reason::from)
            .map_err(fail)
    }

    /// A state or drop overlay: `style` enforces map-only decoding.
    fn overlay(&self, value: Value<'_>) -> Result<Overlay, DecodeError> {
        self.style(value).map(Overlay::new)
    }

    /// Decodes the inactive-window overlay (v53) when its presence `bit` is set in the
    /// shape's scan list; View, Text, `TextInput` and Image each list the key.
    fn inactive_style(
        &self,
        object: &Object<'_>,
        present: Presence,
        bit: u32,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if present & (1 << bit) != 0 {
            props.inactive_style = self
                .overlay(self.get(object, &self.keys.inactive_style)?)
                .field("inactive_style")?;
        }
        Ok(())
    }
    fn patch<T>(
        &mut self,
        value: Value<'_>,
        decode: impl FnOnce(&mut Self, Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<Patch<T>, DecodeError> {
        if value.is_string() {
            return match text(value, 32)?.as_str() {
                "keep" => Ok(Patch::Keep),
                "reset" => Ok(Patch::Reset),
                _ => Err(fail(Reason::UnknownVariant)),
            };
        }
        let object = self.fields(value, &[&self.keys.set])?;
        Ok(Patch::Set(
            decode(self, self.get(&object, &self.keys.set).field("set")?).field("set")?,
        ))
    }
    fn scan_props_patch<'js>(
        &self,
        value: Value<'js>,
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        self.scan(
            value,
            &[
                &self.keys.style,
                &self.keys.hover_style,
                &self.keys.pressed_style,
                &self.keys.press,
                &self.keys.hidden,
                &self.keys.focus_style,
                &self.keys.focusable,
                &self.keys.scroll,
                &self.keys.list,
                &self.keys.default_value,
                &self.keys.placeholder,
                &self.keys.editable,
                &self.keys.max_length_utf16,
                &self.keys.value,
                &self.keys.change_text,
                &self.keys.submit,
                &self.keys.source,
                &self.keys.resize_mode,
                &self.keys.load_start,
                &self.keys.load,
                &self.keys.error,
                &self.keys.accessibility,
                &self.keys.animating,
                &self.keys.min,
                &self.keys.max,
                &self.keys.step,
                &self.keys.disabled,
                &self.keys.value_change,
                &self.keys.slide,
                &self.keys.track_color,
                &self.keys.fill_color,
                &self.keys.thumb_color,
                &self.keys.layer,
                &self.keys.multiline,
                &self.keys.context_menu,
                &self.keys.selectable,
                &self.keys.focus_group,
                &self.keys.drop,
                &self.keys.drop_style,
                &self.keys.selected_style,
                &self.keys.split,
                &self.keys.split_pane,
                &self.keys.outline_row,
                &self.keys.wraps,
                &self.keys.autorepeat,
                &self.keys.table,
                &self.keys.table_cell,
                &self.keys.number_of_lines,
                &self.keys.ellipsize_mode,
                &self.keys.window_drag,
                &self.keys.combobox,
                &self.keys.date,
                &self.keys.chevron,
                &self.keys.focus_entry,
                &self.keys.inactive_style,
            ],
        )
    }

    /// The inactive-window overlay patch (v53), at presence bit 54 of the `props_patch`
    /// scan list; absence keeps it.
    fn inactive_style_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Patch<Overlay>, DecodeError> {
        if present & (1 << 54) == 0 {
            return Ok(Patch::Keep);
        }
        self.patch(
            self.get(object, &self.keys.inactive_style)?,
            |decoder, value| decoder.overlay(value),
        )
        .field("inactive_style")
    }

    fn props_patch(&mut self, value: Value<'_>) -> Result<PropsPatch, DecodeError> {
        let (object, present) = self.scan_props_patch(value)?;
        let mut result = self.common_props_patch(&object, present)?;
        if present & (1 << 49) != 0 {
            result.window_drag = self
                .patch(self.get(&object, &self.keys.window_drag)?, |_, value| {
                    true_only(value)
                })
                .field("window_drag")?;
        }
        let stepper = tansy_core::StepperPatch {
            date: if present & (1 << 51) != 0 {
                self.patch(self.get(&object, &self.keys.date)?, Decoder::date_mode)
                    .field("date")?
            } else {
                Patch::Keep
            },
            wraps: if present & (1 << 43) != 0 {
                self.patch(self.get(&object, &self.keys.wraps)?, |_, value| {
                    boolean(value)
                })
                .field("wraps")?
            } else {
                Patch::Keep
            },
            autorepeat: if present & (1 << 44) != 0 {
                self.patch(self.get(&object, &self.keys.autorepeat)?, |_, value| {
                    boolean(value)
                })
                .field("autorepeat")?
            } else {
                Patch::Keep
            },
        };
        self.slider_patch(&object, present, &mut result)?;
        if !stepper.is_keep() {
            result.slider.get_or_insert_with(Box::default).stepper = Some(Box::new(stepper));
        }
        result.image = self.image_patch(&object, present)?;
        result.layer = self.layer_patch(&object, present)?;
        if present & (1 << 36) != 0 {
            result.focus_group = self
                .patch(
                    self.get(&object, &self.keys.focus_group)
                        .field("focus_group")?,
                    |decoder, value| decoder.focus_group(value),
                )
                .field("focus_group")?;
        }
        if present & (1 << 37) != 0 {
            result.drop = self
                .patch(
                    self.get(&object, &self.keys.drop).field("drop")?,
                    |decoder, value| decoder.drop(value),
                )
                .field("drop")?;
        }
        if present & (1 << 38) != 0 {
            result.drop_style = self
                .patch(
                    self.get(&object, &self.keys.drop_style)
                        .field("drop_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("drop_style")?;
        }
        if present & (1 << 39) != 0 {
            result.selected_style = self
                .patch(
                    self.get(&object, &self.keys.selected_style)?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("selected_style")?;
        }
        if present & (1 << 47) != 0 {
            result.number_of_lines = self
                .patch(
                    self.get(&object, &self.keys.number_of_lines)?,
                    |_, value| number_of_lines(value),
                )
                .field("number_of_lines")?;
        }
        if present & (1 << 48) != 0 {
            result.ellipsize_mode = self
                .patch(self.get(&object, &self.keys.ellipsize_mode)?, |_, value| {
                    ellipsize_mode(value)
                })
                .field("ellipsize_mode")?;
        }
        self.view_declarations_patch(&object, present, &mut result)?;
        result.context_menu = self.context_menu_patch(&object, present)?;
        if present & (1 << 35) != 0 {
            result.selectable = self
                .patch(
                    self.get(&object, &self.keys.selectable)
                        .field("selectable")?,
                    |_, value| boolean(value),
                )
                .field("selectable")?;
        }
        Ok(result)
    }

    /// Decodes rare View declaration patches at presence bits 40 through 42, 45, 46, 52
    /// and 53 of the `props_patch` scan list.
    fn view_declarations_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        if present & (1 << 40) != 0 {
            result.split = self
                .patch(self.get(object, &self.keys.split)?, |decoder, value| {
                    decoder.split(value)
                })
                .field("split")?;
        }
        if present & (1 << 41) != 0 {
            result.split_pane = self
                .patch(
                    self.get(object, &self.keys.split_pane)?,
                    |decoder, value| decoder.split_pane(value),
                )
                .field("split_pane")?;
        }
        if present & (1 << 42) != 0 {
            result.outline_row = self
                .patch(
                    self.get(object, &self.keys.outline_row)?,
                    |decoder, value| decoder.outline_row(value),
                )
                .field("outline_row")?;
        }
        if present & (1 << 45) != 0 {
            result.table = self
                .patch(self.get(object, &self.keys.table)?, |decoder, value| {
                    decoder.table(value)
                })
                .field("table")?;
        }
        if present & (1 << 46) != 0 {
            result.table_cell = self
                .patch(
                    self.get(object, &self.keys.table_cell)?,
                    |decoder, value| decoder.table_cell(value),
                )
                .field("table_cell")?;
        }
        if present & (1 << 52) != 0 {
            result.chevron = self
                .patch(self.get(object, &self.keys.chevron)?, |decoder, value| {
                    decoder.chevron(value)
                })
                .field("chevron")?;
        }
        if present & (1 << 53) != 0 {
            result.focus_entry = self
                .patch(self.get(object, &self.keys.focus_entry)?, |_, value| {
                    focus_entry(value)
                })
                .field("focus_entry")?;
        }
        Ok(())
    }

    /// Bit 34 is `context_menu` in the scan list of `props_patch`, past the 32-bit
    /// boundary like `layer`.
    fn context_menu_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Patch<bool>, DecodeError> {
        if present & (1 << 34) == 0 {
            return Ok(Patch::Keep);
        }
        self.patch(
            self.get(object, &self.keys.context_menu)
                .field("context_menu")?,
            |_, value| boolean(value),
        )
        .field("context_menu")
    }

    /// Bit 32 is `layer` in the scan list of `props_patch`. Explicit "keep" means no
    /// change and allocates nothing, as the serde wire normalises it.
    fn layer_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Option<Box<Patch<Layer>>>, DecodeError> {
        if present & (1 << 32) == 0 {
            return Ok(None);
        }
        let update = self
            .patch(
                self.get(object, &self.keys.layer).field("layer")?,
                |decoder, value| decoder.layer(value),
            )
            .field("layer")?;
        Ok((update != Patch::Keep).then(|| Box::new(update)))
    }

    fn common_props_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<PropsPatch, DecodeError> {
        let mut result = PropsPatch::default();
        if present & (1 << 0) != 0 {
            result.style = self
                .patch(
                    self.get(object, &self.keys.style).field("style")?,
                    |decoder, value| decoder.style(value).map(Into::into),
                )
                .field("style")?;
        }
        if present & (1 << 1) != 0 {
            result.hover_style = self
                .patch(
                    self.get(object, &self.keys.hover_style)
                        .field("hover_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("hover_style")?;
        }
        if present & (1 << 2) != 0 {
            result.pressed_style = self
                .patch(
                    self.get(object, &self.keys.pressed_style)
                        .field("pressed_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("pressed_style")?;
        }
        if present & (1 << 3) != 0 {
            result.press = self
                .patch(
                    self.get(object, &self.keys.press).field("press")?,
                    |_, value| boolean(value),
                )
                .field("press")?;
        }
        if present & (1 << 4) != 0 {
            result.hidden = self
                .patch(
                    self.get(object, &self.keys.hidden).field("hidden")?,
                    |_, value| boolean(value),
                )
                .field("hidden")?;
        }
        if present & (1 << 8) != 0 {
            let update = self
                .patch(
                    self.get(object, &self.keys.list).field("list")?,
                    |decoder, value| decoder.list(value),
                )
                .field("list")?;
            result.list = match update {
                Patch::Keep => None,
                Patch::Reset => Some(Box::new(Patch::Reset)),
                Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
            };
        }
        if present & (1 << 7) != 0 {
            result.scroll = self
                .patch(
                    self.get(object, &self.keys.scroll).field("scroll")?,
                    |_, value| scroll(value),
                )
                .field("scroll")?;
        }
        if present & (1 << 5) != 0 {
            result.focus_style = self
                .patch(
                    self.get(object, &self.keys.focus_style)
                        .field("focus_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("focus_style")?;
        }
        if present & (1 << 6) != 0 {
            result.focusable = self
                .patch(
                    self.get(object, &self.keys.focusable).field("focusable")?,
                    |_, value| boolean(value),
                )
                .field("focusable")?;
        }
        if present & (1 << 21) != 0 {
            let update = self
                .patch(
                    self.get(object, &self.keys.accessibility)
                        .field("accessibility")?,
                    Decoder::accessibility,
                )
                .field("accessibility")?;
            // Explicit "keep" means no change; normalise as the serde wire does.
            result.accessibility = (update != Patch::Keep).then(|| Box::new(update));
        }
        if present & (1 << 22) != 0 {
            result.animating = self
                .patch(self.get(object, &self.keys.animating)?, |_, value| {
                    boolean(value)
                })
                .field("animating")?;
        }
        result.inactive_style = self.inactive_style_patch(object, present)?;
        Ok(result)
    }

    fn slider_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        let mut slider = tansy_core::SliderPatch::default();
        let mut input_default = Patch::Keep;
        let input_present = present & !((1 << 9) | (1 << 13));
        let input_value = self.slider_value_patch(object, present, &mut slider)?;
        self.slider_default_patch(object, present, &mut slider, &mut input_default)?;
        if present & (1 << 23) != 0 {
            slider.min = self
                .patch(self.get(object, &self.keys.min)?, |_, value| {
                    slider_number(value)
                })
                .field("min")?;
        }
        if present & (1 << 24) != 0 {
            slider.max = self
                .patch(self.get(object, &self.keys.max)?, |_, value| {
                    slider_number(value)
                })
                .field("max")?;
        }
        if present & (1 << 25) != 0 {
            slider.step = self
                .patch(self.get(object, &self.keys.step)?, |_, value| {
                    slider_step(value)
                })
                .field("step")?;
        }
        if present & (1 << 26) != 0 {
            slider.disabled = self
                .patch(self.get(object, &self.keys.disabled)?, |_, value| {
                    boolean(value)
                })
                .field("disabled")?;
        }
        if present & (1 << 27) != 0 {
            slider.value_change = self
                .patch(self.get(object, &self.keys.value_change)?, |_, value| {
                    boolean(value)
                })
                .field("value_change")?;
        }
        if present & (1 << 28) != 0 {
            slider.slide = self
                .patch(self.get(object, &self.keys.slide)?, |_, value| {
                    boolean(value)
                })
                .field("slide")?;
        }
        if present & (1 << 29) != 0 {
            slider.track_color = self
                .patch(
                    self.get(object, &self.keys.track_color)?,
                    |decoder, value| decoder.color(value),
                )
                .field("track_color")?;
        }
        if present & (1 << 30) != 0 {
            slider.fill_color = self
                .patch(
                    self.get(object, &self.keys.fill_color)?,
                    |decoder, value| decoder.color(value),
                )
                .field("fill_color")?;
        }
        if present & (1 << 31) != 0 {
            slider.thumb_color = self
                .patch(
                    self.get(object, &self.keys.thumb_color)?,
                    |decoder, value| decoder.color(value),
                )
                .field("thumb_color")?;
        }
        result.slider = (!slider.is_keep()).then(|| Box::new(slider));
        result.input = self.input_patch(object, input_present)?;
        if input_value != Patch::Keep {
            result
                .input
                .get_or_insert_with(|| Box::new(TextInputPatch::default()))
                .value = input_value;
        }
        if input_default != Patch::Keep {
            result
                .input
                .get_or_insert_with(|| Box::new(TextInputPatch::default()))
                .default_value = input_default;
        }
        Ok(())
    }

    fn slider_value_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        slider: &mut tansy_core::SliderPatch,
    ) -> Result<Patch<String>, DecodeError> {
        let mut input_value = Patch::Keep;
        if present & (1 << 13) != 0 {
            let update = self
                .patch(self.get(object, &self.keys.value)?, |decoder, value| {
                    if value.is_number() {
                        Ok(SliderDefault::Number(slider_number(value)?))
                    } else {
                        decoder.raw(value).map(SliderDefault::Text)
                    }
                })
                .field("value")?;
            match update {
                Patch::Keep => {}
                Patch::Reset => input_value = Patch::Reset,
                Patch::Set(SliderDefault::Number(number)) => slider.value = Patch::Set(number),
                Patch::Set(SliderDefault::Text(text)) => input_value = Patch::Set(text),
            }
        }
        Ok(input_value)
    }

    fn slider_default_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        slider: &mut tansy_core::SliderPatch,
        input_default: &mut Patch<String>,
    ) -> Result<(), DecodeError> {
        if present & (1 << 9) != 0 {
            let value = self
                .get(object, &self.keys.default_value)
                .field("default_value")?;
            let update = self
                .patch(value, |decoder, value| {
                    if value.is_number() {
                        Ok(SliderDefault::Number(slider_number(value)?))
                    } else {
                        decoder.raw(value).map(SliderDefault::Text)
                    }
                })
                .field("default_value")?;
            match update {
                Patch::Keep => {}
                Patch::Reset => *input_default = Patch::Reset,
                Patch::Set(SliderDefault::Number(number)) => {
                    slider.default_value = Patch::Set(number);
                }
                Patch::Set(SliderDefault::Text(text)) => *input_default = Patch::Set(text),
            }
        }
        Ok(())
    }

    fn image_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Option<Box<tansy_core::ImagePatch>>, DecodeError> {
        let mut image = tansy_core::ImagePatch::default();
        if present & (1 << 16) != 0 {
            image.source = self.patch(self.get(object, &self.keys.source)?, |decoder, value| {
                decoder.image_source(value)
            })?;
        }
        if present & (1 << 17) != 0 {
            image.resize_mode = self
                .patch(self.get(object, &self.keys.resize_mode)?, |_, value| {
                    Self::resize_mode(value)
                })?;
        }
        if present & (1 << 18) != 0 {
            image.load_start = self
                .patch(self.get(object, &self.keys.load_start)?, |_, value| {
                    boolean(value)
                })?;
        }
        if present & (1 << 19) != 0 {
            image.load = self.patch(self.get(object, &self.keys.load)?, |_, value| {
                boolean(value)
            })?;
        }
        if present & (1 << 20) != 0 {
            image.error = self.patch(self.get(object, &self.keys.error)?, |_, value| {
                boolean(value)
            })?;
        }
        Ok((!image.is_keep()).then(|| Box::new(image)))
    }

    /// Decodes the flat input-only fields of a props patch into the boxed group, or
    /// `None` when none of them changes anything. Allocates only when one is present.
    fn input_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Option<Box<TextInputPatch>>, DecodeError> {
        // Bits 9 to 15, 33 and 50 are input keys in the `props_patch` scan list.
        const INPUT_KEYS: Presence = (0x7f << 9) | (1 << 33) | (1 << 50);
        if present & INPUT_KEYS == 0 {
            return Ok(None);
        }
        let mut result = TextInputPatch::default();
        if present & (1 << 9) != 0 {
            result.default_value = self
                .patch(
                    self.get(object, &self.keys.default_value)
                        .field("default_value")?,
                    Decoder::raw,
                )
                .field("default_value")?;
        }
        if present & (1 << 10) != 0 {
            result.placeholder = self
                .patch(
                    self.get(object, &self.keys.placeholder)
                        .field("placeholder")?,
                    Decoder::raw,
                )
                .field("placeholder")?;
        }
        if present & (1 << 11) != 0 {
            result.editable = self
                .patch(
                    self.get(object, &self.keys.editable).field("editable")?,
                    |_, value| boolean(value),
                )
                .field("editable")?;
        }
        if present & (1 << 12) != 0 {
            result.max_length_utf16 = self
                .patch(
                    self.get(object, &self.keys.max_length_utf16)
                        .field("max_length_utf16")?,
                    |_, value| usize::try_from(integer(value)?).map_err(|_| fail(Reason::Integer)),
                )
                .field("max_length_utf16")?;
        }
        if present & (1 << 13) != 0 {
            result.value = self
                .patch(
                    self.get(object, &self.keys.value).field("value")?,
                    Decoder::raw,
                )
                .field("value")?;
        }
        if present & (1 << 14) != 0 {
            result.change_text = self
                .patch(
                    self.get(object, &self.keys.change_text)
                        .field("change_text")?,
                    |_, value| boolean(value),
                )
                .field("change_text")?;
        }
        if present & (1 << 15) != 0 {
            result.submit = self
                .patch(
                    self.get(object, &self.keys.submit).field("submit")?,
                    |_, value| boolean(value),
                )
                .field("submit")?;
        }
        if present & (1 << 33) != 0 {
            result.multiline = self
                .patch(self.get(object, &self.keys.multiline)?, Decoder::multiline)
                .field("multiline")?;
        }
        if present & (1 << 50) != 0 {
            result.combobox = self
                .patch(self.get(object, &self.keys.combobox)?, Decoder::combobox)
                .field("combobox")?;
        }
        // Explicit "keep" fields mean no change; normalise as the serde wire does.
        Ok((!result.is_keep()).then(|| Box::new(result)))
    }
    fn length(&self, value: Value<'_>) -> Result<Length, DecodeError> {
        if value.is_string() {
            return if text(value, 32)? == "auto" {
                Ok(Length::Auto)
            } else {
                Err(fail(Reason::UnknownVariant))
            };
        }
        let (object, present) = self.scan(value, &[&self.keys.points, &self.keys.percent])?;
        match present {
            1 => Ok(Length::Points(
                nonnegative(self.get(&object, &self.keys.points).field("points")?)
                    .field("points")?,
            )),
            2 => Ok(Length::Percent(
                nonnegative(self.get(&object, &self.keys.percent).field("percent")?)
                    .field("percent")?,
            )),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn signed_length(&self, value: Value<'_>) -> Result<SignedLength, DecodeError> {
        if value.is_string() {
            return if text(value, 32)? == "auto" {
                Ok(SignedLength::Auto)
            } else {
                Err(fail(Reason::UnknownVariant))
            };
        }
        let (object, present) = self.scan(value, &[&self.keys.points, &self.keys.percent])?;
        match present {
            1 => Ok(SignedLength::Points(
                finite(self.get(&object, &self.keys.points).field("points")?).field("points")?,
            )),
            2 => Ok(SignedLength::Percent(
                finite(self.get(&object, &self.keys.percent).field("percent")?).field("percent")?,
            )),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn tuple<T>(
        &self,
        value: Value<'_>,
        decode: impl Fn(Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<[T; 4], DecodeError> {
        let (object, length) = self.array(value, 4)?;
        if length != 4 {
            return Err(fail(Reason::TupleLength(length)));
        }
        let item = |index: u32| decode(object.get(index).map_err(engine)?).index(index as usize);
        Ok([item(0)?, item(1)?, item(2)?, item(3)?])
    }
    fn color(&self, value: Value<'_>) -> Result<Color, DecodeError> {
        self.tuple(value, |value| {
            u8::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
        })
        .map(Color::from)
    }
    fn padding(&self, value: Value<'_>) -> Result<Edges<NonNegative>, DecodeError> {
        self.tuple(value, nonnegative).map(Edges::from)
    }
    fn margin(&self, value: Value<'_>) -> Result<Edges, DecodeError> {
        self.tuple(value, finite).map(Edges::from)
    }
    fn inset(&self, value: Value<'_>) -> Result<Edges<SignedLength>, DecodeError> {
        self.tuple(value, |edge| self.signed_length(edge))
            .map(Edges::from)
    }
    // Keep the complete fixed schema together so field order and presence bits agree.
    #[allow(clippy::too_many_lines)]
    fn style(&self, value: Value<'_>) -> Result<Style, DecodeError> {
        let (object, present) = self.scan(
            value,
            &[
                &self.keys.direction,
                &self.keys.justify,
                &self.keys.align,
                &self.keys.gap,
                &self.keys.padding,
                &self.keys.margin,
                &self.keys.width,
                &self.keys.height,
                &self.keys.min_width,
                &self.keys.min_height,
                &self.keys.max_width,
                &self.keys.max_height,
                &self.keys.basis,
                &self.keys.grow,
                &self.keys.shrink,
                &self.keys.border_width,
                &self.keys.border_radius,
                &self.keys.font_size,
                &self.keys.line_height,
                &self.keys.background,
                &self.keys.border_color,
                &self.keys.color,
                &self.keys.opacity,
                &self.keys.font_weight,
                &self.keys.text_align,
                &self.keys.overflow,
                &self.keys.cursor,
                &self.keys.transition_duration,
                &self.keys.transition_easing,
                &self.keys.position,
                &self.keys.inset,
            ],
        )?;
        let mut result = Style::default();
        if present & (1 << 0) != 0 {
            result.direction = Some(
                direction(self.get(&object, &self.keys.direction).field("direction")?)
                    .field("direction")?,
            );
        }
        if present & (1 << 1) != 0 {
            result.justify = Some(
                justify(self.get(&object, &self.keys.justify).field("justify")?)
                    .field("justify")?,
            );
        }
        if present & (1 << 2) != 0 {
            result.align =
                Some(align(self.get(&object, &self.keys.align).field("align")?).field("align")?);
        }
        if present & (1 << 3) != 0 {
            result.gap =
                Some(nonnegative(self.get(&object, &self.keys.gap).field("gap")?).field("gap")?);
        }
        if present & (1 << 4) != 0 {
            result.padding = Some(
                self.padding(self.get(&object, &self.keys.padding).field("padding")?)
                    .field("padding")?,
            );
        }
        if present & (1 << 5) != 0 {
            result.margin = Some(
                self.margin(self.get(&object, &self.keys.margin).field("margin")?)
                    .field("margin")?,
            );
        }
        if present & (1 << 6) != 0 {
            result.width = Some(
                self.length(self.get(&object, &self.keys.width).field("width")?)
                    .field("width")?,
            );
        }
        if present & (1 << 7) != 0 {
            result.height = Some(
                self.length(self.get(&object, &self.keys.height).field("height")?)
                    .field("height")?,
            );
        }
        if present & (1 << 8) != 0 {
            result.min_width = Some(
                self.length(self.get(&object, &self.keys.min_width).field("min_width")?)
                    .field("min_width")?,
            );
        }
        if present & (1 << 9) != 0 {
            result.min_height = Some(
                self.length(
                    self.get(&object, &self.keys.min_height)
                        .field("min_height")?,
                )
                .field("min_height")?,
            );
        }
        if present & (1 << 10) != 0 {
            result.max_width = Some(
                self.length(self.get(&object, &self.keys.max_width).field("max_width")?)
                    .field("max_width")?,
            );
        }
        if present & (1 << 11) != 0 {
            result.max_height = Some(
                self.length(
                    self.get(&object, &self.keys.max_height)
                        .field("max_height")?,
                )
                .field("max_height")?,
            );
        }
        if present & (1 << 12) != 0 {
            result.basis = Some(
                self.length(self.get(&object, &self.keys.basis).field("basis")?)
                    .field("basis")?,
            );
        }
        if present & (1 << 13) != 0 {
            result.grow =
                Some(nonnegative(self.get(&object, &self.keys.grow).field("grow")?).field("grow")?);
        }
        if present & (1 << 14) != 0 {
            result.shrink = Some(
                nonnegative(self.get(&object, &self.keys.shrink).field("shrink")?)
                    .field("shrink")?,
            );
        }
        if present & (1 << 15) != 0 {
            result.border_width = Some(
                nonnegative(
                    self.get(&object, &self.keys.border_width)
                        .field("border_width")?,
                )
                .field("border_width")?,
            );
        }
        if present & (1 << 16) != 0 {
            result.border_radius = Some(
                nonnegative(
                    self.get(&object, &self.keys.border_radius)
                        .field("border_radius")?,
                )
                .field("border_radius")?,
            );
        }
        if present & (1 << 17) != 0 {
            result.font_size = Some(
                nonnegative(self.get(&object, &self.keys.font_size).field("font_size")?)
                    .field("font_size")?,
            );
        }
        if present & (1 << 18) != 0 {
            result.line_height = Some(
                nonnegative(
                    self.get(&object, &self.keys.line_height)
                        .field("line_height")?,
                )
                .field("line_height")?,
            );
        }
        if present & (1 << 19) != 0 {
            result.background = Some(
                self.color(
                    self.get(&object, &self.keys.background)
                        .field("background")?,
                )
                .field("background")?,
            );
        }
        if present & (1 << 20) != 0 {
            result.border_color = Some(
                self.color(
                    self.get(&object, &self.keys.border_color)
                        .field("border_color")?,
                )
                .field("border_color")?,
            );
        }
        if present & (1 << 21) != 0 {
            result.color = Some(
                self.color(self.get(&object, &self.keys.color).field("color")?)
                    .field("color")?,
            );
        }
        if present & (1 << 22) != 0 {
            result.opacity = Some(
                opacity(self.get(&object, &self.keys.opacity).field("opacity")?)
                    .field("opacity")?,
            );
        }
        if present & (1 << 23) != 0 {
            result.font_weight = Some(
                font_weight(
                    self.get(&object, &self.keys.font_weight)
                        .field("font_weight")?,
                )
                .field("font_weight")?,
            );
        }
        if present & (1 << 24) != 0 {
            result.text_align = Some(
                text_align(
                    self.get(&object, &self.keys.text_align)
                        .field("text_align")?,
                )
                .field("text_align")?,
            );
        }
        if present & (1 << 25) != 0 {
            result.overflow = Some(
                overflow(self.get(&object, &self.keys.overflow).field("overflow")?)
                    .field("overflow")?,
            );
        }
        if present & (1 << 26) != 0 {
            result.cursor = Some(
                cursor(self.get(&object, &self.keys.cursor).field("cursor")?).field("cursor")?,
            );
        }
        if present & (1 << 27) != 0 {
            result.transition_duration = Some(
                transition_duration(
                    self.get(&object, &self.keys.transition_duration)
                        .field("transition_duration")?,
                )
                .field("transition_duration")?,
            );
        }
        if present & (1 << 28) != 0 {
            result.transition_easing = Some(
                transition_easing(
                    self.get(&object, &self.keys.transition_easing)
                        .field("transition_easing")?,
                )
                .field("transition_easing")?,
            );
        }
        if present & (1 << 29) != 0 {
            result.position = Some(
                position(self.get(&object, &self.keys.position).field("position")?)
                    .field("position")?,
            );
        }
        if present & (1 << 30) != 0 {
            result.inset = Some(
                self.inset(self.get(&object, &self.keys.inset).field("inset")?)
                    .field("inset")?,
            );
        }
        Ok(result)
    }
}
fn transition_duration(value: Value<'_>) -> Result<TransitionDuration, DecodeError> {
    TransitionDuration::new(number(value)?).map_err(|error| fail(Reason::Range(error)))
}
fn transition_easing(value: Value<'_>) -> Result<TransitionEasing, DecodeError> {
    match text(value, 32)?.as_str() {
        "linear" => Ok(TransitionEasing::Linear),
        "ease_in" => Ok(TransitionEasing::EaseIn),
        "ease_out" => Ok(TransitionEasing::EaseOut),
        "ease_in_out" => Ok(TransitionEasing::EaseInOut),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn split_thickness(value: Value<'_>) -> Result<tansy_core::SplitThickness, DecodeError> {
    tansy_core::SplitThickness::new(number(value)?).map_err(|error| fail(error.into()))
}
fn split_priority(value: Value<'_>) -> Result<tansy_core::SplitPriority, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    tansy_core::SplitPriority::new(value).map_err(|error| fail(error.into()))
}
fn divider_drag(value: Value<'_>) -> Result<tansy_core::DividerDrag, DecodeError> {
    match text(value, 32)?.as_str() {
        "adjacent" => Ok(tansy_core::DividerDrag::Adjacent),
        "last" => Ok(tansy_core::DividerDrag::Last),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn chevron_direction(value: Value<'_>) -> Result<tansy_core::ChevronDirection, DecodeError> {
    match text(value, 32)?.as_str() {
        "down" => Ok(tansy_core::ChevronDirection::Down),
        "up_down" => Ok(tansy_core::ChevronDirection::UpDown),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn direction(value: Value<'_>) -> Result<Direction, DecodeError> {
    match text(value, 32)?.as_str() {
        "row" => Ok(Direction::Row),
        "column" => Ok(Direction::Column),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn justify(value: Value<'_>) -> Result<Justify, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(Justify::Start),
        "center" => Ok(Justify::Center),
        "end" => Ok(Justify::End),
        "space_between" => Ok(Justify::SpaceBetween),
        "space_around" => Ok(Justify::SpaceAround),
        "space_evenly" => Ok(Justify::SpaceEvenly),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn align(value: Value<'_>) -> Result<Align, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(Align::Start),
        "center" => Ok(Align::Center),
        "end" => Ok(Align::End),
        "stretch" => Ok(Align::Stretch),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn font_weight(value: Value<'_>) -> Result<FontWeight, DecodeError> {
    match text(value, 32)?.as_str() {
        "normal" => Ok(FontWeight::Normal),
        "medium" => Ok(FontWeight::Medium),
        "semibold" => Ok(FontWeight::Semibold),
        "bold" => Ok(FontWeight::Bold),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn position(value: Value<'_>) -> Result<Position, DecodeError> {
    match text(value, 32)?.as_str() {
        "relative" => Ok(Position::Relative),
        "absolute" => Ok(Position::Absolute),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn overflow(value: Value<'_>) -> Result<Overflow, DecodeError> {
    match text(value, 32)?.as_str() {
        "visible" => Ok(Overflow::Visible),
        "hidden" => Ok(Overflow::Hidden),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn cursor(value: Value<'_>) -> Result<Cursor, DecodeError> {
    match text(value, 32)?.as_str() {
        "default" => Ok(Cursor::Default),
        "pointer" => Ok(Cursor::Pointer),
        "text" => Ok(Cursor::Text),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn scroll(value: Value<'_>) -> Result<Scroll, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(Scroll::None),
        "vertical" => Ok(Scroll::Vertical),
        "horizontal" => Ok(Scroll::Horizontal),
        "both" => Ok(Scroll::Both),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn layer_animation(value: Value<'_>) -> Result<LayerAnimation, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(LayerAnimation::None),
        "fade" => Ok(LayerAnimation::Fade),
        "slide" => Ok(LayerAnimation::Slide),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn popover_side(value: Value<'_>) -> Result<PopoverSide, DecodeError> {
    match text(value, 32)?.as_str() {
        "top" => Ok(PopoverSide::Top),
        "bottom" => Ok(PopoverSide::Bottom),
        "left" => Ok(PopoverSide::Left),
        "right" => Ok(PopoverSide::Right),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_align(value: Value<'_>) -> Result<PopoverAlign, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(PopoverAlign::Start),
        "center" => Ok(PopoverAlign::Center),
        "end" => Ok(PopoverAlign::End),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_navigation(value: Value<'_>) -> Result<PopoverNavigation, DecodeError> {
    match text(value, 32)?.as_str() {
        "menu" => Ok(PopoverNavigation::Menu),
        "tab" => Ok(PopoverNavigation::Tab),
        "none" => Ok(PopoverNavigation::None),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_initial_focus(value: Value<'_>) -> Result<PopoverInitialFocus, DecodeError> {
    match text(value, 32)?.as_str() {
        "first" => Ok(PopoverInitialFocus::First),
        "checked" => Ok(PopoverInitialFocus::Checked),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn role(value: Value<'_>) -> Result<AccessibilityRole, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(AccessibilityRole::None),
        "button" => Ok(AccessibilityRole::Button),
        "link" => Ok(AccessibilityRole::Link),
        "text" => Ok(AccessibilityRole::Text),
        "header" => Ok(AccessibilityRole::Header),
        "image" => Ok(AccessibilityRole::Image),
        "checkbox" => Ok(AccessibilityRole::CheckBox),
        "switch" => Ok(AccessibilityRole::Switch),
        "radio" => Ok(AccessibilityRole::Radio),
        "radiogroup" => Ok(AccessibilityRole::RadioGroup),
        "tab" => Ok(AccessibilityRole::Tab),
        "tablist" => Ok(AccessibilityRole::TabList),
        "tabpanel" => Ok(AccessibilityRole::TabPanel),
        "list" => Ok(AccessibilityRole::List),
        "menu" => Ok(AccessibilityRole::Menu),
        "menuitem" => Ok(AccessibilityRole::MenuItem),
        "menuitemcheckbox" => Ok(AccessibilityRole::MenuItemCheckBox),
        "menuitemradio" => Ok(AccessibilityRole::MenuItemRadio),
        "toolbar" => Ok(AccessibilityRole::Toolbar),
        "alert" => Ok(AccessibilityRole::Alert),
        "textbox" => Ok(AccessibilityRole::TextBox),
        "searchbox" => Ok(AccessibilityRole::SearchBox),
        "dialog" => Ok(AccessibilityRole::Dialog),
        "alertdialog" => Ok(AccessibilityRole::AlertDialog),
        "combobox" => Ok(AccessibilityRole::ComboBox),
        "progressbar" => Ok(AccessibilityRole::ProgressBar),
        "grid" => Ok(AccessibilityRole::Grid),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn checked(value: Value<'_>) -> Result<Checked, DecodeError> {
    if let Some(value) = value.as_bool() {
        return Ok(if value { Checked::True } else { Checked::False });
    }
    if !value.is_string() {
        return Err(fail(Reason::Type("boolean or \"mixed\"")));
    }
    match text(value, 32)?.as_str() {
        "mixed" => Ok(Checked::Mixed),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
fn text_align(value: Value<'_>) -> Result<TextAlign, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(TextAlign::Start),
        "center" => Ok(TextAlign::Center),
        "end" => Ok(TextAlign::End),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
pub(crate) fn acknowledgement(
    value: Value<'_>,
    keys: &Keys,
) -> Result<Acknowledgement, DecodeError> {
    let decoder = Decoder::<true> {
        keys,
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let object = decoder
        .fields(value, &[&keys.version])
        .field("acknowledge")?;
    Ok(Acknowledgement {
        version: version(decoder.get(&object, &keys.version)?)
            .field("version")
            .field("acknowledge")?,
    })
}
pub(crate) fn batch(value: Value<'_>, keys: &Keys) -> Result<Batch, DecodeError> {
    batch_impl::<true>(value, keys)
}
#[cfg(test)]
pub(crate) fn benchmark_batch<const STRICT: bool>(
    value: Value<'_>,
    keys: &Keys,
) -> Result<Batch, DecodeError> {
    batch_impl::<STRICT>(value, keys)
}
fn batch_impl<const STRICT: bool>(value: Value<'_>, keys: &Keys) -> Result<Batch, DecodeError> {
    let mut decoder = Decoder::<STRICT> {
        keys,
        text_left: MAX_BATCH_TEXT_BYTES,
        image_left: tansy_core::MAX_BATCH_IMAGE_BYTES,
        metadata_left: std::cell::Cell::new(tansy_core::MAX_BATCH_LIST_METADATA_ENTRIES),
    };
    let object = decoder.fields(value, &[&keys.version, &keys.ops])?;
    let version = version(decoder.get(&object, &keys.version)?).field("version")?;
    let (array, length) = decoder
        .array(decoder.get(&object, &keys.ops)?, MAX_OPS)
        .field("ops")?;
    let mut ops = Vec::with_capacity(length);
    for index in 0..length {
        let index_u32 = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
        ops.push(
            decoder
                .op(array.get(index_u32).map_err(engine)?)
                .index(index)
                .field("ops")?,
        );
    }
    Ok(Batch { version, ops })
}

enum SliderDefault {
    Text(String),
    Number(f64),
}

fn slider_number(value: Value<'_>) -> Result<f64, DecodeError> {
    tansy_core::slider::validate_number(number(value)?).map_err(|error| fail(error.into()))
}

fn slider_step(value: Value<'_>) -> Result<f64, DecodeError> {
    let value = slider_number(value)?;
    if value < 0.0 {
        return Err(fail(
            tansy_core::ValueError::BelowMinimum {
                value,
                minimum: 0.0,
            }
            .into(),
        ));
    }
    Ok(value)
}

fn list_integer(value: Value<'_>) -> Result<u32, DecodeError> {
    u32::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
}

// Retain engine strings during preflight: every length is bounded before any
// display payload is copied into Rust-owned strings.
fn alert_string<'js>(
    value: Value<'js>,
    limit: usize,
    total: &mut usize,
) -> Result<rquickjs::String<'js>, DecodeError> {
    let string = value
        .into_string()
        .ok_or_else(|| fail(Reason::Type("string")))?;
    let length = string.clone().to_cstring().map_err(engine)?.len();
    if length > limit || length > tansy_core::MAX_ALERT_PAYLOAD_BYTES - *total {
        return Err(fail(Reason::Budget(Budget::StringBytes)));
    }
    *total += length;
    Ok(string)
}

fn alert_copy(string: &rquickjs::String<'_>, label: bool) -> Result<String, DecodeError> {
    // Checked UTF-8 conversion rejects QuickJS's encoded lone surrogates.
    let text = string.to_string().map_err(engine)?;
    if text.contains('\0') {
        return Err(fail(Reason::Alert(tansy_core::AlertValidationError::Nul)));
    }
    if label && (text.is_empty() || text.contains(['\r', '\n'])) {
        return Err(fail(Reason::Alert(tansy_core::AlertValidationError::Label)));
    }
    Ok(text)
}

struct AlertButtonInput<'js> {
    text: rquickjs::String<'js>,
    style: tansy_core::AlertButtonStyle,
}

/// Decodes only bounded owned data; never emits a request or mutates the tree.
pub(crate) fn alert(
    value: Value<'_>,
    keys: &Keys,
    request_id: tansy_core::AlertRequestId,
) -> Result<tansy_core::AlertRequest, DecodeError> {
    let decoder = Decoder::<true> {
        keys,
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let (object, present) = decoder.alert_object(
        value,
        &[
            &keys.root,
            &keys.title,
            &keys.buttons,
            &keys.level,
            &keys.message,
        ],
    )?;
    if present & 15 != 15 {
        return Err(fail(Reason::MissingField));
    }
    let root = id(decoder.get(&object, &keys.root)?).field("root")?;
    let level = match text(decoder.get(&object, &keys.level)?, 32)?.as_str() {
        "info" => tansy_core::AlertLevel::Info,
        "warning" => tansy_core::AlertLevel::Warning,
        "critical" => tansy_core::AlertLevel::Critical,
        _ => return Err(fail(Reason::UnknownVariant)).field("level"),
    };
    let mut total = 0;
    let title = alert_string(
        decoder.get(&object, &keys.title)?,
        tansy_core::MAX_ALERT_TITLE_BYTES,
        &mut total,
    )
    .field("title")?;
    let message = if present & 16 != 0 {
        Some(
            alert_string(
                decoder.get(&object, &keys.message)?,
                tansy_core::MAX_ALERT_MESSAGE_BYTES,
                &mut total,
            )
            .field("message")?,
        )
    } else {
        None
    };
    let inputs = decoder
        .alert_buttons(decoder.get(&object, &keys.buttons)?, &mut total)
        .field("buttons")?;
    // All input reads and aggregate bounds precede native display-string copying.
    let title = alert_copy(&title, false).field("title")?;
    let message = message
        .as_ref()
        .map(|message| alert_copy(message, false))
        .transpose()
        .field("message")?
        .filter(|message| !message.is_empty());
    if title.is_empty() && message.is_none() {
        return Err(fail(Reason::Alert(
            tansy_core::AlertValidationError::EmptyContent,
        )));
    }
    let buttons = inputs
        .iter()
        .map(|input| {
            Ok(tansy_core::AlertButton {
                text: alert_copy(&input.text, true)?,
                style: input.style,
            })
        })
        .collect::<Result<_, DecodeError>>()?;
    Ok(tansy_core::AlertRequest {
        id: request_id,
        root,
        title,
        message,
        buttons,
        level,
    })
}

impl Decoder<'_> {
    fn alert_buttons<'js>(
        &self,
        buttons_value: Value<'js>,
        total: &mut usize,
    ) -> Result<Vec<AlertButtonInput<'js>>, DecodeError> {
        let keys = self.keys;

        let is_array: bool = keys
            .array_is_array
            .clone()
            .restore(buttons_value.ctx())
            .map_err(engine)?
            .call((buttons_value.clone(),))
            .map_err(engine)?;
        if !is_array {
            return Err(fail(Reason::Type("array"))).field("buttons");
        }
        let buttons = buttons_value
            .into_object()
            .ok_or_else(|| fail(Reason::Type("array")))?;
        let length = usize::try_from(integer(self.get(&buttons, &keys.length)?)?)
            .map_err(|_| fail(Reason::Integer))?;
        if length == 0 || length > tansy_core::MAX_ALERT_BUTTONS {
            return Err(fail(Reason::Alert(
                tansy_core::AlertValidationError::ButtonCount,
            )));
        }
        let mut inputs = Vec::with_capacity(length);
        let mut cancel = false;
        for index in 0..length {
            let index_u32 = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
            let (button, fields) = self
                .alert_object(
                    buttons.get(index_u32).map_err(engine)?,
                    &[&keys.text, &keys.style],
                )
                .index(index)
                .field("buttons")?;
            if fields & 1 == 0 {
                return Err(fail(Reason::MissingField));
            }
            let style = if fields & 2 == 0 {
                tansy_core::AlertButtonStyle::Default
            } else {
                match text(self.get(&button, &keys.style)?, 32)?.as_str() {
                    "default" => tansy_core::AlertButtonStyle::Default,
                    "cancel" if !cancel => {
                        cancel = true;
                        tansy_core::AlertButtonStyle::Cancel
                    }
                    "cancel" => {
                        return Err(fail(Reason::Alert(
                            tansy_core::AlertValidationError::CancelCount,
                        )));
                    }
                    "destructive" => {
                        return Err(fail(Reason::Alert(
                            tansy_core::AlertValidationError::Destructive,
                        )));
                    }
                    _ => return Err(fail(Reason::UnknownVariant)),
                }
            };
            inputs.push(AlertButtonInput {
                text: alert_string(
                    self.get(&button, &keys.text)?,
                    tansy_core::MAX_ALERT_LABEL_BYTES,
                    total,
                )
                .index(index)
                .field("buttons")?,
                style,
            });
        }

        Ok(inputs)
    }

    fn alert_object<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        let is_array: bool = self
            .keys
            .array_is_array
            .clone()
            .restore(value.ctx())
            .map_err(engine)?
            .call((value.clone(),))
            .map_err(engine)?;
        if is_array {
            return Err(fail(Reason::Type("object")));
        }
        self.scan(value, allowed)
    }
}

#[cfg(test)]
mod scroll_tests {
    #[test]
    fn scroll_numbers_preserve_bounds_and_error_paths() -> Result<(), Box<dyn std::error::Error>> {
        use super::{Keys, batch};
        use tansy_core::Op;
        let runtime = rquickjs::Runtime::new()?;
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = Keys::new(&ctx)?;
            for target in [
                "index:-0,view_position:-0,view_offset:-0",
                "offset:-0",
                "offset:2**50",
                "index:2**24-1,view_position:1,view_offset:-(2**24)",
                "end:true",
            ] {
                let source = format!(
                    "({{version:{},ops:[{{op:'scroll_list',id:65536,{target}}}]}})",
                    tansy_core::PROTOCOL_VERSION
                );
                let decoded = batch(ctx.eval(source)?, &keys)?;
                assert!(matches!(decoded.ops.first(), Some(Op::ScrollList(_))));
            }
            for value in ["NaN", "Infinity", "-Infinity", "undefined", "null"] {
                for (target, field) in [
                    (format!("index:{value}"), "index"),
                    (format!("index:0,view_position:{value}"), "view_position"),
                    (format!("index:0,view_offset:{value}"), "view_offset"),
                    (format!("offset:{value}"), "offset"),
                ] {
                    let source = format!(
                        "({{version:{},ops:[{{op:'scroll_list',id:65536,{target}}}]}})",
                        tansy_core::PROTOCOL_VERSION
                    );
                    let decoded = batch(ctx.eval(source)?, &keys);
                    assert!(decoded.is_err(), "{target}");
                    if let Err(error) = decoded {
                        assert!(
                            error.to_string().contains(&format!("ops[0].{field}")),
                            "{error}"
                        );
                    }
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod menu_tests {
    #[test]
    fn menu_live_bounds_and_hostile_values() -> Result<(), Box<dyn std::error::Error>> {
        use super::{Keys, batch};
        let runtime = rquickjs::Runtime::new()?;
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = Keys::new(&ctx)?;
            for (menu, accepted) in [
                ("null", true),
                ("{app_items:[],menus:[]}", true),
                ("{app_items:[{item:17,label:'New',shortcut:{key:'n',mods:['cmd']}}],menus:[{standard:'edit'}]}", true),
                ("{app_items:Array.from({length:1000},(_,item)=>({item,label:'x'})),menus:[]}", true),
                ("{app_items:Array.from({length:1001},(_,item)=>({item,label:'x'})),menus:[]}", false),
                ("{app_items:Array.from({length:10000},(_,item)=>({item,label:'x'})),menus:[]}", false),
                ("{app_items:[],menus:Array.from({length:16},()=>({standard:'edit'}))}", true),
                ("{app_items:[],menus:Array.from({length:17},()=>({standard:'edit'}))}", false),
                ("{app_items:[{item:1,label:'x'.repeat(256)}],menus:[]}", true),
                ("{app_items:[{item:1,label:'x'.repeat(257)}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x'.repeat(1000000)}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x',shortcut:{key:'q',mods:['cmd']}}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x'},{item:1,label:'y'}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x',checked:undefined}],menus:[]}", false),
                ("{app_items:[{role:'stale'}],menus:[]}", false),
                ("{app_items:[{item:9007199254740992,label:'x'}],menus:[]}", false),
                ("(()=>{let item={item:1,label:'x'};for(let depth=0;depth<50;depth++)item={label:'sub',items:[item]};return {app_items:[item],menus:[]}})()", false),
                ("(()=>{let item={label:'cycle',items:[]};item.items.push(item);return {app_items:[item],menus:[]}})()", false),
            ] {
                let source = format!("({{version:{},ops:[{{op:'menu_bar',root:0,menu:{menu}}}]}})", tansy_core::PROTOCOL_VERSION);
                assert_eq!(batch(ctx.eval(source)?, &keys).is_ok(), accepted, "{menu}");
            }
            Ok(())
        })
    }
}

fn menu_label(value: Value<'_>, bytes: &mut usize) -> Result<String, DecodeError> {
    let label = text(value, 256usize.min(65_536usize.saturating_sub(*bytes)))?;
    *bytes += label.len();
    Ok(label)
}

fn number_of_lines(value: Value<'_>) -> Result<std::num::NonZeroU16, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    std::num::NonZeroU16::new(value).ok_or_else(|| fail(Reason::Integer))
}

fn ellipsize_mode(value: Value<'_>) -> Result<tansy_core::EllipsizeMode, DecodeError> {
    use tansy_core::EllipsizeMode;
    match text(value, 32)?.as_str() {
        "tail" => Ok(EllipsizeMode::Tail),
        "middle" => Ok(EllipsizeMode::Middle),
        "head" => Ok(EllipsizeMode::Head),
        "clip" => Ok(EllipsizeMode::Clip),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn true_only(value: Value<'_>) -> Result<bool, DecodeError> {
    if boolean(value)? {
        Ok(true)
    } else {
        Err(fail(Reason::UnknownVariant))
    }
}
