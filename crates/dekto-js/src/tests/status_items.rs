//! `status_items` decode (TRAY-1): the live decoder agrees with core's serde decoder and
//! `StatusItems::validate`, names the rule apply would name when several compete, reads
//! no entry of a list over its bound and refuses hostile values.
use super::TestResult;
use crate::decode::{Keys, batch};
use dekto_core::{
    Batch, FontFamilies, MAX_MENU_DEPTH, MAX_MENU_LABEL_BYTES, MAX_STATUS_ICON_PATH_BYTES,
    MAX_STATUS_ITEMS, MAX_STATUS_MENU_ITEMS, MAX_STATUS_SYMBOL_BYTES, MAX_STATUS_TEXT_BYTES,
    MAX_STATUS_TITLE_BYTES, MAX_TOTAL_STATUS_LABEL_BYTES, Op, PROTOCOL_VERSION, StatusItemsError,
    WireEnum,
};
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;

/// Full-length labels that spend the whole label budget between them.
const FULL_LABELS: usize = MAX_TOTAL_STATUS_LABEL_BYTES / MAX_MENU_LABEL_BYTES;

const _: () = {
    assert!(MAX_TOTAL_STATUS_LABEL_BYTES.is_multiple_of(MAX_MENU_LABEL_BYTES));
    assert!(FULL_LABELS < MAX_STATUS_MENU_ITEMS);
};

/// Decodes a batch whose one op declares the JS expression `items` and evaluates
/// `after` once it is decoded: the decoded op or the error's text, and `after`'s value.
fn decode_with(
    items: &str,
    after: &str,
) -> Result<(Result<Op, String>, i32), Box<dyn std::error::Error>> {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> Result<_, Box<dyn std::error::Error>> {
        let keys = Keys::new(&ctx)?;
        ctx.eval::<(), _>("globalThis.reads = 0;")?;
        let source = format!(
            "({{version:{PROTOCOL_VERSION},ops:[{{op:'status_items',root:0,items:{items}}}]}})"
        );
        let decoded = batch(ctx.eval(source)?, &keys, &FontFamilies::default());
        // A throwing getter leaves its exception pending.
        ctx.catch();
        let op = decoded
            .map(|mut batch| batch.ops.remove(0))
            .map_err(|error| error.to_string());
        Ok((op, ctx.eval(after)?))
    })
}

fn decode(items: &str) -> Result<Result<Op, String>, Box<dyn std::error::Error>> {
    Ok(decode_with(items, "0")?.0)
}

fn title(title: &str) -> Json {
    json!({ "title": title })
}

fn command(item: usize, label: &str) -> Json {
    json!({ "item": item, "label": label })
}

fn submenu(label: &str, items: Json) -> Json {
    object([("label", Json::from(label)), ("items", items)])
}

fn with_menu(menu: Json) -> Json {
    object([("title", Json::from("x")), ("menu", menu)])
}

fn object<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn symbol(name: &str) -> Json {
    json!({ "icon": { "symbol": name } })
}

fn bundle(path: &str) -> Json {
    json!({ "icon": { "bundle": path } })
}

fn separators(count: usize) -> Json {
    Json::Array(vec![json!({ "separator": true }); count])
}

/// `entry` nested in submenus so that it sits in the list at `level`.
fn nested(level: usize, entry: Json) -> Json {
    (1..level).fold(Json::Array(vec![entry]), |items, _| {
        Json::Array(vec![submenu("sub", items)])
    })
}

/// Declarations core's serde decoder accepts, each with what `validate` says of it.
fn accepted_by_serde() -> Vec<Json> {
    [item_cases(), menu_cases()].concat()
}

