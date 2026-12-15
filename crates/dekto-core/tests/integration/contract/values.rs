use super::*;

#[test]
fn finite_scalar_boundaries() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_rejected(Finite::new(value), &ValueError::NonFinite { value });
    }
    for value in [-dekto_core::MAX_MAGNITUDE, 0.0, dekto_core::MAX_MAGNITUDE] {
        assert_eq!(Finite::new(value).unwrap().get().to_bits(), value.to_bits());
    }
}

#[test]
fn nonnegative_scalar_boundaries() {
    for (value, expected) in [
        (f64::NAN, ValueError::NonFinite { value: f64::NAN }),
        (
            f64::INFINITY,
            ValueError::NonFinite {
                value: f64::INFINITY,
            },
        ),
        (
            f64::NEG_INFINITY,
            ValueError::NonFinite {
                value: f64::NEG_INFINITY,
            },
        ),
        (
            -1.0,
            ValueError::BelowMinimum {
                value: -1.0,
                minimum: 0.0,
            },
        ),
    ] {
        assert_rejected(NonNegative::new(value), &expected);
    }
    for value in [0.0, dekto_core::MAX_MAGNITUDE] {
        assert_eq!(
            NonNegative::new(value).unwrap().get().to_bits(),
            value.to_bits()
        );
    }
}

#[test]
fn aspect_ratio_scalar_boundaries() {
    use dekto_core::{MAX_ASPECT_RATIO, MIN_ASPECT_RATIO};
    assert_eq!(MIN_ASPECT_RATIO.to_bits(), 2.0_f64.powi(-24).to_bits());
    assert_eq!(
        MAX_ASPECT_RATIO.to_bits(),
        dekto_core::MAX_MAGNITUDE.to_bits()
    );
    let out_of_range = |value| ValueError::OutOfRange {
        value,
        minimum: MIN_ASPECT_RATIO,
        maximum: MAX_ASPECT_RATIO,
    };
    for (value, expected) in [
        (f64::NAN, ValueError::NonFinite { value: f64::NAN }),
        (
            f64::INFINITY,
            ValueError::NonFinite {
                value: f64::INFINITY,
            },
        ),
        (
            f64::NEG_INFINITY,
            ValueError::NonFinite {
                value: f64::NEG_INFINITY,
            },
        ),
        (0.0, out_of_range(0.0)),
        (-0.0, out_of_range(-0.0)),
        (-1.0, out_of_range(-1.0)),
        (MIN_ASPECT_RATIO / 2.0, out_of_range(MIN_ASPECT_RATIO / 2.0)),
        // The upper bound is the magnitude bound, so the magnitude check reports first.
        (
            MAX_ASPECT_RATIO * 2.0,
            ValueError::Magnitude {
                value: MAX_ASPECT_RATIO * 2.0,
                bound: dekto_core::MAX_MAGNITUDE,
            },
        ),
    ] {
        assert_rejected(AspectRatio::new(value), &expected);
    }
    for value in [MIN_ASPECT_RATIO, 16.0 / 9.0, 1.0, MAX_ASPECT_RATIO] {
        assert_eq!(
            AspectRatio::new(value).unwrap().get().to_bits(),
            value.to_bits()
        );
    }
    // Both bounds convert to f32 exactly, so the renderer sees the declared ratio.
    for value in [MIN_ASPECT_RATIO, MAX_ASPECT_RATIO] {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the bounds are powers of two"
        )]
        let narrow = value as f32;
        assert_eq!(f64::from(narrow).to_bits(), value.to_bits());
    }
}

#[test]
fn aspect_ratios_decode_as_bounded_numbers_in_a_style() {
    let style = serde_json::from_value::<Style>(json!({ "aspect_ratio": 1.5 })).unwrap();
    assert_eq!(style.aspect_ratio.map(AspectRatio::get), Some(1.5));
    assert_eq!(json!(style), json!({ "aspect_ratio": 1.5 }));
    for invalid in [
        json!(null),
        json!(0),
        json!(-1),
        json!(1e-9),
        json!(16_777_217),
        json!("16 / 9"),
        json!("1.5"),
        json!([16, 9]),
    ] {
        let error =
            serde_json::from_value::<Style>(json!({ "aspect_ratio": invalid })).unwrap_err();
        assert!(error.to_string().contains("aspect_ratio"), "{error}");
    }
}

#[test]
fn opacity_scalar_boundaries() {
    let out_of_range = |value| ValueError::OutOfRange {
        value,
        minimum: 0.0,
        maximum: 1.0,
    };
    for (value, expected) in [
        (f64::NAN, ValueError::NonFinite { value: f64::NAN }),
        (
            f64::INFINITY,
            ValueError::NonFinite {
                value: f64::INFINITY,
            },
        ),
        (
            f64::NEG_INFINITY,
            ValueError::NonFinite {
                value: f64::NEG_INFINITY,
            },
        ),
        (-0.1, out_of_range(-0.1)),
        (1.1, out_of_range(1.1)),
    ] {
        assert_rejected(Opacity::new(value), &expected);
    }
    for value in [0.0, 1.0] {
        assert_eq!(
            Opacity::new(value).unwrap().get().to_bits(),
            value.to_bits()
        );
    }
}

#[test]
fn identity_scalar_boundaries() {
    for value in [0, 65535, FIRST_NODE_ID, MAX_ID] {
        assert_eq!(NodeId::new(value).unwrap().get(), value);
    }
    assert_eq!(
        NodeId::new(MAX_ID + 1),
        Err(ValueError::IdentityRange {
            value: MAX_ID + 1,
            maximum: MAX_ID
        })
    );
}

#[test]
fn event_priority_is_derived() {
    let error = Event {
        node: id(MAX_ID),
        kind: EventKind::Press,
    };
    assert_eq!(
        json!(&error),
        json!({"node":MAX_ID,"kind":"press","priority":"discrete"})
    );
    assert_eq!(
        decode_error::<Event>(json!({"node":0,"kind":"press","priority":"default"})),
        ValueError::EventPriority.to_string()
    );
}

#[test]
fn owned_protocol_is_send() {
    fn send<T: Send>() {}
    send::<Tree>();
    send::<Batch>();
    send::<Event>();
    send::<ApplyError>();
}

#[test]
fn style_decode_error_names_field() {
    let error = serde_json::from_value::<Style>(json!({"opacity":7})).unwrap_err();
    assert!(error.to_string().contains("opacity"));
    assert!(error.to_string().contains("0..=1"));
}

#[test]
fn percent_above_one_hundred_decodes() {
    let style: Style = serde_json::from_value(json!({"width":{"percent":150}})).unwrap();
    assert_eq!(
        style.width,
        Some(Length::Percent(NonNegative::new(150.0).unwrap()))
    );
}

#[test]
fn constructors_return_typed_constraints() {
    assert!(
        matches!(Finite::new(f64::INFINITY), Err(ValueError::NonFinite { value }) if value == f64::INFINITY)
    );
    assert_eq!(
        NonNegative::new(-1.0),
        Err(ValueError::BelowMinimum {
            value: -1.0,
            minimum: 0.0
        })
    );
    assert_eq!(
        Opacity::new(2.0),
        Err(ValueError::OutOfRange {
            value: 2.0,
            minimum: 0.0,
            maximum: 1.0
        })
    );
    assert_eq!(
        NodeId::new(MAX_ID + 1),
        Err(ValueError::IdentityRange {
            value: MAX_ID + 1,
            maximum: MAX_ID
        })
    );
}

