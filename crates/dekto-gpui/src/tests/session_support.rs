//! One test window driven through the production process wiring: `session::Process`
//! starts the first session on it and replaces it there, from requests.
use super::{fixtures::*, support::Position, *};
use crate::application::environment::NativeLocale;
use crate::file_dialog::{Outcome, Panel, Prepared};
use crate::input_method::Discard;
use crate::prompt::{Answer, Presented, Presenter, Spec};
use crate::retained::LastFrame;
use crate::session::{
    HOLD, Launch, Platform, Process, RunResult, Session, SessionSource, Submissions, Transport,
    replacements, serve,
};
use dekto_core::EnvironmentSnapshot;
use gpui::{Entity, WeakEntity};
use std::{cell::Cell, rc::Weak, time::Duration};

/// The node every session's first batch mounts: a pressable 100 × 100 box at the window's
/// top left corner.
pub(crate) const BLOCK: u64 = 65_536;

pub(crate) const LAUNCH_TITLE: &str = "Launch title";

thread_local! {
    /// The system time zone the platform reports; a test sets it to change the locale.
    pub(crate) static TIME_ZONE: RefCell<String> = RefCell::default();
}

/// Every primitive of one frame, as GPUI hands it to the GPU.
#[derive(Debug, PartialEq)]
pub(crate) struct Picture {
    primitives: Vec<String>,
}

impl Picture {
    fn of(scene: &gpui::Scene) -> Self {
        let primitives = [
            format!("{:?}", scene.shadows),
            format!("{:?}", scene.quads),
            format!("{:?}", scene.paths),
            format!("{:?}", scene.underlines),
            format!("{:?}", scene.monochrome_sprites),
            format!("{:?}", scene.subpixel_sprites),
            format!("{:?}", scene.polychrome_sprites),
        ];
        Self {
            primitives: primitives.into(),
        }
    }
}

/// The native half of one started session, as its `ready` callback received it.
pub(crate) struct Started {
    pub(crate) number: u32,
    pub(crate) root: NodeId,
    pub(crate) handle: Handle,
    pub(crate) environment: EnvironmentSnapshot,
    /// Gone once every callback of the session has been dropped.
    pub(crate) callbacks: Weak<()>,
}

/// One callback some session received.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Call {
    pub(crate) session: u32,
    pub(crate) what: String,
}

/// A file panel that shows nothing: it records each request it was asked to show, in
/// order, and hands its answer to the test. Showing appends "show panel" to `log`, or
/// panics when it runs inside an app update; ending its sheet appends "end panel".
/// Clones share everything.
#[derive(Clone, Default)]
pub(crate) struct RecordingPanel {
    pub(crate) shown: Rc<RefCell<Vec<dekto_core::files::DialogKind>>>,
    /// The window each panel was prepared on, in order.
    pub(crate) windows: Rc<RefCell<Vec<gpui::AnyWindowHandle>>>,
    answers: Rc<RefCell<Vec<async_channel::Sender<Outcome>>>>,
    pub(crate) log: Log,
}

impl RecordingPanel {
    /// This panel's records, logging into `log` instead.
    pub(crate) fn logging(&self, log: &Log) -> Self {
        Self {
            log: log.clone(),
            ..self.clone()
        }
    }

    /// The seam form a controller takes.
    pub(crate) fn seam(&self) -> Rc<dyn Panel> {
        Rc::new(self.clone())
    }

    /// Answers the `index`th panel shown; false when it was not shown or its answer is
    /// no longer awaited.
    pub(crate) fn answer(&self, index: usize, outcome: Outcome) -> bool {
        self.answers
            .borrow()
            .get(index)
            .is_some_and(|sender| sender.try_send(outcome).is_ok())
    }
}

