use crate::properties::define_own;

use rquickjs::{Array, Ctx, IntoJs, Object, Value};
use tansy_core::{ApplyError, Event, EventKind, Priority, Reason, Resource, Startup, WindowPoint};

pub(crate) enum Fatal {
    Apply(ApplyError),
    Decode(String),
    Version { expected: u32, actual: u32 },
}

pub(crate) fn startup<'js>(ctx: &Ctx<'js>, startup: &Startup) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "version", startup.version)?;
    let roots = Array::new(ctx.clone())?;
    for (index, root) in startup.roots.iter().enumerate() {
        define_own(roots.as_object(), index.to_string(), root.get())?;
    }
    define_own(&object, "roots", roots)?;
    define_own(
        &object,
        "environment",
        crate::host::environment(ctx, &startup.environment)?,
    )?;
    Ok(object.into_value())
}

fn encode_drop<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    drop: &tansy_core::DropFiles,
) -> rquickjs::Result<&'static str> {
    define_own(object, "x", drop.x.get())?;
    define_own(object, "y", drop.y.get())?;
    define_own(object, "total", drop.total)?;
    let files = Array::new(ctx.clone())?;
    for (index, file) in drop.files.iter().enumerate() {
        let entry = Object::new(ctx.clone())?;
        define_own(&entry, "name", file.name.as_str())?;
        define_own(&entry, "handle", file.handle.get())?;
        let path = match &file.path {
            Some(path) => path.as_str().into_js(ctx)?,
            None => Value::new_null(ctx.clone()),
        };
        define_own(&entry, "path", path)?;
        define_own(files.as_object(), index.to_string(), entry)?;
    }
    define_own(object, "files", files)?;
    Ok("drop_files")
}

fn encode_reorder(
    object: &Object<'_>,
    reorder: &tansy_core::Reorder,
) -> rquickjs::Result<&'static str> {
    define_own(object, "row", reorder.row.get())?;
    define_own(object, "from", reorder.from)?;
    define_own(object, "to", reorder.to)?;
    define_own(
        object,
        "input",
        match reorder.input {
            tansy_core::ReorderInput::Pointer => "pointer",
            tansy_core::ReorderInput::Keyboard => "keyboard",
        },
    )?;
    Ok("reorder")
}

fn encode_row_action(
    object: &Object<'_>,
    action: tansy_core::RowAction,
) -> rquickjs::Result<&'static str> {
    define_own(object, "row", action.row.get())?;
    define_own(object, "index", action.index)?;
    Ok("row_action")
}

fn encode_selection<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    change: &tansy_core::SelectionChange,
) -> rquickjs::Result<&'static str> {
    define_own(object, "revision", change.revision)?;
    define_own(object, "rows_revision", change.rows_revision)?;
    let ranges = rquickjs::Array::new(ctx.clone())?;
    for (index, range) in change.ranges.iter().enumerate() {
        let entry = Object::new(ctx.clone())?;
        define_own(&entry, "start", range.start)?;
        define_own(&entry, "count", range.count)?;
        define_own(ranges.as_object(), index.to_string(), entry)?;
    }
    define_own(object, "ranges", ranges)?;
    let anchor = match change.anchor {
        Some(index) => index.into_js(ctx)?,
        None => Value::new_null(ctx.clone()),
    };
    define_own(object, "anchor", anchor)?;
    let cursor = match change.cursor {
        Some(index) => index.into_js(ctx)?,
        None => Value::new_null(ctx.clone()),
    };
    define_own(object, "cursor", cursor)?;
    define_own(object, "sync", change.sync)?;
    Ok("selection_change")
}

fn encode_split<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    change: &tansy_core::SplitChange,
) -> rquickjs::Result<&'static str> {
    let panes = Array::new(ctx.clone())?;
    for (index, pane) in change.panes().iter().enumerate() {
        let entry = Object::new(ctx.clone())?;
        define_own(&entry, "node", pane.node.get())?;
        define_own(&entry, "size", pane.size.get())?;
        define_own(&entry, "collapsed", pane.collapsed)?;
        define_own(panes.as_object(), index.to_string(), entry)?;
    }
    define_own(object, "panes", panes)?;
    define_own(object, "active", change.active())?;
    Ok("split_change")
}

