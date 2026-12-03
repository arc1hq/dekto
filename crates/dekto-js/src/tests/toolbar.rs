use super::*;
use dekto_core::{EventKind, Kind, NodeId, Op, Toolbar, ToolbarPriority};

/// The batch the live decoder produced for `expression`, a commit's argument.
fn decoded(expression: &str) -> Result<dekto_core::Batch, Box<dyn StdError>> {
    let outputs = evaluate(&format!(
        "__dekto.acknowledge({{version:__dekto.startup.version}});__dekto.commit({expression});"
    ))?;
    outputs
        .into_iter()
        .find_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .ok_or_else(|| "missing decoded batch".into())
}

#[test]
fn every_role_decodes_in_creates_and_patches() -> TestResult {
    let cases = [
        ("{bar:{}}", Toolbar::Bar),
        (
            "{item:{}}",
            Toolbar::Item {
                priority: ToolbarPriority::Standard,
            },
        ),
        (
            "{item:{priority:'standard'}}",
            Toolbar::Item {
                priority: ToolbarPriority::Standard,
            },
        ),
        (
            "{item:{priority:'low'}}",
            Toolbar::Item {
                priority: ToolbarPriority::Low,
            },
        ),
        (
            "{item:{priority:'high'}}",
            Toolbar::Item {
                priority: ToolbarPriority::High,
            },
        ),
        ("{space:{}}", Toolbar::Space),
        ("{overflow:{}}", Toolbar::Overflow),
    ];
    for (value, expected) in cases {
        let batch = decoded(&format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{toolbar:{value}}}}}}},{{op:'patch',id:65536,props:{{toolbar:{{set:{value}}}}}}}]}}"
        ))?;
        let [
            Op::Create {
                kind: Kind::View(props),
                ..
            },
            Op::Patch { props: patch, .. },
        ] = batch.ops.as_slice()
        else {
            return Err(format!("{value}: unexpected ops {:?}", batch.ops).into());
        };
        assert_eq!(props.toolbar, Some(expected), "{value}");
        assert_eq!(patch.toolbar, dekto_core::Patch::Set(expected), "{value}");
        // The serde mirror writes the canonical form: a standard priority is omitted.
        let encoded = serde_json::to_value(&batch)?;
        let canonical = serde_json::to_value(expected)?;
        assert_eq!(
            encoded.pointer("/ops/0/kind/view/toolbar"),
            Some(&canonical),
            "{value}"
        );
    }
    let batch = decoded(
        "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{toolbar:'reset'}},{op:'patch',id:65537,props:{toolbar:'keep'}},{op:'create',id:65538,kind:{view:{chevron:{direction:'double_right',color:[0,0,0,255]}}}}]}",
    )?;
    let [
        Op::Patch { props: reset, .. },
        Op::Patch { props: keep, .. },
        Op::Create {
            kind: Kind::View(chevron),
            ..
        },
    ] = batch.ops.as_slice()
    else {
        return Err("unexpected ops".into());
    };
    assert_eq!(reset.toolbar, dekto_core::Patch::Reset);
    assert_eq!(keep.toolbar, dekto_core::Patch::Keep);
    assert_eq!(
        chevron.chevron.map(|chevron| chevron.direction),
        Some(dekto_core::ChevronDirection::DoubleRight)
    );
    Ok(())
}