impl Panel for RecordingPanel {
    fn prepare(&self, window: &mut gpui::Window) -> Prepared {
        let target = window.window_handle();
        self.windows.borrow_mut().push(target);
        let (shown, answers, log) = (self.shown.clone(), self.answers.clone(), self.log.clone());
        let ended = self.log.clone();
        Prepared {
            begin: Box::new(move |kind, cx| {
                // Borrowing the app panics inside an update, as AppKit's call back would.
                cx.update(|cx| target.update(cx, |_, _, _| ()).unwrap());
                log.borrow_mut().push("show panel");
                shown.borrow_mut().push(kind);
                let (sender, receiver) = async_channel::bounded(1);
                answers.borrow_mut().push(sender);
                Box::pin(async move { receiver.recv().await.unwrap_or(Outcome::Cancelled) })
            }),
            end_sheet: Some(Box::new(move || ended.borrow_mut().push("end panel"))),
        }
    }
}

/// One request to quit waiting for a session's JS to take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WaitingQuit {
    pub(crate) session: u32,
    pub(crate) request: dekto_core::QuitRequestId,
}

/// Work a test does when native asks whether the app may quit, before that returns.
pub(crate) type OnAsk = Box<dyn Fn()>;

/// Work a test does inside a session's `ready` callback.
pub(crate) type OnReady = Box<dyn FnOnce(&Handle)>;

/// What every session of a stage reports to.
#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) calls: RefCell<Vec<Call>>,
    pub(crate) started: RefCell<Vec<Started>>,
    /// Native sheets ended and platform quits, in order.
    pub(crate) log: Log,
    /// The titles of the prompts presented so far, oldest first.
    pub(crate) titles: RefCell<Vec<String>>,
    /// Answers the prompts presented so far, oldest first.
    pub(crate) answers: RefCell<Vec<async_channel::Sender<usize>>>,
    /// Close-button states applied, in order.
    pub(crate) close_button: RefCell<Vec<bool>>,
    /// What the main window's title bar was given of its sheets' wash, in order (hue-11f).
    pub(crate) titlebar_washes: RefCell<Vec<Option<gpui::Hsla>>>,
    /// Platform compositions discarded.
    pub(crate) discarded: Cell<u32>,
    /// Payloads `next` refuses.
    pub(crate) refuse: RefCell<Vec<u32>>,
    /// Reasons replacements were refused, formatted.
    pub(crate) refused: RefCell<Vec<String>>,
    /// Run inside `ready` of the next started session.
    pub(crate) on_ready: RefCell<Option<OnReady>>,
    /// Close-button states applied when each event arrived.
    pub(crate) close_button_at_event: RefCell<Vec<usize>>,
    /// The fonts each numbered session brings. A session not listed brings none, and its
    /// `registered` callback is absent.
    pub(crate) fonts: RefCell<std::collections::HashMap<u32, dekto_assets::fonts::FontSet>>,
    /// The file panel every session shows; it logs into `log`.
    pub(crate) panel: RecordingPanel,
    /// The file handle table each numbered session brought.
    pub(crate) files: RefCell<std::collections::HashMap<u32, dekto_core::files::SharedGrants>>,
    /// The request to quit that no session's JS has taken. A test that takes it plays the
    /// JS thread, which takes and loses a request under one lock.
    pub(crate) waiting_quit: Cell<Option<WaitingQuit>>,
    /// Run at every request to quit a session is asked.
    pub(crate) on_ask: RefCell<Option<OnAsk>>,
}

impl Shared {
    fn call(&self, session: u32, what: String) {
        self.calls.borrow_mut().push(Call { session, what });
    }

    /// The quit questions of session `number`: asking logs "ask quit" and leaves the request
    /// in `waiting_quit`, and taking it back logs "take back quit".
    fn quit_questions(self: &Rc<Self>, number: u32) -> crate::QuitQuestions {
        let (asked, taken_back) = (self.clone(), self.clone());
        crate::QuitQuestions {
            ask: Box::new(move |request| {
                asked.call(number, "ask quit".to_owned());
                asked.waiting_quit.set(Some(WaitingQuit {
                    session: number,
                    request,
                }));
                if let Some(on_ask) = &*asked.on_ask.borrow() {
                    on_ask();
                }
            }),
            take_back: Box::new(move |request| {
                taken_back.call(number, "take back quit".to_owned());
                let waiting = taken_back.waiting_quit.get();
                let here = waiting
                    == Some(WaitingQuit {
                        session: number,
                        request,
                    });
                if here {
                    taken_back.waiting_quit.set(None);
                }
                here
            }),
        }
    }

