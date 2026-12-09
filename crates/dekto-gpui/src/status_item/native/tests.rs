//! The `AppKit` status items' plain rules: which symbol shows, what text a button shows,
//! where its image goes and how large a bundle icon is drawn. Building menus and buttons needs the main thread, so
//! `tests/platform_status_menu.rs` checks them through `dekto-gpui-platform-status-menu`.

use crate::status_item::model::Chrome;
use crate::status_item::native::{
    LAST_RESORT_TITLE, icon_points, image_position, shown_title, symbol_name,
};
use dekto_core::StatusIcon;
use objc2_app_kit::NSCellImagePosition;

fn chrome(title: Option<&str>, fallback_title: &str) -> Chrome {
    Chrome {
        icon: None,
        pixels: None,
        title: title.map(str::to_owned),
        tooltip: None,
        label: None,
        fallback_title: fallback_title.to_owned(),
    }
}

#[test]
fn only_a_symbol_icon_shows_an_image_until_asset_icons_load() {
    let symbol = StatusIcon::Symbol {
        symbol: "star.fill".to_owned(),
    };
    let bundle = StatusIcon::Bundle {
        bundle: "icons/tray.png".to_owned(),
        template: true,
    };
    assert_eq!(symbol_name(Some(&symbol)), Some("star.fill"));
    assert_eq!(symbol_name(Some(&bundle)), None);
    assert_eq!(symbol_name(None), None);
}

#[test]
fn beside_an_image_a_button_shows_the_declared_title_or_none() {
    assert_eq!(shown_title(&chrome(Some("3"), "3"), true), Some("3"));
    assert_eq!(shown_title(&chrome(None, "Notes"), true), None);
}

#[test]
fn without_an_image_a_button_shows_the_title_else_the_app_name() {
    assert_eq!(shown_title(&chrome(Some("3"), "3"), false), Some("3"));
    assert_eq!(shown_title(&chrome(None, "Notes"), false), Some("Notes"));
}

#[test]
fn without_an_image_or_an_app_name_a_button_is_never_empty() {
    for blank in ["", " ", "\u{3000}"] {
        assert_eq!(
            shown_title(&chrome(None, blank), false),
            Some(LAST_RESORT_TITLE),
            "{blank:?}"
        );
    }
}

#[test]
fn the_image_goes_before_a_title_alone_without_one_and_nowhere_without_an_image() {
    assert_eq!(
        image_position(true, true),
        NSCellImagePosition::ImageLeading
    );
    assert_eq!(image_position(true, false), NSCellImagePosition::ImageOnly);
    assert_eq!(image_position(false, true), NSCellImagePosition::NoImage);
}

#[test]
fn an_icon_is_drawn_18_points_tall_and_as_wide_as_its_aspect() {
    for (pixels, points) in [
        ((36, 36), (18.0, 18.0)),
        ((18, 18), (18.0, 18.0)),
        ((72, 36), (36.0, 18.0)),
        ((144, 36), (72.0, 18.0)),
        ((9, 36), (4.5, 18.0)),
    ] {
        let size = icon_points(pixels.0, pixels.1);
        assert_eq!((size.width, size.height), points, "{pixels:?}");
    }
}
