//! A packaged app as Finder starts it: the real runner, as the executable of a temporary
//! `Notes.app`, with no arguments, reads `Contents/Resources/dekto/launch.json`. No case
//! reaches a window: each ends at a launch error, a usage error, `--version`, or a signed
//! embedded package whose bundle is not UTF-8. That the bundle then runs is tested
//! in-process (`packaged/tests.rs`). Every run has `HOME` set to a temporary directory or
//! removed, so no test touches the real `~/Library`. The app id a
//! launch has, and the storage directory it names, are read through the public
//! `Packaged::arguments` without starting the runner.
#![cfg(unix)]
#![cfg(test)]
use dekto_updates::testing::{TEST_APP, TestPackage, base64, test_key};
use std::{
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::Output,
    sync::{Mutex, MutexGuard, PoisonError},
};
use support::Directory;

mod support;

/// Taken first by every test and released after its directories are removed, so the tests
/// of this file run one at a time.
///
/// Every executable here is a hard link to the built runner, so all of them are one file.
/// Before a new executable runs, macOS (syspolicyd) checks it by a path the kernel hands
/// it for that file. With tests in parallel that path was seen to name another test's
/// link, already removed, or to join one link's directory to another link's name, which
/// names no file. The check then fails and the process is killed (SIGKILL) before its
/// first line. One test at a time leaves no other link being made, run or removed while a
/// runner starts. A copy instead of a link would avoid this too, but it is a new file that
/// macOS scans in full before it first runs: seconds for each debug runner. This relies on
/// cargo running one test binary at a time, so no other process reaches the built file by
/// another name meanwhile.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    // A failed test must not fail the rest.
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

const LAUNCH: &str = r#"{"format":1,"app":"com.example.notes","window":{"title":"Notes","width":640,"height":480,"titlebar":"standard"}}"#;