    /// A session whose callbacks all report here under `number`.
    fn session(self: &Rc<Self>, number: u32) -> Session {
        let token = Rc::new(());
        let callbacks = Rc::downgrade(&token);
        let sink = |name: &'static str| {
            let shared = self.clone();
            let token = token.clone();
            move |value: String| {
                let _ = &token;
                shared.call(number, format!("{name} {value}"));
            }
        };
        let (event, retired, error, diagnostic) = (
            sink("event"),
            sink("retired"),
            sink("error"),
            sink("diagnostic"),
        );
        let (alert, environment, environment_error, applied) = (
            sink("alert"),
            sink("environment"),
            sink("environment_error"),
            sink("applied"),
        );
        let fonts = match self.fonts.borrow_mut().remove(&number) {
            Some(set) => {
                let registered = sink("registered");
                crate::Fonts {
                    set,
                    registered: Some(Box::new(move |unused| {
                        let unused: Vec<String> = unused.iter().map(ToString::to_string).collect();
                        registered(format!("{unused:?}"));
                    })),
                }
            }
            None => crate::Fonts::default(),
        };
        let files = dekto_core::files::SharedGrants::default();
        self.files.borrow_mut().insert(number, files.clone());
        let shared = self.clone();
        let events = self.clone();
        Session {
            callbacks: Callbacks {
                event: Box::new(move |value| {
                    let applied = events.close_button.borrow().len();
                    events.close_button_at_event.borrow_mut().push(applied);
                    event(format!("{value:?}"));
                }),
                retired: Box::new(move |nodes| retired(format!("{nodes:?}"))),
                error: Box::new(move |failure| error(failure.to_string())),
                diagnostic: Box::new(move |value| diagnostic(value.to_string())),
                alert: Box::new(move |id, result| alert(format!("{id:?} {result:?}"))),
                quit: self.quit_questions(number),
            },
            image_roots: None,
            files,
            fonts,
            environment: Some(Box::new(move |snapshot| {
                environment(format!("{}", snapshot.window.width));
            })),
            environment_error: Some(Box::new(move |failure| {
                environment_error(failure.to_string());
            })),
            applied: Some(Box::new(move |revision| applied(revision.to_string()))),
            ready: Box::new(move |root, handle, environment| {
                let on_ready = shared.on_ready.borrow_mut().take();
                if let Some(on_ready) = on_ready {
                    on_ready(&handle);
                }
                shared.started.borrow_mut().push(Started {
                    number,
                    root,
                    handle,
                    environment,
                    callbacks,
                });
            }),
        }
    }

    /// The title bar the main window's sheets wash, which records what it is given.
    fn titlebar_wash(self: &Rc<Self>) -> crate::titlebar_wash::Effect {
        let shared = self.clone();
        Rc::new(move |_, wash| shared.titlebar_washes.borrow_mut().push(wash))
    }

    /// The platform every session of the stage runs on.
    fn platform(self: &Rc<Self>) -> Platform {
        Platform {
            motion: || crate::motion::Preference::new(|| None),
            scroller: || crate::scroller::Preference::new(|| None),
            locale: || NativeLocale {
                time_zone: TIME_ZONE.with_borrow(Clone::clone),
                ..NativeLocale::fixed(crate::locale::Captured::en_us())
            },
            presenter: self.presenter(),
            panel: self.panel.logging(&self.log).seam(),
        }
    }

    /// A presenter whose answers the test sends and whose native sheets end into `log`.
    fn presenter(self: &Rc<Self>) -> Presenter {
        let shared = self.clone();
        Rc::new(move |spec: Spec, _: &mut gpui::Window, _: &mut gpui::App| {
            shared.titles.borrow_mut().push(spec.title);
            let (sender, receiver) = async_channel::bounded(1);
            shared.answers.borrow_mut().push(sender);
            let answer: Answer = Box::pin(async move { receiver.recv().await.ok() });
            let log = shared.log.clone();
            Presented {
                answer,
                end_sheet: Some(Box::new(move || log.borrow_mut().push("end sheet"))),
            }
        })
    }
}