#[test]
fn a_malformed_role_is_a_decode_error_naming_its_path() -> TestResult {
    let create = |value: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{toolbar:{value}}}}}}}]}}"
        )
    };
    let patch = |value: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'patch',id:65536,props:{{toolbar:{{set:{value}}}}}}}]}}"
        )
    };
    let cases = [
        ("{}", "toolbar: expected exactly one variant"),
        ("{bar:{},item:{}}", "toolbar: expected exactly one variant"),
        ("{button:{}}", "toolbar.button: unknown field"),
        ("{bar:{x:1}}", "toolbar.bar.x: unknown field"),
        (
            "{space:{priority:'low'}}",
            "toolbar.space.priority: unknown field",
        ),
        (
            "{overflow:{priority:'low'}}",
            "toolbar.overflow.priority: unknown field",
        ),
        ("{bar:null}", "toolbar.bar: expected object"),
        ("{bar:[]}", "toolbar.bar: expected object"),
        ("{item:'low'}", "toolbar.item: expected object"),
        (
            "{item:{priority:'normal'}}",
            "toolbar.item.priority: unknown variant",
        ),
        (
            "{item:{priority:'Low'}}",
            "toolbar.item.priority: unknown variant",
        ),
        (
            "{item:{priority:null}}",
            "toolbar.item.priority: expected string",
        ),
        (
            "{item:{priority:'low',x:1}}",
            "toolbar.item.x: unknown field",
        ),
        ("'bar'", "toolbar: expected object"),
        ("null", "toolbar: expected object"),
        ("[{bar:{}}]", "toolbar: expected object"),
    ];
    let mut expressions = Vec::new();
    for (value, message) in cases {
        expressions.push((create(value), format!("ops[0].kind.view.{message}")));
        expressions.push((
            patch(value),
            format!("ops[0].props.toolbar.set{}", &message[7..]),
        ));
    }
    expressions.push((
        "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{text:{toolbar:{bar:{}}}}}]}".to_owned(),
        "ops[0].kind.text.toolbar: unknown field".to_owned(),
    ));
    expressions.push((
        "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{view:{chevron:{direction:'double-right',color:[0,0,0,255]}}}}]}".to_owned(),
        "ops[0].kind.view.chevron.direction: unknown variant".to_owned(),
    ));
    for (expression, message) in expressions {
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if text.starts_with(&message))
            ),
            "{expression}: expected {message}: {outputs:?}"
        );
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_))),
            "{expression}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn the_overflow_marks_inactive_ink_decodes_and_a_malformed_one_names_its_path() -> TestResult {
    let batch = decoded(
        "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{view:{chevron:{direction:'double_right',color:[111,111,111,255],inactive_color:[181,181,181,255]}}}},{op:'patch',id:65536,props:{chevron:{set:{color:[141,141,141,255],inactive_color:[98,98,98,255]}}}},{op:'patch',id:65536,props:{chevron:{set:{color:[141,141,141,255]}}}}]}",
    )?;
    let grey = |level: u8| dekto_core::Color {
        r: level,
        g: level,
        b: level,
        a: 255,
    };
    let [
        Op::Create {
            kind: Kind::View(created),
            ..
        },
        Op::Patch { props: dark, .. },
        Op::Patch { props: plain, .. },
    ] = batch.ops.as_slice()
    else {
        return Err(format!("unexpected ops {:?}", batch.ops).into());
    };
    assert_eq!(
        created.chevron.and_then(|chevron| chevron.inactive_color),
        Some(grey(181))
    );
    let dekto_core::Patch::Set(dark) = dark.chevron else {
        return Err("the first patch sets the chevron".into());
    };
    assert_eq!(dark.inactive_color, Some(grey(98)));
    let dekto_core::Patch::Set(plain) = plain.chevron else {
        return Err("the second patch sets the chevron".into());
    };
    assert_eq!(plain.inactive_color, None);
    // A channel's error names its index after the field (`inactive_color[2]: …`).
    for (value, message) in [
        ("null", "chevron.inactive_color: "),
        ("[0,0,0]", "chevron.inactive_color: "),
        ("[0,0,256,255]", "chevron.inactive_color[2]: "),
        ("'#b5b5b5'", "chevron.inactive_color: "),
    ] {
        for (expression, path) in [
            (
                format!(
                    "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{chevron:{{color:[0,0,0,255],inactive_color:{value}}}}}}}}}]}}"
                ),
                format!("ops[0].kind.view.{message}"),
            ),
            (
                format!(
                    "{{version:__dekto.startup.version,ops:[{{op:'patch',id:65536,props:{{chevron:{{set:{{color:[0,0,0,255],inactive_color:{value}}}}}}}}}]}}"
                ),
                format!("ops[0].props.chevron.set.{}", &message[8..]),
            ),
        ] {
            let outputs = evaluate(&format!(
                "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({expression})}}catch(e){{console.log(e.message)}}"
            ))?;
            assert!(
                outputs.iter().any(
                    |output| matches!(output, Output::Console { text, .. } if text.starts_with(&path))
                ),
                "{expression}: expected {path}: {outputs:?}"
            );
            assert!(
                outputs
                    .iter()
                    .all(|output| !matches!(output, Output::Batch(_))),
                "{expression}: {outputs:?}"
            );
        }
    }
    Ok(())
}

fn overflow(node: u64, items: &[u64]) -> Result<Event, Box<dyn StdError>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::ToolbarOverflow(Box::new(dekto_core::ToolbarOverflow::new(
            items
                .iter()
                .map(|&item| NodeId::new(item))
                .collect::<Result<_, _>>()?,
        )?)),
    })
}

#[test]
fn toolbar_overflow_reaches_live_js_exactly_and_in_order() -> TestResult {
    let split = Event {
        node: NodeId::new(70_000)?,
        kind: EventKind::SplitChange(Box::new(dekto_core::SplitChange::new(
            vec![dekto_core::SplitPaneSnapshot {
                node: NodeId::new(70_001)?,
                size: dekto_core::NonNegative::new(120.5)?,
                collapsed: false,
            }]
            .into(),
            false,
        )?)),
    };
    let widest =
        (65_536..65_536 + dekto_core::MAX_TOOLBAR_OVERFLOW_ITEMS as u64).collect::<Vec<_>>();
    let events = [
        overflow(65_600, &[65_537, 65_539])?,
        // A latest value posted before an ordered event is delivered before it.
        split,
        overflow(65_600, &[dekto_core::MAX_ID])?,
        overflow(65_601, &widest)?,
    ];
    let outputs = manual(
        "__dekto.listen({event(e){console.log(JSON.stringify(e))},fatal(){}})",
        events.iter().cloned().map(Step::Post).collect(),
    )?;
    let delivered = console_text(&outputs)
        .into_iter()
        .map(serde_json::from_str)
        .collect::<Result<Vec<serde_json::Value>, _>>()?;
    let expected = events
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(delivered, expected);
    Ok(())
}