#[test]
fn named_channels_and_edges_preserve_array_encoding() {
    let color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 4,
    };
    assert_eq!(json!(color), json!([1, 2, 3, 4]));
    assert_eq!(
        serde_json::from_value::<Color>(json!([1, 2, 3, 4])).unwrap(),
        color
    );
    let edges = Edges {
        top: Finite::new(-1.0).unwrap(),
        right: Finite::new(2.0).unwrap(),
        bottom: Finite::new(3.0).unwrap(),
        left: Finite::new(4.0).unwrap(),
    };
    assert_eq!(json!(edges), json!([-1.0, 2.0, 3.0, 4.0]));
    assert_eq!(
        serde_json::from_value::<Edges<Finite>>(json!(edges)).unwrap(),
        edges
    );
}

#[test]
fn resource_codes_remain_stable() {
    for (resource, code) in [
        (Resource::Depth, "depth"),
        (Resource::Nodes, "nodes"),
        (Resource::Ops, "ops"),
        (Resource::TextBytes, "text_bytes"),
        (Resource::TotalTextBytes, "total_text_bytes"),
        (Resource::BatchTextBytes, "batch_text_bytes"),
    ] {
        assert_eq!(json!(resource), json!(code));
        assert_eq!(
            serde_json::from_value::<Resource>(json!(code)).unwrap(),
            resource
        );
    }
}

#[test]
fn optional_high_water_rejects_explicit_null() {
    assert_eq!(
        decode_error::<Reason>(json!({ "code": "id", "id": 0, "high_water": null })),
        "invalid type: null, expected u64"
    );
    assert_eq!(
        serde_json::from_value::<Reason>(json!({ "code": "id", "id": 0 })).unwrap(),
        Reason::Id {
            id: id(0),
            high_water: None
        }
    );
}

#[test]
fn magnitude_constraints_are_typed_and_decode_checked() {
    for value in [-MAX_MAGNITUDE - 1.0, MAX_MAGNITUDE + 1.0] {
        let expected = ValueError::Magnitude {
            value,
            bound: MAX_MAGNITUDE,
        };
        assert_eq!(Finite::new(value), Err(expected.clone()));
        assert_eq!(NonNegative::new(value), Err(expected.clone()));
        let message = expected.to_string();
        assert_eq!(Opacity::new(value), Err(expected));
        assert_eq!(decode_error::<Finite>(json!(value)), message);
        assert_eq!(decode_error::<NonNegative>(json!(value)), message);
        assert_eq!(decode_error::<Opacity>(json!(value)), message);
    }
    for value in [-MAX_MAGNITUDE, MAX_MAGNITUDE] {
        assert_eq!(
            serde_json::from_value::<Finite>(json!(value)).unwrap(),
            Finite::new(value).unwrap()
        );
    }
    assert_eq!(
        serde_json::from_value::<NonNegative>(json!(MAX_MAGNITUDE)).unwrap(),
        NonNegative::new(MAX_MAGNITUDE).unwrap()
    );
}

fn color(red: u8) -> Color {
    Color::from([red, 0, 0, 255])
}

fn edges(value: f64) -> Edges<NonNegative> {
    Edges::from([NonNegative::new(value).unwrap(); 4])
}

#[test]
fn overlays_merge_field_by_field_in_declaration_order() {
    let base = Style {
        background: Some(color(1).into()),
        padding: Some(edges(4.0)),
        color: Some(color(9).into()),
        ..Style::default()
    };
    let hover = Style {
        background: Some(color(2).into()),
        cursor: Some(Cursor::Pointer),
        ..Style::default()
    };
    let pressed = Style {
        background: Some(color(3).into()),
        padding: Some(edges(8.0)),
        ..Style::default()
    };
    let mut effective = base.clone();
    effective.overlay(&hover);
    effective.overlay(&pressed);
    assert_eq!(
        effective,
        Style {
            background: Some(color(3).into()),
            padding: Some(edges(8.0)),
            color: Some(color(9).into()),
            cursor: Some(Cursor::Pointer),
            ..Style::default()
        }
    );
    // The later overlay wins wherever both set a field.
    let mut reversed = base.clone();
    reversed.overlay(&pressed);
    reversed.overlay(&hover);
    assert_eq!(reversed.background, Some(color(2)).map(Into::into));
    // An empty overlay changes nothing, and only the default style is empty.
    let mut unchanged = base.clone();
    unchanged.overlay(&Style::default());
    assert_eq!(unchanged, base);
    assert!(Style::default().is_empty());
    assert!(!hover.is_empty());
    assert!(
        !Style {
            cursor: Some(Cursor::Default),
            ..Style::default()
        }
        .is_empty()
    );
}

#[test]
fn overlays_have_one_empty_representation_and_the_style_wire_shape() {
    assert_eq!(Overlay::new(Style::default()), Overlay::default());
    assert!(Overlay::default().is_empty());
    assert_eq!(Overlay::default().style(), None);
    let hover = Style {
        background: Some(color(2).into()),
        cursor: Some(Cursor::Text),
        ..Style::default()
    };
    let overlay = Overlay::new(hover.clone());
    assert_eq!(overlay.style(), Some(&hover));
    assert_eq!(
        json!(&overlay),
        json!({"background": [2, 0, 0, 255], "cursor": "text"})
    );
    assert_eq!(
        serde_json::from_value::<Overlay>(json!({})).unwrap(),
        Overlay::default()
    );
    // Props omit empty overlays when serialized, on View and Text alike.
    assert_eq!(
        json!(Kind::View(Props::default())),
        json!({"view": {"style": {}, "press": false, "focusable": false, "hidden": false, "scroll": "none"}})
    );
    let text = Kind::Text(Props {
        hover_style: overlay.clone(),
        pressed_style: Overlay::new(Style {
            opacity: Some(Opacity::new(0.5).unwrap()),
            ..Style::default()
        }),
        ..Props::default()
    });
    let wire = json!({"text": {
        "style": {},
        "hover_style": {"background": [2, 0, 0, 255], "cursor": "text"},
        "pressed_style": {"opacity": 0.5},
        "press": false, "focusable": false,
        "hidden": false
    }});
    assert_eq!(json!(&text), wire);
    assert_eq!(serde_json::from_value::<Kind>(wire).unwrap(), text);
    for (invalid, expected) in [
        (
            json!({"view": {"hover_style": null}}),
            "invalid type: null, expected an object",
        ),
        (
            json!({"text": {"pressed_style": {"gap": -1}}}),
            "gap: -1 must be at least 0",
        ),
        (
            json!({"view": {"style": {"cursor": "hand"}}}),
            "cursor: unknown variant `hand`",
        ),
        (
            json!({"view": {"hover_style": {"cursor": null}}}),
            "cursor: invalid type: null",
        ),
        (
            json!({"view": {"hover_style": {"unknown": 1}}}),
            "unknown field `unknown`",
        ),
    ] {
        let message = decode_error::<Kind>(invalid.clone());
        assert!(message.starts_with(expected), "{invalid}: {message}");
    }
    let patch: PropsPatch = serde_json::from_value(json!({
        "hover_style": {"set": {"cursor": "pointer"}},
        "pressed_style": "reset"
    }))
    .unwrap();
    assert_eq!(
        patch,
        PropsPatch {
            hover_style: Patch::Set(Overlay::new(Style {
                cursor: Some(Cursor::Pointer),
                ..Style::default()
            })),
            pressed_style: Patch::Reset,
            ..PropsPatch::default()
        }
    );
}