fn encode_toolbar_overflow<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    overflow: &tansy_core::ToolbarOverflow,
) -> rquickjs::Result<&'static str> {
    let items = Array::new(ctx.clone())?;
    for (index, item) in overflow.items().iter().enumerate() {
        define_own(items.as_object(), index.to_string(), item.get())?;
    }
    define_own(object, "items", items)?;
    Ok("toolbar_overflow")
}

fn encode_value_change(
    object: &Object<'_>,
    change: tansy_core::ValueChange,
) -> rquickjs::Result<&'static str> {
    define_own(object, "value", change.value())?;
    define_own(object, "revision", change.revision())?;
    define_own(object, "sync", change.sync())?;
    Ok("value_change")
}

fn encode_disclosure(
    object: &Object<'_>,
    intent: tansy_core::Disclosure,
) -> rquickjs::Result<&'static str> {
    define_own(object, "rows_revision", intent.rows_revision())?;
    define_own(object, "index", intent.index())?;
    define_own(object, "recursive", intent.recursive)?;
    define_own(
        object,
        "action",
        match intent.action {
            tansy_core::DisclosureAction::Right => "right",
            tansy_core::DisclosureAction::Left => "left",
            tansy_core::DisclosureAction::Expand => "expand",
            tansy_core::DisclosureAction::Collapse => "collapse",
        },
    )?;
    define_own(
        object,
        "input",
        match intent.input {
            tansy_core::DisclosureInput::Keyboard => "keyboard",
            tansy_core::DisclosureInput::Pointer => "pointer",
            tansy_core::DisclosureInput::Accessibility => "accessibility",
        },
    )?;
    Ok("disclosure")
}

pub(crate) fn event<'js>(ctx: &Ctx<'js>, event: &Event) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "node", event.node.get())?;
    define_own(
        &object,
        "kind",
        match &event.kind {
            EventKind::DropFiles(drop) => encode_drop(ctx, &object, drop)?,
            EventKind::Reorder(reorder) => encode_reorder(&object, reorder)?,
            EventKind::Disclosure(intent) => encode_disclosure(&object, *intent)?,
            EventKind::RowAction(action) => encode_row_action(&object, *action)?,
            EventKind::SelectionChange(change) => encode_selection(ctx, &object, change)?,
            EventKind::SplitChange(change) => encode_split(ctx, &object, change)?,
            EventKind::MenuSelect { item } => {
                define_own(&object, "item", item.get())?;
                "menu_select"
            }
            EventKind::ListRange(range) => {
                list_range(ctx, &object, *range)?;
                "list_range"
            }
            EventKind::ImageLoadStart { request } => {
                define_own(&object, "request", request.get())?;
                "image_load_start"
            }
            EventKind::ImageLoad {
                request,
                width,
                height,
            } => {
                define_own(&object, "request", request.get())?;
                define_own(&object, "width", u32::from(*width))?;
                define_own(&object, "height", u32::from(*height))?;
                "image_load"
            }
            EventKind::ImageError { request, code } => {
                define_own(&object, "request", request.get())?;
                define_own(&object, "code", image_error_code(*code))?;
                "image_error"
            }
            EventKind::ValueChange(change) => encode_value_change(&object, *change)?,
            EventKind::SlideStart => "slide_start",
            EventKind::SlideEnd => "slide_end",
            EventKind::Submit => "submit",
            EventKind::RequestClose => "request_close",
            EventKind::Show => "show",
            EventKind::Dismiss => "dismiss",
            EventKind::ContextMenu(point) => window_point(&object, *point, "context_menu")?,
            EventKind::ToolbarOverflow(overflow) => {
                encode_toolbar_overflow(ctx, &object, overflow)?
            }
            EventKind::Press => "press",
            EventKind::Focus => "focus",
            EventKind::Blur => "blur",
            EventKind::KeyDown {
                key,
                modifiers,
                repeat,
            } => {
                define_own(&object, "key", key.as_str())?;
                define_own(&object, "modifiers", encode_modifiers(ctx, *modifiers)?)?;
                define_own(&object, "repeat", *repeat)?;
                "key_down"
            }
            EventKind::KeyUp { key, modifiers } => {
                define_own(&object, "key", key.as_str())?;
                define_own(&object, "modifiers", encode_modifiers(ctx, *modifiers)?)?;
                "key_up"
            }
            EventKind::ChangeText(change) => {
                define_own(&object, "text", change.text())?;
                define_own(&object, "revision", change.revision())?;
                let selection = Object::new(ctx.clone())?;
                define_own(&selection, "anchor", change.selection().anchor.0)?;
                define_own(&selection, "head", change.selection().head.0)?;
                define_own(&object, "selection", selection)?;
                let composing = match change.composing() {
                    Some(range) => {
                        let object = Object::new(ctx.clone())?;
                        define_own(&object, "start", range.start.0)?;
                        define_own(&object, "end", range.end.0)?;
                        object.into_value()
                    }
                    None => Value::new_null(ctx.clone()),
                };
                define_own(&object, "composing", composing)?;
                define_own(&object, "sync", change.sync())?;
                "change_text"
            }
        },
    )?;
    define_own(
        &object,
        "priority",
        match event.kind.priority() {
            Priority::Discrete => "discrete",
            Priority::Continuous => "continuous",
            Priority::Default => "default",
        },
    )?;
    Ok(object.into_value())
}

