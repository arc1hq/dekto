//! Scroll-list decode: the number bounds of a scroll target and the errors past them.
#[test]
fn scroll_numbers_preserve_bounds_and_error_paths() -> Result<(), Box<dyn std::error::Error>> {
    use super::{Keys, batch};
    use dekto_core::Op;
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
                dekto_core::PROTOCOL_VERSION
            );
            let decoded = batch(
                ctx.eval(source)?,
                &keys,
                &dekto_core::FontFamilies::default(),
            )?;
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
                    dekto_core::PROTOCOL_VERSION
                );
                let decoded = batch(
                    ctx.eval(source)?,
                    &keys,
                    &dekto_core::FontFamilies::default(),
                );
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
