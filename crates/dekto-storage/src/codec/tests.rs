use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::crc::crc32;
use super::{
    Change, Damage, EncodeError, Ending, FrameError, HEADER, HEADER_BYTES, MAX_PAYLOAD_BYTES, Map,
    Replay, Replayed, encode_frame, replay,
};
use crate::StorageError;
use crate::limits::{
    ENTRY_OVERHEAD_BYTES, MAX_ENTRIES, MAX_FILE_BYTES, MAX_KEY_BYTES, MAX_STORE_BYTES, Usage,
};

/// One frame to encode: its clear flag and changes.
struct Frame<'a> {
    clear: bool,
    changes: Vec<Change<'a>>,
}

fn set<'a>(key: &'a str, value: &'a str) -> Change<'a> {
    Change::Set { key, value }
}

fn remove(key: &str) -> Change<'_> {
    Change::Remove { key }
}

/// A file of `frames`, the offset where each frame ends, and the map after each frame.
/// `ends[0]` and `states[0]` are the header alone and the empty map.
struct Built {
    file: Vec<u8>,
    ends: Vec<usize>,
    states: Vec<Map>,
}

fn build(frames: &[Frame<'_>]) -> Built {
    let mut file = HEADER.to_vec();
    let mut ends = vec![file.len()];
    let mut model = Map::new();
    let mut states = vec![model.clone()];
    for frame in frames {
        encode_frame(&mut file, frame.clear, frame.changes.iter().copied()).unwrap();
        if frame.clear {
            model.clear();
        }
        for change in &frame.changes {
            match *change {
                Change::Set { key, value } => model.insert(key.into(), value.into()),
                Change::Remove { key } => model.remove(key),
            };
        }
        ends.push(file.len());
        states.push(model.clone());
    }
    Built { file, ends, states }
}

fn read(file: &[u8]) -> Replayed {
    match replay(file) {
        Replay::Read(replayed) => replayed,
        Replay::Newer { format } => panic!("format {format} read as newer"),
    }
}

fn usage_of(map: &Map) -> Usage {
    let mut usage = Usage::default();
    for (key, value) in map {
        usage.add(key, value);
    }
    usage
}

fn map_of(pairs: &[(&str, &str)]) -> Map {
    pairs
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect()
}

/// A frame around `payload` with a matching checksum, for payloads the encoder never writes.
fn raw_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = u32::try_from(payload.len()).unwrap().to_le_bytes().to_vec();
    frame.extend_from_slice(&crc32(payload).to_le_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// The header and `frames` joined.
fn file_of(frames: &[&[u8]]) -> Vec<u8> {
    let mut file = HEADER.to_vec();
    for frame in frames {
        file.extend_from_slice(frame);
    }
    file
}

fn three_frames() -> Built {
    build(&[
        Frame {
            clear: false,
            changes: vec![set("a", "1"), set("b", "two"), set("", "empty key")],
        },
        Frame {
            clear: false,
            changes: vec![remove("a"), set("b", "2"), remove("missing")],
        },
        Frame {
            clear: true,
            changes: vec![set("c", "3")],
        },
    ])
}

// ---------------------------------------------------------------------------
// CRC and the exact bytes of the format.

#[test]
fn crc32_has_the_ieee_check_value() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"a"), 0xE8B7_BE43);
}

#[test]
fn frames_have_the_documented_bytes() {
    let mut file = HEADER.to_vec();
    encode_frame(&mut file, false, [set("a", "b")]).unwrap();
    encode_frame(&mut file, true, [remove("a")]).unwrap();
    let expected: Vec<u8> = [
        &b"DEKTOKV\n"[..],
        &[1, 0, 0, 0],
        // Payload length 16, CRC32 0x2678D178.
        &[16, 0, 0, 0, 0x78, 0xD1, 0x78, 0x26],
        // No flags, one entry: set, key "a", value "b".
        &[0, 1, 0, 0, 0, 1, 1, 0, 0, 0, b'a', 1, 0, 0, 0, b'b'],
        // Payload length 11, CRC32 0x421E7D6C.
        &[11, 0, 0, 0, 0x6C, 0x7D, 0x1E, 0x42],
        // Clear, one entry: remove, key "a".
        &[1, 1, 0, 0, 0, 0, 1, 0, 0, 0, b'a'],
    ]
    .concat();
    assert_eq!(file, expected);
    let replayed = read(&file);
    assert_eq!(replayed.map, Map::new());
    assert_eq!(replayed.valid_bytes, expected.len());
    assert_eq!(replayed.ending, Ending::Clean);
}

