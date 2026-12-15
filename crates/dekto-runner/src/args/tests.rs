use super::*;
use dekto_updates::AppId;
use std::os::unix::ffi::OsStrExt;

#[test]
fn titlebar_accepted_forms_and_default() -> Result<(), UsageError> {
    use dekto_gpui::Titlebar;
    assert_eq!(
        Arguments::parse(["bundle"].map(Into::into))?
            .window
            .titlebar,
        Titlebar::Standard
    );
    for (value, expected) in [
        ("standard", Titlebar::Standard),
        ("transparent", Titlebar::Transparent { height: 52.0 }),
        ("transparent:28", Titlebar::Transparent { height: 28.0 }),
        ("transparent:96", Titlebar::Transparent { height: 96.0 }),
        ("transparent:40.5", Titlebar::Transparent { height: 40.5 }),
    ] {
        assert_eq!(
            Arguments::parse(["bundle", "--titlebar", value].map(Into::into))?
                .window
                .titlebar,
            expected
        );
    }
    Ok(())
}

fn command(arguments: &[&str]) -> Result<Command, UsageError> {
    Command::parse(arguments.iter().map(Into::into))
}

#[test]
fn dev_takes_the_window_s_flags_and_no_others() -> Result<(), UsageError> {
    let Command::Dev(defaults) = command(&["--dev"])? else {
        panic!("--dev was asked for")
    };
    assert_eq!(defaults.window.title, dekto_gpui::Options::default().title);
    assert_eq!(defaults.app, None);
    let Command::Dev(DevArguments { window, app }) = command(&[
        "--dev",
        "--title",
        "App",
        "--width",
        "320",
        "--height",
        "240",
        "--titlebar",
        "transparent:40",
    ])?
    else {
        panic!("--dev was asked for")
    };
    assert_eq!(app, None);
    assert_eq!(window.title, "App");
    assert_eq!(window.width.to_bits(), 320.0_f32.to_bits());
    assert_eq!(window.height.to_bits(), 240.0_f32.to_bits());
    assert_eq!(
        window.titlebar,
        dekto_gpui::Titlebar::Transparent { height: 40.0 }
    );
    for (arguments, error) in [
        (vec!["--dev", "--timings"], UsageError::DevTimings),
        (vec!["--dev", "--development"], UsageError::Syntax),
        (vec!["--dev", "app.js"], UsageError::Syntax),
        (vec!["--dev", "--dev"], UsageError::Syntax),
        (
            vec!["--dev", "--title", "a", "--title", "b"],
            UsageError::Syntax,
        ),
        (vec!["--dev", "--help"], UsageError::Help),
        (vec!["app.js", "--dev"], UsageError::Syntax),
        (vec!["--title", "a", "--dev"], UsageError::Syntax),
    ] {
        assert_eq!(command(&arguments).err(), Some(error), "{arguments:?}");
    }
    Ok(())
}

#[test]
fn the_menu_bar_flag_is_taken_by_every_run_and_is_off_without_it() -> Result<(), UsageError> {
    for arguments in [vec!["app.js"], vec!["--dev"]] {
        assert!(!window(&arguments)?.menu_bar_app, "{arguments:?}");
        let mut asked = arguments.clone();
        asked.extend(["--title", "Notes", "--menu-bar-app"]);
        let asked = window(&asked)?;
        assert!(asked.menu_bar_app, "{arguments:?}");
        assert_eq!(asked.title, "Notes");
        // It takes no value, and is given once.
        for wrong in [["--menu-bar-app", "true"], ["--menu-bar-app"; 2]] {
            let mut arguments = arguments.clone();
            arguments.extend(wrong);
            assert_eq!(command(&arguments).err(), Some(UsageError::Syntax));
        }
    }
    let Command::Run(updating) = with_updates(&["--menu-bar-app"])? else {
        panic!("a package was given")
    };
    assert!(updating.window.menu_bar_app);
    Ok(())
}

#[test]
fn only_a_dev_quit_removes_delivered_notifications() -> Result<(), UsageError> {
    let Command::Dev(dev) = command(&["--dev", "--title", "App"])? else {
        panic!("--dev was asked for")
    };
    assert!(dev.window.remove_delivered_notifications_at_quit);
    let Command::Run(run) = command(&["app.js", "--title", "App"])? else {
        panic!("a bundle was given")
    };
    assert!(!run.window.remove_delivered_notifications_at_quit);
    Ok(())
}