/// Sets a point's `x` and `y` on `object` and returns the event's `kind` name.
fn window_point(
    object: &Object<'_>,
    point: WindowPoint,
    kind: &'static str,
) -> rquickjs::Result<&'static str> {
    define_own(object, "x", point.x.get())?;
    define_own(object, "y", point.y.get())?;
    Ok(kind)
}

fn version_reason(
    object: &Object<'_>,
    actual: u32,
    expected: u32,
) -> rquickjs::Result<&'static str> {
    define_own(object, "actual", actual)?;
    define_own(object, "expected", expected)?;
    Ok("version")
}

fn reason<'js>(ctx: &Ctx<'js>, reason: &Reason) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    let code = match reason {
        Reason::MenuBar { root, reason } => {
            define_own(&object, "root", root.get())?;
            define_own(&object, "reason", reason.to_string())?;
            "menu_bar"
        }
        Reason::WindowTitle { root } => {
            define_own(&object, "root", root.get())?;
            "window_title"
        }
        Reason::ListMetadata { id } => node_reason(&object, *id, "list_metadata")?,
        Reason::ScrollRequest { id } => node_reason(&object, *id, "scroll_request")?,
        Reason::ListRows { id } => node_reason(&object, *id, "list_rows")?,
        Reason::ListSelection { id } => node_reason(&object, *id, "list_selection")?,
        Reason::SplitRange { id } => node_reason(&object, *id, "split_range")?,
        Reason::OutlineRow { id } => node_reason(&object, *id, "outline_row")?,
        Reason::Table { id } => node_reason(&object, *id, "table")?,
        Reason::Toolbar { id } => node_reason(&object, *id, "toolbar")?,
        Reason::SplitRequest { id } => node_reason(&object, *id, "split_request")?,
        Reason::Version { actual, expected } => version_reason(&object, *actual, *expected)?,
        Reason::Limit {
            resource,
            limit,
            value,
        } => {
            define_own(&object, "resource", resource_name(*resource))?;
            define_own(&object, "limit", *limit)?;
            define_own(&object, "value", *value)?;
            "limit"
        }
        Reason::Id { id, high_water } => {
            define_own(&object, "id", id.get())?;
            if let Some(high_water) = high_water {
                define_own(&object, "high_water", high_water.get())?;
            }
            "id"
        }
        Reason::Missing { id } => {
            define_own(&object, "id", id.get())?;
            "missing"
        }
        Reason::InputMode { id } => {
            define_own(&object, "id", id.get())?;
            "input_mode"
        }
        Reason::InputText { id } => {
            define_own(&object, "id", id.get())?;
            "input_text"
        }
        Reason::InputRevision { id } => {
            define_own(&object, "id", id.get())?;
            "input_revision"
        }
        Reason::Kind { id } => {
            define_own(&object, "id", id.get())?;
            "kind"
        }
        Reason::Attached { id, parent } => {
            define_own(&object, "id", id.get())?;
            define_own(&object, "parent", parent.get())?;
            "attached"
        }
        Reason::ChildKind { parent, child } => {
            define_own(&object, "parent", parent.get())?;
            define_own(&object, "child", child.get())?;
            "child_kind"
        }
        Reason::Cycle { parent, child } => {
            define_own(&object, "parent", parent.get())?;
            define_own(&object, "child", child.get())?;
            "cycle"
        }
        Reason::NotChild { parent, child } => {
            define_own(&object, "parent", parent.get())?;
            define_own(&object, "child", child.get())?;
            "not_child"
        }
        Reason::StepperMode { id } => node_reason(&object, *id, "stepper_mode")?,
        Reason::StepperRevision { id } => node_reason(&object, *id, "stepper_revision")?,
        Reason::StepperRange { id } => node_reason(&object, *id, "stepper_range")?,
        Reason::SliderMode { id } => node_reason(&object, *id, "slider_mode")?,
        Reason::SliderRevision { id } => node_reason(&object, *id, "slider_revision")?,
        Reason::SliderRange { id } => node_reason(&object, *id, "slider_range")?,
        Reason::Conflict { id } => {
            define_own(&object, "id", id.get())?;
            "conflict"
        }
        Reason::ImageRequest { id } => {
            define_own(&object, "id", id.get())?;
            "image_request"
        }
        Reason::ImageSource { id } => {
            define_own(&object, "id", id.get())?;
            "image_source"
        }
        Reason::Revision => "revision",
    };
    define_own(&object, "code", code)?;
    Ok(object)
}

