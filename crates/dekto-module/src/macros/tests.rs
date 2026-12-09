use std::collections::BTreeMap;

use crate::{
    DecodeError, DecodeProblem, DefinitionKind, EncodeProblem, Expected, Field, Finite, Found,
    MAX_KEY_BYTES, Map, Native, Path, Type, TypeSet, Value, ValueKind,
};

use declared::{Corner, Encoding, Node, ReadOptions};

/// The types under test, declared in a module with no prelude and no `use` lines: the
/// expansions compile only if every name they write is a full path, as they must in an
/// author's crate that may shadow `Result`, `Vec` or `Debug`.
#[no_implicit_prelude]
mod declared {
    crate::string_enum! {
        /// How text is decoded.
        pub enum Encoding {
            /// UTF-8.
            Utf8 = "utf8",
            Latin1 = "latin1",
        }
    }

    crate::string_enum! {
        pub(crate) enum Corner { TopLeft = "top-left", BottomRight = "bottom-right" }
    }

    crate::record! {
        /// Options with a renamed key and optional fields.
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::cmp::PartialEq)]
        pub struct ReadOptions {
            /// Required.
            pub encoding: Encoding,
            pub max_bytes: ::core::option::Option<u32> = "maxBytes",
            pub(crate) label: ::core::option::Option<::std::string::String>,
            pub corner: ::std::boxed::Box<Corner>
        }
    }

    crate::record! {
        /// A record that holds itself through `Vec` and through `Option<Box<…>>`.
        #[derive(::core::fmt::Debug, ::core::cmp::PartialEq)]
        pub struct Node {
            pub name: ::std::string::String,
            pub children: ::std::vec::Vec<Node>,
            pub link: ::core::option::Option<::std::boxed::Box<Self>> = "linkedTo",
        }
    }
}

/// Two records named alike in different modules: one definition name, two Rust types.
mod clashing {
    pub mod first {
        crate::record! {
            pub struct Options { pub size: u32 }
        }
    }

    pub mod second {
        crate::record! {
            pub struct Options { pub name: String }
        }
    }
}

/// Records whose encode fails: a map key over the limit, and two fields under one key (an
/// author's mistake the registry check refuses at startup).
mod encoding_errors {
    use std::collections::BTreeMap;

    crate::record! {
        pub struct Keys { pub values: BTreeMap<String, u32> }
    }

    crate::record! {
        pub struct Twice { pub first: u32 = "same", pub second: u32 = "same" }
    }
}

