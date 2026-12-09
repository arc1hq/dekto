//! Controlled completions exercise the production commit and completion paths.
use super::{fixtures::*, *};
use crate::dropped_files::DropPayload;
use crate::image_loading::{Admission, Job, Scheduler, error_code, load, load_with_dropped};
use dekto_assets::{AssetRoot, DecodedImage, LoadError, Roots};
use dekto_core::{
    ImageErrorCode, ImageProps, ImageRequest, ImageRequestId, ImageSource, Patch, PropsPatch,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

/// A fresh directory under the system temp dir, removed on drop, granted as an assets root.
pub(super) struct TestRoot(pub(super) std::path::PathBuf);

impl TestRoot {
    pub(super) fn new() -> Result<Self, Box<dyn Error>> {
        let path = std::env::temp_dir().join(format!(
            "dekto-image-root-{}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub(super) fn roots(&self) -> Result<Arc<Roots>, LoadError> {
        Ok(Arc::new(Roots {
            assets: Some(AssetRoot::new(&self.0)?),
            files: None,
        }))
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn source(request: u64, value: ImageSource) -> ImageRequest {
    ImageRequest {
        request: ImageRequestId::new(request).expect("test request"),
        value,
    }
}

fn create(node: u64, value: ImageSource, subscribed: bool) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Image(Box::new(ImageProps {
            props: styled(sized(32.0, 32.0)),
            source: Arc::new(source(1, value)),
            resize_mode: dekto_core::ResizeMode::Contain,
            load_start: subscribed,
            load: subscribed,
            error: subscribed,
        })),
    }
}

fn replace(request: u64, path: &str) -> Op {
    Op::Patch {
        id: id(65536),
        props: PropsPatch {
            image: Some(Box::new(dekto_core::ImagePatch {
                source: Patch::Set(source(request, ImageSource::Bundle(path.into()))),
                ..Default::default()
            })),
            ..Default::default()
        },
    }
}

fn take(cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Surface>) -> Vec<Job> {
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                std::mem::take(core.controlled_images.as_mut().expect("controlled loader"))
            })
        })
    })
}

fn finish(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    job: &Job,
    result: Result<DecodedImage, LoadError>,
) {
    cx.update(|_, cx| view.update(cx, |surface, cx| surface.finish_image(job, result, cx)));
}

fn decoded() -> DecodedImage {
    DecodedImage {
        width: 1,
        height: 1,
        bgra: vec![0, 0, 255, 255],
    }
}

#[test]
fn real_png_data_and_sanitized_errors_reach_surface() -> TestResult {
    let root = TestRoot::new()?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 0, 0, 255]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)?;
    std::fs::write(root.0.join("red.png"), png.into_inner())?;
    std::fs::write(root.0.join("bad.png"), b"not an image")?;
    // Known one-pixel PNG; the real loader validates its MIME, base64 and bitmap.
    let data = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    for (value, expected) in [
        (ImageSource::Bundle("red.png".into()), None),
        (ImageSource::Data(data.into()), None),
        (
            ImageSource::Bundle("missing-secret-path.png".into()),
            Some(dekto_core::ImageErrorCode::NotFound),
        ),
        (
            ImageSource::Bundle("../secret-path.png".into()),
            Some(dekto_core::ImageErrorCode::Denied),
        ),
        (
            ImageSource::Bundle("bad.png".into()),
            Some(dekto_core::ImageErrorCode::UnsupportedFormat),
        ),
        (
            ImageSource::File("red.png".into()),
            Some(dekto_core::ImageErrorCode::Denied),
        ),
    ] {
        let events = Rc::new(RefCell::new(Vec::new()));
        let output = events.clone();
        let mut app = TestAppContext::single();
        let roots = root.roots()?;
        let (view, cx) = app.add_active_window_view(|window, cx| {
            let surface = surface(
                Rc::new(move |event| output.borrow_mut().push(event)),
                window,
                cx,
            );
            surface
                .core
                .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
            surface
                .core
                .update(cx, |core, _| core.image_roots = Some(roots.clone()));
            surface
        });
        commit(
            cx,
            &view,
            vec![create(65536, value, true), append(0, 65536)],
        )?;
        let job = take(cx, &view).pop().ok_or("missing decode")?;
        // A real worker thread, joined before explicitly releasing completion: no sleeps.
        let result = std::thread::spawn({
            let job = job.clone();
            move || load(&job, Some(&roots))
        })
        .join()
        .map_err(|_| "worker panic")?;
        finish(cx, &view, &job, result);
        let events = events.borrow();
        assert!(matches!(
            events.first().map(|event| &event.kind),
            Some(EventKind::ImageLoadStart { .. })
        ));
        if let Some(code) = expected {
            assert!(
                matches!(events.last().map(|event| &event.kind), Some(EventKind::ImageError { code: actual, .. }) if *actual == code),
                "{events:?}"
            );
            assert!(!format!("{events:?}").contains("secret-path"));
        } else {
            assert!(
                matches!(
                    events.last().map(|event| &event.kind),
                    Some(EventKind::ImageLoad { .. })
                ),
                "{events:?}"
            );
            cx.update(|window, _| assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1));
        }
    }
    Ok(())
}

