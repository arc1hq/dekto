use super::*;

#[test]
fn the_asset_cap_is_the_image_loaders_cap() {
    assert_eq!(MAX_ASSET_BYTES, dekto_assets::MAX_ENCODED_BYTES);
}

#[test]
fn the_font_scan_entry_cap_is_the_file_cap() {
    assert_eq!(MAX_FILES, dekto_assets::fonts::MAX_FONT_DIRECTORY_ENTRIES);
}

/// dekto-updates cannot depend on dekto-runner; docs/ota.md records the pairing with
/// `dekto_runner::MAX_BUNDLE_BYTES`, and the runner side asserts it when it links this crate.
#[test]
fn the_caps_have_their_documented_values() {
    assert_eq!(MAX_MANIFEST_BYTES, 1024 * 1024);
    assert_eq!(MAX_FILES, 4096);
    assert_eq!(MAX_BUNDLE_BYTES, 32 * 1024 * 1024);
    assert_eq!(MAX_TOTAL_BYTES, 256 * 1024 * 1024);
    assert_eq!(MANIFEST_FORMAT, 1);
}
