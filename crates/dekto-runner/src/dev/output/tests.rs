use super::*;
use crate::{dev::guard_tests::guarded, tests::stage::WATCHDOG};
use std::sync::mpsc;

/// What a line says, short enough to compare.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    Kept(u64),
    Offered(String),
    Dropped(String),
    Reload,
    Bye,
}

fn kept(session: u64) -> Message {
    Message::Loaded { session }
}

fn offered(text: impl Into<String>) -> Message {
    Message::console(1, "log", text.into())
}

fn said(line: &str) -> Said {
    let line: serde_json::Value = serde_json::from_str(line).unwrap();
    match line["type"].as_str().unwrap() {
        "loaded" => Said::Kept(line["session"].as_u64().unwrap()),
        "console" => Said::Offered(line["text"].as_str().unwrap().into()),
        "diagnostic" => Said::Dropped(line["text"].as_str().unwrap().into()),
        "reload" => Said::Reload,
        "bye" => Said::Bye,
        other => panic!("unexpected {other}"),
    }
}

fn dropped(count: usize) -> Said {
    Said::Dropped(format!(
        "{count} lines were dropped: they came faster than lines are read"
    ))
}

/// [`Lines::finish_within`], guarded.
fn finish(lines: &Lines, last: Option<Message>, patience: Duration) {
    let ending = lines.clone();
    guarded("finishing", move || ending.finish_within(last, patience));
}

/// Everything waiting in `lines`, which end.
fn drain(lines: &Lines) -> Vec<Said> {
    finish(lines, None, Duration::ZERO);
    let writing = lines.clone();
    let output = guarded("writing", move || {
        let mut output = Vec::new();
        writing.write_to(&mut output).unwrap();
        output
    });
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(said)
        .collect()
}

/// Calls `on_write` with each write.
struct Writes<F>(F);