/// An object holding `members` in order. Keys are the test's own, so they may be anything.
fn object(members: Vec<(&str, Value)>) -> Value {
    let mut map = Map::with_capacity(members.len());
    for (key, value) in members {
        map.insert(key.to_owned(), value).unwrap();
    }
    Value::Object(map)
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn whole(number: u32) -> Value {
    Value::Number(Finite::new(f64::from(number)).unwrap())
}

/// The members of `value`, which must be an object, in order.
fn members(value: Value) -> Vec<(String, Value)> {
    let Value::Object(map) = value else {
        panic!("expected an object, found {:?}", value.kind());
    };
    map.into_iter().collect()
}

fn decode<T: Native>(value: Value) -> Result<T, DecodeError> {
    T::from_value(value, &mut Path::new())
}

fn options(encoding: Encoding) -> ReadOptions {
    ReadOptions {
        encoding,
        max_bytes: None,
        label: None,
        corner: Box::new(Corner::TopLeft),
    }
}

fn leaf(name: &str) -> Node {
    Node {
        name: name.to_owned(),
        children: Vec::new(),
        link: None,
    }
}

#[test]
fn a_record_describes_its_fields_in_order_under_their_keys() {
    let mut types = TypeSet::new();
    let described = ReadOptions::describe(&mut types);
    assert_eq!(
        described,
        Type::Ref {
            name: "ReadOptions"
        }
    );
    let definitions = types.definitions();
    let names: Vec<_> = definitions
        .iter()
        .map(|definition| definition.name)
        .collect();
    assert_eq!(names, ["ReadOptions", "Encoding", "Corner"]);
    assert_eq!(
        definitions[0].kind,
        DefinitionKind::Record {
            fields: vec![
                Field {
                    key: "encoding",
                    value_type: Type::Ref { name: "Encoding" },
                },
                Field {
                    key: "maxBytes",
                    value_type: Type::Optional {
                        of: Box::new(Type::Integer {
                            min: 0,
                            max: i64::from(u32::MAX)
                        })
                    },
                },
                Field {
                    key: "label",
                    value_type: Type::Optional {
                        of: Box::new(Type::String)
                    },
                },
                Field {
                    key: "corner",
                    value_type: Type::Ref { name: "Corner" },
                },
            ]
        }
    );
    assert_eq!(ReadOptions::describe(&mut types), described);
    assert_eq!(types.definitions().len(), 3);
    assert_eq!(types.clash(), None);
}

#[test]
fn a_string_enum_describes_its_texts_in_order() {
    let mut types = TypeSet::new();
    assert_eq!(Corner::describe(&mut types), Type::Ref { name: "Corner" });
    assert_eq!(types.definitions()[0].name, "Corner");
    assert_eq!(
        types.definitions()[0].kind,
        DefinitionKind::Enum {
            values: &["top-left", "bottom-right"]
        }
    );
    assert_eq!(
        Expected::of::<Encoding>(),
        Expected::OneOf(&["utf8", "latin1"])
    );
    assert_eq!(Expected::of::<ReadOptions>(), Expected::Object);
}

#[test]
fn a_recursive_record_describes_itself_as_a_ref() {
    let mut types = TypeSet::new();
    assert_eq!(Node::describe(&mut types), Type::Ref { name: "Node" });
    let node = Box::new(Type::Ref { name: "Node" });
    assert_eq!(types.definitions().len(), 1);
    assert_eq!(
        types.definitions()[0].kind,
        DefinitionKind::Record {
            fields: vec![
                Field {
                    key: "name",
                    value_type: Type::String,
                },
                Field {
                    key: "children",
                    value_type: Type::Array {
                        items: node.clone()
                    },
                },
                Field {
                    key: "linkedTo",
                    value_type: Type::Optional { of: node },
                },
            ]
        }
    );
}

#[test]
fn records_of_two_rust_types_with_one_name_are_a_clash() {
    let mut types = TypeSet::new();
    clashing::first::Options::describe(&mut types);
    clashing::second::Options::describe(&mut types);
    assert_eq!(types.clash(), Some("Options"));
    assert_eq!(types.definitions().len(), 1);
}

#[test]
fn a_record_decodes_renamed_present_null_and_absent_optional_fields() {
    let decoded: ReadOptions = decode(object(vec![
        ("corner", string("bottom-right")),
        ("maxBytes", whole(10)),
        ("label", Value::Null),
        ("encoding", string("latin1")),
    ]))
    .unwrap();
    assert_eq!(
        decoded,
        ReadOptions {
            encoding: Encoding::Latin1,
            max_bytes: Some(10),
            label: None,
            corner: Box::new(Corner::BottomRight),
        }
    );

    let decoded: ReadOptions = decode(object(vec![
        ("encoding", string("utf8")),
        ("corner", string("top-left")),
        ("label", string("notes")),
    ]))
    .unwrap();
    assert_eq!(
        decoded,
        ReadOptions {
            label: Some("notes".to_owned()),
            ..options(Encoding::Utf8)
        }
    );
}

#[test]
fn a_record_refuses_a_missing_required_field() {
    let error = ReadOptions::from_value(
        object(vec![("encoding", string("utf8"))]),
        &mut Path::argument(1, "options"),
    )
    .unwrap_err();
    assert_eq!(
        error.problem(),
        &DecodeProblem::MissingField { key: "corner" }
    );
    assert_eq!(error.to_string(), "argument 1 (options): missing corner");
}

#[test]
fn a_record_refuses_unknown_members_by_count_never_by_key() {
    let error = ReadOptions::from_value(
        object(vec![
            ("encoding", string("utf8")),
            ("corner", string("top-left")),
            ("SECRET_KEY", string("SECRET_VALUE")),
        ]),
        &mut Path::argument(1, "options"),
    )
    .unwrap_err();
    assert_eq!(
        error.problem(),
        &DecodeProblem::UnknownMembers {
            record: "ReadOptions",
            count: 1
        }
    );
    assert_eq!(
        error.to_string(),
        "argument 1 (options): has 1 member that is not a field of ReadOptions"
    );
    assert!(!format!("{error:?}").contains("SECRET"));
}

#[test]
fn a_renamed_field_is_unknown_under_its_rust_name() {
    let error = decode::<ReadOptions>(object(vec![
        ("encoding", string("utf8")),
        ("corner", string("top-left")),
        ("max_bytes", whole(10)),
    ]))
    .unwrap_err();
    assert_eq!(
        error.problem(),
        &DecodeProblem::UnknownMembers {
            record: "ReadOptions",
            count: 1
        }
    );
}

#[test]
fn a_record_reports_a_field_error_before_unknown_members() {
    let error = ReadOptions::from_value(
        object(vec![
            ("extra", Value::Null),
            ("encoding", string("utf8")),
            ("corner", string("top-left")),
            ("maxBytes", string("ten")),
        ]),
        &mut Path::argument(1, "options"),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "argument 1 (options).maxBytes: expected an integer from 0 to 4294967295, found a string"
    );
}

#[test]
fn a_record_refuses_a_value_that_is_not_an_object() {
    let error = decode::<ReadOptions>(string("utf8")).unwrap_err();
    assert_eq!(
        error.problem(),
        &DecodeProblem::Mismatch {
            expected: Expected::Object,
            found: Found::Kind(ValueKind::String)
        }
    );
}

#[test]
fn a_record_encodes_every_field_in_declaration_order_with_none_as_null() {
    let written = members(
        ReadOptions {
            max_bytes: Some(7),
            ..options(Encoding::Latin1)
        }
        .into_value()
        .unwrap(),
    );
    assert_eq!(
        written,
        [
            ("encoding".to_owned(), string("latin1")),
            ("maxBytes".to_owned(), whole(7)),
            ("label".to_owned(), Value::Null),
            ("corner".to_owned(), string("top-left")),
        ]
    );
}

#[test]
fn a_record_encode_error_names_the_field() {
    let mut values = BTreeMap::new();
    values.insert("k".repeat(MAX_KEY_BYTES + 1), 1);
    let error = encoding_errors::Keys { values }.into_value().unwrap_err();
    assert_eq!(
        error.problem(),
        EncodeProblem::KeyTooLong {
            bytes: MAX_KEY_BYTES + 1
        }
    );
    assert_eq!(
        error.to_string(),
        "value.values{member 0}: the key is 257 bytes; the limit is 256"
    );
}

#[test]
fn two_fields_under_one_key_do_not_encode() {
    let error = encoding_errors::Twice {
        first: 1,
        second: 2,
    }
    .into_value()
    .unwrap_err();
    assert_eq!(
        error.problem(),
        EncodeProblem::DuplicateField { key: "same" }
    );
}

#[test]
fn a_recursive_record_decodes_and_encodes_through_vec_and_box() {
    let value = object(vec![
        ("name", string("root")),
        (
            "children",
            Value::Array(vec![object(vec![
                ("name", string("child")),
                ("children", Value::Array(Vec::new())),
            ])]),
        ),
        (
            "linkedTo",
            object(vec![
                ("name", string("other")),
                ("children", Value::Array(Vec::new())),
                ("linkedTo", Value::Null),
            ]),
        ),
    ]);
    let decoded: Node = decode(value).unwrap();
    let expected = Node {
        name: "root".to_owned(),
        children: vec![leaf("child")],
        link: Some(Box::new(leaf("other"))),
    };
    assert_eq!(decoded, expected);

    let written = members(expected.into_value().unwrap());
    let keys: Vec<_> = written.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["name", "children", "linkedTo"]);
    let Some((_, Value::Array(children))) = written.get(1) else {
        panic!("children is an array");
    };
    assert_eq!(
        members(children[0].clone()),
        [
            ("name".to_owned(), string("child")),
            ("children".to_owned(), Value::Array(Vec::new())),
            ("linkedTo".to_owned(), Value::Null),
        ]
    );
}

