//! Font discovery and the session set, on real folders in a temporary directory. Faces
//! are the OFL fixtures, patched by [`TestFont`] where a test needs another weight or
//! style; files that are not fonts are plain bytes.
#![cfg(unix)]

use std::os::unix::fs::symlink;

use dekto_core::{FamilyName, FamilyNameError, MAX_FONT_FAMILIES, MAX_FONT_FAMILY_BYTES};
use dekto_fs::testing::TempDirectory;

use super::set::{face_file_name, family_of, is_face_file};
use super::test_font::{FIRA_MONO, INTER, NOTO_HEBREW, OS2_FS_SELECTION, OS2_WEIGHT, TestFont};
use super::*;
use crate::AssetRoot;

/// Bytes no check accepts: the magic check refuses them.
const JUNK: &[u8] = b"not a font";

/// An asset root in a temporary directory.
struct Assets(TempDirectory);

impl Assets {
    fn new() -> Self {
        Self(TempDirectory::new("dekto-font-set").unwrap())
    }

    fn path(&self, relative: &str) -> std::path::PathBuf {
        self.0.path().join(relative)
    }

    /// Writes `bytes` at `relative`, creating its folders.
    fn file(&self, relative: &str, bytes: &[u8]) -> &Self {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
        self
    }

    fn folder(&self, relative: &str) -> &Self {
        std::fs::create_dir_all(self.path(relative)).unwrap();
        self
    }

    fn root(&self) -> AssetRoot {
        AssetRoot::new(self.0.path()).unwrap()
    }

    fn scan(&self) -> FontSet {
        FontSet::from_directory(&self.root())
    }

    /// Every file under `fonts/<family>/`, as an update manifest would list it.
    fn listed(&self) -> Vec<String> {
        let mut paths = Vec::new();
        let Ok(families) = std::fs::read_dir(self.path("fonts")) else {
            return paths;
        };
        for family in families {
            let family = family.unwrap();
            if !family.file_type().unwrap().is_dir() {
                continue;
            }
            for file in std::fs::read_dir(family.path()).unwrap() {
                let file = file.unwrap();
                paths.push(format!(
                    "fonts/{}/{}",
                    family.file_name().to_str().unwrap(),
                    file.file_name().to_str().unwrap()
                ));
            }
        }
        paths
    }

    fn scan_listed(&self, paths: &[&str]) -> FontSet {
        FontSet::from_listed(&self.root(), paths.iter().copied())
    }
}

fn family(name: &str) -> FamilyName {
    FamilyName::new(name).unwrap()
}

fn path(family_name: &str, file: &str) -> FacePath {
    FacePath {
        family: family(family_name),
        file: EntryName::new(file.as_bytes()),
    }
}

fn names(set: &FontSet) -> Vec<String> {
    set.families()
        .iter()
        .map(|family| family.name().to_string())
        .collect()
}

fn files(set: &FontSet, family_name: &str) -> Vec<String> {
    set.families()
        .iter()
        .find(|each| each.name() == family(family_name))
        .unwrap()
        .faces()
        .iter()
        .map(|face| face.file().to_owned())
        .collect()
}

/// Inter with its weight class set to `weight`.
fn inter_weighing(weight: u16) -> Vec<u8> {
    let mut font = TestFont::new(INTER);
    font.set_table_u16(b"OS/2", OS2_WEIGHT, weight);
    font.0
}

#[test]
fn the_directory_entry_limit_is_the_update_file_limit() {
    // dekto-assets cannot link dekto-updates (it depends on this crate); its MAX_FILES is
    // 4096, pinned in crates/dekto-updates/src/tests.rs.
    assert_eq!(MAX_FONT_DIRECTORY_ENTRIES, 4096);
}

#[test]
fn families_and_faces_come_in_byte_order_with_their_checked_renamed_bytes() {
    let assets = Assets::new();
    assets
        .file("fonts/Lora/b.ttf", FIRA_MONO)
        .file("fonts/Lora/a.TTF", NOTO_HEBREW)
        .file("fonts/Inter/Inter-Regular.ttf", INTER)
        .file("fonts/B_2/x.Otf", FIRA_MONO);
    let set = assets.scan();
    assert_eq!(names(&set), ["B_2", "Inter", "Lora"]);
    assert_eq!(
        set.declared().as_slice(),
        [family("B_2"), family("Inter"), family("Lora")]
    );
    assert_eq!(files(&set, "Lora"), ["a.TTF", "b.ttf"]);
    let inter = &set.families()[1].faces()[0];
    assert_eq!(inter.name(), &face_name(INTER));
    assert_eq!(inter.bytes(), renamed(INTER, &face_name(INTER)).unwrap());
    assert_eq!(inter.info(), &check(INTER).unwrap());
    // Only the variable face warns; nothing else was skipped.
    assert_eq!(
        set.warnings(),
        [FontWarning::Variable {
            file: path("Lora", "a.TTF")
        }]
    );
}