#[test]
fn empty_and_clear_only_frames_round_trip() {
    let built = build(&[
        Frame {
            clear: false,
            changes: vec![set("k", "v")],
        },
        Frame {
            clear: false,
            changes: vec![],
        },
        Frame {
            clear: true,
            changes: vec![],
        },
    ]);
    assert_eq!(built.states[2], map_of(&[("k", "v")]));
    let replayed = read(&built.file);
    assert_eq!(replayed.map, Map::new());
    assert_eq!(replayed.usage, Usage::default());
    assert_eq!(replayed.ending, Ending::Clean);
}

#[test]
fn utf16_strings_round_trip_exactly() {
    let cases: [&[u16]; 8] = [
        &[],
        &[0],
        &[0x61, 0, 0x62],
        &[0xD83D, 0xDE00],
        &[0xFEFF],
        &[0xFFFD],
        &[0xD800, 0xDC00, 0xDBFF, 0xDFFF],
        &[0x7F, 0x80, 0x7FF, 0x800, 0xFFFF],
    ];
    let strings: Vec<String> = cases
        .iter()
        .map(|units| String::from_utf16(units).unwrap())
        .collect();
    let mut file = HEADER.to_vec();
    encode_frame(&mut file, false, strings.iter().map(|text| set(text, text))).unwrap();
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Clean);
    for units in cases {
        let text = String::from_utf16(units).unwrap();
        let value = replayed.map.get(text.as_str()).unwrap();
        assert_eq!(value.encode_utf16().collect::<Vec<_>>(), units);
    }
}

// ---------------------------------------------------------------------------
// Encoding limits.

#[test]
fn encode_refuses_a_key_over_the_limit_and_writes_nothing() {
    let long = "k".repeat(MAX_KEY_BYTES + 1);
    let mut out = HEADER.to_vec();
    assert_eq!(
        encode_frame(&mut out, false, [set("a", "b"), remove(&long)]),
        Err(EncodeError::KeyTooLarge {
            bytes: MAX_KEY_BYTES + 1
        })
    );
    assert_eq!(out, HEADER);

    let longest = "k".repeat(MAX_KEY_BYTES);
    encode_frame(&mut out, false, [set(&longest, "v")]).unwrap();
    assert_eq!(read(&out).map, map_of(&[(&longest, "v")]));
}

#[test]
fn encode_refuses_a_payload_over_the_limit_and_writes_nothing() {
    let value = "v".repeat(MAX_PAYLOAD_BYTES);
    let mut out = HEADER.to_vec();
    assert_eq!(
        encode_frame(&mut out, false, [set("", &value)]),
        Err(EncodeError::FrameTooLarge)
    );
    assert_eq!(out, HEADER);
    // Flags, count, kind and two lengths leave 14 bytes less for the value.
    let fits = "v".repeat(MAX_PAYLOAD_BYTES - 14);
    assert_eq!(
        encode_frame(&mut out, false, [set("", &fits[1..])]).map(|()| out.len()),
        Ok(MAX_FILE_BYTES - 1)
    );
    out.truncate(HEADER_BYTES);
    encode_frame(&mut out, false, [set("", &fits)]).unwrap();
    assert_eq!(out.len(), MAX_FILE_BYTES);
}

#[test]
fn encode_refuses_an_entry_whose_length_field_passes_the_limit() {
    // Three bytes short of the limit, an empty removal still needs five.
    let value = "v".repeat(MAX_PAYLOAD_BYTES - 17);
    let mut out = HEADER.to_vec();
    for room in [remove(""), set("", "")] {
        assert_eq!(
            encode_frame(&mut out, false, [set("", &value), room]),
            Err(EncodeError::FrameTooLarge)
        );
        assert_eq!(out, HEADER);
    }
}