#[test]
fn keyboard_events_validate_owned_keys_and_exact_payloads() {
    for value in [
        "a".repeat(dekto_core::MAX_KEY_BYTES),
        "é".repeat(dekto_core::MAX_KEY_BYTES / 2),
    ] {
        let key = Key::new(value.clone()).unwrap();
        assert_eq!(key.as_str(), value);
        for kind in [
            EventKind::Focus,
            EventKind::Blur,
            EventKind::KeyDown {
                key: key.clone(),
                modifiers: Modifiers::default(),
                repeat: true,
            },
            EventKind::KeyUp {
                key,
                modifiers: Modifiers::default(),
            },
        ] {
            assert_eq!(kind.priority(), Priority::Discrete);
            let event = Event {
                node: id(65536),
                kind,
            };
            let wire = json!(&event);
            assert_eq!(
                serde_json::from_value::<Event>(wire.clone()).unwrap(),
                event
            );
            let mut extra = wire.clone();
            extra["unknown"] = json!(false);
            let message = decode_error::<Event>(extra);
            assert!(message.starts_with("unknown field `unknown`"), "{message}");
            let mut invalid = wire;
            invalid["priority"] = json!("default");
            assert_eq!(
                decode_error::<Event>(invalid),
                ValueError::EventPriority.to_string()
            );
        }
    }
    for value in [
        String::new(),
        "a".repeat(dekto_core::MAX_KEY_BYTES + 1),
        format!("{}a", "é".repeat(dekto_core::MAX_KEY_BYTES / 2)),
    ] {
        let error = Key::new(value.clone()).unwrap_err();
        assert_eq!(error, ValueError::KeyLength { bytes: value.len() });
        assert_eq!(decode_error::<Key>(json!(value)), error.to_string());
    }
    let valid = json!({"node":65536,"kind":"key_down","key":"enter","modifiers":{"control":false,"alt":false,"shift":false,"platform":false,"function":false},"repeat":false,"priority":"discrete"});
    assert_eq!(
        json!(serde_json::from_value::<Event>(valid.clone()).unwrap()),
        valid
    );
    let key_length = |bytes| ValueError::KeyLength { bytes }.to_string();
    for (field, value, expected) in [
        (
            "repeat",
            json!(1),
            "invalid type: integer `1`, expected a boolean".to_owned(),
        ),
        (
            "modifiers",
            Value::Null,
            "invalid type: null, expected an object".to_owned(),
        ),
        ("key", json!(""), key_length(0)),
        (
            "key",
            json!("a".repeat(dekto_core::MAX_KEY_BYTES + 1)),
            key_length(dekto_core::MAX_KEY_BYTES + 1),
        ),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert_eq!(decode_error::<Event>(invalid), expected, "{field}");
    }
    for field in ["control", "alt", "shift", "platform", "function"] {
        let mut invalid = valid.clone();
        invalid["modifiers"].as_object_mut().unwrap().remove(field);
        assert_eq!(
            decode_error::<Event>(invalid),
            format!("missing field `{field}`")
        );
    }
    let mut invalid = valid.clone();
    invalid["modifiers"]["unknown"] = json!(false);
    let message = decode_error::<Event>(invalid);
    assert!(message.starts_with("unknown field `unknown`"), "{message}");
    let mut invalid = valid;
    invalid["unknown"] = json!(true);
    let message = decode_error::<Event>(invalid);
    assert!(message.starts_with("unknown field `unknown`"), "{message}");
}

#[test]
fn list_measurements_enforce_every_bound_and_name_the_field() {
    for value in [
        0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        MAX_MAGNITUDE,
        MAX_MAGNITUDE + 1.0,
    ] {
        let positive = "finite, greater than 0 and at most 16777216";
        let check = |result: Result<f64, ValueError>, accepted: bool, field, constraint| {
            if accepted {
                assert_eq!(result.unwrap().to_bits(), value.to_bits());
            } else {
                let expected = ValueError::ListNumber {
                    field,
                    constraint,
                    value,
                };
                assert_rejected(result, &expected);
            }
        };
        let largest = value == MAX_MAGNITUDE;
        check(
            ItemExtent::new(value).map(ItemExtent::get),
            largest,
            "item_extent",
            positive,
        );
        check(
            EstimatedItemExtent::new(value).map(EstimatedItemExtent::get),
            largest,
            "estimated_item_extent",
            positive,
        );
        check(
            Overscan::new(value).map(Overscan::get),
            value == 0.0 || largest,
            "overscan",
            "finite, at least 0 and at most 16777216",
        );
    }
}

fn selection(anchor: usize, head: usize) -> TextSelection {
    TextSelection {
        anchor: editing::Utf16Offset(anchor),
        head: editing::Utf16Offset(head),
    }
}

fn range(start: usize, end: usize) -> TextRange {
    TextRange {
        start: editing::Utf16Offset(start),
        end: editing::Utf16Offset(end),
    }
}

fn change(text: &str, anchor: usize, head: usize) -> Result<TextChange, ValueError> {
    TextChange::new(text.to_owned(), 1, selection(anchor, head), None)
}

fn composing(text: &str, start: usize, end: usize) -> Result<TextChange, ValueError> {
    TextChange::new(text.to_owned(), 1, selection(0, 0), Some(range(start, end)))
}

fn text_wire() -> Value {
    json!({"node":65536,"kind":"change_text","priority":"discrete","text":"a😀","revision":9,"selection":{"anchor":3,"head":1},"composing":{"start":1,"end":3},"sync":false})
}

#[test]
fn delivery_and_priority_tables_cover_every_kind() {
    let key = Key::new("enter".into()).unwrap();
    let text = TextChange::new("é😀".into(), 3, selection(3, 1), Some(range(1, 3))).unwrap();
    // The match is exhaustive so that a new kind fails to compile until it has a row.
    let row = |kind: &EventKind| match kind {
        EventKind::ImageLoadStart { .. }
        | EventKind::ImageLoad { .. }
        | EventKind::ImageError { .. } => (Delivery::Latest(Channel::Image), 0),
        EventKind::ValueChange(_) => (Delivery::Latest(Channel::Value), 0),
        EventKind::SelectionChange(change) => (
            Delivery::Latest(Channel::Selection),
            change.ranges.len() * 8,
        ),
        EventKind::ListRange(_) => (Delivery::Latest(Channel::Range), 0),
        EventKind::SplitChange(change) => {
            (Delivery::Latest(Channel::Split), change.panes().len() * 24)
        }
        EventKind::LayoutChange(_) => (Delivery::Latest(Channel::Layout), 0),
        EventKind::AtEndChange { .. } => (Delivery::Latest(Channel::AtEnd), 0),
        EventKind::DropFiles(_)
        | EventKind::Reorder(_)
        | EventKind::RowAction(_)
        | EventKind::Disclosure(_)
        | EventKind::SlideStart
        | EventKind::SlideEnd
        | EventKind::Submit
        | EventKind::RequestClose
        | EventKind::WindowKey
        | EventKind::Show
        | EventKind::MenuSelect { .. }
        | EventKind::Dismiss
        | EventKind::ContextMenu(_)
        | EventKind::Press
        | EventKind::Focus
        | EventKind::Blur => (Delivery::Ordered, 0),
        EventKind::ToolbarOverflow(overflow) => (Delivery::Ordered, overflow.items().len() * 8),
        EventKind::KeyDown { .. } | EventKind::KeyUp { .. } => (Delivery::Ordered, 5),
        EventKind::ChangeText(_) => (Delivery::Latest(Channel::Text), 6),
    };
    let kinds = [
        EventKind::ValueChange(ValueChange::new(0.5, 1).unwrap()),
        EventKind::SlideStart,
        EventKind::SlideEnd,
        EventKind::Submit,
        EventKind::RequestClose,
        EventKind::WindowKey,
        EventKind::Show,
        EventKind::Dismiss,
        EventKind::ContextMenu(dekto_core::WindowPoint {
            x: Finite::new(-0.5).unwrap(),
            y: Finite::new(dekto_core::MAX_MAGNITUDE).unwrap(),
        }),
        EventKind::ToolbarOverflow(Box::new(
            dekto_core::ToolbarOverflow::new([id(65_537), id(65_540)].into()).unwrap(),
        )),
        EventKind::Press,
        EventKind::Focus,
        EventKind::Blur,
        EventKind::KeyDown {
            key: key.clone(),
            modifiers: Modifiers::default(),
            repeat: false,
        },
        EventKind::KeyUp {
            key,
            modifiers: Modifiers::default(),
        },
        EventKind::ChangeText(text),
    ];
    for kind in kinds {
        let (delivery, payload) = row(&kind);
        assert_eq!(kind.priority(), Priority::Discrete, "{kind:?}");
        assert_eq!(kind.delivery(), delivery, "{kind:?}");
        assert_eq!(kind.payload_bytes(), payload, "{kind:?}");
    }
}