#[test]
fn face_files_end_in_ttf_or_otf_and_everything_else_is_ignored() {
    for name in ["a.ttf", "a.otf", "a.TTF", "Regular.OtF", "a.b.ttf"] {
        assert!(is_face_file(name.as_bytes()), "{name}");
    }
    for name in [".ttf", "ttf", "a.ttc", "a.woff2", "a.ttf.txt", "a_ttf", ""] {
        assert!(!is_face_file(name.as_bytes()), "{name}");
    }
    let assets = Assets::new();
    assets
        .file("fonts/Inter/Inter-Regular.ttf", INTER)
        .file("fonts/Inter/OFL.txt", b"licence")
        .file("fonts/Inter/.DS_Store", JUNK)
        .file("fonts/Inter/Inter.woff2", JUNK)
        .file("fonts/Inter/nested/Other.ttf", FIRA_MONO)
        .folder("fonts/Inter/Folder.ttf")
        .file("fonts/Loose.ttf", FIRA_MONO)
        .file("fonts/.DS_Store", JUNK)
        .file("images/Inter.ttf", FIRA_MONO);
    let set = assets.scan();
    assert_eq!(names(&set), ["Inter"]);
    assert_eq!(files(&set, "Inter"), ["Inter-Regular.ttf"]);
    assert_eq!(set.warnings(), []);
}

#[test]
fn no_fonts_folder_is_the_empty_set_without_a_warning() {
    let assets = Assets::new();
    assets.file("images/logo.png", JUNK);
    assert_eq!(assets.scan(), FontSet::default());
    assert_eq!(assets.scan_listed(&["images/logo.png"]), FontSet::default());
    assets.folder("fonts");
    assert_eq!(assets.scan(), FontSet::default());
}

#[test]
fn a_fonts_folder_that_cannot_be_listed_warns() {
    let file = Assets::new();
    file.file("fonts", JUNK);
    assert_eq!(
        file.scan().warnings(),
        [FontWarning::FontsFolder {
            problem: FolderProblem::NotFolder
        }]
    );
    let outside = Assets::new();
    outside.file("fonts/Inter/Inter-Regular.ttf", INTER);
    let linked = Assets::new();
    symlink(outside.path("fonts"), linked.path("fonts")).unwrap();
    let set = linked.scan();
    assert_eq!(set.families(), []);
    assert_eq!(
        set.warnings(),
        [FontWarning::FontsFolder {
            problem: FolderProblem::Symlink
        }]
    );
    let listed = linked.scan_listed(&["fonts/Inter/Inter-Regular.ttf"]);
    assert_eq!(listed, set);
    assert_eq!(
        Assets::new()
            .scan_listed(&["fonts/Inter/Inter-Regular.ttf"])
            .warnings(),
        [FontWarning::FontsFolder {
            problem: FolderProblem::Missing
        }]
    );
}

#[test]
fn folder_names_follow_the_family_grammar() {
    let longest = "A".repeat(MAX_FONT_FAMILY_BYTES);
    let too_long = "A".repeat(MAX_FONT_FAMILY_BYTES + 1);
    let assets = Assets::new();
    for folder in [
        ".hidden",
        "1Font",
        "Has Space",
        "Inter.Bold",
        "-dash",
        too_long.as_str(),
        "System",
        "MONOSPACE",
        "Ok-Name_2",
        longest.as_str(),
    ] {
        assets.file(&format!("fonts/{folder}/Face.ttf"), INTER);
    }
    let set = assets.scan();
    assert_eq!(names(&set), [longest.as_str(), "Ok-Name_2"]);
    let bad = |folder: &str, error| FontWarning::BadFamilyName {
        folder: EntryName::new(folder.as_bytes()),
        error,
    };
    assert_eq!(
        set.warnings(),
        [
            bad("-dash", FamilyNameError::FirstNotLetter),
            bad(".hidden", FamilyNameError::FirstNotLetter),
            bad("1Font", FamilyNameError::FirstNotLetter),
            bad(
                &too_long,
                FamilyNameError::TooLong {
                    bytes: MAX_FONT_FAMILY_BYTES + 1
                }
            ),
            bad("Has Space", FamilyNameError::InvalidByte { index: 3 }),
            bad("Inter.Bold", FamilyNameError::InvalidByte { index: 5 }),
            bad("MONOSPACE", FamilyNameError::Reserved),
            bad("System", FamilyNameError::Reserved),
        ]
    );
}

