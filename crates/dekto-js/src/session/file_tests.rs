//! `__dekto.files` admission, decoding and settlement against a real engine, without a JS
//! thread.
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use super::dialog_tests::{POISON, thrown_code};
use super::file_calls::{FileKeys, bytes};
use super::*;
use crate::files::{CallId, Completion, FileBusy, FileError, FileHost, FileReply, ReplyLane};
use dekto_core::files::{
    EntryKind, FileHandle, FileOperation, FileRequest, FileResult, MAX_FILE_CALLS,
    MAX_FILE_READ_BYTES, MAX_FILE_WRITE_BYTES, MAX_LIST_ENTRIES, PickedFile,
};
use dekto_core::{HostApiError, HostApiReplyError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A host that keeps every call it takes, or hands each back `busy` while `refuse` is set.
#[derive(Default)]
struct Recording {
    taken: Mutex<Vec<(FileRequest, FileReply)>>,
    refuse: AtomicBool,
}

impl FileHost for Recording {
    fn submit(&self, request: FileRequest, reply: FileReply) -> Result<(), FileBusy> {
        if self.refuse.load(Ordering::SeqCst) {
            return Err(FileBusy(reply));
        }
        self.taken.lock().unwrap().push((request, reply));
        Ok(())
    }
}

impl Recording {
    fn take(&self) -> Vec<(FileRequest, FileReply)> {
        std::mem::take(&mut *self.taken.lock().unwrap())
    }
}

/// What a test session calls the member with.
struct Fixture<'a, 'js> {
    ctx: &'a Ctx<'js>,
    state: &'a Session,
    keys: &'a ServiceKeys,
    file_keys: &'a FileKeys,
    host: Arc<dyn FileHost>,
    recording: Arc<Recording>,
    lane: Arc<ReplyLane>,
}

impl Fixture<'_, '_> {
    /// Calls the member with `source` and returns the code it threw, or `None` when it
    /// admitted the call; what the host took stays in `recording`.
    fn call(&self, source: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
        self.call_with(source, Some(&self.host))
    }

    fn call_with(
        &self,
        source: &str,
        host: Option<&Arc<dyn FileHost>>,
    ) -> Result<Option<String>, Box<dyn std::error::Error>> {
        let request = self.ctx.eval::<Value, _>(source)?;
        match self
            .state
            .files(self.ctx, request, host, self.keys, self.file_keys)
        {
            Ok(promise) => {
                self.ctx.globals().set("last", promise)?;
                Ok(None)
            }
            Err(_) => Ok(Some(
                thrown_code(self.ctx).ok_or("no code on the exception")?,
            )),
        }
    }

    /// The one request the host took for an admitted call.
    fn taken(&self, source: &str) -> Result<FileRequest, Box<dyn std::error::Error>> {
        assert_eq!(self.call(source)?, None, "{source}");
        let mut taken = self.recording.take();
        assert_eq!(taken.len(), 1, "{source}");
        let (request, reply) = taken.remove(0);
        drop(reply);
        // The dropped reply's completion settles the call so the next one is admitted.
        let completion = self.lane.take().ok_or("no completion")?;
        self.state.complete_file(self.ctx, completion)?;
        Ok(request)
    }

    /// Calls the member with each source, expecting its code, nothing taken, and the
    /// session still running with no call in flight.
    fn refuses(&self, cases: &[(&str, &str)]) -> TestResult {
        for (source, expected) in cases {
            assert_eq!(self.call(source)?.as_deref(), Some(*expected), "{source}");
            assert!(self.recording.take().is_empty(), "{source}");
            assert!(
                matches!(*self.state.phase.borrow(), Phase::Running),
                "{source}"
            );
            assert!(!self.state.stopped(), "{source}");
            assert_eq!(self.state.file_resolvers.len(), 0, "{source}");
        }
        Ok(())
    }
}

/// Runs `test` with a running session whose file completions arrive in the fixture's
/// lane.
fn with_session(test: impl FnOnce(&Fixture<'_, '_>) -> TestResult) -> TestResult {
    let runtime = super::super::Runtime::new()?;
    let limits = super::super::Limits::default();
    runtime.set_memory_limit(limits.memory_bytes);
    let context = super::super::Context::full(&runtime)?;
    let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = super::super::ReserveGuard(&reserve);
    context.with(|ctx| -> TestResult {
        let lane = Arc::new(ReplyLane::default());
        let state = Session::new(
            limits.memory_bytes,
            Arc::default(),
            reserve.clone(),
            Arc::default(),
        )
        .with_files(lane.clone());
        *state.phase.borrow_mut() = Phase::Running;
        let recording = Arc::new(Recording::default());
        let keys = ServiceKeys::new(&ctx)?;
        let file_keys = FileKeys::new(&ctx)?;
        let fixture = Fixture {
            ctx: &ctx,
            state: &state,
            keys: &keys,
            file_keys: &file_keys,
            host: recording.clone(),
            recording,
            lane,
        };
        let result = test(&fixture);
        drop(fixture.recording.take());
        state.clear_services();
        ctx.globals().remove("last")?;
        result
    })
}

fn handle(number: u32) -> FileHandle {
    FileHandle::new(number).unwrap()
}

#[test]
fn admission_refuses_before_any_member_is_read() -> TestResult {
    with_session(|fixture| {
        let state = fixture.state;
        let cases: [(Phase, &str); 4] = [
            (Phase::Awaiting, "not_ready"),
            (Phase::Decoding, "reentrant"),
            (Phase::Acknowledging, "reentrant"),
            (
                Phase::Stopped {
                    reason: StopReason::Shutdown,
                    fatal: None,
                },
                "stopped",
            ),
        ];
        for (phase, expected) in cases {
            *state.phase.borrow_mut() = phase;
            assert_eq!(fixture.call(POISON)?.as_deref(), Some(expected));
        }
        *state.phase.borrow_mut() = Phase::Running;
        state.interrupt.store(true, Ordering::Release);
        assert_eq!(fixture.call(POISON)?.as_deref(), Some("stopped"));
        state.interrupt.store(false, Ordering::Release);
        assert_eq!(
            fixture.call_with(POISON, None)?.as_deref(),
            Some("unavailable")
        );
        state.next_file.set(None);
        assert_eq!(fixture.call(POISON)?.as_deref(), Some("token_exhausted"));
        assert!(fixture.recording.take().is_empty());
        Ok(())
    })
}

#[test]
fn a_call_past_the_bound_is_busy_until_js_takes_a_reply() -> TestResult {
    with_session(|fixture| {
        let read = "({op:'read',handle:1,text:true})";
        for _ in 0..MAX_FILE_CALLS {
            assert_eq!(fixture.call(read)?, None);
        }
        assert_eq!(fixture.call(POISON)?.as_deref(), Some("busy"));
        let mut taken = fixture.recording.take();
        let (_, first) = taken.remove(0);
        // A completion waiting for JS still holds its slot.
        assert_eq!(first.complete(Ok(FileResult::Text("a".into()))), Ok(()));
        assert_eq!(fixture.call(POISON)?.as_deref(), Some("busy"));
        let completion = fixture.lane.take().ok_or("no completion")?;
        assert_eq!(completion.id, CallId::FIRST);
        fixture.state.complete_file(fixture.ctx, completion)?;
        assert_eq!(fixture.call(read)?, None);
        drop(taken);
        Ok(())
    })
}

#[test]
fn a_host_that_refuses_makes_the_call_busy_and_holds_nothing() -> TestResult {
    with_session(|fixture| {
        fixture.recording.refuse.store(true, Ordering::SeqCst);
        fixture.refuses(&[("({op:'read',handle:1,text:false})", "busy")])?;
        // The refused reply was disarmed: nothing reaches the lane.
        assert!(!fixture.lane.ready());
        fixture.recording.refuse.store(false, Ordering::SeqCst);
        assert_eq!(fixture.call("({op:'read',handle:1,text:false})")?, None);
        Ok(())
    })
}

#[test]
fn each_request_decodes_exactly() -> TestResult {
    with_session(|fixture| {
        let cases = [
            (
                "({op:'read',handle:1,text:true})",
                FileRequest {
                    handle: handle(1),
                    operation: FileOperation::ReadText,
                },
            ),
            (
                "({text:false,handle:4294967295,op:'read'})",
                FileRequest {
                    handle: handle(u32::MAX),
                    operation: FileOperation::ReadBytes,
                },
            ),
            (
                "({op:'write',handle:2,text:'h\\u00e9\\u{1f600}'})",
                FileRequest {
                    handle: handle(2),
                    operation: FileOperation::WriteText("h\u{e9}\u{1f600}".into()),
                },
            ),
            (
                "({op:'write',handle:3,text:''})",
                FileRequest {
                    handle: handle(3),
                    operation: FileOperation::WriteText(String::new()),
                },
            ),
            (
                // A view of part of a buffer: only the viewed bytes.
                "({op:'write',handle:3,bytes:new Uint8Array([9,1,2,3,9]).subarray(1,4)})",
                FileRequest {
                    handle: handle(3),
                    operation: FileOperation::WriteBytes(vec![1, 2, 3]),
                },
            ),
            (
                // A non-enumerable own key with a known name is part of the key set.
                "Object.defineProperty({op:'read',handle:1},'text',{value:true})",
                FileRequest {
                    handle: handle(1),
                    operation: FileOperation::ReadText,
                },
            ),
            (
                "({op:'list',handle:5})",
                FileRequest {
                    handle: handle(5),
                    operation: FileOperation::List,
                },
            ),
            (
                "({handle:4294967295,op:'list'})",
                FileRequest {
                    handle: handle(u32::MAX),
                    operation: FileOperation::List,
                },
            ),
        ];
        for (source, expected) in cases {
            assert_eq!(fixture.taken(source)?, expected, "{source}");
        }
        Ok(())
    })
}

#[test]
fn written_bytes_are_copied_once_when_the_call_is_made() -> TestResult {
    with_session(|fixture| {
        assert_eq!(
            fixture.call(
                "globalThis.view = new Uint8Array([1,2,3]); ({op:'write',handle:1,bytes:view})"
            )?,
            None
        );
        fixture.ctx.eval::<(), _>("view[0] = 7;")?;
        let (request, _reply) = fixture.recording.take().remove(0);
        assert_eq!(request.operation, FileOperation::WriteBytes(vec![1, 2, 3]));
        fixture.ctx.globals().remove("view")?;
        Ok(())
    })
}

#[test]
fn malformed_requests_are_invalid_and_no_trap_runs() -> TestResult {
    with_session(|fixture| {
        fixture.refuses(&[
            (POISON, "invalid_argument"),
            ("undefined", "invalid_argument"),
            ("'read'", "invalid_argument"),
            ("[]", "invalid_argument"),
            ("(() => {})", "invalid_argument"),
            ("({})", "invalid_argument"),
            ("({op:'read',handle:1})", "invalid_argument"),
            ("({op:'read',text:true})", "invalid_argument"),
            ("({handle:1,text:true})", "invalid_argument"),
            (
                "({op:'read',handle:1,text:true,extra:1})",
                "invalid_argument",
            ),
            (
                "({op:'read',handle:1,text:true,[Symbol()]:1})",
                "invalid_argument",
            ),
            (
                "({op:'write',handle:1,text:'a',bytes:new Uint8Array(1)})",
                "invalid_argument",
            ),
            (
                "({op:'read',handle:1,bytes:new Uint8Array(1)})",
                "invalid_argument",
            ),
            ("({op:'read',handle:1,text:undefined})", "invalid_argument"),
            ("({op:'read',handle:1,text:1})", "invalid_argument"),
            ("({op:'read',handle:1,text:'true'})", "invalid_argument"),
            ("({op:'write',handle:1,text:1})", "invalid_argument"),
            (
                "({op:'write',handle:1,text:new String('a')})",
                "invalid_argument",
            ),
            ("({op:'write',handle:1,text:'\\ud800'})", "invalid_argument"),
            (
                "({op:'write',handle:1,bytes:new ArrayBuffer(1)})",
                "invalid_argument",
            ),
            (
                "({op:'write',handle:1,bytes:new Uint8ClampedArray(1)})",
                "invalid_argument",
            ),
            (
                "({op:'write',handle:1,bytes:new Int8Array(1)})",
                "invalid_argument",
            ),
            ("({op:'write',handle:1,bytes:[1]})", "invalid_argument"),
            (
                "({op:'write',handle:1,bytes:new Proxy(new Uint8Array(1),{get(){throw 'BAD'}})})",
                "invalid_argument",
            ),
            ("({op:'list',handle:1,text:true})", "invalid_argument"),
            ("({op:'list',handle:1,text:false})", "invalid_argument"),
            (
                "({op:'list',handle:1,bytes:new Uint8Array(1)})",
                "invalid_argument",
            ),
            ("({op:'list'})", "invalid_argument"),
            ("({handle:1})", "invalid_argument"),
            ("({op:'write',handle:1})", "invalid_argument"),
            // A bare request's op takes no other member, not even one it inherits.
            (
                "({__proto__:{bytes:new Uint8Array(1)},op:'write',handle:1})",
                "invalid_argument",
            ),
            (
                "({__proto__:{text:true},op:'read',handle:1})",
                "invalid_argument",
            ),
            ("({op:'LIST',handle:1})", "invalid_argument"),
            ("({op:'lists',handle:1})", "invalid_argument"),
            ("({op:'list',handle:0})", "invalid_argument"),
            ("({op:'list',handle:'1'})", "invalid_argument"),
            ("({op:'READ',handle:1,text:true})", "invalid_argument"),
            ("({op:'reading',handle:1,text:true})", "invalid_argument"),
            ("({op:1,handle:1,text:true})", "invalid_argument"),
            ("({op:'read',handle:0,text:true})", "invalid_argument"),
            ("({op:'read',handle:-1,text:true})", "invalid_argument"),
            ("({op:'read',handle:1.5,text:true})", "invalid_argument"),
            (
                "({op:'read',handle:4294967296,text:true})",
                "invalid_argument",
            ),
            ("({op:'read',handle:NaN,text:true})", "invalid_argument"),
            (
                "({op:'read',handle:Infinity,text:true})",
                "invalid_argument",
            ),
            ("({op:'read',handle:'1',text:true})", "invalid_argument"),
            ("({op:'read',handle:1n,text:true})", "invalid_argument"),
            (
                "({op:'read',get handle(){throw new Error('private')},text:true})",
                "invalid_argument",
            ),
        ])
    })
}

#[test]
fn a_write_is_refused_past_its_cap_before_it_is_copied() -> TestResult {
    with_session(|fixture| {
        let cap = MAX_FILE_WRITE_BYTES;
        fixture.refuses(&[
            (
                &format!("({{op:'write',handle:1,text:'a'.repeat({})}})", cap + 1),
                "too_large",
            ),
            // Fewer code units than the cap, more UTF-8 bytes.
            (
                &format!(
                    "({{op:'write',handle:1,text:'\\u00e9'.repeat({})}})",
                    cap / 2 + 1
                ),
                "too_large",
            ),
            (
                &format!(
                    "({{op:'write',handle:1,bytes:new Uint8Array({})}})",
                    cap + 1
                ),
                "too_large",
            ),
        ])?;
        let text = fixture.taken(&format!("({{op:'write',handle:1,text:'a'.repeat({cap})}})"))?;
        assert!(matches!(text.operation, FileOperation::WriteText(text) if text.len() == cap));
        let written = fixture.taken(&format!(
            "({{op:'write',handle:1,bytes:new Uint8Array({cap})}})"
        ))?;
        assert!(
            matches!(written.operation, FileOperation::WriteBytes(bytes) if bytes.len() == cap)
        );
        // The decoder's own cap, before any copy: request validation would refuse the copied
        // bytes too, so only this shows nothing over the cap is copied.
        let over = fixture
            .ctx
            .eval::<Value, _>(format!("new Uint8Array({})", cap + 1))?;
        assert_eq!(
            bytes(&over, fixture.file_keys).map(|copied| copied.len()),
            Err(HostApiError::TooLarge)
        );
        Ok(())
    })
}

#[test]
fn getters_run_once_in_order_and_cannot_reenter() -> TestResult {
    with_session(|fixture| {
        fixture
            .ctx
            .globals()
            .set("files", fixture.ctx.eval::<Value, _>("[]")?)?;
        let source = "({
            get op(){ files.push('op'); return 'write'; },
            get handle(){ files.push('handle'); return 5; },
            get text(){ files.push('text'); return 'x'; },
        })";
        assert_eq!(
            fixture.taken(source)?,
            FileRequest {
                handle: handle(5),
                operation: FileOperation::WriteText("x".into()),
            }
        );
        let order: Vec<String> = fixture.ctx.eval("files")?;
        assert_eq!(order, ["op", "handle", "text"]);
        fixture.ctx.globals().remove("files")?;
        // While a request decodes, the session refuses a call from a getter.
        *fixture.state.phase.borrow_mut() = Phase::Decoding;
        assert_eq!(fixture.call(POISON)?.as_deref(), Some("reentrant"));
        *fixture.state.phase.borrow_mut() = Phase::Running;
        Ok(())
    })
}