/// Declarations whose items' own fields are at, past or beside their rules.
fn item_cases() -> Vec<Json> {
    vec![
        json!([]),
        json!([{
            "icon": { "symbol": "cloud.fill" }, "title": "3", "tooltip": "3 files waiting",
            "label": "Sync", "menu": [
                { "item": 41, "label": "Sync Now" },
                { "item": 42, "label": "Pause Syncing", "checked": true },
                { "separator": true },
                { "item": 43, "label": "Settings…", "activates": true },
                { "label": "Recent", "items": [{ "item": 44, "label": "a.txt", "disabled": true }] },
                { "role": "open" },
                { "role": "quit" },
            ],
        }]),
        json!([{ "icon": { "bundle": "icons/rec.png", "template": false }, "label": "Rec" }]),
        json!([{ "icon": { "bundle": "icons/rec.png", "template": true } }]),
        json!([{ "title": "x", "menu": [], "tooltip": "t" }]),
        json!([{ "title": "x", "menu": [
            { "item": 1, "label": "a", "checked": false, "disabled": false, "activates": false },
        ] }]),
        Json::Array(vec![title("x"); MAX_STATUS_ITEMS]),
        // Titles, tooltips and labels.
        json!([title(&"x".repeat(MAX_STATUS_TITLE_BYTES))]),
        json!([title(&"x".repeat(MAX_STATUS_TITLE_BYTES + 1))]),
        json!([title(&"😀".repeat(MAX_STATUS_TITLE_BYTES / 4))]),
        json!([title(&"😀".repeat(MAX_STATUS_TITLE_BYTES / 4 + 1))]),
        json!([title("")]),
        json!([title("a\nb")]),
        json!([title("\u{7f}")]),
        json!([title("\u{85}")]),
        json!([{ "title": "x", "tooltip": "t".repeat(MAX_STATUS_TEXT_BYTES) }]),
        json!([{ "title": "x", "tooltip": "t".repeat(MAX_STATUS_TEXT_BYTES + 1) }]),
        json!([{ "title": "x", "tooltip": "" }]),
        json!([{ "title": "x", "label": "l".repeat(MAX_STATUS_TEXT_BYTES) }]),
        json!([{ "title": "x", "label": "l".repeat(MAX_STATUS_TEXT_BYTES + 1) }]),
        json!([{ "title": "x", "label": "\t" }]),
        // Icons.
        json!([symbol(&"a".repeat(MAX_STATUS_SYMBOL_BYTES))]),
        json!([symbol(&"a".repeat(MAX_STATUS_SYMBOL_BYTES + 1))]),
        json!([symbol("0.9.square")]),
        json!([symbol("Cloud")]),
        json!([symbol(".cloud")]),
        json!([symbol("cloud.")]),
        json!([symbol("cloud..fill")]),
        json!([symbol("")]),
        json!([symbol("cloud fill")]),
        json!([symbol("é")]),
        json!([bundle(&"p".repeat(MAX_STATUS_ICON_PATH_BYTES))]),
        json!([bundle(&"p".repeat(MAX_STATUS_ICON_PATH_BYTES + 1))]),
        json!([bundle("")]),
        json!([bundle("a\u{0}b")]),
        // Content.
        json!([{}]),
        json!([{ "tooltip": "t", "label": "l" }]),
        json!([{ "menu": [command(1, "a")] }]),
    ]
}