#[test]
fn a_folder_name_that_is_not_utf8_declares_nothing() {
    assert_eq!(
        family_of(b"Inter\xff"),
        Err(FontWarning::FamilyNotUtf8 {
            folder: EntryName::new(b"Inter\xff")
        })
    );
    assert_eq!(family_of(b"Inter"), Ok(family("Inter")));
}

#[test]
fn a_face_file_name_that_is_not_utf8_is_skipped() {
    assert_eq!(
        face_file_name(family("Inter"), b"Bold\xff.ttf"),
        Err(FontWarning::Unreadable {
            file: FacePath {
                family: family("Inter"),
                file: EntryName::new(b"Bold\xff.ttf"),
            },
            problem: ReadProblem::NameNotUtf8,
        })
    );
    assert_eq!(face_file_name(family("Inter"), b"Bold.ttf"), Ok("Bold.ttf"));
}

/// APFS refuses names that are not UTF-8, so only Linux can make one.
#[cfg(target_os = "linux")]
#[test]
fn names_that_are_not_utf8_are_skipped_on_disk() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let assets = Assets::new();
    assets.file("fonts/Inter/Inter-Regular.ttf", INTER);
    let folder = assets.path("fonts").join(OsStr::from_bytes(b"Bad\xff"));
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Face.ttf"), INTER).unwrap();
    std::fs::write(
        assets
            .path("fonts/Inter")
            .join(OsStr::from_bytes(b"Bold\xff.ttf")),
        FIRA_MONO,
    )
    .unwrap();
    let set = assets.scan();
    assert_eq!(names(&set), ["Inter"]);
    assert_eq!(
        set.warnings(),
        [
            FontWarning::FamilyNotUtf8 {
                folder: EntryName::new(b"Bad\xff")
            },
            FontWarning::Unreadable {
                file: FacePath {
                    family: family("Inter"),
                    file: EntryName::new(b"Bold\xff.ttf"),
                },
                problem: ReadProblem::NameNotUtf8,
            },
        ]
    );
}

#[test]
fn warnings_escape_names_and_keep_them_short() {
    assert_eq!(
        EntryName::new(b"a\nb\x1b[2J\xff\"c").to_string(),
        "a\\nb\\x1b[2J\\xff\\\"c"
    );
    let long = [b'a'; 300];
    assert_eq!(
        EntryName::new(&long).to_string(),
        format!("{}...", "a".repeat(255))
    );
    let assets = Assets::new();
    assets.file("fonts/Inter/Bad\nName.ttf", JUNK);
    let set = assets.scan();
    assert_eq!(
        set.warnings()[0].to_string(),
        "Inter/Bad\\nName.ttf: not a single TrueType or OpenType font"
    );
    assert_eq!(
        set.warnings()[1].to_string(),
        "Inter: no face loaded, so its text uses the system font"
    );
}

#[test]
fn a_folder_without_face_files_is_not_a_family() {
    let assets = Assets::new();
    assets
        .file("fonts/Licences/OFL.txt", b"licence")
        .file("fonts/Webfonts/Inter.woff2", JUNK)
        .folder("fonts/Empty")
        .file("fonts/Inter/Inter-Regular.ttf", INTER);
    let set = assets.scan();
    assert_eq!(names(&set), ["Inter"]);
    assert_eq!(
        set.warnings(),
        [
            FontWarning::NoFaceFiles {
                family: family("Empty")
            },
            FontWarning::NoFaceFiles {
                family: family("Licences")
            },
            FontWarning::NoFaceFiles {
                family: family("Webfonts")
            },
        ]
    );
}

#[test]
fn a_family_whose_faces_all_fail_stays_declared_without_faces() {
    let assets = Assets::new();
    assets
        .file("fonts/Broken/a.ttf", JUNK)
        .file("fonts/Broken/b.otf", &INTER[..100]);
    let set = assets.scan();
    assert_eq!(names(&set), ["Broken"]);
    assert_eq!(set.families()[0].faces(), []);
    assert_eq!(
        set.warnings(),
        [
            FontWarning::Refused {
                file: path("Broken", "a.ttf"),
                error: FontError::NotSingleFont,
            },
            FontWarning::Refused {
                file: path("Broken", "b.otf"),
                error: FontError::TableDirectory,
            },
            FontWarning::NoUsableFace {
                family: family("Broken")
            },
        ]
    );
}

