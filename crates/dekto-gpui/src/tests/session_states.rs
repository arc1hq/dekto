//! Fifty replacements in one window, each made while the running session is in another
//! awkward state: the frame the old session drew last stays until the new one is shown,
//! once by its first commit and once without one; nothing of the old session survives or
//! reaches the new one, and the new one starts on exactly its own first batch.
use super::{
    fixtures::*,
    session_support::{BLOCK, Call, LAUNCH_TITLE, Picture, Stage, first_batch, first_tree},
    support::Position,
    *,
};
use dekto_core::{
    Accessibility, AccessibilityText, ActivityIndicatorProps, AlertRequest, AlertRequestId,
    ClipboardCommand, ClipboardOperation, ClipboardRequest, ClipboardRequestId, ClipboardResult,
    DateMode, Finite, HostApiError, ImageProps, ImageRequest, ImageRequestId, ImageSource, Layer,
    LayerAnimation, LinkCommand, LinkOperation, LinkRequest, LinkRequestId, LinkResult, MenuBar,
    MenuItemToken, ModalLayer, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
    PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch, SheetLayer, SliderProps,
    StepperProps, TextInputProps, TransitionDuration, WindowDeclaration,
};
use gpui::{EntityInputHandler, ExternalPaths, FileDropEvent, ScrollEvent};
use std::sync::{Arc, atomic::AtomicBool, mpsc};

const NODE: u64 = 70_000;

const OTHER: u64 = 70_001;

/// A one-pixel PNG the real loader accepts.
pub(super) const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

/// One awkward state, set up on the running session.
type State = fn(&mut Stage) -> Setup;

/// How to replace out of a state, and what the test checks once the new session runs.
struct Setup {
    /// Replace before any task the setup made ready runs.
    now: bool,
    after: Box<dyn FnOnce(&mut Stage)>,
}

fn settled() -> Setup {
    Setup {
        now: false,
        after: Box::new(|_| {}),
    }
}

fn settled_then(after: impl FnOnce(&mut Stage) + 'static) -> Setup {
    Setup {
        now: false,
        after: Box::new(after),
    }
}

fn queued_then(after: impl FnOnce(&mut Stage) + 'static) -> Setup {
    Setup {
        now: true,
        after: Box::new(after),
    }
}

fn points(value: f64) -> Finite {
    Finite::new(value).expect("test coordinate")
}

pub(super) fn alert() -> AlertRequest {
    AlertRequest {
        id: AlertRequestId::FIRST,
        root: id(0),
        title: "Delete item?".into(),
        message: None,
        buttons: vec![dekto_core::AlertButton {
            text: "Keep".into(),
            style: dekto_core::AlertButtonStyle::Default,
        }],
        level: dekto_core::AlertLevel::Info,
    }
}

pub(super) fn clipboard(
    handle: &Handle,
    text: &str,
) -> mpsc::Receiver<Result<ClipboardResult, HostApiError>> {
    let (sender, results) = mpsc::channel();
    handle.clipboard(
        ClipboardCommand {
            id: ClipboardRequestId::FIRST,
            request: ClipboardRequest {
                root: id(0),
                operation: ClipboardOperation::SetString { text: text.into() },
            },
        },
        Arc::new(AtomicBool::new(false)),
        move |result| sender.send(result).expect("test receiver"),
    );
    results
}

pub(super) fn link(handle: &Handle) -> mpsc::Receiver<Result<LinkResult, HostApiError>> {
    let (sender, results) = mpsc::channel();
    handle.linking(
        LinkCommand {
            id: LinkRequestId::FIRST,
            request: LinkRequest {
                root: id(0),
                op: LinkOperation::CanOpenUrl,
                url: "https://example.com/".into(),
            },
        },
        Arc::new(AtomicBool::new(false)),
        move |result| sender.send(result).expect("test receiver"),
    );
    results
}

fn queued_commands(stage: &mut Stage) -> Setup {
    let handle = stage.handle();
    for text in ["one", "two"] {
        handle
            .submit(batch(vec![Op::Create {
                id: id(if text == "one" { NODE } else { OTHER }),
                kind: Kind::Raw(text.into()),
            }]))
            .expect("room in the queue");
    }
    handle.alert_blocking(alert()).expect("room in the queue");
    let prompts = stage.shared.answers.borrow().len();
    stage
        .cx
        .write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    let copied = clipboard(&handle, "stale");
    let opened = link(&handle);
    queued_then(move |stage| {
        assert_eq!(copied.try_recv(), Ok(Err(HostApiError::Stopped)));
        assert_eq!(opened.try_recv(), Ok(Err(HostApiError::Stopped)));
        assert_eq!(stage.shared.answers.borrow().len(), prompts);
        assert_eq!(
            stage
                .cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("before")
        );
    })
}

