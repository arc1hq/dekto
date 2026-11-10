use super::*;

#[test]
fn finite_scalar_boundaries() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Finite::new(value).is_err());
    }
    for value in [-tansy_core::MAX_MAGNITUDE, 0.0, tansy_core::MAX_MAGNITUDE] {
        assert!(Finite::new(value).is_ok());
    }
}

#[test]
fn nonnegative_scalar_boundaries() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
        assert!(NonNegative::new(value).is_err());
    }
    for value in [0.0, tansy_core::MAX_MAGNITUDE] {
        assert!(NonNegative::new(value).is_ok());
    }
}

#[test]
fn opacity_scalar_boundaries() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 1.1] {
        assert!(Opacity::new(value).is_err());
    }
    for value in [0.0, 1.0] {
        assert!(Opacity::new(value).is_ok());
    }
}

#[test]
fn identity_scalar_boundaries() {
    for value in [0, 65535, FIRST_NODE_ID, MAX_ID] {
        assert!(NodeId::new(value).is_ok());
    }
    assert!(NodeId::new(MAX_ID + 1).is_err());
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
    assert!(
        serde_json::from_value::<Event>(json!({"node":0,"kind":"press","priority":"default"}))
            .is_err()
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
        serde_json::from_value::<Edges>(json!(edges)).unwrap(),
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
    assert!(
        serde_json::from_value::<Reason>(json!({ "code": "id", "id": 0, "high_water": null }))
            .is_err()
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
        assert_eq!(Opacity::new(value), Err(expected));
        assert!(serde_json::from_value::<Finite>(json!(value)).is_err());
        assert!(serde_json::from_value::<NonNegative>(json!(value)).is_err());
        assert!(serde_json::from_value::<Opacity>(json!(value)).is_err());
    }
    for value in [-MAX_MAGNITUDE, MAX_MAGNITUDE] {
        assert!(serde_json::from_value::<Finite>(json!(value)).is_ok());
    }
    assert!(serde_json::from_value::<NonNegative>(json!(MAX_MAGNITUDE)).is_ok());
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
        background: Some(color(1)),
        padding: Some(edges(4.0)),
        color: Some(color(9)),
        ..Style::default()
    };
    let hover = Style {
        background: Some(color(2)),
        cursor: Some(Cursor::Pointer),
        ..Style::default()
    };
    let pressed = Style {
        background: Some(color(3)),
        padding: Some(edges(8.0)),
        ..Style::default()
    };
    let mut effective = base.clone();
    effective.overlay(&hover);
    effective.overlay(&pressed);
    assert_eq!(
        effective,
        Style {
            background: Some(color(3)),
            padding: Some(edges(8.0)),
            color: Some(color(9)),
            cursor: Some(Cursor::Pointer),
            ..Style::default()
        }
    );
    // The later overlay wins wherever both set a field.
    let mut reversed = base.clone();
    reversed.overlay(&pressed);
    reversed.overlay(&hover);
    assert_eq!(reversed.background, Some(color(2)));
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
        background: Some(color(2)),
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
    for invalid in [
        json!({"view": {"hover_style": null}}),
        json!({"text": {"pressed_style": {"gap": -1}}}),
        json!({"view": {"style": {"cursor": "hand"}}}),
        json!({"view": {"hover_style": {"cursor": null}}}),
        json!({"view": {"hover_style": {"unknown": 1}}}),
    ] {
        assert!(
            serde_json::from_value::<Kind>(invalid.clone()).is_err(),
            "{invalid}"
        );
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
        "a".repeat(tansy_core::MAX_KEY_BYTES),
        "é".repeat(tansy_core::MAX_KEY_BYTES / 2),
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
            assert!(serde_json::from_value::<Event>(extra).is_err());
            let mut invalid = wire;
            invalid["priority"] = json!("default");
            assert!(serde_json::from_value::<Event>(invalid).is_err());
        }
    }
    for value in [
        String::new(),
        "a".repeat(tansy_core::MAX_KEY_BYTES + 1),
        format!("{}a", "é".repeat(tansy_core::MAX_KEY_BYTES / 2)),
    ] {
        assert!(matches!(
            Key::new(value.clone()),
            Err(ValueError::KeyLength { .. })
        ));
        assert!(serde_json::from_value::<Key>(json!(value)).is_err());
    }
    let valid = json!({"node":65536,"kind":"key_down","key":"enter","modifiers":{"control":false,"alt":false,"shift":false,"platform":false,"function":false},"repeat":false,"priority":"discrete"});
    assert!(serde_json::from_value::<Event>(valid.clone()).is_ok());
    for (field, value) in [
        ("repeat", json!(1)),
        ("modifiers", Value::Null),
        ("key", json!("")),
        ("key", json!("a".repeat(tansy_core::MAX_KEY_BYTES + 1))),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<Event>(invalid).is_err());
    }
    for field in ["control", "alt", "shift", "platform", "function"] {
        let mut invalid = valid.clone();
        invalid["modifiers"].as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Event>(invalid).is_err());
    }
    let mut invalid = valid.clone();
    invalid["modifiers"]["unknown"] = json!(false);
    assert!(serde_json::from_value::<Event>(invalid).is_err());
    let mut invalid = valid;
    invalid["unknown"] = json!(true);
    assert!(serde_json::from_value::<Event>(invalid).is_err());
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
        let extent = ItemExtent::new(value);
        assert_eq!(extent.is_ok(), value == MAX_MAGNITUDE);
        if let Err(error) = extent {
            assert!(error.to_string().contains("item_extent"));
        }
        let overscan = Overscan::new(value);
        assert_eq!(overscan.is_ok(), value == 0.0 || value == MAX_MAGNITUDE);
        if let Err(error) = overscan {
            assert!(error.to_string().contains("overscan"));
        }
    }
}
