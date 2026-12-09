use std::collections::BTreeMap;
use std::fmt::Debug;

use crate::{
    Bytes, DecodeError, DecodeProblem, DefinitionKind, EncodeError, EncodeProblem, Expected, Field,
    Finite, Found, MAX_KEY_BYTES, MAX_SAFE_INTEGER, Map, Native, Path, RecordDecoder,
    RecordEncoder, Type, TypeSet, Value, ValueKind, decode_enum_text,
};

/// A string enum written by hand, the way `string_enum!` is to expand: only public items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Latin1,
}

impl Encoding {
    const TEXTS: &'static [&'static str] = &["utf8", "latin1"];
}

impl Native for Encoding {
    fn describe(types: &mut TypeSet) -> Type {
        types.enumeration::<Self>("Encoding", Self::TEXTS)
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match decode_enum_text(&value, Self::TEXTS, path)? {
            "utf8" => Ok(Self::Utf8),
            "latin1" => Ok(Self::Latin1),
            _ => unreachable!("decode_enum_text returns one of TEXTS"),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::String(
            match self {
                Self::Utf8 => "utf8",
                Self::Latin1 => "latin1",
            }
            .to_owned(),
        ))
    }
}

/// A record written by hand, the way `record!` is to expand: a renamed field, optional
/// fields and a reference to itself.
#[derive(Debug, Clone, PartialEq)]
struct ReadOptions {
    encoding: Encoding,
    max_bytes: Option<u32>,
    ratio: Option<f64>,
    next: Option<Box<ReadOptions>>,
}

impl Native for ReadOptions {
    fn describe(types: &mut TypeSet) -> Type {
        types.record::<Self>("ReadOptions", |types| {
            vec![
                Field {
                    key: "encoding",
                    value_type: Encoding::describe(types),
                },
                Field {
                    key: "maxBytes",
                    value_type: Option::<u32>::describe(types),
                },
                Field {
                    key: "ratio",
                    value_type: Option::<f64>::describe(types),
                },
                Field {
                    key: "next",
                    value_type: Option::<Box<Self>>::describe(types),
                },
            ]
        })
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        let mut fields = RecordDecoder::new(value, "ReadOptions", path)?;
        let decoded = Self {
            encoding: fields.field("encoding")?,
            max_bytes: fields.field("maxBytes")?,
            ratio: fields.field("ratio")?,
            next: fields.field("next")?,
        };
        fields.finish()?;
        Ok(decoded)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        let mut record = RecordEncoder::new(4);
        record.field("encoding", self.encoding)?;
        record.field("maxBytes", self.max_bytes)?;
        record.field("ratio", self.ratio)?;
        record.field("next", self.next)?;
        Ok(record.finish())
    }
}

/// An object holding `members` in order. Keys are the test's own, so they may be anything.
fn members(members: Vec<(&str, Value)>) -> Value {
    let mut map = Map::with_capacity(members.len());
    for (key, value) in members {
        map.insert(key.to_owned(), value).unwrap();
    }
    Value::Object(map)
}

/// `number` as a value; ±2^53, one past the safe range, is exact in an f64 as well.
fn whole(number: i64) -> Value {
    match number {
        9_007_199_254_740_992 => real(9_007_199_254_740_992.0),
        -9_007_199_254_740_992 => real(-9_007_199_254_740_992.0),
        _ => Value::Number(Finite::from_safe_integer(number).unwrap()),
    }
}

