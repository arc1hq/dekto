use super::*;
use std::io::{BufReader, Cursor, Read as _};

/// What every line of `input` asks for, or the text of its problem.
fn read(input: impl AsRef<[u8]>) -> Vec<String> {
    // Every buffer boundary there can be in a line.
    let mut all: Vec<Vec<String>> = [1, 7, 4096, 1 << 20]
        .into_iter()
        .map(|capacity| read_with(BufReader::with_capacity(capacity, Cursor::new(&input))))
        .collect();
    let first = all.swap_remove(0);
    for other in all {
        assert_eq!(other, first);
    }
    first
}

fn read_with(input: impl BufRead) -> Vec<String> {
    let mut requests = Requests::new(input);
    let mut all = Vec::new();
    while let Some(request) = requests.next() {
        all.push(match request {
            Ok(Request::Quit) => "quit".into(),
            Ok(Request::Load(Load {
                session,
                bundle,
                assets,
            })) => {
                let assets = assets.map_or_else(String::new, |path| format!(" {}", path.display()));
                format!("load {} {}{assets}", session.get(), bundle.display())
            }
            Ok(Request::Refresh(Refresh {
                session,
                number,
                script,
            })) => format!(
                "refresh {} {} {}",
                session.get(),
                number.get(),
                script.display()
            ),
            Ok(Request::Notice { session, notice }) => {
                let text = notice.map_or_else(
                    || "none".to_owned(),
                    |notice| format!("{:?}", notice.text()),
                );
                format!("notice {} {text}", session.get())
            }
            Err(problem) => problem.to_string(),
        });
    }
    all
}

#[test]
fn well_formed_lines_are_requests() {
    let input = r#"{"type":"load","session":1,"bundle":"/a b/app.1.js"}
 {"assets":"/assets","bundle":"rel/\u00e9\"😀.js","session":2,"type":"load","other":[{"a":1}]}
{"type":"load","session":9,"bundle":"","assets":null}
{"type":"quit","code":7}
"#;
    assert_eq!(
        read(input),
        [
            "load 1 /a b/app.1.js",
            "load 2 rel/é\"😀.js /assets",
            "load 9 ",
            "quit"
        ]
    );
    assert_eq!(read("{\"type\":\"quit\"}\r\n"), ["quit"]);
}

/// Interrupts once, gives one line, then fails.
struct Failing(u8);

impl std::io::Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0 += 1;
        match self.0 {
            1 => Err(ErrorKind::Interrupted.into()),
            2 => Cursor::new("{\"type\":\"quit\"}\n").read(buffer),
            _ => Err(ErrorKind::ConnectionReset.into()),
        }
    }
}

#[test]
fn an_unfinished_line_and_an_input_that_fails_end_the_requests() {
    assert_eq!(read(""), Vec::<String>::new());
    assert_eq!(read("{\"type\":\"quit\"}"), Vec::<String>::new());

    assert_eq!(read_with(BufReader::new(Failing(0))), ["quit"]);
}

/// Checks that each line is one problem, and that the line after it is read.
fn skipped(lines: &[(&[u8], &str)]) {
    for (line, problem) in lines {
        let mut input = line.to_vec();
        input.extend_from_slice(b"\n{\"type\":\"quit\"}\n");
        let all = read(&input);
        let text = String::from_utf8_lossy(line);
        assert_eq!(all.len(), 2, "{text}: {all:?}");
        assert!(all[0].contains(problem), "{text}: {}", all[0]);
        assert_eq!(all[1], "quit", "{text}");
    }
}