/// Declarations whose menus are at, past or beside their rules, and ties between rules.
fn menu_cases() -> Vec<Json> {
    let commands = |first: usize, count: usize, label: &str| {
        Json::Array(
            (first..first + count)
                .map(|item| command(item, label))
                .collect(),
        )
    };
    let full_label = "x".repeat(MAX_MENU_LABEL_BYTES);
    let half = FULL_LABELS / 2;
    vec![
        json!([with_menu(json!([command(1, &full_label)]))]),
        json!([with_menu(json!([command(
            1,
            &"x".repeat(MAX_MENU_LABEL_BYTES + 1)
        )]))]),
        json!([with_menu(json!([command(1, "")]))]),
        json!([with_menu(json!([command(1, "a\u{9f}")]))]),
        json!([with_menu(json!([submenu("", json!([]))]))]),
        json!([
            with_menu(commands(0, half, &full_label)),
            with_menu(commands(half, FULL_LABELS - half, &full_label)),
        ]),
        json!([
            with_menu(commands(0, half, &full_label)),
            with_menu(commands(half, FULL_LABELS - half, &full_label)),
            with_menu(json!([command(FULL_LABELS, "y")])),
        ]),
        // Entries, counted over every item and level.
        json!([
            with_menu(separators(MAX_STATUS_MENU_ITEMS / 2)),
            with_menu(separators(MAX_STATUS_MENU_ITEMS / 2)),
        ]),
        json!([
            with_menu(separators(MAX_STATUS_MENU_ITEMS / 2)),
            with_menu(separators(MAX_STATUS_MENU_ITEMS / 2 + 1)),
        ]),
        json!([with_menu(json!([submenu(
            "sub",
            separators(MAX_STATUS_MENU_ITEMS - 1)
        )]))]),
        json!([with_menu(json!([submenu(
            "sub",
            separators(MAX_STATUS_MENU_ITEMS)
        )]))]),
        // Depth: the deepest list holds commands, not submenus.
        json!([with_menu(nested(MAX_MENU_DEPTH, command(1, "a")))]),
        // Tokens, unique over the whole declaration.
        json!([
            with_menu(json!([command(1, "a")])),
            with_menu(json!([command(1, "b")]))
        ]),
        json!([with_menu(json!([
            submenu("sub", json!([command(7, "a")])),
            command(7, "b")
        ]))]),
        json!([with_menu(json!([command(
            9_007_199_254_740_991_usize,
            "a"
        )]))]),
        // Where rules compete, the first in validate's order wins.
        json!([{ "icon": { "symbol": "Bad" }, "title": "" }]),
        json!([{ "title": "", "tooltip": "" }]),
        json!([{ "label": "\n" }]),
        json!([{ "title": "", "menu": [command(1, "")] }]),
        json!([with_menu(json!([command(1, "")])), symbol("Bad")]),
        json!([with_menu(json!([
            submenu("sub", json!([command(1, "a"), command(1, "b")])),
            command(2, ""),
        ]))]),
        json!([with_menu(json!([command(1, "a"), command(1, "")]))]),
        json!([with_menu(separators(200)), { "menu": separators(100) }]),
        json!([{ "title": "", "menu": [command(1, &"x".repeat(MAX_MENU_LABEL_BYTES + 1))] }]),
        json!([with_menu(json!([command(1, "a")])), { "title": "", "menu": [command(1, "b")] }]),
        json!([
            with_menu(json!([command(1, "a"), command(1, "b")])),
            with_menu(separators(MAX_STATUS_MENU_ITEMS)),
        ]),
    ]
}