fn real(number: f64) -> Value {
    Value::Number(Finite::new(number).unwrap())
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn decode<T: Native>(value: Value) -> Result<T, DecodeError> {
    T::from_value(value, &mut Path::new())
}

/// The message decoding `value` as `T` fails with, at `path`.
fn refusal<T: Native + Debug>(value: Value, mut path: Path) -> String {
    T::from_value(value, &mut path).unwrap_err().to_string()
}

fn describe<T: Native>() -> Type {
    T::describe(&mut TypeSet::new())
}

fn mismatch(expected: Expected, found: Found) -> DecodeProblem {
    DecodeProblem::Mismatch { expected, found }
}

fn options(encoding: &str) -> Vec<(&'static str, Value)> {
    vec![("encoding", string(encoding))]
}

#[test]
fn unit_is_null_only() {
    assert_eq!(describe::<()>(), Type::Null);
    assert_eq!(decode::<()>(Value::Null), Ok(()));
    assert_eq!(
        refusal::<()>(Value::Bool(false), Path::new()),
        "value: expected null, found a boolean"
    );
    assert_eq!(().into_value(), Ok(Value::Null));
}

#[test]
fn bool_reads_and_writes_booleans() {
    assert_eq!(describe::<bool>(), Type::Boolean);
    assert_eq!(decode::<bool>(Value::Bool(true)), Ok(true));
    assert_eq!(
        refusal::<bool>(Value::Null, Path::argument(0, "flag")),
        "argument 0 (flag): expected a boolean, found null"
    );
    assert_eq!(false.into_value(), Ok(Value::Bool(false)));
}

#[test]
fn a_string_moves_without_a_copy() {
    assert_eq!(describe::<String>(), Type::String);
    let text = "x".repeat(1000);
    let buffer = text.as_ptr();
    let decoded: String = decode(Value::String(text)).unwrap();
    assert_eq!(decoded.as_ptr(), buffer);
    let Value::String(encoded) = decoded.into_value().unwrap() else {
        panic!("a string encodes as a string");
    };
    assert_eq!(encoded.as_ptr(), buffer);
    assert_eq!(
        refusal::<String>(Value::Null, Path::argument(0, "name")),
        "argument 0 (name): expected a string, found null"
    );
}

#[test]
fn bytes_move_without_a_copy_and_refuse_an_array() {
    assert_eq!(describe::<Bytes>(), Type::Bytes);
    let raw = vec![1_u8, 2, 3];
    let buffer = raw.as_ptr();
    let decoded: Bytes = decode(Value::Bytes(raw)).unwrap();
    assert_eq!(decoded.0.as_ptr(), buffer);
    assert_eq!(
        decoded.clone().into_value(),
        Ok(Value::Bytes(vec![1, 2, 3]))
    );
    assert_eq!(Vec::from(decoded.clone()), vec![1, 2, 3]);
    assert_eq!(Bytes::from(vec![1, 2, 3]), decoded);
    assert_eq!(
        refusal::<Bytes>(Value::Array(vec![whole(1)]), Path::argument(0, "data")),
        "argument 0 (data): expected bytes, found an array"
    );
}

#[test]
fn a_vec_of_u8_is_an_array_of_integers_not_bytes() {
    assert_eq!(
        describe::<Vec<u8>>(),
        Type::Array {
            items: Box::new(Type::Integer { min: 0, max: 255 })
        }
    );
    assert_eq!(
        decode::<Vec<u8>>(Value::Array(vec![whole(0), whole(255)])),
        Ok(vec![0, 255])
    );
    assert_eq!(
        refusal::<Vec<u8>>(Value::Bytes(vec![1]), Path::argument(0, "data")),
        "argument 0 (data): expected an array, found bytes"
    );
    assert_eq!(vec![7_u8].into_value(), Ok(Value::Array(vec![whole(7)])));
}

#[test]
fn f64_reads_any_finite_number_and_keeps_negative_zero() {
    assert_eq!(describe::<f64>(), Type::Number);
    assert_eq!(describe::<Finite>(), Type::Number);
    assert_eq!(decode::<f64>(real(2.5)), Ok(2.5));
    let negative_zero: f64 = decode(real(-0.0)).unwrap();
    assert_eq!(negative_zero.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(
        refusal::<f64>(string("1"), Path::argument(0, "ratio")),
        "argument 0 (ratio): expected a number, found a string"
    );
    assert_eq!(decode::<Finite>(real(1.5)), Ok(Finite::new(1.5).unwrap()));
    assert_eq!(
        refusal::<Finite>(Value::Null, Path::new()),
        "value: expected a number, found null"
    );
    assert_eq!(Finite::new(3.0).unwrap().into_value(), Ok(real(3.0)));
    let Value::Number(encoded) = (-0.0_f64).into_value().unwrap() else {
        panic!("a number encodes as a number");
    };
    assert_eq!(encoded.get().to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn f64_refuses_to_encode_nan_and_both_infinities() {
    for refused in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = refused.into_value().unwrap_err();
        assert_eq!(error.problem(), EncodeProblem::NotFinite);
        assert_eq!(error.path(), Path::new());
        assert_eq!(error.to_string(), "value: the number is NaN or infinite");
    }
}

#[test]
fn max_safe_integer_is_javascripts() {
    assert_eq!(MAX_SAFE_INTEGER, (1_i64 << 53) - 1);
}

/// `T`'s declared range, and that it decodes at both ends and refuses one past each.
fn integer_bounds<T>(min: i64, max: i64)
where
    T: Native + Debug + PartialEq + TryFrom<i64>,
    <T as TryFrom<i64>>::Error: Debug,
{
    assert_eq!(describe::<T>(), Type::Integer { min, max });
    let expected = Expected::Integer { min, max };
    for bound in [min, max] {
        assert_eq!(decode::<T>(whole(bound)), Ok(T::try_from(bound).unwrap()));
    }
    for past in [min - 1, max + 1] {
        assert_eq!(
            decode::<T>(whole(past)).unwrap_err().problem(),
            &mismatch(expected, Found::OutOfRange),
            "{past}"
        );
    }
    assert_eq!(
        decode::<T>(real(0.5)).unwrap_err().problem(),
        &mismatch(expected, Found::Fraction)
    );
    assert_eq!(
        decode::<T>(string("1")).unwrap_err().problem(),
        &mismatch(expected, Found::Kind(ValueKind::String))
    );
    assert_eq!(
        decode::<T>(real(1e300)).unwrap_err().problem(),
        &mismatch(expected, Found::OutOfRange)
    );
    assert_eq!(decode::<T>(real(-0.0)), Ok(T::try_from(0).unwrap()));
}

#[test]
fn each_integer_type_decodes_its_range_and_refuses_one_past_it() {
    integer_bounds::<u8>(0, 255);
    integer_bounds::<u16>(0, 65_535);
    integer_bounds::<u32>(0, 4_294_967_295);
    integer_bounds::<u64>(0, MAX_SAFE_INTEGER);
    integer_bounds::<i8>(-128, 127);
    integer_bounds::<i16>(-32_768, 32_767);
    integer_bounds::<i32>(-2_147_483_648, 2_147_483_647);
    integer_bounds::<i64>(-MAX_SAFE_INTEGER, MAX_SAFE_INTEGER);
}

#[cfg(target_pointer_width = "64")]
#[test]
fn pointer_sized_integers_are_clamped_to_the_safe_range() {
    integer_bounds::<usize>(0, MAX_SAFE_INTEGER);
    integer_bounds::<isize>(-MAX_SAFE_INTEGER, MAX_SAFE_INTEGER);
}

#[test]
fn integer_refusals_name_the_range_and_never_the_number() {
    assert_eq!(
        refusal::<u32>(real(2.5), Path::argument(0, "count")),
        "argument 0 (count): expected an integer from 0 to 4294967295, found a number with a fraction"
    );
    assert_eq!(
        refusal::<u32>(whole(-1), Path::argument(0, "count")),
        "argument 0 (count): expected an integer from 0 to 4294967295, found a number outside that range"
    );
    assert_eq!(
        refusal::<u32>(whole(1 << 32), Path::argument(0, "count")),
        "argument 0 (count): expected an integer from 0 to 4294967295, found a number outside that range"
    );
    assert_eq!(
        refusal::<i64>(real(9_007_199_254_740_992.0), Path::argument(0, "id")),
        "argument 0 (id): expected an integer from -9007199254740991 to 9007199254740991, found a number outside that range"
    );
    assert_eq!(
        refusal::<i64>(real(-9_007_199_254_740_992.0), Path::argument(0, "id")),
        "argument 0 (id): expected an integer from -9007199254740991 to 9007199254740991, found a number outside that range"
    );
}

#[test]
fn integers_encode_exactly_within_the_safe_range() {
    assert_eq!(255_u8.into_value(), Ok(whole(255)));
    assert_eq!((-128_i8).into_value(), Ok(whole(-128)));
    assert_eq!(u16::MAX.into_value(), Ok(whole(65_535)));
    assert_eq!(i16::MIN.into_value(), Ok(whole(-32_768)));
    assert_eq!(u32::MAX.into_value(), Ok(whole(4_294_967_295)));
    assert_eq!(i32::MIN.into_value(), Ok(whole(-2_147_483_648)));
    assert_eq!(
        9_007_199_254_740_991_u64.into_value(),
        Ok(whole(MAX_SAFE_INTEGER))
    );
    assert_eq!(
        (-MAX_SAFE_INTEGER).into_value(),
        Ok(whole(-MAX_SAFE_INTEGER))
    );
    assert_eq!(
        isize::try_from(MAX_SAFE_INTEGER).unwrap().into_value(),
        Ok(whole(MAX_SAFE_INTEGER))
    );
    assert_eq!(7_usize.into_value(), Ok(whole(7)));
}

#[test]
fn integers_outside_the_safe_range_do_not_encode() {
    let unsafe_results = [
        9_007_199_254_740_992_u64.into_value(),
        u64::MAX.into_value(),
        (MAX_SAFE_INTEGER + 1).into_value(),
        (-MAX_SAFE_INTEGER - 1).into_value(),
        i64::MIN.into_value(),
        usize::MAX.into_value(),
    ];
    for result in unsafe_results {
        let error = result.unwrap_err();
        assert_eq!(error.problem(), EncodeProblem::UnsafeInteger);
        assert_eq!(
            error.to_string(),
            "value: the integer is outside -9007199254740991 to 9007199254740991"
        );
    }
}

#[test]
fn a_vec_decodes_each_element_and_its_path_names_the_index() {
    assert_eq!(
        describe::<Vec<String>>(),
        Type::Array {
            items: Box::new(Type::String)
        }
    );
    let first = "a".repeat(100);
    let buffer = first.as_ptr();
    let decoded: Vec<String> =
        decode(Value::Array(vec![Value::String(first), string("b")])).unwrap();
    assert_eq!(decoded, ["a".repeat(100), "b".to_owned()]);
    assert_eq!(decoded[0].as_ptr(), buffer);
    assert_eq!(
        refusal::<Vec<String>>(
            Value::Array(vec![string("a"), string("b"), whole(3)]),
            Path::argument(0, "names")
        ),
        "argument 0 (names)[2]: expected a string, found a number"
    );
    assert_eq!(
        refusal::<Vec<String>>(string("a"), Path::argument(0, "names")),
        "argument 0 (names): expected an array, found a string"
    );
    assert_eq!(
        decode::<Vec<String>>(Value::Array(Vec::new())),
        Ok(Vec::new())
    );
}

#[test]
fn a_vec_encode_error_names_the_index() {
    let error = vec![1.0, 2.0, f64::NAN].into_value().unwrap_err();
    assert_eq!(error.to_string(), "value[2]: the number is NaN or infinite");
    assert_eq!(
        vec![vec![1.0], vec![f64::INFINITY]]
            .into_value()
            .unwrap_err()
            .to_string(),
        "value[1][0]: the number is NaN or infinite"
    );
}

#[test]
fn option_is_null_or_the_value_and_may_be_absent() {
    assert_eq!(
        describe::<Option<String>>(),
        Type::Optional {
            of: Box::new(Type::String)
        }
    );
    assert_eq!(decode::<Option<String>>(Value::Null), Ok(None));
    assert_eq!(
        decode::<Option<String>>(string("a")),
        Ok(Some("a".to_owned()))
    );
    assert_eq!(
        refusal::<Option<String>>(whole(1), Path::argument(0, "label")),
        "argument 0 (label): expected a string, found a number"
    );
    assert_eq!(Option::<String>::absent(), Some(None));
    assert_eq!(None::<String>.into_value(), Ok(Value::Null));
    assert_eq!(Some(true).into_value(), Ok(Value::Bool(true)));
    assert_eq!(
        Some(f64::NAN).into_value().unwrap_err().problem(),
        EncodeProblem::NotFinite
    );
}

#[test]
fn only_option_may_be_absent() {
    assert_eq!(<()>::absent(), None);
    assert_eq!(bool::absent(), None);
    assert_eq!(String::absent(), None);
    assert_eq!(u32::absent(), None);
    assert_eq!(Vec::<u8>::absent(), None);
    assert_eq!(Value::absent(), None);
    assert_eq!(ReadOptions::absent(), None);
    assert_eq!(Box::<String>::absent(), None);
    assert_eq!(Box::<Option<String>>::absent(), Some(Box::new(None)));
}

#[test]
fn a_box_is_what_it_holds() {
    assert_eq!(describe::<Box<String>>(), Type::String);
    assert_eq!(decode::<Box<u8>>(whole(3)), Ok(Box::new(3)));
    assert_eq!(
        refusal::<Box<u8>>(Value::Null, Path::new()),
        "value: expected an integer from 0 to 255, found null"
    );
    assert_eq!(Box::new(3_u8).into_value(), Ok(whole(3)));
}

#[test]
fn a_btreemap_decodes_each_member_and_names_it_by_position_only() {
    assert_eq!(
        describe::<BTreeMap<String, u8>>(),
        Type::Map {
            values: Box::new(Type::Integer { min: 0, max: 255 })
        }
    );
    let decoded: BTreeMap<String, u8> =
        decode(members(vec![("b", whole(2)), ("a", whole(1))])).unwrap();
    assert_eq!(
        decoded.into_iter().collect::<Vec<_>>(),
        [("a".to_owned(), 1), ("b".to_owned(), 2)]
    );
    let error = BTreeMap::<String, u8>::from_value(
        members(vec![
            ("SECRET_A", whole(1)),
            ("SECRET_B", string("SECRET_VALUE")),
        ]),
        &mut Path::argument(0, "headers"),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "argument 0 (headers){member 1}: expected an integer from 0 to 255, found a string"
    );
    let debug = format!("{error:?}");
    for shown in [error.to_string(), debug] {
        assert!(!shown.contains("SECRET"), "{shown}");
    }
    assert_eq!(
        refusal::<BTreeMap<String, u8>>(Value::Array(Vec::new()), Path::new()),
        "value: expected an object, found an array"
    );
}

#[test]
fn a_btreemap_encodes_in_key_order_and_refuses_a_long_key_by_position() {
    let map = BTreeMap::from([("b".to_owned(), 2_u8), ("a".to_owned(), 1)]);
    assert_eq!(
        map.into_value(),
        Ok(members(vec![("a", whole(1)), ("b", whole(2))]))
    );
    let at_limit = BTreeMap::from([("k".repeat(MAX_KEY_BYTES), true)]);
    assert!(at_limit.into_value().is_ok());
    let long = BTreeMap::from([
        ("a".to_owned(), true),
        ("k".repeat(MAX_KEY_BYTES + 1), true),
    ]);
    let error = long.into_value().unwrap_err();
    assert_eq!(
        error.problem(),
        EncodeProblem::KeyTooLong {
            bytes: MAX_KEY_BYTES + 1
        }
    );
    assert_eq!(
        error.to_string(),
        "value{member 1}: the key is 257 bytes; the limit is 256"
    );
    let nested = BTreeMap::from([("SECRET".to_owned(), vec![1.0, f64::NAN])]);
    let error = nested.into_value().unwrap_err();
    assert_eq!(
        error.to_string(),
        "value{member 0}[1]: the number is NaN or infinite"
    );
    assert!(!format!("{error:?}").contains("SECRET"));
}

#[test]
fn value_is_any_and_passes_through() {
    assert_eq!(describe::<Value>(), Type::Any);
    let value = members(vec![("a", Value::Bytes(vec![1]))]);
    assert_eq!(decode::<Value>(value.clone()), Ok(value.clone()));
    assert_eq!(value.clone().into_value(), Ok(value));
}

#[test]
fn a_record_describes_itself_once_and_refers_to_itself() {
    let mut types = TypeSet::new();
    let described = ReadOptions::describe(&mut types);
    assert_eq!(
        described,
        Type::Ref {
            name: "ReadOptions"
        }
    );
    assert_eq!(ReadOptions::describe(&mut types), described);
    let definitions = types.definitions();
    assert_eq!(
        definitions
            .iter()
            .map(|definition| definition.name)
            .collect::<Vec<_>>(),
        ["ReadOptions", "Encoding"]
    );
    let DefinitionKind::Record { fields } = &definitions[0].kind else {
        panic!("ReadOptions is a record");
    };
    assert_eq!(
        fields,
        &[
            Field {
                key: "encoding",
                value_type: Type::Ref { name: "Encoding" }
            },
            Field {
                key: "maxBytes",
                value_type: Type::Optional {
                    of: Box::new(Type::Integer {
                        min: 0,
                        max: 4_294_967_295
                    })
                }
            },
            Field {
                key: "ratio",
                value_type: Type::Optional {
                    of: Box::new(Type::Number)
                }
            },
            Field {
                key: "next",
                value_type: Type::Optional {
                    of: Box::new(Type::Ref {
                        name: "ReadOptions"
                    })
                }
            },
        ]
    );
    assert_eq!(
        definitions[1].kind,
        DefinitionKind::Enum {
            values: &["utf8", "latin1"]
        }
    );
    assert_eq!(types.clash(), None);
}

#[test]
fn a_record_decodes_renamed_absent_null_and_nested_fields() {
    let decoded: ReadOptions = decode(members(vec![
        ("maxBytes", whole(10)),
        ("encoding", string("latin1")),
        ("ratio", Value::Null),
        ("next", members(options("utf8"))),
    ]))
    .unwrap();
    assert_eq!(
        decoded,
        ReadOptions {
            encoding: Encoding::Latin1,
            max_bytes: Some(10),
            ratio: None,
            next: Some(Box::new(ReadOptions {
                encoding: Encoding::Utf8,
                max_bytes: None,
                ratio: None,
                next: None,
            })),
        }
    );
}

#[test]
fn a_record_refuses_a_missing_required_field() {
    let mut path = Path::argument(1, "options");
    let error =
        ReadOptions::from_value(members(vec![("maxBytes", whole(1))]), &mut path).unwrap_err();
    assert_eq!(
        error.problem(),
        &DecodeProblem::MissingField { key: "encoding" }
    );
    assert_eq!(error.to_string(), "argument 1 (options): missing encoding");
    assert_eq!(path, Path::argument(1, "options"));
}

#[test]
fn a_record_refuses_unknown_members_by_count_never_by_key() {
    let mut one = options("utf8");
    one.push(("SECRET_KEY", string("SECRET_VALUE")));
    let error =
        ReadOptions::from_value(members(one), &mut Path::argument(1, "options")).unwrap_err();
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

    let mut two = options("utf8");
    two.extend([("SECRET_A", Value::Null), ("SECRET_B", Value::Null)]);
    assert_eq!(
        refusal::<ReadOptions>(members(two), Path::argument(1, "options")),
        "argument 1 (options): has 2 members that are not fields of ReadOptions"
    );
}

#[test]
fn a_field_error_comes_before_unknown_members() {
    let value = members(vec![
        ("extra", Value::Null),
        ("encoding", string("utf8")),
        ("maxBytes", string("ten")),
    ]);
    assert_eq!(
        refusal::<ReadOptions>(value, Path::argument(1, "options")),
        "argument 1 (options).maxBytes: expected an integer from 0 to 4294967295, found a string"
    );
}

#[test]
fn a_record_field_error_names_the_field_and_the_path_is_restored() {
    let mut path = Path::argument(1, "options");
    let value = members(vec![
        ("encoding", string("utf8")),
        ("next", members(vec![("encoding", string("SECRET_TEXT"))])),
    ]);
    let error = ReadOptions::from_value(value, &mut path).unwrap_err();
    assert_eq!(
        error.to_string(),
        r#"argument 1 (options).next.encoding: expected one of "utf8", "latin1", found a string"#
    );
    assert!(!format!("{error:?}").contains("SECRET"));
    assert_eq!(path, Path::argument(1, "options"));
}

#[test]
fn a_record_refuses_anything_but_an_object() {
    assert_eq!(
        refusal::<ReadOptions>(Value::Array(Vec::new()), Path::argument(1, "options")),
        "argument 1 (options): expected an object, found an array"
    );
    assert_eq!(
        refusal::<ReadOptions>(Value::Null, Path::argument(1, "options")),
        "argument 1 (options): expected an object, found null"
    );
}

#[test]
fn an_enum_refuses_another_string_and_another_kind() {
    assert_eq!(decode::<Encoding>(string("utf8")), Ok(Encoding::Utf8));
    assert_eq!(
        refusal::<Encoding>(string("UTF8"), Path::argument(0, "encoding")),
        r#"argument 0 (encoding): expected one of "utf8", "latin1", found a string"#
    );
    assert_eq!(
        refusal::<Encoding>(whole(0), Path::argument(0, "encoding")),
        r#"argument 0 (encoding): expected one of "utf8", "latin1", found a number"#
    );
    assert_eq!(
        decode_enum_text(&string("a"), &[], &Path::new())
            .unwrap_err()
            .to_string(),
        "value: expected one of no texts, found a string"
    );
}

#[test]
fn a_record_encodes_every_field_in_declaration_order_with_null_for_none() {
    let encoded = ReadOptions {
        encoding: Encoding::Latin1,
        max_bytes: None,
        ratio: Some(0.5),
        next: None,
    }
    .into_value()
    .unwrap();
    assert_eq!(
        encoded,
        members(vec![
            ("encoding", string("latin1")),
            ("maxBytes", Value::Null),
            ("ratio", real(0.5)),
            ("next", Value::Null),
        ])
    );
}

#[test]
fn a_record_encode_error_names_the_field_path() {
    let error = ReadOptions {
        encoding: Encoding::Utf8,
        max_bytes: None,
        ratio: None,
        next: Some(Box::new(ReadOptions {
            encoding: Encoding::Utf8,
            max_bytes: None,
            ratio: Some(f64::NAN),
            next: None,
        })),
    }
    .into_value()
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "value.next.ratio: the number is NaN or infinite"
    );
    assert_eq!(error.problem(), EncodeProblem::NotFinite);
}

#[test]
fn a_record_encoder_refuses_a_long_or_repeated_key() {
    let long: &'static str = Box::leak("k".repeat(MAX_KEY_BYTES + 1).into_boxed_str());
    let mut record = RecordEncoder::new(1);
    let error = record.field(long, true).unwrap_err();
    assert_eq!(
        error.problem(),
        EncodeProblem::KeyTooLong {
            bytes: MAX_KEY_BYTES + 1
        }
    );
    assert_eq!(
        error.to_string(),
        format!("value.{long}: the key is 257 bytes; the limit is 256")
    );

    let mut record = RecordEncoder::default();
    record.field("a", 1_u8).unwrap();
    let error = record.field("a", 2_u8).unwrap_err();
    assert_eq!(error.problem(), EncodeProblem::DuplicateField { key: "a" });
    assert_eq!(
        error.to_string(),
        r#"value: the record has two fields keyed "a""#
    );
    assert_eq!(record.finish(), members(vec![("a", whole(1))]));
}

#[test]
fn paths_format_every_kind_of_step() {
    assert_eq!(Path::new().to_string(), "value");
    assert_eq!(Path::argument(3, "name").to_string(), "argument 3 (name)");
    let value = Value::Array(vec![
        Value::Null,
        members(vec![(
            "SECRET",
            Value::Array(vec![members(vec![
                ("encoding", string("utf8")),
                ("maxBytes", real(0.5)),
            ])]),
        )]),
    ]);
    let error = Vec::<Option<BTreeMap<String, Vec<ReadOptions>>>>::from_value(
        value,
        &mut Path::argument(2, "batches"),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "argument 2 (batches)[1]{member 0}[0].maxBytes: expected an integer from 0 to 4294967295, found a number with a fraction"
    );
    assert_eq!(
        error.path().to_string(),
        "argument 2 (batches)[1]{member 0}[0].maxBytes"
    );
    let error = refusal::<Vec<ReadOptions>>(
        Value::Array(vec![members(vec![("maxBytes", whole(1))])]),
        Path::new(),
    );
    assert_eq!(error, "value[0]: missing encoding");
}

#[test]
fn decode_error_constructors_keep_the_path_as_it_was() {
    let mut path = Path::argument(0, "a");
    let error = DecodeError::new(&path, DecodeProblem::MissingField { key: "b" });
    path = Path::new();
    assert_eq!(error.path(), &Path::argument(0, "a"));
    assert_eq!(
        DecodeError::mismatch(&path, Expected::Bytes, &Value::Bool(true)).problem(),
        &mismatch(Expected::Bytes, Found::Kind(ValueKind::Bool))
    );
}

/// A ref to a definition its describe never registers, which only a hand-written impl can
/// make.
struct Dangling;

impl Native for Dangling {
    fn describe(_: &mut TypeSet) -> Type {
        Type::Ref { name: "Nowhere" }
    }

    fn from_value(_: Value, _: &mut Path) -> Result<Self, DecodeError> {
        Ok(Self)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::Null)
    }
}

#[test]
fn expected_of_a_type_is_what_its_decoder_names() {
    assert_eq!(Expected::of::<()>(), Expected::Null);
    assert_eq!(Expected::of::<bool>(), Expected::Boolean);
    assert_eq!(Expected::of::<f64>(), Expected::Number);
    assert_eq!(Expected::of::<u8>(), Expected::Integer { min: 0, max: 255 });
    assert_eq!(Expected::of::<String>(), Expected::String);
    assert_eq!(Expected::of::<Bytes>(), Expected::Bytes);
    assert_eq!(Expected::of::<Vec<u8>>(), Expected::Array);
    assert_eq!(Expected::of::<Option<String>>(), Expected::String);
    assert_eq!(Expected::of::<BTreeMap<String, u8>>(), Expected::Object);
    assert_eq!(Expected::of::<ReadOptions>(), Expected::Object);
    assert_eq!(
        Expected::of::<Box<Encoding>>(),
        Expected::OneOf(Encoding::TEXTS)
    );
    assert_eq!(Expected::of::<Value>(), Expected::Any);
    assert_eq!(Expected::of::<Dangling>(), Expected::Any);
    for (expected, phrase) in [
        (Expected::Null, "null"),
        (Expected::Boolean, "a boolean"),
        (Expected::Number, "a number"),
        (
            Expected::Integer { min: -1, max: 1 },
            "an integer from -1 to 1",
        ),
        (Expected::String, "a string"),
        (Expected::Bytes, "bytes"),
        (Expected::Array, "an array"),
        (Expected::Object, "an object"),
        (Expected::OneOf(&["a"]), r#"one of "a""#),
        (
            Expected::OneOf(&["top-left", "é"]),
            r#"one of "top-left", "é""#,
        ),
        (Expected::OneOf(&[]), "one of no texts"),
        (Expected::Any, "any value"),
    ] {
        assert_eq!(expected.to_string(), phrase);
    }
}

#[test]
fn found_names_a_kind_or_a_number_problem() {
    assert_eq!(Found::Kind(ValueKind::Object).to_string(), "an object");
    assert_eq!(Found::Fraction.to_string(), "a number with a fraction");
    assert_eq!(Found::OutOfRange.to_string(), "a number outside that range");
}

#[test]
fn encode_error_new_has_an_empty_path() {
    let error = EncodeError::new(EncodeProblem::UnsafeInteger);
    assert_eq!(error.path(), Path::new());
    assert_eq!(error.problem(), EncodeProblem::UnsafeInteger);
}
