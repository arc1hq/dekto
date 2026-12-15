//! An app's own runner, with native modules, as a whole process.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
use std::process::{Command, Output};

mod support;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn runner(modules: &str, arguments: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_dekto-runner-modules"))
        .env("DEKTO_TEST_MODULES", modules)
        .args(arguments)
        .output()
}

#[test]
fn an_invalid_registry_is_fatal_before_anything_else() -> TestResult {
    // A missing bundle would be "could not read bundle" if the check came after it.
    for arguments in [
        &["/nonexistent/dekto-test-bundle.js"][..],
        &["--version", "--json"],
        &["--module-types"],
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
    let protocol = dekto_core::PROTOCOL_VERSION;
    let host = dekto_js::HOST_INTERFACE_VERSION;
    let output = runner("listed", &["--version", "--json"])?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout)?,
        format!(
            "{{\"runner\":\"{runner_version}\",\"protocol\":{protocol},\"host_interface\":{host},\
             \"modules\":{{\"files\":1,\"clock\":7}},\"launch\":{{\"window\":[\"title\",\
             \"width\",\"height\",\"titlebar\",\"minWidth\",\"minHeight\"],\
             \"menuBarApp\":true}}}}\n"
        )
    );
    let output = runner("listed", &["--version"])?;
    assert_eq!(
        String::from_utf8(output.stdout)?,
        format!("dekto-runner {runner_version} (protocol {protocol}, host interface {host})\n")
    );
    let output = runner("none", &["--version", "--json"])?;
    assert!(String::from_utf8(output.stdout)?.contains(",\"modules\":{},\"launch\":"));
    Ok(())
}

#[test]
fn the_module_types_are_printed_without_a_window() -> TestResult {
    // These registries are untyped; src/modules/types_json_tests.rs pins typed modules' text.
    let listed = "{\"format\":1,\"modules\":[{\"name\":\"files\",\"version\":1,\"typed\":false,\
                  \"functions\":[{\"name\":\"echo\"}]},{\"name\":\"clock\",\"version\":7,\
                  \"typed\":false,\"functions\":[{\"name\":\"echo\"}]}]}\n";
    for (modules, expected) in [
        ("listed", listed),
        ("none", "{\"format\":1,\"modules\":[]}\n"),
    ] {
        let output = runner(modules, &["--module-types"])?;
        assert_eq!(output.status.code(), Some(0), "{modules}");
        assert_eq!(String::from_utf8(output.stdout)?, expected, "{modules}");
        assert!(output.stderr.is_empty(), "{modules}");
    }
    // A stdout it cannot write to is reported, not a panic: a pipe whose reader is gone
    // fails every write. (Rust's stdout takes a write to a descriptor that is not open for
    // writing as written, so such a descriptor would prove nothing.)
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-runner-modules"))
        .env("DEKTO_TEST_MODULES", "listed")
        .arg("--module-types")
        .stdout(writer)
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stderr)?;
    assert!(
        text.starts_with("[fatal] could not write the module types: "),
        "{text}"
    );
    Ok(())
}

/// Runs the modules runner registering `modules` with `package` embedded and the test
/// update trust, its store in `directory`.
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
fn updating(
    modules: &str,
    package: &std::path::Path,
    directory: &support::Directory,
) -> std::io::Result<Output> {
    use dekto_updates::testing::{TEST_APP, base64, test_key};
    let key = base64(&test_key().map_err(std::io::Error::other)?.to_bytes());
    let package = package.to_str().unwrap();
    let store = directory.0.join("store");
    runner(
        modules,
        &[
            package,
            "--update-app",
            TEST_APP,
            "--update-key",
            &key,
            "--update-store",
            store.to_str().unwrap(),
        ],
    )
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
#[test]
fn the_update_trust_holds_the_registry_s_module_versions() -> TestResult {
    use dekto_updates::testing::{TEST_APP, TestPackage};
    let directory = support::Directory::new()?;
    let package = |name: &str, minimum: u32| -> std::io::Result<std::path::PathBuf> {
        let path = directory.0.join(name);
        TestPackage {
            app: TEST_APP,
            sequence: 1,
            protocol: dekto_core::PROTOCOL_VERSION,
            host_interface: dekto_js::HOST_INTERFACE_VERSION,
            // Not UTF-8: a package the trust accepts ends where its bundle is read, before
            // any window.
            bundle: b"\xff",
            assets: &[],
            modules: &[("files", minimum)],
        }
        .write(&path)?;
        Ok(path)
    };
    let needs_files_2 = package("files-2", 2)?;
    // `listed` registers files 1: the error states the registry's version, so the trust
    // was built from it.
    for (modules, has) in [
        ("listed", "the runner has version 1"),
        ("none", "the runner has no such module"),
    ] {
        let output = updating(modules, &needs_files_2, &directory)?;
        assert_eq!(output.status.code(), Some(1), "{modules}");
        assert_eq!(
            String::from_utf8(output.stderr)?,
            format!(
                "[fatal] the embedded update package: the update needs native module files \
                 version 2 or newer, {has}\n"
            ),
            "{modules}"
        );
    }
    // files 1 serves a package that needs files 1: it passes the trust and runs.
    let output = updating("listed", &package("files-1", 1)?, &directory)?;
    let text = String::from_utf8(output.stderr)?;
    assert!(
        text.starts_with("[update] running the embedded package 1\n"),
        "{text}"
    );
    assert!(!text.contains("native module"), "{text}");
    Ok(())
}
