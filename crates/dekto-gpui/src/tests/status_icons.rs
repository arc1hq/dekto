//! Status item icons (TRAY-1): a session loads each bundle PNG off the main thread, keeps
//! the outcomes of the eight most recently used paths, runs at most one load per item and
//! drops a load its item no longer wants; a sync waits for the loads it started, so an
//! item shows its icon at once; an icon that cannot show leaves the item's text and is
//! reported once per source.
use super::apply;
use super::image_loading::TestRoot;
use super::status_items::declare;
use crate::headless::{Headless, StatusCall, StatusImage};
use crate::status_item::icons::{
    IconSource, Icons, Landed, Load, STATUS_ICON_CACHE, STATUS_ICON_REPORTS,
};
use crate::status_item::model::{IconPixels, SessionState, StatusModel};
use crate::status_item::{UnknownSymbol, recorded::Recorded};
use crate::{RenderDiagnostic, StatusIconProblem};
use dekto_assets::{DecodedImage, LoadError};
use dekto_core::{ImageErrorCode, StatusIcon, StatusItem, StatusItems};
use gpui::AppContext as _;
use std::rc::Rc;

/// The 36 px template ring dekto-assets' tests load.
const TEMPLATE_ICON: &[u8] =
    include_bytes!("../../../dekto-assets/tests/fixtures/status-template-36.png");
/// The 72 × 36 px colour icon dekto-assets' tests load.
const COLOUR_ICON: &[u8] =
    include_bytes!("../../../dekto-assets/tests/fixtures/status-colour-72x36.png");

/// An item showing `icon`, titled `title` when given.
fn item(icon: StatusIcon, title: Option<&str>) -> StatusItem {
    StatusItem {
        icon: Some(icon),
        title: title.map(str::to_owned),
        tooltip: None,
        label: None,
        menu: Vec::new(),
    }
}

fn bundle(path: &str) -> StatusIcon {
    StatusIcon::Bundle {
        bundle: path.to_owned(),
        template: true,
    }
}

fn symbol(name: &str) -> StatusIcon {
    StatusIcon::Symbol {
        symbol: name.to_owned(),
    }
}

/// A declaration of one item per path, each showing that bundle icon.
fn bundles(paths: &[&str]) -> StatusItems {
    StatusItems {
        items: paths.iter().map(|path| item(bundle(path), None)).collect(),
    }
}

/// A `width` × 1 image, distinct per width.
fn image(width: u32) -> DecodedImage {
    DecodedImage {
        width,
        height: 1,
        bgra: vec![0; usize::try_from(width).unwrap() * 4],
    }
}

fn missing() -> LoadError {
    LoadError::Io(std::io::ErrorKind::NotFound.into())
}

/// The width of the pixels each of `items`' slots shows from `icons`' cache.
fn shown(icons: &mut Icons, items: &StatusItems) -> Vec<Option<u32>> {
    let mut model = StatusModel::new(items, "Dekto", SessionState::Running);
    icons.show(&mut model);
    model
        .slots()
        .iter()
        .map(|slot| slot.chrome().pixels.as_ref().map(IconPixels::width))
        .collect()
}

/// The paths of `loads`, in order.
fn paths(loads: &[Load]) -> Vec<&str> {
    loads.iter().map(|load| load.path.as_str()).collect()
}

#[test]
fn a_newer_declaration_supersedes_a_running_load_and_its_outcome_is_dropped() {
    let mut icons = Icons::default();
    let mut first = icons.request(&bundles(&["a.png"]));
    assert_eq!(paths(&first), ["a.png"]);
    // The item now wants b.png, but its load of a.png still runs: nothing starts.
    assert_eq!(icons.request(&bundles(&["b.png"])), []);

    assert_eq!(icons.land(first.remove(0), Ok(image(1))), Landed::Stale);
    assert_eq!(shown(&mut icons, &bundles(&["a.png"])), [None]);
    let mut second = icons.request(&bundles(&["b.png"]));
    assert_eq!(paths(&second), ["b.png"]);
    assert_eq!(icons.land(second.remove(0), Ok(image(2))), Landed::Loaded);
    assert_eq!(shown(&mut icons, &bundles(&["b.png"])), [Some(2)]);
    assert_eq!(icons.request(&bundles(&["b.png"])), []);
}

#[test]
fn a_load_whose_item_dropped_its_icon_is_stale_even_if_the_icon_returns() {
    let mut icons = Icons::default();
    let mut load = icons.request(&bundles(&["a.png"]));
    let titled = StatusItems {
        items: vec![item(symbol("star"), None)],
    };
    assert_eq!(icons.request(&titled), []);
    assert_eq!(icons.request(&bundles(&["a.png"])), []);
    // A newer declaration of the same path is a newer generation.
    assert_eq!(icons.land(load.remove(0), Ok(image(1))), Landed::Stale);
    assert_eq!(paths(&icons.request(&bundles(&["a.png"]))), ["a.png"]);
}