#[test]
fn a_frame_filling_the_largest_file_replays() {
    // Removes of 1,024-byte keys, the last one shortened so the file is exactly
    // MAX_FILE_BYTES; removes of absent keys leave the store empty and within its limits.
    let entry = 1 + 4 + MAX_KEY_BYTES;
    let entries = MAX_PAYLOAD_BYTES - 5;
    let (whole, rest) = (entries / entry, entries % entry);
    assert!(rest >= 5);
    let key = "k".repeat(MAX_KEY_BYTES);
    let last = "k".repeat(rest - 5);
    let mut file = HEADER.to_vec();
    encode_frame(
        &mut file,
        false,
        std::iter::repeat_n(remove(&key), whole).chain([remove(&last)]),
    )
    .unwrap();
    assert_eq!(file.len(), MAX_FILE_BYTES);
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Clean);
    assert_eq!(replayed.valid_bytes, MAX_FILE_BYTES);

    file.push(0);
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Damaged(Damage::TooLong));
    assert_eq!(replayed.valid_bytes, MAX_FILE_BYTES);
}

#[test]
fn a_file_over_the_limit_keeps_the_frames_that_end_within_it() {
    let value = "v".repeat(7 * 1024 * 1024);
    let other = "w".repeat(7 * 1024 * 1024);
    let mut file = HEADER.to_vec();
    let mut ends = Vec::new();
    for round in 0..5 {
        let value = if round % 2 == 0 { &value } else { &other };
        encode_frame(&mut file, false, [set("k", value)]).unwrap();
        ends.push(file.len());
    }
    assert!(ends[3] < MAX_FILE_BYTES && MAX_FILE_BYTES < ends[4]);
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Damaged(Damage::TooLong));
    assert_eq!(replayed.valid_bytes, ends[3]);
    assert_eq!(replayed.map, map_of(&[("k", &other)]));
    // Cut at the limit, the same bytes are an unfinished write.
    let replayed = read(&file[..MAX_FILE_BYTES]);
    assert_eq!(replayed.ending, Ending::Unfinished);
    assert_eq!(replayed.valid_bytes, ends[3]);
}

// ---------------------------------------------------------------------------
// The header.

#[test]
fn every_prefix_of_the_header_is_an_unfinished_write() {
    for length in 0..HEADER_BYTES {
        let replayed = read(&HEADER[..length]);
        assert_eq!(replayed.ending, Ending::Unfinished, "{length} bytes");
        assert_eq!(replayed.valid_bytes, 0);
        assert_eq!(replayed.map, Map::new());
    }
    let replayed = read(&HEADER);
    assert_eq!(replayed.ending, Ending::Clean);
    assert_eq!(replayed.valid_bytes, HEADER_BYTES);
}

#[test]
fn a_foreign_header_is_damage() {
    let built = three_frames();
    for bad in [
        b"DEKTOKX".to_vec(),
        b"SQLite format 3\0".to_vec(),
        [&b"dektokv\n"[..], &built.file[8..]].concat(),
        // Format 0 was never written.
        [
            &b"DEKTOKV\n"[..],
            &[0, 0, 0, 0],
            &built.file[HEADER_BYTES..],
        ]
        .concat(),
    ] {
        let replayed = read(&bad);
        assert_eq!(replayed.ending, Ending::Damaged(Damage::Header));
        assert_eq!(replayed.valid_bytes, 0);
        assert_eq!(replayed.map, Map::new());
    }
}

#[test]
fn a_newer_format_is_left_unread() {
    for format in [2_u32, 0x100, u32::MAX] {
        let mut file = b"DEKTOKV\n".to_vec();
        file.extend_from_slice(&format.to_le_bytes());
        assert_eq!(replay(&file), Replay::Newer { format });
        file.extend_from_slice(b"frames of a format this crate cannot read");
        assert_eq!(replay(&file), Replay::Newer { format });
    }
}

// ---------------------------------------------------------------------------
// Torn tails and damage after the header.

