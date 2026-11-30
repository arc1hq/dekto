use super::*;
use crate::tests::ImageTestDirectory;
use crate::{Command, UsageError};

const LAUNCH: &str = r#"{"format":1,"app":"com.example.notes","window":{"title":"Notes","width":640.5,"height":480,"titlebar":"transparent:40"}}"#;

/// `<directory>/Notes.app/Contents/MacOS/Notes`, the executable of a bundle whose
/// `Resources/tansy` has `launch` as `launch.json` if given; the executable is not written.
pub(crate) fn app(directory: &Path, launch: Option<&str>) -> PathBuf {
    let contents = directory.join("Notes.app/Contents");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    let resources = contents.join("Resources/tansy");
    std::fs::create_dir_all(resources.join("package")).unwrap();
    if let Some(launch) = launch {
        std::fs::write(resources.join("launch.json"), launch).unwrap();
    }
    contents.join("MacOS/Notes")
}

fn decode(text: &str) -> Result<LaunchSettings, LaunchError> {
    LaunchSettings::decode(text.as_bytes())
}

/// The error `text` decodes to, as its `Debug` form, which names the variant and field.
fn refused(text: &str) -> String {
    format!("{:?}", decode(text).expect_err(text))
}

#[test]
fn a_full_file_sets_the_app_and_every_window_member() {
    let settings = decode(LAUNCH).unwrap();
    assert_eq!(settings.app.as_str(), "com.example.notes");
    assert_eq!(settings.window.title, "Notes");
    assert_eq!(settings.window.width.to_bits(), 640.5_f32.to_bits());
    assert_eq!(settings.window.height.to_bits(), 480.0_f32.to_bits());
    assert_eq!(
        settings.window.titlebar,
        tansy_gpui::Titlebar::Transparent { height: 40.0 }
    );
}

/// What `tansy package` writes for a fixed config; the CLI's suite asserts it writes
/// these exact bytes (`packages/tansy-cli/src/launch-settings.test.ts`).
const CLI_LAUNCH: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/packaging/launch.json"
));

#[test]
fn the_launch_settings_tansy_package_writes_decode_to_its_config() {
    let settings = LaunchSettings::decode(CLI_LAUNCH).unwrap();
    assert_eq!(settings.app.as_str(), "com.example.notes");
    assert_eq!(settings.window.title, "Notes \u{270e}");
    assert_eq!(settings.window.width.to_bits(), 1280.0_f32.to_bits());
    assert_eq!(settings.window.height.to_bits(), 860.5_f32.to_bits());
    assert_eq!(
        settings.window.titlebar,
        tansy_gpui::Titlebar::Transparent { height: 40.0 }
    );
}

/// `tansy package` refuses a title that is not well-formed Unicode because the escape
/// `JSON.stringify` writes for a lone surrogate is refused here.
#[test]
fn a_title_with_a_lone_surrogate_escape_is_refused() {
    let text = r#"{"format":1,"app":"com.example.notes","window":{"title":"Notes\ud800"}}"#;
    assert!(matches!(decode(text), Err(LaunchError::Json(_))), "{text}");
}

