//! The streaming decoder bounds menu labels with literals, because `decode.rs` is
//! at its file-size ceiling and naming them costs a line. These cases build their
//! input from the dekto-core constants instead, so a changed constant fails here
//! until the decoder follows.

use super::*;
use dekto_core::{MAX_MENU_ITEMS, MAX_MENU_LABEL_BYTES, MAX_TOTAL_MENU_LABEL_BYTES};

/// Full-length labels that spend the whole label budget between them.
const LABELS: usize = MAX_TOTAL_MENU_LABEL_BYTES / MAX_MENU_LABEL_BYTES;

const _: () = {
    assert!(MAX_TOTAL_MENU_LABEL_BYTES.is_multiple_of(MAX_MENU_LABEL_BYTES));
    assert!(LABELS < MAX_MENU_ITEMS);
};

/// The decoder's verdict on a `menu_bar` op whose menu is the JS expression `menu`:
/// `Ok` on success, otherwise the decode error's text.
fn decode_menu(menu: &str) -> Result<Result<(), String>, Box<dyn StdError>> {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| {
        let keys = crate::decode::Keys::new(&ctx)?;
        let source = format!(
            "({{version:{},ops:[{{op:'menu_bar',root:0,menu:{menu}}}]}})",
            dekto_core::PROTOCOL_VERSION
        );
        Ok(crate::decode::batch(
            ctx.eval(source)?,
            &keys,
            &dekto_core::FontFamilies::default(),
        )
        .map(|_| ())
        .map_err(|error| error.to_string()))
    })
}

fn assert_over_budget(verdict: Result<(), String>) {
    let error = verdict.expect_err("one byte past the limit must be rejected");
    assert!(error.contains("string bytes budget exceeded"), "{error}");
}

#[test]
fn decoded_menu_labels_stop_at_the_core_label_limits() -> TestResult {
    let one =
        |bytes: usize| format!("{{app_items:[{{item:1,label:'x'.repeat({bytes})}}],menus:[]}}");
    assert_eq!(decode_menu(&one(MAX_MENU_LABEL_BYTES))?, Ok(()));
    assert_over_budget(decode_menu(&one(MAX_MENU_LABEL_BYTES + 1))?);

    // The whole budget spent on full-length labels, then one more byte.
    let spent = |extra: &str| {
        format!(
            "{{app_items:[...Array.from({{length:{LABELS}}},(_,item)=>({{item,label:'x'.repeat({MAX_MENU_LABEL_BYTES})}})){extra}],menus:[]}}"
        )
    };
    assert_eq!(decode_menu(&spent(""))?, Ok(()));
    assert_over_budget(decode_menu(&spent(&format!(
        ",{{item:{LABELS},label:'y'}}"
    )))?);
    Ok(())
}