fn queued_failure(stage: &mut Stage) -> Setup {
    let handle = stage.handle();
    handle
        .submit(batch(vec![Op::Destroy { id: id(99_999) }]))
        .expect("room in the queue");
    let session = stage.running();
    queued_then(move |stage| {
        assert!(
            stage
                .calls_of(session)
                .iter()
                .all(|call| !call.starts_with("error"))
        );
    })
}

fn failed_batch(stage: &mut Stage) -> Setup {
    stage.commit(vec![Op::Destroy { id: id(99_999) }]);
    let session = stage.running();
    let failed = move |stage: &Stage| {
        stage
            .calls_of(session)
            .iter()
            .filter(|call| call.starts_with("error"))
            .count()
    };
    assert_eq!(failed(stage), 1);
    assert!(stage.read_with(|surface, cx| surface.core.read(cx).failed));
    settled_then(move |stage| assert_eq!(failed(stage), 1))
}

fn full_queue_with_a_blocked_submitter(stage: &mut Stage) -> Setup {
    let handle = stage.handle();
    while handle.submit(batch(vec![])).is_ok() {}
    let (entered, waiting) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        entered.send(()).expect("test receiver");
        handle.submit_blocking(batch(vec![]))
    });
    waiting.recv().expect("the worker started");
    queued_then(move |_| {
        assert!(matches!(
            worker.join().expect("the worker does not panic"),
            Err(SubmitError::Closed(_))
        ));
    })
}