#[test]
fn superseded_destroyed_unsubscribed_and_failed_commits() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface
    });
    commit(
        cx,
        &view,
        vec![
            create(65536, ImageSource::Bundle("a.png".into()), true),
            append(0, 65536),
        ],
    )?;
    let first = take(cx, &view).pop().ok_or("missing A")?;
    commit(cx, &view, vec![replace(2, "b.png")])?;
    let second = take(cx, &view).pop().ok_or("missing B")?;
    commit(cx, &view, vec![replace(3, "a.png")])?;
    assert!(take(cx, &view).is_empty());
    events.borrow_mut().clear();
    finish(cx, &view, &first, Ok(decoded()));
    assert!(take(cx, &view).is_empty());
    // Request 3 joined the original A decode; its identity, rather than the
    // original leader's obsolete request, receives the completion.
    assert!(
        matches!(events.borrow().last().map(|event| &event.kind), Some(EventKind::ImageLoad { request, .. }) if request.get() == 3)
    );
    finish(cx, &view, &second, Ok(decoded()));
    assert!(
        matches!(events.borrow().last().map(|event| &event.kind), Some(EventKind::ImageLoad { request, .. }) if request.get() == 3)
    );
    commit(cx, &view, vec![replace(4, "c.png")])?;
    let destroyed = take(cx, &view).pop().ok_or("missing fourth request")?;
    commit(
        cx,
        &view,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Destroy { id: id(65536) },
        ],
    )?;
    events.borrow_mut().clear();
    finish(cx, &view, &destroyed, Ok(decoded()));
    assert!(events.borrow().is_empty());
    commit(
        cx,
        &view,
        vec![create(65537, ImageSource::Bundle("a.png".into()), false)],
    )?;
    assert!(
        take(cx, &view).is_empty(),
        "unsubscribed remount hits cached A"
    );
    assert!(events.borrow().is_empty());
    assert!(
        commit(
            cx,
            &view,
            vec![
                create(65538, ImageSource::Bundle("a.png".into()), true),
                append(99999, 65538)
            ]
        )
        .is_err()
    );
    assert!(take(cx, &view).is_empty());
    assert!(events.borrow().is_empty());
    Ok(())
}

#[test]
fn two_active_sixty_four_pending_fifo_and_newest_rejected() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface
    });
    // Separate commits establish a deterministic FIFO independent of change-set order.
    for node in 65536..65603 {
        commit(
            cx,
            &view,
            vec![create(
                node,
                ImageSource::Bundle(format!("{node}.png")),
                true,
            )],
        )?;
    }
    let jobs = take(cx, &view);
    assert_eq!(jobs.len(), 2);
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|event| matches!(event.kind, EventKind::ImageLoadStart { .. }))
            .count(),
        2
    );
    assert!(
        matches!(events.borrow().last(), Some(Event { node, kind: EventKind::ImageError { code: dekto_core::ImageErrorCode::ResourceLimit, .. } }) if *node == id(65602))
    );
    finish(
        cx,
        &view,
        jobs.first().ok_or("first active")?,
        Ok(decoded()),
    );
    assert_eq!(
        take(cx, &view).first().ok_or("third now starts")?.node,
        id(65538)
    );
    Ok(())
}

