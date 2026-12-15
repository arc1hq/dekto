use super::*;
use crate::tests::ImageTestDirectory;
use crate::{Command, HomeError, UsageError};

const LAUNCH: &str = r#"{"format":1,"app":"com.example.notes","window":{"title":"Notes","width":640.5,"height":480,"titlebar":"transparent:40"}}"#;

/// The test-only update key, as `dekto keygen` prints it.
const TEST_KEY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/updates/test-key.pub"
));

/// `<directory>/Notes.app/Contents/MacOS/Notes`, the executable of a bundle whose
/// `Resources/dekto` has `launch` as `launch.json` if given; the executable is not written.
pub(crate) fn app(directory: &Path, launch: Option<&str>) -> PathBuf {
    app_named(directory, "Notes", launch)
}

/// [`app`] with `<name>.app` and `MacOS/<name>`, each spelled exactly as `name` is.
fn app_named(directory: &Path, name: &str, launch: Option<&str>) -> PathBuf {
    let contents = directory.join(format!("{name}.app")).join("Contents");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    let resources = contents.join("Resources/dekto");
    std::fs::create_dir_all(resources.join("package")).unwrap();
    if let Some(launch) = launch {
        std::fs::write(resources.join("launch.json"), launch).unwrap();
    }
    contents.join("MacOS").join(name)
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
        dekto_gpui::Titlebar::Transparent { height: 40.0 }
    );
}

/// What `dekto package` writes for a fixed config; the CLI's suite asserts it writes
/// these exact bytes (`packages/dekto-cli/src/launch-settings.test.ts`).
const CLI_LAUNCH: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/packaging/launch.json"
));

#[test]
fn the_launch_settings_dekto_package_writes_decode_to_its_config() {
    let settings = LaunchSettings::decode(CLI_LAUNCH).unwrap();
    assert_eq!(settings.app.as_str(), "com.example.notes");
    assert_eq!(settings.name.as_deref(), Some("Caf\u{e9} Notes"));
    assert_eq!(settings.window.title, "Notes \u{270e}");
    assert_eq!(settings.window.width.to_bits(), 1280.0_f32.to_bits());
    assert_eq!(settings.window.height.to_bits(), 860.5_f32.to_bits());
    assert_eq!(
        settings.window.titlebar,
        dekto_gpui::Titlebar::Transparent { height: 40.0 }
    );
}

#[test]
fn a_minimum_size_is_read_on_either_axis_alone() {
    let window = |members: &str| {
        decode(&format!(
            r#"{{"format":1,"app":"com.example.notes","window":{{{members}}}}}"#
        ))
        .unwrap()
        .window
    };
    let bits = |minimum: Option<f32>| minimum.map(f32::to_bits);
    let defaults = window("");
    assert_eq!((defaults.min_width, defaults.min_height), (None, None));
    let wide = window(r#""minWidth":300"#);
    assert_eq!(bits(wide.min_width), Some(300.0_f32.to_bits()));
    assert_eq!(wide.min_height, None);
    let tall = window(r#""minHeight":2.4e2"#);
    assert_eq!(tall.min_width, None);
    assert_eq!(bits(tall.min_height), Some(240.0_f32.to_bits()));
    // Equal to the default size, and to a size stated after it.
    let both = window(r#""minHeight":480,"minWidth":900,"width":900"#);
    assert_eq!(bits(both.min_width), Some(900.0_f32.to_bits()));
    assert_eq!(bits(both.min_height), Some(480.0_f32.to_bits()));
}

#[test]
fn a_minimum_larger_than_the_initial_size_is_refused_naming_the_member_and_both_values() {
    for (members, message) in [
        (
            r#""minWidth":301,"width":300"#,
            "launch.json: window.minWidth: the minimum width (301 points) is larger than the initial width (300 points); the window would open smaller than its own minimum",
        ),
        (
            r#""minHeight":480.5"#,
            "launch.json: window.minHeight: the minimum height (480.5 points) is larger than the initial height (480 points); the window would open smaller than its own minimum",
        ),
        (
            r#""minWidth":"300""#,
            "launch.json: window.minWidth must be a number",
        ),
        (
            r#""minHeight":0"#,
            "launch.json: window.minHeight: minimum height must be finite positive points",
        ),
    ] {
        let text = format!(r#"{{"format":1,"app":"a.b","window":{{{members}}}}}"#);
        assert_eq!(decode(&text).unwrap_err().to_string(), message, "{text}");
    }
}

/// What `dekto package` writes for a fixed config with a minimum size; the CLI's suite
/// asserts it writes these exact bytes (`packages/dekto-cli/src/launch-settings.test.ts`).
const CLI_LAUNCH_MINIMUM: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/packaging/launch-minimum.json"
));

#[test]
fn the_launch_settings_dekto_package_writes_with_a_minimum_size_decode_to_its_config() {
    let settings = LaunchSettings::decode(CLI_LAUNCH_MINIMUM).unwrap();
    assert_eq!(settings.app.as_str(), "com.example.notes");
    assert_eq!(settings.name.as_deref(), Some("Notes"));
    assert_eq!(settings.window.width.to_bits(), 900.0_f32.to_bits());
    assert_eq!(
        settings.window.height.to_bits(),
        dekto_gpui::DEFAULT_WINDOW_HEIGHT.to_bits()
    );
    assert_eq!(
        settings.window.min_width.map(f32::to_bits),
        Some(300.0_f32.to_bits())
    );
    assert_eq!(
        settings.window.min_height.map(f32::to_bits),
        Some(240.5_f32.to_bits())
    );
}

/// What `dekto package` writes for a fixed menu-bar-only config; the CLI's suite asserts it
/// writes these exact bytes (`packages/dekto-cli/src/launch-settings.test.ts`).
const CLI_LAUNCH_MENU_BAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/packaging/launch-menu-bar.json"
));

