use super::*;

#[test]
fn the_asset_cap_is_the_image_loaders_cap() {
    assert_eq!(MAX_ASSET_BYTES, tansy_assets::MAX_ENCODED_BYTES);
}

/// tansy-updates cannot depend on tansy-runner; docs/ota.md records the pairing with
/// `tansy_runner::MAX_BUNDLE_BYTES`, and the runner side asserts it when it links this crate.
#[test]
fn the_caps_have_their_documented_values() {
    assert_eq!(MAX_MANIFEST_BYTES, 1024 * 1024);
    assert_eq!(MAX_FILES, 4096);
    assert_eq!(MAX_BUNDLE_BYTES, 32 * 1024 * 1024);
    assert_eq!(MAX_TOTAL_BYTES, 256 * 1024 * 1024);
    assert_eq!(MANIFEST_FORMAT, 1);
}
