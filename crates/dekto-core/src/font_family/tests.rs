use super::*;
use std::collections::hash_map::DefaultHasher;

fn name(text: &str) -> FamilyName {
    FamilyName::new(text).unwrap()
}

fn hash_of(family: FamilyName) -> u64 {
    let mut hasher = DefaultHasher::new();
    family.hash(&mut hasher);
    hasher.finish()
}

// The grammar `^[A-Za-z][A-Za-z0-9_-]{0,31}$` spelled out byte by byte, independently of
// `FamilyName::new`.
const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const LATER_ONLY: &[u8] = b"0123456789-_";

fn grammar_allows(byte: u8, first: bool) -> bool {
    LETTERS.contains(&byte) || (!first && LATER_ONLY.contains(&byte))
}

#[test]
fn every_ascii_byte_as_the_first_byte_follows_the_grammar() {
    for byte in 0..=127_u8 {
        let text = format!("{}x", char::from(byte));
        let result = FamilyName::new(&text);
        if grammar_allows(byte, true) {
            assert_eq!(result.map(|family| family.to_string()), Ok(text));
        } else {
            assert_eq!(result, Err(FamilyNameError::FirstNotLetter), "{byte:#04x}");
        }
    }
}

#[test]
fn every_ascii_byte_after_the_first_follows_the_grammar() {
    for byte in 0..=127_u8 {
        let text = format!("A{}", char::from(byte));
        let result = FamilyName::new(&text);
        if grammar_allows(byte, false) {
            assert_eq!(result.map(|family| family.to_string()), Ok(text));
        } else {
            assert_eq!(
                result,
                Err(FamilyNameError::InvalidByte { index: 1 }),
                "{byte:#04x}"
            );
        }
    }
}

#[test]
fn non_ascii_text_is_refused_at_its_first_byte() {
    assert_eq!(
        FamilyName::new("Émoji"),
        Err(FamilyNameError::FirstNotLetter)
    );
    assert_eq!(
        FamilyName::new("Noto→Sans"),
        Err(FamilyNameError::InvalidByte { index: 4 })
    );
    assert_eq!(
        FamilyName::new("Inter\n"),
        Err(FamilyNameError::InvalidByte { index: 5 })
    );
    assert_eq!(
        FamilyName::new("IBM Plex"),
        Err(FamilyNameError::InvalidByte { index: 3 })
    );
    assert_eq!(
        FamilyName::new(".AppleSystemUIFont"),
        Err(FamilyNameError::FirstNotLetter)
    );
}

#[test]
fn length_is_one_to_thirty_two_bytes() {
    assert_eq!(FamilyName::new(""), Err(FamilyNameError::Empty));
    assert_eq!(name("A").as_str(), "A");
    let longest = format!("A{}", "b".repeat(MAX_FONT_FAMILY_BYTES - 1));
    assert_eq!(name(&longest).as_str(), longest);
    let over = format!("{longest}c");
    assert_eq!(
        FamilyName::new(&over),
        Err(FamilyNameError::TooLong { bytes: 33 })
    );
    assert_eq!(
        FamilyName::new(&"a".repeat(300)),
        Err(FamilyNameError::TooLong { bytes: 300 })
    );
}

#[test]
fn the_cap_counts_bytes_and_is_checked_before_the_grammar() {
    // 16 two-byte characters: 16 characters but 32 bytes, refused by the grammar.
    assert_eq!(
        FamilyName::new(&"é".repeat(16)),
        Err(FamilyNameError::FirstNotLetter)
    );
    // 17 two-byte characters: 34 bytes, refused by the cap first.
    assert_eq!(
        FamilyName::new(&"é".repeat(17)),
        Err(FamilyNameError::TooLong { bytes: 34 })
    );
    assert_eq!(
        FamilyName::new(&format!("1{}", "b".repeat(32))),
        Err(FamilyNameError::TooLong { bytes: 33 })
    );
}

#[test]
fn a_bad_first_byte_is_reported_before_a_bad_later_byte() {
    assert_eq!(FamilyName::new("1 2"), Err(FamilyNameError::FirstNotLetter));
    assert_eq!(
        FamilyName::new("A b c"),
        Err(FamilyNameError::InvalidByte { index: 1 })
    );
}

#[test]
fn every_case_of_the_generic_names_is_reserved() {
    for reserved in [
        "system",
        "System",
        "SYSTEM",
        "sYsTeM",
        "monospace",
        "Monospace",
        "MONOSPACE",
        "mOnOsPaCe",
    ] {
        assert_eq!(
            FamilyName::new(reserved),
            Err(FamilyNameError::Reserved),
            "{reserved}"
        );
    }
}

#[test]
fn names_that_only_resemble_the_generic_names_are_accepted() {
    for near in [
        "systems",
        "Syste",
        "system-ui",
        "monospace2",
        "Monospaced",
        "mono",
        "sans-serif",
        "serif",
        "Menlo",
    ] {
        assert_eq!(name(near).as_str(), near);
    }
}

#[test]
fn names_compare_case_sensitively() {
    assert_ne!(name("Inter"), name("inter"));
    assert_eq!(name("Inter"), name("Inter"));
    assert_eq!(hash_of(name("Inter")), hash_of(name("Inter")));
}

