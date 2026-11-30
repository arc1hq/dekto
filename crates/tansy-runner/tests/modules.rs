//! An app's own runner, with native modules, as a whole process.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn runner(modules: &str, arguments: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_tansy-runner-modules"))
        .env("TANSY_TEST_MODULES", modules)
        .args(arguments)
        .output()
}

#[test]
fn an_invalid_registry_is_fatal_before_anything_else() -> TestResult {
    // A missing bundle would be "could not read bundle" if the check came after it.
    for arguments in [
        &["/nonexistent/tansy-test-bundle.js"][..],
        &["--version", "--json"],
        &["--dev"],
        &["--bad"],
    ] {
        let output = runner("invalid", arguments)?;
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        assert_eq!(
            String::from_utf8(output.stderr)?,
            "[fatal] native module name \"bad name\" is invalid: name has a character other \
             than an ASCII letter, digit or underscore at byte 3\n",
            "{arguments:?}"
        );
    }
    Ok(())
}

#[test]
fn the_versions_name_the_modules_in_registration_order() -> TestResult {
    let runner_version = env!("CARGO_PKG_VERSION");
    let protocol = tansy_core::PROTOCOL_VERSION;
    let host = tansy_js::HOST_INTERFACE_VERSION;
    let output = runner("listed", &["--version", "--json"])?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        format!(
            "{{\"runner\":\"{runner_version}\",\"protocol\":{protocol},\"host_interface\":{host},\
             \"modules\":{{\"files\":1,\"clock\":7}}}}\n"
        )
    );
    let output = runner("listed", &["--version"])?;
    assert_eq!(
        String::from_utf8(output.stdout)?,
        format!("tansy-runner {runner_version} (protocol {protocol}, host interface {host})\n")
    );
    let output = runner("none", &["--version", "--json"])?;
    assert!(String::from_utf8(output.stdout)?.ends_with(",\"modules\":{}}\n"));
    Ok(())
}