/// Settles the one call in flight with `result` and returns `last`'s settled value.
fn settled(
    fixture: &Fixture<'_, '_>,
    source: &str,
    result: Result<FileResult, FileError>,
) -> Result<String, Box<dyn std::error::Error>> {
    assert_eq!(fixture.call(source)?, None);
    fixture.ctx.eval::<(), _>(
        "globalThis.seen = undefined;
         last.then((value) => { seen = value instanceof Uint8Array
             ? 'bytes ' + Array.from(value).join() + ' ' + (value.buffer.byteLength)
             : typeof value + ' ' + value; },
           (error) => { seen = 'error ' + error.code + ' ' + error.message
             + ' ' + Object.keys(error).join(); });",
    )?;
    let (_, reply) = fixture.recording.take().remove(0);
    reply.complete(result)?;
    fixture
        .state
        .complete_file(fixture.ctx, fixture.lane.take().ok_or("no completion")?)?;
    // Resolvers are released before the Promise settles.
    assert_eq!(fixture.state.file_resolvers.len(), 0);
    while fixture.ctx.execute_pending_job() {}
    Ok(fixture.ctx.eval("seen")?)
}

#[test]
fn results_settle_as_their_values() -> TestResult {
    with_session(|fixture| {
        let text = "({op:'read',handle:1,text:true})";
        let bytes = "({op:'read',handle:1,text:false})";
        let write = "({op:'write',handle:1,text:'a'})";
        assert_eq!(
            settled(fixture, text, Ok(FileResult::Text("h\u{e9}".into())))?,
            "string h\u{e9}"
        );
        assert_eq!(
            settled(fixture, bytes, Ok(FileResult::Bytes(vec![1, 2, 255])))?,
            "bytes 1,2,255 3"
        );
        assert_eq!(
            settled(fixture, write, Ok(FileResult::Written))?,
            "undefined undefined"
        );
        assert_eq!(
            settled(fixture, text, Err(HostApiError::NotFound.into()))?,
            "error not_found host API: not_found message,code"
        );
        assert_eq!(
            settled(
                fixture,
                bytes,
                Err(FileError::Io(std::io::ErrorKind::PermissionDenied))
            )?,
            "error io_failed host API: io_failed (permission denied) message,code"
        );
        Ok(())
    })
}

