//! A packaged app as Finder starts it: the real runner, as the executable of a temporary
//! `Notes.app`, with no arguments, reads `Contents/Resources/tansy/launch.json`. No case
//! reaches a window: each ends at a launch error, a usage error, `--version`, or a signed
//! embedded package whose bundle is not UTF-8. That the bundle then runs is tested
//! in-process (`packaged/tests.rs`). Every run with update settings has `HOME` set to a
//! temporary directory or removed, so no test touches the real `~/Library`.
#![cfg(unix)]
#![cfg(test)]
use std::{
    path::{Path, PathBuf},
    process::Output,
};
use support::Directory;
use tansy_updates::testing::{TEST_APP, TestPackage, base64, test_key};

mod support;

const LAUNCH: &str = r#"{"format":1,"app":"com.example.notes","window":{"title":"Notes","width":640,"height":480,"titlebar":"standard"}}"#;

/// `<directory>/Notes.app` with the runner as its executable and an empty
/// `Resources/tansy/package/`, plus `launch` as `launch.json` if given.
fn app(directory: &Directory, launch: Option<&str>) -> PathBuf {
    let contents = directory.0.join("Notes.app/Contents");
    let macos = contents.join("MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    let executable = macos.join("Notes");
    // A new name for the built file: its signature still holds, and nothing is copied
    // unless the temporary directory is on another file system.
    let runner = Path::new(env!("CARGO_BIN_EXE_tansy-runner"));
    if std::fs::hard_link(runner, &executable).is_err() {
        std::fs::copy(runner, &executable).unwrap();
    }
    let resources = contents.join("Resources/tansy");
    std::fs::create_dir_all(resources.join("package")).unwrap();
    if let Some(launch) = launch {
        std::fs::write(resources.join("launch.json"), launch).unwrap();
    }
    executable
}

fn run(executable: &Path, arguments: &[&str]) -> Output {
    std::process::Command::new(executable)
        .args(arguments)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn with_no_arguments_a_packaged_app_runs_the_bundle_its_package_holds() {
    let directory = Directory::new().unwrap();
    let executable = app(&directory, Some(LAUNCH));
    let bundle = directory
        .0
        .join("Notes.app/Contents/Resources/tansy/package/bundle.js");
    // Not UTF-8, so the run ends where it reads the bundle, before any window.
    std::fs::write(&bundle, b"\xff").unwrap();
    let output = run(&executable, &[]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).starts_with("[fatal] bundle is not UTF-8"),
        "{}",
        stderr(&output)
    );
    std::fs::remove_file(&bundle).unwrap();
    let output = run(&executable, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("[fatal] could not read bundle"),
        "{}",
        stderr(&output)
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn launch_settings_that_do_not_decode_are_fatal_and_name_the_field() {
    for (launch, message) in [
        (
            r#"{"format":1,"app":"com.example.notes","window":{"width":-1}}"#,
            "[fatal] launch.json: window.width: width must be finite positive points\n",
        ),
        (
            r#"{"format":1,"app":"Notes"}"#,
            "[fatal] launch.json: app: the app id needs two or more dot-separated labels, such as com.example.notes\n",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","name":".Notes"}"#,
            "[fatal] launch.json: name starts with \".\"\n",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","icon":"x"}"#,
            "[fatal] launch.json: the object has an unknown key; format 1 defines format, app, name, window and updates\n",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","updates":{}}"#,
            "[fatal] launch.json: updates.key is missing\n",
        ),
        (
            r#"{"format":2,"app":"com.example.notes"}"#,
            "[fatal] launch.json format 2 was written by a newer tansy; this runner reads format 1\n",
        ),
    ] {
        let directory = Directory::new().unwrap();
        let output = std::process::Command::new(app(&directory, Some(launch)))
            .env("HOME", directory.0.join("home"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{launch}");
        assert_eq!(stderr(&output), message, "{launch}");
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn without_launch_settings_no_arguments_is_still_the_usage_error() {
    let directory = Directory::new().unwrap();
    let output = run(&app(&directory, None), &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).starts_with("usage:"), "{}", stderr(&output));
}

#[test]
fn arguments_given_to_a_packaged_executable_parse_as_always() {
    let directory = Directory::new().unwrap();
    let executable = app(&directory, Some(LAUNCH));
    let version = run(&executable, &["--version"]);
    assert_eq!(version.status.code(), Some(0));
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .starts_with("tansy-runner ")
    );
    let usage = run(&executable, &["--bad"]);
    assert_eq!(usage.status.code(), Some(2));
    assert!(stderr(&usage).starts_with("usage:"));
    let missing = run(&executable, &["/nonexistent/tansy-test-bundle.js"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).starts_with("[fatal] could not read bundle"));
}

/// The embedded package's sequence.
const EMBEDDED: u64 = 1;

/// `<directory>/Notes.app` with update settings for the test app and key in its
/// `launch.json`, and an embedded package of [`EMBEDDED`] that holds `bundle`, signed with
/// the test key, as `Resources/tansy/package`.
fn updating_app(directory: &Directory, bundle: &[u8]) -> PathBuf {
    let key = base64(&test_key().unwrap().to_bytes());
    let launch = format!(r#"{{"format":1,"app":"{TEST_APP}","updates":{{"key":"{key}"}}}}"#);
    let executable = app(directory, Some(&launch));
    TestPackage {
        app: TEST_APP,
        sequence: EMBEDDED,
        protocol: tansy_core::PROTOCOL_VERSION,
        host_interface: tansy_js::HOST_INTERFACE_VERSION,
        bundle,
        assets: &[],
        modules: &[],
    }
    .write(
        &directory
            .0
            .join("Notes.app/Contents/Resources/tansy/package"),
    )
    .unwrap();
    executable
}

/// The packaged app's update store under `home`.
fn store(home: &Path) -> PathBuf {
    home.join("Library/Application Support")
        .join(TEST_APP)
        .join("updates")
}

const NOT_UTF8: &str =
    "[fatal] bundle is not UTF-8: invalid utf-8 sequence of 1 bytes from index 0\n";

#[test]
fn with_updates_the_store_is_made_under_home_and_the_embedded_package_runs() {
    let directory = Directory::new().unwrap();
    // Not UTF-8, but signed: the package verifies, and the run ends where its bundle is
    // read as a script, before any window.
    let executable = updating_app(&directory, b"\xff");
    let home = directory.0.join("home");
    std::fs::create_dir(&home).unwrap();
    let output = std::process::Command::new(&executable)
        .env("HOME", &home)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(
        stderr(&output),
        format!("[update] running the embedded package {EMBEDDED}\n{NOT_UTF8}")
    );
    // Made when missing, as --update-store's is: its lock and packages/ are there.
    let store = store(&home);
    assert!(store.join("lock").is_file(), "{store:?}");
    assert!(store.join("packages").is_dir(), "{store:?}");
    // Nothing is written into the app.
    let mut resources: Vec<_> = std::fs::read_dir(
        directory
            .0
            .join("Notes.app/Contents/Resources/tansy/package"),
    )
    .unwrap()
    .map(|entry| entry.unwrap().file_name())
    .collect();
    resources.sort();
    assert_eq!(resources, ["bundle.js", "manifest.json", "manifest.sig"]);
}

#[test]
fn a_home_that_names_no_store_runs_the_embedded_package_and_says_why() {
    for (home, reason) in [
        (None, "HOME is not set"),
        (Some(""), "HOME is empty"),
        (Some("home"), "HOME is not an absolute path"),
    ] {
        let directory = Directory::new().unwrap();
        let executable = updating_app(&directory, b"\xff");
        let mut command = std::process::Command::new(&executable);
        // A relative HOME would be read from here, so a store made there would be seen.
        command.current_dir(&directory.0);
        match home {
            None => command.env_remove("HOME"),
            Some(home) => command.env("HOME", home),
        };
        let output = command.output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(1),
            "{home:?}: {}",
            stderr(&output)
        );
        assert_eq!(
            stderr(&output),
            format!(
                "[update] the update store is unavailable, so the embedded package runs: {reason}\n[update] running the embedded package {EMBEDDED}\n{NOT_UTF8}"
            ),
            "{home:?}"
        );
        assert!(!directory.0.join("home").exists(), "{home:?}");
        assert!(!directory.0.join("Library").exists(), "{home:?}");
    }
}

#[test]
fn an_embedded_package_that_does_not_verify_is_fatal_before_any_window() {
    let directory = Directory::new().unwrap();
    let executable = updating_app(&directory, b"console.log(1);");
    // One byte changed after signing; the byte is not UTF-8, so a run that missed the
    // change would still stop before a window, at the script.
    let bundle = directory
        .0
        .join("Notes.app/Contents/Resources/tansy/package/bundle.js");
    std::fs::write(&bundle, b"\xffonsole.log(1);").unwrap();
    let home = directory.0.join("home");
    let output = std::process::Command::new(&executable)
        .env("HOME", &home)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let text = stderr(&output);
    let (running, fatal) = text.split_once('\n').unwrap();
    assert_eq!(
        running,
        format!("[update] running the embedded package {EMBEDDED}")
    );
    assert!(
        fatal.starts_with("[fatal] the embedded update package: "),
        "{text}"
    );
    // Without the signature the floor is unknown, so nothing runs and no store is opened.
    std::fs::remove_file(
        directory
            .0
            .join("Notes.app/Contents/Resources/tansy/package/manifest.sig"),
    )
    .unwrap();
    let unsigned = Directory::new().unwrap();
    let output = std::process::Command::new(&executable)
        .env("HOME", &unsigned.0)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).starts_with("[fatal] the embedded update package: "),
        "{}",
        stderr(&output)
    );
    assert!(!store(&unsigned.0).exists());
}