#[test]
fn order_is_byte_order_not_length_order() {
    assert!(name("Inter") < name("Zed"));
    assert!(name("Inter") < name("Inter2"));
    assert!(name("Lora") < name("lato"));
    assert!(name("Fira-Mono") < name("FiraMono"));
    assert!(name("Fira_Mono") > name("FiraMono"));
    let mut names = [name("Zed"), name("lato"), name("Inter2"), name("Inter")];
    names.sort();
    let sorted: Vec<&str> = names.iter().map(FamilyName::as_str).collect();
    assert_eq!(sorted, ["Inter", "Inter2", "Zed", "lato"]);
}

#[test]
fn display_writes_the_name_and_debug_quotes_it() {
    assert_eq!(name("IBM-Plex_Sans").to_string(), "IBM-Plex_Sans");
    assert_eq!(format!("{:?}", name("Inter")), r#"FamilyName("Inter")"#);
}

#[test]
fn a_family_name_is_inline_and_small() {
    assert_eq!(std::mem::size_of::<FamilyName>(), 33);
    assert_eq!(std::mem::size_of::<Option<FamilyName>>(), 33);
}

#[test]
fn errors_describe_the_refusal() {
    assert_eq!(
        FamilyNameError::TooLong { bytes: 40 }.to_string(),
        "font family name is 40 UTF-8 bytes, over 32"
    );
    assert_eq!(
        FamilyNameError::InvalidByte { index: 3 }.to_string(),
        "font family name has a byte other than an ASCII letter, digit, '-' or '_' at byte 3"
    );
    assert_eq!(
        FontFamiliesError::Unsorted {
            previous: name("Lora"),
            next: name("Inter"),
        }
        .to_string(),
        "font family Inter is listed after Lora, out of byte order"
    );
    assert_eq!(
        FontFamiliesError::Duplicate {
            name: name("Inter")
        }
        .to_string(),
        "font family Inter is declared twice"
    );
    assert_eq!(
        FontFamiliesError::TooMany { count: 33 }.to_string(),
        "33 font families, over 32"
    );
}

fn numbered(count: usize) -> Vec<FamilyName> {
    (0..count)
        .map(|index| name(&format!("F{index:02}")))
        .collect()
}

#[test]
fn families_hold_up_to_the_cap() {
    let names = numbered(MAX_FONT_FAMILIES);
    let families = FontFamilies::new(names.clone()).unwrap();
    assert_eq!(families.as_slice(), names.as_slice());
    assert_eq!(
        FontFamilies::new(numbered(MAX_FONT_FAMILIES + 1)),
        Err(FontFamiliesError::TooMany { count: 33 })
    );
}

#[test]
fn the_cap_is_checked_before_the_order() {
    let mut names = numbered(MAX_FONT_FAMILIES + 1);
    names.reverse();
    assert_eq!(
        FontFamilies::new(names),
        Err(FontFamiliesError::TooMany { count: 33 })
    );
}

#[test]
fn families_refuse_a_duplicate() {
    assert_eq!(
        FontFamilies::new(vec![name("Inter"), name("Lora"), name("Lora")]),
        Err(FontFamiliesError::Duplicate { name: name("Lora") })
    );
}

#[test]
fn families_refuse_names_out_of_byte_order() {
    assert_eq!(
        FontFamilies::new(vec![name("Inter"), name("Zed"), name("Lora")]),
        Err(FontFamiliesError::Unsorted {
            previous: name("Zed"),
            next: name("Lora"),
        })
    );
    // Shorter first would be length order; byte order puts "Inter" before "Zed".
    assert_eq!(
        FontFamilies::new(vec![name("Zed"), name("Inter")]),
        Err(FontFamiliesError::Unsorted {
            previous: name("Zed"),
            next: name("Inter"),
        })
    );
    assert_eq!(
        FontFamilies::new(vec![name("lato"), name("Lora")]),
        Err(FontFamiliesError::Unsorted {
            previous: name("lato"),
            next: name("Lora"),
        })
    );
}

#[test]
fn families_never_reorder_what_they_accept() {
    let names = vec![name("Inter"), name("Lora"), name("Zed"), name("lato")];
    let families = FontFamilies::new(names.clone()).unwrap();
    assert_eq!(families.as_slice(), names.as_slice());
}

#[test]
fn contains_matches_exactly() {
    let families = FontFamilies::new(vec![name("Inter"), name("Lora"), name("Zed")]).unwrap();
    for declared in ["Inter", "Lora", "Zed"] {
        assert!(families.contains(name(declared)), "{declared}");
    }
    for undeclared in ["inter", "Inte", "Inter2", "Abc", "Zz", "Lorb"] {
        assert!(!families.contains(name(undeclared)), "{undeclared}");
    }
}

#[test]
fn the_default_declares_nothing() {
    let families = FontFamilies::default();
    assert!(families.as_slice().is_empty());
    assert!(!families.contains(name("Inter")));
    assert_eq!(FontFamilies::new(Vec::new()), Ok(families));
}