/// A listing of one file and one folder, of `total` entries.
fn listing(total: u32) -> FileResult {
    FileResult::Listing {
        entries: vec![
            PickedFile {
                handle: handle(7),
                name: "a.txt".into(),
                kind: EntryKind::File,
                path: None,
            },
            PickedFile {
                handle: handle(8),
                name: "sub".into(),
                kind: EntryKind::Directory,
                path: Some("/picked/sub".into()),
            },
        ],
        total,
    }
}

#[test]
fn a_listing_settles_as_its_entries_and_total_in_own_data() -> TestResult {
    with_session(|fixture| {
        assert_eq!(fixture.call("({op:'list',handle:3})")?, None);
        fixture.ctx.eval::<(), _>(
            "globalThis.seen = undefined;
             last.then((value) => {
               const own = (object) => Object.getOwnPropertyNames(object).every((key) => {
                 const field = Object.getOwnPropertyDescriptor(object, key);
                 return 'value' in field && field.enumerable;
               });
               seen = JSON.stringify(value) + ' ' + Array.isArray(value.entries) + ' '
                 + [value, ...value.entries].every(own);
             });",
        )?;
        let (_, reply) = fixture.recording.take().remove(0);
        reply.complete(Ok(listing(3)))?;
        fixture
            .state
            .complete_file(fixture.ctx, fixture.lane.take().ok_or("no completion")?)?;
        while fixture.ctx.execute_pending_job() {}
        assert_eq!(
            fixture.ctx.eval::<String, _>("seen")?,
            r#"{"entries":[{"handle":7,"name":"a.txt","kind":"file","path":null},{"handle":8,"name":"sub","kind":"directory","path":"/picked/sub"}],"total":3} true true"#
        );
        Ok(())
    })
}

