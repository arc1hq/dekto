use super::*;
use tansy_core::{ImageRequestId, ImageSource};

fn job(node: u64, path: &str) -> Job {
    Job {
        node: NodeId::new(node).unwrap(),
        source: Arc::new(ImageRequest {
            request: ImageRequestId::new(1).unwrap(),
            value: ImageSource::Bundle(path.into()),
        }),
    }
}

fn bitmap() -> CachedImage {
    CachedImage {
        ready: crate::retained::image::ReadyImage::from_bgra(1, 1, vec![0; 4]).unwrap(),
        width: 1.try_into().unwrap(),
        height: 1.try_into().unwrap(),
    }
}

fn admit(cache: &mut Scheduler, job: &Job) -> Admission {
    cache
        .admit(job.clone())
        .unwrap_or_else(|_| unreachable!("test admission"))
}

#[test]
fn equality_includes_source_authority_and_full_value() {
    let bundle = job(1, "a");
    let mut file = bundle.clone();
    file.source = Arc::new(ImageRequest {
        request: file.source.request,
        value: ImageSource::File("a".into()),
    });
    assert!(Key(bundle.source.clone()) != Key(file.source));
    assert!(Key(bundle.source) != Key(job(2, "b").source));
}

#[test]
fn shared_decode_and_remount_reuse_exact_bitmap() {
    let mut cache = Scheduler::default();
    let first = job(1, "a");
    let second = job(2, "a");
    assert!(matches!(admit(&mut cache, &first), Admission::Work(_)));
    cache.started(&first);
    assert!(matches!(admit(&mut cache, &second), Admission::Started(_)));
    assert_eq!(cache.executing, 1);
    let deliveries = cache.finish(&first, Ok(bitmap()));
    assert_eq!(deliveries.len(), 2);
    let first_ready = &deliveries
        .first()
        .expect("two deliveries")
        .1
        .as_ref()
        .unwrap()
        .ready;
    let second_ready = &deliveries
        .get(1)
        .expect("two deliveries")
        .1
        .as_ref()
        .unwrap()
        .ready;
    assert!(Arc::ptr_eq(&first_ready.bitmap, &second_ready.bitmap));
    cache.complete();
    cache.retire(first.node);
    cache.retire(second.node);
    assert!(matches!(
        admit(&mut cache, &job(3, "a")),
        Admission::Hit(_, Ok(_))
    ));
    assert_eq!(cache.executing, 0);
    assert_eq!(cache.bytes, 4);
}

#[test]
fn lru_byte_accounting_and_all_pinned_limit() {
    let mut cache = Scheduler::default();
    cache.set_budget(8);
    let first = job(1, "a");
    let second = job(2, "b");
    let third = job(3, "c");
    admit(&mut cache, &first);
    cache.finish(&first, Ok(bitmap()));
    cache.complete();
    admit(&mut cache, &second);
    cache.finish(&second, Ok(bitmap()));
    cache.complete();
    assert_eq!(cache.bytes, 8);
    admit(&mut cache, &third);
    assert!(matches!(
        cache.finish(&third, Ok(bitmap())).first(),
        Some((_, Err(ImageErrorCode::ResourceLimit)))
    ));
    cache.complete();
    assert!(!cache.entries.contains_key(&Key(third.source.clone())));
    cache.retire(first.node);
    cache.retire(second.node);
    // Touch A so B is oldest. A->B->A remains cached while B is evicted.
    cache.touch(
        *cache
            .entries
            .get(&Key(first.source.clone()))
            .expect("cached A"),
    );
    admit(&mut cache, &third);
    assert!(
        cache
            .finish(&third, Ok(bitmap()))
            .first()
            .expect("one delivery")
            .1
            .is_ok()
    );
    cache.complete();
    assert_eq!(cache.bytes, 8);
    assert_eq!(cache.retired.len(), 1);
    assert!(cache.entries.contains_key(&Key(first.source.clone())));
    assert!(!cache.entries.contains_key(&Key(second.source.clone())));
    assert!(matches!(
        admit(&mut cache, &job(4, "a")),
        Admission::Hit(_, Ok(_))
    ));
}

