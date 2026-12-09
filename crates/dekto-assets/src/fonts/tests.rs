//! Face checks and the rename, against the OFL fixtures in `fixtures/fonts/`. Hostile inputs
//! are patched copies of those bytes, made by [`TestFont`], which shares no code with the
//! production reader or writer.

use ttf_parser::{Face, PlatformId};

use super::*;

const FIRA_MONO: &[u8] = include_bytes!("../../../../fixtures/fonts/FiraMono-Medium.ttf");
const INTER: &[u8] = include_bytes!("../../../../fixtures/fonts/Inter-Regular.ttf");
const NOTO_HEBREW: &[u8] = include_bytes!("../../../../fixtures/fonts/NotoSansHebrew.ttf");
const GARAMOND_ITALIC: &[u8] = include_bytes!("../../../../fixtures/fonts/EBGaramond12-Italic.otf");
const FIXTURES: [&[u8]; 4] = [FIRA_MONO, INTER, NOTO_HEBREW, GARAMOND_ITALIC];

const OS2_WEIGHT: usize = 4;
const OS2_FS_SELECTION: usize = 62;
const HEAD_MAC_STYLE: usize = 44;
const POST_ITALIC_ANGLE: usize = 4;

/// A copy of a font whose table directory the test reads and patches by hand.
struct TestFont(Vec<u8>);

impl TestFont {
    fn new(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }

