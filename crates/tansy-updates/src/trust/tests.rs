use serde_json::json;

use super::*;
use crate::test_support::{
    self, BUNDLE, HOST_INTERFACE, OTHER_SEED, PROTOCOL, TEST_SEED, assets, base64, sign,
    signature_bytes, signing_key, trust,
};

fn manifest_bytes() -> Vec<u8> {
    serde_json::to_vec(&test_support::manifest(BUNDLE, &assets())).unwrap()
}

fn verify(manifest: &[u8], signature: &str) -> Result<Manifest, VerifyError> {
    verify_manifest(manifest, signature.as_bytes(), &trust())
}

#[test]
fn a_signed_manifest_for_this_runner_verifies() {
    let bytes = manifest_bytes();
    let manifest = verify(&bytes, &sign(&bytes)).unwrap();
    assert_eq!(manifest.sequence(), 7);
    assert_eq!(manifest.files().len(), 2);
}

#[test]
fn the_trailing_newline_is_optional() {
    let bytes = manifest_bytes();
    let line = base64(&signature_bytes(&TEST_SEED, &bytes));
    assert!(verify(&bytes, &line).is_ok());
    assert!(verify(&bytes, &format!("{line}\n")).is_ok());
}

#[test]
fn a_changed_manifest_byte_fails_the_signature() {
    let bytes = manifest_bytes();
    let signature = sign(&bytes);
    // Flipping a byte of the sequence keeps the JSON valid, so only the signature catches it.
    let at = bytes
        .windows(12)
        .position(|window| window == b"\"sequence\":7")
        .unwrap()
        + 11;
    let mut tampered = bytes.clone();
    tampered[at] = b'8';
    assert!(Manifest::decode(&tampered).is_ok());
    assert!(matches!(
        verify(&tampered, &signature),
        Err(VerifyError::Signature)
    ));
    let mut appended = bytes;
    appended.push(b' ');
    assert!(matches!(
        verify(&appended, &signature),
        Err(VerifyError::Signature)
    ));
}

#[test]
fn a_changed_signature_byte_fails() {
    let bytes = manifest_bytes();
    for index in [0, 31, 32, 63] {
        let mut signature = signature_bytes(&TEST_SEED, &bytes);
        signature[index] ^= 1;
        assert!(
            matches!(
                verify(&bytes, &base64(&signature)),
                Err(VerifyError::Signature)
            ),
            "byte {index}"
        );
    }
}

#[test]
fn another_key_fails() {
    let bytes = manifest_bytes();
    let signature = base64(&signature_bytes(&OTHER_SEED, &bytes));
    assert!(matches!(
        verify(&bytes, &signature),
        Err(VerifyError::Signature)
    ));
}

#[test]
fn a_non_canonical_s_fails_strict_verification() {
    // S + L verifies under a lax check but is not the canonical scalar.
    const ORDER: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let bytes = manifest_bytes();
    let mut signature = signature_bytes(&TEST_SEED, &bytes);
    let mut carry = 0u16;
    for (byte, order) in signature[32..].iter_mut().zip(ORDER) {
        let sum = u16::from(*byte) + u16::from(order) + carry;
        *byte = sum.to_le_bytes()[0];
        carry = sum >> 8;
    }
    assert_eq!(carry, 0);
    assert!(matches!(
        verify(&bytes, &base64(&signature)),
        Err(VerifyError::Signature)
    ));
}

#[test]
fn signature_text_must_be_one_base64_line_of_64_bytes() {
    let bytes = manifest_bytes();
    let line = base64(&signature_bytes(&TEST_SEED, &bytes));
    let cases = [
        base64(&[1; 63]),
        base64(&[1; 65]),
        String::new(),
        "\n".to_owned(),
        format!("{line}\n\n"),
        format!("{line}\r\n"),
        format!("{line}\nsecond line\n"),
        format!(" {line}"),
        format!("{line} "),
        line.replace('=', ""),
        format!("{}!", &line[..87]),
    ];
    for text in cases {
        assert!(
            matches!(verify(&bytes, &text), Err(VerifyError::SignatureEncoding)),
            "{text:?}"
        );
    }
}