#[test]
fn a_reply_that_breaks_its_contract_rejects_io_failed() -> TestResult {
    with_session(|fixture| {
        let text = "({op:'read',handle:1,text:true})";
        let write = "({op:'write',handle:1,bytes:new Uint8Array(1)})";
        let list = "({op:'list',handle:1})";
        let past_cap = FileResult::Listing {
            entries: vec![
                PickedFile {
                    handle: handle(1),
                    name: "a".into(),
                    kind: EntryKind::File,
                    path: None,
                };
                MAX_LIST_ENTRIES + 1
            ],
            total: u32::MAX,
        };
        for (source, result, refusal) in [
            (list, FileResult::Written, HostApiReplyError::Kind),
            (text, listing(2), HostApiReplyError::Kind),
            // A total that counts fewer entries than the listing holds.
            (list, listing(1), HostApiReplyError::TooLarge),
            (list, past_cap, HostApiReplyError::TooLarge),
            (text, FileResult::Bytes(vec![1]), HostApiReplyError::Kind),
            (text, FileResult::Written, HostApiReplyError::Kind),
            (
                write,
                FileResult::Text(String::new()),
                HostApiReplyError::Kind,
            ),
            (
                text,
                FileResult::Text("a".repeat(MAX_FILE_READ_BYTES + 1)),
                HostApiReplyError::TooLarge,
            ),
        ] {
            assert_eq!(fixture.call(source)?, None);
            let (_, reply) = fixture.recording.take().remove(0);
            assert_eq!(reply.complete(Ok(result)), Err(refusal));
            let completion = fixture.lane.take().ok_or("no completion")?;
            assert_eq!(
                completion.outcome,
                Err(FileError::Host(HostApiError::IoFailed))
            );
            fixture.state.complete_file(fixture.ctx, completion)?;
        }
        Ok(())
    })
}

