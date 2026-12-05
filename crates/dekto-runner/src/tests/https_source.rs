//! A launch with an `https://` update source, through the production wiring against a TLS
//! server on 127.0.0.1: the check installs over HTTPS exactly as it does from a directory,
//! a certificate the production roots do not trust is reported and changes nothing, and
//! neither a trial, a busy store nor a stalled server makes the launch wait or fetch.
use super::{
    stage::{Single, WATCHDOG, Watch},
    update_source::{Parked, mentions_the_source, parking, publish, store_contents},
    updates::{Launcher, mounting, update, verdicts},
};
use crate::{Command, Outcome, UpdateSource};
use dekto_net::testing::tls::{Reply, TlsServer};
use dekto_updates::{
    HttpsConfig, HttpsSource, SETTLE, Store, StoreError,
    testing::{TEST_APP, base64, test_key, tls::trusted},
};
use std::sync::{Mutex, mpsc};

/// A TLS server that serves the launcher's source directory at `/u/`.
fn serving(launcher: &Launcher) -> TlsServer {
    let root = launcher.source();
    TlsServer::start(move |path| {
        path.strip_prefix("/u/")
            .and_then(|file| std::fs::read(root.join(file)).ok())
            .map_or_else(Reply::not_found, Reply::Body)
    })
    .unwrap()
}

/// `server`'s `/u` as an HTTPS update source fetched with `config`.
fn source(server: &TlsServer, config: HttpsConfig) -> HttpsSource {
    HttpsSource::new(&server.url("/u"), config).unwrap()
}

/// The path of every request `server` received, in order.
fn requested(server: &TlsServer) -> Vec<String> {
    server
        .heads()
        .iter()
        .map(|head| head.split(' ').nth(1).unwrap().to_owned())
        .collect()
}