#[test]
fn no_command_line_has_the_develop_menu_by_itself() -> Result<(), UsageError> {
    let menu = |command: Command| match command {
        Command::Run(run) => run.window.develop_menu,
        Command::Dev(dev) => dev.window.develop_menu,
        _ => panic!("the command has a window"),
    };
    for arguments in [&["app.js"][..], &["app.js", "--timings"], &["--dev"]] {
        assert!(menu(command(arguments)?).is_none(), "{arguments:?}");
    }
    assert!(menu(with_updates(&[])?).is_none());
    // `dev::run` gives it to the window it serves, so nothing else has a flag for it.
    for flag in ["--develop-menu", "--reload"] {
        assert_eq!(
            command(&["app.js", flag]).err(),
            Some(UsageError::Syntax),
            "{flag}"
        );
    }
    Ok(())
}

#[test]
fn version_takes_json_and_nothing_else() {
    assert!(matches!(
        command(&["--version"]),
        Ok(Command::Version { json: false })
    ));
    assert!(matches!(
        command(&["--version", "--json"]),
        Ok(Command::Version { json: true })
    ));
    for arguments in [
        vec!["--version", "--title"],
        vec!["--version", "--json", "--json"],
        vec!["--json", "--version"],
        vec!["app.js", "--version"],
    ] {
        assert_eq!(
            command(&arguments).err(),
            Some(UsageError::Syntax),
            "{arguments:?}"
        );
    }
}

#[test]
fn module_types_takes_nothing_else() {
    assert!(matches!(
        command(&["--module-types"]),
        Ok(Command::ModuleTypes)
    ));
    for arguments in [
        vec!["--module-types", "--json"],
        vec!["--module-types", "--module-types"],
        vec!["--module-types", "app.js"],
        vec!["--version", "--module-types"],
        vec!["--dev", "--module-types"],
        vec!["app.js", "--module-types"],
    ] {
        assert_eq!(
            command(&arguments).err(),
            Some(UsageError::Syntax),
            "{arguments:?}"
        );
    }
    assert!(
        UsageError::Syntax
            .to_string()
            .ends_with("\n       dekto-runner --module-types")
    );
}

#[test]
fn a_bundle_is_run_as_before() {
    assert!(matches!(
        command(&["app.js", "--timings", "--development"]),
        Ok(Command::Run(Arguments {
            timings: true,
            development: true,
            ..
        }))
    ));
    assert_eq!(command(&[]).err(), Some(UsageError::Syntax));
    assert_eq!(command(&["--help"]).err(), Some(UsageError::Help));
}

#[test]
fn titlebar_bad_values_and_repeated_flag() {
    for value in [
        "",
        "other",
        "standard:52",
        "transparent:",
        "transparent:52pt",
        "transparent:NaN",
        "transparent:inf",
        "transparent:-inf",
        "transparent:27.99",
        "transparent:96.01",
        "transparent:0",
        "transparent:52:52",
    ] {
        assert_eq!(
            Arguments::parse(["bundle", "--titlebar", value].map(Into::into)).err(),
            Some(UsageError::Titlebar)
        );
    }
    assert_eq!(
        Arguments::parse(["bundle", "--titlebar"].map(Into::into)).err(),
        Some(UsageError::Titlebar)
    );
    assert_eq!(
        Arguments::parse(
            [
                "bundle",
                "--titlebar",
                "standard",
                "--titlebar",
                "transparent"
            ]
            .map(Into::into)
        )
        .err(),
        Some(UsageError::Syntax)
    );
    assert!(UsageError::Syntax.to_string().contains("--titlebar"));
}

/// The test key's base64, a valid key.
fn test_key() -> String {
    dekto_updates::testing::base64(&dekto_updates::testing::test_key().unwrap().to_bytes())
}

/// `app.js` with every update flag and `extra` after them.
fn with_updates(extra: &[&str]) -> Result<Command, UsageError> {
    let key = test_key();
    let mut arguments = vec![
        "app",
        "--update-app",
        "dev.dekto.test",
        "--update-key",
        &key,
        "--update-store",
        "/tmp/store",
    ];
    arguments.extend_from_slice(extra);
    command(&arguments)
}

