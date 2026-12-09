use crate::{
    Definition, DefinitionKind, EventType, Field, FunctionType, ModuleTypes, Parameter, Type,
    TypeSet,
};

/// Rust types standing for distinct records and enums; only their `TypeId`s matter.
struct First;
struct Second;
struct Third;

fn names(types: &TypeSet) -> Vec<&'static str> {
    types
        .definitions()
        .iter()
        .map(|definition| definition.name)
        .collect()
}

#[test]
fn an_empty_set_has_no_definitions_and_no_clash() {
    let types = TypeSet::new();
    assert!(types.definitions().is_empty());
    assert_eq!(types.clash(), None);
}

#[test]
fn a_record_is_a_ref_and_is_defined_once() {
    let mut types = TypeSet::new();
    let mut described = 0;
    for _ in 0..3 {
        let reference = types.record::<First>("First", |_| {
            described += 1;
            vec![Field {
                key: "count",
                value_type: Type::Number,
            }]
        });
        assert_eq!(reference, Type::Ref { name: "First" });
    }
    assert_eq!(described, 1);
    assert_eq!(
        types.definitions(),
        [Definition {
            name: "First",
            kind: DefinitionKind::Record {
                fields: vec![Field {
                    key: "count",
                    value_type: Type::Number
                }]
            }
        }]
    );
}

#[test]
fn a_record_is_registered_before_its_fields_so_it_may_contain_itself() {
    fn describe_first(types: &mut TypeSet) -> Type {
        types.record::<First>("First", |types| {
            vec![Field {
                key: "next",
                value_type: Type::Optional {
                    of: Box::new(describe_first(types)),
                },
            }]
        })
    }
    let mut types = TypeSet::new();
    assert_eq!(describe_first(&mut types), Type::Ref { name: "First" });
    assert_eq!(
        types.definitions()[0].kind,
        DefinitionKind::Record {
            fields: vec![Field {
                key: "next",
                value_type: Type::Optional {
                    of: Box::new(Type::Ref { name: "First" })
                }
            }]
        }
    );
}

#[test]
fn definitions_keep_the_order_they_were_first_described_in() {
    let mut types = TypeSet::new();
    types.record::<First>("First", |types| {
        vec![
            Field {
                key: "second",
                value_type: types.record::<Second>("Second", |_| Vec::new()),
            },
            Field {
                key: "third",
                value_type: types.enumeration::<Third>("Third", &["a", "b"]),
            },
        ]
    });
    types.enumeration::<Third>("Third", &["a", "b"]);
    assert_eq!(names(&types), ["First", "Second", "Third"]);
    assert_eq!(
        types.definitions()[2].kind,
        DefinitionKind::Enum {
            values: &["a", "b"]
        }
    );
}

#[test]
fn two_rust_types_under_one_name_are_a_clash_and_the_first_keeps_the_name() {
    let mut types = TypeSet::new();
    types.enumeration::<First>("Shared", &["first"]);
    let reference = types.record::<Second>("Shared", |_| {
        panic!("a clashing record is not described");
    });
    assert_eq!(reference, Type::Ref { name: "Shared" });
    assert_eq!(types.clash(), Some("Shared"));
    assert_eq!(names(&types), ["Shared"]);
    assert_eq!(
        types.definitions()[0].kind,
        DefinitionKind::Enum { values: &["first"] }
    );
}

#[test]
fn only_the_first_clash_is_kept() {
    let mut types = TypeSet::new();
    types.enumeration::<First>("A", &[]);
    types.enumeration::<First>("B", &[]);
    types.enumeration::<Second>("B", &[]);
    types.enumeration::<Second>("A", &[]);
    assert_eq!(types.clash(), Some("B"));
}

#[test]
fn one_rust_type_under_two_names_is_two_definitions_and_no_clash() {
    let mut types = TypeSet::new();
    types.enumeration::<First>("A", &["x"]);
    types.enumeration::<First>("B", &["x"]);
    assert_eq!(names(&types), ["A", "B"]);
    assert_eq!(types.clash(), None);
}

#[test]
fn nothing_is_validated_when_types_are_described() {
    let mut types = TypeSet::new();
    types.record::<First>("not a name", |_| {
        vec![
            Field {
                key: "same",
                value_type: Type::Null,
            },
            Field {
                key: "same",
                value_type: Type::Null,
            },
        ]
    });
    types.enumeration::<Second>("", &["x", "x", ""]);
    assert_eq!(names(&types), ["not a name", ""]);
    assert_eq!(types.clash(), None);
}

#[test]
fn module_types_hold_what_they_were_built_from() {
    let mut types = TypeSet::new();
    let options = types.record::<First>("Options", |_| Vec::new());
    types.enumeration::<Second>("Options", &[]);
    let functions = vec![FunctionType {
        name: "read",
        parameters: vec![
            Parameter {
                name: "path",
                value_type: Type::String,
            },
            Parameter {
                name: "options",
                value_type: Type::Optional {
                    of: Box::new(options),
                },
            },
        ],
        result: Type::Bytes,
    }];
    let events = vec![EventType {
        name: "changed",
        payload: Type::Array {
            items: Box::new(Type::String),
        },
    }];
    let module = ModuleTypes::new(functions.clone(), events.clone(), types);
    assert_eq!(module.functions(), functions);
    assert_eq!(module.events(), events);
    assert_eq!(
        module.definitions(),
        [Definition {
            name: "Options",
            kind: DefinitionKind::Record { fields: Vec::new() }
        }]
    );
    assert_eq!(module.clash(), Some("Options"));
}

#[test]
fn module_types_of_an_empty_set_have_no_clash() {
    let module = ModuleTypes::new(Vec::new(), Vec::new(), TypeSet::new());
    assert!(module.functions().is_empty());
    assert!(module.events().is_empty());
    assert!(module.definitions().is_empty());
    assert_eq!(module.clash(), None);
}
