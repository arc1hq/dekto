//! The URL and form-urlencoding helpers the web prelude builds `URL` and `URLSearchParams`
//! on, called through the object `web::install` returns, as the prelude will call them.

use crate::web::{MAX_TEXT_BYTES, MAX_URL_BYTES};
use rquickjs::{Context, Ctx, Function, Persistent, Runtime};
use serde_json::{Value as Json, json};
use std::error::Error as StdError;

/// The heap the helpers' tests run in: room for 16 MiB strings and their copies.
const TEST_HEAP_BYTES: usize = 256 * 1024 * 1024;

/// Runs `check` in a fresh engine with a `memory_bytes` heap limit, given the installed
/// helpers. They are dropped before the runtime, as the session drops them.
pub(super) fn with_helpers<R>(
    memory_bytes: usize,
    check: impl for<'js> FnOnce(&Ctx<'js>, &crate::web::Helpers<'js>) -> R,
) -> Result<R, Box<dyn StdError>> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(memory_bytes);
    let context = Context::full(&runtime)?;
    let result = context.with(|ctx| -> rquickjs::Result<R> {
        let helpers = crate::web::install(&ctx)?;
        Ok(check(&ctx, &helpers))
    })?;
    Ok(result)
}

/// Declares `thrown(f)`, which returns `"<constructor>: <message>"` for what `f` throws, or
/// `"returned"`.
const THROWN: &str = "const thrown = (f) => {
    try { f(); return 'returned'; }
    catch (error) { return `${error.constructor.name}: ${error.message}`; }
};";

/// Runs `body` as the body of a function of `web`, the helper object, and returns what it
/// returns, through JSON. `body` can use `thrown(f)`.
pub(super) fn run_in(memory_bytes: usize, body: &str) -> Result<Json, Box<dyn StdError>> {
    let source = format!(
        "(web) => {{
            {THROWN}
            return JSON.stringify((() => {{ {body} }})());
        }}"
    );
    let json = with_helpers(memory_bytes, |ctx, helpers| -> Result<String, String> {
        let function: Function = ctx.eval(source).map_err(|error| error.to_string())?;
        function
            .call((helpers.object.clone(),))
            .map_err(|error| format!("{error}: {:?}", ctx.catch()))
    })??;
    Ok(serde_json::from_str(&json)?)
}

/// Like [`run_in`], but `setup` first runs with no heap limit, and `body` (which sees the
/// constants `setup` declares) then runs with the limit set to the heap the engine accounts
/// at that point plus `headroom` bytes.
///
/// A fixed limit cannot test what happens at the edge of the heap: `QuickJS` checks a
/// request against the limit but then accounts the block's usable size (`js_malloc_rt`),
/// and the macOS allocator may serve a large request from a larger cached block (an 8 MiB
/// string has been charged 16 MiB), depending on what other threads freed. Measuring
/// after `setup` absorbs that for every block `setup` made, so `body` must make no large
/// allocation before the one it expects to fail.
pub(super) fn run_with_headroom(
    setup: &str,
    headroom: usize,
    body: &str,
) -> Result<Json, Box<dyn StdError>> {
    let source = format!(
        "(web) => {{
            {THROWN}
            {setup}
            return () => JSON.stringify((() => {{ {body} }})());
        }}"
    );
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    let (keys, attempt) = context.with(|ctx| -> rquickjs::Result<_> {
        let helpers = crate::web::install(&ctx)?;
        let function: Function = ctx.eval(source)?;
        let attempt: Function = function.call((helpers.object,))?;
        Ok((helpers.keys, Persistent::save(&ctx, attempt)))
    })?;
    let accounted = usize::try_from(runtime.memory_usage().malloc_size)?;
    runtime.set_memory_limit(accounted + headroom);
    let json = context.with(|ctx| -> Result<String, String> {
        let attempt = attempt.restore(&ctx).map_err(|error| error.to_string())?;
        attempt
            .call(())
            .map_err(|error| format!("{error}: {:?}", ctx.catch()))
    })?;
    // The helpers' keys go before the runtime, as the session drops them.
    drop(keys);
    Ok(serde_json::from_str(&json)?)
}

