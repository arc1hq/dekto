//! The slot rule without a client: an ending that comes late reaches nothing.

use std::time::{Duration, Instant};

use dekto_core::http::{BodyPart, HeaderList, HttpError, HttpHead, HttpUrl, Method, RedirectMode};

use super::*;
use crate::client::Lease;
use crate::client::pipe::{Coding, Opening, Writer};
use crate::testing::{Reply, Server};
use crate::transport::Deadline;
use crate::{Agent, Config};

struct Silent;

impl Receive for Silent {
    fn head(&self, _: HttpHead) {}
    fn part(&self, _: BodyPart, _: Lease) {}
    fn fail(&self, _: HttpError) {}
}

fn get(url: &str) -> HttpRequest {
    HttpRequest::new(
        Method::GET,
        HttpUrl::new(url.to_owned()).unwrap(),
        HeaderList::new(),
        None,
        RedirectMode::Follow,
    )
    .unwrap()
}

fn job(sequence: u64) -> Job {
    let work = Work {
        request: get("http://127.0.0.1/"),
        receiver: Arc::new(Silent),
        want: Want::Asked,
    };
    Job::new(Sequence(sequence), OwnerId(0), work)
}

fn body() -> Body {
    let now = Instant::now();
    let opening = Opening {
        announced: None,
        coding: Coding::Identity,
        deadline: Deadline::new(now, Duration::from_secs(300)),
        stream_idle: Duration::from_secs(300),
    };
    let cancel = Cancel::new();
    let deadline = opening.deadline;
    let limits = crate::body::Limits::new(&cancel, deadline, opening.stream_idle);
    let pipe = Arc::clone(Writer::new(opening, now).pipe());
    Body::new(pipe, limits.switch(), Arc::new(Silent))
}

/// Whether a request still runs on `agent`.
fn usable(agent: &Agent) -> bool {
    let server = Server::start(|_| Reply::ok(b"ok")).unwrap();
    agent
        .execute(&get(&server.url("/")), &Cancel::new())
        .is_ok()
}

/// What the clock and an error answered by `read` do, and what a cancel does.
#[test]
fn an_ending_after_the_thread_is_done_never_reaches_the_next_request() {
    let agent = Agent::new(&Config::default());
    let (first, second) = (job(0), job(1));
    assert!(first.start(&agent.agent).is_some());
    assert!(first.publish(body()).is_ok());
    assert_eq!(first.end(), AgentIs::Usable);
    assert!(second.start(&agent.agent).is_some());

    assert!(matches!(first.cancel(), Left::Body(_)));
    first.shut_down();
    assert!(usable(&agent));
    assert_eq!(second.end(), AgentIs::Usable);
}

#[test]
fn a_shutdown_spends_the_agent_of_the_request_that_runs() {
    let agent = Agent::new(&Config::default());
    let running = job(0);
    assert!(running.start(&agent.agent).is_some());
    assert!(running.publish(body()).is_ok());
    running.shut_down();
    running.shut_down();
    assert!(!usable(&agent));
    assert_eq!(running.end(), AgentIs::Spent);
}

/// The reader reports the flag as an error of the body, which must not be the body's first
/// ending.
#[test]
fn a_cancel_leaves_a_body_running_until_its_pipe_has_ended() {
    let agent = Agent::new(&Config::default());
    let running = job(0);
    assert!(running.start(&agent.agent).is_some());
    assert!(running.publish(body()).is_ok());
    assert!(matches!(running.cancel(), Left::Body(_)));
    assert!(!running.cancel.is_cancelled());
    assert!(usable(&agent));
    running.shut_down();
    assert!(running.cancel.is_cancelled());
}

#[test]
fn a_head_that_arrives_after_a_cancel_is_not_published() {
    let agent = Agent::new(&Config::default());
    let cancelled = job(0);
    assert!(cancelled.start(&agent.agent).is_some());
    assert!(matches!(cancelled.cancel(), Left::Nothing));
    assert!(cancelled.publish(body()).is_err());
    assert!(cancelled.body().is_none());
    assert_eq!(cancelled.end(), AgentIs::Spent);
}