#[test]
fn every_truncation_keeps_the_longest_whole_frame_prefix() {
    let built = three_frames();
    for cut in 0..=built.file.len() {
        let replayed = read(&built.file[..cut]);
        if cut < HEADER_BYTES {
            assert_eq!(replayed.valid_bytes, 0);
            assert_eq!(replayed.map, Map::new());
            assert_eq!(replayed.ending, Ending::Unfinished);
            continue;
        }
        let frames = built.ends.iter().filter(|&&end| end <= cut).count() - 1;
        assert_eq!(replayed.valid_bytes, built.ends[frames], "cut at {cut}");
        assert_eq!(replayed.map, built.states[frames], "cut at {cut}");
        assert_eq!(replayed.usage, usage_of(&built.states[frames]));
        let expected = if cut == built.ends[frames] {
            Ending::Clean
        } else {
            Ending::Unfinished
        };
        assert_eq!(replayed.ending, expected, "cut at {cut}");
    }
}

#[test]
fn every_byte_flip_stops_at_the_frame_it_hits() {
    let built = three_frames();
    let last = built.ends.len() - 2;
    for position in 0..built.file.len() {
        for mask in [0x01, 0x80, 0xFF] {
            let mut file = built.file.clone();
            file[position] ^= mask;
            let replayed = match replay(&file) {
                Replay::Newer { format } => {
                    assert!((8..HEADER_BYTES).contains(&position), "byte {position}");
                    assert!(format > 1);
                    continue;
                }
                Replay::Read(replayed) => replayed,
            };
            if position < HEADER_BYTES {
                assert_eq!(replayed.ending, Ending::Damaged(Damage::Header));
                assert_eq!(replayed.map, Map::new());
                continue;
            }
            let frame = built.ends.iter().filter(|&&end| end <= position).count() - 1;
            let what = format!("byte {position} ^ {mask:#04x}");
            assert_eq!(replayed.valid_bytes, built.ends[frame], "{what}");
            assert_eq!(replayed.map, built.states[frame], "{what}");
            assert_ne!(replayed.ending, Ending::Clean, "{what}");
            // Outside the length field the framing holds, so only the checksum fails.
            if position >= built.ends[frame] + 4 {
                let expected = if frame == last {
                    Ending::Unfinished
                } else {
                    Ending::Damaged(Damage::Checksum)
                };
                assert_eq!(replayed.ending, expected, "{what}");
            }
        }
    }
}

#[test]
fn a_frame_header_or_payload_past_the_end_is_unfinished() {
    let built = three_frames();
    let good = built.file.len();
    let mut file = built.file.clone();
    encode_frame(&mut file, false, [set("d", "4")]).unwrap();
    for cut in good + 1..file.len() {
        let replayed = read(&file[..cut]);
        assert_eq!(replayed.ending, Ending::Unfinished);
        assert_eq!(replayed.valid_bytes, good);
    }
    // A length that passes the end, followed by the rest of the file.
    let mut file = built.file.clone();
    file.extend_from_slice(&u32::MAX.to_le_bytes());
    file.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Unfinished);
    assert_eq!(replayed.map, built.states[3]);
}

#[test]
fn a_checksum_failure_is_unfinished_only_at_the_end() {
    let built = three_frames();
    let mut file = built.file.clone();
    let last = file.len() - 1;
    file[last] ^= 1;
    assert_eq!(read(&file).ending, Ending::Unfinished);
    file.push(7);
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Damaged(Damage::Checksum));
    assert_eq!(replayed.valid_bytes, built.ends[2]);
    assert_eq!(replayed.map, built.states[2]);
}

#[test]
fn a_zero_filled_tail_is_unfinished() {
    let built = three_frames();
    for zeros in 1..=40 {
        let mut file = built.file.clone();
        file.resize(file.len() + zeros, 0);
        let replayed = read(&file);
        assert_eq!(replayed.ending, Ending::Unfinished, "{zeros} zeros");
        assert_eq!(replayed.valid_bytes, built.file.len());
        assert_eq!(replayed.map, built.states[3]);
    }
    // Eight zero bytes pass the checksum (the CRC32 of nothing is 0) but are no payload;
    // followed by data they are damage.
    let mut file = built.file.clone();
    file.extend_from_slice(&[0; 8]);
    file.extend_from_slice(&raw_frame(&[0, 0, 0, 0, 0]));
    assert_eq!(
        read(&file).ending,
        Ending::Damaged(Damage::Malformed(FrameError::Short))
    );
}

