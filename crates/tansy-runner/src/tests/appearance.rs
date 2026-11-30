//! Host interface 6 end to end: a bundle's `__tansy.setColorScheme` reaches the window
//! through the runner, its environment listener hears the forced scheme with the next
//! sample, and the next session starts following the system again.
use super::{TestResult, stage::Stage};
use crate::Outcome;
use tansy_core::ColorScheme;

/// Logs the startup scheme and every later one the session hears, then commits nothing.
const LISTENS: &str = "console.log('start '+__tansy.startup.environment.color_scheme);
    __tansy.listenEnvironment((now)=>console.log('now '+now.color_scheme));
    __tansy.commit({version:__tansy.startup.version,ops:[]});";

#[test]
fn a_bundle_forces_its_scheme_and_the_next_session_follows_the_system() -> TestResult {
    let mut stage = Stage::open()?;
    let first = stage.load(&format!("{LISTENS}__tansy.setColorScheme('dark');"));
    stage.wait(first, "log: start light");
    // The request precedes the end of the script, so the turn after `loaded` applies it.
    stage.wait(first, "loaded");
    stage.native.settle();
    assert_eq!(stage.native.color_scheme(), ColorScheme::Dark);
    stage.native.advance_clock(100);
    stage.wait(first, "log: now dark");
    let second = stage.load(LISTENS);
    stage.wait(second, "log: start light");
    stage.wait(second, "loaded");
    stage.native.settle();
    assert_eq!(stage.native.color_scheme(), ColorScheme::Light);
    stage.native.advance_clock(1_000);
    assert!(
        !stage
            .of(second)
            .iter()
            .any(|what| what.starts_with("log: now")),
        "{:?}",
        stage.of(second)
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_failed_session_forces_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    let failed = stage.load(
        "__tansy.commit({version:__tansy.startup.version,ops:[]});
         setTimeout(()=>{__tansy.setColorScheme('dark');console.log('asked');});
         throw new Error('boom');",
    );
    stage.wait(failed, "log: asked");
    stage.native.settle();
    assert_eq!(stage.native.color_scheme(), ColorScheme::Light);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
