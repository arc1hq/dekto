use rquickjs::{Array, Ctx, IntoJs, Object, Value};
use tansy_core::{ApplyError, Event, EventKind, Priority, Reason, Resource, Startup, WindowPoint};

pub(crate) enum Fatal {
    Apply(ApplyError),
    Decode(String),
    Version { expected: u32, actual: u32 },
}

pub(crate) fn startup<'js>(ctx: &Ctx<'js>, startup: &Startup) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("version", startup.version)?;
    let roots = Array::new(ctx.clone())?;
    for (index, root) in startup.roots.iter().enumerate() {
        roots.set(index, root.get())?;
    }
    object.set("roots", roots)?;
    Ok(object.into_value())
}

pub(crate) fn event<'js>(ctx: &Ctx<'js>, event: &Event) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("node", event.node.get())?;
    object.set(
        "kind",
        match &event.kind {
            EventKind::ListRange(range) => {
                list_range(ctx, &object, *range)?;
                "list_range"
            }
            EventKind::ImageLoadStart { request } => {
                object.set("request", request.get())?;
                "image_load_start"
            }
            EventKind::ImageLoad {
                request,
                width,
                height,
            } => {
                object.set("request", request.get())?;
                object.set("width", u32::from(*width))?;
                object.set("height", u32::from(*height))?;
                "image_load"
            }
            EventKind::ImageError { request, code } => {
                object.set("request", request.get())?;
                object.set(
                    "code",
                    match code {
                        tansy_core::ImageErrorCode::Denied => "denied",
                        tansy_core::ImageErrorCode::NotFound => "not_found",
                        tansy_core::ImageErrorCode::TooLarge => "too_large",
                        tansy_core::ImageErrorCode::UnsupportedFormat => "unsupported_format",
                        tansy_core::ImageErrorCode::Decode => "decode",
                        tansy_core::ImageErrorCode::ResourceLimit => "resource_limit",
                    },
                )?;
                "image_error"
            }
            EventKind::ValueChange(change) => {
                object.set("value", change.value())?;
                object.set("revision", change.revision())?;
                object.set("sync", change.sync())?;
                "value_change"
            }
            EventKind::SlideStart => "slide_start",
            EventKind::SlideEnd => "slide_end",
            EventKind::Submit => "submit",
            EventKind::RequestClose => "request_close",
            EventKind::Show => "show",
            EventKind::Dismiss => "dismiss",
            EventKind::ContextMenu(point) => window_point(&object, *point, "context_menu")?,
            EventKind::Press => "press",
            EventKind::Focus => "focus",
            EventKind::Blur => "blur",
            EventKind::KeyDown {
                key,
                modifiers,
                repeat,
            } => {
                object.set("key", key.as_str())?;
                object.set("modifiers", encode_modifiers(ctx, *modifiers)?)?;
                object.set("repeat", *repeat)?;
                "key_down"
            }
            EventKind::KeyUp { key, modifiers } => {
                object.set("key", key.as_str())?;
                object.set("modifiers", encode_modifiers(ctx, *modifiers)?)?;
                "key_up"
            }
            EventKind::ChangeText(change) => {
                object.set("text", change.text())?;
                object.set("revision", change.revision())?;
                let selection = Object::new(ctx.clone())?;
                selection.set("anchor", change.selection().anchor.0)?;
                selection.set("head", change.selection().head.0)?;
                object.set("selection", selection)?;
                let composing = match change.composing() {
                    Some(range) => {
                        let object = Object::new(ctx.clone())?;
                        object.set("start", range.start.0)?;
                        object.set("end", range.end.0)?;
                        object.into_value()
                    }
                    None => Value::new_null(ctx.clone()),
                };
                object.set("composing", composing)?;
                object.set("sync", change.sync())?;
                "change_text"
            }
        },
    )?;
    object.set(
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
    object.set("x", point.x.get())?;
    object.set("y", point.y.get())?;
    Ok(kind)
}

