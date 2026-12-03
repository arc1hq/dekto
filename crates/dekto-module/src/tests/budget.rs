use super::{nested, object, text};
use crate::{
    Arguments, Budget, BudgetKind, LimitError, MAX_CALL_BYTES, MAX_EVENT_BYTES, MAX_KEY_BYTES,
    MAX_RESULT_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_ENTRIES, Value,
};

const KINDS: [BudgetKind; 3] = [BudgetKind::Call, BudgetKind::Result, BudgetKind::Event];

#[test]
fn each_kind_has_its_byte_limit() {
    assert_eq!(Budget::call().kind(), BudgetKind::Call);
    assert_eq!(Budget::result().kind(), BudgetKind::Result);
    assert_eq!(Budget::event().kind(), BudgetKind::Event);
    assert_eq!(BudgetKind::Call.byte_limit(), MAX_CALL_BYTES);
    assert_eq!(BudgetKind::Result.byte_limit(), MAX_RESULT_BYTES);
    assert_eq!(BudgetKind::Event.byte_limit(), MAX_EVENT_BYTES);
}

#[test]
fn a_scalar_is_depth_zero_and_an_empty_array_depth_one() {
    let mut budget = Budget::call();
    budget.enter().unwrap();
    Value::Null.check(&mut budget).unwrap();
    assert_eq!(budget.depth(), 1);
    // One level below the cap, `[]` still fits and `[[null]]` does not.
    let mut budget = Budget::call();
    for _ in 1..MAX_VALUE_DEPTH {
        budget.enter().unwrap();
    }
    Value::Array(Vec::new()).check(&mut budget).unwrap();
    assert_eq!(budget.depth(), MAX_VALUE_DEPTH - 1);
    assert_eq!(
        nested(2).check(&mut budget),
        Err(LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        })
    );
}

#[test]
fn depth_at_the_limit_and_one_past_for_every_kind() {
    for kind in KINDS {
        let mut budget = Budget::new(kind);
        nested(MAX_VALUE_DEPTH).check(&mut budget).unwrap();
        assert_eq!(budget.depth(), 0, "{kind}");
        assert_eq!(
            nested(MAX_VALUE_DEPTH + 1).check(&mut Budget::new(kind)),
            Err(LimitError::TooDeep {
                limit: MAX_VALUE_DEPTH
            }),
            "{kind}"
        );
    }
}

#[test]
fn objects_nest_like_arrays() {
    let deepest = (0..MAX_VALUE_DEPTH).fold(Value::Null, |inner, _| object(&[("k", inner)]));
    deepest.check(&mut Budget::result()).unwrap();
    let past = object(&[("k", deepest)]);
    assert_eq!(
        past.check(&mut Budget::result()),
        Err(LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        })
    );
}

#[test]
fn enter_refuses_past_the_depth_limit_and_leave_undoes_enter() {
    let mut budget = Budget::event();
    for _ in 0..MAX_VALUE_DEPTH {
        budget.enter().unwrap();
    }
    assert_eq!(
        budget.enter(),
        Err(LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        })
    );
    assert_eq!(budget.depth(), MAX_VALUE_DEPTH);
    budget.leave();
    budget.enter().unwrap();
}

#[test]
fn a_value_nested_far_past_the_limit_is_refused_at_the_limit() {
    let mut budget = Budget::result();
    assert_eq!(
        nested(1000).check(&mut budget),
        Err(LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        })
    );
    assert_eq!(budget.depth(), MAX_VALUE_DEPTH);
}

#[test]
fn entries_at_the_limit_and_one_past_for_every_kind() {
    for kind in KINDS {
        let at_limit = Value::Array(vec![Value::Null; MAX_VALUE_ENTRIES]);
        let mut budget = Budget::new(kind);
        at_limit.check(&mut budget).unwrap();
        assert_eq!(budget.entries(), MAX_VALUE_ENTRIES, "{kind}");
        let past = Value::Array(vec![Value::Null; MAX_VALUE_ENTRIES + 1]);
        assert_eq!(
            past.check(&mut Budget::new(kind)),
            Err(LimitError::TooManyEntries {
                limit: MAX_VALUE_ENTRIES
            }),
            "{kind}"
        );
    }
}

#[test]
fn entries_add_up_across_nested_arrays_and_objects() {
    // One outer element plus the inner elements.
    let at_limit = Value::Array(vec![Value::Array(vec![Value::Null; MAX_VALUE_ENTRIES - 1])]);
    at_limit.check(&mut Budget::call()).unwrap();
    let past = object(&[("k", Value::Array(vec![Value::Null; MAX_VALUE_ENTRIES]))]);
    assert_eq!(
        past.check(&mut Budget::call()),
        Err(LimitError::TooManyEntries {
            limit: MAX_VALUE_ENTRIES
        })
    );
}

#[test]
fn arguments_are_entries_but_not_a_level() {
    Arguments::new(vec![Value::Null; MAX_VALUE_ENTRIES])
        .check(&mut Budget::call())
        .unwrap();
    assert_eq!(
        Arguments::new(vec![Value::Null; MAX_VALUE_ENTRIES + 1]).check(&mut Budget::call()),
        Err(LimitError::TooManyEntries {
            limit: MAX_VALUE_ENTRIES
        })
    );
    let mut budget = Budget::call();
    Arguments::new(vec![nested(MAX_VALUE_DEPTH), nested(MAX_VALUE_DEPTH)])
        .check(&mut budget)
        .unwrap();
    assert_eq!(budget.entries(), 2 + 2 * MAX_VALUE_DEPTH);
    assert_eq!(
        Arguments::new(vec![nested(MAX_VALUE_DEPTH + 1)]).check(&mut Budget::call()),
        Err(LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        })
    );
}