#[test]
fn update_settings_come_all_together() {
    let Ok(Command::Run(arguments)) = with_updates(&["--timings"]) else {
        panic!("every update flag was given")
    };
    let updates = arguments.updates.expect("update settings");
    assert_eq!(updates.app.as_str(), "dev.dekto.test");
    assert_eq!(updates.key, dekto_updates::testing::test_key().unwrap());
    assert!(
        matches!(&updates.store, StoreLocation::Directory(store) if store == std::path::Path::new("/tmp/store")),
        "{:?}",
        updates.store
    );
    assert_eq!(arguments.bundle, std::path::Path::new("app"));
    assert!(arguments.timings);
    // Without them the bundle runs as before.
    let Ok(Command::Run(plain)) = command(&["app.js", "--timings"]) else {
        panic!("a bundle was given")
    };
    assert!(plain.updates.is_none());
}

#[test]
fn every_update_flag_misuse_is_its_own_usage_error() {
    use dekto_updates::{AppIdError, KeyError};
    let key = test_key();
    let key = key.as_str();
    for (arguments, error) in [
        (
            vec!["app", "--update-app", "dev.dekto.test"],
            UsageError::PartialUpdates,
        ),
        (vec!["app", "--update-key", key], UsageError::PartialUpdates),
        (
            vec!["app", "--update-store", "/tmp/store"],
            UsageError::PartialUpdates,
        ),
        (
            vec!["app", "--update-app", "dev.dekto.test", "--update-key", key],
            UsageError::PartialUpdates,
        ),
        (
            vec!["app", "--update-key", key, "--update-store", "/tmp/store"],
            UsageError::PartialUpdates,
        ),
        (
            vec!["app", "--update-app", ""],
            UsageError::UpdateApp(AppIdError::Labels),
        ),
        (
            vec!["app", "--update-app", "notes"],
            UsageError::UpdateApp(AppIdError::Labels),
        ),
        (
            vec!["app", "--update-app", "Dev.Dekto"],
            UsageError::UpdateApp(AppIdError::Label),
        ),
        (
            vec!["app", "--update-key", ""],
            UsageError::UpdateKey(KeyError::Encoding),
        ),
        (
            vec!["app", "--update-key", "AAAA"],
            UsageError::UpdateKey(KeyError::Encoding),
        ),
        (vec!["app", "--update-store", ""], UsageError::UpdateStore),
        (vec!["app", "--update-app"], UsageError::Syntax),
        (vec!["app", "--update-key"], UsageError::Syntax),
        (vec!["app", "--update-store"], UsageError::Syntax),
        (
            vec!["--dev", "--update-app", "dev.dekto.test"],
            UsageError::DevUpdates,
        ),
        (vec!["--dev", "--update-key", key], UsageError::DevUpdates),
        (
            vec!["--dev", "--update-store", "/tmp/store"],
            UsageError::DevUpdates,
        ),
    ] {
        assert_eq!(command(&arguments).err(), Some(error), "{arguments:?}");
    }
    for repeated in ["--update-app", "--update-key", "--update-store"] {
        let value = if repeated == "--update-key" {
            key
        } else {
            "dev.dekto.other"
        };
        assert_eq!(
            with_updates(&[repeated, value]).err(),
            Some(UsageError::Syntax),
            "{repeated}"
        );
    }
}

#[cfg(unix)]
#[test]
fn update_values_that_are_not_utf_8_are_refused_by_their_flag() {
    use std::os::unix::ffi::OsStringExt;
    let bytes = || std::ffi::OsString::from_vec(vec![b'a', 0xff, b'.', b'b']);
    for (flag, error) in [
        (
            "--update-app",
            UsageError::UpdateApp(dekto_updates::AppIdError::Label),
        ),
        (
            "--update-key",
            UsageError::UpdateKey(dekto_updates::KeyError::Encoding),
        ),
    ] {
        assert_eq!(
            Command::parse(["app".into(), flag.into(), bytes()]).err(),
            Some(error)
        );
    }
}