/// The test window, its process and what its sessions reported.
pub(crate) struct Stage {
    pub(crate) cx: VisualTestContext,
    pub(crate) process: Rc<Process>,
    pub(crate) replacer: crate::Replacer<u32>,
    pub(crate) shared: Rc<Shared>,
    pub(crate) menu: Rc<crate::app_menu::Recorded>,
    pub(crate) result: RunResult,
    next: u32,
}

/// The batch every session of a stage mounts first.
pub(crate) fn first_batch() -> Batch {
    batch(vec![
        view(BLOCK, pressable(sized(100.0, 100.0))),
        append(0, BLOCK),
    ])
}

/// A tree that holds exactly the first batch.
pub(crate) fn first_tree() -> Tree {
    let mut tree = rooted_tree();
    tree.apply(first_batch()).expect("valid first batch");
    tree
}

impl Stage {
    /// Opens the window and starts session 1, with nothing committed.
    pub(crate) fn open() -> Result<Self, Box<dyn Error>> {
        Self::open_on(
            TestAppContext::single(),
            Rc::default(),
            None,
            Titlebar::Standard,
        )
    }

    /// [`Stage::open`] in `app`, whose globals the test may have installed first.
    pub(crate) fn open_in(app: TestAppContext) -> Result<Self, Box<dyn Error>> {
        Self::open_on(app, Rc::default(), None, Titlebar::Standard)
    }

    /// [`Stage::open`] for a menu-bar-only app, whose main window shows here as a windowed
    /// app's does.
    pub(crate) fn menu_bar_app() -> Result<Self, Box<dyn Error>> {
        Self::open_on(
            TestAppContext::single(),
            Rc::default(),
            Some("Notes"),
            Titlebar::Standard,
        )
    }

    /// [`Stage::open`] with the main window's `titlebar`.
    pub(crate) fn with_titlebar(titlebar: Titlebar) -> Result<Self, Box<dyn Error>> {
        Self::open_on(TestAppContext::single(), Rc::default(), None, titlebar)
    }

    /// [`Stage::open`] on the fake text system of [`super::support::faces`], with every
    /// session reporting to `shared`, which the test may have filled first.
    pub(crate) fn on_fake_text(shared: Rc<Shared>) -> Result<Self, Box<dyn Error>> {
        Self::open_on(
            super::support::faces::app(),
            shared,
            None,
            Titlebar::Standard,
        )
    }