#[test]
fn the_signature_is_checked_before_the_manifest_is_parsed() {
    let garbage = b"{ not json";
    let wrong = base64(&signature_bytes(&TEST_SEED, b"something else"));
    assert!(matches!(
        verify(garbage, &wrong),
        Err(VerifyError::Signature)
    ));
    assert!(matches!(
        verify(garbage, &sign(garbage)),
        Err(VerifyError::Manifest(ManifestError::Json(_)))
    ));
}

#[test]
fn the_manifest_size_is_capped_before_the_signature_is_checked() {
    let mut bytes = manifest_bytes();
    let cap = usize::try_from(MAX_MANIFEST_BYTES).unwrap();
    bytes.resize(cap, b' ');
    assert!(verify(&bytes, &sign(&bytes)).is_ok());
    bytes.push(b' ');
    assert!(matches!(
        verify(&bytes, &sign(&bytes)),
        Err(VerifyError::ManifestTooLarge)
    ));
}

fn signed_with(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Manifest, VerifyError> {
    let mut value = test_support::manifest(BUNDLE, &assets());
    edit(&mut value);
    let bytes = serde_json::to_vec(&value).unwrap();
    verify(&bytes, &sign(&bytes))
}

#[test]
fn a_manifest_for_another_app_is_refused() {
    for app in ["dev.tansy.other", "DEV.TANSY.TEST", "dev.tansy.test ", ""] {
        assert!(
            matches!(
                signed_with(|value| value["app"] = json!(app)),
                Err(VerifyError::App)
            ),
            "{app:?}"
        );
    }
}

#[test]
fn a_manifest_for_another_protocol_is_refused() {
    assert!(matches!(
        signed_with(|value| value["protocol"] = json!(PROTOCOL + 1)),
        Err(VerifyError::Protocol {
            found,
            expected: PROTOCOL
        }) if found == PROTOCOL + 1
    ));
}

#[test]
fn a_manifest_for_another_host_interface_is_refused() {
    assert!(matches!(
        signed_with(|value| value["hostInterface"] = json!(HOST_INTERFACE - 1)),
        Err(VerifyError::HostInterface {
            found,
            expected: HOST_INTERFACE
        }) if found == HOST_INTERFACE - 1
    ));
}

#[test]
fn public_keys_round_trip_through_base64() {
    let bytes = signing_key().verifying_key().to_bytes();
    let key = PublicKey::from_base64(&base64(&bytes)).unwrap();
    assert_eq!(key.to_bytes(), bytes);
    assert_eq!(key, PublicKey::from_bytes(&bytes).unwrap());
}

#[test]
fn public_key_text_must_be_canonical_base64_of_32_bytes() {
    let text = base64(&signing_key().verifying_key().to_bytes());
    for bad in [
        base64(&[1; 31]),
        base64(&[1; 33]),
        text.replace('=', ""),
        format!("{text}\n"),
        format!("{}!", &text[..43]),
    ] {
        assert_eq!(
            PublicKey::from_base64(&bad),
            Err(KeyError::Encoding),
            "{bad:?}"
        );
    }
}

#[test]
fn small_order_keys_are_weak() {
    // The identity point and the order-2 point (y = -1) both have small order.
    let identity = {
        let mut bytes = [0; 32];
        bytes[0] = 1;
        bytes
    };
    let mut minus_one = [0xff; 32];
    minus_one[0] = 0xec;
    minus_one[31] = 0x7f;
    assert_eq!(PublicKey::from_bytes(&identity), Err(KeyError::Weak));
    assert_eq!(PublicKey::from_bytes(&minus_one), Err(KeyError::Weak));
}

#[test]
fn bytes_off_the_curve_are_not_a_key() {
    // y = 2 has no x on the curve (2 is a well-known non-point encoding).
    let mut bytes = [0; 32];
    bytes[0] = 2;
    assert_eq!(PublicKey::from_bytes(&bytes), Err(KeyError::NotAPoint));
}