pub(crate) fn apply<'js>(ctx: &Ctx<'js>, error: &ApplyError) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    let (level, source) = match error {
        ApplyError::Batch { reason } => ("batch", reason),
        ApplyError::Op { op, reason } => {
            define_own(&object, "op", *op)?;
            ("op", reason)
        }
    };
    define_own(&object, "level", level)?;
    define_own(&object, "reason", reason(ctx, source)?)?;
    Ok(object)
}

pub(crate) fn fatal<'js>(ctx: &Ctx<'js>, fatal: &Fatal) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    let kind = match fatal {
        Fatal::Apply(error) => {
            define_own(&object, "error", apply(ctx, error)?)?;
            "apply"
        }
        Fatal::Decode(message) => {
            define_own(&object, "message", message.as_str().into_js(ctx)?)?;
            "decode"
        }
        Fatal::Version { expected, actual } => {
            define_own(&object, "expected", *expected)?;
            define_own(&object, "actual", *actual)?;
            "version"
        }
    };
    define_own(&object, "kind", kind)?;
    Ok(object.into_value())
}

fn list_range<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    range: tansy_core::ListRange,
) -> rquickjs::Result<()> {
    define_own(object, "revision", range.revision())?;
    define_own(object, "start", range.start())?;
    define_own(object, "end", range.end())?;
    let focus = match range.focus() {
        Some(row) => row.into_js(ctx)?,
        None => Value::new_null(ctx.clone()),
    };
    define_own(object, "focus", focus)?;
    let drag = match range.drag() {
        Some(row) => row.into_js(ctx)?,
        None => Value::new_null(ctx.clone()),
    };
    define_own(object, "drag", drag)?;
    Ok(())
}

fn encode_modifiers<'js>(
    ctx: &Ctx<'js>,
    modifiers: tansy_core::Modifiers,
) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "control", modifiers.control)?;
    define_own(&object, "alt", modifiers.alt)?;
    define_own(&object, "shift", modifiers.shift)?;
    define_own(&object, "platform", modifiers.platform)?;
    define_own(&object, "function", modifiers.function)?;
    Ok(object)
}

fn node_reason<'code>(
    object: &Object<'_>,
    id: tansy_core::NodeId,
    code: &'code str,
) -> rquickjs::Result<&'code str> {
    define_own(object, "id", id.get())?;
    Ok(code)
}

fn resource_name(resource: Resource) -> &'static str {
    match resource {
        Resource::ListMetadataEntries => "list_metadata_entries",
        Resource::BatchListMetadataEntries => "batch_list_metadata_entries",
        Resource::TotalListMetadataEntries => "total_list_metadata_entries",
        Resource::ImageBytes => "image_bytes",
        Resource::BatchImageBytes => "batch_image_bytes",
        Resource::TotalImageBytes => "total_image_bytes",
        Resource::Depth => "depth",
        Resource::Nodes => "nodes",
        Resource::Ops => "ops",
        Resource::TextBytes => "text_bytes",
        Resource::TotalTextBytes => "total_text_bytes",
        Resource::BatchTextBytes => "batch_text_bytes",
        Resource::SplitPanes => "split_panes",
        Resource::ToolbarChildren => "toolbar_children",
    }
}

fn image_error_code(code: tansy_core::ImageErrorCode) -> &'static str {
    match code {
        tansy_core::ImageErrorCode::Denied => "denied",
        tansy_core::ImageErrorCode::NotFound => "not_found",
        tansy_core::ImageErrorCode::TooLarge => "too_large",
        tansy_core::ImageErrorCode::UnsupportedFormat => "unsupported_format",
        tansy_core::ImageErrorCode::Decode => "decode",
        tansy_core::ImageErrorCode::ResourceLimit => "resource_limit",
    }
}

