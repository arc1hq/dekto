//! Host interface 9: `__dekto.files` end to end on a spawned JS thread: the calls native
//! receives, settlement in later turns, the in-flight bound, and completions from other
//! threads.
use super::*;
use crate::{FileBusy, FileError, FileHost, FileReply, NativeFiles};
use dekto_core::HostApiError;
use dekto_core::files::{
    EntryKind, FileHandle, FileOperation, FileRequest, FileResult, MAX_FILE_CALLS,
    MAX_FILE_WRITE_BYTES, PickedFile,
};

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

/// A host that keeps every call until the test completes it.
#[derive(Default)]
struct Keeping(Mutex<Vec<(FileRequest, FileReply)>>);

impl FileHost for Keeping {
    fn submit(&self, request: FileRequest, reply: FileReply) -> Result<(), FileBusy> {
        self.0.lock().unwrap().push((request, reply));
        Ok(())
    }
}

impl Keeping {
    fn take(&self) -> Vec<(FileRequest, FileReply)> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// A host that answers every call at once, on the JS thread: a text read with "text", a
/// byte read with the bytes 1, 2, 3, a write as written, and a listing whose one entry, a
/// folder, is the first of two.
struct Immediate;

impl FileHost for Immediate {
    fn submit(&self, request: FileRequest, reply: FileReply) -> Result<(), FileBusy> {
        let result = match request.operation {
            FileOperation::ReadText => FileResult::Text("text".into()),
            FileOperation::ReadBytes => FileResult::Bytes(vec![1, 2, 3]),
            FileOperation::WriteText(_) | FileOperation::WriteBytes(_) => FileResult::Written,
            FileOperation::List => FileResult::Listing {
                entries: vec![PickedFile {
                    handle: FileHandle::new(9).unwrap(),
                    name: "sub".into(),
                    kind: EntryKind::Directory,
                    path: None,
                }],
                total: 2,
            },
        };
        assert_eq!(reply.complete(Ok(result)), Ok(()));
        Ok(())
    }
}

fn with_files(source: &str, host: Arc<dyn FileHost>) -> Options {
    Options {
        files: NativeFiles::new(host),
        ..options(&format!("{ACK}{source}"))
    }
}

#[test]
fn results_settle_in_later_turns_and_a_reaction_can_call_again() {
    let mut running = Running::start(with_files(
        r#"
        const files = (request) => __dekto.files(request);
        files({op:"read",handle:1,text:true}).then((text)=>{
          console.log("text", text);
          return files({op:"read",handle:1,text:false});
        }).then((bytes)=>{
          console.log("bytes", bytes instanceof Uint8Array, Array.from(bytes).join());
          return files({op:"write",handle:2,bytes});
        }).then((written)=>{
          console.log("written", written);
          return files({op:"write",handle:2,text:"t"});
        }).then((written)=>{
          console.log("text written", written);
          return files({op:"list",handle:3});
        }).then((listing)=>console.log("listed", JSON.stringify(listing)));
        console.log("task"); queueMicrotask(()=>console.log("microtask"));
        "#,
        Arc::new(Immediate),
    ));
    assert_eq!(
        running.settled(),
        [
            "task",
            "microtask",
            "text text",
            "bytes true 1,2,3",
            "written undefined",
            "text written undefined",
            r#"listed {"entries":[{"handle":9,"name":"sub","kind":"directory","path":null}],"total":2}"#,
        ]
    );
    running.stop();
}

#[test]
fn the_member_is_fixed_and_without_a_host_every_call_is_unavailable() -> TestResult {
    let outputs = evaluate(&format!(
        r#"{ACK}
        const descriptor = Object.getOwnPropertyDescriptor(__dekto, "files");
        console.log(typeof descriptor.value, descriptor.writable, descriptor.configurable);
        try {{ __dekto.files({{op:"read",handle:1,text:true}}); }}
        catch (error) {{ console.log(error.code, error.message); }}
        "#
    ))?;
    assert_eq!(
        console_text(&outputs),
        ["function false false", "unavailable host API: unavailable"]
    );
    Ok(())
}

#[test]
fn a_call_past_the_bound_is_busy_until_one_settles() {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_files(
        &format!(
            r#"
            const read = () => __dekto.files({{op:"read",handle:1,text:true}});
            for (let index = 0; index < {MAX_FILE_CALLS}; index++)
              read().then((text) => {{
                console.log("settled", text);
                try {{ read(); console.log("admitted"); }}
                catch (error) {{ console.log(error.code); }}
              }});
            try {{ read(); }} catch (error) {{ console.log(error.code); }}
            "#
        ),
        host.clone(),
    ));
    let mut kept = host.take();
    assert_eq!(kept.len(), MAX_FILE_CALLS);
    assert_eq!(running.settled(), ["busy"]);
    let (_, reply) = kept.remove(0);
    assert_eq!(reply.complete(Ok(FileResult::Text("one".into()))), Ok(()));
    assert_eq!(running.settled(), ["settled one", "admitted"]);
    assert_eq!(host.take().len(), 1);
    drop(kept);
    running.stop();
}

