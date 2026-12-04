//! UTF-8 encoding and decoding for `TextEncoder`, `TextDecoder` and `Response.text()`, and
//! the native byte view behind them and request bodies.

use super::web_url::{run, run_in, run_with_headroom, with_helpers};
use crate::web::MAX_TEXT_BYTES;
use crate::web::bytes::{BytesError, copy_bytes, decode_utf8};
use crate::web::text::{Decode, Malformed};
use rquickjs::Value;
use serde_json::json;

const HEAP_BYTES: usize = 256 * 1024 * 1024;

#[test]
fn encoding_writes_utf8_into_a_new_uint8_array() -> super::TestResult {
    let encoded = run("const bytes = web.utf8Encode('aé€😀');
         return [
             Array.from(bytes),
             bytes instanceof Uint8Array,
             bytes.byteOffset,
             bytes.buffer.byteLength,
             Array.from(web.utf8Encode('')),
         ];")?;
    assert_eq!(
        encoded,
        json!([
            [0x61, 0xC3, 0xA9, 0xE2, 0x82, 0xAC, 0xF0, 0x9F, 0x98, 0x80],
            true,
            0,
            10,
            []
        ])
    );
    Ok(())
}

#[test]
fn encoding_replaces_lone_surrogates() -> super::TestResult {
    let encoded = run("return [
             Array.from(web.utf8Encode('a\\uD800b\\uDC00')),
             Array.from(web.utf8Encode('\\uDC00\\uD800')),
             Array.from(web.utf8Encode('\\uD83D\\uDE00')),
         ];")?;
    assert_eq!(
        encoded,
        json!([
            [0x61, 0xEF, 0xBF, 0xBD, 0x62, 0xEF, 0xBF, 0xBD],
            [0xEF, 0xBF, 0xBD, 0xEF, 0xBF, 0xBD],
            [0xF0, 0x9F, 0x98, 0x80],
        ])
    );
    let errors = run("return [
             thrown(() => web.utf8Encode(5)),
             thrown(() => web.utf8Encode(new String('a'))),
             thrown(() => web.utf8Encode()).startsWith('TypeError: '),
         ];")?;
    let not_string = "TypeError: expected a string";
    assert_eq!(errors, json!([not_string, not_string, true]));
    Ok(())
}

/// Each maximal ill-formed subsequence is one U+FFFD (the Encoding standard's rule), and
/// fatal decoding refuses every one of these.
#[test]
fn decoding_replaces_or_refuses_malformed_bytes() -> super::TestResult {
    let decoded = run("const cases = [
             [0xE2, 0x82], [0xF0, 0x9F, 0x41], [0xED, 0xA0, 0x80], [0xC0, 0x80],
             [0x61, 0xFF, 0x62], [0xF4, 0x90, 0x80, 0x80], [0xE2, 0x82, 0xAC, 0x80],
         ];
         return cases.map((bytes) => [
             web.utf8Decode(new Uint8Array(bytes), false, true),
             thrown(() => web.utf8Decode(new Uint8Array(bytes), true, true)),
         ]);")?;
    let fatal = "TypeError: The encoded data was not valid utf-8";
    assert_eq!(
        decoded,
        json!([
            ["\u{FFFD}", fatal],
            ["\u{FFFD}A", fatal],
            ["\u{FFFD}\u{FFFD}\u{FFFD}", fatal],
            ["\u{FFFD}\u{FFFD}", fatal],
            ["a\u{FFFD}b", fatal],
            ["\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}", fatal],
            ["€\u{FFFD}", fatal],
        ])
    );
    let valid = run(
        "const bytes = new Uint8Array([0x61, 0xC3, 0xA9, 0xF0, 0x9F, 0x98, 0x80]);
         return [web.utf8Decode(bytes, true, true), web.utf8Decode(bytes, false, false)];",
    )?;
    assert_eq!(valid, json!(["aé😀", "aé😀"]));
    Ok(())
}

#[test]
fn one_leading_bom_is_stripped_unless_kept() -> super::TestResult {
    let decoded = run("const bom = [0xEF, 0xBB, 0xBF];
         const decode = (bytes, fatal, strip) =>
             web.utf8Decode(new Uint8Array(bytes), fatal, strip);
         return [
             decode([...bom, 0x61], false, true),
             decode([...bom, 0x61], true, true),
             decode([...bom, 0x61], false, false),
             decode([...bom, ...bom, 0x61], false, true),
             decode([0x61, ...bom], false, true),
             decode([0xEF, 0xBB], false, true),
             decode(bom, false, true),
         ];")?;
    assert_eq!(
        decoded,
        json!([
            "a",
            "a",
            "\u{FEFF}a",
            "\u{FEFF}a",
            "a\u{FEFF}",
            "\u{FFFD}",
            ""
        ])
    );
    Ok(())
}

#[test]
fn decoding_reads_exactly_the_viewed_bytes() -> super::TestResult {
    let decoded = run(
        "const buffer = new Uint8Array([0x78, 0x78, 0x61, 0x62, 0x63, 0x78]).buffer;
         const resizable = new ArrayBuffer(4, { maxByteLength: 8 });
         new Uint8Array(resizable).set([0x61, 0x62, 0x63, 0x64]);
         const tracking = new Uint8Array(resizable, 1);
         const before = web.utf8Decode(tracking, true, true);
         resizable.resize(3);
         const growing = new ArrayBuffer(2, { maxByteLength: 8 });
         const whole = new Uint8Array(growing);
         growing.resize(4);
         whole.set([0x77, 0x78, 0x79, 0x7A]);
         return [
             web.utf8Decode(new Uint8Array(buffer, 2, 3), true, true),
             web.utf8Decode(new Uint8Array(buffer).subarray(3), true, true),
             web.utf8Decode(buffer, true, true),
             web.utf8Decode(new ArrayBuffer(0), true, true),
             web.utf8Decode(new Uint8Array(0), true, true),
             web.utf8Decode(new Uint8Array(buffer, 6), true, true),
             before,
             web.utf8Decode(tracking, true, true),
             web.utf8Decode(whole, true, true),
         ];",
    )?;
    assert_eq!(
        decoded,
        json!(["abc", "bcx", "xxabcx", "", "", "", "bcd", "bc", "wxyz"])
    );
    Ok(())
}

/// A detached or out-of-bounds buffer leaves the engine a pending `TypeError` when it is
/// probed; the helper takes it, throws its own, and the next call works.
#[test]
fn decoding_refuses_other_values_and_detached_buffers() -> super::TestResult {
    let errors = run("const detached = new ArrayBuffer(4);
         const view = new Uint8Array(detached);
         detached.transfer();
         const shrinking = new ArrayBuffer(8, { maxByteLength: 8 });
         const outOfBounds = new Uint8Array(shrinking, 4, 4);
         shrinking.resize(2);
         const results = [
             thrown(() => web.utf8Decode(detached, false, true)),
             thrown(() => web.utf8Decode(view, false, true)),
             thrown(() => web.utf8Decode(outOfBounds, false, true)),
             thrown(() => web.utf8Decode(new Uint16Array(2), false, true)),
             thrown(() => web.utf8Decode(new Uint8ClampedArray(2), false, true)),
             thrown(() => web.utf8Decode(new DataView(new ArrayBuffer(2)), false, true)),
             thrown(() => web.utf8Decode(new Proxy(new Uint8Array(2), {}), false, true)),
             thrown(() => web.utf8Decode([0x61], false, true)),
             thrown(() => web.utf8Decode('a', false, true)),
             thrown(() => web.utf8Decode({ byteLength: 1 }, false, true)),
             thrown(() => web.utf8Decode(null, false, true)),
             thrown(() => web.utf8Decode(new Uint8Array(1), 1, true)),
             thrown(() => web.utf8Decode(new Uint8Array(1), false, undefined)),
         ];
         results.push(web.utf8Decode(new Uint8Array([0x6F, 0x6B]), true, true));
         return results;")?;
    let bytes = "TypeError: expected an ArrayBuffer or Uint8Array that is not detached";
    let boolean = "TypeError: expected a boolean";
    assert_eq!(
        errors,
        json!([
            bytes, bytes, bytes, bytes, bytes, bytes, bytes, bytes, bytes, bytes, bytes, boolean,
            boolean, "ok"
        ])
    );
    Ok(())
}

#[test]
fn text_at_the_limit_converts_and_longer_text_throws_a_range_error() -> super::TestResult {
    let results = run(&format!(
        "const limit = {MAX_TEXT_BYTES};
         return [
             web.utf8Encode('a'.repeat(limit)).length,
             thrown(() => web.utf8Encode('a'.repeat(limit + 1))),
             thrown(() => web.utf8Encode('\\u0801'.repeat(limit / 3 + 1))),
             web.utf8Decode(new Uint8Array(limit).fill(0x61), true, true).length,
             thrown(() => web.utf8Decode(new Uint8Array(limit + 1), true, true)),
             thrown(() => web.utf8Decode(new ArrayBuffer(limit + 1), false, false)),
         ];"
    ))?;
    let over = format!("RangeError: input is over the limit of {MAX_TEXT_BYTES} bytes");
    assert_eq!(
        results,
        json!([MAX_TEXT_BYTES, over, over, MAX_TEXT_BYTES, over, over])
    );
    Ok(())
}

/// A string of more UTF-16 code units than the limit is refused before it is copied:
/// converting this one would need three times its 32 MiB in a 48 MiB heap, which stops
/// the engine with out of memory instead.
#[test]
fn an_oversized_wide_string_is_refused_before_it_is_converted() -> super::TestResult {
    let result = run_in(
        48 * 1024 * 1024,
        &format!(
            "const wide = '\\u0101'.repeat({MAX_TEXT_BYTES} + 1);
             return [thrown(() => web.utf8Encode(wide)), thrown(() => web.formParse(wide))];"
        ),
    )?;
    let over = format!("RangeError: input is over the limit of {MAX_TEXT_BYTES} bytes");
    assert_eq!(result, json!([over, over]));
    Ok(())
}

/// Converting a string the engine has no heap left for throws the engine's own out-of-memory
/// error, which the session recognises, not a catchable error of the helper's. The 8 MiB
/// string is one byte per code unit, so `toWellFormed` returns it without a copy and the
/// 16 MiB UTF-8 conversion is the call's first large request, which 4 MiB of headroom
/// refuses while leaving the engine room for its error. A wide string would not do: its
/// well-formed copy is made inside the call, after the heap is measured, and the allocator
/// may charge it more than it asked for, leaving no room for the error (the engine then
/// throws `null`).
#[test]
fn running_out_of_heap_while_converting_keeps_the_engine_error() -> super::TestResult {
    let result = run_with_headroom(
        "const narrow = '\\u00e9'.repeat(8 * 1024 * 1024);",
        4 * 1024 * 1024,
        "return thrown(() => web.utf8Encode(narrow));",
    )?;
    assert_eq!(result, json!("InternalError: out of memory"));
    Ok(())
}

/// The byte view the request bodies use: an exact copy of the viewed range, refused over
/// the caller's limit before anything is allocated, and never leaving an exception behind.
#[test]
fn copy_bytes_copies_the_viewed_range() -> super::TestResult {
    with_helpers(HEAP_BYTES, |ctx, helpers| -> rquickjs::Result<()> {
        let keys = &helpers.keys;
        let view: Value = ctx.eval("new Uint8Array([1, 2, 3, 4, 5, 6]).subarray(1, 5)")?;
        assert_eq!(copy_bytes(keys, &view, 4).unwrap(), vec![2, 3, 4, 5]);
        assert!(matches!(
            copy_bytes(keys, &view, 3),
            Err(BytesError::TooLarge { limit: 3 })
        ));
        let buffer: Value = ctx.eval("new Uint8Array([7, 8]).buffer")?;
        assert_eq!(copy_bytes(keys, &buffer, 2).unwrap(), vec![7, 8]);
        let empty: Value = ctx.eval("new ArrayBuffer(0)")?;
        assert_eq!(copy_bytes(keys, &empty, 0).unwrap(), Vec::<u8>::new());
        let refused: Value = ctx.eval(
            "const buffer = new ArrayBuffer(2);
             const view = new Uint8Array(buffer);
             buffer.transfer();
             [buffer, view, new Int8Array(2), new Proxy(new Uint8Array(1), {}), {}, 1]",
        )?;
        let refused = refused.into_array().unwrap();
        for index in 0..refused.len() {
            let value: Value = refused.get(index)?;
            assert!(matches!(
                copy_bytes(keys, &value, 16),
                Err(BytesError::NotBytes)
            ));
            assert!(!ctx.has_exception(), "{index}");
        }
        Ok(())
    })??;
    Ok(())
}

#[test]
fn decode_utf8_borrows_and_decodes_the_viewed_range() -> super::TestResult {
    with_helpers(HEAP_BYTES, |ctx, helpers| -> rquickjs::Result<()> {
        let keys = &helpers.keys;
        let view: Value = ctx.eval("new Uint8Array([0xEF, 0xBB, 0xBF, 0x68, 0x69, 0xFF])")?;
        let replace = Decode {
            fatal: false,
            strip_bom: true,
        };
        assert_eq!(
            decode_utf8(keys, &view, 6, replace).unwrap(),
            Ok("hi\u{FFFD}".to_owned())
        );
        let fatal = Decode {
            fatal: true,
            strip_bom: true,
        };
        assert_eq!(decode_utf8(keys, &view, 6, fatal).unwrap(), Err(Malformed));
        assert!(matches!(
            decode_utf8(keys, &view, 5, replace),
            Err(BytesError::TooLarge { limit: 5 })
        ));
        Ok(())
    })??;
    Ok(())
}
