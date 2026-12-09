//! A session's app fonts as the runner reads them and hands them on (FONTS-1): a bundle's
//! fonts are found by listing the `assets` beside it and an update package's from the
//! face files its manifest lists; the session's JS is told every family they declare,
//! and the faces that could not load are reported as warnings before it starts.
use super::{
    ImageTestDirectory, TestResult,
    reports::watched,
    stage::{HELLO, Single, WATCHDOG, Watch},
    updates::{EMBEDDED, Launcher},
};
use crate::{Outcome, observer::Line, sessions::Bundle, timings::Timings};
use dekto_js::Output;
use std::time::Instant;

const INTER: &[u8] = include_bytes!("../../../../fixtures/fonts/Inter-Regular.ttf");
const FIRA_MONO: &[u8] = include_bytes!("../../../../fixtures/fonts/FiraMono-Medium.ttf");

/// Logs the font families the session's startup declares.
const LOG_FONTS: &str = "console.log(JSON.stringify(__dekto.startup.fonts));";

/// The names of the milestones `timings` holds, without their times.
fn milestones(timings: &Timings) -> Vec<String> {
    timings
        .lines()
        .iter()
        .map(|line| {
            let line = line.strip_prefix("[timings] ").unwrap();
            line.split_once(':').unwrap().0.to_owned()
        })
        .collect()
}

#[test]
fn a_bundle_declares_the_families_beside_it_and_warns_about_faces_that_did_not_load() -> TestResult
{
    let directory = ImageTestDirectory::new()?;
    let fonts = directory.0.join("assets/fonts");
    std::fs::create_dir_all(fonts.join("Inter"))?;
    std::fs::create_dir_all(fonts.join("Broken"))?;
    std::fs::write(fonts.join("Inter/Inter-Regular.ttf"), INTER)?;
    std::fs::write(fonts.join("Broken/x.ttf"), b"not a font")?;
    let path = directory.0.join("app.js");
    std::fs::write(&path, format!("{HELLO}{LOG_FONTS}"))?;
    let timings = Timings::new(Instant::now());
    let bundle = Bundle::beside_assets(&path, Some(&timings))?;
    assert_eq!(
        milestones(&timings),
        ["bundle read", "fonts read", "later commits"]
    );

    let process = watched(|output| matches!(output, Output::Console { .. }));
    let mut single = Single::open(process.settings, bundle, None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert_eq!(single.close(), Outcome::Success);
    // A family whose every face failed stays declared, and draws in the system font.
    assert_eq!(
        *process.printed.0.lock().unwrap(),
        [
            Line::Error(
                "[warn] fonts: Broken/x.ttf: not a single TrueType or OpenType font".into()
            ),
            Line::Error(
                "[warn] fonts: Broken: no face loaded, so its text uses the system font".into()
            ),
            Line::Output(r#"[log] ["Broken","Inter"]"#.into()),
        ]
    );
    Ok(())
}

#[test]
fn a_package_declares_the_fonts_its_manifest_lists_and_no_other() -> TestResult {
    let launcher = Launcher::new();
    let embedded = launcher.write(
        "embedded",
        EMBEDDED,
        format!("{HELLO}{LOG_FONTS}").as_bytes(),
        &[("assets/fonts/Inter/Inter-Regular.ttf", INTER)],
        dekto_core::PROTOCOL_VERSION,
    );
    // A face file in the package that its signed manifest does not list.
    std::fs::create_dir_all(embedded.join("assets/fonts/Fira"))?;
    std::fs::write(
        embedded.join("assets/fonts/Fira/FiraMono-Medium.ttf"),
        FIRA_MONO,
    )?;
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, r#"log: ["Inter"]"#);
    assert_eq!(single.close(), Outcome::Success);
    Ok(())
}
