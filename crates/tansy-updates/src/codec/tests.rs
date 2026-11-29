use super::*;
use crate::test_support::{base64, hex};

#[test]
fn base64_decodes_every_canonical_length_it_is_asked_for() {
    let signature: [u8; 64] = std::array::from_fn(|index| u8::try_from(index).unwrap() * 3);
    let key: [u8; 32] = std::array::from_fn(|index| 255 - u8::try_from(index).unwrap());
    assert_eq!(
        base64_exact::<64>(base64(&signature).as_bytes()),
        Some(signature)
    );
    assert_eq!(base64_exact::<32>(base64(&key).as_bytes()), Some(key));
}

#[test]
fn base64_rejects_the_wrong_length() {
    let short = base64(&[1; 63]);
    let long = base64(&[1; 65]);
    assert_eq!(base64_exact::<64>(short.as_bytes()), None);
    assert_eq!(base64_exact::<64>(long.as_bytes()), None);
    assert_eq!(base64_exact::<64>(b""), None);
}

#[test]
fn base64_rejects_symbols_outside_the_standard_alphabet() {
    let mut text = base64(&[7; 64]).into_bytes();
    text[10] = b'-';
    assert_eq!(base64_exact::<64>(&text), None);
    text[10] = b' ';
    assert_eq!(base64_exact::<64>(&text), None);
}

#[test]
fn base64_rejects_missing_misplaced_or_extra_padding() {
    let text = base64(&[9; 64]);
    assert!(text.ends_with("=="));
    let unpadded = text.replace('=', "A");
    assert_eq!(base64_exact::<64>(unpadded.as_bytes()), None);
    let mut early = text.clone().into_bytes();
    early[2] = b'=';
    early[3] = b'=';
    assert_eq!(base64_exact::<64>(&early), None);
    let key = base64(&[9; 32]);
    assert!(key.ends_with('=') && !key.ends_with("=="));
    let mut doubled = key.into_bytes();
    doubled[42] = b'=';
    assert_eq!(base64_exact::<32>(&doubled), None);
}

#[test]
fn base64_rejects_nonzero_bits_past_the_last_byte() {
    let mut text = base64(&[0; 64]).into_bytes();
    // "AA==" is canonical; "AB==" decodes to the same byte with a stray low bit.
    text[85] = b'B';
    assert_eq!(base64_exact::<64>(&text), None);
    let mut key = base64(&[0; 32]).into_bytes();
    key[42] = b'B';
    assert_eq!(base64_exact::<32>(&key), None);
}

#[test]
fn sha256_hex_accepts_only_64_lowercase_digits() {
    let digest: [u8; 32] = std::array::from_fn(|index| u8::try_from(index).unwrap() * 8);
    let text = hex(&digest);
    assert_eq!(sha256_hex(&text), Some(digest));
    assert_eq!(sha256_hex(&text.to_ascii_uppercase()), None);
    assert_eq!(sha256_hex(&text[..62]), None);
    assert_eq!(sha256_hex(&text[..63]), None);
    assert_eq!(sha256_hex(&format!("{text}0")), None);
    assert_eq!(sha256_hex(&text.replacen('0', "g", 1)), None);
    assert_eq!(sha256_hex(""), None);
}
