//! `crypto` and `Crypto` as `web/random.js` defines them, run as whole bundles on the
//! virtual clock. What the bytes are is tested with sources of known bytes; the operating
//! system's is only asked for its length and for not repeating itself.

use super::web_globals::{bundle, global, logged, read, shapes, tag};
use super::web_streams::{KINDS, POISON, heap_after};
use super::*;
use crate::web::random::{Source, SourceFailed};
use serde_json::{Value as Json, json};

/// `kinds(CRYPTO)` is how the two globals are defined now; see [`KINDS`].
const CRYPTO: &str = "const CRYPTO = ['crypto', 'Crypto'];";

/// [`logged`] with `source` in the operating system's place.
pub(super) fn logged_from(source: Source, body: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    read(Options {
        random: source,
        ..options(&bundle(body))
    })
}

/// Writes 1, 2, 3 and so on, so that a byte in the wrong place shows and none is zero.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a source can fail; this one does not"
)]
pub(super) fn counting(bytes: &mut [u8]) -> Result<(), SourceFailed> {
    for (byte, count) in bytes.iter_mut().zip((1..=255).cycle()) {
        *byte = count;
    }
    Ok(())
}

/// Fails after it has written, as a source that stops half way does.
pub(super) fn failing(bytes: &mut [u8]) -> Result<(), SourceFailed> {
    bytes.fill(7);
    Err(SourceFailed)
}

#[test]
fn crypto_has_the_standard_shape_without_subtle() -> TestResult {
    // The comma expression reads one first, which loads the file.
    let shapes = shapes("(Crypto, ['Crypto'])")?;
    assert_eq!(
        shapes["Crypto"],
        json!({
            "property": global(), "name": "Crypto", "length": 0, "tag": tag("Crypto"),
            "members": {"getRandomValues": 1, "randomUUID": 0}, "statics": {}, "enumerable": [],
        })
    );
    let logged = logged(
        r"
        crypto;
        const { value, ...attributes } = Object.getOwnPropertyDescriptor(globalThis, 'crypto');
        log([attributes, value instanceof Crypto, String(value), Reflect.ownKeys(value)]);
        log(['subtle' in crypto, typeof crypto.subtle, crypto.subtle?.digest === undefined]);
        const { getRandomValues, randomUUID } = crypto;
        log([() => new Crypto(), () => Crypto(), () => crypto.getRandomValues(),
            () => getRandomValues(new Uint8Array(1)), () => randomUUID(),
            () => getRandomValues.call({}, new Uint8Array(1)),
            () => randomUUID.call(Object.create(crypto)), () => randomUUID.call(1),
        ].map((attempt) => thrown(attempt).split(':')[0]));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                {"writable": true, "enumerable": false, "configurable": true},
                true,
                "[object Crypto]",
                []
            ]),
            json!([false, "undefined", true]),
            json!(vec!["TypeError"; 8]),
        ]
    );
    Ok(())
}

#[test]
fn reading_either_crypto_global_replaces_both_and_a_mock_of_one_wins() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}{CRYPTO}
        log([kinds(CRYPTO), 'crypto' in globalThis, Object.keys(globalThis).includes('crypto')]);
        log([crypto === crypto, crypto instanceof Crypto, kinds(CRYPTO), kinds()]);"
    ))?;
    assert_eq!(
        logged,
        [
            json!([["accessor", "accessor"], true, false]),
            json!([
                true,
                true,
                ["data", "data"],
                ["accessor", "accessor", "accessor"]
            ]),
        ]
    );
    for replace in [
        "globalThis.crypto = mock;",
        "crypto = mock;",
        "Object.defineProperty(globalThis, 'crypto', { value: mock, writable: true, configurable: true });",
        "var crypto = mock;",
    ] {
        let logged = self::logged(&format!(
            r"{KINDS}{CRYPTO}
            const mock = {{ randomUUID: () => 'mocked' }};
            {replace}
            log([crypto.randomUUID(), kinds(CRYPTO)]);
            log([Crypto.name, crypto.randomUUID(), kinds(CRYPTO)]);"
        ))?;
        assert_eq!(
            logged,
            [
                json!(["mocked", ["data", "accessor"]]),
                json!(["Crypto", "mocked", ["data", "data"]]),
            ],
            "{replace}"
        );
    }
    // Once loaded, one method can be mocked like any other.
    let logged = self::logged(
        "crypto.randomUUID = () => 'mocked';
        log([crypto.randomUUID(), crypto.getRandomValues(new Uint8Array(3)).length]);",
    )?;
    assert_eq!(logged, [json!(["mocked", 3])]);
    Ok(())
}