#[test]
fn production_executor_loads_hidden_image_and_reveal_keeps_pixels() -> TestResult {
    let root = TestRoot::new()?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 0, 0, 255]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)?;
    std::fs::write(root.0.join("red.png"), png.into_inner())?;
    let roots = root.roots()?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.image_roots = Some(roots));
        surface
    });
    commit(
        cx,
        &view,
        vec![
            create(65536, ImageSource::Bundle("red.png".into()), true),
            Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..Default::default()
                },
            },
            append(0, 65536),
        ],
    )?;
    cx.run_until_parked();
    assert!(matches!(
        events.borrow().last().map(|event| &event.kind),
        Some(EventKind::ImageLoad { .. })
    ));
    cx.update(|window, _| assert!(window.rendered_scene().polychrome_sprites.is_empty()));
    events.borrow_mut().clear();
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..Default::default()
            },
        }],
    )?;
    cx.run_until_parked();
    assert!(events.borrow().is_empty());
    cx.update(|window, _| assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1));
    Ok(())
}

#[test]
fn production_executor_without_asset_grant_decodes_data_and_denies_paths() -> TestResult {
    let data = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    for roots in [None, Some(Arc::new(Roots::default()))] {
        for value in [
            ImageSource::Data(data.into()),
            ImageSource::Bundle("logo.png".into()),
            ImageSource::File("logo.png".into()),
        ] {
            let is_data = matches!(&value, ImageSource::Data(_));
            let events = Rc::new(RefCell::new(Vec::new()));
            let output = events.clone();
            let mut app = TestAppContext::single();
            let (view, cx) = app.add_active_window_view(|window, cx| {
                let surface = surface(
                    Rc::new(move |event| output.borrow_mut().push(event)),
                    window,
                    cx,
                );
                surface
                    .core
                    .update(cx, |core, _| core.image_roots = roots.clone());
                surface
            });
            commit(
                cx,
                &view,
                vec![create(65536, value, true), append(0, 65536)],
            )?;
            cx.run_until_parked();
            let events = events.borrow();
            assert!(matches!(
                events.first().map(|event| &event.kind),
                Some(EventKind::ImageLoadStart { .. })
            ));
            if is_data {
                assert!(matches!(
                    events.last().map(|event| &event.kind),
                    Some(EventKind::ImageLoad {
                        width,
                        height,
                        ..
                    }) if u32::from(*width) == 1 && u32::from(*height) == 1
                ));
                cx.update(|window, _| {
                    assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1);
                });
            } else {
                assert!(matches!(
                    events.last().map(|event| &event.kind),
                    Some(EventKind::ImageError {
                        code: dekto_core::ImageErrorCode::Denied,
                        ..
                    })
                ));
                cx.update(|window, _| {
                    assert!(window.rendered_scene().polychrome_sprites.is_empty());
                });
            }
        }
    }
    Ok(())
}

#[test]
fn dedup_and_cache_hits_have_independent_lifecycle_sequences() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface
    });
    commit(
        cx,
        &view,
        vec![
            create(65536, ImageSource::Bundle("shared".into()), true),
            append(0, 65536),
            create(65537, ImageSource::Bundle("shared".into()), true),
            append(0, 65537),
        ],
    )?;
    let jobs = take(cx, &view);
    assert_eq!(jobs.len(), 1);
    finish(
        cx,
        &view,
        jobs.first().ok_or("shared decode")?,
        Ok(decoded()),
    );
    for node in [65536, 65537] {
        let kinds: Vec<_> = events
            .borrow()
            .iter()
            .filter(|event| event.node == id(node))
            .map(|event| event.kind.clone())
            .collect();
        assert!(matches!(
            kinds.as_slice(),
            [
                EventKind::ImageLoadStart { .. },
                EventKind::ImageLoad { .. }
            ]
        ));
        commit(
            cx,
            &view,
            vec![
                Op::Remove {
                    parent: id(0),
                    child: id(node),
                },
                Op::Destroy { id: id(node) },
            ],
        )?;
    }
    events.borrow_mut().clear();
    commit(
        cx,
        &view,
        vec![
            create(65538, ImageSource::Bundle("shared".into()), true),
            append(0, 65538),
        ],
    )?;
    assert!(take(cx, &view).is_empty());
    let kinds: Vec<_> = events
        .borrow()
        .iter()
        .map(|event| event.kind.clone())
        .collect();
    assert!(matches!(
        kinds.as_slice(),
        [
            EventKind::ImageLoadStart { .. },
            EventKind::ImageLoad { .. }
        ]
    ));
    Ok(())
}