/// `<directory>/Notes.app` with the runner as its executable and an empty
/// `Resources/dekto/package/`, plus `launch` as `launch.json` if given.
fn app(directory: &Directory, launch: Option<&str>) -> PathBuf {
    let contents = directory.0.join("Notes.app/Contents");
    let macos = contents.join("MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    let executable = macos.join("Notes");
    // A new name for the built file: its signature still holds, and nothing is copied
    // unless the temporary directory is on another file system.
    let runner = Path::new(env!("CARGO_BIN_EXE_dekto-runner"));
    if std::fs::hard_link(runner, &executable).is_err() {
        std::fs::copy(runner, &executable).unwrap();
    }
    let resources = contents.join("Resources/dekto");
    std::fs::create_dir_all(resources.join("package")).unwrap();
    if let Some(launch) = launch {
        std::fs::write(resources.join("launch.json"), launch).unwrap();
    }
    executable
}

/// Runs `executable`, the runner inside `<directory>/Notes.app`, with `<directory>/home` as
/// `HOME`: a packaged app always has an app id, so a run that reached its storage would
/// otherwise open the real `~/Library`.
fn run(executable: &Path, arguments: &[&str]) -> Output {
    let directory = executable
        .ancestors()
        .nth(4)
        .expect("the executable is <directory>/Notes.app/Contents/MacOS/Notes");
    std::process::Command::new(executable)
        .args(arguments)
        .env("HOME", directory.join("home"))
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// The runner's exit code. A run that a signal ended has none, so the test fails here and
/// names the signal, which tells a kill by the system from a crash.
#[track_caller]
fn code(output: &Output) -> i32 {
    let Some(code) = output.status.code() else {
        panic!(
            "the runner was ended by signal {:?}, stderr: {:?}",
            output.status.signal(),
            stderr(output)
        );
    };
    code
}

#[test]
fn with_no_arguments_a_packaged_app_runs_the_bundle_its_package_holds() {
    let _one_at_a_time = one_at_a_time();
    let directory = Directory::new().unwrap();
    let executable = app(&directory, Some(LAUNCH));
    let bundle = directory
        .0
        .join("Notes.app/Contents/Resources/dekto/package/bundle.js");
    // Not UTF-8, so the run ends where it reads the bundle, before any window.
    std::fs::write(&bundle, b"\xff").unwrap();
    let output = run(&executable, &[]);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(
        stderr(&output).starts_with("[fatal] bundle is not UTF-8"),
        "{}",
        stderr(&output)
    );
    std::fs::remove_file(&bundle).unwrap();
    let output = run(&executable, &[]);
    assert_eq!(code(&output), 1);
    assert!(
        stderr(&output).starts_with("[fatal] could not read bundle"),
        "{}",
        stderr(&output)
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn launch_settings_that_do_not_decode_are_fatal_and_name_the_field() {
    let _one_at_a_time = one_at_a_time();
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
            "[fatal] launch.json: the object has an unknown key; format 1 defines format, app, name, menuBarApp, window and updates\n",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","updates":{}}"#,
            "[fatal] launch.json: updates.key is missing\n",
        ),
        (
            r#"{"format":2,"app":"com.example.notes"}"#,
            "[fatal] launch.json format 2 was written by a newer dekto; this runner reads format 1\n",
        ),
    ] {
        let directory = Directory::new().unwrap();
        let output = std::process::Command::new(app(&directory, Some(launch)))
            .env("HOME", directory.0.join("home"))
            .output()
            .unwrap();
        assert_eq!(code(&output), 1, "{launch}");
        assert_eq!(stderr(&output), message, "{launch}");
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn without_launch_settings_no_arguments_is_still_the_usage_error() {
    let _one_at_a_time = one_at_a_time();
    let directory = Directory::new().unwrap();
    let output = run(&app(&directory, None), &[]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).starts_with("usage:"), "{}", stderr(&output));
}

#[test]
fn arguments_given_to_a_packaged_executable_parse_as_always() {
    let _one_at_a_time = one_at_a_time();
    let directory = Directory::new().unwrap();
    let executable = app(&directory, Some(LAUNCH));
    let version = run(&executable, &["--version"]);
    assert_eq!(code(&version), 0);
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .starts_with("dekto-runner ")
    );
    let usage = run(&executable, &["--bad"]);
    assert_eq!(code(&usage), 2);
    assert!(stderr(&usage).starts_with("usage:"));
    let missing = run(&executable, &["/nonexistent/dekto-test-bundle.js"]);
    assert_eq!(code(&missing), 1);
    assert!(stderr(&missing).starts_with("[fatal] could not read bundle"));
}

/// The embedded package's sequence.
const EMBEDDED: u64 = 1;

/// `<directory>/Notes.app` with update settings for the test app and key in its
/// `launch.json`, and an embedded package of [`EMBEDDED`] that holds `bundle`, signed with
/// the test key, as `Resources/dekto/package`.
fn updating_app(directory: &Directory, bundle: &[u8]) -> PathBuf {
    let key = base64(&test_key().unwrap().to_bytes());
    let launch = format!(r#"{{"format":1,"app":"{TEST_APP}","updates":{{"key":"{key}"}}}}"#);
    let executable = app(directory, Some(&launch));
    TestPackage {
        app: TEST_APP,
        sequence: EMBEDDED,
        protocol: dekto_core::PROTOCOL_VERSION,
        host_interface: dekto_js::HOST_INTERFACE_VERSION,
        bundle,
        assets: &[],
        modules: &[],
    }
    .write(
        &directory
            .0
            .join("Notes.app/Contents/Resources/dekto/package"),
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
    let _one_at_a_time = one_at_a_time();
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
    assert_eq!(code(&output), 1, "{}", stderr(&output));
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
            .join("Notes.app/Contents/Resources/dekto/package"),
    )
    .unwrap()
    .map(|entry| entry.unwrap().file_name())
    .collect();
    resources.sort();
    assert_eq!(resources, ["bundle.js", "manifest.json", "manifest.sig"]);
}

#[test]
fn a_home_that_names_no_store_runs_the_embedded_package_and_says_why() {
    let _one_at_a_time = one_at_a_time();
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
        assert_eq!(code(&output), 1, "{home:?}: {}", stderr(&output));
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
    let _one_at_a_time = one_at_a_time();
    let directory = Directory::new().unwrap();
    let executable = updating_app(&directory, b"console.log(1);");
    // One byte changed after signing; the byte is not UTF-8, so a run that missed the
    // change would still stop before a window, at the script.
    let bundle = directory
        .0
        .join("Notes.app/Contents/Resources/dekto/package/bundle.js");
    std::fs::write(&bundle, b"\xffonsole.log(1);").unwrap();
    let home = directory.0.join("home");
    let output = std::process::Command::new(&executable)
        .env("HOME", &home)
        .output()
        .unwrap();
    assert_eq!(code(&output), 1, "{}", stderr(&output));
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
            .join("Notes.app/Contents/Resources/dekto/package/manifest.sig"),
    )
    .unwrap();
    let unsigned = Directory::new().unwrap();
    let output = std::process::Command::new(&executable)
        .env("HOME", &unsigned.0)
        .output()
        .unwrap();
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(
        stderr(&output).starts_with("[fatal] the embedded update package: "),
        "{}",
        stderr(&output)
    );
    assert!(!store(&unsigned.0).exists());
}

/// The run `launch` describes for a `Notes.app` in `directory`, with `home` as `HOME`.
fn packaged_run(directory: &Directory, launch: &str, home: &Path) -> dekto_runner::Arguments {
    let executable = app(directory, Some(launch));
    dekto_runner::Packaged::find(&[], Some(&executable))
        .unwrap()
        .arguments(Some(home.as_os_str()))
        .unwrap()
}

#[test]
fn a_packaged_app_is_its_launch_settings_app_with_or_without_updates() {
    let _one_at_a_time = one_at_a_time();
    let home = Path::new("/Users/someone");
    let storage = |app: &str| {
        dekto_runner::StorageLocation::Directory(
            home.join("Library/Application Support")
                .join(app)
                .join("storage"),
        )
    };
    let plain = Directory::new().unwrap();
    let arguments = packaged_run(&plain, LAUNCH, home);
    assert!(arguments.updates.is_none());
    assert_eq!(
        arguments.app().map(dekto_updates::AppId::as_str),
        Some("com.example.notes")
    );
    assert_eq!(
        arguments.storage(Some(home.as_os_str())),
        storage("com.example.notes")
    );
    let key = base64(&test_key().unwrap().to_bytes());
    let updating = Directory::new().unwrap();
    let arguments = packaged_run(
        &updating,
        &format!(r#"{{"format":1,"app":"{TEST_APP}","updates":{{"key":"{key}"}}}}"#),
        home,
    );
    let updates = arguments.updates.as_ref().expect("update settings");
    assert_eq!(arguments.app(), Some(&updates.app));
    assert_eq!(
        arguments.app().map(dekto_updates::AppId::as_str),
        Some(TEST_APP)
    );
    // Beside the update store, not inside it.
    assert_eq!(arguments.storage(Some(home.as_os_str())), storage(TEST_APP));
}