impl<F: FnMut(&[u8]) -> std::io::Result<()>> Write for Writes<F> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        (self.0)(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn lines_are_written_in_order() {
    let lines = Lines::new();
    lines.keep(kept(1));
    lines.offer(offered("a"));
    lines.keep(kept(2));
    lines.offer(offered("b"));
    finish(&lines, Some(Message::Bye { code: 0 }), Duration::ZERO);
    assert_eq!(
        drain(&lines),
        [
            Said::Kept(1),
            Said::Offered("a".into()),
            Said::Kept(2),
            Said::Offered("b".into()),
            Said::Bye
        ]
    );
}

#[test]
fn a_full_queue_drops_offered_lines_and_says_how_many_where_they_would_have_been() {
    let lines = Lines::new();
    for index in 0..MAX_OFFERED_LINES + 3 {
        lines.offer(offered(index.to_string()));
    }
    // Not dropped, however full it is, and after the count.
    lines.keep(kept(7));
    lines.offer(offered("late"));
    let mut expected: Vec<_> = (0..MAX_OFFERED_LINES)
        .map(|index| Said::Offered(index.to_string()))
        .collect();
    expected.extend([dropped(3), Said::Kept(7)]);
    expected.push(Said::Dropped(
        "1 line was dropped: it came faster than lines are read".into(),
    ));
    assert_eq!(drain(&lines), expected);
}

#[test]
fn offered_lines_are_bounded_in_bytes_too() {
    let lines = Lines::new();
    let text = "x".repeat(60_000);
    for _ in 0..100 {
        lines.offer(offered(text.clone()));
    }
    let state = lines.state();
    assert!(state.offered.bytes <= MAX_OFFERED_BYTES);
    assert!(state.offered.bytes > MAX_OFFERED_BYTES - 61_000);
    assert_eq!(state.dropped, 100 - state.offered.lines as u64);
}

#[test]
fn once_lines_are_dropped_half_of_the_room_must_be_free_again() {
    let lines = Lines::new();
    for _ in 0..=MAX_OFFERED_LINES {
        lines.offer(offered(""));
    }
    let mut dropping = 1;
    while lines.state().dropping {
        lines.state().pop().expect("more than half waits");
        lines.offer(offered(""));
        dropping += 1;
    }
    let state = lines.state();
    assert_eq!(dropping, MAX_OFFERED_LINES / 2 + 2);
    // One count for all of them, then the first line taken again.
    assert_eq!(state.dropped, 0);
    assert_eq!(state.kept.lines, 1);
    assert_eq!(state.offered.lines, MAX_OFFERED_LINES / 2);
}

#[test]
fn kept_lines_take_no_room_from_offered_ones() {
    let lines = Lines::new();
    for session in 0..2 * MAX_OFFERED_LINES as u64 {
        lines.keep(kept(session));
    }
    lines.offer(offered("still taken"));
    let all = drain(&lines);
    assert_eq!(all.len(), 2 * MAX_OFFERED_LINES + 1);
    assert_eq!(all.last(), Some(&Said::Offered("still taken".into())));
}

#[test]
fn a_count_is_written_even_if_no_line_follows() {
    let lines = Lines::new();
    for _ in 0..MAX_OFFERED_LINES + 2 {
        lines.offer(offered(""));
    }
    let (sender, texts) = mpsc::channel();
    let writing = lines.clone();
    let writer = std::thread::spawn(move || {
        writing.write_to(Writes(|bytes: &[u8]| {
            let _ = sender.send(String::from_utf8(bytes.to_vec()).unwrap());
            Ok(())
        }))
    });
    loop {
        let text = texts.recv_timeout(WATCHDOG).expect("the count is written");
        if text.lines().map(said).any(|said| said == dropped(2)) {
            break;
        }
    }
    finish(&lines, None, PATIENCE);
    guarded("the writer", move || writer.join().unwrap().unwrap());
}

#[test]
fn a_write_takes_a_bounded_part_of_the_queue() {
    let lines = Lines::new();
    let text = "x".repeat(1000);
    for _ in 0..1000 {
        lines.offer(offered(text.clone()));
    }
    finish(&lines, None, Duration::ZERO);
    let mut sizes = Vec::new();
    lines
        .write_to(Writes(|bytes: &[u8]| {
            sizes.push(bytes.len());
            Ok(())
        }))
        .unwrap();
    assert!(sizes.len() >= 1000 * 1000 / BATCH_BYTES, "{}", sizes.len());
    assert!(
        sizes.iter().all(|size| *size < 2 * BATCH_BYTES),
        "{sizes:?}"
    );
}

#[test]
fn room_comes_back_as_kept_lines_are_written() {
    let lines = Lines::new();
    assert!(lines.wait_for_room());
    let stack = "x".repeat(60_000);
    for _ in 0..60 {
        lines.keep(Message::exception(
            1,
            None,
            String::new(),
            stack.clone(),
            false,
        ));
    }
    assert!(!lines.state().has_room());
    let (roomy, room) = mpsc::channel();
    let loading = lines.clone();
    let load = std::thread::spawn(move || {
        let open = loading.wait_for_room();
        let _ = roomy.send(());
        open
    });
    let writing = lines.clone();
    let writer = std::thread::spawn(move || {
        let mut unwritten = 60;
        writing.write_to(Writes(|bytes: &[u8]| {
            unwritten -= bytes.split(|byte| *byte == b'\n').count() - 1;
            if unwritten * 60_000 > 2 * MAX_BACKLOG_BYTES {
                assert!(
                    room.try_recv().is_err(),
                    "a load went ahead of {unwritten} lines"
                );
            }
            Ok(())
        }))
    });
    assert!(guarded("the load's wait", move || load.join().unwrap()));
    finish(&lines, None, PATIENCE);
    guarded("the writer", move || writer.join().unwrap().unwrap());
    assert!(!lines.wait_for_room());
}

/// Runs `act` on another thread and waits as a load does until it `happened`. The queue is
/// locked until this thread waits, so `act` cannot come first and must wake it.
fn woken_by(
    lines: &Lines,
    act: impl FnOnce(&Lines) + Send + 'static,
    happened: fn(&State) -> bool,
) -> std::thread::JoinHandle<()> {
    let mut state = lines.state();
    let acting = lines.clone();
    let actor = std::thread::spawn(move || act(&acting));
    while !happened(&state) {
        let (next, waited) = lines.0.drained.wait_timeout(state, WATCHDOG).unwrap();
        assert!(!waited.timed_out(), "nothing woke it");
        state = next;
    }
    actor
}

#[test]
fn a_load_that_waits_is_woken_by_a_write_and_by_the_end() {
    let lines = Lines::new();
    let end = woken_by(
        &lines,
        |lines| lines.finish_within(None, Duration::ZERO),
        |state| state.stage == Stage::Ending,
    );
    guarded("finishing", move || end.join().unwrap());

    let lines = Lines::new();
    lines.keep(kept(1));
    // Goes on until the queue ends, which only the write can wake the wait before.
    let writer = woken_by(
        &lines,
        |lines| lines.write_to(std::io::sink()).unwrap(),
        |state| state.written == 1,
    );
    finish(&lines, None, PATIENCE);
    guarded("the writer", move || writer.join().unwrap());
}

#[test]
fn offered_lines_leave_room_for_loads() {
    let lines = Lines::new();
    for _ in 0..MAX_OFFERED_LINES {
        lines.offer(offered("x".repeat(1000)));
    }
    assert!(lines.state().offered.bytes > MAX_BACKLOG_BYTES);
    assert!(guarded("waiting for room", move || lines.wait_for_room()));
}

#[test]
fn one_reload_waits_at_a_time_however_often_the_person_asks() {
    let lines = Lines::new();
    lines.keep(kept(1));
    for _ in 0..1000 {
        lines.reload();
    }
    lines.keep(kept(2));
    lines.reload();
    assert_eq!(lines.state().queue.len(), 3);
    // Once it is with the writer the next one is asked for again.
    let written = lines.state().batch().expect("three messages");
    assert_eq!(
        written,
        [kept(1), Message::Reload, kept(2)],
        "in the order they came"
    );
    lines.reload();
    lines.reload();
    assert_eq!(drain(&lines), [Said::Reload]);
    // Nothing is queued after the end.
    lines.reload();
    assert!(lines.state().queue.is_empty());
}

#[test]
fn a_reload_is_not_dropped_when_offered_lines_are() {
    let lines = Lines::new();
    for _ in 0..=MAX_OFFERED_LINES {
        lines.offer(offered("x"));
    }
    lines.reload();
    let said = drain(&lines);
    assert_eq!(said.len(), MAX_OFFERED_LINES + 2);
    assert_eq!(said.last(), Some(&Said::Reload));
}

#[test]
fn a_writer_that_fails_ends_the_queue() {
    let lines = Lines::new();
    lines.keep(kept(1));
    let error = lines
        .write_to(Writes(
            |_: &[u8]| Err(std::io::ErrorKind::BrokenPipe.into()),
        ))
        .expect_err("nobody reads");
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    lines.keep(kept(2));
    lines.offer(offered(""));
    assert!(lines.state().queue.is_empty());
    assert!(!lines.wait_for_room());
    // Nothing to wait for.
    finish(&lines, Some(Message::Bye { code: 0 }), WATCHDOG);
    assert!(lines.state().queue.is_empty());
}

#[test]
fn a_writer_s_panic_ends_the_queue() {
    let lines = Lines::new();
    lines.keep(kept(1));
    let writing = lines.clone();
    let writer = std::thread::spawn(move || {
        let _ = writing.write_to(Writes(|_: &[u8]| panic!("the writer fails")));
    });
    assert!(writer.join().is_err());
    finish(&lines, None, WATCHDOG);
    assert!(!lines.wait_for_room());
}

#[test]
fn finishing_waits_for_the_last_line_and_takes_none_after_it() {
    let lines = Lines::new();
    lines.keep(kept(1));
    let output = Arc::new(Mutex::new(Vec::new()));
    let (writing, written) = (lines.clone(), output.clone());
    let writer = std::thread::spawn(move || {
        writing.write_to(Writes(|bytes: &[u8]| {
            written.lock().unwrap().extend_from_slice(bytes);
            Ok(())
        }))
    });
    finish(&lines, Some(Message::Bye { code: 0 }), WATCHDOG);
    let text = String::from_utf8(output.lock().unwrap().clone()).unwrap();
    let all: Vec<_> = text.lines().map(said).collect();
    assert_eq!(all, [Said::Kept(1), Said::Bye]);
    lines.keep(kept(2));
    lines.offer(offered("late"));
    finish(&lines, Some(Message::Bye { code: 1 }), WATCHDOG);
    guarded("the writer", move || writer.join().unwrap().unwrap());
    assert_eq!(output.lock().unwrap().len(), text.len());
}

#[test]
fn nothing_comes_after_the_last_line_not_even_a_count() {
    let lines = Lines::new();
    for _ in 0..MAX_OFFERED_LINES + 2 {
        lines.offer(offered(""));
    }
    // Nothing writes yet, so the queue is ending and not ended.
    finish(&lines, Some(Message::Bye { code: 0 }), Duration::ZERO);
    assert_eq!(lines.state().stage, Stage::Ending);
    lines.keep(kept(1));
    lines.offer(offered("late"));
    let all = drain(&lines);
    assert_eq!(all[MAX_OFFERED_LINES..], [dropped(2), Said::Bye]);
}

#[test]
fn finishing_gives_up_on_a_reader_that_reads_nothing() {
    let lines = Lines::new();
    lines.keep(kept(1));
    let (release, blocked) = mpsc::channel::<()>();
    let (entered, entry) = mpsc::channel();
    let writing = lines.clone();
    let writer = std::thread::spawn(move || {
        writing.write_to(Writes(|_: &[u8]| {
            let _ = entered.send(());
            let _ = blocked.recv();
            Ok(())
        }))
    });
    entry.recv_timeout(WATCHDOG).expect("a write starts");
    finish(&lines, Some(Message::Bye { code: 0 }), Duration::ZERO);
    assert_eq!(lines.state().stage, Stage::Ending);
    drop(release);
    guarded("the writer", move || writer.join().unwrap().unwrap());
}