/// Payloads with a valid checksum that the encoder never writes.
#[test]
fn malformed_payloads_are_damage_wherever_they_are() {
    let mut cases: Vec<(Vec<u8>, Damage)> = (1..8)
        .map(|bit| {
            let flags = 1_u8 << bit;
            (
                vec![flags, 0, 0, 0, 0],
                Damage::Malformed(FrameError::UnknownFlags(flags)),
            )
        })
        .collect();
    let set_a = |value: &[u8]| -> Vec<u8> {
        let mut payload = vec![0, 1, 0, 0, 0, 1, 1, 0, 0, 0, b'a'];
        payload.extend_from_slice(&u32::try_from(value.len()).unwrap().to_le_bytes());
        payload.extend_from_slice(value);
        payload
    };
    let remove_key = |key: &[u8]| -> Vec<u8> {
        let mut payload = vec![0, 1, 0, 0, 0, 0];
        payload.extend_from_slice(&u32::try_from(key.len()).unwrap().to_le_bytes());
        payload.extend_from_slice(key);
        payload
    };
    let malformed = |error| Damage::Malformed(error);
    cases.extend([
        // An empty payload is 8 zero bytes with its header: a_zero_filled_tail_is_unfinished.
        (vec![0, 0, 0, 0], malformed(FrameError::Short)),
        (vec![0, 1, 0, 0, 0], malformed(FrameError::Short)),
        (
            vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0],
            malformed(FrameError::UnknownKind(2)),
        ),
        (
            vec![0, 1, 0, 0, 0, 0xFF, 0, 0, 0, 0],
            malformed(FrameError::UnknownKind(0xFF)),
        ),
        // A key length past the payload.
        (
            vec![0, 1, 0, 0, 0, 0, 2, 0, 0, 0, b'a'],
            malformed(FrameError::Short),
        ),
        // A set without its value length.
        (
            vec![0, 1, 0, 0, 0, 1, 1, 0, 0, 0, b'a'],
            malformed(FrameError::Short),
        ),
        // A value length past the payload.
        (
            vec![0, 1, 0, 0, 0, 1, 1, 0, 0, 0, b'a', 9, 0, 0, 0, b'b'],
            malformed(FrameError::Short),
        ),
        // A count above the entries present, up to u32::MAX.
        (
            vec![0, 2, 0, 0, 0, 0, 0, 0, 0, 0],
            malformed(FrameError::Short),
        ),
        (
            vec![0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0],
            malformed(FrameError::Short),
        ),
        (
            vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            malformed(FrameError::TrailingBytes(5)),
        ),
        (remove_key(&[0xFF]), malformed(FrameError::InvalidUtf8)),
        // UTF-16 surrogates encoded as three-byte sequences, and an overlong NUL: neither is UTF-8.
        (
            remove_key(&[0xED, 0xA0, 0x80]),
            malformed(FrameError::InvalidUtf8),
        ),
        (
            remove_key(&[0xC0, 0x80]),
            malformed(FrameError::InvalidUtf8),
        ),
        (
            set_a(&[0xED, 0xBF, 0xBF]),
            malformed(FrameError::InvalidUtf8),
        ),
        (
            set_a(&[0xF4, 0x90, 0x80, 0x80]),
            malformed(FrameError::InvalidUtf8),
        ),
        (
            remove_key(&[b'k'; MAX_KEY_BYTES + 1]),
            Damage::Limit(StorageError::KeyTooLarge {
                bytes: MAX_KEY_BYTES + 1,
            }),
        ),
    ]);
    let built = three_frames();
    // A whole, valid frame (remove "z") after the bad one.
    let next = raw_frame(&remove_key(b"z"));
    assert_eq!(read(&file_of(&[&next])).ending, Ending::Clean);
    for (payload, damage) in cases {
        let bad = raw_frame(&payload);
        for file in [
            file_of(&[&built.file[HEADER_BYTES..], &bad]),
            file_of(&[&built.file[HEADER_BYTES..], &bad, &next]),
        ] {
            let replayed = read(&file);
            assert_eq!(replayed.ending, Ending::Damaged(damage), "{payload:?}");
            assert_eq!(replayed.valid_bytes, built.file.len());
            assert_eq!(replayed.map, built.states[3]);
        }
    }
}

