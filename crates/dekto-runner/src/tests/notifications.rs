//! Host interface 9 in a runner without a notification centre: every
//! `__dekto.notifications` call completes `unavailable` at once, and each completion frees
//! its slot, so calls past `MAX_PENDING_NOTIFICATION_REQUESTS` (8) one after another are
//! never `busy`.
use super::{TestResult, stage::Stage};
use crate::Outcome;

#[test]
fn every_notification_call_completes_unavailable_and_frees_its_slot() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(
        "__dekto.commit({version:__dekto.startup.version,ops:[]});
         const ops = ['listen','get_permission','request_permission'];
         const codes = [];
         const call = (index) => {
           const request = index < 3 ? {op:ops[index]} : {op:'post',title:'Title '+index};
           return __dekto.notifications(request).then(
             () => console.log('BAD'),
             (error) => { codes.push(error.code); if (index < 9) return call(index + 1); });
         };
         call(0).then(() => console.log('codes '+codes.length+' '+new Set(codes).size+' '+codes[0]));",
    );
    stage.wait(session, "log: codes 10 1 unavailable");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
