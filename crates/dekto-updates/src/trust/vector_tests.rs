//! `fixtures/updates/ed25519.json`: keys and signatures with the runner's verdict on each.
//! `packages/dekto-cli/src/update-keys.test.ts` holds the CLI to the same verdicts, so
//! `dekto package` never calls a key or a signature good that the runner refuses.

use ed25519_dalek::Verifier;
use serde_json::Value;

use super::*;
use crate::test_support::trust;

fn vectors() -> Value {
    serde_json::from_str(include_str!("../../../../fixtures/updates/ed25519.json")).unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// The runner's class of a key, as the fixture names it.
fn key_class(key: &str) -> &'static str {
    match PublicKey::from_base64(key) {
        Ok(_) => "point",
        Err(KeyError::Weak) => "weak",
        Err(KeyError::NotAPoint) => "not a point",
        Err(KeyError::Encoding) => panic!("{key} is not the base64 of 32 bytes"),
    }
}

#[test]
fn every_key_has_the_class_the_fixture_states() {
    let vectors = vectors();
    let keys = vectors["keys"].as_array().unwrap();
    for class in ["point", "weak", "not a point"] {
        assert!(
            keys.iter().any(|vector| vector["runner"] == class),
            "no {class} key"
        );
    }
    for vector in keys {
        assert_eq!(
            key_class(text(&vector["key"])),
            text(&vector["runner"]),
            "{}",
            vector["about"]
        );
    }
}

#[test]
fn every_signature_has_the_verdict_the_fixture_states() {
    let vectors = vectors();
    let message = text(&vectors["message"]).as_bytes();
    for vector in vectors["signatures"].as_array().unwrap() {
        let about = &vector["about"];
        let key_text = text(&vector["key"]);
        let signature_text = text(&vector["signature"]);
        // The message is no manifest, so a signature that verifies ends at decoding.
        let runner = PublicKey::from_base64(key_text).is_ok_and(|key| {
            match verify_manifest(
                message,
                signature_text.as_bytes(),
                &Trust { key, ..trust() },
            ) {
                Err(VerifyError::Manifest(_)) => true,
                Err(VerifyError::Signature) => false,
                other => panic!("{about}: {other:?}"),
            }
        });
        assert_eq!(Value::Bool(runner), vector["runner"], "{about}");
        // ed25519-dalek's cofactorless `verify`, which checks neither key nor R for small
        // order, accepts what the fixture says a lax check accepts: each refusal is the
        // strict check's own.
        let key =
            VerifyingKey::from_bytes(&codec::base64_exact::<32>(key_text.as_bytes()).unwrap())
                .unwrap();
        let signature =
            Signature::from_bytes(&codec::base64_exact::<64>(signature_text.as_bytes()).unwrap());
        assert_eq!(
            Value::Bool(key.verify(message, &signature).is_ok()),
            vector["lax"],
            "{about}"
        );
    }
}