#[test]
fn an_update_source_is_a_local_directory_given_with_the_update_settings() {
    let source = |value: &str| match with_updates(&["--update-source", value]) {
        Ok(Command::Run(arguments)) => Ok(arguments.updates.expect("update settings").source),
        Ok(_) => panic!("a bundle was given"),
        Err(error) => Err(error),
    };
    let directory = |path: &str| Ok(Some(UpdateSource::Directory(path.into())));
    assert_eq!(source("/tmp/source"), directory("/tmp/source"));
    // Names that only look like part of a URL are directories.
    for name in [
        "./https://example.com",
        "1http://x",
        "a:/b",
        "https:/x",
        "source",
    ] {
        assert_eq!(source(name), directory(name), "{name}");
    }
    let Ok(Command::Run(without)) = with_updates(&[]) else {
        panic!("every update flag was given")
    };
    assert_eq!(without.updates.expect("update settings").source, None);
    assert_eq!(source(""), Err(UsageError::UpdateSource));
    for (arguments, error) in [
        (
            vec!["app", "--update-source", "/tmp/source"],
            UsageError::SourceWithoutUpdates,
        ),
        (
            vec![
                "app",
                "--update-app",
                "dev.dekto.test",
                "--update-source",
                "/tmp/source",
            ],
            UsageError::PartialUpdates,
        ),
        (vec!["app", "--update-source"], UsageError::Syntax),
        (
            vec!["--dev", "--update-source", "/tmp/source"],
            UsageError::DevUpdates,
        ),
    ] {
        assert_eq!(command(&arguments).err(), Some(error), "{arguments:?}");
    }
    assert_eq!(
        with_updates(&["--update-source", "/a", "--update-source", "/b"]).err(),
        Some(UsageError::Syntax)
    );
}

/// The source `--update-source <value>` gives, after every other update flag.
fn source_of(value: impl Into<std::ffi::OsString>) -> Result<Option<UpdateSource>, UsageError> {
    let key = test_key();
    let mut arguments: Vec<std::ffi::OsString> = [
        "app",
        "--update-app",
        "dev.dekto.test",
        "--update-key",
        &key,
        "--update-store",
        "/tmp/store",
        "--update-source",
    ]
    .map(Into::into)
    .into();
    arguments.push(value.into());
    match Command::parse(arguments)? {
        Command::Run(arguments) => Ok(arguments.updates.expect("update settings").source),
        other => panic!("a bundle was given: {other:?}"),
    }
}

#[test]
fn an_update_source_may_be_an_https_url_parsed_with_the_production_configuration() {
    use dekto_updates::{HttpsConfig, HttpsSource, UrlError};
    for url in [
        "https://example.com/updates",
        "https://example.com/updates/",
        "HTTPS://example.com",
        "https://127.0.0.1:8443/u",
        "https://[::1]/u",
    ] {
        // The one parser, with the named timeouts and Mozilla's roots: the command line
        // has no way to name another trust root.
        let expected = HttpsSource::new(url, HttpsConfig::default()).unwrap();
        assert_eq!(expected.config(), &HttpsConfig::default());
        assert_eq!(
            source_of(url),
            Ok(Some(UpdateSource::Https(expected))),
            "{url}"
        );
    }
    // Any other scheme, and nothing falls back to plain HTTP.
    for url in [
        "http://localhost",
        "http://example.com/updates",
        "file:///tmp/source",
        "git+ssh://host/updates",
        "S3://bucket",
        "httpss://example.com",
    ] {
        assert_eq!(source_of(url), Err(UsageError::SourceScheme), "{url}");
    }
    for (url, error) in [
        ("https://user@example.com/u", UrlError::Userinfo),
        ("https://user:secret@example.com/u", UrlError::Userinfo),
        ("https://example.com/u?channel=beta", UrlError::Query),
        ("https://example.com/u#top", UrlError::Fragment),
        ("https://", UrlError::Host),
        ("https://exa mple.com/u", UrlError::Host),
        ("https://example.com:0/u", UrlError::Port),
        ("https://example.com:65536/u", UrlError::Port),
        ("https://example.com:http/u", UrlError::Port),
        ("https://example.com:/u", UrlError::Port),
        ("https://example.com/a b", UrlError::Path),
    ] {
        assert_eq!(source_of(url), Err(UsageError::SourceUrl(error)), "{url}");
    }
    assert_eq!(
        UsageError::SourceScheme.to_string(),
        "--update-source takes a local directory or an https:// URL; no other URL scheme is supported"
    );
    assert_eq!(
        UsageError::SourceUrl(UrlError::Query).to_string(),
        "--update-source: an update source URL must not have a query"
    );
    // Still never under --dev, whatever the source.
    assert_eq!(
        command(&["--dev", "--update-source", "https://example.com/u"]).err(),
        Some(UsageError::DevUpdates)
    );
}