#[test]
fn change_text_bounds_text_bytes_and_revision() {
    let largest = "a".repeat(MAX_TEXT_BYTES);
    let event = EventKind::ChangeText(
        TextChange::new(largest.clone(), 0, selection(0, MAX_TEXT_BYTES), None).unwrap(),
    );
    assert_eq!(event.payload_bytes(), MAX_TEXT_BYTES);
    // The bound is UTF-8 bytes, not UTF-16 units: half as many two-byte scalars fit.
    let widest = "é".repeat(MAX_TEXT_BYTES / 2);
    assert_eq!(change(&widest, 0, 0).unwrap().text(), widest);
    for text in [
        format!("{largest}a"),
        format!("{}a", "é".repeat(MAX_TEXT_BYTES / 2)),
    ] {
        assert_eq!(
            change(&text, 0, 0),
            Err(ValueError::TextLength {
                bytes: MAX_TEXT_BYTES + 1
            })
        );
        let mut wire = text_wire();
        wire["text"] = json!(text);
        wire["selection"] = json!({"anchor":0,"head":0});
        wire["composing"] = json!(null);
        assert_eq!(
            decode_error::<Event>(wire),
            ValueError::TextLength {
                bytes: MAX_TEXT_BYTES + 1
            }
            .to_string()
        );
    }
    let maximum = editing::MAX_EDIT_REVISION;
    let accepted = TextChange::new(String::new(), maximum, selection(0, 0), None).unwrap();
    assert_eq!(accepted.revision(), maximum);
    assert_eq!(
        TextChange::new(String::new(), maximum + 1, selection(0, 0), None),
        Err(ValueError::EditRevision {
            value: maximum + 1,
            maximum
        })
    );
    let too_large = |value| ValueError::EditRevision { value, maximum }.to_string();
    for (revision, expected) in [
        (json!(maximum + 1), too_large(maximum + 1)),
        (json!(u64::MAX), too_large(u64::MAX)),
        (
            json!(1e3),
            "invalid type: floating point `1000.0`, expected u64".to_owned(),
        ),
        (
            json!(-1),
            "invalid value: integer `-1`, expected u64".to_owned(),
        ),
    ] {
        let mut wire = text_wire();
        wire["revision"] = revision.clone();
        assert_eq!(decode_error::<Event>(wire), expected, "{revision}");
    }
}

#[test]
fn change_text_selection_must_be_scalar_boundaries_within_utf16_length() {
    // "a😀é" is 1 + 2 + 1 UTF-16 units; offset 2 splits the surrogate pair.
    let text = "a😀é";
    for offset in [0, 1, 3, 4] {
        let accepted = change(text, offset, 4 - offset).unwrap();
        assert_eq!(accepted.selection(), selection(offset, 4 - offset));
    }
    for (anchor, head, rejected) in [(2, 0, 2), (0, 2, 2), (5, 0, 5), (0, 7, 7), (1, 6, 6)] {
        assert_eq!(
            change(text, anchor, head),
            Err(ValueError::SelectionOffset { offset: rejected })
        );
    }
    // A UTF-8 byte offset (é is two bytes) is not a valid UTF-16 offset.
    for (text, head) in [("é", 2), ("", 1)] {
        assert_eq!(
            change(text, 0, head),
            Err(ValueError::SelectionOffset { offset: head })
        );
    }
}

#[test]
fn change_text_composing_must_be_an_ordered_scalar_range() {
    let text = "a😀é";
    for (start, end) in [(0, 0), (1, 3), (3, 4), (0, 4), (4, 4)] {
        let accepted = composing(text, start, end).unwrap();
        assert_eq!(accepted.composing(), Some(range(start, end)));
    }
    assert_eq!(change(text, 0, 0).unwrap().composing(), None);
    for (start, end) in [(3, 1), (0, 2), (2, 3), (2, 2), (0, 5), (5, 5)] {
        assert_eq!(
            composing(text, start, end),
            Err(ValueError::ComposingRange { start, end }),
            "{start}..{end}"
        );
    }
    // Selection is validated first, so a bad selection reports the selection.
    assert_eq!(
        TextChange::new(text.into(), 1, selection(2, 0), Some(range(3, 1))),
        Err(ValueError::SelectionOffset { offset: 2 })
    );
}

#[test]
fn change_text_wire_is_exact_and_rejects_lone_surrogates() {
    let event = Event {
        node: id(65536),
        kind: EventKind::ChangeText(
            TextChange::new("a😀".into(), 9, selection(3, 1), Some(range(1, 3))).unwrap(),
        ),
    };
    let wire = json!(&event);
    assert_eq!(wire, text_wire());
    assert_eq!(
        serde_json::from_value::<Event>(wire.clone()).unwrap(),
        event
    );
    let mut caret = wire.clone();
    caret["composing"] = json!(null);
    let decoded = serde_json::from_value::<Event>(caret.clone()).unwrap();
    assert_eq!(json!(decoded), caret);
    // serde_json refuses unpaired surrogate escapes, so no Rust String can carry one.
    for text in [r"\ud800", r"\udc00", r"a\ude00\ud83d"] {
        let lone = format!(
            r#"{{"node":65536,"kind":"change_text","text":"{text}","revision":1,"selection":{{"anchor":0,"head":0}},"composing":null,"sync":false,"priority":"discrete"}}"#
        );
        let error = serde_json::from_str::<Event>(&lone).unwrap_err();
        assert!(error.to_string().contains("hex escape"), "{text}: {error}");
    }
    for field in ["composing", "sync"] {
        let mut missing = wire.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            decode_error::<Event>(missing),
            format!("missing field `{field}`")
        );
    }
    // `sync` is a required boolean; a reply survives the round trip.
    for (value, found) in [
        (json!(null), "null"),
        (json!(1), "integer `1`"),
        (json!("true"), "string \"true\""),
    ] {
        let mut wrong = wire.clone();
        wrong["sync"] = value;
        assert_eq!(
            decode_error::<Event>(wrong),
            format!("invalid type: {found}, expected a boolean")
        );
    }
    let mut reply = wire.clone();
    reply["sync"] = json!(true);
    let decoded = serde_json::from_value::<Event>(reply.clone()).unwrap();
    assert!(matches!(&decoded.kind, EventKind::ChangeText(change) if change.sync()));
    assert_eq!(json!(decoded), reply);
    // Derived struct decoding would accept sequences; the wire allows only objects.
    for (field, value) in [("selection", json!([3, 1])), ("composing", json!([1, 3]))] {
        let mut sequence = wire.clone();
        sequence[field] = value;
        assert_eq!(
            decode_error::<Event>(sequence),
            "invalid type: sequence, expected an object",
            "{field}"
        );
    }
    let mut extra = wire.clone();
    extra["selection"]["direction"] = json!("backward");
    assert_eq!(
        decode_error::<Event>(extra),
        "unknown field `direction`, expected `anchor` or `head`"
    );
    let mut invalid = wire;
    invalid["priority"] = json!("default");
    assert_eq!(
        decode_error::<Event>(invalid),
        ValueError::EventPriority.to_string()
    );
}

