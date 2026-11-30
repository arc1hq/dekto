//! A packaged app as Finder starts it: the real runner, as the executable of a temporary
//! `Notes.app`, with no arguments, reads `Contents/Resources/tansy/launch.json`. No case
//! reaches a window: each ends at a launch error, a usage error or `--version`. That the
//! bundle then runs is tested in-process (`packaged/tests.rs`).
#![cfg(unix)]
#![cfg(test)]
use std::{
    path::{Path, PathBuf},
    process::Output,
};
use support::Directory;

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
        // `updates` is not part of format 1 yet.
        (
            r#"{"format":1,"app":"com.example.notes","updates":{}}"#,
            "[fatal] launch.json: the object has an unknown key; format 1 defines format, app and window\n",
        ),
        (
            r#"{"format":2,"app":"com.example.notes"}"#,
            "[fatal] launch.json format 2 was written by a newer tansy; this runner reads format 1\n",
        ),
    ] {
        let directory = Directory::new().unwrap();
        let output = run(&app(&directory, Some(launch)), &[]);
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