#[test]
fn every_stop_path_clears_the_resolvers_and_closes_the_lane() -> TestResult {
    for stop in 0..3 {
        with_session(|fixture| {
            let read = "({op:'read',handle:1,text:true})";
            assert_eq!(fixture.call(read)?, None);
            assert_eq!(fixture.call(read)?, None);
            let mut taken = fixture.recording.take();
            let (_, late) = taken.pop().ok_or("nothing taken")?;
            let (_, early) = taken.pop().ok_or("nothing taken")?;
            assert_eq!(early.complete(Ok(FileResult::Text(String::new()))), Ok(()));
            let state = fixture.state;
            match stop {
                0 => state.stop(
                    StopReason::Decode {
                        message: "test".into(),
                    },
                    encode::Fatal::Decode("test".into()),
                ),
                1 => assert!(state.exhaust()),
                _ => state.clear_services(),
            }
            assert_eq!(state.file_resolvers.len(), 0);
            assert!(fixture.lane.take().is_none());
            // A later completion has nowhere to go.
            assert_eq!(late.complete(Ok(FileResult::Text(String::new()))), Ok(()));
            assert!(!fixture.lane.ready());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn a_dropped_reply_completes_io_failed() {
    let lane = Arc::new(ReplyLane::default());
    drop(FileReply::new(
        lane.clone(),
        CallId::FIRST,
        &FileOperation::ReadText,
    ));
    let Some(Completion { id, outcome }) = lane.take() else {
        panic!("a dropped reply queues its completion");
    };
    assert_eq!(id, CallId::FIRST);
    assert_eq!(outcome, Err(FileError::Host(HostApiError::IoFailed)));
}