#[test]
fn the_bytes_come_from_the_operating_system() -> TestResult {
    let logged = logged(
        r"
        const draw = () => crypto.getRandomValues(new Uint8Array(32)).join();
        log([draw() === draw(),
            /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(crypto.randomUUID())]);
        ",
    )?;
    assert_eq!(logged, [json!([false, true])]);
    Ok(())
}

#[test]
fn a_failing_source_throws_an_operation_error_and_changes_nothing() -> TestResult {
    let logged = logged_from(
        failing,
        r"
        const array = new Uint8Array([1, 2, 3]);
        const attempt = (f) => {
            try { return ['returned', f()]; }
            catch (error) { return [error instanceof DOMException, error.name, error.message]; }
        };
        log([attempt(() => crypto.getRandomValues(array)), [...array], attempt(() => crypto.randomUUID())]);
        // No bytes are needed for these, so nothing can fail.
        log(attempt(() => crypto.getRandomValues(new Uint8Array(0)).length));
        ",
    )?;
    let failed = json!([
        true,
        "OperationError",
        "The operating system gave no random bytes"
    ]);
    assert_eq!(
        logged,
        [json!([failed, [1, 2, 3], failed]), json!(["returned", 0])]
    );
    Ok(())
}

#[test]
fn every_integer_array_is_filled_and_returned() -> TestResult {
    let logged = logged_from(
        counting,
        r"
        for (const type of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array,
            Int32Array, Uint32Array, BigInt64Array, BigUint64Array]) {
            const array = new type(2);
            const same = crypto.getRandomValues(array) === array;
            log([type.name, same, [...new Uint8Array(array.buffer)].join() ===
                Array.from({ length: 2 * type.BYTES_PER_ELEMENT }, (_, index) => index + 1).join()]);
        }
        ",
    )?;
    let filled: Vec<Json> = [
        "Int8Array",
        "Uint8Array",
        "Uint8ClampedArray",
        "Int16Array",
        "Uint16Array",
        "Int32Array",
        "Uint32Array",
        "BigInt64Array",
        "BigUint64Array",
    ]
    .map(|name| json!([name, true, true]))
    .into();
    assert_eq!(logged, filled);
    Ok(())
}

#[test]
fn only_the_bytes_a_view_covers_now_are_filled() -> TestResult {
    let logged = logged_from(
        counting,
        r"
        const whole = (buffer) => [...new Uint8Array(buffer)];
        const middle = new ArrayBuffer(8);
        crypto.getRandomValues(new Uint16Array(middle, 2, 2));
        log(whole(middle));

        const empty = new Uint8Array(new ArrayBuffer(4), 2, 0);
        log([crypto.getRandomValues(empty) === empty, whole(empty.buffer)]);

        const detached = new Uint8Array(4);
        const moved = detached.buffer.transfer();
        log([crypto.getRandomValues(detached) === detached, detached.length, whole(moved)]);

        // A view that follows its buffer's length, and one the buffer has shrunk away from.
        const resizable = new ArrayBuffer(2, { maxByteLength: 8 });
        const following = new Uint8Array(resizable, 1), fixed = new Uint8Array(resizable, 1, 1);
        resizable.resize(4);
        crypto.getRandomValues(following);
        log(whole(resizable));
        resizable.resize(1);
        log([crypto.getRandomValues(fixed) === fixed, whole(resizable)]);

        // What a subclass or an own property says of the range does not count.
        class Lying extends Uint8Array {
            get byteLength() { return 1; }
            get byteOffset() { return 3; }
            get buffer() { return middle; }
            get [Symbol.toStringTag]() { return 'Float64Array'; }
            static get [Symbol.species]() { throw new Error('species'); }
            set() { throw new Error('set'); }
        }
        const lying = new Lying(3);
        log([crypto.getRandomValues(lying) === lying, [...lying], whole(middle)]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([0, 0, 1, 2, 3, 4, 0, 0]),
            json!([true, [0, 0, 0, 0]]),
            json!([true, 0, [0, 0, 0, 0]]),
            json!([0, 1, 2, 3]),
            json!([true, [0]]),
            json!([true, [1, 2, 3], [0, 0, 1, 2, 3, 4, 0, 0]]),
        ]
    );
    Ok(())
}