// ---------------------------------------------------------------------------
// Store limits during replay.

#[test]
fn replay_stops_at_a_frame_past_the_key_count_and_applies_none_of_it() {
    let keys: Vec<String> = (0..=MAX_ENTRIES)
        .map(|index| format!("{index:05x}"))
        .collect();
    let mut file = HEADER.to_vec();
    encode_frame(
        &mut file,
        false,
        keys[..MAX_ENTRIES].iter().map(|key| set(key, "")),
    )
    .unwrap();
    let full = file.len();
    // Changing existing keys and removing one before adding one stays within the limit.
    encode_frame(
        &mut file,
        false,
        [
            set(&keys[0], "x"),
            remove(&keys[1]),
            set(&keys[MAX_ENTRIES], ""),
        ],
    )
    .unwrap();
    let within = file.len();
    let replayed = read(&file);
    assert_eq!(replayed.ending, Ending::Clean);
    assert_eq!(replayed.usage.entries(), MAX_ENTRIES);

    encode_frame(&mut file, false, [set(&keys[2], "y"), set(&keys[1], "")]).unwrap();
    let replayed = read(&file);
    assert_eq!(
        replayed.ending,
        Ending::Damaged(Damage::Limit(StorageError::TooManyKeys {
            entries: MAX_ENTRIES + 1
        }))
    );
    assert_eq!(replayed.valid_bytes, within);
    assert_eq!(
        replayed.map.get(keys[2].as_str()).map(AsRef::as_ref),
        Some("")
    );
    assert!(!replayed.map.contains_key(keys[1].as_str()));
    assert_eq!(replayed.usage, usage_of(&replayed.map));

    // A clear followed by too many sets leaves the map from before the clear.
    file.truncate(full);
    encode_frame(&mut file, true, keys.iter().map(|key| set(key, "z"))).unwrap();
    let replayed = read(&file);
    assert_eq!(
        replayed.ending,
        Ending::Damaged(Damage::Limit(StorageError::TooManyKeys {
            entries: MAX_ENTRIES + 1
        }))
    );
    assert_eq!(replayed.valid_bytes, full);
    assert_eq!(replayed.map.len(), MAX_ENTRIES);
    assert!(replayed.map.values().all(|value| value.is_empty()));
    assert_eq!(replayed.usage, usage_of(&replayed.map));
}

#[test]
fn replay_holds_the_store_to_its_bytes_exactly() {
    let largest = "v".repeat(MAX_STORE_BYTES - ENTRY_OVERHEAD_BYTES - 1);
    let over = format!("{largest}v");
    let built = build(&[Frame {
        clear: false,
        changes: vec![set("k", &largest)],
    }]);
    let replayed = read(&built.file);
    assert_eq!(replayed.ending, Ending::Clean);
    assert_eq!(replayed.usage.bytes(), MAX_STORE_BYTES);

    let mut file = built.file.clone();
    encode_frame(&mut file, false, [set("k", &over)]).unwrap();
    let replayed = read(&file);
    assert_eq!(
        replayed.ending,
        Ending::Damaged(Damage::Limit(StorageError::StoreFull {
            bytes: MAX_STORE_BYTES + 1
        }))
    );
    assert_eq!(replayed.map, built.states[1]);
    assert_eq!(replayed.usage.bytes(), MAX_STORE_BYTES);
}

#[test]
fn limits_apply_to_the_state_after_the_whole_frame() {
    // A writer turn's changes are in key order: "a" grows past the limit before "b" is
    // removed, and the frame as a whole fits.
    let half = "v".repeat(MAX_STORE_BYTES / 2);
    let built = build(&[
        Frame {
            clear: false,
            changes: vec![set("b", &half), set("c", "kept")],
        },
        Frame {
            clear: false,
            changes: vec![set("a", &half), remove("b")],
        },
    ]);
    let replayed = read(&built.file);
    assert_eq!(replayed.ending, Ending::Clean);
    assert_eq!(replayed.map, built.states[2]);
    assert_eq!(replayed.usage, usage_of(&built.states[2]));
}