/// What every malformed list declaration decodes to: the untagged wire enum reports
/// that no shape matched, not which field broke it.
const UNMATCHED_LIST_WIRE: &str = "data did not match any variant of untagged enum ListWire";

#[test]
fn estimated_list_flat_wire_is_strict_and_round_trips() {
    for value in [
        json!({"axis":"vertical"}),
        json!({"axis":"vertical","item_extent":40,"estimated_item_extent":40}),
        json!({"axis":"vertical","estimated_item_extent":null}),
        json!({"axis":"vertical","estimated_item_extent":40,"extra":0}),
        json!({"axis":"vertical","estimated_item_extent":40,"overscan":null}),
    ] {
        assert_eq!(decode_error::<ListConfig>(value), UNMATCHED_LIST_WIRE);
    }
    // These also decode to UNMATCHED_LIST_WIRE, not the `ListNumber` error naming
    // `estimated_item_extent` that `EstimatedItemExtent::new` returns, so only the
    // rejection is pinned.
    for extent in [0.0, -1.0, MAX_MAGNITUDE + 1.0] {
        assert!(
            serde_json::from_value::<ListConfig>(
                json!({"axis":"vertical","estimated_item_extent":extent})
            )
            .is_err()
        );
    }
    let wire = json!({"axis":"horizontal","estimated_item_extent":40.0,"overscan":0.0});
    let config: ListConfig = serde_json::from_value(wire.clone()).unwrap();
    assert!(matches!(config.extent, ListExtent::Estimated(_)));
    assert_eq!(serde_json::to_value(config).unwrap(), wire);
    assert_eq!(size_of::<ListConfig>(), 56);
    // Protocol v20's out-of-line layer adds one pointer to each record.
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<Props>(), 64);
}

#[test]
fn font_weights_round_trip_with_exact_spellings() {
    for (weight, spelling) in [
        (FontWeight::Normal, "normal"),
        (FontWeight::Medium, "medium"),
        (FontWeight::Semibold, "semibold"),
        (FontWeight::Bold, "bold"),
    ] {
        assert_eq!(json!(weight), json!(spelling));
        assert_eq!(
            serde_json::from_value::<FontWeight>(json!(spelling)).unwrap(),
            weight
        );
    }
    for invalid in [json!("SemiBold"), json!(600)] {
        assert_not_a_spelling::<FontWeight>(&invalid);
    }
}

#[test]
fn font_families_are_exactly_the_two_generic_names() {
    for (family, spelling) in [
        (GenericFontFamily::System, "system"),
        (GenericFontFamily::Monospace, "monospace"),
    ] {
        assert_eq!(json!(family), json!(spelling));
        assert_eq!(
            serde_json::from_value::<GenericFontFamily>(json!(spelling)).unwrap(),
            family
        );
    }
    for invalid in [json!("Monospace"), json!("Menlo"), json!(""), json!(0)] {
        assert_not_a_spelling::<GenericFontFamily>(&invalid);
    }
}

#[test]
fn a_font_family_is_a_generic_spelling_or_a_family_name_by_its_grammar() {
    let inter = FamilyName::new("Inter").unwrap();
    for (family, spelling) in [
        (FontFamily::SYSTEM, "system"),
        (FontFamily::MONOSPACE, "monospace"),
        (FontFamily::Named(inter), "Inter"),
    ] {
        assert_eq!(json!(family), json!(spelling));
        assert_eq!(
            serde_json::from_value::<FontFamily>(json!(spelling)).unwrap(),
            family
        );
        assert_eq!(family.as_str(), spelling);
    }
    // Serde has no session, so any name the grammar allows decodes; membership is the
    // live decoder's check.
    let longest = "A".repeat(MAX_FONT_FAMILY_BYTES);
    assert_eq!(
        serde_json::from_value::<FontFamily>(json!(longest)).unwrap(),
        FontFamily::Named(FamilyName::new(&longest).unwrap())
    );
    for (invalid, reason) in [
        (json!("Monospace"), "reserved"),
        (json!("SYSTEM"), "reserved"),
        (json!(""), "empty"),
        (json!("1Inter"), "must start with an ASCII letter"),
        (json!("Inter Display"), "at byte 5"),
        (json!("A".repeat(MAX_FONT_FAMILY_BYTES + 1)), "over 32"),
    ] {
        let message = serde_json::from_value::<FontFamily>(invalid.clone())
            .unwrap_err()
            .to_string();
        assert!(message.contains(reason), "{invalid}: {message}");
    }
    for invalid in [json!(0), json!(null), json!(["Inter"])] {
        assert!(serde_json::from_value::<FontFamily>(invalid).is_err());
    }
}