#[test]
fn the_launch_settings_dekto_package_writes_for_a_menu_bar_app_decode_to_its_config() {
    let settings = LaunchSettings::decode(CLI_LAUNCH_MENU_BAR).unwrap();
    assert!(settings.window.menu_bar_app);
    assert_eq!(settings.window.title, "Notes");
    assert!(settings.updates.is_some());
}

#[test]
fn a_file_is_a_menu_bar_app_s_only_when_it_says_so() {
    let menu_bar_app = |members: &str| {
        let text = format!(r#"{{"format":1,"app":"com.example.notes"{members}}}"#);
        decode(&text).unwrap().window.menu_bar_app
    };
    // Every file from before the key, with a window or without.
    assert!(!menu_bar_app(""));
    assert!(!menu_bar_app(r#","window":{"title":"Notes"}"#));
    assert!(!decode(LAUNCH).unwrap().window.menu_bar_app);
    assert!(!menu_bar_app(r#","menuBarApp":false"#));
    assert!(menu_bar_app(r#","menuBarApp":true"#));
    assert!(menu_bar_app(r#","window":{"title":"a"},"menuBarApp":true"#));
}

/// `dekto package` refuses a title that is not well-formed Unicode because the escape
/// `JSON.stringify` writes for a lone surrogate is refused here.
#[test]
fn a_title_with_a_lone_surrogate_escape_is_refused() {
    let text = r#"{"format":1,"app":"com.example.notes","window":{"title":"Notes\ud800"}}"#;
    assert!(matches!(decode(text), Err(LaunchError::Json(_))), "{text}");
}

#[test]
fn the_window_and_each_of_its_members_are_optional() {
    let defaults = dekto_gpui::Options::default();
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
fn the_menu_of_dekto_dev_is_no_setting_of_an_app() {
    assert_eq!(
        refused(r#"{"format":1,"app":"com.example.notes","developMenu":true}"#),
        "UnknownKey { object: Root }"
    );
    assert_eq!(
        refused(r#"{"format":1,"app":"com.example.notes","window":{"developMenu":true}}"#),
        "UnknownKey { object: Window }"
    );
}

#[test]
fn a_missing_unknown_or_duplicate_key_is_refused_by_name() {
    for (text, error) in [
        (
            r#"{"app":"com.example.notes"}"#,
            "Missing { field: Format }",
        ),
        (r#"{"format":1}"#, "Missing { field: App }"),
        (
            r#"{"format":1,"app":"com.example.notes","icon":"x"}"#,
            "UnknownKey { object: Root }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","updates":{}}"#,
            "Missing { field: UpdatesKey }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","updates":{"source":"/srv/updates"}}"#,
            "Missing { field: UpdatesKey }",
        ),
        (
            format!(
                r#"{{"format":1,"app":"com.example.notes","updates":{{"key":"{TEST_KEY}","store":"/tmp"}}}}"#
            ).as_str(),
            "UnknownKey { object: Updates }",
        ),
        (
            format!(
                r#"{{"format":1,"app":"com.example.notes","updates":{{"key":"{TEST_KEY}"}},"updates":{{"key":"{TEST_KEY}"}}}}"#
            ).as_str(),
            "DuplicateKey { object: Root }",
        ),
        (
            format!(
                r#"{{"format":1,"app":"com.example.notes","updates":{{"key":"{TEST_KEY}","key":"{TEST_KEY}"}}}}"#
            ).as_str(),
            "DuplicateKey { object: Updates }",
        ),
        (
            format!(
                r#"{{"format":1,"app":"com.example.notes","updates":{{"key":"{TEST_KEY}","source":"/a","source":"/a"}}}}"#
            ).as_str(),
            "DuplicateKey { object: Updates }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"size":1}}"#,
            "UnknownKey { object: Window }",
        ),
        // It is the app's, not the main window's and not the updates'.
        (
            r#"{"format":1,"app":"com.example.notes","window":{"menuBarApp":true}}"#,
            "UnknownKey { object: Window }",
        ),
        (
            format!(
                r#"{{"format":1,"app":"com.example.notes","updates":{{"key":"{TEST_KEY}","menuBarApp":true}}}}"#
            ).as_str(),
            "UnknownKey { object: Updates }",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","menuBarApp":true,"menuBarApp":true}"#,
            "DuplicateKey { object: Root }",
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
            r#"{"format":1,"app":"com.example.notes","name":"Notes","name":"Notes"}"#,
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
            r#"{"format":1,"app":"a.b","name":1}"#,
            wrong("Name", "String"),
        ),
        (
            r#"{"format":1,"app":"a.b","name":null}"#,
            wrong("Name", "String"),
        ),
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
        (
            r#"{"format":1,"app":"a.b","updates":[]}"#,
            wrong("Updates", "Object"),
        ),
        (
            r#"{"format":1,"app":"a.b","updates":null}"#,
            wrong("Updates", "Object"),
        ),
        (
            r#"{"format":1,"app":"a.b","updates":{"key":1}}"#,
            wrong("UpdatesKey", "String"),
        ),
        (
            r#"{"format":1,"app":"a.b","updates":{"key":null}}"#,
            wrong("UpdatesKey", "String"),
        ),
        (
            format!(r#"{{"format":1,"app":"a.b","updates":{{"key":"{TEST_KEY}","source":1}}}}"#)
                .as_str(),
            wrong("UpdatesSource", "String"),
        ),
        (
            format!(r#"{{"format":1,"app":"a.b","updates":{{"key":"{TEST_KEY}","source":null}}}}"#)
                .as_str(),
            wrong("UpdatesSource", "String"),
        ),
    ] {
        assert_eq!(refused(text), error, "{text}");
    }
}

#[test]
fn a_menu_bar_key_that_is_no_boolean_is_refused_by_name() {
    for value in [r#""true""#, "1", "0", "null", "{}", "[true]"] {
        assert_eq!(
            refused(&format!(
                r#"{{"format":1,"app":"a.b","menuBarApp":{value}}}"#
            )),
            "WrongType { field: MenuBarApp, expected: Boolean }",
            "{value}"
        );
    }
}

#[test]
fn the_messages_name_the_field_and_never_echo_the_file() {
    for (text, message) in [
        (
            r#"{"format":1,"app":"com.example.notes","secret":1}"#,
            "launch.json: the object has an unknown key; format 1 defines format, app, name, menuBarApp, window and updates",
        ),
        (
            r#"{"format":1,"app":"a.b","name":"secret/"}"#,
            r#"launch.json: name holds "/" or ":""#,
        ),
        (
            r#"{"format":1,"app":"a.b","name":"secret secret secret secret secret secret secret secret secret secret secret secret secret secret secret secret secret secret secret"}"#,
            "launch.json: name is 132 UTF-8 bytes, more than 128",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","updates":{"key":"secret"}}"#,
            "launch.json: updates.key: the update key is not the base64 of 32 bytes",
        ),
        (
            format!(r#"{{"format":1,"app":"a.b","updates":{{"key":"{TEST_KEY}","secret":1}}}}"#).as_str(),
            "launch.json: updates has an unknown key; format 1 defines key and source",
        ),
        (
            format!(r#"{{"format":1,"app":"a.b","updates":{{"key":"{TEST_KEY}","source":"secret"}}}}"#).as_str(),
            "launch.json: updates.source must be an absolute directory or an https:// URL",
        ),
        (
            format!(r#"{{"format":1,"app":"a.b","updates":{{"key":"{TEST_KEY}","source":"https://secret@h"}}}}"#).as_str(),
            "launch.json: updates.source: an update source URL must not name a user",
        ),
        (
            r#"{"format":1,"app":"a.b","updates":{}}"#,
            "launch.json: updates.key is missing",
        ),
        (
            r#"{"format":1,"app":"com.example.notes","window":{"secret":1}}"#,
            "launch.json: window has an unknown key; format 1 defines title, width, height, titlebar, minWidth and minHeight",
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
        (
            r#"{"format":1,"app":"a.b","menuBarApp":"secret"}"#,
            "launch.json: menuBarApp must be a boolean",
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
        "launch.json format 2 was written by a newer dekto; this runner reads format 1"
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
        ("notes", dekto_updates::AppIdError::Labels),
        ("com.Example.notes", dekto_updates::AppIdError::Label),
        ("com..notes", dekto_updates::AppIdError::Label),
        ("com.-notes", dekto_updates::AppIdError::Label),
    ] {
        let text = format!(r#"{{"format":1,"app":"{app}"}}"#);
        assert_eq!(refused(&text), format!("App({error:?})"), "{app}");
        assert_eq!(dekto_updates::AppId::new(app), Err(error), "{app}");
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
        ("minWidth", "0", "--min-width", "0"),
        ("minWidth", "1e39", "--min-width", "1e39"),
        ("minWidth", "640.5", "--min-width", "640.5"),
        ("minHeight", "-1", "--min-height", "-1"),
        ("minHeight", "481", "--min-height", "481"),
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
        dekto_gpui::Titlebar::Transparent { height: 52.0 }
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
    let resources = directory.0.join("Notes.app/Contents/Resources/dekto");
    assert_eq!(packaged.resources, resources);
    let arguments = packaged.arguments(None).unwrap();
    assert_eq!(arguments.bundle, resources.join("package/bundle.js"));
    assert_eq!(arguments.window.title, "Notes");
    assert_eq!(arguments.window.width.to_bits(), 640.5_f32.to_bits());
    assert_eq!(arguments.window.height.to_bits(), 480.0_f32.to_bits());
    assert_eq!(
        arguments.window.titlebar,
        dekto_gpui::Titlebar::Transparent { height: 40.0 }
    );
    assert!(!arguments.timings);
    assert!(!arguments.development);
    assert!(arguments.window.develop_menu.is_none());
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

// Escapes keep each name's Unicode form fixed: "\u{e9}" is "é" as one code point (NFC),
// "e\u{301}" the same letter decomposed (NFD).

/// Seen on macOS 26 (desk-10): an app packaged as "Café Counter" has a precomposed `.app`
/// directory on disk, but started with `open` its executable's path names the directory
/// decomposed, and a menu named from the path did not match its NFC menu bar title.
#[test]
fn a_packaged_app_s_menu_name_is_the_name_it_states_whatever_form_its_path_takes() {
    let directory = ImageTestDirectory::new().unwrap();
    let written = "Caf\u{e9} Counter";
    let reported = "Cafe\u{301} Counter";
    // The directory is spelled as the path reports it, so the test needs no file system
    // that treats the two forms as one name.
    let executable = app_named(
        &directory.0,
        reported,
        Some(&format!(
            r#"{{"format":1,"app":"com.example.counter","name":"{written}","window":{{"title":"Counter"}}}}"#
        )),
    );
    let arguments = Packaged::find(&[], Some(&executable))
        .unwrap()
        .arguments(None)
        .unwrap();
    assert_eq!(arguments.app_name.as_deref(), Some(written));
    assert_eq!(crate::menu_name(&arguments, Some(&executable)), written);
    // A file that states no name keeps the rule from before: the directory's name as the
    // path spells it.
    let other = ImageTestDirectory::new().unwrap();
    let executable = app_named(
        &other.0,
        reported,
        Some(r#"{"format":1,"app":"com.example.counter","window":{"title":"Counter"}}"#),
    );
    let arguments = Packaged::find(&[], Some(&executable))
        .unwrap()
        .arguments(None)
        .unwrap();
    assert_eq!(arguments.app_name, None);
    assert_eq!(crate::menu_name(&arguments, Some(&executable)), reported);
    // A run from the command line states none either.
    let Ok(Command::Run(arguments)) = Command::parse(["notes.js".into()]) else {
        panic!("a bundle runs");
    };
    assert_eq!(arguments.app_name, None);
    assert_eq!(crate::menu_name(&arguments, Some(&executable)), reported);
    assert_eq!(crate::menu_name(&arguments, None), "Dekto");
}

#[test]
fn the_name_follows_the_app_name_rule_of_dekto_package() {
    // The cases of packages/dekto-cli/src/macos-bundle.test.ts the runner can tell apart
    // without Unicode normalisation; the names refused there only for their decomposed
    // length are accepted here.
    let max = MAX_APP_NAME_BYTES;
    for name in [
        "Notes".to_owned(),
        "Dekto gallery".to_owned(),
        "a".to_owned(),
        "Notes 2.0".to_owned(),
        "Caf\u{e9} \u{270e}".to_owned(),
        "Notes.".to_owned(),
        "x".repeat(max),
        format!("{}xx", "\u{e9}".repeat(42)),
        format!("{}xx", "e\u{301}".repeat(42)),
        format!("{}xx", "\u{2126}".repeat(42)),
        "Notes & <Co>".to_owned(),
        "\u{e9}".repeat(max / 2),
        "\u{d55c}".repeat(15),
        "a\u{fffd}b".to_owned(),
    ] {
        assert_eq!(app_name_rule(&name), Ok(()), "{name:?}");
        let text = format!(
            r#"{{"format":1,"app":"a.b","name":{}}}"#,
            json_string(&name)
        );
        assert_eq!(decode(&text).unwrap().name.as_deref(), Some(name.as_str()));
    }
    for (name, error) in [
        (String::new(), AppNameError::Empty),
        ("x".repeat(max + 1), AppNameError::TooLong { bytes: 129 }),
        (
            format!("{}x", "\u{e9}".repeat(max / 2)),
            AppNameError::TooLong { bytes: 129 },
        ),
        (
            format!("{}xxx", "\u{2126}".repeat(42)),
            AppNameError::TooLong { bytes: 129 },
        ),
        ("a/b".to_owned(), AppNameError::Separator),
        ("a:b".to_owned(), AppNameError::Separator),
        ("a\0b".to_owned(), AppNameError::Control),
        ("a\nb".to_owned(), AppNameError::Control),
        ("a\tb".to_owned(), AppNameError::Control),
        ("a\u{7f}b".to_owned(), AppNameError::Control),
        ("a\u{85}b".to_owned(), AppNameError::Control),
        ("\u{85}a".to_owned(), AppNameError::Control),
        ("a\u{fffe}".to_owned(), AppNameError::Noncharacter),
        ("a\u{ffff}".to_owned(), AppNameError::Noncharacter),
        (".Notes".to_owned(), AppNameError::Dot),
        ("..".to_owned(), AppNameError::Dot),
        (" Notes".to_owned(), AppNameError::Space),
        ("Notes ".to_owned(), AppNameError::Space),
        ("Notes\u{a0}".to_owned(), AppNameError::Space),
        ("\u{3000}Notes".to_owned(), AppNameError::Space),
        ("\u{feff}Notes".to_owned(), AppNameError::Space),
        ("Notes\u{2028}".to_owned(), AppNameError::Space),
    ] {
        assert_eq!(app_name_rule(&name), Err(error), "{name:?}");
        let text = format!(
            r#"{{"format":1,"app":"a.b","name":{}}}"#,
            json_string(&name)
        );
        assert_eq!(refused(&text), format!("Name({error:?})"), "{name:?}");
    }
    assert_eq!(
        decode(r#"{"format":1,"app":"a.b","name":""}"#)
            .unwrap_err()
            .to_string(),
        "launch.json: name is empty"
    );
}

/// `text` as a JSON string, escaped as `JSON.stringify` escapes it.
fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap()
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
        packaged.arguments(None),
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
        let resources = directory.0.join(bundle).join("Contents/Resources/dekto");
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
        "/usr/local/bin/dekto-runner",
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
        .join("Notes.app/Contents/Resources/dekto/launch.json");
    std::fs::create_dir(&settings).unwrap();
    let packaged = Packaged::find(&[], Some(&executable)).expect("a directory is found");
    assert!(matches!(
        packaged.arguments(None),
        Err(LaunchError::NotAFile)
    ));
    std::fs::remove_dir(&settings).unwrap();
    let real = directory.0.join("real.json");
    std::fs::write(&real, LAUNCH).unwrap();
    std::os::unix::fs::symlink(&real, &settings).unwrap();
    let packaged = Packaged::find(&[], Some(&executable)).expect("a symlink is found");
    assert!(matches!(
        packaged.arguments(None),
        Err(LaunchError::NotAFile)
    ));
    // With nothing packaged, no arguments is the usage error it always was.
    assert_eq!(
        Command::parse(std::iter::empty()).err(),
        Some(UsageError::Syntax)
    );
}

/// `launch.json` for `com.example.notes` with `updates` holding `members` after the key.
fn with_updates(members: &str) -> String {
    format!(r#"{{"format":1,"app":"com.example.notes","updates":{{"key":"{TEST_KEY}"{members}}}}}"#)
}

#[test]
fn updates_take_the_key_and_source_by_the_rules_of_their_flags() {
    let key = dekto_updates::testing::test_key().unwrap();
    let settings = decode(&with_updates("")).unwrap();
    let updates = settings.updates.expect("updates");
    assert_eq!(updates.key, key);
    assert_eq!(updates.source, None);
    let source = |members: &str| {
        decode(&with_updates(members))
            .unwrap()
            .updates
            .unwrap()
            .source
    };
    assert_eq!(
        source(r#","source":"/srv/notes updates""#),
        Some(UpdateSource::Directory("/srv/notes updates".into()))
    );
    let Some(UpdateSource::Https(https)) =
        source(r#","source":"https://updates.example.com/notes""#)
    else {
        panic!("an https:// source")
    };
    assert_eq!(https.base(), "https://updates.example.com/notes/");
    assert_eq!(https.config(), &dekto_updates::HttpsConfig::default());
    // Without `updates` there are none.
    assert!(decode(LAUNCH).unwrap().updates.is_none());
}

#[test]
fn an_update_key_or_source_that_its_flag_refuses_is_refused_by_name() {
    // The identity point, of small order.
    let mut identity = [0; 32];
    identity[0] = 1;
    let weak = dekto_updates::testing::base64(&identity);
    for (members, error) in [
        (r#","source":"""#.to_owned(), "EmptySource"),
        (r#","source":"updates""#.to_owned(), "RelativeSource"),
        (r#","source":"./updates""#.to_owned(), "RelativeSource"),
        // Not a URL, so a directory, and a relative one.
        (r#","source":"./https://x""#.to_owned(), "RelativeSource"),
        (
            r#","source":"http://example.com""#.to_owned(),
            "SourceScheme",
        ),
        (r#","source":"file:///srv""#.to_owned(), "SourceScheme"),
        (
            r#","source":"https://user@example.com""#.to_owned(),
            "SourceUrl(Userinfo)",
        ),
        (
            r#","source":"https://example.com/?a""#.to_owned(),
            "SourceUrl(Query)",
        ),
        (
            r#","source":"https://example.com:0""#.to_owned(),
            "SourceUrl(Port)",
        ),
    ] {
        assert_eq!(refused(&with_updates(&members)), error, "{members}");
    }
    for (key, error) in [
        ("", "Key(Encoding)"),
        // Not canonical: 43 characters, and unpadded.
        (TEST_KEY.trim_end_matches('='), "Key(Encoding)"),
        (weak.as_str(), "Key(Weak)"),
    ] {
        let text = format!(r#"{{"format":1,"app":"a.b","updates":{{"key":"{key}"}}}}"#);
        assert_eq!(refused(&text), error, "{key}");
    }
    assert_eq!(
        decode(&with_updates(r#","source":"http://example.com""#))
            .unwrap_err()
            .to_string(),
        "launch.json: updates.source takes an absolute directory or an https:// URL; no other URL scheme is supported"
    );
    assert_eq!(
        decode(&with_updates(r#","source":"""#))
            .unwrap_err()
            .to_string(),
        "launch.json: updates.source is empty; it needs an absolute directory or an https:// URL"
    );
}

/// What `dekto package` writes with `"dekto".updates`; the CLI's suite asserts it writes
/// these exact bytes (`packages/dekto-cli/src/launch-settings.test.ts`).
const CLI_LAUNCH_UPDATES: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/packaging/launch-updates.json"
));

#[test]
fn the_launch_settings_dekto_package_writes_with_updates_decode_to_its_config() {
    let settings = LaunchSettings::decode(CLI_LAUNCH_UPDATES).unwrap();
    assert_eq!(settings.app.as_str(), "com.example.notes");
    assert_eq!(settings.name.as_deref(), Some("Notes"));
    assert_eq!(settings.window.title, "Notes");
    let updates = settings.updates.unwrap();
    assert_eq!(updates.key, dekto_updates::testing::test_key().unwrap());
    let Some(UpdateSource::Https(https)) = updates.source else {
        panic!("an https:// source")
    };
    assert_eq!(https.base(), "https://updates.example.com/notes/");
}

#[test]
fn the_store_is_under_home_only_when_home_is_absolute_utf8() {
    let app = dekto_updates::AppId::new("com.example.notes").unwrap();
    let location = |home: Option<&OsStr>| match store_location(home, &app) {
        StoreLocation::Directory(directory) => Ok(directory),
        StoreLocation::Unavailable(error) => Err(error),
    };
    assert_eq!(
        location(Some(OsStr::new("/Users/someone"))),
        Ok(PathBuf::from(
            "/Users/someone/Library/Application Support/com.example.notes/updates"
        ))
    );
    assert_eq!(
        location(Some(OsStr::new("/"))),
        Ok(PathBuf::from(
            "/Library/Application Support/com.example.notes/updates"
        ))
    );
    assert_eq!(location(None), Err(HomeError::Unset));
    assert_eq!(location(Some(OsStr::new(""))), Err(HomeError::Empty));
    assert_eq!(
        location(Some(OsStr::new("Users/someone"))),
        Err(HomeError::Relative)
    );
    assert_eq!(location(Some(OsStr::new("~"))), Err(HomeError::Relative));
    {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(
            location(Some(OsStr::from_bytes(b"/Users/\xff"))),
            Err(HomeError::NotUtf8)
        );
    }
    assert_eq!(HomeError::Unset.to_string(), "HOME is not set");
    assert_eq!(
        HomeError::Relative.to_string(),
        "HOME is not an absolute path"
    );
}

#[test]
fn with_updates_the_package_is_the_embedded_package_and_the_store_is_under_home() {
    let directory = ImageTestDirectory::new().unwrap();
    let launch = format!(
        r#"{{"format":1,"app":"com.example.notes","window":{{"title":"Notes"}},"updates":{{"key":"{TEST_KEY}","source":"/srv/updates"}}}}"#
    );
    let executable = app(&directory.0, Some(&launch));
    let packaged = Packaged::find(&[], Some(&executable)).unwrap();
    let resources = directory.0.join("Notes.app/Contents/Resources/dekto");
    let arguments = packaged
        .arguments(Some(OsStr::new("/Users/someone")))
        .unwrap();
    // The package directory, as `--update-*` takes it, not its bundle.js.
    assert_eq!(arguments.bundle, resources.join("package"));
    assert_eq!(arguments.window.title, "Notes");
    let updates = arguments.updates.expect("update settings");
    assert_eq!(updates.app.as_str(), "com.example.notes");
    assert_eq!(updates.key, dekto_updates::testing::test_key().unwrap());
    assert_eq!(
        updates.source,
        Some(UpdateSource::Directory("/srv/updates".into()))
    );
    assert!(
        matches!(
            &updates.store,
            StoreLocation::Directory(store)
                if store == Path::new("/Users/someone/Library/Application Support/com.example.notes/updates")
        ),
        "{:?}",
        updates.store
    );
    // A HOME that names no store still launches: the launch reports it.
    let arguments = packaged.arguments(None).unwrap();
    assert!(matches!(
        arguments.updates.expect("update settings").store,
        StoreLocation::Unavailable(HomeError::Unset)
    ));
    // Without `updates`, HOME is not read.
    let plain = app(&directory.0, Some(LAUNCH));
    let arguments = Packaged::find(&[], Some(&plain))
        .unwrap()
        .arguments(Some(OsStr::new("/Users/someone")))
        .unwrap();
    assert_eq!(arguments.bundle, resources.join("package/bundle.js"));
    assert!(arguments.updates.is_none());
}
