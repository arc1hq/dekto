// Test fixtures and assertions deliberately use indexing and unwrap for precise failures.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use image::{DynamicImage, ImageFormat, RgbaImage};

use super::*;

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "tansy-assets-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    fn roots(&self) -> Roots {
        Roots {
            assets: Some(AssetRoot::new(&self.0).unwrap()),
            files: Some(FileRoot::new(&self.0).unwrap()),
        }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let pixels = RgbaImage::from_fn(width, height, |x, y| match (x, y) {
        (0, 0) => image::Rgba([255, 0, 0, 255]),
        (1, 0) => image::Rgba([0, 255, 0, 128]),
        (0, 1) => image::Rgba([0, 0, 255, 0]),
        _ => image::Rgba([11, 22, 33, 64]),
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(pixels)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for group in bytes.chunks(3) {
        let first = group[0];
        let second = group.get(1).copied().unwrap_or(0);
        let third = group.get(2).copied().unwrap_or(0);
        encoded.push(char::from(ALPHABET[usize::from(first >> 2)]));
        encoded.push(char::from(
            ALPHABET[usize::from((first & 3) << 4 | second >> 4)],
        ));
        encoded.push(if group.len() > 1 {
            char::from(ALPHABET[usize::from((second & 15) << 2 | third >> 6)])
        } else {
            '='
        });
        encoded.push(if group.len() > 2 {
            char::from(ALPHABET[usize::from(third & 63)])
        } else {
            '='
        });
    }
    encoded
}

fn data_source(bytes: &[u8]) -> Source {
    Source::DataUri(format!("data:image/png;base64,{}", base64(bytes)))
}

#[test]
fn bgra_preserves_straight_alpha() {
    let directory = TestDirectory::new();
    let actual = load(&data_source(&png(2, 2)), &directory.roots()).unwrap();
    assert_eq!(
        actual,
        DecodedImage {
            width: 2,
            height: 2,
            bgra: vec![0, 0, 255, 255, 0, 255, 0, 128, 255, 0, 0, 0, 33, 22, 11, 64],
        }
    );
}

#[test]
fn paths_reject_traversal_prefixes_and_nul_for_both_roots() {
    let directory = TestDirectory::new();
    let roots = directory.roots();
    for path in [
        "../x.png",
        "a/../../x.png",
        "/etc/passwd",
        "C:\\x.png",
        "\\\\server\\x",
        "a\0b",
        "",
        "C:x.png",
        "//server/x",
        "a\\b",
    ] {
        for source in [
            Source::Bundle {
                relative: path.into(),
            },
            Source::File { path: path.into() },
        ] {
            let error = load(&source, &roots).unwrap_err();
            assert!(
                matches!(
                    error,
                    LoadError::ParentTraversal
                        | LoadError::AbsolutePath
                        | LoadError::WindowsPrefix
                        | LoadError::NulPath
                        | LoadError::EmptyPath
                        | LoadError::BackslashPath
                ),
                "{path:?}: {error}"
            );
        }
    }
    assert!(matches!(
        load(
            &Source::Bundle {
                relative: "a".repeat(MAX_PATH_BYTES + 1)
            },
            &roots
        ),
        Err(LoadError::PathTooLong)
    ));
}

#[test]
fn native_roots_and_grants_are_checked() {
    let directory = TestDirectory::new();
    std::fs::write(directory.0.join("image"), png(2, 2)).unwrap();
    assert!(matches!(
        AssetRoot::new(directory.0.join("image")),
        Err(LoadError::RootNotDirectory)
    ));
    assert!(AssetRoot::new(directory.0.join("missing")).is_err());
    let roots = Roots {
        assets: Some(AssetRoot::new(&directory.0).unwrap()),
        files: None,
    };
    assert!(matches!(
        load(
            &Source::File {
                path: "image".into()
            },
            &roots
        ),
        Err(LoadError::FileDenied)
    ));
    assert!(matches!(
        load(
            &Source::Bundle {
                relative: ".".into()
            },
            &roots
        ),
        Err(LoadError::NotRegularFile)
    ));
    assert!(
        load(
            &Source::Bundle {
                relative: "missing".into()
            },
            &roots
        )
        .is_err()
    );
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_but_internal_targets_work() {
    let directory = TestDirectory::new();
    let outside = TestDirectory::new();
    std::fs::write(outside.0.join("secret"), png(2, 2)).unwrap();
    std::fs::write(directory.0.join("inside"), png(2, 2)).unwrap();
    std::os::unix::fs::symlink(outside.0.join("secret"), directory.0.join("escape")).unwrap();
    std::os::unix::fs::symlink("inside", directory.0.join("alias")).unwrap();
    let roots = directory.roots();
    for source in [
        Source::Bundle {
            relative: "escape".into(),
        },
        Source::File {
            path: "escape".into(),
        },
    ] {
        assert!(matches!(load(&source, &roots), Err(LoadError::OutsideRoot)));
    }
    assert!(
        load(
            &Source::Bundle {
                relative: "alias".into()
            },
            &roots
        )
        .is_ok()
    );
    // A replacement after canonicalization must fail, even for an in-root link.
    assert!(
        roots
            .assets
            .as_ref()
            .unwrap()
            .0
            .open_for_test(std::path::Path::new("alias"))
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn fifo_is_rejected_without_blocking() {
    let directory = TestDirectory::new();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(directory.0.join("fifo"))
            .status()
            .unwrap()
            .success()
    );
    assert!(matches!(
        load(
            &Source::Bundle {
                relative: "fifo".into()
            },
            &directory.roots()
        ),
        Err(LoadError::NotRegularFile)
    ));
}

#[test]
fn reads_stop_at_cap_plus_one_even_with_no_metadata() {
    struct CountingReader {
        read: u64,
    }
    impl Read for CountingReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            buffer.fill(0);
            self.read += buffer.len() as u64;
            Ok(buffer.len())
        }
    }
    let mut reader = CountingReader { read: 0 };
    assert!(matches!(
        read_bounded(&mut reader),
        Err(LoadError::EncodedTooLarge)
    ));
    assert_eq!(reader.read, MAX_ENCODED_BYTES + 1);
    assert_eq!(
        read_bounded(Cursor::new(vec![
            0;
            usize::try_from(MAX_ENCODED_BYTES).unwrap()
        ]))
        .unwrap()
        .len() as u64,
        MAX_ENCODED_BYTES
    );
    let directory = TestDirectory::new();
    let file = std::fs::File::create(directory.0.join("large")).unwrap();
    file.set_len(MAX_ENCODED_BYTES + 1).unwrap();
    assert!(matches!(
        load(
            &Source::Bundle {
                relative: "large".into()
            },
            &directory.roots()
        ),
        Err(LoadError::EncodedTooLarge)
    ));
}

fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    bytes.extend_from_slice(&kind);
    bytes.extend_from_slice(data);
    let mut crc = u32::MAX;
    for byte in kind.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0_u32.wrapping_sub(crc & 1)));
        }
    }
    bytes.extend_from_slice(&(!crc).to_be_bytes());
    bytes
}

