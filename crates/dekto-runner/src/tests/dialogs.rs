//! Host interface 9 in a runner that shows no open or save panel yet: every
//! `__dekto.dialog` request completes `unavailable` at once, and the slot is free again
//! for the next request.
use super::{TestResult, stage::Stage};
use crate::Outcome;

#[test]
fn every_dialog_completes_unavailable_and_frees_the_slot() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(
        "__dekto.commit({version:__dekto.startup.version,ops:[]});
         const ask = () => __dekto.dialog({root:0,op:'save',types:['txt']});
         ask()
           .catch((error)=>{console.log('first '+error.code);return ask();})
           .catch((error)=>console.log('second '+error.code));",
    );
    stage.wait(session, "log: first unavailable");
    stage.wait(session, "log: second unavailable");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