    /// `menu_bar_app` names the app when it is a menu-bar-only one.
    fn open_on(
        mut app: TestAppContext,
        shared: Rc<Shared>,
        menu_bar_app: Option<&str>,
        titlebar: Titlebar,
    ) -> Result<Self, Box<dyn Error>> {
        let log = shared.log.clone();
        let exit = crate::application::Exit::new(Rc::new(move |_: &mut gpui::App| {
            log.borrow_mut().push("quit");
        }));
        let quits = crate::quit_driver::QuitDriver::new(exit.clone(), "Notes");
        let menu = Rc::new(crate::app_menu::Recorded::quitting(quits.clone()));
        app.update(|cx| crate::app_menu::install(cx, "Notes", menu.clone()))?;
        let options = Options {
            title: LAUNCH_TITLE.into(),
            titlebar,
            host_api_policy: dekto_core::HostApiPolicy {
                write_clipboard: true,
                file_drops: true,
                ..dekto_core::HostApiPolicy::default()
            },
            ..Options::default()
        };
        let Transport {
            root,
            tree,
            receiver,
            limiter,
            ends,
        } = Transport::new(&options.host_api_policy)?;
        let launch = Rc::new(Launch::new(options, shared.platform()));
        let (view, link) = shared.session(1).split();
        let applied = shared.clone();
        let discards = shared.clone();
        let window = app.open_active_window(size(px(640.0), px(480.0)), |window, cx| {
            let clipboard = launch.clipboard(limiter);
            let mut surface = launch.surface(root, tree, clipboard, view, window, cx);
            surface.titlebar_wash.effect = applied.titlebar_wash();
            surface.close_button_effect =
                Rc::new(move |_, enabled| applied.close_button.borrow_mut().push(enabled));
            surface
                .session
                .set_reset(Some(Rc::new(move |_: &gpui::Window| {
                    let discards = discards.clone();
                    Some(
                        Box::new(move || discards.discarded.set(discards.discarded.get() + 1))
                            as Discard,
                    )
                })));
            surface
        });
        let menu_bar_app = menu_bar_app.map(str::to_owned);
        app.update(|cx| {
            crate::main_window::install(window.into(), menu_bar_app, quits.clone(), cx);
        });
        let result: RunResult = Rc::new(RefCell::new(Err(RunError::Startup)));
        let process = Rc::new(Process {
            window,
            launch,
            exit,
            quits,
            submissions: Submissions::of(receiver),
            result: result.clone(),
            live: RefCell::default(),
        });
        app.update(|cx| process.start(root, ends, link, cx))?;
        let (replacer, requests) = replacements();
        let made = shared.clone();
        let refused = shared.clone();
        app.update(|cx| {
            serve(
                &process,
                SessionSource {
                    requests,
                    next: Box::new(move |number| {
                        (!made.refuse.borrow().contains(&number)).then(|| made.session(number))
                    }),
                    refused: Box::new(move |error| {
                        refused.refused.borrow_mut().push(error.to_string());
                    }),
                },
                cx,
            );
        });
        let mut stage = Self {
            cx: VisualTestContext::from_window(window.into(), &app),
            process,
            replacer,
            shared,
            menu,
            result,
            next: 2,
        };
        stage.park();
        Ok(stage)
    }

    pub(crate) fn park(&mut self) {
        self.cx.run_until_parked();
    }