#[test]
fn each_item_runs_at_most_one_load_and_settled_closes_once_none_runs() {
    let mut icons = Icons::default();
    assert!(icons.settled().is_none());
    let mut loads = icons.request(&bundles(&["a.png", "b.png"]));
    assert_eq!(paths(&loads), ["a.png", "b.png"]);
    let settled = icons.settled().unwrap();
    assert_eq!(icons.request(&bundles(&["a.png", "b.png"])), []);

    assert_eq!(icons.land(loads.remove(0), Ok(image(1))), Landed::Loaded);
    assert!(!settled.is_closed());
    assert_eq!(icons.land(loads.remove(0), Ok(image(2))), Landed::Loaded);
    assert!(settled.is_closed());
    assert!(icons.settled().is_none());
    assert_eq!(
        shown(&mut icons, &bundles(&["a.png", "b.png"])),
        [Some(1), Some(2)]
    );
}

#[test]
fn the_cache_keeps_the_most_recently_used_outcomes() {
    let mut icons = Icons::default();
    let names: Vec<String> = (0..=STATUS_ICON_CACHE)
        .map(|index| format!("{index}.png"))
        .collect();
    let load = |icons: &mut Icons, name: &str, width: u32| {
        let mut loads = icons.request(&bundles(&[name]));
        assert_eq!(paths(&loads), [name]);
        assert_eq!(
            icons.land(loads.remove(0), Ok(image(width))),
            Landed::Loaded
        );
    };
    for (width, name) in (1..).zip(&names[..STATUS_ICON_CACHE]) {
        load(&mut icons, name, width);
    }
    // Showing 0.png makes 1.png the least recently used, so the next load evicts it.
    assert_eq!(shown(&mut icons, &bundles(&["0.png"])), [Some(1)]);
    load(&mut icons, &names[STATUS_ICON_CACHE], 99);

    assert_eq!(shown(&mut icons, &bundles(&["0.png"])), [Some(1)]);
    assert_eq!(shown(&mut icons, &bundles(&["1.png"])), [None]);
    assert_eq!(icons.request(&bundles(&["0.png"])), []);
    assert_eq!(paths(&icons.request(&bundles(&["1.png"]))), ["1.png"]);
}

#[test]
fn a_failed_load_is_cached_so_its_file_is_not_read_again() {
    let mut icons = Icons::default();
    let mut loads = icons.request(&bundles(&["gone.png"]));
    assert_eq!(
        icons.land(loads.remove(0), Err(missing())),
        Landed::Failed(ImageErrorCode::NotFound)
    );
    assert_eq!(icons.request(&bundles(&["gone.png"])), []);
    assert_eq!(shown(&mut icons, &bundles(&["gone.png"])), [None]);
}

#[test]
fn each_failing_source_is_reported_once_up_to_the_limit() {
    let mut icons = Icons::default();
    assert!(icons.first_report(IconSource::Bundle("a".into())));
    assert!(!icons.first_report(IconSource::Bundle("a".into())));
    assert!(icons.first_report(IconSource::Symbol("a".into())));
    for index in 2..STATUS_ICON_REPORTS {
        assert!(icons.first_report(IconSource::Bundle(index.to_string())));
    }
    assert!(!icons.first_report(IconSource::Bundle("past the limit".into())));
}

/// A session whose assets root holds the fixture icons as `ring.png` and `colour.png`.
fn session_with_icons() -> (Headless, TestRoot) {
    let root = TestRoot::new().unwrap();
    std::fs::write(root.0.join("ring.png"), TEMPLATE_ICON).unwrap();
    std::fs::write(root.0.join("colour.png"), COLOUR_ICON).unwrap();
    let mut native = Headless::new().unwrap();
    native.set_image_roots(root.roots().unwrap());
    (native, root)
}

#[test]
fn a_bundle_icon_shows_with_the_items_first_sync_once_loaded() {
    let (mut native, _root) = session_with_icons();
    apply(
        &mut native,
        vec![declare(vec![item(bundle("ring.png"), Some("Sync"))])],
    )
    .unwrap();
    native.advance_clock(0);

    // One create that already shows the icon: never the title first.
    assert_eq!(native.take_status_calls(), [StatusCall::Create(0)]);
    let shown = native.status_items();
    assert_eq!(
        shown[0].image,
        Some(StatusImage::Pixels {
            width: 36,
            height: 36
        })
    );
    assert_eq!(native.take_render_diagnostics(), []);
}

#[test]
fn a_new_icon_replaces_the_shown_one_once_loaded_without_showing_text_first() {
    let (mut native, _root) = session_with_icons();
    apply(
        &mut native,
        vec![declare(vec![item(bundle("ring.png"), None)])],
    )
    .unwrap();
    native.advance_clock(0);
    native.take_status_calls();

    let colour = StatusIcon::Bundle {
        bundle: "colour.png".to_owned(),
        template: false,
    };
    apply(&mut native, vec![declare(vec![item(colour.clone(), None)])]).unwrap();
    native.advance_clock(100);
    assert_eq!(native.take_status_calls(), [StatusCall::Chrome(0)]);
    let shown = native.status_items();
    assert_eq!(shown[0].icon, Some(colour));
    assert_eq!(
        shown[0].image,
        Some(StatusImage::Pixels {
            width: 72,
            height: 36
        })
    );
}