#[test]
fn flex_wraps_and_align_selves_round_trip_with_exact_spellings() {
    for (wrap, spelling) in [(FlexWrap::NoWrap, "no_wrap"), (FlexWrap::Wrap, "wrap")] {
        assert_eq!(json!(wrap), json!(spelling));
        assert_eq!(
            serde_json::from_value::<FlexWrap>(json!(spelling)).unwrap(),
            wrap
        );
    }
    for invalid in [
        json!("nowrap"),
        json!("wrap_reverse"),
        json!("wrap-reverse"),
        json!("Wrap"),
        json!(true),
        json!(0),
    ] {
        assert_not_a_spelling::<FlexWrap>(&invalid);
    }
    for (align, spelling) in [
        (AlignSelf::Auto, "auto"),
        (AlignSelf::Start, "start"),
        (AlignSelf::Center, "center"),
        (AlignSelf::End, "end"),
        (AlignSelf::Stretch, "stretch"),
    ] {
        assert_eq!(json!(align), json!(spelling));
        assert_eq!(
            serde_json::from_value::<AlignSelf>(json!(spelling)).unwrap(),
            align
        );
    }
    for invalid in [
        json!("baseline"),
        json!("flex-start"),
        json!("flex_start"),
        json!("Center"),
        json!(1),
    ] {
        assert_not_a_spelling::<AlignSelf>(&invalid);
    }
    // In a style, null is no value at all, not an absent field.
    for field in ["flex_wrap", "align_self"] {
        let error = serde_json::from_value::<Style>(json!({ field: null })).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
}

#[test]
fn align_contents_round_trip_with_exact_spellings() {
    for (align, spelling) in [
        (AlignContent::Start, "start"),
        (AlignContent::Center, "center"),
        (AlignContent::End, "end"),
        (AlignContent::Stretch, "stretch"),
        (AlignContent::SpaceBetween, "space_between"),
        (AlignContent::SpaceAround, "space_around"),
        (AlignContent::SpaceEvenly, "space_evenly"),
    ] {
        assert_eq!(json!(align), json!(spelling));
        assert_eq!(
            serde_json::from_value::<AlignContent>(json!(spelling)).unwrap(),
            align
        );
        let style = serde_json::from_value::<Style>(json!({ "align_content": spelling })).unwrap();
        assert_eq!(style.align_content, Some(align));
    }
    for invalid in [
        json!("flex-start"),
        json!("flex_start"),
        json!("space-between"),
        json!("baseline"),
        json!("normal"),
        json!("Center"),
        json!(""),
        json!(0),
        json!(true),
    ] {
        assert_not_a_spelling::<AlignContent>(&invalid);
        let error =
            serde_json::from_value::<Style>(json!({ "align_content": invalid })).unwrap_err();
        assert!(error.to_string().contains("align_content"), "{error}");
    }
    // In a style, null is no value at all, not an absent field.
    let error = serde_json::from_value::<Style>(json!({ "align_content": null })).unwrap_err();
    assert!(error.to_string().contains("align_content"), "{error}");
}

#[test]
fn row_and_column_gaps_take_exactly_the_values_gap_takes() {
    for field in ["gap", "row_gap", "column_gap"] {
        for valid in [json!(0), json!(0.25), json!(dekto_core::MAX_MAGNITUDE)] {
            let style = serde_json::from_value::<Style>(json!({ field: valid })).unwrap();
            let value = match field {
                "gap" => style.gap,
                "row_gap" => style.row_gap,
                _ => style.column_gap,
            };
            assert_eq!(value.map(NonNegative::get), valid.as_f64(), "{field}");
        }
        for invalid in [
            json!(-1),
            json!(-0.25),
            json!(dekto_core::MAX_MAGNITUDE * 2.0),
            json!("4"),
            json!({ "points": 4 }),
            json!(true),
            Value::Null,
        ] {
            let error = serde_json::from_value::<Style>(json!({ field: invalid })).unwrap_err();
            assert!(error.to_string().contains(field), "{field}: {error}");
        }
    }
}

#[test]
fn a_specific_gap_wins_over_gap_on_its_own_axis_after_the_overlay_merge() {
    let points = |value: f64| Some(NonNegative::new(value).unwrap());
    let style = |gap: Option<f64>, row: Option<f64>, column: Option<f64>| Style {
        gap: gap.and_then(points),
        row_gap: row.and_then(points),
        column_gap: column.and_then(points),
        ..Style::default()
    };
    let resolved = |style: &Style| {
        (
            style.resolved_row_gap().map(NonNegative::get),
            style.resolved_column_gap().map(NonNegative::get),
            style.list_gap(ListAxis::Vertical).map(NonNegative::get),
            style.list_gap(ListAxis::Horizontal).map(NonNegative::get),
        )
    };
    assert_eq!(resolved(&Style::default()), (None, None, None, None));
    assert_eq!(
        resolved(&style(Some(4.0), None, None)),
        (Some(4.0), Some(4.0), Some(4.0), Some(4.0))
    );
    assert_eq!(
        resolved(&style(Some(4.0), Some(8.0), None)),
        (Some(8.0), Some(4.0), Some(8.0), Some(4.0))
    );
    assert_eq!(
        resolved(&style(Some(4.0), None, Some(2.0))),
        (Some(4.0), Some(2.0), Some(4.0), Some(2.0))
    );
    // A zero specific gap still wins: it is set, not absent.
    assert_eq!(
        resolved(&style(Some(4.0), Some(0.0), Some(0.0))),
        (Some(0.0), Some(0.0), Some(0.0), Some(0.0))
    );
    assert_eq!(
        resolved(&style(None, Some(8.0), None)),
        (Some(8.0), None, Some(8.0), None)
    );
    // An overlay sets fields, and resolution runs on the merged style: a hover
    // `row_gap` over a base `gap` spaces rows only, and a hover `gap` over a base
    // `row_gap` changes only the axis the base left general.
    let mut merged = style(Some(4.0), None, None);
    merged.overlay(&style(None, Some(8.0), None));
    assert_eq!(
        resolved(&merged),
        (Some(8.0), Some(4.0), Some(8.0), Some(4.0))
    );
    let mut merged = style(None, Some(8.0), None);
    merged.overlay(&style(Some(2.0), None, None));
    assert_eq!(
        resolved(&merged),
        (Some(8.0), Some(2.0), Some(8.0), Some(2.0))
    );
    let mut merged = style(Some(4.0), Some(8.0), Some(6.0));
    merged.overlay(&style(None, None, Some(1.0)));
    assert_eq!(
        resolved(&merged),
        (Some(8.0), Some(1.0), Some(8.0), Some(1.0))
    );
}

#[test]
fn margin_edges_are_finite_points_or_auto_and_numbers_keep_their_bytes() {
    let points = |value: f64| MarginEdge::Points(Finite::new(value).unwrap());
    let wire = json!([-1, "auto", 0.25, dekto_core::MAX_MAGNITUDE]);
    let style = serde_json::from_value::<Style>(json!({ "margin": wire })).unwrap();
    assert_eq!(
        style.margin,
        Some(Edges::from([
            points(-1.0),
            MarginEdge::Auto,
            points(0.25),
            points(dekto_core::MAX_MAGNITUDE),
        ]))
    );
    assert_eq!(
        json!(style),
        json!({ "margin": [-1.0, "auto", 0.25, dekto_core::MAX_MAGNITUDE] })
    );
    // A numeric margin keeps the bytes it had before auto edges existed.
    let numeric = r#"{"margin":[-1.0,0.0,1.0,2.0]}"#;
    let style = serde_json::from_str::<Style>(numeric).unwrap();
    assert_eq!(serde_json::to_string(&style).unwrap(), numeric);
    assert_eq!(
        serde_json::to_string(&serde_json::from_str::<Style>(r#"{"margin":[-1,0,1,2]}"#).unwrap())
            .unwrap(),
        numeric
    );
    for invalid in [
        json!(["Auto", 0, 0, 0]),
        json!(["50%", 0, 0, 0]),
        json!(["", 0, 0, 0]),
        json!([{ "percent": 5 }, 0, 0, 0]),
        json!([{ "points": 5 }, 0, 0, 0]),
        json!([true, 0, 0, 0]),
        json!([null, 0, 0, 0]),
        json!([dekto_core::MAX_MAGNITUDE * 2.0, 0, 0, 0]),
        json!([0, 0, 0, -dekto_core::MAX_MAGNITUDE * 2.0]),
        json!([16_777_218_u64, 0, 0, 0]),
        json!([-16_777_218_i64, 0, 0, 0]),
        json!(["auto", 0, 0]),
        json!(["auto", 0, 0, 0, 0]),
        json!("auto"),
        Value::Null,
    ] {
        let error = serde_json::from_value::<Style>(json!({ "margin": invalid })).unwrap_err();
        assert!(error.to_string().contains("margin"), "{invalid}: {error}");
    }
    let error = serde_json::from_value::<MarginEdge>(json!("Auto")).unwrap_err();
    assert!(error.to_string().contains("unknown variant"), "{error}");
}

#[test]
fn font_styles_are_exactly_normal_and_italic() {
    for (face, spelling) in [(FontStyle::Normal, "normal"), (FontStyle::Italic, "italic")] {
        assert_eq!(json!(face), json!(spelling));
        assert_eq!(
            serde_json::from_value::<FontStyle>(json!(spelling)).unwrap(),
            face
        );
    }
    for invalid in [
        json!("oblique"),
        json!("Italic"),
        json!(""),
        json!(null),
        json!(0),
    ] {
        assert_not_a_spelling::<FontStyle>(&invalid);
    }
}

#[test]
fn text_decoration_lines_take_snake_case_spellings_only() {
    for (line, spelling) in [
        (TextDecorationLine::None, "none"),
        (TextDecorationLine::Underline, "underline"),
        (TextDecorationLine::LineThrough, "line_through"),
        (
            TextDecorationLine::UnderlineLineThrough,
            "underline_line_through",
        ),
    ] {
        assert_eq!(json!(line), json!(spelling));
        assert_eq!(
            serde_json::from_value::<TextDecorationLine>(json!(spelling)).unwrap(),
            line
        );
    }
    // React Native's spellings are the JS layer's; the wire takes only its own.
    for invalid in [
        json!("line-through"),
        json!("underline line-through"),
        json!("Underline"),
        json!("overline"),
        json!(null),
        json!(1),
    ] {
        assert_not_a_spelling::<TextDecorationLine>(&invalid);
    }
}

#[test]
fn style_takes_the_three_emphasis_fields_and_refuses_null() {
    let style: Style = serde_json::from_value(json!({
        "font_style": "italic",
        "text_decoration_line": "underline",
        "text_decoration_color": [1, 2, 3, 4],
    }))
    .unwrap();
    assert_eq!(style.font_style, Some(FontStyle::Italic));
    assert_eq!(
        style.text_decoration_line,
        Some(TextDecorationLine::Underline)
    );
    assert_eq!(style.text_decoration_color, Some([1, 2, 3, 4].into()));
    for field in [
        "font_style",
        "text_decoration_line",
        "text_decoration_color",
    ] {
        let error = serde_json::from_value::<Style>(json!({ field: null })).unwrap_err();
        assert!(error.to_string().contains(field), "{field}: {error}");
    }
    // An unset line differs from a declared none: only the declaration cancels a parent's.
    assert_ne!(
        Style::default(),
        Style {
            text_decoration_line: Some(TextDecorationLine::None),
            ..Style::default()
        }
    );
}

#[test]
fn font_numeric_spacings_are_exactly_proportional_and_tabular() {
    for (spacing, spelling) in [
        (FontNumericSpacing::Proportional, "proportional"),
        (FontNumericSpacing::Tabular, "tabular"),
    ] {
        assert_eq!(json!(spacing), json!(spelling));
        assert_eq!(
            serde_json::from_value::<FontNumericSpacing>(json!(spelling)).unwrap(),
            spacing
        );
    }
    // React Native's member names are the JS layer's; the wire takes only its own.
    for invalid in [
        json!("tabular-nums"),
        json!("proportional-nums"),
        json!(["tabular"]),
        json!("Tabular"),
        json!(""),
        json!(null),
        json!(1),
    ] {
        assert_not_a_spelling::<FontNumericSpacing>(&invalid);
    }
}

#[test]
fn style_takes_font_numeric_spacing_and_refuses_null() {
    let style: Style =
        serde_json::from_value(json!({ "font_numeric_spacing": "tabular" })).unwrap();
    assert_eq!(
        style.font_numeric_spacing,
        Some(FontNumericSpacing::Tabular)
    );
    let error =
        serde_json::from_value::<Style>(json!({ "font_numeric_spacing": null })).unwrap_err();
    assert!(
        error.to_string().contains("font_numeric_spacing"),
        "{error}"
    );
    // A declared proportional differs from none declared: only the declaration overrides
    // an enclosing span's or the base style's tabular.
    assert_ne!(
        Style::default(),
        Style {
            font_numeric_spacing: Some(FontNumericSpacing::Proportional),
            ..Style::default()
        }
    );
    let mut merged = Style {
        font_numeric_spacing: Some(FontNumericSpacing::Tabular),
        ..Style::default()
    };
    merged.overlay(&Style {
        font_numeric_spacing: Some(FontNumericSpacing::Proportional),
        ..Style::default()
    });
    assert_eq!(
        merged.font_numeric_spacing,
        Some(FontNumericSpacing::Proportional)
    );
}

#[test]
fn border_widths_and_radii_are_one_number_or_four() {
    let one = NonNegative::new(1.0).unwrap();
    let two = NonNegative::new(2.0).unwrap();
    let zero = NonNegative::ZERO;
    let style: Style = serde_json::from_value(json!({
        "border_width": [0, 0, 2, 0],
        "border_radius": [8, 8.5, 0, 0],
        "border_style": "dashed",
    }))
    .unwrap();
    assert_eq!(
        style.border_width,
        Some(Edges {
            top: zero,
            right: zero,
            bottom: two,
            left: zero,
        })
    );
    assert_eq!(
        style.border_radius,
        Some(dekto_core::Corners {
            top_left: NonNegative::new(8.0).unwrap(),
            top_right: NonNegative::new(8.5).unwrap(),
            bottom_right: zero,
            bottom_left: zero,
        })
    );
    assert_eq!(style.border_style, Some(dekto_core::BorderStyle::Dashed));
    // Unequal values write back as the tuple they came from.
    assert_eq!(
        serde_json::to_value(&style).unwrap(),
        json!({
            "border_width": [0.0, 0.0, 2.0, 0.0],
            "border_radius": [8.0, 8.5, 0.0, 0.0],
            "border_style": "dashed",
        })
    );
    // A bare number is all four, and four that agree write back as that number, so every
    // tree built before v63 keeps its bytes.
    for wire in [json!(1), json!(1.0), json!([1, 1, 1, 1])] {
        let style: Style =
            serde_json::from_value(json!({ "border_width": wire, "border_radius": wire })).unwrap();
        assert_eq!(style.border_width, Some(Edges::all(one)));
        assert_eq!(style.border_radius, Some(dekto_core::Corners::all(one)));
        assert_eq!(
            serde_json::to_value(&style).unwrap(),
            json!({ "border_width": 1.0, "border_radius": 1.0 })
        );
    }
}

#[test]
fn border_widths_radii_and_styles_refuse_what_is_not_their_shape() {
    for field in ["border_width", "border_radius"] {
        for invalid in [
            json!([1, 2, 3]),
            json!([1, 2, 3, 4, 5]),
            json!([]),
            json!([0, -1, 0, 0]),
            json!(-1),
            json!([0, 0, 16_777_218.0, 0]),
            json!(16_777_218.0),
            json!([0, 0, 0, "1"]),
            json!([null, 0, 0, 0]),
            json!([[1], 0, 0, 0]),
            json!({ "top": 1 }),
            json!("1"),
            json!(true),
            json!(null),
        ] {
            let error = serde_json::from_value::<Style>(json!({ field: invalid.clone() }))
                .expect_err(&format!("{field} {invalid}"));
            assert!(error.to_string().contains(field), "{error}");
        }
    }
    for invalid in [
        json!("dotted"),
        json!("double"),
        json!("Dashed"),
        json!("none"),
        json!(1),
        json!(null),
    ] {
        let message = decode_error::<Style>(json!({ "border_style": invalid.clone() }));
        let expected = format!("border_style: {}", spelling_error(&invalid));
        assert!(message.starts_with(&expected), "{invalid}: {message}");
    }
}

#[test]
fn border_fields_overlay_whole_and_style_is_paint_only() {
    let one = NonNegative::new(1.0).unwrap();
    let two = NonNegative::new(2.0).unwrap();
    let mut merged = Style {
        border_width: Some(Edges::all(one)),
        border_style: Some(dekto_core::BorderStyle::Dashed),
        ..Style::default()
    };
    // The overlay's tuple replaces the base's widths whole: JS completes it from the base.
    merged.overlay(&Style {
        border_width: Some(Edges::from([one, one, two, one])),
        border_style: Some(dekto_core::BorderStyle::Solid),
        ..Style::default()
    });
    assert_eq!(merged.border_width, Some(Edges::from([one, one, two, one])));
    assert_eq!(merged.border_style, Some(dekto_core::BorderStyle::Solid));
    let dashed = Style {
        border_style: Some(dekto_core::BorderStyle::Dashed),
        border_radius: Some(dekto_core::Corners::from([two, one, one, one])),
        ..Style::default()
    };
    assert!(dashed.same_layout(&Style::default()));
    let bottom = Style {
        border_width: Some(Edges::from([one, one, two, one])),
        ..Style::default()
    };
    assert!(!bottom.same_layout(&Style {
        border_width: Some(Edges::all(one)),
        ..Style::default()
    }));
}

#[test]
fn shadow_scalars_are_bounded_by_their_named_constants() {
    use dekto_core::{MAX_SHADOW_BLUR, MAX_SHADOW_OFFSET, ShadowBlur, ShadowOffset, ValueError};
    assert_eq!(MAX_SHADOW_BLUR.to_bits(), 256.0_f64.to_bits());
    assert_eq!(MAX_SHADOW_OFFSET.to_bits(), 1024.0_f64.to_bits());
    for accepted in [0.0, 0.5, 3.0, MAX_SHADOW_BLUR] {
        assert_eq!(
            ShadowBlur::new(accepted).unwrap().get().to_bits(),
            accepted.to_bits()
        );
    }
    for accepted in [-MAX_SHADOW_OFFSET, -3.0, -0.0, 0.0, 2.5, MAX_SHADOW_OFFSET] {
        assert_eq!(
            ShadowOffset::new(accepted).unwrap().get().to_bits(),
            accepted.to_bits()
        );
    }
    for (blur, error) in [
        (
            -0.5,
            ValueError::OutOfRange {
                value: -0.5,
                minimum: 0.0,
                maximum: MAX_SHADOW_BLUR,
            },
        ),
        (
            MAX_SHADOW_BLUR + 0.5,
            ValueError::OutOfRange {
                value: 256.5,
                minimum: 0.0,
                maximum: MAX_SHADOW_BLUR,
            },
        ),
        (
            16_777_217.0,
            ValueError::Magnitude {
                value: 16_777_217.0,
                bound: 16_777_216.0,
            },
        ),
    ] {
        assert_eq!(ShadowBlur::new(blur), Err(error));
    }
    for offset in [-MAX_SHADOW_OFFSET - 0.5, MAX_SHADOW_OFFSET + 0.5] {
        assert_eq!(
            ShadowOffset::new(offset),
            Err(ValueError::OutOfRange {
                value: offset,
                minimum: -MAX_SHADOW_OFFSET,
                maximum: MAX_SHADOW_OFFSET,
            })
        );
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            ShadowBlur::new(value),
            Err(ValueError::NonFinite { .. })
        ));
        assert!(matches!(
            ShadowOffset::new(value),
            Err(ValueError::NonFinite { .. })
        ));
    }
}

#[test]
fn style_takes_one_named_field_shadow_and_writes_it_back() {
    let wire = json!({
        "shadow": { "color": [0, 0, 0, 77], "offset_x": -2.5, "offset_y": 3, "blur": 256 },
    });
    let style: Style = serde_json::from_value(wire).unwrap();
    assert_eq!(
        style.shadow,
        Some(dekto_core::Shadow {
            color: Color::from([0, 0, 0, 77]),
            offset_x: dekto_core::ShadowOffset::new(-2.5).unwrap(),
            offset_y: dekto_core::ShadowOffset::new(3.0).unwrap(),
            blur: dekto_core::ShadowBlur::new(256.0).unwrap(),
        })
    );
    assert_eq!(
        serde_json::to_value(&style).unwrap(),
        json!({
            "shadow": { "color": [0, 0, 0, 77], "offset_x": -2.5, "offset_y": 3.0, "blur": 256.0 },
        })
    );
    // Absent means no shadow, and a style without one keeps its bytes.
    assert_eq!(Style::default().shadow, None);
    assert_eq!(serde_json::to_value(Style::default()).unwrap(), json!({}));
}

#[test]
fn shadows_refuse_what_is_not_their_shape() {
    let valid = json!({ "color": [0, 0, 0, 255], "offset_x": 0, "offset_y": 0, "blur": 0 });
    let with = |field: &str, value: serde_json::Value| {
        let mut shadow = valid.clone();
        shadow[field] = value;
        shadow
    };
    let without = |field: &str| {
        let mut shadow = valid.clone();
        shadow.as_object_mut().unwrap().remove(field);
        shadow
    };
    for invalid in [
        with("offset_x", json!(1024.5)),
        with("offset_y", json!(-1025)),
        with("offset_x", json!(16_777_218.0)),
        with("offset_x", json!("1")),
        with("offset_y", json!(null)),
        with("blur", json!(-0.5)),
        with("blur", json!(256.5)),
        with("blur", json!(true)),
        with("color", json!([0, 0, 0])),
        with("color", json!([0, 0, 0, 256])),
        with("color", json!("#000")),
        with("spread", json!(1)),
        with("inset", json!(false)),
        without("color"),
        without("offset_x"),
        without("offset_y"),
        without("blur"),
        json!([0, 0, 0, 0]),
        json!("0 2px 4px black"),
        json!(3),
        json!(null),
    ] {
        let error = serde_json::from_value::<Style>(json!({ "shadow": invalid.clone() }))
            .expect_err(&format!("{invalid}"));
        assert!(error.to_string().contains("shadow"), "{error}");
    }
}

#[test]
fn shadows_overlay_whole_and_are_paint_only() {
    let shadow = |alpha: u8, blur: f64| dekto_core::Shadow {
        color: Color::from([0, 0, 0, alpha]),
        offset_x: dekto_core::ShadowOffset::new(0.0).unwrap(),
        offset_y: dekto_core::ShadowOffset::new(-3.0).unwrap(),
        blur: dekto_core::ShadowBlur::new(blur).unwrap(),
    };
    let mut merged = Style {
        shadow: Some(shadow(77, 3.0)),
        ..Style::default()
    };
    // An overlay's transparent shadow replaces the base's: JS sends it to remove one.
    merged.overlay(&Style {
        shadow: Some(shadow(0, 0.0)),
        ..Style::default()
    });
    assert_eq!(merged.shadow, Some(shadow(0, 0.0)));
    let shadowed = Style {
        shadow: Some(shadow(255, 256.0)),
        ..Style::default()
    };
    assert!(shadowed.same_layout(&Style::default()));
    assert!(
        dekto_core::Overlay::new(shadowed.clone()).same_layout(&dekto_core::Overlay::default())
    );
}