#[test]
fn malformed_lines_are_skipped_one_by_one() {
    let lines: Vec<(&[u8], &str)> = vec![
        (b"", "it is not a JSON object"),
        (b"hello", "it is not a JSON object"),
        (b"null", "it is not a JSON object"),
        // A struct would also be read from its members in order.
        (b"[\"quit\"]", "it is not a JSON object"),
        (
            b"\xef\xbb\xbf{\"type\":\"quit\"}",
            "it is not a JSON object",
        ),
        (b"{\"type\":\"quit\"", "EOF while parsing"),
        (b"{\"type\":\"quit\"}}", "trailing characters"),
        (b"{\"type\":\"quit\",\"type\":\"quit\"}", "duplicate field"),
        (b"{}", "missing field `type`"),
        (b"{\"type\":7}", "invalid type: integer"),
        (b"{\"type\":\"reload\"}", "unknown type \"reload\""),
        (b"{\"type\":\"\xff\"}", "invalid utf-8"),
        (b"\xc3", "incomplete utf-8"),
        (b"{\"type\":\"\\ud800\"}", "unexpected end of hex escape"),
        (b"{\"type\":\"load\"}", "missing field `session`"),
        (
            b"{\"type\":\"load\",\"session\":0,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"load\",\"session\":-1,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"load\",\"session\":1.5,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"load\",\"session\":18446744073709551616,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"load\",\"session\":1}",
            "missing field `bundle`",
        ),
        (
            b"{\"type\":\"load\",\"session\":1,\"bundle\":7}",
            "invalid type: integer",
        ),
        (
            b"{\"type\":\"load\",\"session\":1,\"bundle\":\"a\",\"assets\":7}",
            "invalid type: integer",
        ),
    ];
    skipped(&lines);
}

#[test]
fn malformed_refreshes_are_skipped_one_by_one() {
    skipped(&[
        (
            b"{\"type\":\"refresh\",\"refresh\":1,\"bundle\":\"a\"}",
            "missing field `session`",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"bundle\":\"a\"}",
            "missing field `refresh`",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":1}",
            "missing field `bundle`",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":0,\"refresh\":1,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":0,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":1.5,\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":\"1\",\"bundle\":\"a\"}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":9007199254740992,\"refresh\":1,\"bundle\":\"a\"}",
            "session 9007199254740992 is over 9007199254740991",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":9007199254740992,\"bundle\":\"a\"}",
            "refresh 9007199254740992 is over 9007199254740991",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":1,\"bundle\":7}",
            "invalid type: integer",
        ),
        (
            b"{\"type\":\"refresh\",\"session\":1,\"refresh\":1,\"bundle\":null}",
            "invalid type: null",
        ),
    ]);
}

#[test]
fn deep_nesting_is_refused_without_recursion() {
    for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
        let depth = 8000;
        let deep = format!("{}1{}", open.repeat(depth), close.repeat(depth));
        for line in [
            format!("{{\"type\":{deep}}}"),
            format!("{{\"type\":\"load\",\"session\":{deep},\"bundle\":\"a\"}}"),
        ] {
            assert!(line.len() <= MAX_LINE_BYTES);
            let all = read_with(Cursor::new(format!("{line}\n")));
            assert!(all[0].contains("invalid type"), "{}", all[0]);
        }
        // An unknown member of any shape is ignored.
        let ignored = format!("{{\"x\":{deep},\"type\":\"quit\"}}\n");
        assert_eq!(read_with(Cursor::new(ignored)), ["quit"]);
    }
}

#[test]
fn a_line_of_the_limit_is_read_and_a_longer_one_skipped_to_its_end() {
    let padded = |length: usize| {
        let line = "{\"type\":\"quit\"}";
        format!("{line}{}\n", " ".repeat(length - line.len()))
    };
    assert_eq!(read(padded(MAX_LINE_BYTES)), ["quit"]);
    let over = "it is over 65536 bytes";
    assert_eq!(read(padded(MAX_LINE_BYTES + 1)), [over]);
    let input = format!(
        "{}{}{}\n{{\"type\":\"quit\"}}\n",
        padded(MAX_LINE_BYTES + 1),
        padded(MAX_LINE_BYTES),
        "x".repeat(3 * MAX_LINE_BYTES)
    );
    assert_eq!(read(input), [over, "quit", over, "quit"]);
}