#[test]
fn eviction_defers_actual_atlas_drop_until_after_current_update() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface.core.update(cx, |core, _| core.images.set_budget(4));
        surface
    });
    commit(
        cx,
        &view,
        vec![
            super::fixtures::view(65536, styled(sized(32.0, 32.0))),
            create(65537, ImageSource::Bundle("a".into()), true),
            append(65536, 65537),
            append(0, 65536),
        ],
    )?;
    let first = take(cx, &view).pop().ok_or("first decode")?;
    finish(cx, &view, &first, Ok(decoded()));
    let bitmap = cx.update(|window, cx| {
        let ready = view.read(cx).renderer.ready_images_for_test(id(65537));
        assert!(window.has_image_atlas_entry(&ready));
        ready
    });
    commit(
        cx,
        &view,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Destroy { id: id(65536) },
        ],
    )?;
    commit(
        cx,
        &view,
        vec![
            create(65538, ImageSource::Bundle("b".into()), true),
            append(0, 65538),
        ],
    )?;
    let second = take(cx, &view).pop().ok_or("second decode")?;
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            surface.finish_image(&second, Ok(decoded()), cx);
            assert_eq!(
                surface.core.read(cx).images.drops.get(),
                0,
                "drop cannot run inside assembly update"
            );
        });
        assert!(window.has_image_atlas_entry(&bitmap));
    });
    cx.update(|window, cx| {
        assert_eq!(view.read(cx).core.read(cx).images.drops.get(), 1);
        assert!(!window.has_image_atlas_entry(&bitmap));
        assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1);
    });
    Ok(())
}

#[test]
fn negative_hit_skips_worker_and_reports_same_error() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface
    });
    commit(
        cx,
        &view,
        vec![create(65536, ImageSource::Bundle("missing".into()), true)],
    )?;
    let first = take(cx, &view).pop().ok_or("first decode")?;
    finish(cx, &view, &first, Err(LoadError::BundleDenied));
    events.borrow_mut().clear();
    commit(
        cx,
        &view,
        vec![create(65537, ImageSource::Bundle("missing".into()), true)],
    )?;
    assert!(take(cx, &view).is_empty());
    let kinds: Vec<_> = events
        .borrow()
        .iter()
        .map(|event| event.kind.clone())
        .collect();
    assert!(matches!(
        kinds.as_slice(),
        [
            EventKind::ImageLoadStart { .. },
            EventKind::ImageError {
                code: dekto_core::ImageErrorCode::Denied,
                ..
            }
        ]
    ));
    Ok(())
}

#[test]
fn detached_live_image_keeps_pixels_and_non_image_commits_do_no_bookkeeping() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(Rc::new(|_| {}), window, cx);
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface.core.update(cx, |core, _| core.images.set_budget(4));
        surface
    });
    commit(
        cx,
        &view,
        vec![
            super::fixtures::view(65536, styled(sized(32.0, 32.0))),
            create(65537, ImageSource::Bundle("a".into()), true),
            append(65536, 65537),
            append(0, 65536),
        ],
    )?;
    let first = take(cx, &view).pop().ok_or("first decode")?;
    finish(cx, &view, &first, Ok(decoded()));
    let (bitmap, bookkeeping) = cx.update(|_, cx| {
        let surface = view.read(cx);
        (
            surface.renderer.ready_images_for_test(id(65537)),
            surface.core.read(cx).images.bookkeeping,
        )
    });
    commit(
        cx,
        &view,
        vec![Op::Remove {
            parent: id(0),
            child: id(65536),
        }],
    )?;
    cx.update(|_, cx| assert_eq!(view.read(cx).core.read(cx).images.bookkeeping, bookkeeping));
    // A detached live source still consumes the entire resident budget.
    commit(
        cx,
        &view,
        vec![create(65538, ImageSource::Bundle("b".into()), true)],
    )?;
    let second = take(cx, &view).pop().ok_or("second decode")?;
    finish(cx, &view, &second, Ok(decoded()));
    let before_reattach = cx.update(|_, cx| view.read(cx).core.read(cx).images.bookkeeping);
    assert!(before_reattach > bookkeeping);
    commit(cx, &view, vec![append(0, 65536)])?;
    assert!(take(cx, &view).is_empty());
    cx.update(|window, cx| {
        let surface = view.read(cx);
        assert_eq!(surface.core.read(cx).images.bookkeeping, before_reattach);
        assert_eq!(surface.core.read(cx).images.drops.get(), 0);
        assert!(Arc::ptr_eq(
            &bitmap,
            &surface.renderer.ready_images_for_test(id(65537))
        ));
        assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1);
    });
    // A View-only mount exercises creation and structural changes without Image work.
    commit(
        cx,
        &view,
        vec![
            super::fixtures::view(65539, Props::default()),
            append(0, 65539),
        ],
    )?;
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).core.read(cx).images.bookkeeping,
            before_reattach
        );
    });
    Ok(())
}

