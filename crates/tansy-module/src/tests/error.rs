use crate::{INVALID_ERROR_CODE, MAX_ERROR_CODE_BYTES, MAX_ERROR_MESSAGE_BYTES, ModuleError};

#[test]
fn a_valid_code_is_kept() {
    let longest = "a".repeat(MAX_ERROR_CODE_BYTES);
    for code in ["io", "not_found", "_", "a_", longest.as_str()] {
        let error = ModuleError::new(code.to_owned(), "message");
        assert_eq!(error.code(), code);
        assert_eq!(error.message(), "message");
    }
}

#[test]
fn an_invalid_code_is_replaced_and_the_message_kept() {
    let too_long = "a".repeat(MAX_ERROR_CODE_BYTES + 1);
    for code in [
        "",
        "IO",
        "Io",
        "not-found",
        "a1",
        "é",
        "a b",
        too_long.as_str(),
    ] {
        let error = ModuleError::new(code.to_owned(), "kept");
        assert_eq!(error.code(), INVALID_ERROR_CODE, "{code:?}");
        assert_eq!(error.message(), "kept");
    }
    // The replacement itself follows the code rule.
    assert!(!INVALID_ERROR_CODE.is_empty());
    assert!(INVALID_ERROR_CODE.len() <= MAX_ERROR_CODE_BYTES);
    assert!(
        INVALID_ERROR_CODE
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    );
}

#[test]
fn a_message_up_to_the_limit_is_kept() {
    let at_limit = "m".repeat(MAX_ERROR_MESSAGE_BYTES);
    assert_eq!(ModuleError::new("io", at_limit.clone()).message(), at_limit);
    assert_eq!(ModuleError::new("io", "").message(), "");
}

#[test]
fn a_long_message_is_cut_on_a_character_boundary() {
    let ascii = "m".repeat(MAX_ERROR_MESSAGE_BYTES + 1);
    assert_eq!(
        ModuleError::new("io", ascii).message().len(),
        MAX_ERROR_MESSAGE_BYTES
    );
    // "é" is two bytes and straddles the limit, so the cut falls before it.
    let two_byte = format!("{}é", "m".repeat(MAX_ERROR_MESSAGE_BYTES - 1));
    assert_eq!(
        ModuleError::new("io", two_byte).message(),
        "m".repeat(MAX_ERROR_MESSAGE_BYTES - 1)
    );
    // "😀" is four bytes and starts two bytes before the limit.
    let four_byte = format!("{}😀tail", "m".repeat(MAX_ERROR_MESSAGE_BYTES - 2));
    assert_eq!(
        ModuleError::new("io", four_byte).message(),
        "m".repeat(MAX_ERROR_MESSAGE_BYTES - 2)
    );
    // A character that ends exactly at the limit is kept.
    let ends_at_limit = format!("{}😀tail", "m".repeat(MAX_ERROR_MESSAGE_BYTES - 4));
    assert_eq!(
        ModuleError::new("io", ends_at_limit).message(),
        format!("{}😀", "m".repeat(MAX_ERROR_MESSAGE_BYTES - 4))
    );
}

#[test]
fn the_fixed_constructors() {
    let invalid = ModuleError::invalid_argument("argument 0: expected a string");
    assert_eq!(invalid.code(), "invalid_argument");
    assert_eq!(invalid.message(), "argument 0: expected a string");
    let unknown = ModuleError::unknown_function();
    assert_eq!(unknown.code(), "unknown_function");
    assert_eq!(unknown.message(), "the module has no function by this name");
}

#[test]
fn display_is_code_then_message() {
    assert_eq!(
        ModuleError::new("io", "disk full").to_string(),
        "io: disk full"
    );
}