fn header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend(chunk(*b"IHDR", &ihdr));
    bytes
}

#[test]
fn decode_bombs_and_area_limits_fail_before_pixel_decode() {
    for (width, height) in [(100_000, 100_000), (4097, 1)] {
        assert!(matches!(
            decode(&header(width, height), None),
            Err(LoadError::Decode(image::ImageError::Limits(error)))
                if error.kind() == image::error::LimitErrorKind::DimensionError
        ));
    }
    assert!(decode(&png(4097, 1), None).is_err());
    assert!(matches!(
        decode(&png(2049, 2048), None),
        Err(LoadError::Dimensions)
    ));
    assert!(validate_dimensions(4096, 1024).is_ok());
    assert!(validate_dimensions(0, 1).is_err());
}

#[test]
fn sniffing_ignores_extension_and_rejects_other_formats() {
    let directory = TestDirectory::new();
    std::fs::write(directory.0.join("wrong.jpg"), png(2, 2)).unwrap();
    assert_eq!(
        load(
            &Source::File {
                path: "wrong.jpg".into()
            },
            &directory.roots()
        )
        .unwrap()
        .width,
        2
    );
    assert!(matches!(
        decode(b"GIF89a", None),
        Err(LoadError::UnsupportedFormat)
    ));
    assert!(matches!(
        decode(b"<svg/>", None),
        Err(LoadError::UnsupportedFormat)
    ));
    assert!(matches!(
        decode(&png(2, 2), Some(ImageFormat::Jpeg)),
        Err(LoadError::MediaTypeMismatch)
    ));
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(2, 2)
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(
        decode(jpeg.get_ref(), Some(ImageFormat::Jpeg))
            .unwrap()
            .bgra
            .len(),
        16
    );
    let uri = Source::DataUri(format!("data:image/jpeg;base64,{}", base64(&png(2, 2))));
    assert!(matches!(
        load(&uri, &directory.roots()),
        Err(LoadError::MediaTypeMismatch)
    ));
}