#[test]
fn image_scan_skips_non_image_mounts_and_loads_images_in_large_subtrees() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        let surface = surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        );
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
        surface
    });
    let mut ops = vec![super::fixtures::view(65536, Props::default())];
    for node in 65537..70537 {
        ops.push(super::fixtures::view(node, Props::default()));
        ops.push(append(65536, node));
    }
    ops.push(append(0, 65536));
    commit(cx, &view, ops)?;
    cx.update(|_, cx| assert_eq!(view.read(cx).core.read(cx).image_kind_reads, 0));
    assert!(take(cx, &view).is_empty());

    // A transient Image must not schedule work or leave an identity to read.
    commit(
        cx,
        &view,
        vec![
            create(70537, ImageSource::Bundle("transient.png".into()), true),
            Op::Destroy { id: id(70537) },
        ],
    )?;
    cx.update(|_, cx| assert_eq!(view.read(cx).core.read(cx).image_kind_reads, 0));
    assert!(take(cx, &view).is_empty());
    assert!(events.borrow().is_empty());

    // The Image shares its commit with a large newly created subtree.
    let mut ops = vec![super::fixtures::view(70538, Props::default())];
    for node in 70539..75539 {
        ops.push(super::fixtures::view(node, Props::default()));
        ops.push(append(70538, node));
    }
    ops.extend([
        create(75539, ImageSource::Bundle("live.png".into()), true),
        append(75538, 75539),
        append(0, 70538),
    ]);
    commit(cx, &view, ops)?;
    let jobs = take(cx, &view);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs.first().ok_or("missing Image load")?.node, id(75539));
    assert!(matches!(
        events.borrow().last().map(|event| &event.kind),
        Some(EventKind::ImageLoadStart { .. })
    ));
    cx.update(|_, cx| assert_eq!(view.read(cx).core.read(cx).image_kind_reads, 5002));
    Ok(())
}

#[test]
fn production_worker_loads_dropped_image_without_file_roots() -> TestResult {
    let root = TestRoot::new()?;
    let path = root.0.join("dropped.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])).save(&path)?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| output.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let handle = cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            let payload = surface
                .core
                .read(cx)
                .dropped_files
                .write()
                .expect("test table lock")
                .payload(
                    &[path],
                    point(px(0.0), px(0.0)),
                    &surface.core.read(cx).clipboard.policy,
                )
                .expect("fixture admitted");
            payload.files.first().expect("fixture file").handle
        })
    });
    commit(
        cx,
        &view,
        vec![
            create(65536, ImageSource::Dropped(handle), true),
            append(0, 65536),
        ],
    )?;
    cx.run_until_parked();
    assert!(matches!(
        events.borrow().last().map(|event| &event.kind),
        Some(EventKind::ImageLoad { .. })
    ));
    cx.update(|window, _| assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1));
    Ok(())
}

#[test]
fn an_image_needs_its_handles_read_right() -> TestResult {
    let root = TestRoot::new()?;
    let path = root.0.join("saved.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])).save(&path)?;
    let grants = crate::dropped_files::Shared::default();
    let target = grants
        .write()
        .expect("test table lock")
        .admit_save(&path, false)
        .expect("fixture admitted")
        .handle;
    let job = Job {
        node: id(65536),
        source: Arc::new(source(1, ImageSource::Dropped(target))),
    };
    let mut scheduler = Scheduler::default();
    // A save target is write only until a write to it succeeds (DLG-1).
    assert!(matches!(
        scheduler.admit_with_dropped(job.clone(), &grants),
        Ok(Admission::Hit(_, Err(ImageErrorCode::Denied)))
    ));
    let refused = load_with_dropped(&job, None, &grants).expect_err("write only");
    assert_eq!(error_code(&refused), ImageErrorCode::Denied);
    assert!(!refused.to_string().contains("saved"));
    // The refusal was not cached, so the handle loads once it may be read.
    grants
        .write()
        .expect("test table lock")
        .record_write(target);
    assert!(matches!(
        scheduler.admit_with_dropped(job.clone(), &grants),
        Ok(Admission::Work(_))
    ));
    let decoded = load_with_dropped(&job, None, &grants)?;
    assert_eq!((decoded.width, decoded.height), (1, 1));
    Ok(())
}