#[cfg(unix)]
#[test]
fn an_https_source_that_is_not_utf_8_is_refused_for_the_part_it_is_in() {
    use dekto_updates::UrlError;
    use std::os::unix::ffi::OsStringExt;
    for (bytes, error) in [
        (b"https://ex\xffample.com/u".to_vec(), UrlError::Host),
        (b"https://example.com/\xff".to_vec(), UrlError::Path),
    ] {
        assert_eq!(
            source_of(std::ffi::OsString::from_vec(bytes)),
            Err(UsageError::SourceUrl(error))
        );
    }
}

#[cfg(unix)]
#[test]
fn an_update_source_that_is_not_utf_8_is_kept_as_given() {
    use std::os::unix::ffi::OsStringExt;
    let directory = std::ffi::OsString::from_vec(vec![b'/', b'a', 0xff]);
    let key = test_key();
    let mut arguments: Vec<std::ffi::OsString> = [
        "app",
        "--update-app",
        "dev.dekto.test",
        "--update-key",
        &key,
        "--update-store",
        "/tmp/store",
        "--update-source",
    ]
    .map(Into::into)
    .into();
    arguments.push(directory.clone());
    let Ok(Command::Run(parsed)) = Command::parse(arguments) else {
        panic!("every update flag was given")
    };
    assert_eq!(
        parsed.updates.expect("update settings").source,
        Some(UpdateSource::Directory(directory.into()))
    );
}

fn window(arguments: &[&str]) -> Result<dekto_gpui::Options, UsageError> {
    match command(arguments)? {
        Command::Run(run) => Ok(run.window),
        Command::Dev(dev) => Ok(dev.window),
        Command::Version { .. } | Command::ModuleTypes => panic!("a window was asked for"),
    }
}

/// A minimum's bits, so a conversion that changes the value fails.
fn bits(minimum: Option<f32>) -> Option<u32> {
    minimum.map(f32::to_bits)
}

#[test]
fn a_minimum_size_is_taken_on_either_axis_alone_in_either_flag_order() -> Result<(), UsageError> {
    let defaults = window(&["app.js"])?;
    assert_eq!((defaults.min_width, defaults.min_height), (None, None));
    let wide = window(&["app.js", "--min-width", "300"])?;
    assert_eq!(bits(wide.min_width), Some(300.0_f32.to_bits()));
    assert_eq!(wide.min_height, None);
    let tall = window(&["--dev", "--min-height", "2.4e2"])?;
    assert_eq!(tall.min_width, None);
    assert_eq!(bits(tall.min_height), Some(240.0_f32.to_bits()));
    // A minimum equal to the default size is accepted.
    let both = window(&["app.js", "--min-height", "480", "--min-width", "640"])?;
    assert_eq!(bits(both.min_width), Some(640.0_f32.to_bits()));
    assert_eq!(bits(both.min_height), Some(480.0_f32.to_bits()));
    // The size a minimum is checked against may come after it.
    for arguments in [
        ["app.js", "--min-width", "900", "--width", "1000"],
        ["--dev", "--width", "1000", "--min-width", "900"],
    ] {
        let window = window(&arguments)?;
        assert_eq!(bits(window.min_width), Some(900.0_f32.to_bits()));
        assert_eq!(window.width.to_bits(), 1000.0_f32.to_bits());
    }
    Ok(())
}

#[test]
fn a_minimum_larger_than_the_initial_size_is_refused_naming_both() {
    use dekto_gpui::{MinimumSizeError, WindowAxis};
    let above = |axis, minimum, initial| {
        UsageError::Minimum(MinimumSizeError::AboveInitial {
            axis,
            minimum,
            initial,
        })
    };
    for (arguments, error) in [
        (
            vec!["app.js", "--min-width", "640.5"],
            above(WindowAxis::Width, 640.5, 640.0),
        ),
        (
            vec!["app.js", "--min-width", "301", "--width", "300"],
            above(WindowAxis::Width, 301.0, 300.0),
        ),
        (
            vec!["--dev", "--min-height", "481"],
            above(WindowAxis::Height, 481.0, 480.0),
        ),
        (
            vec!["--dev", "--height", "200", "--min-height", "200.5"],
            above(WindowAxis::Height, 200.5, 200.0),
        ),
    ] {
        assert_eq!(command(&arguments).err(), Some(error), "{arguments:?}");
    }
    assert_eq!(
        command(&["app.js", "--width", "300", "--min-width", "320"])
            .err()
            .map(|error| error.to_string()),
        Some(
            "the minimum width (320 points) is larger than the initial width (300 points); the window would open smaller than its own minimum"
                .into()
        )
    );
}