    fn u16_at(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.0[at], self.0[at + 1]])
    }

    fn u32_at(&self, at: usize) -> u32 {
        u32::from_be_bytes(self.0[at..at + 4].try_into().unwrap())
    }

    fn set_u16(&mut self, at: usize, value: u16) {
        self.0[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn set_u32(&mut self, at: usize, value: u32) {
        self.0[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn tags(&self) -> Vec<[u8; 4]> {
        (0..usize::from(self.u16_at(4)))
            .map(|index| self.0[12 + 16 * index..16 + 16 * index].try_into().unwrap())
            .collect()
    }

    fn record(&self, tag: &[u8]) -> usize {
        let index = self
            .tags()
            .iter()
            .position(|each| each[..] == *tag)
            .unwrap();
        12 + 16 * index
    }

    fn offset(&self, tag: &[u8]) -> usize {
        self.u32_at(self.record(tag) + 8) as usize
    }

    fn table(&self, tag: &[u8]) -> &[u8] {
        let record = self.record(tag);
        let offset = self.u32_at(record + 8) as usize;
        let length = self.u32_at(record + 12) as usize;
        &self.0[offset..offset + length]
    }

    fn set_table_u16(&mut self, tag: &[u8], at: usize, value: u16) {
        let offset = self.offset(tag);
        self.set_u16(offset + at, value);
    }

    fn retag(&mut self, from: &[u8], to: &[u8]) {
        let record = self.record(from);
        self.0[record..record + 4].copy_from_slice(to);
    }

    /// Appends `table` and points `tag`'s record at it.
    fn replace(&mut self, tag: &[u8], table: &[u8]) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        let record = self.record(tag);
        let offset = u32::try_from(self.0.len()).unwrap();
        self.0.extend_from_slice(table);
        self.set_u32(record + 8, offset);
        self.set_u32(record + 12, u32::try_from(table.len()).unwrap());
    }

    fn check(&self) -> Result<FaceInfo, FontError> {
        check(&self.0)
    }
}

/// The test's own OpenType checksum.
fn sum_words(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

struct NameRecord {
    platform: u16,
    encoding: u16,
    language: u16,
    id: u16,
    text: Vec<u8>,
}

fn windows(id: u16, text: &str) -> NameRecord {
    windows_raw(id, text.encode_utf16().flat_map(u16::to_be_bytes).collect())
}

fn windows_raw(id: u16, text: Vec<u8>) -> NameRecord {
    NameRecord {
        platform: 3,
        encoding: 1,
        language: 0x0409,
        id,
        text,
    }
}

fn mac(id: u16, text: &[u8]) -> NameRecord {
    NameRecord {
        platform: 1,
        encoding: 0,
        language: 0,
        id,
        text: text.to_vec(),
    }
}

/// A format 0 `name` table holding exactly these records, in the given order.
fn name_table(records: &[NameRecord]) -> Vec<u8> {
    let count = u16::try_from(records.len()).unwrap();
    let storage = 6 + 12 * count;
    let mut table = [0, count, storage]
        .iter()
        .flat_map(|field| field.to_be_bytes())
        .collect::<Vec<u8>>();
    let mut strings = Vec::new();
    for record in records {
        let length = u16::try_from(record.text.len()).unwrap();
        let offset = u16::try_from(strings.len()).unwrap();
        for field in [
            record.platform,
            record.encoding,
            record.language,
            record.id,
            length,
            offset,
        ] {
            table.extend_from_slice(&field.to_be_bytes());
        }
        strings.extend_from_slice(&record.text);
    }
    table.extend_from_slice(&strings);
    table
}

fn with_names(records: &[NameRecord]) -> TestFont {
    let mut font = TestFont::new(FIRA_MONO);
    font.replace(b"name", &name_table(records));
    font
}

/// A `cmap` with one Windows Unicode BMP format 4 subtable mapping `code` to `glyph`.
fn cmap_mapping(code: u16, glyph: u16) -> Vec<u8> {
    let segments: [u16; 2] = [code, 0xffff];
    let deltas: [u16; 2] = [glyph.wrapping_sub(code), 1];
    let mut subtable: Vec<u16> = vec![4, 16 + 8 * 2, 0, 4, 4, 1, 0];
    subtable.extend(segments);
    subtable.push(0);
    subtable.extend(segments);
    subtable.extend(deltas);
    subtable.extend([0, 0]);
    let mut table: Vec<u16> = vec![0, 1, 3, 1, 0, 12];
    table.extend(subtable);
    table.iter().flat_map(|field| field.to_be_bytes()).collect()
}

fn names_of(bytes: &[u8]) -> Vec<(u16, String)> {
    let face = Face::parse(bytes, 0).unwrap();
    face.names()
        .into_iter()
        .map(|name| {
            assert_eq!(name.platform_id, PlatformId::Windows);
            (name.name_id, name.to_string().unwrap())
        })
        .collect()
}

#[test]
fn each_fixture_is_accepted_with_its_names_weight_and_style() {
    let cases = [
        (FIRA_MONO, "Fira Mono", "FiraMono-Medium", 500, false, false),
        (INTER, "Inter", "Inter-Regular", 400, false, false),
        (
            NOTO_HEBREW,
            "Noto Sans Hebrew",
            "NotoSansHebrew-Regular",
            400,
            false,
            true,
        ),
        (
            GARAMOND_ITALIC,
            "EB Garamond",
            "EBGaramond12-Italic",
            400,
            true,
            false,
        ),
    ];
    for (bytes, family, postscript, weight, italic, variable) in cases {
        let info = check(bytes).unwrap();
        assert_eq!(info.family(), family);
        assert_eq!(info.postscript_name(), postscript);
        assert_eq!(info.weight(), weight, "{family}");
        assert_eq!(info.is_italic(), italic, "{family}");
        assert_eq!(info.is_variable(), variable, "{family}");
    }
    assert_eq!(&GARAMOND_ITALIC[..4], b"OTTO");
}

#[test]
fn the_face_limit_is_the_image_and_update_asset_limit() {
    // dekto-updates pins MAX_ASSET_BYTES to MAX_ENCODED_BYTES.
    assert_eq!(MAX_FONT_BYTES, crate::MAX_ENCODED_BYTES);
    assert_eq!(MAX_FONT_BYTES, 8 * 1024 * 1024);
    assert_eq!(MAX_FONT_NAME_BYTES, 256);
}

#[test]
fn size_is_checked_first_and_the_limit_itself_is_accepted() {
    let mut at_limit = FIRA_MONO.to_vec();
    at_limit.resize(usize::try_from(MAX_FONT_BYTES).unwrap(), 0);
    assert!(check(&at_limit).is_ok());
    // The renamed copy may pass the limit: the limit is on the file the app ships.
    let copy = renamed(&at_limit, &face_name(FIRA_MONO)).unwrap();
    assert!(copy.len() as u64 > MAX_FONT_BYTES);
    at_limit.push(0);
    assert_eq!(check(&at_limit), Err(FontError::TooLarge));
    assert_eq!(
        renamed(&at_limit, &face_name(FIRA_MONO)),
        Err(FontError::TooLarge)
    );
    let mut woff_too_large = vec![0; at_limit.len()];
    woff_too_large[..4].copy_from_slice(b"wOFF");
    assert_eq!(check(&woff_too_large), Err(FontError::TooLarge));
}

#[test]
fn only_single_truetype_or_cff_faces_pass_the_magic_check() {
    let cases: [(&[u8; 4], FontError); 6] = [
        (b"wOFF", FontError::Woff),
        (b"wOF2", FontError::Woff),
        (b"ttcf", FontError::Collection),
        (b"true", FontError::NotSingleFont),
        (b"typ1", FontError::NotSingleFont),
        (b"\x89PNG", FontError::NotSingleFont),
    ];
    for (magic, error) in cases {
        let mut font = TestFont::new(FIRA_MONO);
        font.0[..4].copy_from_slice(magic);
        assert_eq!(font.check(), Err(error), "{magic:?}");
        assert_eq!(renamed(&font.0, &face_name(FIRA_MONO)), Err(error));
    }
    for short in [&[][..], &[0][..], &[0, 1, 0][..]] {
        assert_eq!(check(short), Err(FontError::NotSingleFont));
    }
}

#[test]
fn a_truncated_or_oversized_table_directory_is_refused() {
    assert_eq!(check(&[0, 1, 0, 0, 0]), Err(FontError::TableDirectory));
    assert_eq!(check(b"OTTO\0\x01"), Err(FontError::TableDirectory));

    let mut huge_count = TestFont::new(FIRA_MONO);
    huge_count.set_u16(4, u16::MAX);
    assert_eq!(huge_count.check(), Err(FontError::TableDirectory));

    let directory_end = 12 + 16 * usize::from(TestFont::new(FIRA_MONO).u16_at(4));
    let truncated = &FIRA_MONO[..directory_end - 1];
    assert_eq!(check(truncated), Err(FontError::TableDirectory));
}

#[test]
fn a_table_outside_the_file_or_over_the_directory_is_refused() {
    // GSUB is optional: ttf-parser alone would skip it and accept the face.
    let length = u32::try_from(FIRA_MONO.len()).unwrap();
    let cases: [(&str, u32, Option<u32>); 5] = [
        ("starts past the end", length, Some(4)),
        ("ends past the end", length - 4, Some(8)),
        ("offset plus length overflows", u32::MAX - 3, Some(8)),
        ("starts in the header", 0, None),
        ("starts in the directory", 12 + 16, None),
    ];
    for (case, offset, new_length) in cases {
        let mut font = TestFont::new(FIRA_MONO);
        let record = font.record(b"GSUB");
        font.set_u32(record + 8, offset);
        if let Some(new_length) = new_length {
            font.set_u32(record + 12, new_length);
        }
        assert_eq!(font.check(), Err(FontError::TableDirectory), "{case}");
        assert_eq!(
            renamed(&font.0, &face_name(FIRA_MONO)),
            Err(FontError::TableDirectory),
            "{case}"
        );
    }
}

#[test]
fn two_tables_with_one_tag_are_refused() {
    for tag in [b"name", b"head", b"GPOS"] {
        let mut font = TestFont::new(FIRA_MONO);
        font.retag(b"DSIG", tag);
        assert_eq!(font.check(), Err(FontError::TableDirectory), "{tag:?}");
        assert_eq!(
            renamed(&font.0, &face_name(FIRA_MONO)),
            Err(FontError::TableDirectory)
        );
    }
}

#[test]
fn colour_bitmap_and_svg_glyph_tables_are_refused() {
    let banned: [&[u8; 4]; 11] = [
        b"SVG ", b"sbix", b"CBDT", b"CBLC", b"EBDT", b"EBLC", b"EBSC", b"bdat", b"bloc", b"COLR",
        b"CPAL",
    ];
    for tag in banned {
        let mut font = TestFont::new(FIRA_MONO);
        font.retag(b"DSIG", tag);
        let table = std::str::from_utf8(tag).unwrap();
        assert_eq!(
            font.check().map_err(|error| error.to_string()),
            Err(format!(
                "font has colour, bitmap or SVG glyphs (its {table} table); only text fonts are supported"
            ))
        );
    }
}

#[test]
fn apple_layout_tables_are_accepted() {
    for tag in [b"morx", b"kerx", b"feat", b"prop", b"trak"] {
        let mut font = TestFont::new(FIRA_MONO);
        font.retag(b"DSIG", tag);
        assert!(font.check().is_ok(), "{tag:?}");
    }
}

#[test]
fn a_face_the_parser_refuses_is_malformed() {
    let mut no_head = TestFont::new(FIRA_MONO);
    no_head.retag(b"head", b"HEAD");
    assert_eq!(no_head.check(), Err(FontError::Malformed));

    let mut short_hhea = TestFont::new(FIRA_MONO);
    let record = short_hhea.record(b"hhea");
    short_hhea.set_u32(record + 12, 8);
    assert_eq!(short_hhea.check(), Err(FontError::Malformed));

    // maxp parses only with a nonzero glyph count, so this is also the glyph-count check.
    let mut no_glyphs = TestFont::new(FIRA_MONO);
    no_glyphs.set_table_u16(b"maxp", 4, 0);
    assert_eq!(no_glyphs.check(), Err(FontError::Malformed));
}

#[test]
fn cmap_name_and_os2_are_required() {
    let cases = [
        (b"cmap", RequiredTable::Cmap),
        (b"name", RequiredTable::Name),
        (b"OS/2", RequiredTable::Os2),
    ];
    for (tag, table) in cases {
        let mut missing = TestFont::new(FIRA_MONO);
        missing.retag(tag, b"zzzz");
        assert_eq!(missing.check(), Err(FontError::MissingTable { table }));

        let mut unparsable = TestFont::new(FIRA_MONO);
        let record = unparsable.record(tag);
        unparsable.set_u32(record + 12, 2);
        assert_eq!(unparsable.check(), Err(FontError::MissingTable { table }));
    }
    assert_eq!(
        FontError::MissingTable {
            table: RequiredTable::Os2
        }
        .to_string(),
        "font has no usable OS/2 table"
    );
}

#[test]
fn huge_counts_inside_tables_are_refused() {
    let mut names = TestFont::new(FIRA_MONO);
    names.set_table_u16(b"name", 2, u16::MAX);
    assert_eq!(
        names.check(),
        Err(FontError::MissingTable {
            table: RequiredTable::Name
        })
    );
    let mut cmap = TestFont::new(FIRA_MONO);
    cmap.set_table_u16(b"cmap", 2, u16::MAX);
    assert_eq!(
        cmap.check(),
        Err(FontError::MissingTable {
            table: RequiredTable::Cmap
        })
    );
}

#[test]
fn the_family_is_name_16_else_name_1_and_the_postscript_name_is_6() {
    let both = with_names(&[
        windows(1, "Fira Mono Medium"),
        windows(6, "Fira-PS"),
        windows(16, "Fira Mono"),
    ]);
    let info = both.check().unwrap();
    assert_eq!(info.family(), "Fira Mono");
    assert_eq!(info.postscript_name(), "Fira-PS");

    let legacy = with_names(&[windows(1, "Legacy Family"), windows(6, "Legacy")]);
    assert_eq!(legacy.check().unwrap().family(), "Legacy Family");
}

#[test]
fn a_missing_or_unreadable_name_is_refused() {
    let family = Err(FontError::MissingName {
        name: NameKind::Family,
    });
    let postscript = Err(FontError::MissingName {
        name: NameKind::PostScript,
    });
    assert_eq!(with_names(&[windows(6, "PS")]).check(), family);
    assert_eq!(with_names(&[windows(1, "Family")]).check(), postscript);
    let unreadable = [
        ("empty", windows_raw(1, Vec::new())),
        ("odd UTF-16 length", windows_raw(1, vec![0, b'A', 0])),
        (
            "unpaired surrogate",
            windows_raw(1, vec![0xd8, 0x00, 0, b'A']),
        ),
        ("control character", windows(1, "Line\nbreak")),
        ("escape", windows(1, "\u{1b}[31m")),
    ];
    for (case, record) in unreadable {
        assert_eq!(
            with_names(&[record, windows(6, "PS")]).check(),
            family,
            "{case}"
        );
    }
    // A usable ID 16 that does not decode is not replaced by ID 1.
    assert_eq!(
        with_names(&[
            windows(1, "Family"),
            windows(6, "PS"),
            windows_raw(16, vec![0])
        ])
        .check(),
        family
    );
    // Other platforms and encodings are not read.
    let mut symbol = windows(1, "Symbol");
    symbol.encoding = 0;
    let mut unicode_platform = windows(1, "Unicode");
    unicode_platform.platform = 0;
    assert_eq!(
        with_names(&[unicode_platform, symbol, windows(6, "PS")]).check(),
        family
    );
    assert_eq!(
        FontError::MissingName {
            name: NameKind::PostScript
        }
        .to_string(),
        "font has no readable PostScript name"
    );
}

#[test]
fn mac_roman_names_decode_and_windows_us_english_is_preferred() {
    let mac_only = with_names(&[mac(1, b"Caf\x8e \xdb"), mac(6, b"Cafe")]);
    let info = mac_only.check().unwrap();
    assert_eq!(info.family(), "Café €");
    assert_eq!(info.postscript_name(), "Cafe");

    let mut french = windows(16, "Famille");
    french.language = 0x040c;
    let preferred = with_names(&[
        mac(16, b"Mac"),
        french,
        windows(16, "Family"),
        windows(6, "PS"),
    ]);
    assert_eq!(preferred.check().unwrap().family(), "Family");

    let mut french_only = windows(16, "Famille");
    french_only.language = 0x040c;
    let any_language = with_names(&[mac(16, b"Mac"), french_only, windows(6, "PS")]);
    assert_eq!(any_language.check().unwrap().family(), "Famille");
}

#[test]
fn a_name_over_the_limit_is_refused() {
    let at_limit = "a".repeat(MAX_FONT_NAME_BYTES);
    let info = with_names(&[windows(1, &at_limit), windows(6, &at_limit)])
        .check()
        .unwrap();
    assert_eq!(info.family().len(), MAX_FONT_NAME_BYTES);

    let over = "a".repeat(MAX_FONT_NAME_BYTES + 1);
    assert_eq!(
        with_names(&[windows(1, &over), windows(6, "PS")]).check(),
        Err(FontError::NameTooLong {
            name: NameKind::Family
        })
    );
    // Two-byte characters: 129 of them are 258 UTF-8 bytes.
    assert_eq!(
        with_names(&[windows(1, "Fira"), windows(6, &"é".repeat(129))]).check(),
        Err(FontError::NameTooLong {
            name: NameKind::PostScript
        })
    );
}

#[test]
fn a_face_without_a_glyph_for_m_is_refused() {
    let glyphs = Face::parse(FIRA_MONO, 0).unwrap().number_of_glyphs();
    let cases = [
        ("only 'a' mapped", cmap_mapping(u16::from(b'a'), 1)),
        ("'m' mapped to .notdef", cmap_mapping(u16::from(b'm'), 0)),
        (
            "'m' past the glyph count",
            cmap_mapping(u16::from(b'm'), glyphs),
        ),
    ];
    for (case, cmap) in cases {
        let mut font = TestFont::new(FIRA_MONO);
        font.replace(b"cmap", &cmap);
        assert_eq!(font.check(), Err(FontError::NoGlyphForM), "{case}");
    }
    let mut last_glyph = TestFont::new(FIRA_MONO);
    last_glyph.replace(b"cmap", &cmap_mapping(u16::from(b'm'), glyphs - 1));
    assert!(last_glyph.check().is_ok());
}

#[test]
fn the_weight_class_must_be_between_1_and_1000() {
    for (weight, accepted) in [(0, false), (1, true), (1000, true), (1001, false)] {
        let mut font = TestFont::new(FIRA_MONO);
        font.set_table_u16(b"OS/2", OS2_WEIGHT, weight);
        if accepted {
            assert_eq!(font.check().unwrap().weight(), weight);
        } else {
            assert_eq!(font.check(), Err(FontError::WeightClass), "{weight}");
        }
    }
}

#[test]
fn italic_is_fs_selection_italic_or_oblique_or_mac_style_italic() {
    let fira = TestFont::new(FIRA_MONO);
    assert_eq!(fira.u16_at(fira.offset(b"OS/2")), 3);
    let inter = TestFont::new(INTER);
    assert_eq!(inter.u16_at(inter.offset(b"OS/2")), 4);

    let mut italic_bit = TestFont::new(FIRA_MONO);
    italic_bit.set_table_u16(b"OS/2", OS2_FS_SELECTION, 0x01);
    assert!(italic_bit.check().unwrap().is_italic());

    let mut oblique_v4 = TestFont::new(INTER);
    oblique_v4.set_table_u16(b"OS/2", OS2_FS_SELECTION, 1 << 9);
    assert!(oblique_v4.check().unwrap().is_italic());

    // OBLIQUE is defined from OS/2 version 4.
    let mut oblique_v3 = TestFont::new(FIRA_MONO);
    oblique_v3.set_table_u16(b"OS/2", OS2_FS_SELECTION, 1 << 9);
    assert!(!oblique_v3.check().unwrap().is_italic());

    let mut mac_style = TestFont::new(FIRA_MONO);
    mac_style.set_table_u16(b"head", HEAD_MAC_STYLE, 0x02);
    assert!(mac_style.check().unwrap().is_italic());

    // A slant angle alone does not make a face italic.
    let mut slanted = TestFont::new(FIRA_MONO);
    slanted.set_table_u16(b"post", POST_ITALIC_ANGLE, 0xfff0);
    assert!(!slanted.check().unwrap().is_italic());

    let mut upright_garamond = TestFont::new(GARAMOND_ITALIC);
    upright_garamond.set_table_u16(b"OS/2", OS2_FS_SELECTION, 0);
    assert!(upright_garamond.check().unwrap().is_italic());
    upright_garamond.set_table_u16(b"head", HEAD_MAC_STYLE, 0);
    assert!(!upright_garamond.check().unwrap().is_italic());
}

#[test]
fn a_variable_face_is_one_with_fvar() {
    assert!(check(NOTO_HEBREW).unwrap().is_variable());
    let mut no_fvar = TestFont::new(NOTO_HEBREW);
    no_fvar.retag(b"fvar", b"zvar");
    assert!(!no_fvar.check().unwrap().is_variable());
}

#[test]
fn every_truncation_is_an_error_never_a_panic() {
    for bytes in FIXTURES {
        let name = face_name(bytes);
        for length in (0..bytes.len()).step_by(997) {
            let prefix = &bytes[..length];
            assert!(check(prefix).is_err(), "{length}");
            assert!(renamed(prefix, &name).is_err(), "{length}");
        }
    }
}

#[test]
fn corrupt_bytes_never_panic() {
    for bytes in FIXTURES {
        let name = face_name(bytes);
        let directory_end = 12 + 16 * usize::from(TestFont::new(bytes).u16_at(4));
        let positions = (0..directory_end).chain((directory_end..bytes.len()).step_by(499));
        for position in positions {
            for value in [0x00, 0xff, 0x7f] {
                let mut corrupt = bytes.to_vec();
                corrupt[position] = value;
                let checked = check(&corrupt);
                let copy = renamed(&corrupt, &name);
                if checked.is_ok() {
                    assert!(copy.is_ok(), "{position}");
                }
            }
        }
    }
}

#[test]
fn face_names_are_a_sha256_prefix() {
    assert_eq!(face_name(b"").as_str(), "DektoFace-e3b0c44298fc1c149afb");
    assert_eq!(
        face_name(b"abc").to_string(),
        "DektoFace-ba7816bf8f01cfea4141"
    );
    let names: Vec<FaceName> = FIXTURES.iter().map(|bytes| face_name(bytes)).collect();
    for (index, name) in names.iter().enumerate() {
        assert_eq!(name.as_str().len(), 30);
        assert!(name.as_str().is_ascii());
        assert_eq!(&face_name(FIXTURES[index]), name);
        assert_eq!(names.iter().filter(|other| *other == name).count(), 1);
    }
}

#[test]
fn renamed_faces_carry_only_the_face_name() {
    for bytes in FIXTURES {
        let name = face_name(bytes);
        let output = renamed(bytes, &name).unwrap();
        let face = name.as_str().to_owned();
        let regular = "Regular".to_owned();
        assert_eq!(
            names_of(&output),
            [
                (1, face.clone()),
                (2, regular.clone()),
                (4, face.clone()),
                (6, face.clone()),
                (16, face.clone()),
                (17, regular),
            ]
        );
        let before = check(bytes).unwrap();
        let after = check(&output).unwrap();
        assert_eq!(after.family(), face);
        assert_eq!(after.postscript_name(), face);
        assert_eq!(after.weight(), before.weight());
        assert_eq!(after.is_italic(), before.is_italic());
        assert_eq!(after.is_variable(), before.is_variable());
        assert_eq!(renamed(bytes, &name).unwrap(), output);
    }
}

#[test]
fn renaming_keeps_every_other_table_and_fixes_the_checksums() {
    for bytes in FIXTURES {
        let original = TestFont::new(bytes);
        let output = TestFont::new(&renamed(bytes, &face_name(bytes)).unwrap());
        assert_eq!(output.tags(), original.tags());
        for tag in original.tags() {
            if &tag != b"name" && &tag != b"head" {
                assert_eq!(output.table(&tag), original.table(&tag), "{tag:?}");
            }
        }
        let head = original.table(b"head");
        let new_head = output.table(b"head");
        assert_eq!(new_head[..8], head[..8]);
        assert_eq!(new_head[12..], head[12..]);

        assert_eq!(sum_words(&output.0), 0xB1B0_AFBA);
        let record = output.record(b"name");
        assert_eq!(output.u32_at(record + 4), sum_words(output.table(b"name")));
        assert!(output.offset(b"name") >= bytes.len());
        assert!(output.0.len() - bytes.len() < 400);
        assert!(output.0.len().is_multiple_of(4));

        // Outside the directory's name record and checkSumAdjustment, the input is unchanged.
        let adjustment = original.offset(b"head") + 8;
        for (position, (old, new)) in bytes.iter().zip(&output.0).enumerate() {
            let in_record = (record + 4..record + 16).contains(&position);
            let in_adjustment = (adjustment..adjustment + 4).contains(&position);
            if !in_record && !in_adjustment {
                assert_eq!(old, new, "{position}");
            }
        }
    }
}

#[test]
fn a_face_claiming_system_names_is_renamed_away_from_them() {
    for claimed in [".AppleSystemUIFont", "System Font", "Helvetica"] {
        let font = with_names(&[
            windows(1, claimed),
            windows(4, claimed),
            windows(6, ".SFNS-Regular"),
            windows(16, claimed),
        ]);
        assert_eq!(font.check().unwrap().family(), claimed);
        let name = face_name(&font.0);
        let output = renamed(&font.0, &name).unwrap();
        for (id, text) in names_of(&output) {
            assert!(text == name.as_str() || text == "Regular", "{id}: {text}");
        }
    }
}

#[test]
fn renaming_needs_a_name_table_and_a_whole_head() {
    let name = face_name(FIRA_MONO);
    let mut no_name = TestFont::new(FIRA_MONO);
    no_name.retag(b"name", b"zzzz");
    assert_eq!(
        renamed(&no_name.0, &name),
        Err(FontError::MissingTable {
            table: RequiredTable::Name
        })
    );
    let mut short_head = TestFont::new(FIRA_MONO);
    let record = short_head.record(b"head");
    short_head.set_u32(record + 12, 53);
    assert_eq!(short_head.check(), Err(FontError::Malformed));
    assert_eq!(renamed(&short_head.0, &name), Err(FontError::Malformed));
    let mut no_head = TestFont::new(FIRA_MONO);
    no_head.retag(b"head", b"zzzz");
    assert_eq!(renamed(&no_head.0, &name), Err(FontError::Malformed));
}