#[test]
fn a_skipped_line_is_not_buffered() {
    let long = std::io::repeat(b'x').take(64 << 20);
    let mut requests = Requests::new(BufReader::new(long.chain(Cursor::new("\n"))));
    assert!(matches!(requests.next(), Some(Err(Problem::Length))));
    assert!(requests.line.capacity() <= 2 * MAX_LINE_BYTES);
    assert!(requests.next().is_none());
}

#[test]
fn sessions_must_grow() {
    let load =
        |session: u64| format!("{{\"type\":\"load\",\"session\":{session},\"bundle\":\"a\"}}\n");
    // A refused or malformed load changes nothing.
    let malformed = "{\"type\":\"load\",\"session\":90,\"bundle\":7}\n";
    let input = [
        load(3),
        load(3),
        load(2),
        malformed.into(),
        load(4),
        load(u64::MAX),
        load(5),
    ]
    .concat();
    let all = read(input);
    assert_eq!(all[0], "load 3 a");
    assert_eq!(all[1], "session 3 is not greater than 3, the last one");
    assert_eq!(all[2], "session 2 is not greater than 3, the last one");
    assert!(all[3].contains("invalid type"));
    assert_eq!(all[4], "load 4 a");
    assert_eq!(all[5], "load 18446744073709551615 a");
    assert!(all[6].contains("not greater"));
}

#[test]
fn a_refresh_names_the_running_session_and_takes_no_part_in_the_order_of_loads() {
    let input = r#"{"type":"load","session":2,"bundle":"a"}
{"type":"refresh","session":2,"refresh":5,"bundle":"/a b/refresh.5.js"}
{"bundle":"b","other":[1],"refresh":5,"session":9007199254740991,"type":"refresh"}
{"type":"refresh","session":1,"refresh":9007199254740991,"bundle":""}
{"type":"load","session":3,"bundle":"c"}
"#;
    assert_eq!(
        read(input),
        [
            "load 2 a",
            "refresh 2 5 /a b/refresh.5.js",
            "refresh 9007199254740991 5 b",
            "refresh 1 9007199254740991 ",
            "load 3 c",
        ]
    );
}

#[test]
fn only_the_start_of_an_unknown_type_is_repeated() {
    let long = "é".repeat(1000);
    assert_eq!(
        read(format!("{{\"type\":\"{long}\"}}\n")),
        [format!("unknown type {:?}", "é".repeat(SHOWN_CHARACTERS))]
    );
}

#[test]
fn a_notice_is_a_session_and_one_drawable_line_or_none() {
    let long = format!(
        "{{\"type\":\"notice\",\"session\":4,\"text\":\"{}\"}}\n",
        "x".repeat(60_000)
    );
    let input = r#"{"type":"notice","session":1,"text":"Build failed: a.ts:1:2: no"}
{"text":"two\nlines\u0007\u202e 日本語","session":2,"type":"notice","other":true}
{"type":"notice","session":3}
{"type":"notice","session":3,"text":null}
{"type":"notice","session":3,"text":" \n"}
"#;
    assert_eq!(
        read(input),
        [
            r#"notice 1 "Build failed: a.ts:1:2: no""#.to_owned(),
            format!("notice 2 {:?}", "two\u{fffd}lines\u{fffd}\u{fffd} 日本語"),
            "notice 3 none".to_owned(),
            "notice 3 none".to_owned(),
            "notice 3 none".to_owned(),
        ]
    );
    let read = read(long);
    assert!(read[0].len() < 600, "{}", read[0].len());
    skipped(&[
        (b"{\"type\":\"notice\"}", "missing field `session`"),
        (
            b"{\"type\":\"notice\",\"session\":0}",
            "expected a nonzero u64",
        ),
        (
            b"{\"type\":\"notice\",\"session\":9007199254740992}",
            "session 9007199254740992 is over 9007199254740991",
        ),
        (
            b"{\"type\":\"notice\",\"session\":1,\"text\":7}",
            "invalid type: integer",
        ),
        (
            b"{\"type\":\"notice\",\"session\":1,\"text\":\"\\ud800\"}",
            "unexpected end of hex escape",
        ),
    ]);
}