#[test]
fn the_window_and_each_of_its_members_are_optional() {
    let defaults = tansy_gpui::Options::default();
    for text in [
        r#"{"format":1,"app":"com.example.notes"}"#,
        r#"{"window":{},"app":"com.example.notes","format":1}"#,
    ] {
        let window = decode(text).unwrap().window;
        assert_eq!(window.title, defaults.title, "{text}");
        assert_eq!(window.width.to_bits(), defaults.width.to_bits(), "{text}");
        assert_eq!(window.height.to_bits(), defaults.height.to_bits(), "{text}");
        assert_eq!(window.titlebar, defaults.titlebar, "{text}");
    }
    let window = decode(r#"{"format":1,"app":"com.example.notes","window":{"height":1e2}}"#)
        .unwrap()
        .window;
    assert_eq!(window.height.to_bits(), 100.0_f32.to_bits());
    assert_eq!(window.width.to_bits(), defaults.width.to_bits());
    assert_eq!(window.title, defaults.title);
}

#[test]
fn a_missing_unknown_or_duplicate_key_is_refused_by_name() {
    for (text, error) in [
        (
            r#"{"app":"com.example.notes"}"#,
            "Missing { field: Format }",
        ),
        (r#"{"format":1}"#, "Missing { field: App }"),
        // `updates` is not part of format 1 yet.
        (
            r#"{"format":1,"app":"com.example.notes","updates":{}}"#,
            "UnknownKey { object: Root }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"size":1}}"#,
            "UnknownKey { object: Window }",
        ),
        (
            r#"{"format":1,"format":1,"app":"com.example.notes"}"#,
            "DuplicateKey { object: Root }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","app":"com.example.notes"}"#,
            "DuplicateKey { object: Root }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{},"window":{}}"#,
            "DuplicateKey { object: Root }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"title":"a","title":"a"}}"#,
            "DuplicateKey { object: Window }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"width":1,"width":1}}"#,
            "DuplicateKey { object: Window }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"height":1,"height":1}}"#,
            "DuplicateKey { object: Window }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"titlebar":"standard","titlebar":"standard"}}"#,
            "DuplicateKey { object: Window }",
        ),
    ] {
        assert_eq!(refused(text), error, "{text}");
    }
}

#[test]
fn a_value_of_the_wrong_type_is_refused_by_name() {
    let wrong = |field: &str, expected: &str| {
        format!("WrongType {{ field: {field}, expected: {expected} }}")
    };
    for (text, error) in [
        ("[]", wrong("Root", "Object")),
        ("null", wrong("Root", "Object")),
        ("\"launch\"", wrong("Root", "Object")),
        (
            r#"{"format":"1","app":"a.b"}"#,
            wrong("Format", "UnsignedInteger"),
        ),
        (
            r#"{"format":1.0,"app":"a.b"}"#,
            wrong("Format", "UnsignedInteger"),
        ),
        (
            r#"{"format":-1,"app":"a.b"}"#,
            wrong("Format", "UnsignedInteger"),
        ),
        (
            r#"{"format":true,"app":"a.b"}"#,
            wrong("Format", "UnsignedInteger"),
        ),
        (
            r#"{"format":null,"app":"a.b"}"#,
            wrong("Format", "UnsignedInteger"),
        ),
        (r#"{"format":1,"app":1}"#, wrong("App", "String")),
        (r#"{"format":1,"app":["a.b"]}"#, wrong("App", "String")),
        (
            r#"{"format":1,"app":"a.b","window":[]}"#,
            wrong("Window", "Object"),
        ),
        (
            r#"{"format":1,"app":"a.b","window":null}"#,
            wrong("Window", "Object"),
        ),
        (
            r#"{"format":1,"app":"a.b","window":{"title":1}}"#,
            wrong("Title", "String"),
        ),
        (
            r#"{"format":1,"app":"a.b","window":{"width":"640"}}"#,
            wrong("Width", "Number"),
        ),
        (
            r#"{"format":1,"app":"a.b","window":{"height":null}}"#,
            wrong("Height", "Number"),
        ),
        (
            r#"{"format":1,"app":"a.b","window":{"titlebar":52}}"#,
            wrong("Titlebar", "String"),
        ),
    ] {
        assert_eq!(refused(text), error, "{text}");
    }
}

#[test]
fn the_messages_name_the_field_and_never_echo_the_file() {
    for (text, message) in [
        (
            r#"{"format":1,"app":"com.example.notes","updates":{"key":"secret"}}"#,
            "launch.json: the object has an unknown key; format 1 defines format, app and window",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"secret":1}}"#,
            "launch.json: window has an unknown key; format 1 defines title, width, height and titlebar",
        ),
        (
            r#"{"format":1,"app":"secret"}"#,
            "launch.json: app: the app id needs two or more dot-separated labels, such as com.example.notes",
        ),
        (
            r#"{"format":1,"app":"a.b","window":{"titlebar":"secret"}}"#,
            "launch.json: window.titlebar: titlebar must be standard, transparent, or transparent:<points> (28..=96; default 52)",
        ),
        (
            r#"{"format":1,"app":"a.b","window":{"width":"secret"}}"#,
            "launch.json: window.width must be a number",
        ),
        (r#"{"format":1}"#, "launch.json: app is missing"),
        ("[]", "launch.json: the document must be an object"),
    ] {
        assert_eq!(decode(text).unwrap_err().to_string(), message, "{text}");
    }
}

#[test]
fn format_is_checked_first_and_only_format_1_is_read() {
    assert_eq!(
        refused(r#"{"format":0,"app":"com.example.notes"}"#),
        "UnsupportedFormat { found: 0 }"
    );
    // A newer format may have keys this one does not know, and lack keys it needs.
    for text in [
        r#"{"format":2,"app":"com.example.notes"}"#,
        r#"{"format":2,"app":"com.example.notes","updates":{},"window":{"size":1}}"#,
        r#"{"format":2}"#,
        r#"{"app":1,"format":2}"#,
    ] {
        assert_eq!(refused(text), "NewerFormat { found: 2 }", "{text}");
    }
    assert_eq!(
        decode(r#"{"format":2}"#).unwrap_err().to_string(),
        "launch.json format 2 was written by a newer tansy; this runner reads format 1"
    );
    assert_eq!(
        decode(r#"{"format":0,"app":"a.b"}"#)
            .unwrap_err()
            .to_string(),
        "launch.json format 0 is not supported; this runner reads format 1"
    );
}

#[test]
fn the_app_id_follows_the_update_app_rule() {
    for (app, error) in [
        ("notes", tansy_updates::AppIdError::Labels),
        ("com.Example.notes", tansy_updates::AppIdError::Label),
        ("com..notes", tansy_updates::AppIdError::Label),
        ("com.-notes", tansy_updates::AppIdError::Label),
    ] {
        let text = format!(r#"{{"format":1,"app":"{app}"}}"#);
        assert_eq!(refused(&text), format!("App({error:?})"), "{app}");
        assert_eq!(tansy_updates::AppId::new(app), Err(error), "{app}");
    }
    let long = format!("com.{}", vec!["a".repeat(63); 4].join("."));
    let text = format!(r#"{{"format":1,"app":"{long}"}}"#);
    assert_eq!(refused(&text), "App(Length)");
}

#[test]
fn each_window_member_follows_the_rule_of_its_flag() {
    for (member, value, flag, flag_value) in [
        ("width", "0", "--width", "0"),
        ("width", "-1", "--width", "-1"),
        ("width", "1e39", "--width", "1e39"),
        ("height", "0", "--height", "0"),
        ("height", "-0.5", "--height", "-0.5"),
        ("titlebar", "\"glass\"", "--titlebar", "glass"),
        (
            "titlebar",
            "\"transparent:20\"",
            "--titlebar",
            "transparent:20",
        ),
        (
            "titlebar",
            "\"transparent:97\"",
            "--titlebar",
            "transparent:97",
        ),
    ] {
        let text = format!(r#"{{"format":1,"app":"a.b","window":{{"{member}":{value}}}}}"#);
        let flag_error =
            crate::Arguments::parse(["bundle", flag, flag_value].map(Into::into)).expect_err(flag);
        let LaunchError::Window { field, error } = decode(&text).expect_err(&text) else {
            panic!("{text}: not a window error")
        };
        assert_eq!(error, flag_error, "{text}");
        assert_eq!(field.to_string(), format!("window.{member}"), "{text}");
    }
    let text = r#"{"format":1,"app":"a.b","window":{"title":"","titlebar":"transparent"}}"#;
    let window = decode(text).unwrap().window;
    assert_eq!(window.title, "");
    assert_eq!(
        window.titlebar,
        tansy_gpui::Titlebar::Transparent { height: 52.0 }
    );
}

#[test]
fn the_file_is_read_at_most_to_its_cap() {
    let cap = usize::try_from(MAX_LAUNCH_SETTINGS_BYTES).unwrap();
    assert_eq!(cap, 16 * 1024);
    let padded = |length: usize| {
        let mut text = LAUNCH.to_owned();
        text.push_str(&" ".repeat(length - LAUNCH.len()));
        text
    };
    assert_eq!(
        decode(&padded(cap)).unwrap().app.as_str(),
        "com.example.notes"
    );
    assert_eq!(refused(&padded(cap + 1)), "TooLarge");
    let directory = ImageTestDirectory::new().unwrap();
    let path = directory.0.join("launch.json");
    std::fs::write(&path, padded(cap)).unwrap();
    assert_eq!(
        LaunchSettings::read(&path).unwrap().app.as_str(),
        "com.example.notes"
    );
    std::fs::write(&path, padded(cap * 4)).unwrap();
    assert!(matches!(
        LaunchSettings::read(&path),
        Err(LaunchError::TooLarge)
    ));
}

#[test]
fn bytes_that_are_not_utf8_or_not_one_json_document_are_refused() {
    assert!(matches!(
        LaunchSettings::decode(b"{\"format\":1,\"app\":\"\xff\"}"),
        Err(LaunchError::Utf8)
    ));
    for text in ["", "{", r#"{"format":1,"app":"a.b"} {}"#, "{format:1}"] {
        assert!(
            matches!(decode(text), Err(LaunchError::Json(_))),
            "{text:?}"
        );
    }
    // Deeper than serde_json nests, and within the size cap.
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    assert!(matches!(decode(&deep), Err(LaunchError::Json(_))));
}

#[test]
fn only_a_regular_file_is_read_and_a_symlink_is_not_followed() {
    let directory = ImageTestDirectory::new().unwrap();
    let file = directory.0.join("real.json");
    std::fs::write(&file, LAUNCH).unwrap();
    let link = directory.0.join("link.json");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let folder = directory.0.join("folder.json");
    std::fs::create_dir(&folder).unwrap();
    let fifo = directory.0.join("fifo.json");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    assert!(LaunchSettings::read(&file).is_ok());
    // Nobody writes to the FIFO: a read that waited on it would hang here.
    for path in [&link, &folder, &fifo] {
        assert!(
            matches!(LaunchSettings::read(path), Err(LaunchError::NotAFile)),
            "{path:?}"
        );
    }
    let missing = LaunchSettings::read(&directory.0.join("missing.json"));
    assert!(
        matches!(&missing, Err(LaunchError::Open(error)) if error.kind() == io::ErrorKind::NotFound),
        "{missing:?}"
    );
}

#[test]
fn an_executable_inside_a_bundle_with_launch_settings_and_no_arguments_is_packaged() {
    let directory = ImageTestDirectory::new().unwrap();
    let executable = app(&directory.0, Some(LAUNCH));
    let packaged = Packaged::find(&[], Some(&executable)).unwrap();
    let resources = directory.0.join("Notes.app/Contents/Resources/tansy");
    assert_eq!(packaged.resources, resources);
    let arguments = packaged.arguments().unwrap();
    assert_eq!(arguments.bundle, resources.join("package/bundle.js"));
    assert_eq!(arguments.window.title, "Notes");
    assert_eq!(arguments.window.width.to_bits(), 640.5_f32.to_bits());
    assert_eq!(arguments.window.height.to_bits(), 480.0_f32.to_bits());
    assert_eq!(
        arguments.window.titlebar,
        tansy_gpui::Titlebar::Transparent { height: 40.0 }
    );
    assert!(!arguments.timings);
    assert!(!arguments.development);
    assert!(arguments.updates.is_none());
    // Any argument, even one the runner refuses, is parsed as always.
    for argument in ["--version", "bundle.js", "--bad", ""] {
        assert_eq!(
            Packaged::find(&[argument.into()], Some(&executable)),
            None,
            "{argument:?}"
        );
    }
    assert_eq!(Packaged::find(&[], None), None);
}

#[test]
fn a_decode_failure_comes_from_the_packaged_app_s_arguments() {
    let directory = ImageTestDirectory::new().unwrap();
    let executable = app(
        &directory.0,
        Some(r#"{"format":1,"app":"a.b","window":{"width":0}}"#),
    );
    let packaged = Packaged::find(&[], Some(&executable)).unwrap();
    assert!(matches!(
        packaged.arguments(),
        Err(LaunchError::Window {
            field: LaunchField::Width,
            error: UsageError::Dimension(Dimension::Width)
        })
    ));
}

#[test]
fn outside_a_bundle_or_without_launch_settings_nothing_is_packaged() {
    let directory = ImageTestDirectory::new().unwrap();
    // Shapes that are not `<X>.app/Contents/MacOS/<file>`, each with a `launch.json` where
    // the packaged layout would put it.
    for (bundle, executable) in [
        ("Notes", "Notes/Contents/MacOS/notes"),
        (".app", ".app/Contents/MacOS/notes"),
        (" .app", " .app/Contents/MacOS/notes"),
        ("Field.app", "Field.app/Contents/Resources/notes"),
        ("Plain.app", "Plain.app/MacOS/notes"),
    ] {
        let resources = directory.0.join(bundle).join("Contents/Resources/tansy");
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(resources.join("launch.json"), LAUNCH).unwrap();
        let executable = directory.0.join(executable);
        assert_eq!(
            Packaged::find(&[], Some(&executable)),
            None,
            "{executable:?}"
        );
    }
    for odd in [
        "/usr/local/bin/tansy-runner",
        "Contents/MacOS/notes",
        "notes",
        "/",
        "",
    ] {
        assert_eq!(Packaged::find(&[], Some(Path::new(odd))), None, "{odd:?}");
    }
    // No launch settings.
    let executable = app(&directory.0, None);
    assert_eq!(Packaged::find(&[], Some(&executable)), None);
    // Launch settings that are not a regular file make the app packaged, and its launch
    // then reports them instead of printing the usage.
    let settings = directory
        .0
        .join("Notes.app/Contents/Resources/tansy/launch.json");
    std::fs::create_dir(&settings).unwrap();
    let packaged = Packaged::find(&[], Some(&executable)).expect("a directory is found");
    assert!(matches!(packaged.arguments(), Err(LaunchError::NotAFile)));
    std::fs::remove_dir(&settings).unwrap();
    let real = directory.0.join("real.json");
    std::fs::write(&real, LAUNCH).unwrap();
    std::os::unix::fs::symlink(&real, &settings).unwrap();
    let packaged = Packaged::find(&[], Some(&executable)).expect("a symlink is found");
    assert!(matches!(packaged.arguments(), Err(LaunchError::NotAFile)));
    // With nothing packaged, no arguments is the usage error it always was.
    assert_eq!(
        Command::parse(std::iter::empty()).err(),
        Some(UsageError::Syntax)
    );
}