pub(super) fn run(body: &str) -> Result<Json, Box<dyn StdError>> {
    run_in(TEST_HEAP_BYTES, body)
}

#[test]
fn an_absolute_url_parses_into_its_components() -> super::TestResult {
    let parsed =
        run("return web.parseUrl('HTTPS://user:pw@Example.COM:8443/a/../b/%7e?x=1#frag');")?;
    assert_eq!(
        parsed,
        json!({
            "href": "https://user:pw@example.com:8443/b/%7e?x=1#frag",
            "origin": "https://example.com:8443",
            "protocol": "https:",
            "username": "user",
            "password": "pw",
            "host": "example.com:8443",
            "hostname": "example.com",
            "port": "8443",
            "pathname": "/b/%7e",
            "search": "?x=1",
            "hash": "#frag",
        })
    );
    let default_port = run(
        "const url = web.parseUrl('http://a.example:80'); return [url.href, url.host, url.port];",
    )?;
    assert_eq!(default_port, json!(["http://a.example/", "a.example", ""]));
    Ok(())
}

#[test]
fn a_relative_url_resolves_against_its_base() -> super::TestResult {
    let resolved = run("const base = 'https://a.example/x/y/z?old#h';
         return [
             web.parseUrl('../c?q#n', base).href,
             web.parseUrl('//b.example/p', base).href,
             web.parseUrl('?only', base).href,
             web.parseUrl('#h2', base).href,
             web.parseUrl('', base).href,
             web.parseUrl('http://other.example/', base).href,
             web.parseUrl('https://a.example/', undefined).href,
         ];")?;
    assert_eq!(
        resolved,
        json!([
            "https://a.example/x/c?q#n",
            "https://b.example/p",
            "https://a.example/x/y/z?only",
            "https://a.example/x/y/z?old#h2",
            "https://a.example/x/y/z?old",
            "http://other.example/",
            "https://a.example/",
        ])
    );
    Ok(())
}

#[test]
fn invalid_input_throws_a_type_error() -> super::TestResult {
    let errors = run("return [
             thrown(() => web.parseUrl('not a url')),
             thrown(() => web.parseUrl('/relative')),
             thrown(() => web.parseUrl('https://exa mple.com/')),
             thrown(() => web.parseUrl('http://[::1')),
             thrown(() => web.parseUrl('https://a.example:99999/')),
             thrown(() => web.parseUrl('https://a.example/', 'not a base')),
             thrown(() => web.parseUrl(5)),
             thrown(() => web.parseUrl(new String('https://a.example/'))),
             thrown(() => web.parseUrl('https://a.example/', null)),
             thrown(() => web.parseUrl()).startsWith('TypeError: '),
         ];")?;
    let invalid = "TypeError: Invalid URL";
    let not_string = "TypeError: expected a string";
    assert_eq!(
        errors,
        json!([
            invalid, invalid, invalid, invalid, invalid, invalid, not_string, not_string,
            not_string, true
        ])
    );
    Ok(())
}

#[test]
fn hosts_go_through_idna_and_percent_decoding() -> super::TestResult {
    let hosts = run("return [
             web.parseUrl('https://bücher.example/').hostname,
             web.parseUrl('https://ＥＸＡＭＰＬＥ.com/').hostname,
             web.parseUrl('https://ex%41mple.com/').hostname,
             web.parseUrl('https://xn--bcher-kva.example/').hostname,
             web.parseUrl('http://[0:0::1]:3000/').host,
             web.parseUrl('http://0x7f.1/').hostname,
             thrown(() => web.parseUrl('https://exa%00mple.com/')),
             thrown(() => web.parseUrl('https://a<b.example/')),
         ];")?;
    assert_eq!(
        hosts,
        json!([
            "xn--bcher-kva.example",
            "example.com",
            "example.com",
            "xn--bcher-kva.example",
            "[::1]:3000",
            "127.0.0.1",
            "TypeError: Invalid URL",
            "TypeError: Invalid URL",
        ])
    );
    Ok(())
}

#[test]
fn origins_follow_the_url_standard() -> super::TestResult {
    let origins = run("return [
             'https://a.example:443/x', 'http://[::1]:3000/', 'file:///tmp/x', 'data:,hi',
             'blob:https://a.example/id', 'mailto:a@b.example', 'custom://host/path',
         ].map((input) => web.parseUrl(input).origin);")?;
    assert_eq!(
        origins,
        json!([
            "https://a.example",
            "http://[::1]:3000",
            "null",
            "null",
            "https://a.example",
            "null",
            "null",
        ])
    );
    Ok(())
}

#[test]
fn lone_surrogates_in_a_url_become_replacement_characters() -> super::TestResult {
    let pathname = run("return web.parseUrl('https://a.example/\\uD800x\\uDC00').pathname;")?;
    assert_eq!(pathname, json!("/%EF%BF%BDx%EF%BF%BD"));
    Ok(())
}

#[test]
fn each_setter_follows_the_url_standard() -> super::TestResult {
    let set = run("const url = 'https://user:pw@a.example:8443/p?q=1#h';
         const set = (component, value) => web.setUrl(url, component, value).href;
         return [
             set('href', 'http://b.example/x'),
             set('protocol', 'http'),
             set('protocol', 'wss:'),
             set('protocol', 'file'),
             set('protocol', '1bad'),
             set('username', 'us er'),
             set('password', 'p@ss'),
             set('host', 'b.example:99'),
             set('host', 'b.example'),
             set('hostname', 'c.example'),
             set('hostname', 'c.example:1'),
             set('port', '8080'),
             set('port', '443'),
             set('port', ''),
             set('port', 'abc'),
             set('port', '99999'),
             set('pathname', '/x y/../z'),
             set('search', 'a=b c'),
             set('search', '?'),
             set('search', ''),
             set('hash', 'frag ment'),
             set('hash', ''),
             web.setUrl('mailto:a@b.example', 'pathname', '/x').href,
             web.setUrl('mailto:a@b.example', 'host', 'c.example').href,
         ];")?;
    assert_eq!(
        set,
        json!([
            "http://b.example/x",
            "http://user:pw@a.example:8443/p?q=1#h",
            "wss://user:pw@a.example:8443/p?q=1#h",
            "https://user:pw@a.example:8443/p?q=1#h",
            "https://user:pw@a.example:8443/p?q=1#h",
            "https://us%20er:pw@a.example:8443/p?q=1#h",
            "https://user:p%40ss@a.example:8443/p?q=1#h",
            "https://user:pw@b.example:99/p?q=1#h",
            "https://user:pw@b.example:8443/p?q=1#h",
            "https://user:pw@c.example:8443/p?q=1#h",
            "https://user:pw@a.example:8443/p?q=1#h",
            "https://user:pw@a.example:8080/p?q=1#h",
            "https://user:pw@a.example/p?q=1#h",
            "https://user:pw@a.example/p?q=1#h",
            "https://user:pw@a.example:8443/p?q=1#h",
            "https://user:pw@a.example:8443/p?q=1#h",
            "https://user:pw@a.example:8443/z?q=1#h",
            "https://user:pw@a.example:8443/p?a=b%20c#h",
            "https://user:pw@a.example:8443/p?#h",
            "https://user:pw@a.example:8443/p#h",
            "https://user:pw@a.example:8443/p?q=1#frag%20ment",
            "https://user:pw@a.example:8443/p?q=1",
            "mailto:a@b.example",
            "mailto:a@b.example",
        ])
    );
    let components = run(
        "const url = web.setUrl('https://a.example/', 'hostname', 'b.example');
         return [url.host, url.origin, Object.keys(url).length];",
    )?;
    assert_eq!(components, json!(["b.example", "https://b.example", 11]));
    Ok(())
}

#[test]
fn setters_refuse_what_the_standard_refuses() -> super::TestResult {
    let errors = run("return [
             thrown(() => web.setUrl('https://a.example/', 'href', 'not a url')),
             thrown(() => web.setUrl('not a url', 'hash', 'x')),
             thrown(() => web.setUrl('https://a.example/', 'origin', 'https://b.example')),
             thrown(() => web.setUrl('https://a.example/', 'searchParams', 'a=b')),
             thrown(() => web.setUrl('https://a.example/', 'Hash', 'x')),
             thrown(() => web.setUrl('https://a.example/', 'hash', 5)),
         ];")?;
    assert_eq!(
        errors,
        json!([
            "TypeError: Invalid URL",
            "TypeError: Invalid URL",
            "TypeError: unknown URL component",
            "TypeError: unknown URL component",
            "TypeError: unknown URL component",
            "TypeError: expected a string",
        ])
    );
    Ok(())
}

/// Invariant 6 over the setters: hostile values on every kind of URL either change it to a
/// URL that serialises to itself again or leave it unchanged. Only `href` throws.
///
/// Two kinds of result parse again to a different URL, and both must still parse:
/// - The URL standard's own: its parser drops a `file:` URL's host in front of a Windows
///   drive letter, so `file:///C:/x` given a host, or `file://host/x` given the path `C:`,
///   loses the host when parsed again. Browsers do the same.
/// - url 2.5.8's: a URL without a host whose path starts with an empty segment
///   serialises its path as `/.//…`, and the crate keeps that `/.` after a setter adds a
///   host or replaces the path, where the standard writes it only for a null host and a
///   path that starts with an empty segment. Parsing the result again drops the `/.`,
///   which is the standard's answer.
#[test]
fn every_setter_survives_hostile_values() -> super::TestResult {
    let failures = run("const bases = [
             'https://user:pw@example.com:8080/p/a?q=1#h', 'http://[::1]/', 'file:///C:/x',
             'file://host/share/x', 'mailto:a@b.example', 'data:text/plain,hi', 'foo://',
             'foo:/a/b', 'sc://ñ/x', 'non-special://host/path', 'web+demo:/.//not-a-host/',
             'blob:https://a.example/id', 'javascript:alert(1)', 'http://a.example',
         ];
         const values = [
             '', ' ', '\\u0000', '\\t\\n', '%', '%zz', '%00', '[::1]', '[', ']', ':', '@', '/',
             '\\\\', '?', '#', '..', '../..', '/.//', 'a:b@c', '99999999', '-1', '0', '65535',
             '\\u00e9', 'xn--', 'xn--a', '\\uD83D\\uDE00', '\\uD800', 'file:', 'javascript:',
             'http:', 'https', 'C:', 'a'.repeat(3000), 'xn--' + 'a'.repeat(2500),
             'host:1:2', '1.2.3.4.5', '0x100000000', '[::1', 'b.example:x',
         ];
         const components = [
             'href', 'protocol', 'username', 'password', 'host', 'hostname', 'port',
             'pathname', 'search', 'hash',
         ];
         const failures = [];
         for (const base of bases) {
             const original = web.parseUrl(base).href;
             for (const component of components) {
                 for (const value of values) {
                     let href;
                     try {
                         href = web.setUrl(original, component, value).href;
                     } catch (error) {
                         if (component !== 'href' || !(error instanceof TypeError)) {
                             const message = String(error).toWellFormed();
                             failures.push([base, component, values.indexOf(value), message]);
                         }
                         continue;
                     }
                     const again = web.parseUrl(href).href;
                     const driveLetter = /^file:\\/\\/[^/]+\\/[A-Za-z]:/.test(href)
                         && again === href.replace(/^file:\\/\\/[^/]+/, 'file://');
                     const dotPrefix = /^[a-z+]+:(\\/\\/[^/]*)?\\/\\.\\//.test(href)
                         && again === href.replace('/./', '/');
                     if (again !== href && !driveLetter && !dotPrefix) {
                         failures.push([base, component, values.indexOf(value), href]);
                     }
                 }
             }
         }
         return failures;")?;
    assert_eq!(failures, json!([]));
    Ok(())
}

#[test]
fn urls_at_the_limit_parse_and_longer_ones_throw_a_range_error() -> super::TestResult {
    let results = run(&format!(
        "const limit = {MAX_URL_BYTES};
         const prefix = 'https://a.example/';
         const atLimit = prefix + 'a'.repeat(limit - prefix.length);
         const over = atLimit + 'a';
         return [
             web.parseUrl(atLimit).href.length,
             web.parseUrl('/' + 'a'.repeat(limit - prefix.length), prefix).href.length,
             web.setUrl(atLimit, 'hash', '').href.length,
             thrown(() => web.parseUrl(over)),
             thrown(() => web.parseUrl('/', over)),
             thrown(() => web.parseUrl('\\u0101'.repeat(limit + 1))),
             thrown(() => web.parseUrl(prefix + '\\u0101'.repeat(limit / 2))),
             thrown(() => web.setUrl(over, 'hash', '')),
             thrown(() => web.setUrl(prefix, 'pathname', 'a'.repeat(limit + 1))),
             thrown(() => web.setUrl(prefix, 'a'.repeat(limit + 1), '')),
         ];"
    ))?;
    let over = format!("RangeError: input is over the limit of {MAX_URL_BYTES} bytes");
    assert_eq!(
        results,
        json!([
            MAX_URL_BYTES,
            MAX_URL_BYTES,
            MAX_URL_BYTES,
            over,
            over,
            over,
            over,
            over,
            over,
            over
        ])
    );
    Ok(())
}

/// Percent-encoding and IDNA lengthen a URL, so an input under the limit can serialise
/// over it. The result is refused too, so every `href` a helper returns can come back.
#[test]
fn a_url_that_serialises_over_the_limit_throws_a_range_error() -> super::TestResult {
    let results = run(&format!(
        "const limit = {MAX_URL_BYTES};
         const prefix = 'https://a.example/';
         const angles = prefix + '<'.repeat(limit / 2);
         const nearLimit = prefix + 'a'.repeat(limit - prefix.length - 4);
         return [
             angles.length < limit,
             thrown(() => web.parseUrl(angles)),
             thrown(() => web.setUrl(nearLimit, 'hash', 'abcde')),
             thrown(() => web.setUrl(nearLimit, 'search', '  ')),
             web.setUrl(nearLimit, 'hash', 'abc').href.length,
         ];"
    ))?;
    let over = format!("RangeError: input is over the limit of {MAX_URL_BYTES} bytes");
    assert_eq!(results, json!([true, over, over, over, MAX_URL_BYTES]));
    Ok(())
}

#[test]
fn form_strings_parse_as_the_standard_says() -> super::TestResult {
    let pairs =
        run("return web.formParse('a+b=c%20d&%E2%82%AC=%zz&&=&x&%E2%82=1&k=v=w&%2B=%25');")?;
    assert_eq!(
        pairs,
        json!([
            ["a b", "c d"],
            ["€", "%zz"],
            ["", ""],
            ["x", ""],
            ["\u{FFFD}", "1"],
            ["k", "v=w"],
            ["+", "%"],
        ])
    );
    assert_eq!(run("return web.formParse('');")?, json!([]));
    Ok(())
}

#[test]
fn form_pairs_serialise_as_the_standard_says() -> super::TestResult {
    let serialized = run("return [
             web.formSerialize([
                 ['a b', 'c+d'], ['€', '%'], ['*-._', '~!'], ['', ''], ['&=', '\\n'],
             ]),
             web.formSerialize([['\\uD800', '\\uDC00x']]),
             web.formSerialize([]),
         ];")?;
    assert_eq!(
        serialized,
        json!([
            "a+b=c%2Bd&%E2%82%AC=%25&*-._=%7E%21&=&%26%3D=%0A",
            "%EF%BF%BD=%EF%BF%BDx",
            "",
        ])
    );
    Ok(())
}

#[test]
fn form_pairs_round_trip() -> super::TestResult {
    let round_trip = run("const pairs = [
             ['a b', 'c+d'], ['100%', '%zz'], ['€uro', 'ñ😀'], ['', ''], ['&', '='],
             ['line\\nbreak', '\\t'], ['+', '++'],
         ];
         const back = web.formParse(web.formSerialize(pairs));
         return JSON.stringify(back) === JSON.stringify(pairs);")?;
    assert_eq!(round_trip, json!(true));
    Ok(())
}

#[test]
fn form_serialize_refuses_anything_but_string_pairs() -> super::TestResult {
    let errors = run("const sparse = [];
         sparse.length = 1000;
         const huge = [];
         huge.length = 2 ** 32 - 1;
         const getter = [];
         Object.defineProperty(getter, 0, { get() { throw new Error('boom'); } });
         return [
             thrown(() => web.formSerialize('a=b')),
             thrown(() => web.formSerialize({ length: 0 })),
             thrown(() => web.formSerialize(new Proxy([], {}))),
             thrown(() => web.formSerialize([new Proxy(['a', 'b'], {})])),
             thrown(() => web.formSerialize([['a']])),
             thrown(() => web.formSerialize([['a', 'b', 'c']])),
             thrown(() => web.formSerialize([['a', 1]])),
             thrown(() => web.formSerialize([[null, 'b']])),
             thrown(() => web.formSerialize(['ab'])),
             thrown(() => web.formSerialize(sparse)),
             thrown(() => web.formSerialize(huge)),
             thrown(() => web.formSerialize(getter)),
         ];")?;
    let pairs = "TypeError: expected an array of [name, value] string pairs";
    let string = "TypeError: expected a string";
    assert_eq!(
        errors,
        json!([
            pairs,
            pairs,
            pairs,
            pairs,
            pairs,
            pairs,
            string,
            string,
            pairs,
            pairs,
            format!("RangeError: input is over the limit of {MAX_TEXT_BYTES} bytes"),
            "Error: boom",
        ])
    );
    Ok(())
}

#[test]
fn forms_over_the_text_limit_throw_a_range_error() -> super::TestResult {
    let results = run(&format!(
        "const limit = {MAX_TEXT_BYTES};
         return [
             web.formSerialize([['a', 'b'.repeat(limit - 2)]]).length,
             thrown(() => web.formSerialize([['a', 'b'.repeat(limit - 1)]])),
             thrown(() => web.formSerialize([
                 ['a', ' '.repeat(limit / 2)], ['c', ' '.repeat(limit / 2)],
             ])),
             thrown(() => web.formSerialize([['a', '€'.repeat(limit / 4)]])),
             web.formParse('a'.repeat(limit))[0][0].length,
             thrown(() => web.formParse('a'.repeat(limit + 1))),
         ];"
    ))?;
    let over = format!("RangeError: input is over the limit of {MAX_TEXT_BYTES} bytes");
    assert_eq!(
        results,
        json!([MAX_TEXT_BYTES, over, over, over, MAX_TEXT_BYTES, over])
    );
    Ok(())
}

/// The helpers' functions hold only weak references to their keys, so no engine reference
/// cycle runs through native closures; once the session drops the keys, they throw.
#[test]
fn helpers_throw_once_their_session_has_dropped_its_keys() -> super::TestResult {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    let messages = context.with(|ctx| -> rquickjs::Result<String> {
        let crate::web::Helpers { object, keys } = crate::web::install(&ctx)?;
        assert_eq!(std::rc::Rc::strong_count(&keys), 1);
        drop(keys);
        let check: Function = ctx.eval(
            "(web) => ['parseUrl', 'setUrl', 'formParse', 'formSerialize', 'utf8Encode']
                 .map((name) => {
                     try { web[name]('https://a.example/', 'hash', ''); return 'returned'; }
                     catch (error) { return `${error.constructor.name}: ${error.message}`; }
                 })
                 .join(' | ')",
        )?;
        check.call((object,))
    })?;
    let closed = "TypeError: the web helpers are closed";
    assert_eq!(messages, [closed; 5].join(" | "));
    Ok(())
}