#[test]
fn a_reply_completed_off_the_js_thread_wakes_an_idle_engine_and_a_lost_one_rejects() -> TestResult {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_files(
        r#"
        const read = () => __dekto.files({op:"read",handle:1,text:false});
        read().then((bytes)=>console.log("settled", Array.from(bytes).join()));
        read().catch((error)=>console.log("lost", error.code));
        read().catch((error)=>console.log("refused", error.code, error.message));
        "#,
        host.clone(),
    ));
    let mut kept = host.take();
    // The runtime is parked once it answers a heap request.
    assert!(running.settled().is_empty());
    let (_, refused) = kept.pop().ok_or("no call")?;
    let (_, lost) = kept.pop().ok_or("no call")?;
    let (_, settled) = kept.pop().ok_or("no call")?;
    std::thread::spawn(move || {
        assert_eq!(settled.complete(Ok(FileResult::Bytes(vec![4, 5]))), Ok(()));
        drop(lost);
        assert_eq!(
            refused.complete(Err(FileError::Io(std::io::ErrorKind::StorageFull))),
            Ok(())
        );
    })
    .join()
    .map_err(|_| "the completing thread panicked")?;
    // Only the completions can wake the parked engine: no heap request is sent until all
    // three have settled.
    let mut lines = Vec::new();
    while lines.len() < 3 {
        if let Output::Console { text, .. } =
            running.outputs.recv_timeout(Duration::from_secs(10))?
        {
            lines.push(text);
        }
    }
    assert_eq!(
        lines,
        [
            "settled 4,5",
            "lost io_failed",
            "refused io_failed host API: io_failed (no storage space)"
        ]
    );
    running.stop();
    Ok(())
}

#[test]
fn a_reply_completed_after_shutdown_reaches_nothing() -> TestResult {
    let host = Arc::new(Keeping::default());
    let running = Running::start(with_files(
        r#"__dekto.files({op:"write",handle:1,text:"x"}).then(()=>console.log("BAD"));"#,
        host.clone(),
    ));
    let (_, reply) = host.take().pop().ok_or("no call")?;
    running.handle.shutdown();
    assert_eq!(reply.complete(Ok(FileResult::Written)), Ok(()));
    let Running {
        handle, outputs, ..
    } = running;
    handle.join()?;
    assert!(
        !outputs
            .try_iter()
            .any(|output| matches!(output, Output::Console { text, .. } if text == "BAD"))
    );
    Ok(())
}

#[test]
fn a_refusal_from_native_carries_its_shared_code() {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_files(
        r#"
        for (const handle of [1, 2, 3])
          __dekto.files({op:"read",handle,text:true})
            .catch((error)=>console.log(handle, error.code));
        "#,
        host.clone(),
    ));
    let codes = [
        HostApiError::NotFound,
        HostApiError::PermissionDenied,
        HostApiError::InvalidUtf8,
    ];
    for ((_, reply), code) in host.take().into_iter().zip(codes) {
        assert_eq!(reply.complete(Err(code.into())), Ok(()));
    }
    assert_eq!(
        running.settled(),
        ["1 not_found", "2 permission_denied", "3 invalid_utf8"]
    );
    running.stop();
}

#[test]
fn a_read_result_the_heap_cannot_hold_stops_the_session_as_exhausted() {
    let limit = 8 * 1024 * 1024;
    // Each within the read cap, and each over the heap once it is on it.
    let results = [
        ("true", FileResult::Text("\u{4e00}".repeat(4 * 1024 * 1024))),
        ("false", FileResult::Bytes(vec![7; 12 * 1024 * 1024])),
    ];
    for (text, result) in results {
        let host = Arc::new(Keeping::default());
        let (sender, outputs) = mpsc::channel();
        let handle = spawn(
            Options {
                limits: Limits {
                    memory_bytes: limit,
                    ..Limits::default()
                },
                ..with_files(
                    &format!(
                        r#"__dekto.files({{op:"read",handle:1,text:{text}}})
                          .catch(()=>console.log("rejected"));"#
                    ),
                    host.clone(),
                )
            },
            move |output| {
                let _ = sender.send(output);
            },
        )
        .unwrap();
        while !matches!(outputs.recv().unwrap(), Output::Ready) {}
        let (_, reply) = host.take().pop().unwrap();
        assert_eq!(reply.complete(Ok(result)), Ok(()));
        let reason = loop {
            match outputs.recv_timeout(Duration::from_secs(10)).unwrap() {
                Output::Stopped(reason) => break reason,
                Output::Console { text, .. } => panic!("JS ran on: {text}"),
                _ => {}
            }
        };
        handle.join().unwrap();
        assert_eq!(reason, StopReason::OutOfMemory { limit_bytes: limit });
    }
}

#[test]
fn a_written_string_over_its_cap_is_refused_before_it_is_converted() {
    // The string is 16 MiB on the heap; converting it to UTF-8 would take 32 MiB more, so
    // only a refusal by its UTF-16 length lets the session go on.
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(Options {
        limits: Limits {
            memory_bytes: 28 * 1024 * 1024,
            ..Limits::default()
        },
        ..with_files(
            &format!(
                r#"
                try {{ __dekto.files({{op:"write",handle:1,text:"\u00e9".repeat({})}}); }}
                catch (error) {{ console.log(error.code); }}
                "#,
                MAX_FILE_WRITE_BYTES + 1
            ),
            host.clone(),
        )
    });
    assert_eq!(running.settled(), ["too_large"]);
    assert!(host.take().is_empty());
    running.stop();
}