    /// Advances the fake clock, then settles the executor.
    pub(crate) fn advance(&mut self, milliseconds: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(milliseconds));
        self.park();
    }

    /// The number of the session started last.
    pub(crate) fn running(&self) -> u32 {
        self.shared
            .started
            .borrow()
            .last()
            .map_or(0, |started| started.number)
    }

    /// The handle of the session started last.
    pub(crate) fn handle(&self) -> Handle {
        self.shared
            .started
            .borrow()
            .last()
            .map(|started| started.handle.clone())
            .expect("a session started")
    }

    /// The surface the window draws now; no session may be held. Keep it only within a
    /// statement or two: a replaced surface must be found dropped.
    pub(crate) fn surface(&mut self) -> Entity<Surface> {
        self.process
            .window
            .root(&mut self.cx.cx)
            .expect("the window shows the running session")
    }

    /// The surface whose last frame the window shows, while the running session is held.
    /// Keep it as briefly as [`Stage::surface`].
    pub(crate) fn held(&mut self) -> Option<Entity<Surface>> {
        self.cx.update(|window, cx| {
            let frame = window.root::<LastFrame>().flatten()?;
            Some(frame.read(cx).surface().clone())
        })
    }

    /// Settles until the running session is shown, with its first commit or without.
    pub(crate) fn show(&mut self) {
        self.advance(u64::try_from(HOLD.as_millis()).expect("a short bound"));
    }

    /// What the window's latest frame drew.
    pub(crate) fn picture(&mut self) -> Picture {
        self.cx
            .update(|window, _| Picture::of(window.rendered_scene()))
    }

    /// Has GPUI draw the window again.
    pub(crate) fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
    }

    /// Frames the running session's surface drew without the first batch's node. Every
    /// recording visits the root, and the node as well once it is mounted.
    pub(crate) fn empty_frames(&mut self) -> u64 {
        self.read(|surface| 2 * surface.renderer.frames() - surface.renderer.counters().painted)
    }

    pub(crate) fn read<R>(&mut self, read: impl FnOnce(&Surface) -> R) -> R {
        let surface = self.surface();
        self.cx.update(|_, cx| read(surface.read(cx)))
    }

    /// Runs `read` on the surface with the app, which reads its session.
    pub(crate) fn read_with<R>(&mut self, read: impl FnOnce(&Surface, &gpui::App) -> R) -> R {
        let surface = self.surface();
        self.cx.update(|_, cx| read(surface.read(cx), cx))
    }

    pub(crate) fn update<R>(
        &mut self,
        update: impl FnOnce(&mut Surface, &mut gpui::Window, &mut gpui::Context<Surface>) -> R,
    ) -> R {
        let surface = self.surface();
        self.cx
            .update(|window, cx| surface.update(cx, |surface, cx| update(surface, window, cx)))
    }

    /// Submits `ops` to the running session and settles.
    pub(crate) fn commit(&mut self, ops: Vec<Op>) {
        self.handle().submit(batch(ops)).expect("open transport");
        self.park();
    }

    /// Removes the first batch's node, then commits `ops`.
    pub(crate) fn mount(&mut self, ops: Vec<Op>) {
        let mut all = vec![
            Op::Remove {
                parent: id(0),
                child: id(BLOCK),
            },
            Op::Destroy { id: id(BLOCK) },
        ];
        all.extend(ops);
        self.commit(all);
    }

    /// The number of the next session [`Stage::request`] or [`Stage::replace_now`] makes.
    fn number(&mut self) -> u32 {
        let number = self.next;
        self.next += 1;
        number
    }

    /// Requests the next session, unsettled, and returns its number.
    pub(crate) fn request(&mut self) -> u32 {
        let number = self.number();
        self.replacer.request(number).expect("the window is open");
        number
    }

    /// Requests the next session and settles, which serves the request.
    pub(crate) fn replace(&mut self) -> u32 {
        let number = self.request();
        self.park();
        number
    }

    /// Replaces the running session in this call, before any task it made ready runs.
    pub(crate) fn replace_now(&mut self) -> Result<u32, RunError> {
        self.replace_between(|_| {}, |_| {})
    }

    /// [`Stage::replace_now`] with `before` and `after` in the same update: GPUI draws no
    /// frame of its own between them.
    pub(crate) fn replace_between(
        &mut self,
        before: impl FnOnce(&mut gpui::App),
        after: impl FnOnce(&mut gpui::App),
    ) -> Result<u32, RunError> {
        let number = self.number();
        let session = self.shared.session(number);
        let process = self.process.clone();
        self.cx.cx.update(|cx| {
            before(cx);
            process.replace(session, cx)?;
            after(cx);
            Ok(number)
        })
    }

    pub(crate) fn calls_of(&self, session: u32) -> Vec<String> {
        self.shared
            .calls
            .borrow()
            .iter()
            .filter(|call| call.session == session)
            .map(|call| call.what.clone())
            .collect()
    }

    pub(crate) fn down(&mut self, at: impl Position) {
        self.cx
            .simulate_mouse_down(at.position(), MouseButton::Left, Modifiers::default());
    }

    pub(crate) fn up(&mut self, at: impl Position) {
        self.cx
            .simulate_mouse_up(at.position(), MouseButton::Left, Modifiers::default());
    }

    pub(crate) fn weak(&mut self) -> WeakEntity<Surface> {
        self.surface().downgrade()
    }

    /// The native menu bar's menu names.
    pub(crate) fn menus(&mut self) -> Vec<String> {
        self.cx.cx.update(|cx| {
            cx.get_menus()
                .unwrap_or_default()
                .iter()
                .map(|menu| menu.name.to_string())
                .collect()
        })
    }

    pub(crate) fn close_window(&mut self) {
        self.cx.update(|window, _| window.remove_window());
        self.park();
    }
}