#[cfg(test)]
mod menu_tests {
    #[test]
    fn selection_and_declaration_errors_encode() -> Result<(), Box<dyn std::error::Error>> {
        use tansy_core::{Event, EventKind, MenuBarError, NodeId, Reason};
        let runtime = rquickjs::Runtime::new()?;
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let root = NodeId::new(0)?;
            let event = Event {node:root, kind:EventKind::MenuSelect {item:tansy_core::MenuItemToken::new(17)?}};
            let encoded = super::event(&ctx, &event)?;
            ctx.globals().set("selected", encoded)?;
            assert!(ctx.eval::<bool, _>("selected.node === 0 && selected.kind === 'menu_select' && selected.item === 17 && selected.priority === 'discrete'")?);
            let encoded = super::reason(&ctx, &Reason::MenuBar {root, reason:MenuBarError::DuplicateShortcut})?;
            assert_eq!(encoded.get::<_, String>("code")?, "menu_bar");
            assert_eq!(encoded.get::<_, String>("reason")?, "duplicate_shortcut");
            let encoded = super::reason(&ctx, &Reason::WindowTitle {root})?;
            assert_eq!(encoded.get::<_, String>("code")?, "window_title");
            let encoded = super::reason(&ctx, &Reason::OutlineRow { id: root })?;
            assert_eq!(encoded.get::<_, String>("code")?, "outline_row");
            assert_eq!(encoded.get::<_, u64>("id")?, root.get());
            let table = NodeId::new(65_536)?;
            let encoded = super::reason(&ctx, &Reason::Table { id: table })?;
            assert_eq!(encoded.get::<_, String>("code")?, "table");
            assert_eq!(encoded.get::<_, u64>("id")?, table.get());
            let encoded = super::reason(&ctx, &Reason::Toolbar { id: table })?;
            assert_eq!(encoded.get::<_, String>("code")?, "toolbar");
            assert_eq!(encoded.get::<_, u64>("id")?, table.get());
            let limit = Reason::Limit {
                resource: tansy_core::Resource::ToolbarChildren,
                limit: tansy_core::MAX_TOOLBAR_CHILDREN,
                value: tansy_core::MAX_TOOLBAR_CHILDREN + 1,
            };
            let encoded = super::reason(&ctx, &limit)?;
            assert_eq!(encoded.get::<_, String>("code")?, "limit");
            assert_eq!(encoded.get::<_, String>("resource")?, "toolbar_children");
            assert_eq!(encoded.get::<_, usize>("value")?, 257);
            Ok(())
        })
    }
}

#[cfg(test)]
mod selection_tests {
    #[test]
    fn selection_events_encode_nulls_and_own_array_entries()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = rquickjs::Runtime::new()?;
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            for fixture in [
                serde_json::json!({"node":65536,"kind":"selection_change","revision":2,"rows_revision":3,"ranges":[{"start":1,"count":2}],"anchor":null,"cursor":2,"sync":false,"priority":"discrete"}),
                serde_json::json!({"node":65536,"kind":"disclosure","rows_revision":9_007_199_254_740_991_u64,"index":16_777_215,"action":"collapse","recursive":true,"input":"accessibility","priority":"discrete"}),
                serde_json::json!({"node":65536,"kind":"row_action","row":65537,"index":1,"priority":"discrete"}),
                serde_json::json!({"node":65536,"kind":"split_change","panes":[{"node":65537,"size":240.5,"collapsed":false},{"node":65538,"size":12.25,"collapsed":true}],"active":true,"priority":"continuous"}),
            ] {
                ctx.eval::<(), _>("Object.defineProperty(Array.prototype, '0', {set(){throw Error('inherited setter')}, configurable:true})")?;
                let event = serde_json::from_value(fixture.clone())?;
                ctx.globals().set("encoded", super::event(&ctx, &event)?)?;
                // QuickJS JSON.stringify uses [[Set]] on its own scratch array.
                ctx.eval::<(), _>("delete Array.prototype[0]")?;
                let encoded: String = ctx.eval("JSON.stringify(encoded)")?;
                assert_eq!(serde_json::from_str::<serde_json::Value>(&encoded)?, fixture);
            }
            Ok(())
        })
    }
}
