// Test fixtures deliberately index bounded expected payloads and unwrap setup failures.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::image_loading::{Job, error_code, load_with_dropped};
use gpui::{point, px};
use tansy_core::{ImageErrorCode, ImageRequest, ImageRequestId, ImageSource, NodeId};

fn paths(count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|index| format!("/private/{index}.png").into())
        .collect()
}

fn payload(table: &mut Table, paths: &[PathBuf], reveal: bool) -> DropFiles {
    table
        .payload(
            paths,
            point(px(12.0), px(34.0)),
            &HostApiPolicy {
                reveal_dropped_paths: reveal,
                ..Default::default()
            },
        )
        .unwrap_or_else(|| unreachable!("fixture admits a drop"))
}

#[test]
fn caps_preserve_prefix_total_and_disclosure_policy() {
    let mut table = Table::default();
    let drop = payload(&mut table, &paths(300), false);
    assert_eq!(drop.total, 300);
    assert_eq!(drop.files.len(), MAX_DROP_FILES);
    assert_eq!(drop.files[0].name, "0.png");
    assert!(drop.files.iter().all(|file| file.path.is_none()));
    assert_eq!(
        payload(&mut table, &paths(1), true).files[0]
            .path
            .as_deref(),
        Some("/private/0.png")
    );
    for invalid in [
        format!("/{}", "é".repeat(MAX_DROP_NAME_BYTES / 2 + 1)),
        format!("/{}/a", "x/".repeat(MAX_DROP_PATH_BYTES / 2)),
        "/private/nu\0l.png".into(),
        "/".into(),
    ] {
        let offered = ["/first.png".into(), invalid.into(), "/last.png".into()];
        let drop = payload(&mut table, &offered, true);
        assert_eq!(drop.total, 3);
        assert_eq!(drop.files.len(), 1);
    }
    let name = "é".repeat(MAX_DROP_NAME_BYTES / 2);
    let drop = payload(&mut table, &[format!("/{name}").into()], false);
    assert_eq!(drop.files[0].name.len(), MAX_DROP_NAME_BYTES);
    let long = format!("/{}/a.png", "dir/".repeat(900));
    let offered = vec![long.into(); 256];
    let drop = payload(&mut table, &offered, true);
    let entry_bytes = drop.files[0].name.len() + drop.files[0].path.as_ref().map_or(0, String::len);
    assert_eq!(drop.files.len(), MAX_DROP_BYTES / entry_bytes);
    assert_eq!(drop.total, 256);
    assert!(drop.is_valid());
    let exact_path = format!("/{}/x", "d".repeat(MAX_DROP_PATH_BYTES - 3));
    assert_eq!(
        payload(&mut table, &[exact_path.into()], true).files[0]
            .path
            .as_ref()
            .map(String::len),
        Some(MAX_DROP_PATH_BYTES)
    );
}

#[test]
fn handles_are_monotonic_and_eviction_removes_whole_drops() {
    let mut table = Table::default();
    let oldest = payload(&mut table, &paths(3), false);
    for _ in 0..15 {
        payload(&mut table, &paths(256), false);
    }
    let middle = payload(&mut table, &paths(253), false);
    assert_eq!(table.paths.len(), MAX_DROP_HANDLES);
    let newest = payload(&mut table, &paths(1), false);
    assert_eq!(newest.files[0].handle.get(), 4097);
    assert!(
        oldest
            .files
            .iter()
            .all(|file| table.resolve(file.handle).is_none())
    );
    assert!(
        middle
            .files
            .iter()
            .all(|file| table.resolve(file.handle).is_some())
    );
    assert_eq!(table.paths.len(), MAX_DROP_HANDLES - 2);
    table.next = Some(u32::MAX);
    let final_drop = payload(&mut table, &paths(2), false);
    assert_eq!(final_drop.files.len(), 1);
    assert_eq!(final_drop.files[0].handle.get(), u32::MAX);
    assert!(
        table
            .payload(
                &paths(1),
                point(px(0.0), px(0.0)),
                &HostApiPolicy::default()
            )
            .is_none()
    );
}

#[test]
fn policy_and_invalid_coordinates_admit_no_authority() {
    let mut table = Table::default();
    let denied = HostApiPolicy {
        file_drops: false,
        ..Default::default()
    };
    assert!(
        table
            .payload(&paths(1), point(px(0.0), px(0.0)), &denied)
            .is_none()
    );
    for coordinate in [f32::NAN, f32::INFINITY, 16_777_218.0] {
        assert!(
            table
                .payload(
                    &paths(1),
                    point(px(coordinate), px(0.0)),
                    &HostApiPolicy::default()
                )
                .is_none()
        );
    }
    assert!(table.paths.is_empty());
    assert_eq!(table.next, Some(1));
}

#[test]
fn dropped_image_loads_and_evicted_or_unknown_handles_are_not_found()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::temp_dir().join(format!("tansy-dndf3-image-{}", std::process::id()));
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("fixture.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])).save(&path)?;
    let shared = Shared::default();
    let dropped = payload(&mut shared.write().unwrap(), &[path], false);
    let job = Job {
        node: NodeId::new(65536)?,
        source: Arc::new(ImageRequest {
            request: ImageRequestId::new(1)?,
            value: ImageSource::Dropped(dropped.files[0].handle),
        }),
    };
    let decoded = load_with_dropped(&job, None, &shared)?;
    assert_eq!((decoded.width, decoded.height), (1, 1));
    assert_eq!(decoded.bgra, [0, 0, 255, 255]);
    for _ in 0..16 {
        payload(&mut shared.write().unwrap(), &paths(256), false);
    }
    let error = load_with_dropped(&job, None, &shared).unwrap_err();
    assert_eq!(error_code(&error), ImageErrorCode::NotFound);
    assert!(!error.to_string().contains("fixture"));
    let unknown = Job {
        source: Arc::new(ImageRequest {
            request: job.source.request,
            value: ImageSource::Dropped(DroppedFileHandle::new(u32::MAX).unwrap()),
        }),
        ..job
    };
    assert_eq!(
        error_code(&load_with_dropped(&unknown, None, &shared).unwrap_err()),
        ImageErrorCode::NotFound
    );
    std::fs::remove_dir_all(directory)?;
    Ok(())
}

#[test]
fn cache_cannot_resurrect_evicted_handles_or_poison_future_handles() {
    use crate::image_loading::{Admission, Scheduler};
    let shared = Shared::default();
    let mut scheduler = Scheduler::default();
    let job = Job {
        node: NodeId::new(65536).unwrap(),
        source: Arc::new(ImageRequest {
            request: ImageRequestId::new(1).unwrap(),
            value: ImageSource::Dropped(DroppedFileHandle::new(1).unwrap()),
        }),
    };
    assert!(matches!(
        scheduler.admit_with_dropped(job.clone(), &shared),
        Ok(Admission::Hit(_, Err(ImageErrorCode::NotFound)))
    ));
    payload(&mut shared.write().unwrap(), &paths(1), false);
    assert!(matches!(
        scheduler.admit_with_dropped(job.clone(), &shared),
        Ok(Admission::Work(_))
    ));
    scheduler.finish(&job, Err(ImageErrorCode::Decode));
    scheduler.complete();
    scheduler.retire(job.node);
    for _ in 0..16 {
        payload(&mut shared.write().unwrap(), &paths(256), false);
    }
    let remounted = Job {
        node: NodeId::new(65537).unwrap(),
        ..job
    };
    assert!(matches!(
        scheduler.admit_with_dropped(remounted, &shared),
        Ok(Admission::Hit(_, Err(ImageErrorCode::NotFound)))
    ));
}