#[test]
fn a_minimum_that_is_not_finite_positive_points_is_refused_by_its_flag() {
    for (flag, dimension) in [
        ("--min-width", Dimension::MinWidth),
        ("--min-height", Dimension::MinHeight),
    ] {
        for value in ["0", "-1", "NaN", "inf", "", "x"] {
            assert_eq!(
                command(&["app.js", flag, value]).err(),
                Some(UsageError::Dimension(dimension)),
                "{flag} {value}"
            );
        }
        assert_eq!(
            command(&["--dev", flag]).err(),
            Some(UsageError::Dimension(dimension))
        );
        assert_eq!(
            command(&["app.js", flag, "1", flag, "1"]).err(),
            Some(UsageError::Syntax)
        );
    }
    assert_eq!(
        UsageError::Dimension(Dimension::MinWidth).to_string(),
        "minimum width must be finite positive points"
    );
}

/// The run's app id for `arguments`, or the usage error.
fn app_of(arguments: &[&str]) -> Result<Option<String>, UsageError> {
    match command(arguments)? {
        Command::Run(run) => Ok(run.app().map(|app| app.as_str().to_owned())),
        Command::Dev(dev) => Ok(dev.app.map(|app| app.as_str().to_owned())),
        Command::Version { .. } | Command::ModuleTypes => panic!("{arguments:?} asks for a run"),
    }
}

#[test]
fn app_names_the_run_for_a_bundle_and_under_dev() {
    for arguments in [
        &["app.js", "--app", "com.example.notes"][..],
        &["app.js", "--title", "Notes", "--app", "com.example.notes"],
        &["--dev", "--app", "com.example.notes"],
        &["--dev", "--app", "com.example.notes", "--width", "320"],
    ] {
        assert_eq!(
            app_of(arguments),
            Ok(Some("com.example.notes".to_owned())),
            "{arguments:?}"
        );
    }
    assert_eq!(app_of(&["app.js"]), Ok(None));
    assert_eq!(app_of(&["--dev"]), Ok(None));
    // With update settings the run is the app they trust.
    let Ok(Command::Run(updating)) = with_updates(&[]) else {
        panic!("every update flag was given")
    };
    assert_eq!(updating.app().map(AppId::as_str), Some("dev.dekto.test"));
}

#[test]
fn app_takes_the_update_app_rule_and_refuses_every_other_id() {
    let long = format!("com.{}", "a".repeat(dekto_updates::MAX_APP_ID_LENGTH));
    for id in [
        "",
        "notes",
        "Com.Example.Notes",
        "com..example",
        ".com.example",
        "com.example.",
        "com.example/notes",
        "../com.example",
        "com.example.-notes",
        "com.example.notes\0",
        "com.example.n\u{f6}tes",
        "--title",
        &long,
    ] {
        let rule = AppId::new(id).expect_err(id);
        for mode in [&["app.js"][..], &["--dev"]] {
            let arguments: Vec<&str> = mode.iter().copied().chain(["--app", id]).collect();
            assert_eq!(
                command(&arguments).err(),
                Some(UsageError::App(rule)),
                "{arguments:?}"
            );
        }
    }
    assert_eq!(
        UsageError::App(dekto_updates::AppIdError::Labels).to_string(),
        "--app: the app id needs two or more dot-separated labels, such as com.example.notes"
    );
    // Text that is not UTF-8 has a byte no label allows.
    let not_utf8 = std::ffi::OsStr::from_bytes(b"com.example.\xff").to_owned();
    for mode in ["app.js", "--dev"] {
        assert_eq!(
            Command::parse([mode.into(), "--app".into(), not_utf8.clone()]).err(),
            Some(UsageError::App(dekto_updates::AppIdError::Label)),
            "{mode}"
        );
    }
}