fn reason<'js>(ctx: &Ctx<'js>, reason: &Reason) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    let code = match reason {
        Reason::ListMetadata { id } => {
            object.set("id", id.get())?;
            "list_metadata"
        }
        Reason::ListRows { id } => {
            object.set("id", id.get())?;
            "list_rows"
        }
        Reason::Version { actual, expected } => {
            object.set("actual", *actual)?;
            object.set("expected", *expected)?;
            "version"
        }
        Reason::Limit {
            resource,
            limit,
            value,
        } => {
            object.set("resource", resource_name(*resource))?;
            object.set("limit", *limit)?;
            object.set("value", *value)?;
            "limit"
        }
        Reason::Id { id, high_water } => {
            object.set("id", id.get())?;
            if let Some(high_water) = high_water {
                object.set("high_water", high_water.get())?;
            }
            "id"
        }
        Reason::Missing { id } => {
            object.set("id", id.get())?;
            "missing"
        }
        Reason::InputMode { id } => {
            object.set("id", id.get())?;
            "input_mode"
        }
        Reason::InputText { id } => {
            object.set("id", id.get())?;
            "input_text"
        }
        Reason::InputRevision { id } => {
            object.set("id", id.get())?;
            "input_revision"
        }
        Reason::Kind { id } => {
            object.set("id", id.get())?;
            "kind"
        }
        Reason::Attached { id, parent } => {
            object.set("id", id.get())?;
            object.set("parent", parent.get())?;
            "attached"
        }
        Reason::ChildKind { parent, child } => {
            object.set("parent", parent.get())?;
            object.set("child", child.get())?;
            "child_kind"
        }
        Reason::Cycle { parent, child } => {
            object.set("parent", parent.get())?;
            object.set("child", child.get())?;
            "cycle"
        }
        Reason::NotChild { parent, child } => {
            object.set("parent", parent.get())?;
            object.set("child", child.get())?;
            "not_child"
        }
        Reason::SliderMode { id } => node_reason(&object, *id, "slider_mode")?,
        Reason::SliderRevision { id } => node_reason(&object, *id, "slider_revision")?,
        Reason::SliderRange { id } => node_reason(&object, *id, "slider_range")?,
        Reason::Conflict { id } => {
            object.set("id", id.get())?;
            "conflict"
        }
        Reason::ImageRequest { id } => {
            object.set("id", id.get())?;
            "image_request"
        }
        Reason::ImageSource { id } => {
            object.set("id", id.get())?;
            "image_source"
        }
        Reason::Revision => "revision",
    };
    object.set("code", code)?;
    Ok(object)
}

pub(crate) fn apply<'js>(ctx: &Ctx<'js>, error: &ApplyError) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    let (level, source) = match error {
        ApplyError::Batch { reason } => ("batch", reason),
        ApplyError::Op { op, reason } => {
            object.set("op", *op)?;
            ("op", reason)
        }
    };
    object.set("level", level)?;
    object.set("reason", reason(ctx, source)?)?;
    Ok(object)
}

pub(crate) fn fatal<'js>(ctx: &Ctx<'js>, fatal: &Fatal) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    let kind = match fatal {
        Fatal::Apply(error) => {
            object.set("error", apply(ctx, error)?)?;
            "apply"
        }
        Fatal::Decode(message) => {
            object.set("message", message.as_str().into_js(ctx)?)?;
            "decode"
        }
        Fatal::Version { expected, actual } => {
            object.set("expected", *expected)?;
            object.set("actual", *actual)?;
            "version"
        }
    };
    object.set("kind", kind)?;
    Ok(object.into_value())
}

fn list_range<'js>(
    ctx: &Ctx<'js>,
    object: &Object<'js>,
    range: tansy_core::ListRange,
) -> rquickjs::Result<()> {
    object.set("revision", range.revision())?;
    object.set("start", range.start())?;
    object.set("end", range.end())?;
    let focus = match range.focus() {
        Some(row) => row.into_js(ctx)?,
        None => Value::new_null(ctx.clone()),
    };
    object.set("focus", focus)?;
    Ok(())
}

fn encode_modifiers<'js>(
    ctx: &Ctx<'js>,
    modifiers: tansy_core::Modifiers,
) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("control", modifiers.control)?;
    object.set("alt", modifiers.alt)?;
    object.set("shift", modifiers.shift)?;
    object.set("platform", modifiers.platform)?;
    object.set("function", modifiers.function)?;
    Ok(object)
}

fn node_reason<'code>(
    object: &Object<'_>,
    id: tansy_core::NodeId,
    code: &'code str,
) -> rquickjs::Result<&'code str> {
    object.set("id", id.get())?;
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
    }
}