#[test]
fn negative_lru_is_bounded_and_resource_limit_is_never_cached() {
    let mut cache = Scheduler::default();
    for node in 1..=256 {
        let request = job(node, &format!("{node}"));
        admit(&mut cache, &request);
        cache.finish(&request, Err(ImageErrorCode::NotFound));
        cache.complete();
        cache.retire(request.node);
    }
    assert_eq!(cache.negatives, 256);
    assert!(matches!(
        admit(&mut cache, &job(257, "1")),
        Admission::Hit(_, Err(ImageErrorCode::NotFound))
    ));
    cache.retire(job(257, "1").node);
    let newest = job(258, "new");
    admit(&mut cache, &newest);
    cache.finish(&newest, Err(ImageErrorCode::Denied));
    cache.complete();
    cache.retire(newest.node);
    assert_eq!(cache.negatives, 256);
    assert!(cache.entries.contains_key(&Key(job(1, "1").source)));
    assert!(!cache.entries.contains_key(&Key(job(2, "2").source)));
    let limited = job(259, "limited");
    admit(&mut cache, &limited);
    cache.finish(&limited, Err(ImageErrorCode::ResourceLimit));
    cache.complete();
    assert!(matches!(admit(&mut cache, &limited), Admission::Work(_)));
}

#[test]
fn five_thousand_live_users_share_one_load() {
    let mut cache = Scheduler::default();
    let first = job(1, "a");
    admit(&mut cache, &first);
    for node in 2..=5000 {
        assert!(matches!(
            admit(&mut cache, &job(node, "a")),
            Admission::Waiting
        ));
    }
    let deliveries = cache.finish(&first, Ok(bitmap()));
    assert_eq!(deliveries.len(), 5000);
    assert!(deliveries.iter().all(|(_, result)| result.is_ok()));
    assert_eq!(cache.bytes, 4);
    assert!(cache.lru.is_empty());
}

#[test]
fn two_thousand_live_sources_load_before_unused_count_is_bounded() {
    let mut cache = Scheduler::default();
    for node in 1..=2000 {
        let request = job(node, &format!("{node}"));
        assert!(matches!(admit(&mut cache, &request), Admission::Work(_)));
        assert!(
            cache
                .finish(&request, Ok(bitmap()))
                .iter()
                .all(|(_, result)| result.is_ok())
        );
        cache.complete();
    }
    assert_eq!(cache.entries.len(), 2000);
    assert_eq!(cache.bytes, 8000);
    assert!(cache.lru.is_empty());
    for node in 1..=2000 {
        cache.retire(job(node, "").node);
    }
    assert_eq!(cache.entries.len(), UNUSED_ENTRIES);
    assert_eq!(cache.lru.len(), UNUSED_ENTRIES);
    assert!(!cache.entries.contains_key(&Key(job(1, "1").source)));
    assert!(cache.entries.contains_key(&Key(job(2000, "2000").source)));
}

#[test]
fn only_unused_source_key_bytes_are_bounded() {
    let mut cache = Scheduler::default();
    let huge = job(1, &"a".repeat(UNUSED_KEY_BYTES + 1));
    admit(&mut cache, &huge);
    cache.finish(&huge, Ok(bitmap()));
    cache.complete();
    assert_eq!(cache.entries.len(), 1);
    assert_eq!(cache.unused_key_bytes, 0);
    cache.retire(huge.node);
    assert!(cache.entries.is_empty());
    assert_eq!(cache.unused_key_bytes, 0);
}

#[test]
fn live_negative_results_do_not_consume_unused_cache_limits() {
    let mut cache = Scheduler::default();
    for node in 1..=2000 {
        let request = job(node, &format!("{node}"));
        admit(&mut cache, &request);
        cache.finish(&request, Err(ImageErrorCode::NotFound));
        cache.complete();
    }
    assert_eq!(cache.entries.len(), 2000);
    assert_eq!(cache.negatives, 0);
    for node in 1..=2000 {
        cache.retire(job(node, "").node);
    }
    assert_eq!(cache.entries.len(), NEGATIVES);
    assert_eq!(cache.negatives, NEGATIVES);
}

#[test]
fn superseded_pending_job_releases_key_without_consuming_execution() {
    let mut cache = Scheduler::default();
    for node in 1..=3 {
        admit(&mut cache, &job(node, &format!("{node}")));
    }
    cache.retire(NodeId::new(3).unwrap());
    assert!(cache.pending.is_empty());
    assert_eq!(cache.entries.len(), 2);
    assert_eq!(cache.executing, 2);
}