#[test]
fn live_decode_agrees_with_serde_and_validate() -> TestResult {
    let mut reasons = BTreeSet::new();
    let mut wrong = Vec::new();
    for items in accepted_by_serde() {
        let wire = json!({
            "version": PROTOCOL_VERSION,
            "ops": [{ "op": "status_items", "root": 0, "items": items }],
        });
        let expected: Batch = serde_json::from_value(wire)?;
        let Some(Op::StatusItems {
            items: declared, ..
        }) = expected.ops.first()
        else {
            panic!("serde decoded another op");
        };
        let live = decode(&items.to_string())?;
        let agrees = match declared.validate() {
            Ok(()) => live.as_ref() == Ok(&expected.ops[0]),
            Err(reason) => {
                reasons.insert(reason.as_wire());
                live.as_ref()
                    .is_err_and(|message| message.ends_with(&format!(": {reason}")))
            }
        };
        if !agrees {
            let short: String = items.to_string().chars().take(160).collect();
            wrong.push(format!(
                "{short}: validate {:?}, live {live:?}",
                declared.validate()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
    // Every reason but `depth`, which serde refuses before validate can see it.
    let all: BTreeSet<_> = [
        StatusItemsError::Count,
        StatusItemsError::Label,
        StatusItemsError::LabelBudget,
        StatusItemsError::Text,
        StatusItemsError::Symbol,
        StatusItemsError::Path,
        StatusItemsError::Content,
        StatusItemsError::DuplicateItem,
    ]
    .into_iter()
    .map(WireEnum::as_wire)
    .collect();
    assert_eq!(reasons, all);
    Ok(())
}

#[test]
fn bounds_serde_refuses_name_the_rule_validate_checks_first() -> TestResult {
    let too_deep = nested(MAX_MENU_DEPTH, submenu("sub", json!([command(1, "a")])));
    let too_deep_with_bad_label = nested(MAX_MENU_DEPTH, submenu("sub", json!([command(1, "")])));
    let bad_label_at_the_limit = nested(MAX_MENU_DEPTH, submenu("", json!([])));
    // The entry in the list at the depth limit.
    let deepest = format!("items[0].menu{}[0]", "[0].items".repeat(MAX_MENU_DEPTH - 1));
    let cases = [
        (
            Json::Array(vec![
                json!({ "icon": { "symbol": "Bad" } });
                MAX_STATUS_ITEMS + 1
            ]),
            "items: count".to_owned(),
        ),
        (
            json!([with_menu(separators(MAX_STATUS_MENU_ITEMS + 1))]),
            "items[0].menu: count".to_owned(),
        ),
        (
            json!([with_menu(Json::Array(
                (0..=MAX_STATUS_MENU_ITEMS)
                    .map(|item| command(item, ""))
                    .collect()
            ))]),
            "items[0].menu: count".to_owned(),
        ),
        (
            json!([with_menu(too_deep)]),
            format!("{deepest}.items: depth"),
        ),
        (
            json!([with_menu(too_deep_with_bad_label)]),
            format!("{deepest}.items: depth"),
        ),
        // A submenu's label comes before its depth.
        (
            json!([with_menu(bad_label_at_the_limit)]),
            format!("{deepest}.label: label"),
        ),
    ];
    let mut wrong = Vec::new();
    for (items, expected) in cases {
        let wire = json!({
            "version": PROTOCOL_VERSION,
            "ops": [{ "op": "status_items", "root": 0, "items": items }],
        });
        assert!(serde_json::from_value::<Batch>(wire).is_err(), "{items}");
        let live = decode(&items.to_string())?;
        if live != Err(format!("ops[0].{expected}")) {
            wrong.push(format!("{expected}: live {live:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
    Ok(())
}

#[test]
fn hostile_values_are_refused() -> TestResult {
    for items in [
        "null",
        "{}",
        "'[]'",
        "[null]",
        "[[]]",
        "[() => {}]",
        "[{title:null}]",
        "[{title:undefined}]",
        "[{icon:null,title:'x'}]",
        "[{title:'x',menu:null}]",
        "[{title:'x',menu:{}}]",
        "[{title:'x',badge:1}]",
        "[{title:'x',[Symbol()]:1}]",
        "[Object.create({title:'x'})]",
        "[{title:'\\uD800'}]",
        "[{title:'x',menu:[{item:1,label:'\\uDC00'}]}]",
        "[{icon:{symbol:'a',bundle:'b'}}]",
        "[{icon:{symbol:'a',template:true}}]",
        "[{icon:{template:true}}]",
        "[{icon:{bundle:'b',template:null}}]",
        "[{icon:'cloud'}]",
        "[{title:'x'.repeat(1000000)}]",
        "[{title:'x',menu:[{item:1,label:'x',shortcut:{key:'n',mods:['cmd']}}]}]",
        "[{title:'x',menu:[{role:'about'}]}]",
        "[{title:'x',menu:[{role:'Quit'}]}]",
        "[{title:'x',menu:[{role:'quit'.repeat(1000)}]}]",
        "[{title:'x',menu:[{role:'quit',label:'x'}]}]",
        "[{title:'x',menu:[{separator:false}]}]",
        "[{title:'x',menu:[{separator:true,checked:false}]}]",
        "[{title:'x',menu:[{item:1.5,label:'x'}]}]",
        "[{title:'x',menu:[{item:9007199254740992,label:'x'}]}]",
        "[{title:'x',menu:[{item:1,label:'x',checked:null}]}]",
        "[{title:'x',menu:[{item:1,label:'x',activates:1}]}]",
        "[{title:'x',menu:[{item:1,label:'x',items:[]}]}]",
        "[{title:'x',menu:[{label:'sub',items:[],activates:true}]}]",
        "[{title:'x',menu:[{label:'sub',items:null}]}]",
        "[{title:'x',menu:[{label:'x'}]}]",
        "[{title:'x',menu:[{item:1}]}]",
        "new Array(1e9)",
        "[{title:'x',menu:new Array(4294967295)}]",
        "new Proxy([], {get(target, key) { if (key === 'length') return 1e9; return target[key]; }})",
        "(() => { const entry = {label:'cycle', items:[]}; entry.items.push(entry); return [{title:'x', menu:[entry]}]; })()",
        "(() => { const item = {title:'x', menu:[]}; item.menu.push({label:'sub', items:item.menu}); return [item]; })()",
        "[{get title() { throw Error('getter'); }}]",
        "[{title:'x',menu:[{item:1,get label() { throw Error('getter'); }}]}]",
    ] {
        assert!(decode(items)?.is_err(), "{items}");
    }
    Ok(())
}

#[test]
fn a_list_over_its_bound_is_refused_before_any_entry_is_read() -> TestResult {
    // An array whose every element read is counted in `globalThis.reads`.
    let counted = |length: usize, entry: &str| {
        format!(
            "(() => {{ const list = new Array({length}); for (let index = 0; index < {length}; index++) \
             Object.defineProperty(list, index, {{enumerable: true, get() {{ globalThis.reads++; return {entry}; }}}}); \
             return list; }})()"
        )
    };
    let half = MAX_STATUS_MENU_ITEMS / 2;
    let separators =
        |count: usize| format!("Array.from({{length:{count}}}, () => ({{separator:true}}))");
    let cases = [
        (
            counted(MAX_STATUS_ITEMS + 1, "({title:'x'})"),
            "ops[0].items: count",
        ),
        (
            format!(
                "[{{title:'x',menu:{}}},{{title:'y',menu:{}}}]",
                separators(half),
                counted(MAX_STATUS_MENU_ITEMS - half + 1, "({separator:true})"),
            ),
            "ops[0].items[1].menu: count",
        ),
        (
            format!(
                "[{{title:'x',menu:[{{label:'sub',items:{}}}]}}]",
                counted(MAX_STATUS_MENU_ITEMS, "({separator:true})"),
            ),
            "ops[0].items[0].menu[0].items: count",
        ),
    ];
    for (items, expected) in cases {
        let (decoded, reads) = decode_with(&items, "globalThis.reads")?;
        assert_eq!(decoded, Err(expected.to_owned()), "{items}");
        assert_eq!(reads, 0, "{items}");
    }
    // At the bound the same lists are read in full.
    let (decoded, reads) = decode_with(
        &format!(
            "[{{title:'x',menu:{}}}]",
            counted(MAX_STATUS_MENU_ITEMS, "({separator:true})")
        ),
        "globalThis.reads",
    )?;
    assert!(decoded.is_ok());
    assert_eq!(reads, i32::try_from(MAX_STATUS_MENU_ITEMS)?);
    // A submenu at the depth limit is refused before its `items` is read.
    let deepest = "{label:'sub', get items() { globalThis.reads++; return []; }}";
    let source = (1..MAX_MENU_DEPTH).fold(format!("[{deepest}]"), |items, _| {
        format!("[{{label:'sub',items:{items}}}]")
    });
    let (decoded, reads) = decode_with(
        &format!("[{{title:'x',menu:{source}}}]"),
        "globalThis.reads",
    )?;
    assert!(decoded.is_err_and(|message| message.ends_with(": depth")));
    assert_eq!(reads, 0);
    Ok(())
}