#[test]
fn symlinks_are_never_followed() {
    let outside = Assets::new();
    outside.file("Secret/Inter-Regular.ttf", INTER);
    let assets = Assets::new();
    assets
        .file("fonts/Inter/Inter-Regular.ttf", INTER)
        .file("inside.ttf", FIRA_MONO);
    // A face linked from outside the root, one linked from inside it, and a family
    // folder linked from outside.
    symlink(
        outside.path("Secret/Inter-Regular.ttf"),
        assets.path("fonts/Inter/Escape.ttf"),
    )
    .unwrap();
    symlink(
        assets.path("inside.ttf"),
        assets.path("fonts/Inter/Inside.ttf"),
    )
    .unwrap();
    symlink(outside.path("Secret"), assets.path("fonts/Secret")).unwrap();
    let set = assets.scan();
    assert_eq!(names(&set), ["Inter"]);
    assert_eq!(files(&set, "Inter"), ["Inter-Regular.ttf"]);
    assert_eq!(
        set.warnings(),
        [
            FontWarning::Unreadable {
                file: path("Inter", "Escape.ttf"),
                problem: ReadProblem::Symlink,
            },
            FontWarning::Unreadable {
                file: path("Inter", "Inside.ttf"),
                problem: ReadProblem::Symlink,
            },
            FontWarning::FamilyFolder {
                family: family("Secret"),
                problem: FolderProblem::Symlink,
            },
        ]
    );
    // A listed path cannot reach through a symlinked family folder either.
    let listed = assets.scan_listed(&["fonts/Secret/Inter-Regular.ttf"]);
    assert_eq!(
        listed.warnings(),
        [FontWarning::FamilyFolder {
            family: family("Secret"),
            problem: FolderProblem::Symlink,
        }]
    );
}

#[test]
fn the_first_face_with_a_weight_and_style_wins() {
    let mut italic = TestFont::new(INTER);
    italic.set_table_u16(b"OS/2", OS2_FS_SELECTION, 0x01);
    let assets = Assets::new();
    assets
        .file("fonts/Inter/b-copy.ttf", INTER)
        .file("fonts/Inter/a-regular.ttf", INTER)
        .file("fonts/Inter/c-italic.ttf", &italic.0)
        .file("fonts/Inter/d-bold.ttf", &inter_weighing(700))
        .file("fonts/Inter/e-also-bold.ttf", &inter_weighing(700));
    let set = assets.scan();
    assert_eq!(
        files(&set, "Inter"),
        ["a-regular.ttf", "c-italic.ttf", "d-bold.ttf"]
    );
    assert_eq!(
        set.warnings(),
        [
            FontWarning::Duplicate {
                file: path("Inter", "b-copy.ttf"),
                kept: EntryName::new(b"a-regular.ttf"),
            },
            FontWarning::Duplicate {
                file: path("Inter", "e-also-bold.ttf"),
                kept: EntryName::new(b"d-bold.ttf"),
            },
        ]
    );
    assert_eq!(
        set.warnings()[0].to_string(),
        "Inter/b-copy.ttf: same weight and style as a-regular.ttf, which is used instead"
    );
}

#[test]
fn one_file_in_two_families_is_one_face_name() {
    let assets = Assets::new();
    assets
        .file("fonts/A/Inter.ttf", INTER)
        .file("fonts/B/Inter.ttf", INTER);
    let set = assets.scan();
    assert_eq!(
        set.families()[0].faces()[0].name(),
        set.families()[1].faces()[0].name()
    );
}

#[test]
fn the_face_limit_counts_every_file_reached_across_families() {
    let assets = Assets::new();
    for index in 0..MAX_FONT_FACES - 1 {
        assets.file(&format!("fonts/A/{index:02}.ttf"), JUNK);
    }
    assets.file("fonts/B/Inter.ttf", INTER);
    let at_limit = assets.scan();
    assert_eq!(files(&at_limit, "B"), ["Inter.ttf"]);
    assert!(
        !at_limit
            .warnings()
            .iter()
            .any(|warning| matches!(warning, FontWarning::TooManyFaces { .. }))
    );

    assets.file("fonts/B/Later.ttf", FIRA_MONO);
    let past = assets.scan();
    assert_eq!(files(&past, "B"), ["Inter.ttf"]);
    assert_eq!(
        past.warnings().last(),
        Some(&FontWarning::TooManyFaces { skipped: 1 })
    );
    assert_eq!(
        past.warnings().last().unwrap().to_string(),
        "1 more face files were not loaded; a session loads at most 64 faces"
    );
}