fn open_alert(stage: &mut Stage) -> Setup {
    stage
        .handle()
        .alert_blocking(alert())
        .expect("open transport");
    stage.park();
    assert!(stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    let ended = stage.shared.log.borrow().len();
    let applied = stage.shared.close_button.borrow().len();
    settled_then(move |stage| {
        assert_eq!(*stage.shared.log.borrow(), vec!["end sheet"; ended + 1]);
        // Once with the old session's last frame, and once more with the new one's first,
        // after the sheet ended.
        assert_eq!(
            stage.shared.close_button.borrow().split_at(applied).1,
            [true, true]
        );
        // The native answer that ending the sheet produces finds nobody.
        if let Some(answer) = stage.shared.answers.borrow().last() {
            assert!(answer.try_send(0).is_err());
        }
        stage.park();
        assert!(!stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
        assert_eq!(stage.shared.close_button.borrow().last(), Some(&true));
    })
}

fn about_with_a_deferred_alert(stage: &mut Stage) -> Setup {
    stage.cx.dispatch_action(crate::app_menu::About);
    stage.park();
    stage
        .handle()
        .alert_blocking(alert())
        .expect("open transport");
    stage.park();
    let ended = stage.shared.log.borrow().len();
    let prompts = stage.shared.answers.borrow().len();
    settled_then(move |stage| {
        assert_eq!(stage.shared.log.borrow().len(), ended + 1);
        assert_eq!(stage.shared.answers.borrow().len(), prompts);
        assert!(!stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    })
}

fn popover(navigation: PopoverNavigation) -> Vec<Op> {
    vec![
        view(
            NODE,
            Props {
                view: Layer::Popover(PopoverLayer {
                    anchor: PopoverAnchor::Point([points(20.0), points(20.0)]),
                    side: PopoverSide::Bottom,
                    align: PopoverAlign::Start,
                    offset: NonNegative::ZERO,
                    match_width: false,
                    navigation,
                    initial_focus: PopoverInitialFocus::First,
                })
                .into(),
                style: sized(100.0, 80.0).into(),
                ..Props::default()
            },
        ),
        view(OTHER, pressable(sized(80.0, 20.0))),
        append(NODE, OTHER),
        append(0, NODE),
    ]
}

fn open_popover(stage: &mut Stage) -> Setup {
    stage.mount(popover(PopoverNavigation::Tab));
    assert!(stage.read(|surface| surface.renderer.painted_bounds(id(NODE)).is_some()));
    settled()
}

fn open_context_menu(stage: &mut Stage) -> Setup {
    stage.mount(popover(PopoverNavigation::Menu));
    stage.cx.simulate_keystrokes("down");
    assert!(stage.read(|surface| surface.renderer.painted_bounds(id(NODE)).is_some()));
    settled()
}

fn closing_modal(stage: &mut Stage) -> Setup {
    let modal = |open| {
        Layer::Modal(ModalLayer {
            animation: LayerAnimation::Fade,
            open,
        })
    };
    stage.mount(vec![
        view(
            NODE,
            Props {
                view: modal(true).into(),
                ..Props::default()
            },
        ),
        append(0, NODE),
    ]);
    stage.advance(1_000);
    stage.commit(vec![Op::Patch {
        id: id(NODE),
        props: PropsPatch {
            view: Patch::Set(modal(false)).into(),
            ..PropsPatch::default()
        },
    }]);
    assert!(stage.read(|surface| surface.renderer.modal_deadline().is_some()));
    settled()
}

fn open_sheet(stage: &mut Stage) -> Setup {
    stage.mount(vec![
        view(
            NODE,
            Props {
                view: Layer::Sheet(SheetLayer { open: true }).into(),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, NODE),
    ]);
    assert_eq!(stage.shared.close_button.borrow().last(), Some(&false));
    settled()
}

fn input_ops() -> Vec<Op> {
    let mut props = TextInputProps::default();
    *props.props.style = sized(200.0, 30.0);
    props.change_text = true;
    vec![
        Op::Create {
            id: id(NODE),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(0, NODE),
    ]
}

fn composing_input(stage: &mut Stage) -> Setup {
    stage.mount(input_ops());
    stage.down((20.0, 15.0));
    stage.up((20.0, 15.0));
    stage.update(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "compose", Some(7..7), window, cx);
    });
    stage.park();
    assert_eq!(
        stage.read(|surface| surface.session.owner()),
        Some(id(NODE))
    );
    let discarded = stage.shared.discarded.get();
    settled_then(move |stage| {
        assert_eq!(stage.shared.discarded.get(), discarded + 1);
        assert!(!stage.read(|surface| surface.session.resetting()));
        assert_eq!(stage.read(|surface| surface.session.owner()), None);
    })
}

fn blinking_caret(stage: &mut Stage) -> Setup {
    stage.mount(input_ops());
    stage.down((20.0, 15.0));
    stage.up((20.0, 15.0));
    stage.park();
    assert!(stage.read(|surface| surface.renderer.caret_deadline().is_some()));
    settled()
}

fn held_press(stage: &mut Stage) -> Setup {
    stage.down((10.0, 10.0));
    assert!(stage.read(|surface| surface.renderer.pressed().contains(&id(BLOCK))));
    settled()
}

fn stepper(props: StepperProps, style: Style) -> Vec<Op> {
    let mut props = props;
    *props.props.style = style;
    vec![
        Op::Create {
            id: id(NODE),
            kind: Kind::Stepper(Box::new(props)),
        },
        append(0, NODE),
    ]
}

fn held_stepper(stage: &mut Stage) -> Setup {
    stage.mount(stepper(
        StepperProps {
            value_change: true,
            ..StepperProps::default()
        },
        sized(20.0, 26.0),
    ));
    stage.down((10.0, 5.0));
    stage.advance(700);
    assert!(stage.read(|surface| surface.renderer.stepper_deadline().is_some()));
    settled()
}

fn pending_date_digit(stage: &mut Stage) -> Setup {
    stage.mount(stepper(
        StepperProps {
            date: Some(Box::new(DateMode { arrows: true })),
            min: f64::from(dekto_core::MIN_DAY),
            max: f64::from(dekto_core::MAX_DAY),
            default_value: Some(20_000.0),
            value_change: true,
            ..StepperProps::default()
        },
        sized(140.0, 26.0),
    ));
    stage.cx.simulate_keystrokes("tab 1");
    assert!(stage.read(|surface| surface.renderer.date_deadline().is_some()));
    settled()
}

fn held_slider(stage: &mut Stage) -> Setup {
    let mut props = SliderProps::default();
    *props.props.style = sized(140.0, 20.0);
    props.value_change = true;
    stage.mount(vec![
        Op::Create {
            id: id(NODE),
            kind: Kind::Slider(Box::new(props)),
        },
        append(0, NODE),
    ]);
    stage.down((40.0, 10.0));
    stage.cx.simulate_mouse_move(
        point(px(80.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    let calls = stage.calls_of(stage.running());
    assert!(calls.iter().any(|call| call.contains("ValueChange")));
    settled()
}

fn running_animation(stage: &mut Stage) -> Setup {
    let fading = |color| Style {
        background: Some(dekto_core::Color::from(color).into()),
        transition_duration: Some(TransitionDuration::new(500.0).expect("test duration")),
        ..sized(50.0, 50.0)
    };
    stage.mount(vec![
        Op::Create {
            id: id(NODE),
            kind: Kind::ActivityIndicator(Box::new(ActivityIndicatorProps {
                props: styled(sized(20.0, 20.0)),
                ..Default::default()
            })),
        },
        append(0, NODE),
        view(OTHER, styled(fading([255, 0, 0, 255]))),
        append(0, OTHER),
    ]);
    stage.commit(vec![Op::Patch {
        id: id(OTHER),
        props: PropsPatch {
            style: Patch::Set(fading([0, 0, 255, 255]).into()),
            ..PropsPatch::default()
        },
    }]);
    assert!(stage.cx.update(gpui::Window::simulate_next_frame) > 0);
    settled_then(|stage| {
        // Whatever the old frame asked for has run; the new session animates nothing.
        stage.cx.update(gpui::Window::simulate_next_frame);
        assert_eq!(stage.cx.update(gpui::Window::simulate_next_frame), 0);
    })
}

pub(super) fn image(node: u64, value: ImageSource) -> Vec<Op> {
    vec![
        Op::Create {
            id: id(node),
            kind: Kind::Image(Box::new(ImageProps {
                props: styled(sized(32.0, 32.0)),
                source: Arc::new(ImageRequest {
                    request: ImageRequestId::new(1).expect("test request"),
                    value,
                }),
                resize_mode: dekto_core::ResizeMode::Contain,
                load_start: true,
                load: true,
                error: true,
            })),
        },
        append(0, node),
    ]
}

fn loaded_image(stage: &mut Stage) -> Setup {
    stage.mount(image(NODE, ImageSource::Data(PNG.into())));
    let surface = stage.surface();
    let bitmap = stage.cx.update(|window, cx| {
        let bitmap = surface.read(cx).renderer.ready_images_for_test(id(NODE));
        assert!(window.has_image_atlas_entry(&bitmap));
        bitmap
    });
    settled_then(move |stage| {
        stage
            .cx
            .update(|window, _| assert!(!window.has_image_atlas_entry(&bitmap)));
        assert_eq!(Arc::strong_count(&bitmap), 1);
    })
}

/// Decodes started and not finished: their results find no session.
fn decoding_images(stage: &mut Stage) -> Setup {
    stage.update(|surface, _, cx| {
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
    });
    let mut ops = image(NODE, ImageSource::Bundle("a.png".into()));
    ops.extend(image(OTHER, ImageSource::Bundle("b.png".into())));
    ops.extend(image(OTHER + 1, ImageSource::Bundle("waiting.png".into())));
    stage.mount(ops);
    let surface = stage.surface();
    let jobs = stage.update(|surface, _, cx| {
        surface
            .core
            .update(cx, |core, _| core.controlled_images.replace(Vec::new()))
            .expect("controlled loader")
    });
    assert_eq!(jobs.len(), 2);
    let session = stage.running();
    settled_then(move |stage| {
        let calls = stage.calls_of(session);
        for job in &jobs {
            stage.cx.update(|_, cx| {
                surface.update(cx, |surface, cx| {
                    surface.finish_image(
                        job,
                        Ok(dekto_assets::DecodedImage {
                            width: 1,
                            height: 1,
                            bgra: vec![0, 0, 255, 255],
                        }),
                        cx,
                    );
                    assert_eq!(
                        surface
                            .core
                            .read(cx)
                            .controlled_images
                            .as_ref()
                            .map(Vec::len),
                        Some(0)
                    );
                });
            });
        }
        stage.park();
        assert_eq!(stage.calls_of(session), calls);
    })
}

/// Decodes the executor has not run yet when the session is replaced.
fn unstarted_images(stage: &mut Stage) -> Setup {
    stage.update(|surface, _, cx| {
        let ops = image(NODE, ImageSource::Data(PNG.into()));
        surface.apply(batch(ops), cx).expect("valid batch");
    });
    let session = stage.running();
    let calls = stage.calls_of(session);
    queued_then(move |stage| assert_eq!(stage.calls_of(session), calls))
}

fn file_drag(stage: &mut Stage) -> Setup {
    let target = |node| {
        view(
            node,
            Props {
                style: sized(300.0, 200.0).into(),
                view: dekto_core::ViewDeclarations {
                    drop: Some(dekto_core::Drop { files: true }),
                    ..dekto_core::ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            },
        )
    };
    stage.mount(vec![target(NODE), append(0, NODE)]);
    let at = point(px(50.0), px(50.0));
    let enter = |stage: &mut Stage| {
        stage.cx.simulate_event(FileDropEvent::Entered {
            position: at,
            paths: ExternalPaths(vec![std::path::PathBuf::from("/private/photo.png")].into()),
        });
    };
    enter(stage);
    stage
        .cx
        .simulate_event(FileDropEvent::Submit { position: at });
    let session = stage.running();
    assert_eq!(
        stage
            .calls_of(session)
            .iter()
            .filter(|call| call.contains("DropFiles"))
            .count(),
        1
    );
    let surface = stage.surface();
    let files = stage
        .cx
        .update(|_, cx| surface.read(cx).core.read(cx).dropped_files.clone());
    let handle = dekto_core::DroppedFileHandle::new(1).expect("first handle");
    assert!(files.read().expect("no panic").contains(handle));
    enter(stage);
    assert!(stage.read(|surface| surface.renderer.file_dragging()));
    settled_then(move |stage| {
        // A worker that kept the table can no longer resolve a path through it.
        assert!(!files.read().expect("no panic").contains(handle));
        assert!(!stage.read(|surface| surface.renderer.file_dragging()));
        // The drag goes on in the platform; its drop belongs to the new session, which
        // has no drop target.
        stage
            .cx
            .simulate_event(FileDropEvent::Submit { position: at });
        stage.park();
    })
}

fn inactive_window(stage: &mut Stage) -> Setup {
    stage.cx.deactivate_window();
    stage.park();
    settled_then(|stage| {
        assert!(!stage.cx.update(|window, _| window.is_window_active()));
        assert!(!stage.read(|surface| surface.renderer.shows_window_active()));
        crate::headless::activate(&mut stage.cx);
        assert!(stage.read(|surface| surface.renderer.shows_window_active()));
    })
}

fn pending_tooltip(stage: &mut Stage) -> Setup {
    let accessibility = Accessibility {
        tooltip: AccessibilityText::new("Stale".to_owned()).expect("test text"),
        ..Accessibility::default()
    };
    stage.mount(vec![
        view(
            NODE,
            Props {
                style: sized(100.0, 100.0).into(),
                accessibility: Some(Box::new(accessibility)),
                ..Props::default()
            },
        ),
        append(0, NODE),
    ]);
    stage
        .cx
        .simulate_mouse_move(point(px(50.0), px(50.0)), None, Modifiers::default());
    assert!(stage.read(|surface| surface.renderer.tooltip_deadline().is_some()));
    settled_then(|stage| {
        assert!(stage.read(|surface| surface.renderer.shown_tooltip().is_none()));
    })
}

/// A declared bar, title and edited mark, and a later bar waiting for its interval.
fn declared_chrome(stage: &mut Stage) -> Setup {
    let bar = |label: &str| Op::MenuBar {
        root: id(0),
        menu: Some(Box::new(MenuBar {
            app_items: vec![],
            menus: vec![dekto_core::Menu::Custom {
                label: label.into(),
                items: vec![dekto_core::MenuItem::Command {
                    item: MenuItemToken::new(1).expect("test token"),
                    label: "Command".into(),
                    shortcut: None,
                    checked: false,
                    disabled: false,
                }],
            }],
        })),
    };
    stage.advance(250);
    stage.commit(vec![
        bar("File"),
        Op::Window {
            root: id(0),
            title: Some("Stale".into()),
            edited: true,
        },
    ]);
    assert_eq!(stage.menus(), ["Notes", "Edit", "File", "Window"]);
    stage.commit(vec![bar("Later")]);
    let old_item = stage
        .cx
        .cx
        .update(|cx| crate::app_menu::MenuUnboundCommand {
            item: MenuItemToken::new(1).expect("test token"),
            session: cx
                .try_global::<crate::app_menu::CommandTarget>()
                .map(|target| target.session),
        });
    stage.cx.dispatch_action(old_item.clone());
    let session = stage.running();
    assert!(
        stage
            .calls_of(session)
            .iter()
            .any(|call| call.contains("MenuSelect"))
    );
    settled_then(move |stage| {
        // A menu that was open during the replacement still offers the old item.
        stage.cx.dispatch_action(old_item);
        stage.park();
        let running = stage.running();
        assert!(
            stage
                .calls_of(running)
                .iter()
                .all(|call| !call.contains("MenuSelect"))
        );
    })
}

fn pending_environment(stage: &mut Stage) -> Setup {
    // The second change within the interval waits for it.
    stage.cx.simulate_resize(size(px(700.0), px(500.0)));
    stage.advance(100);
    stage.cx.simulate_resize(size(px(800.0), px(600.0)));
    let before = stage.calls_of(stage.running());
    let session = stage.running();
    settled_then(move |stage| {
        assert_eq!(stage.calls_of(session), before);
        stage.cx.simulate_resize(size(px(640.0), px(480.0)));
        stage.advance(100);
        assert!(
            stage
                .calls_of(stage.running())
                .contains(&"environment 640".to_owned())
        );
    })
}

const STATES: [(&str, State); 25] = [
    ("queued commands", queued_commands),
    ("queued failure", queued_failure),
    ("failed batch", failed_batch),
    ("blocked submitter", full_queue_with_a_blocked_submitter),
    ("open alert", open_alert),
    ("About over a deferred alert", about_with_a_deferred_alert),
    ("open popover", open_popover),
    ("open context menu", open_context_menu),
    ("closing modal", closing_modal),
    ("open sheet", open_sheet),
    ("composing input", composing_input),
    ("blinking caret", blinking_caret),
    ("held press", held_press),
    ("held Stepper", held_stepper),
    ("pending date digit", pending_date_digit),
    ("held Slider", held_slider),
    ("running animation", running_animation),
    ("loaded image", loaded_image),
    ("decoding images", decoding_images),
    ("unstarted images", unstarted_images),
    ("file drag", file_drag),
    ("inactive window", inactive_window),
    ("pending tooltip", pending_tooltip),
    ("declared chrome", declared_chrome),
    ("pending environment sample", pending_environment),
];

/// Holds what must be gone once the session it was taken from is replaced.
struct Old {
    session: u32,
    surface: gpui::WeakEntity<Surface>,
    handle: Handle,
    callbacks: std::rc::Weak<()>,
    calls: Vec<String>,
}

impl Old {
    fn of(stage: &mut Stage) -> Self {
        let session = stage.running();
        Self {
            session,
            surface: stage.weak(),
            handle: stage.handle(),
            callbacks: stage
                .shared
                .started
                .borrow()
                .last()
                .map(|started| started.callbacks.clone())
                .expect("a session started"),
            calls: stage.calls_of(session),
        }
    }

    /// [`Old::assert_stopped`], and the surface is gone too.
    fn assert_gone(&self, stage: &Stage, held_by_test: bool) {
        self.assert_stopped(stage);
        if !held_by_test {
            assert!(self.surface.upgrade().is_none(), "the old surface is alive");
        }
    }

    /// Transport refuses, and no callback of the session is alive or was called since.
    fn assert_stopped(&self, stage: &Stage) {
        assert!(matches!(
            self.handle.submit(batch(vec![])),
            Err(SubmitError::Closed(_))
        ));
        assert!(matches!(
            self.handle.submit_blocking(batch(vec![])),
            Err(SubmitError::Closed(_))
        ));
        assert!(matches!(
            self.handle.alert_blocking(alert()),
            Err(AlertSubmitError::Closed(_))
        ));
        assert_eq!(
            clipboard(&self.handle, "late").try_recv(),
            Ok(Err(HostApiError::Stopped))
        );
        assert_eq!(
            link(&self.handle).try_recv(),
            Ok(Err(HostApiError::Stopped))
        );
        self.handle.quit();
        assert_eq!(self.handle.commands.receiver_count(), 0);
        assert_eq!(self.handle.quit.receiver_count(), 0);
        assert!(
            self.callbacks.upgrade().is_none(),
            "a callback of the old session is alive"
        );
        assert_eq!(stage.calls_of(self.session), self.calls);
    }
}

/// Session `number` is ready on a fresh root while the window shows `picture`, and the
/// surface that drew it has nothing that could change it.
fn assert_held(stage: &mut Stage, number: u32, picture: &Picture) {
    assert_eq!(stage.running(), number);
    let held = stage.held().expect("the new session is held");
    stage.cx.update(|_, cx| {
        let surface = held.read(cx);
        assert!(surface.core.read(cx).failed);
        assert!(surface.stepper_timer.key.is_none());
        assert!(surface.date_timer.key.is_none());
        assert!(surface.modal_timer.key.is_none());
        assert!(surface.tooltip_timer.key.is_none());
        assert!(surface.indicator_timer.key.is_none());
        assert!(surface.caret_timer.key.is_none());
        assert!(surface.core.read(cx).menu_timer.is_none());
        assert!(surface.environment.is_none());
        assert!(surface.selection_colors.is_none());
        assert!(!surface.core.read(cx).images.awaits_workers());
        assert!(!surface.session.composing());
    });
    assert_eq!(stage.picture(), *picture);
}

/// The window shows the running session alone, with its chrome at the launch state.
fn assert_fresh(stage: &mut Stage, number: u32, tree: &Tree) {
    assert_eq!(stage.running(), number);
    let viewport = stage.cx.update(|window, _| window.viewport_size());
    {
        let started = stage.shared.started.borrow();
        let last = started.last().expect("a session started");
        assert_eq!(last.root, id(0));
        assert_eq!(last.environment.revision, 0);
        assert_eq!(
            last.environment.window.width.to_bits(),
            f64::from(f32::from(viewport.width)).to_bits()
        );
    }
    stage.read_with(|surface, cx| {
        assert!(!surface.core.read(cx).failed);
        assert_eq!(*surface.tree(cx), *tree);
        assert!(surface.renderer.pressed().is_empty());
        assert!(surface.renderer.stepper_deadline().is_none());
        assert!(surface.renderer.modal_deadline().is_none());
        assert!(surface.renderer.tooltip_deadline().is_none());
        assert!(surface.renderer.caret_deadline().is_none());
        assert!(surface.renderer.date_deadline().is_none());
    });
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window"]);
    assert_eq!(
        stage.menu.window_declarations.borrow().last(),
        Some(&WindowDeclaration {
            title: LAUNCH_TITLE.into(),
            edited: false,
        })
    );
    assert_eq!(stage.shared.close_button.borrow().last(), Some(&true));
    assert_eq!(stage.cx.update(|window, cx| window.focused(cx)), {
        let surface = stage.surface();
        Some(
            stage
                .cx
                .update(|_, cx| surface.read(cx).focus_handle.clone()),
        )
    });
}

/// Input that ends whatever the old session had begun.
fn late_input(stage: &mut Stage) {
    stage.up((10.0, 10.0));
    stage.up((80.0, 10.0));
    stage.cx.simulate_keystrokes("enter escape a 1 tab");
    stage.cx.dispatch_action(crate::app_menu::SelectAll);
    stage.cx.dispatch_action(crate::app_menu::Copy);
}

/// Every kind of input the held frame could react to.
fn input_while_held(stage: &mut Stage) {
    late_input(stage);
    for at in [(10.0, 10.0), (80.0, 12.0)] {
        stage.down(at);
        stage
            .cx
            .simulate_mouse_move(at.position(), None, Modifiers::default());
        stage.cx.simulate_event(ScrollEvent {
            position: at.position(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
            ..ScrollEvent::default()
        });
        stage.up(at);
    }
    stage.cx.simulate_keystrokes("shift-tab down cmd-a cmd-v");
    stage.cx.dispatch_action(crate::app_menu::About);
    stage.cx.update(gpui::Window::simulate_next_frame);
    stage.redraw();
}

#[test]
fn fifty_replacements_in_awkward_states_leave_nothing_behind() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    let mut olds = Vec::new();
    let mut empty_frames = 0;
    for (round, (name, state)) in STATES.into_iter().cycle().take(50).enumerate() {
        println!("replacing in state: {name}");
        let by_commit = round < STATES.len();
        let setup = state(&mut stage);
        let mut old = Old::of(&mut stage);
        let picture = stage.picture();
        let number = if setup.now {
            let number = stage.replace_now()?;
            stage.park();
            number
        } else {
            // What an alert's end or a deactivation posts before the replacement is due.
            old.calls = stage.calls_of(old.session);
            stage.replace()
        };
        old.assert_stopped(&stage);
        assert_held(&mut stage, number, &picture);
        let prompts = stage.shared.answers.borrow().len();
        input_while_held(&mut stage);
        stage.advance(1_900);
        old.assert_stopped(&stage);
        assert_held(&mut stage, number, &picture);
        assert_eq!(stage.shared.answers.borrow().len(), prompts);
        assert_eq!(stage.calls_of(number), Vec::<String>::new());

        let before = if by_commit {
            stage.handle().submit(first_batch())?;
            stage.park();
            empty_frames += stage.empty_frames();
            assert_eq!(stage.calls_of(number), ["applied 2"]);
            old.assert_gone(&stage, name == "decoding images");
            assert_fresh(&mut stage, number, &first_tree());
            stage.advance(10_000);
            assert_eq!(stage.calls_of(number), ["applied 2"]);
            (setup.after)(&mut stage);
            0
        } else {
            stage.advance(100);
            // The state that keeps a strong handle to call the old surface late says so.
            old.assert_gone(&stage, name == "decoding images");
            assert_fresh(&mut stage, number, &rooted_tree());
            late_input(&mut stage);
            stage.advance(10_000);
            assert_eq!(stage.calls_of(number), Vec::<String>::new());
            assert_fresh(&mut stage, number, &rooted_tree());
            (setup.after)(&mut stage);
            let before = stage.calls_of(number).len();
            stage.handle().submit(first_batch())?;
            stage.park();
            assert_eq!(stage.calls_of(number).split_at(before).1, ["applied 2"]);
            before
        };
        old.assert_gone(&stage, false);
        assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
        stage.down((10.0, 10.0));
        stage.up((10.0, 10.0));
        stage.park();
        assert!(
            stage
                .calls_of(number)
                .split_at(before)
                .1
                .iter()
                .any(|call| call.contains("Press")),
            "the new session receives input"
        );
        olds.push(old);
    }
    for old in &olds {
        old.assert_gone(&stage, false);
    }
    assert_eq!(empty_frames, 0);
    let last = stage.running();
    assert_eq!(last, 51);
    assert!(stage.shared.refused.borrow().is_empty());
    assert!(!stage.shared.log.borrow().contains(&"quit"));
    let known: Vec<Call> = stage.shared.calls.borrow().clone();
    assert!(known.iter().all(|call| (1..=last).contains(&call.session)));
    Ok(())
}

/// A replacement closes the windows the replaced session opened beside its main window,
/// before the new session is ready, without quitting and without telling the old
/// session, while the main window holds the old session's last frame; a refused
/// replacement leaves them open (mw-6b).
#[test]
fn a_replacement_closes_the_replaced_session_s_windows_beside_the_main_one() -> TestResult {
    use super::windows::{SECOND, second_window};
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.commit(second_window());
    assert_eq!(stage.cx.cx.windows().len(), 2);
    let main = stage.surface();
    let beside = stage.cx.update(|_, cx| {
        let core = main.read(cx).core.read(cx);
        core.windows
            .surface(id(SECOND))
            .map(|surface| surface.downgrade())
    });
    drop(main);
    let beside = beside.ok_or("the window opened")?;

    let scale = stage.cx.update(|window, _| window.scale_factor());
    stage.cx.update(|window, _| window.set_scale_factor(0.0));
    stage.replace();
    assert_eq!(stage.shared.refused.borrow().len(), 1);
    assert_eq!(stage.cx.cx.windows().len(), 2);
    stage.cx.update(|window, _| window.set_scale_factor(scale));
    stage.redraw();
    stage.park();

    let old = Old::of(&mut stage);
    let picture = stage.picture();
    let number = stage.replace();
    assert_eq!(stage.cx.cx.windows().len(), 1);
    assert!(beside.upgrade().is_none(), "the window's surface is gone");
    old.assert_stopped(&stage);
    assert_held(&mut stage, number, &picture);
    assert!(!stage.shared.log.borrow().contains(&"quit"));

    // The new session starts with its main window alone and opens its own.
    let mut ops = first_batch().ops;
    ops.extend(second_window());
    stage.commit(ops);
    old.assert_gone(&stage, false);
    assert_eq!(stage.cx.cx.windows().len(), 2);
    Ok(())
}
