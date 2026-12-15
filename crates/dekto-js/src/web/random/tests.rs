//! The native function alone, with what the prelude never sends it.

use super::{MAX_RANDOM_BYTES, SourceFailed, function};
use rquickjs::{CatchResultExt, Context, Function, Runtime, Value};

/// What the function makes of the JS expression `length`: how many bytes it returned, or
/// the name of what it threw. The source writes a byte the engine's zeroed memory never has.
fn answer(length: &str) -> Result<String, Box<dyn std::error::Error>> {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| {
        let bytes = function(&ctx, |bytes| {
            assert!(bytes.len() <= MAX_RANDOM_BYTES, "{} bytes", bytes.len());
            bytes.fill(7);
            Ok(())
        })?;
        let ask: Function = ctx.eval(format!(
            "(bytes) => {{
                try {{
                    const given = bytes({length});
                    if (!given.every((byte) => byte === 7)) return 'not filled';
                    return given.constructor.name + ' ' + given.length;
                }} catch (error) {{ return error.name; }}
            }}"
        ))?;
        Ok(ask.call((bytes,))?)
    })
}

#[test]
fn a_length_over_the_limit_or_no_length_is_refused_before_the_source_is_asked()
-> Result<(), Box<dyn std::error::Error>> {
    for (length, expected) in [
        ("0", "Uint8Array 0"),
        ("16", "Uint8Array 16"),
        ("65536", "Uint8Array 65536"),
        ("65537", "RangeError"),
        ("2147483647", "RangeError"),
        // The engine holds no more as an integer, and the prelude sends only integers.
        ("2147483648", "TypeError"),
        ("2 ** 53", "TypeError"),
        ("-1", "TypeError"),
        ("1.5", "TypeError"),
        ("NaN", "TypeError"),
        ("Infinity", "TypeError"),
        ("'16'", "TypeError"),
        ("16n", "TypeError"),
        ("undefined", "TypeError"),
        ("null", "TypeError"),
        ("{ valueOf: () => 16 }", "TypeError"),
        ("[16]", "TypeError"),
    ] {
        assert_eq!(answer(length)?, expected, "{length}");
    }
    Ok(())
}

#[test]
fn a_failed_source_gives_nothing_of_what_it_wrote() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| {
        let bytes = function(&ctx, |bytes| {
            bytes.fill(7);
            Err(SourceFailed)
        })?;
        let given: Value = bytes
            .call((16,))
            .catch(&ctx)
            .map_err(|error| error.to_string())?;
        assert!(given.is_undefined(), "{given:?}");
        Ok(())
    })
}