#[test]
fn the_family_limit_keeps_the_first_families_in_byte_order() {
    let assets = Assets::new();
    for index in 0..MAX_FONT_FAMILIES {
        assets.file(&format!("fonts/F{index:02}/Face.ttf"), JUNK);
    }
    let at_limit = assets.scan();
    assert_eq!(at_limit.declared().as_slice().len(), MAX_FONT_FAMILIES);
    assert!(
        !at_limit
            .warnings()
            .iter()
            .any(|warning| matches!(warning, FontWarning::TooManyFamilies { .. }))
    );

    assets
        .file("fonts/A/Face.ttf", INTER)
        .file("fonts/Z/Face.ttf", JUNK);
    let past = assets.scan();
    assert_eq!(past.declared().as_slice().len(), MAX_FONT_FAMILIES);
    assert_eq!(names(&past)[0], "A");
    assert_eq!(names(&past)[MAX_FONT_FAMILIES - 1], "F30");
    assert_eq!(
        past.warnings().last(),
        Some(&FontWarning::TooManyFamilies { skipped: 2 })
    );
}

#[test]
fn the_byte_limit_counts_every_file_read_and_skips_files_past_it() {
    let full = vec![0; usize::try_from(MAX_FONT_BYTES).unwrap()];
    let rest = usize::try_from(MAX_FONT_TOTAL_BYTES - 3 * MAX_FONT_BYTES).unwrap() - INTER.len();
    let assets = Assets::new();
    for index in 0..3 {
        assets.file(&format!("fonts/A/{index}.ttf"), &full);
    }
    assets
        .file("fonts/A/3.ttf", &full[..rest])
        .file("fonts/B/0-inter.ttf", INTER)
        .file("fonts/B/1-fira.ttf", FIRA_MONO);
    let at_limit = assets.scan();
    assert_eq!(files(&at_limit, "B"), ["0-inter.ttf"]);
    assert_eq!(
        at_limit.warnings()[5],
        FontWarning::TooManyBytes {
            file: path("B", "1-fira.ttf")
        }
    );

    // One byte more before Inter: Inter no longer fits, and the smaller Fira after it does.
    assets.file("fonts/A/3.ttf", &full[..=rest]);
    let past = assets.scan();
    assert_eq!(files(&past, "B"), ["1-fira.ttf"]);
    assert_eq!(
        past.warnings()[5],
        FontWarning::TooManyBytes {
            file: path("B", "0-inter.ttf")
        }
    );
    assert_eq!(
        past.warnings()[5].to_string(),
        "B/0-inter.ttf: not loaded; a session reads at most 32 MiB of fonts"
    );
}

#[test]
fn a_face_over_the_size_limit_is_refused_before_it_is_read() {
    let assets = Assets::new();
    let over = vec![0; usize::try_from(MAX_FONT_BYTES).unwrap() + 1];
    assets
        .file("fonts/A/0-over.ttf", &over)
        .file("fonts/A/1-at.ttf", &over[1..]);
    assert_eq!(
        assets.scan().warnings()[..2],
        [
            FontWarning::Refused {
                file: path("A", "0-over.ttf"),
                error: FontError::TooLarge,
            },
            FontWarning::Refused {
                file: path("A", "1-at.ttf"),
                error: FontError::NotSingleFont,
            },
        ]
    );
}

/// Writes `count` files that are neither faces nor family folders into `folder`.
fn fill(assets: &Assets, folder: &str, count: usize) {
    for index in 0..count {
        assets.file(&format!("{folder}/x{index:04}.txt"), b"");
    }
}

#[test]
fn a_listing_examines_at_most_the_entry_limit_in_byte_order() {
    let assets = Assets::new();
    fill(&assets, "fonts", MAX_FONT_DIRECTORY_ENTRIES - 1);
    assets.file("fonts/zz/Face.ttf", INTER);
    assert_eq!(names(&assets.scan()), ["zz"]);
    assert_eq!(assets.scan().warnings(), []);

    assets.file("fonts/x9999.txt", b"");
    let past = assets.scan();
    assert_eq!(past.families(), []);
    assert_eq!(
        past.warnings(),
        [FontWarning::TooManyEntries {
            folder: Folder::Fonts,
            skipped: 1
        }]
    );
}