#[test]
fn a_missing_icon_shows_the_title_and_is_reported_once() {
    let (mut native, _root) = session_with_icons();
    apply(
        &mut native,
        vec![declare(vec![item(bundle("missing.png"), Some("Sync"))])],
    )
    .unwrap();
    native.advance_clock(0);
    let shown = native.status_items();
    assert_eq!(shown[0].image, None);
    assert_eq!(shown[0].fallback_title, "Sync");
    assert_eq!(
        native.take_render_diagnostics(),
        [RenderDiagnostic::StatusIcon {
            item: 0,
            problem: StatusIconProblem::Asset(ImageErrorCode::NotFound),
        }]
    );

    for title in ["Sync 1", "Sync 2"] {
        apply(
            &mut native,
            vec![declare(vec![item(bundle("missing.png"), Some(title))])],
        )
        .unwrap();
        native.advance_clock(100);
    }
    assert_eq!(native.status_items()[0].title.as_deref(), Some("Sync 2"));
    assert_eq!(native.take_render_diagnostics(), []);

    apply(
        &mut native,
        vec![declare(vec![
            item(bundle("missing.png"), Some("Sync")),
            item(bundle("../outside.png"), Some("Out")),
        ])],
    )
    .unwrap();
    native.advance_clock(100);
    assert_eq!(
        native.take_render_diagnostics(),
        [RenderDiagnostic::StatusIcon {
            item: 1,
            problem: StatusIconProblem::Asset(ImageErrorCode::Denied),
        }]
    );
}

#[test]
fn an_unknown_symbol_shows_the_app_name_and_is_reported_once() {
    let mut native = Headless::new().unwrap();
    let unknown = format!("{}missing", crate::headless::UNKNOWN_SYMBOL_PREFIX);
    apply(
        &mut native,
        vec![declare(vec![item(symbol(&unknown), None)])],
    )
    .unwrap();
    native.advance_clock(0);
    let shown = native.status_items();
    assert_eq!(shown[0].image, None);
    assert_eq!(shown[0].fallback_title, "Dekto");
    assert_eq!(
        native.take_render_diagnostics(),
        [RenderDiagnostic::StatusIcon {
            item: 0,
            problem: StatusIconProblem::UnknownSymbol,
        }]
    );

    let tooltip = StatusItem {
        tooltip: Some("Still unknown".into()),
        ..item(symbol(&unknown), None)
    };
    apply(&mut native, vec![declare(vec![tooltip])]).unwrap();
    native.advance_clock(100);
    assert_eq!(
        native.take_status_calls().last(),
        Some(&StatusCall::Chrome(0))
    );
    assert_eq!(native.take_render_diagnostics(), []);
}

#[test]
fn every_sync_returns_the_shown_items_whose_symbol_is_unknown() {
    let mut app = gpui::TestAppContext::single();
    let recorded = Rc::new(Recorded::default());
    let platform = recorded.clone();
    let main = app.add_window(|_, _| gpui::EmptyView);
    let session = app.update(|cx| {
        crate::status_item::install(|_| platform, main.into(), cx);
        cx.new(|_| ()).entity_id()
    });
    let unknown = format!("{}missing", crate::headless::UNKNOWN_SYMBOL_PREFIX);
    let sync = |names: &[&str]| {
        let items = StatusItems {
            items: names.iter().map(|name| item(symbol(name), None)).collect(),
        };
        let model = StatusModel::new(&items, "Dekto", SessionState::Running);
        app.update(|cx| crate::status_item::sync(model, session, cx))
    };
    let reported = vec![UnknownSymbol {
        slot: 1,
        symbol: unknown.clone(),
    }];

    assert_eq!(sync(&["star", &unknown]), reported);
    recorded.take_calls();
    // Unchanged items make no platform call and are still returned, so a session that
    // takes them over reports them too.
    assert_eq!(sync(&["star", &unknown]), reported);
    assert_eq!(recorded.take_calls(), []);
    assert_eq!(sync(&["star", "moon"]), []);
    assert_eq!(sync(&["star", &unknown]), reported);
    assert_eq!(sync(&["star"]), []);
}

#[test]
fn the_status_icon_diagnostic_names_the_item_and_the_problem_but_not_the_source() {
    assert_eq!(
        RenderDiagnostic::StatusIcon {
            item: 1,
            problem: StatusIconProblem::Asset(ImageErrorCode::TooLarge),
        }
        .to_string(),
        "status item 1: its icon is over 256 KiB, over 256 px on a side or wider than 4:1; \
         showing its title or the app's name"
    );
    assert_eq!(
        RenderDiagnostic::StatusIcon {
            item: 0,
            problem: StatusIconProblem::UnknownSymbol,
        }
        .to_string(),
        "status item 0: its icon names no SF Symbol this system has; showing its title or \
         the app's name"
    );
}
