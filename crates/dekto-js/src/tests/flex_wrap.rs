use super::*;
use dekto_core::{AlignSelf, FlexWrap, Kind, Op};

#[test]
fn flex_wraps_and_align_selves_decode_in_styles_and_overlays_without_loss() -> TestResult {
    for (wrap_spelling, wrap, align_spelling, align) in [
        ("no_wrap", FlexWrap::NoWrap, "auto", AlignSelf::Auto),
        ("wrap", FlexWrap::Wrap, "start", AlignSelf::Start),
        ("wrap", FlexWrap::Wrap, "center", AlignSelf::Center),
        ("no_wrap", FlexWrap::NoWrap, "end", AlignSelf::End),
        ("wrap", FlexWrap::Wrap, "stretch", AlignSelf::Stretch),
    ] {
        let style = format!("{{flex_wrap:'{wrap_spelling}',align_self:'{align_spelling}'}}");
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});__dekto.commit({{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{style},hover_style:{style}}}}}}},{{op:'create',id:65537,kind:{{text:{{style:{{align_self:'{align_spelling}'}}}}}}}}]}});"
        ))?;
        let decoded = outputs
            .iter()
            .find_map(|output| match output {
                Output::Batch(batch) => Some(batch),
                _ => None,
            })
            .ok_or("missing decoded batch")?;
        let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = decoded.ops.first()
        else {
            return Err("expected view create".into());
        };
        assert_eq!(props.style.flex_wrap, Some(wrap));
        assert_eq!(props.style.align_self, Some(align));
        let hover = props.hover_style.style().ok_or("missing hover style")?;
        assert_eq!(
            (hover.flex_wrap, hover.align_self),
            (Some(wrap), Some(align))
        );
        let Some(Op::Create {
            kind: Kind::Text(text),
            ..
        }) = decoded.ops.get(1)
        else {
            return Err("expected text create".into());
        };
        assert_eq!(text.style.align_self, Some(align));
        let encoded = serde_json::to_value(decoded)?;
        for (pointer, spelling) in [
            ("/ops/0/kind/view/style/flex_wrap", wrap_spelling),
            ("/ops/0/kind/view/style/align_self", align_spelling),
            ("/ops/0/kind/view/hover_style/flex_wrap", wrap_spelling),
            ("/ops/0/kind/view/hover_style/align_self", align_spelling),
            ("/ops/1/kind/text/style/align_self", align_spelling),
        ] {
            assert_eq!(
                encoded.pointer(pointer).ok_or(pointer)?,
                spelling,
                "{pointer}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_flex_wrap_or_align_self_outside_its_names_is_a_decode_error_naming_its_path() -> TestResult {
    let long = "w".repeat(64);
    let create = |field: &str, value: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{{field}:{value}}}}}}}}}]}}"
        )
    };
    for (expression, message) in [
        (
            create("flex_wrap", "'nowrap'"),
            "ops[0].kind.view.style.flex_wrap: unknown variant",
        ),
        (
            create("flex_wrap", "'wrap_reverse'"),
            "ops[0].kind.view.style.flex_wrap: unknown variant",
        ),
        (
            create("flex_wrap", "null"),
            "ops[0].kind.view.style.flex_wrap: expected string",
        ),
        (
            create("flex_wrap", "true"),
            "ops[0].kind.view.style.flex_wrap: expected string",
        ),
        (
            create("flex_wrap", &format!("'{long}'")),
            "ops[0].kind.view.style.flex_wrap:",
        ),
        (
            create("align_self", "'baseline'"),
            "ops[0].kind.view.style.align_self: unknown variant",
        ),
        (
            create("align_self", "'flex-start'"),
            "ops[0].kind.view.style.align_self: unknown variant",
        ),
        (
            create("align_self", "null"),
            "ops[0].kind.view.style.align_self: expected string",
        ),
        (
            create("align_self", "1"),
            "ops[0].kind.view.style.align_self: expected string",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{hover_style:{set:{align_self:'Center'}}}}]}".to_owned(),
            "ops[0].props.hover_style.set.align_self: unknown variant",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if text.starts_with(message))
            ),
            "{expression}: {outputs:?}"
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
