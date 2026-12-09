//! `__dekto.files` through a runner session: its JS reaches the process's file worker,
//! which resolves handles in the session's own table. Handles are admitted into that table
//! directly, as the window's drop path and panels do.
use std::rc::Rc;
use std::sync::mpsc;

use dekto_core::HostApiError;
use dekto_core::files::{EntryKind, PickedEntry, SharedGrants};
use dekto_js::FileError;

use super::{TestResult, stage::Stage};
use crate::Outcome;
use crate::files::AppFiles;
use crate::files::tests::{hold_worker, submit, unknown_read};

/// The process's file worker, which a test can hold busy through a session of its own.
fn worker(stage: &Stage) -> Rc<AppFiles> {
    stage.sessions.borrow().settings.files.clone()
}

/// The running session's handle table.
fn table(stage: &Stage) -> SharedGrants {
    stage
        .sessions
        .borrow()
        .current
        .as_ref()
        .expect("a running session")
        .borrow()
        .files
        .clone()
}

#[test]
fn a_session_reads_and_saves_through_the_handles_its_table_admits() -> TestResult {
    let mut stage = Stage::open()?;
    let worker = worker(&stage);
    let dropped = stage.path("dropped.txt");
    let saved = stage.path("saved.txt");
    std::fs::write(&dropped, "hello")?;
    // Reads handle 1 until it names a file, then saves to handle 2 and reads it back.
    let session = stage.load(
        r#"__dekto.commit({version:__dekto.startup.version,ops:[]});
         const files = (request) => __dekto.files(request);
         let reported = false;
         const attempt = () => files({op:"read",handle:1,text:true}).then(
           (text) => files({op:"write",handle:2,text:text + " saved"})
             .then(() => files({op:"read",handle:2,text:true}))
             .then((back) => console.log("read back " + back)),
           (error) => {
             if (!reported) { reported = true; console.log("first " + error.code); }
             return attempt();
           });
         attempt();"#,
    );
    // Only the worker answers `not_found`: a session without it answers `unavailable`.
    stage.wait(session, "log: first not_found");
    {
        let files = table(&stage);
        let mut grants = files.write().unwrap();
        let drop = grants.admit_drop(&[dropped], false).unwrap();
        assert_eq!(drop[0].handle.get(), 1);
        assert_eq!(grants.admit_save(&saved, false).unwrap().handle.get(), 2);
    }
    stage.wait(session, "log: read back hello saved");
    assert_eq!(std::fs::read_to_string(&saved)?, "hello saved");
    assert_eq!(stage.quit(), Outcome::Success);
    // The quit stopped the worker, which the first call started.
    assert!(worker.stop().is_none());
    Ok(())
}

#[test]
fn a_session_lists_a_picked_folder_and_reads_an_entry_by_the_handle_it_was_given() -> TestResult {
    let mut stage = Stage::open()?;
    let folder = stage.path("picked");
    std::fs::create_dir(&folder)?;
    std::fs::create_dir(folder.join("a"))?;
    std::fs::write(folder.join("b.txt"), "bee")?;
    // Lists handle 1 until it names a folder, then reads the listed file by its handle.
    let session = stage.load(
        r#"__dekto.commit({version:__dekto.startup.version,ops:[]});
         const files = (request) => __dekto.files(request);
         let reported = false;
         const attempt = () => files({op:"list",handle:1}).then(
           (listing) => {
             console.log("listed " + listing.total + " " + listing.entries
               .map((entry) => entry.name + ":" + entry.kind + ":" + typeof entry.path).join());
             return files({op:"read",handle:listing.entries[1].handle,text:true})
               .then((text) => console.log("read " + text));
           },
           (error) => {
             if (!reported) { reported = true; console.log("first " + error.code); }
             return attempt();
           });
         attempt();"#,
    );
    stage.wait(session, "log: first not_found");
    {
        let files = table(&stage);
        let mut grants = files.write().unwrap();
        let pick = PickedEntry {
            path: folder,
            kind: EntryKind::Directory,
        };
        assert_eq!(grants.admit_open(&[pick], false, false)[0].handle.get(), 1);
    }
    // The stage's window grants reveal_picked_paths, so the entries carry their paths.
    stage.wait(
        session,
        "log: listed 2 a:directory:string,b.txt:file:string",
    );
    stage.wait(session, "log: read bee");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_reload_ends_the_replaced_session_s_queued_calls_without_touching_a_file() -> TestResult {
    let mut stage = Stage::open()?;
    let worker = worker(&stage);
    // A session of the test's own holds the worker, so the app's call stays queued.
    let gate_table = SharedGrants::default();
    let gate = worker.session(gate_table.clone(), false);
    let release = hold_worker(&gate, &gate_table);
    let saved = stage.path("saved.txt");
    let first = stage.load(
        r#"__dekto.commit({version:__dekto.startup.version,ops:[]});
         __dekto.files({op:"write",handle:1,text:"late"});
         console.log("queued");"#,
    );
    stage.wait(first, "log: queued");
    let first_table = table(&stage);
    // The replacement takes the window before its JS runs, retiring the first session.
    let second = stage.load("console.log('running');");
    stage.wait(second, "log: running");
    // The window emptied the ended session's table, which alone would keep the call from
    // any file. Admitting the target again leaves only the retirement's close to do it.
    assert!(first_table.read().unwrap().is_empty());
    let target = first_table.write().unwrap().admit_save(&saved, false);
    assert_eq!(target.unwrap().handle.get(), 1);
    drop(release);
    // The worker takes calls in order: once a call queued after the first session's is
    // answered, that one would have been written.
    let (answers, outcomes) = mpsc::channel();
    assert_eq!(submit(&gate, unknown_read(), &answers), Ok(()));
    assert_eq!(
        outcomes.recv()?,
        Err(FileError::Host(HostApiError::NotFound))
    );
    assert!(!saved.exists());
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