#[test]
fn a_newer_package_is_fetched_over_https_and_tried_at_the_next_launch() {
    let launcher = Launcher::new();
    let server = serving(&launcher);
    let launcher = launcher.fetching(source(&server, trusted()));
    launcher.commit(4);
    publish(&launcher, 5, &mounting("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(single.checks_source());
    let installed = update("installed package 5 from the update source; the next launch tries it");
    watch.wait(&mut single.native, &installed);
    watch.wait(&mut single.native, "log: package 4");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(watch.texts()[0], update("running package 4"));
    assert_eq!(
        requested(&server),
        [
            "/u/latest.json",
            "/u/5/manifest.json",
            "/u/5/manifest.sig",
            "/u/5/bundle.js"
        ]
    );
    assert_eq!(
        launcher.state()["trial"],
        serde_json::json!({"sequence": 5, "launches": 0})
    );

    // The next launch tries it and fetches nothing while it does, even with a newer one
    // on the server.
    publish(&launcher, 6, &mounting("package 6"));
    let connections = server.connections();
    let next = Watch::new();
    let mut single = launcher.open(&next);
    assert!(!single.checks_source(), "a trial launch checks no source");
    let ticker = single.ticker().expect("a trial is judged");
    next.wait(&mut single.native, "applied");
    launcher.set_clock(SETTLE);
    ticker.tick();
    next.wait(&mut single.native, &update("package 5 committed"));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(next.texts()[0], update("trying package 5"));
    assert!(next.texts().contains(&"log: package 5".to_owned()));
    assert_eq!(verdicts(&next, 5), [update("package 5 committed")]);
    assert!(!mentions_the_source(&next), "{:?}", next.texts());
    assert_eq!(server.connections(), connections, "a trial fetched");
    assert_eq!(launcher.state()["current"], 5);
}

#[test]
fn an_https_source_with_nothing_newer_is_asked_only_for_latest_json() {
    let launcher = Launcher::new();
    let server = serving(&launcher);
    let launcher = launcher.fetching(source(&server, trusted()));
    launcher.commit(4);
    publish(&launcher, 4, &mounting("package 4 again"));
    let before = store_contents(&launcher);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let reported =
        update("the update source has nothing newer: it names 4, and packages must be above 4");
    watch.wait(&mut single.native, &reported);
    watch.wait(&mut single.native, "log: package 4");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(requested(&server), ["/u/latest.json"]);
    assert_eq!(store_contents(&launcher), before);
}

/// The arguments a person gives to run the launcher's embedded package with its store and
/// the update source `url`.
fn command_line(launcher: &Launcher, url: &str) -> Vec<std::ffi::OsString> {
    let key = base64(&test_key().unwrap().to_bytes());
    let mut arguments: Vec<std::ffi::OsString> = vec![launcher.path("embedded").into()];
    arguments.extend(
        [
            "--update-app",
            TEST_APP,
            "--update-key",
            &key,
            "--update-store",
        ]
        .map(Into::into),
    );
    arguments.push(launcher.store().into());
    arguments.extend(["--update-source", url].map(Into::into));
    arguments
}

#[test]
fn a_certificate_the_production_roots_do_not_trust_is_reported_and_changes_nothing() {
    let launcher = Launcher::new();
    let server = serving(&launcher);
    launcher.commit(4);
    publish(&launcher, 5, &mounting("package 5"));
    let before = store_contents(&launcher);
    // The command line, as a person gives it: no test root can be named there, so the
    // check verifies the loopback server against Mozilla's roots, as a release does.
    let Command::Run(mut arguments) = Command::parse(command_line(&launcher, &server.url("/u")))
        .expect("the command line parses")
    else {
        panic!("a package was given")
    };
    let settings = arguments.updates.take().expect("update settings");
    let Some(UpdateSource::Https(parsed)) = &settings.source else {
        panic!("an https:// source: {:?}", settings.source)
    };
    assert_eq!(parsed.config(), &HttpsConfig::default());
    let watch = Watch::new();
    let mut single = Single::launched(
        launcher
            .launch_as(&settings, watch.recorder.clone())
            .unwrap(),
    )
    .unwrap();
    assert!(single.checks_source());
    let refused = update(
        "nothing installed from the update source: latest.json could not be fetched: the update source's certificate did not verify: ",
    );
    let reported = watch.wait_for(
        &mut single.native,
        |text| text.starts_with(&refused),
        "a certificate refusal",
    );
    watch.wait(&mut single.native, "log: package 4");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(watch.texts()[0], update("running package 4"));
    let about_the_source: Vec<String> = watch
        .texts()
        .into_iter()
        .filter(|text| text.contains("update source"))
        .collect();
    assert_eq!(about_the_source, [reported]);
    // The handshake failed before a request was sent, and the store is as it was.
    assert_eq!(server.connections(), 1);
    assert!(server.heads().is_empty(), "{:?}", server.heads());
    assert_eq!(store_contents(&launcher), before);
}

#[test]
fn a_quit_while_the_https_check_stalls_exits_at_once() {
    let launcher = Launcher::new();
    let (requests, request) = mpsc::sync_channel(1);
    let requests = Mutex::new(requests);
    // Answers latest.json with nothing, until the server is dropped.
    let server = TlsServer::start(move |path| {
        let _ = requests.lock().unwrap().try_send(path.to_owned());
        Reply::Stall(Vec::new())
    })
    .unwrap();
    // A read timeout of twice WATCHDOG: an exit that waited for the check would return only
    // after the check had reported, and a loaded machine still cannot time the stalled read
    // out before the quit (the production 30 s READ_TIMEOUT could).
    let launcher = launcher.fetching(source(&server, trusted().with_read_timeout(2 * WATCHDOG)));
    launcher.commit(4);
    let before = store_contents(&launcher);
    let watch = Watch::new();
    let Parked {
        observer,
        entered: parked,
        release,
    } = parking(&watch);
    let mut single = Single::launched(launcher.launch_to(observer.clone()).unwrap()).unwrap();
    assert_eq!(
        request.recv_timeout(WATCHDOG).expect("the check asks"),
        "/u/latest.json"
    );
    watch.wait(&mut single.native, "log: package 4");
    assert_eq!(single.close(), Outcome::Success);
    assert!(
        parked.try_recv().is_err(),
        "the exit waited for the stalled check: {:?}",
        watch.texts()
    );
    assert!(!mentions_the_source(&watch), "{:?}", watch.texts());
    // The stalled check still owns the store.
    assert!(matches!(
        Store::open(&launcher.store()),
        Err(StoreError::Busy)
    ));

    // Once the server goes, the check ends on its own, refused, and lets the store go.
    drop(server);
    parked
        .recv_timeout(WATCHDOG)
        .expect("the check reports once its connection closes");
    release.send(()).unwrap();
    assert!(!observer.waited_out());
    drop(Store::open(&launcher.store()).expect("released by the check"));
    assert_eq!(store_contents(&launcher), before);
}

#[test]
fn a_trial_launch_fetches_nothing() {
    let launcher = Launcher::new();
    let server = serving(&launcher);
    let launcher = launcher.fetching(source(&server, trusted()));
    launcher.install(5, &mounting("package 5"));
    publish(&launcher, 6, &mounting("package 6"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(!single.checks_source(), "a trial launch checks no source");
    watch.wait(&mut single.native, "log: package 5");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(watch.texts()[0], update("trying package 5"));
    assert!(!mentions_the_source(&watch), "{:?}", watch.texts());
    assert_eq!(server.connections(), 0);
}

#[test]
fn a_store_another_instance_holds_fetches_nothing() {
    let launcher = Launcher::new();
    let server = serving(&launcher);
    let launcher = launcher.fetching(source(&server, trusted()));
    launcher.commit(4);
    publish(&launcher, 5, &mounting("package 5"));
    let before = store_contents(&launcher);
    let held = Store::open(&launcher.store()).unwrap();
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(!single.checks_source(), "there is no store to install into");
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    drop(held);
    assert!(!mentions_the_source(&watch), "{:?}", watch.texts());
    assert_eq!(server.connections(), 0);
    assert_eq!(store_contents(&launcher), before);
}