#[test]
fn a_nested_record_error_names_the_whole_path_and_leaves_it_as_it_was() {
    let mut path = Path::argument(0, "tree");
    let value = object(vec![
        ("name", string("root")),
        (
            "children",
            Value::Array(vec![object(vec![
                ("name", string("child")),
                ("children", Value::Array(Vec::new())),
                ("linkedTo", object(vec![("name", Value::Bool(true))])),
            ])]),
        ),
    ]);
    let error = Node::from_value(value, &mut path).unwrap_err();
    assert_eq!(
        error.to_string(),
        "argument 0 (tree).children[0].linkedTo.name: expected a string, found a boolean"
    );
    assert_eq!(path, Path::argument(0, "tree"));
}

#[test]
fn a_string_enum_decodes_each_text_as_its_variant() {
    assert_eq!(decode::<Encoding>(string("utf8")), Ok(Encoding::Utf8));
    assert_eq!(decode::<Encoding>(string("latin1")), Ok(Encoding::Latin1));
    assert_eq!(decode::<Corner>(string("top-left")), Ok(Corner::TopLeft));
    assert_eq!(
        decode::<Corner>(string("bottom-right")),
        Ok(Corner::BottomRight)
    );
}

#[test]
fn a_string_enum_encodes_each_variant_as_its_text() {
    assert_eq!(Encoding::Utf8.into_value(), Ok(string("utf8")));
    assert_eq!(Encoding::Latin1.into_value(), Ok(string("latin1")));
    assert_eq!(Corner::TopLeft.into_value(), Ok(string("top-left")));
    assert_eq!(Corner::BottomRight.into_value(), Ok(string("bottom-right")));
}