#[test]
fn refused_values_and_too_many_bytes_throw_and_change_nothing() -> TestResult {
    let logged = logged_from(
        counting,
        r"
        const refused = (value) => {
            try { crypto.getRandomValues(value); return 'returned'; }
            catch (error) { return [error instanceof DOMException, error.name]; }
        };
        const floats = [new Float32Array(2), new Float64Array(2), new Float16Array(2),
            new Float64Array(20000)];
        const buffer = new ArrayBuffer(8);
        const values = [...floats, new DataView(buffer), buffer, [0, 0], {}, undefined, null, 1, '1',
            new Proxy(new Uint8Array(buffer), {}),
            { [Symbol.toStringTag]: 'Uint8Array', byteLength: 8, buffer }];
        log([values.length, [...new Set(values.map((value) => JSON.stringify(refused(value))))]]);
        log([floats.every((array) => array.every((value) => value === 0)),
            new Uint8Array(buffer).every((value) => value === 0)]);

        // The limit counts bytes, whatever the elements are.
        for (const [type, most] of [[Uint8Array, 65536], [Uint16Array, 32768], [BigInt64Array, 8192]]) {
            const array = new type(most), over = new type(most + 1);
            const view = new Uint8Array(array.buffer);
            log([refused(array), view[0], view[65535], refused(over),
                over.every((value) => value == 0)]);
        }
        ",
    )?;
    let within = json!(["returned", 1, 1, [true, "QuotaExceededError"], true]);
    assert_eq!(
        logged,
        [
            json!([14, ["[true,\"TypeMismatchError\"]"]]),
            json!([true, true]),
            within.clone(),
            within.clone(),
            within,
        ]
    );
    Ok(())
}

#[test]
fn a_uuid_sets_the_version_and_variant_bits_and_keeps_the_rest() -> TestResult {
    let ones: Source = |bytes| {
        bytes.fill(0xFF);
        Ok(())
    };
    let zeros: Source = |_| Ok(());
    for (source, expected) in [
        (counting as Source, "01020304-0506-4708-890a-0b0c0d0e0f10"),
        (ones, "ffffffff-ffff-4fff-bfff-ffffffffffff"),
        (zeros, "00000000-0000-4000-8000-000000000000"),
    ] {
        assert_eq!(
            logged_from(source, "log(crypto.randomUUID());")?,
            [json!(expected)]
        );
    }
    Ok(())
}

#[test]
fn crypto_loaded_after_a_bundle_patched_everything_still_works() -> TestResult {
    let logged = logged_from(
        counting,
        &format!(
            r"{KINDS}{CRYPTO}{POISON}
            const out = {{ __proto__: null, unloaded: kinds(CRYPTO).join(), bytes: '', refused: '' }};
            const typed = Object.getPrototypeOf(Uint8Array.prototype);
            const view = new Uint8Array(new ArrayBuffer(6), 1, 4), whole = new Uint8Array(view.buffer);
            const wrong = [new Float64Array(1), new Uint8Array(65537)], DOMExceptionPrototype = DOMException.prototype;
            const nameOf = getOwnPropertyDescriptor(DOMExceptionPrototype, 'name').get;
            poisonAll([String.prototype, typed, Object.getPrototypeOf(Uint8Array), Uint8Array, Uint8Array.prototype,
                ArrayBuffer, ArrayBuffer.prototype, DOMExceptionPrototype],
            ['undefined', 'Float64Array', 'message', 'name', 'length'],
            ['Uint8Array', 'ArrayBuffer', 'DOMException', 'String']);
            out.same = crypto.getRandomValues(view) === view;
            for (let index = 0; index < 6; index++) out.bytes += whole[index] + ' ';
            for (let index = 0; index < 2; index++)
                try {{ crypto.getRandomValues(wrong[index]); }}
                catch (error) {{ out.refused += apply(nameOf, error, []) + ' '; }}
            out.uuid = crypto.randomUUID();
            write(stringify(out));"
        ),
    )?;
    assert_eq!(
        logged,
        [json!({
            "unloaded": "accessor,accessor",
            "bytes": "0 1 2 3 4 0 ",
            "refused": "TypeMismatchError QuotaExceededError ",
            "same": true,
            "uuid": "01020304-0506-4708-890a-0b0c0d0e0f10",
        })]
    );
    Ok(())
}

#[test]
fn loading_crypto_loads_no_stream() {
    let unused = heap_after("");
    let loaded = heap_after("crypto;");
    let readable = heap_after("ReadableStream;");
    assert!(loaded > unused, "{unused} -> {loaded}");
    assert!(loaded < readable, "{loaded} is not under {readable}");
}