#[test]
fn a_family_listing_examines_at_most_the_entry_limit_in_byte_order() {
    let assets = Assets::new();
    fill(&assets, "fonts/A", MAX_FONT_DIRECTORY_ENTRIES - 1);
    assets.file("fonts/A/zz.ttf", INTER);
    assert_eq!(files(&assets.scan(), "A"), ["zz.ttf"]);

    assets.file("fonts/A/x9999.txt", b"");
    assert_eq!(
        assets.scan().warnings(),
        [
            FontWarning::TooManyEntries {
                folder: Folder::Family(family("A")),
                skipped: 1
            },
            FontWarning::NoFaceFiles {
                family: family("A")
            },
        ]
    );
}

#[test]
fn listed_paths_give_the_set_the_directory_gives() {
    let assets = Assets::new();
    assets
        .file("fonts/Inter/Inter-Regular.ttf", INTER)
        .file("fonts/Inter/Inter-Copy.ttf", INTER)
        .file("fonts/Inter/Bold.ttf", &inter_weighing(700))
        .file("fonts/Inter/OFL.txt", b"licence")
        .file("fonts/Hebrew/Noto.ttf", NOTO_HEBREW)
        .file("fonts/Broken/a.ttf", JUNK)
        .file("fonts/Licences/OFL.txt", b"licence")
        .file("fonts/System/Face.ttf", INTER);
    let listed = assets.listed();
    let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
    let set = assets.scan();
    assert_eq!(names(&set), ["Broken", "Hebrew", "Inter"]);
    assert_eq!(assets.scan_listed(&listed), set);
}

#[test]
fn only_listed_face_paths_load() {
    let assets = Assets::new();
    assets
        .file("fonts/Inter/Inter-Regular.ttf", INTER)
        .file("fonts/Inter/Unlisted.ttf", &inter_weighing(700))
        .file("fonts/Loose.ttf", INTER)
        .file("fonts/Inter/sub/Deep.ttf", INTER);
    let set = assets.scan_listed(&[
        "fonts/Inter/Inter-Regular.ttf",
        "fonts/Inter/Inter-Regular.ttf",
        "fonts/Inter/Missing.ttf",
        "fonts/Loose.ttf",
        "fonts/Inter/sub/Deep.ttf",
        "fonts/Inter/Unlisted.ttf/extra",
        "assets/fonts/Inter/Inter-Regular.ttf",
        "images/logo.png",
        "fonts/../fonts/Inter/Inter-Regular.ttf",
    ]);
    assert_eq!(names(&set), ["Inter"]);
    assert_eq!(files(&set, "Inter"), ["Inter-Regular.ttf"]);
    assert_eq!(
        set.warnings(),
        [FontWarning::Unreadable {
            file: path("Inter", "Missing.ttf"),
            problem: ReadProblem::Missing,
        }]
    );
}

#[test]
fn listed_paths_that_escape_or_hide_are_refused() {
    let assets = Assets::new();
    assets.file("fonts/Inter/Inter-Regular.ttf", INTER);
    let set = assets.scan_listed(&[
        "fonts/../Inter.ttf",
        "fonts/Inter/..",
        "fonts//Inter.ttf",
        "fonts/Inter/a\0.ttf",
    ]);
    assert_eq!(set.families()[0].faces(), []);
    assert_eq!(
        set.warnings(),
        [
            FontWarning::BadFamilyName {
                folder: EntryName::new(b""),
                error: FamilyNameError::Empty,
            },
            FontWarning::BadFamilyName {
                folder: EntryName::new(b".."),
                error: FamilyNameError::FirstNotLetter,
            },
            FontWarning::Unreadable {
                file: path("Inter", "a\0.ttf"),
                problem: ReadProblem::Io(std::io::ErrorKind::InvalidInput),
            },
            FontWarning::NoUsableFace {
                family: family("Inter")
            },
        ]
    );
}

#[test]
fn a_fifo_or_folder_named_like_a_face_is_not_read() {
    let assets = Assets::new();
    assets.file("fonts/Inter/Inter-Regular.ttf", INTER);
    let fifo = assets.path("fonts/Inter/Pipe.ttf");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let set = assets.scan();
    assert_eq!(files(&set, "Inter"), ["Inter-Regular.ttf"]);
    assert_eq!(
        set.warnings(),
        [FontWarning::Unreadable {
            file: path("Inter", "Pipe.ttf"),
            problem: ReadProblem::NotRegularFile,
        }]
    );
}