#[test]
fn a_string_enum_refuses_another_text_without_showing_it() {
    for text in ["SECRET", "UTF8", "utf8 ", "", "Utf8"] {
        let error =
            Encoding::from_value(string(text), &mut Path::argument(0, "encoding")).unwrap_err();
        assert_eq!(
            error.problem(),
            &DecodeProblem::Mismatch {
                expected: Expected::OneOf(&["utf8", "latin1"]),
                found: Found::Kind(ValueKind::String)
            }
        );
        assert_eq!(
            error.to_string(),
            r#"argument 0 (encoding): expected one of "utf8", "latin1", found a string"#
        );
    }
    assert!(!format!("{:?}", decode::<Encoding>(string("SECRET"))).contains("SECRET"));
}

#[test]
fn a_string_enum_refuses_a_value_that_is_not_a_string() {
    for (value, kind) in [
        (Value::Null, ValueKind::Null),
        (whole(0), ValueKind::Number),
        (Value::Array(vec![string("utf8")]), ValueKind::Array),
    ] {
        assert_eq!(
            decode::<Encoding>(value).unwrap_err().problem(),
            &DecodeProblem::Mismatch {
                expected: Expected::OneOf(&["utf8", "latin1"]),
                found: Found::Kind(kind)
            }
        );
    }
}

#[test]
fn a_string_enum_field_error_is_under_the_field_key() {
    let error = decode::<ReadOptions>(object(vec![
        ("encoding", string("utf8")),
        ("corner", string("middle")),
    ]))
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        r#"value.corner: expected one of "top-left", "bottom-right", found a string"#
    );
}

#[test]
fn a_string_enum_derives_debug_copy_and_equality() {
    let encoding = Encoding::Latin1;
    let copied = encoding;
    assert_eq!(encoding, copied);
    assert_ne!(encoding, Encoding::Utf8);
    assert_eq!(format!("{copied:?}"), "Latin1");
}