#[test]
fn corrupt_and_truncated_codecs_return_errors() {
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(2, 2)
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    let png = png(2, 2);
    for bytes in [
        &png[..24],
        &jpeg.get_ref()[..20],
        b"\x89PNG\r\n\x1a\ninvalid",
        b"\xff\xd8\xffgarbage",
    ] {
        let result = std::panic::catch_unwind(|| decode(bytes, None));
        assert!(result.unwrap().is_err());
    }
}

#[test]
fn data_uri_grammar_is_strict_and_bounded() {
    for uri in [
        "data:image/png,abc",
        "data:image/png;charset=utf8;base64,AAAA",
        "data:image/png;base64;foo,AAAA",
        "data:image/png;base64,%41",
        "data:image/png;base64,AA A",
        "data:image/png;base64,AA-A",
        "data:image/png;base64,AA_A",
        "data:image/png;base64,A",
        "data:image/png;base64,AB==",
        "data:image/png;base64,AAB=",
        "data:image/png;base64,AA==AAAA",
        "data:image/png;base64,====",
        "data:image/png;base64,",
        "data:image/png;base64,AAA",
        "data:image/png;base64,AAAA\n",
    ] {
        assert!(data::parse(uri).is_err(), "{uri}");
    }
    for (encoded, expected) in [
        ("AA==", vec![0]),
        ("AAA=", vec![0, 0]),
        ("AAAA", vec![0, 0, 0]),
        ("/+/+", vec![255, 239, 254]),
    ] {
        assert_eq!(
            data::parse(&format!("data:IMAGE/PNG;BASE64,{encoded}"))
                .unwrap()
                .0,
            expected
        );
    }
    assert!(matches!(
        data::parse("https://example.com/a.png"),
        Err(LoadError::UnsupportedScheme)
    ));
    assert!(matches!(
        data::parse("data:image/svg+xml;base64,AAAA"),
        Err(LoadError::UnsupportedMediaType)
    ));
    assert!(matches!(
        data::parse(&"x".repeat(MAX_DATA_URI_BYTES + 1)),
        Err(LoadError::DataUriTooLarge)
    ));
    assert!(matches!(
        data::parse(&format!("data:image/png;base64,{}", "A".repeat(11_184_812))),
        Err(LoadError::EncodedTooLarge)
    ));
}

#[test]
fn animated_png_returns_only_default_frame() {
    let original = png(2, 2);
    let mut animated = header(2, 2);
    animated.extend(chunk(*b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
    let frame_control = |sequence: u32| {
        let mut control = sequence.to_be_bytes().to_vec();
        control.extend_from_slice(&2_u32.to_be_bytes());
        control.extend_from_slice(&2_u32.to_be_bytes());
        control.extend_from_slice(&[0; 8]);
        control.extend_from_slice(&[0, 1, 0, 10, 0, 0]);
        chunk(*b"fcTL", &control)
    };
    animated.extend(frame_control(0));
    let mut offset = 8;
    let mut compressed = Vec::new();
    while offset < original.len() {
        let size = u32::from_be_bytes(original[offset..offset + 4].try_into().unwrap()) as usize;
        if &original[offset + 4..offset + 8] == b"IDAT" {
            compressed.extend_from_slice(&original[offset + 8..offset + 8 + size]);
        }
        offset += size + 12;
    }
    animated.extend(chunk(*b"IDAT", &compressed));
    animated.extend(frame_control(1));
    let mut next_frame = 2_u32.to_be_bytes().to_vec();
    next_frame.extend(compressed);
    animated.extend(chunk(*b"fdAT", &next_frame));
    animated.extend(chunk(*b"IEND", &[]));
    assert_eq!(
        decode(&animated, None).unwrap(),
        decode(&original, None).unwrap()
    );
}

#[test]
fn fixed_seed_mutations_never_panic() {
    let original = png(2, 2);
    let mut state = 0x1234_5678_u32;
    for case in 0..512 {
        let mut mutated = original.clone();
        for _ in 0..=case % 8 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let index = state as usize % mutated.len();
            mutated[index] ^= state.to_le_bytes()[1];
        }
        let result = std::panic::catch_unwind(|| decode(&mutated, None));
        assert!(result.is_ok(), "mutation {case} panicked");
    }
}

#[test]
fn absent_grants_deny_paths_but_allow_data_uris() {
    let roots = Roots::default();
    assert!(matches!(
        load(
            &Source::Bundle {
                relative: "image.png".into()
            },
            &roots
        ),
        Err(LoadError::BundleDenied)
    ));
    assert!(matches!(
        load(
            &Source::File {
                path: "image.png".into()
            },
            &roots
        ),
        Err(LoadError::FileDenied)
    ));
    let uri = format!("data:image/png;base64,{}", base64(&png(2, 2)));
    let decoded = load(&Source::DataUri(uri), &roots).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 2));
}