#[test]
fn a_refused_frame_restores_overwritten_and_removed_values() {
    let big = "v".repeat(MAX_STORE_BYTES);
    let built = build(&[Frame {
        clear: false,
        changes: vec![set("a", "x"), set("b", "y")],
    }]);
    let mut file = built.file.clone();
    encode_frame(
        &mut file,
        false,
        [
            set("a", "changed"),
            remove("b"),
            set("new", "n"),
            set("z", &big),
        ],
    )
    .unwrap();
    let replayed = read(&file);
    assert!(matches!(
        replayed.ending,
        Ending::Damaged(Damage::Limit(StorageError::StoreFull { .. }))
    ));
    assert_eq!(replayed.map, map_of(&[("a", "x"), ("b", "y")]));
    assert_eq!(replayed.usage, usage_of(&replayed.map));
}

// ---------------------------------------------------------------------------
// Properties over random frames, from a fixed seed.

#[derive(Debug, Clone)]
enum Op {
    Set(String, String),
    Remove(String),
}

/// Strings over code points that stress the encoding (NUL, ASCII, two-, three- and
/// four-byte UTF-8, the BOM and U+FFFD), or any string.
fn text() -> impl Strategy<Value = String> {
    let unit = prop::sample::select(vec![
        '\0',
        'a',
        'b',
        'é',
        '\u{7FF}',
        '\u{800}',
        '\u{FEFF}',
        '\u{FFFD}',
        '\u{FFFF}',
        '\u{10000}',
        '😀',
        '\u{10FFFF}',
    ]);
    prop_oneof![
        prop::collection::vec(unit, 0..6).prop_map(|chars| chars.into_iter().collect()),
        any::<String>(),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (text(), text()).prop_map(|(key, value)| Op::Set(key, value)),
        1 => text().prop_map(Op::Remove),
    ]
}

fn frames() -> impl Strategy<Value = Vec<(bool, Vec<Op>)>> {
    prop::collection::vec(
        (prop::bool::weighted(0.1), prop::collection::vec(op(), 0..8)),
        1..6,
    )
}

fn changes(ops: &[Op]) -> Vec<Change<'_>> {
    ops.iter()
        .map(|op| match op {
            Op::Set(key, value) => set(key, value),
            Op::Remove(key) => remove(key),
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x6b76_3161),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn replay_reproduces_every_frame(frames in frames()) {
        let frames: Vec<Frame<'_>> = frames
            .iter()
            .map(|(clear, ops)| Frame { clear: *clear, changes: changes(ops) })
            .collect();
        let built = build(&frames);
        let replayed = read(&built.file);
        let expected = built.states.last().unwrap();
        prop_assert_eq!(replayed.ending, Ending::Clean);
        prop_assert_eq!(replayed.valid_bytes, built.file.len());
        prop_assert_eq!(&replayed.map, expected);
        prop_assert_eq!(replayed.usage, usage_of(expected));
    }

    #[test]
    fn a_cut_or_flipped_file_gives_a_prefix_state(
        frames in frames(),
        cut in any::<prop::sample::Index>(),
        flip in any::<prop::sample::Index>(),
        mask in 1_u8..,
    ) {
        let frames: Vec<Frame<'_>> = frames
            .iter()
            .map(|(clear, ops)| Frame { clear: *clear, changes: changes(ops) })
            .collect();
        let built = build(&frames);
        let cut = HEADER_BYTES + cut.index(built.file.len() - HEADER_BYTES + 1);
        let whole = built.ends.iter().filter(|&&end| end <= cut).count() - 1;
        let replayed = read(&built.file[..cut]);
        prop_assert_eq!(replayed.valid_bytes, built.ends[whole]);
        prop_assert_eq!(&replayed.map, &built.states[whole]);

        let position = HEADER_BYTES + flip.index(built.file.len() - HEADER_BYTES);
        let mut file = built.file.clone();
        file[position] ^= mask;
        let hit = built.ends.iter().filter(|&&end| end <= position).count() - 1;
        let replayed = read(&file);
        prop_assert_ne!(replayed.ending, Ending::Clean);
        prop_assert_eq!(replayed.valid_bytes, built.ends[hit]);
        prop_assert_eq!(&replayed.map, &built.states[hit]);
    }
}