#[test]
fn string_bytes_at_the_limit_and_one_past_for_every_kind() {
    for kind in KINDS {
        let limit = kind.byte_limit();
        let mut budget = Budget::new(kind);
        text(limit).check(&mut budget).unwrap();
        assert_eq!(budget.bytes(), limit, "{kind}");
        assert_eq!(
            text(limit + 1).check(&mut Budget::new(kind)),
            Err(LimitError::TooManyBytes { kind, limit }),
            "{kind}"
        );
    }
}

#[test]
fn byte_array_bytes_at_the_limit_and_one_past_for_every_kind() {
    for kind in KINDS {
        let limit = kind.byte_limit();
        Value::Bytes(vec![0; limit])
            .check(&mut Budget::new(kind))
            .unwrap();
        assert_eq!(
            Value::Bytes(vec![0; limit + 1]).check(&mut Budget::new(kind)),
            Err(LimitError::TooManyBytes { kind, limit }),
            "{kind}"
        );
    }
}

#[test]
fn keys_strings_and_bytes_share_one_byte_total() {
    for kind in KINDS {
        let limit = kind.byte_limit();
        // A one-byte key, a two-byte string and bytes for the rest.
        let at_limit = Value::Array(vec![
            object(&[("k", text(2))]),
            Value::Bytes(vec![0; limit - 3]),
        ]);
        at_limit.check(&mut Budget::new(kind)).unwrap();
        let past = Value::Array(vec![
            object(&[("kk", text(2))]),
            Value::Bytes(vec![0; limit - 3]),
        ]);
        assert_eq!(
            past.check(&mut Budget::new(kind)),
            Err(LimitError::TooManyBytes { kind, limit }),
            "{kind}"
        );
    }
}

#[test]
fn strings_cost_their_utf8_bytes() {
    let mut budget = Budget::event();
    Value::String("é😀".to_owned()).check(&mut budget).unwrap();
    assert_eq!(budget.bytes(), 6);
}

#[test]
fn check_counts_what_a_decoder_would_charge() {
    let value = Value::Array(vec![
        text(2),
        object(&[("key", Value::Bytes(vec![1, 2, 3]))]),
        Value::Bool(true),
    ]);
    let mut budget = Budget::call();
    value.check(&mut budget).unwrap();
    assert_eq!(budget.bytes(), 2 + 3 + 3);
    assert_eq!(budget.entries(), 3 + 1);
    assert_eq!(budget.depth(), 0);
}

#[test]
fn charge_bytes_refuses_past_the_limit_and_charges_nothing() {
    for kind in KINDS {
        let limit = kind.byte_limit();
        let mut budget = Budget::new(kind);
        budget.charge_bytes(limit - 1).unwrap();
        budget.charge_bytes(1).unwrap();
        assert_eq!(
            budget.charge_bytes(1),
            Err(LimitError::TooManyBytes { kind, limit })
        );
        assert_eq!(budget.bytes(), limit);
        budget.charge_bytes(0).unwrap();
        let mut fresh = Budget::new(kind);
        assert_eq!(
            fresh.charge_bytes(usize::MAX),
            Err(LimitError::TooManyBytes { kind, limit })
        );
        assert_eq!(fresh.bytes(), 0);
    }
}

#[test]
fn charge_entries_refuses_past_the_limit_and_charges_nothing() {
    let mut budget = Budget::call();
    budget.charge_entries(MAX_VALUE_ENTRIES).unwrap();
    assert_eq!(
        budget.charge_entries(1),
        Err(LimitError::TooManyEntries {
            limit: MAX_VALUE_ENTRIES
        })
    );
    let mut fresh = Budget::call();
    assert_eq!(
        fresh.charge_entries(usize::MAX),
        Err(LimitError::TooManyEntries {
            limit: MAX_VALUE_ENTRIES
        })
    );
    assert_eq!(fresh.entries(), 0);
}

#[test]
fn charge_key_checks_the_key_limit_before_the_total() {
    let mut budget = Budget::call();
    budget.charge_key(MAX_KEY_BYTES).unwrap();
    assert_eq!(budget.bytes(), MAX_KEY_BYTES);
    assert_eq!(
        budget.charge_key(MAX_KEY_BYTES + 1),
        Err(LimitError::KeyTooLong {
            bytes: MAX_KEY_BYTES + 1,
            limit: MAX_KEY_BYTES
        })
    );
    assert_eq!(budget.bytes(), MAX_KEY_BYTES);
    // A key within its own limit still counts toward the total.
    let mut full = Budget::call();
    full.charge_bytes(MAX_CALL_BYTES).unwrap();
    assert_eq!(
        full.charge_key(1),
        Err(LimitError::TooManyBytes {
            kind: BudgetKind::Call,
            limit: MAX_CALL_BYTES
        })
    );
}

#[test]
fn limit_errors_name_their_cap() {
    assert_eq!(
        LimitError::TooManyBytes {
            kind: BudgetKind::Result,
            limit: MAX_RESULT_BYTES
        }
        .to_string(),
        "result holds more than 16777216 string, byte and key bytes"
    );
    assert_eq!(
        LimitError::TooDeep {
            limit: MAX_VALUE_DEPTH
        }
        .to_string(),
        "value nests more than 32 arrays and objects"
    );
    assert_eq!(
        LimitError::TooManyEntries {
            limit: MAX_VALUE_ENTRIES
        }
        .to_string(),
        "value holds more than 65536 array elements and object members"
    );
    assert_eq!(
        LimitError::KeyTooLong {
            bytes: 300,
            limit: MAX_KEY_BYTES
        }
        .to_string(),
        "object key is 300 bytes; the limit is 256"
    );
}
