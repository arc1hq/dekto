//! The pool's counts against a model: threads that each know what they are, taken through any
//! order of events.

use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::*;

#[derive(Debug, Clone, Copy)]
enum Event {
    /// This many requests are queued: start a thread if one is needed.
    Hire(usize),
    /// A thread takes a request.
    Take(usize),
    /// A thread's body is held or made a stream.
    Lend(usize),
    /// A thread is done with its request.
    Finish(usize),
}

/// What a thread is doing, as the model has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    Waiting,
    Running(Sequence),
    Lent(Sequence),
    Kept(Sequence),
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        (0_usize..4).prop_map(Event::Hire),
        any::<usize>().prop_map(Event::Take),
        any::<usize>().prop_map(Event::Lend),
        any::<usize>().prop_map(Event::Finish),
    ]
}

/// The thread `pick` chooses among those that `are`.
fn choose(threads: &[Doing], pick: usize, are: impl Fn(Doing) -> bool) -> Option<usize> {
    let able: Vec<usize> = (0..threads.len())
        .filter(|&index| are(threads[index]))
        .collect();
    (!able.is_empty()).then(|| able[pick % able.len()])
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1_000,
        rng_seed: RngSeed::Fixed(0x706f_6f6c),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_counts_are_the_threads_and_stay_in_bounds(
        workers in 1_usize..4,
        lent in 0_usize..4,
        events in prop::collection::vec(event(), 0..200),
    ) {
        let mut pool = Pool::new(Most { workers, lent });
        let mut threads: Vec<Doing> = Vec::new();
        let mut requests = 0;
        let mut last_number = 0;
        for event in events {
            match event {
                Event::Hire(queued) => {
                    if let Some(ThreadNumber(number)) = pool.hire(queued) {
                        prop_assert!(number > last_number, "{number} came before");
                        last_number = number;
                        pool.rest();
                        threads.push(Doing::Waiting);
                    }
                }
                Event::Take(pick) => {
                    if let Some(index) = choose(&threads, pick, |doing| doing == Doing::Waiting) {
                        pool.rouse();
                        threads[index] = Doing::Running(Sequence(requests));
                        requests += 1;
                    }
                }
                Event::Lend(pick) => {
                    let running = |doing| matches!(doing, Doing::Running(_));
                    if let Some(index) = choose(&threads, pick, running)
                        && let Doing::Running(body) = threads[index]
                    {
                        let free = threads.iter().filter(|doing| matches!(doing, Doing::Lent(_)));
                        threads[index] = if free.count() < lent {
                            Doing::Lent(body)
                        } else {
                            Doing::Kept(body)
                        };
                        pool.lend(body);
                    }
                }
                Event::Finish(pick) => {
                    let Some(index) = choose(&threads, pick, |doing| doing != Doing::Waiting)
                    else {
                        continue;
                    };
                    let (Doing::Running(body) | Doing::Lent(body) | Doing::Kept(body)) =
                        threads[index]
                    else {
                        unreachable!("a waiting thread was not chosen");
                    };
                    let then = pool.finish(body);
                    let was_lent = threads[index] == Doing::Lent(body);
                    threads[index] = Doing::Waiting;
                    let oldest_kept = (0..threads.len())
                        .filter_map(|index| match threads[index] {
                            Doing::Kept(body) => Some((body, index)),
                            _ => None,
                        })
                        .min();
                    if was_lent && let Some((body, index)) = oldest_kept {
                        threads[index] = Doing::Lent(body);
                    }
                    let are_lent = |doing: &&Doing| matches!(doing, Doing::Lent(_));
                    let places = threads.len() - threads.iter().filter(are_lent).count();
                    if places > workers {
                        prop_assert_eq!(then, Then::End);
                        threads.remove(index);
                    } else {
                        prop_assert_eq!(then, Then::Work);
                        pool.rest();
                    }
                }
            }
            let count = |is: fn(&&Doing) -> bool| threads.iter().filter(is).count();
            let lent_now = count(|doing| matches!(doing, Doing::Lent(_)));
            let kept_now = count(|doing| matches!(doing, Doing::Kept(_)));
            prop_assert_eq!(pool.lent(), (lent_now, kept_now));
            prop_assert_eq!(pool.workers(), threads.len() - lent_now);
            prop_assert_eq!(pool.idle(), count(|doing| **doing == Doing::Waiting));
            prop_assert!(pool.workers() <= workers);
            prop_assert!(lent_now <= lent);
            prop_assert!(kept_now == 0 || lent_now == lent);
        }
    }
}