#[test]
fn app_is_given_once_with_a_value_and_never_with_update_settings() {
    for arguments in [
        &["app.js", "--app"][..],
        &["--dev", "--app"],
        &["app.js", "--app", "com.example.a", "--app", "com.example.a"],
        &["app.js", "--app", "com.example.a", "--app", "com.example.b"],
        &["--dev", "--app", "com.example.a", "--app", "com.example.b"],
    ] {
        assert_eq!(
            command(arguments).err(),
            Some(UsageError::Syntax),
            "{arguments:?}"
        );
    }
    // One run, one id: the update settings name the app, so --app beside them is refused,
    // even when it names the same app.
    for id in ["dev.dekto.test", "com.example.other"] {
        assert_eq!(
            with_updates(&["--app", id]).err(),
            Some(UsageError::AppWithUpdates),
            "{id}"
        );
    }
    assert_eq!(
        command(&[
            "app.js",
            "--app",
            "dev.dekto.test",
            "--update-app",
            "dev.dekto.test"
        ])
        .err(),
        Some(UsageError::AppWithUpdates)
    );
    assert!(UsageError::Syntax.to_string().contains("--app <id>"));
}

/// The storage location of `arguments`' run with `home` as `HOME`.
fn storage_of(arguments: &[&str], home: Option<&std::ffi::OsStr>) -> StorageLocation {
    match command(arguments).unwrap() {
        Command::Run(run) => run.storage(home),
        Command::Dev(dev) => dev.storage(home),
        Command::Version { .. } | Command::ModuleTypes => panic!("{arguments:?} asks for a run"),
    }
}

#[test]
fn storage_is_under_the_app_s_own_directory_with_its_own_name_under_dev() {
    let home = Some(std::ffi::OsStr::new("/Users/someone"));
    let directory = |path: &str| StorageLocation::Directory(std::path::PathBuf::from(path));
    assert_eq!(
        storage_of(&["app.js", "--app", "com.example.notes"], home),
        directory("/Users/someone/Library/Application Support/com.example.notes/storage")
    );
    assert_eq!(
        storage_of(&["--dev", "--app", "com.example.notes"], home),
        directory("/Users/someone/Library/Application Support/com.example.notes/storage-dev")
    );
    let Ok(Command::Run(updating)) = with_updates(&[]) else {
        panic!("every update flag was given")
    };
    assert_eq!(
        updating.storage(home),
        directory("/Users/someone/Library/Application Support/dev.dekto.test/storage")
    );
    assert_eq!(
        storage_of(
            &["app.js", "--app", "com.example.notes"],
            Some("/".as_ref())
        ),
        directory("/Library/Application Support/com.example.notes/storage")
    );
}

#[test]
fn storage_is_unavailable_without_an_app_id_or_a_usable_home() {
    let no_app = StorageLocation::Unavailable(StorageUnavailable::NoAppId);
    // No id comes first: such a run needs no HOME.
    for home in [Some("/Users/someone"), Some("home"), None] {
        let home = home.map(std::ffi::OsStr::new);
        assert_eq!(storage_of(&["app.js"], home), no_app, "{home:?}");
        assert_eq!(storage_of(&["--dev"], home), no_app, "{home:?}");
    }
    for (home, error) in [
        (None, HomeError::Unset),
        (Some(std::ffi::OsStr::new("")), HomeError::Empty),
        (
            Some(std::ffi::OsStr::new("Users/someone")),
            HomeError::Relative,
        ),
        (Some(std::ffi::OsStr::new("~")), HomeError::Relative),
        (
            Some(std::ffi::OsStr::from_bytes(b"/Users/\xff")),
            HomeError::NotUtf8,
        ),
    ] {
        let unavailable = StorageLocation::Unavailable(StorageUnavailable::Home(error));
        for arguments in [
            &["app.js", "--app", "com.example.notes"][..],
            &["--dev", "--app", "com.example.notes"],
        ] {
            assert_eq!(
                storage_of(arguments, home),
                unavailable,
                "{arguments:?} {home:?}"
            );
        }
    }
    assert_eq!(
        StorageUnavailable::NoAppId.to_string(),
        "the app has no app id; set \"dekto\".app in package.json, or start the runner with --app <id>"
    );
    assert_eq!(
        StorageUnavailable::Home(HomeError::Unset).to_string(),
        "HOME is not set"
    );
}
