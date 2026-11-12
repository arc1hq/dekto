// Test vectors index locally bounded vectors, casts convert bounded test values, and
// float equality is exact by design: stream values are short dyadic fractions.
#![allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
use super::*;

/// Deterministic splitmix64 stream, so every run replays the same edits.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// Uniform in `[0, bound)`; `bound` is positive.
    fn below(&mut self, bound: u32) -> u32 {
        (self.next() % u64::from(bound)) as u32
    }

    /// Uniform in `[0, bound]`.
    fn through(&mut self, bound: u32) -> u32 {
        (self.next() % (u64::from(bound) + 1)) as u32
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len() as u32) as usize]
    }
}

fn counter(counter: &'static std::thread::LocalKey<std::cell::Cell<usize>>) -> usize {
    counter.with(std::cell::Cell::get)
}

fn row(index: u32) -> LogicalRow {
    LogicalRow(index)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ReferenceRow {
    measured: Option<f32>,
    collapsed: bool,
}

/// One record per logical row: the naive model every query is checked against.
struct Reference {
    rows: Vec<ReferenceRow>,
    estimate: f64,
}

/// Starts, layout extents and ranks of every row of a reference, in one O(N) pass.
struct Geometry {
    starts: Vec<f64>,
    extents: Vec<f64>,
    ranks: Vec<u32>,
    visible: u32,
    extent_sum: f64,
}

impl Reference {
    fn new(count: u32, estimate: f64) -> Self {
        Self {
            rows: vec![ReferenceRow::default(); count as usize],
            estimate,
        }
    }

    fn layout(&self, row: ReferenceRow) -> f64 {
        if row.collapsed {
            0.0
        } else {
            row.measured.map_or(self.estimate, f64::from)
        }
    }

    fn geometry(&self, gap: f64, padding: f64) -> Geometry {
        let mut geometry = Geometry {
            starts: Vec::with_capacity(self.rows.len()),
            extents: Vec::with_capacity(self.rows.len()),
            ranks: Vec::with_capacity(self.rows.len()),
            visible: 0,
            extent_sum: 0.0,
        };
        let mut position = padding;
        for &reference in &self.rows {
            let extent = self.layout(reference);
            geometry.starts.push(position);
            geometry.extents.push(extent);
            geometry.ranks.push(geometry.visible);
            if !reference.collapsed {
                position += extent + gap;
                geometry.visible += 1;
                geometry.extent_sum += extent;
            }
        }
        geometry
    }

    fn splice(&mut self, splices: &[Splice]) {
        for splice in splices {
            let at = splice.at as usize;
            self.rows.splice(
                at..at + splice.remove as usize,
                std::iter::repeat_n(ReferenceRow::default(), splice.insert as usize),
            );
        }
    }

    fn positive(&self, index: usize) -> bool {
        self.layout(self.rows[index]) > 0.0
    }
}

/// Bytes the store really allocates, from the allocation sizes: the slot and node
/// vectors' capacities and every Dense chunk's boxed slices.
fn real_bytes(index: &LogicalRows) -> usize {
    let store = &index.store;
    let rows: usize = store
        .chunks()
        .map(|chunk| match chunk {
            Chunk::Uniform { .. } => 0,
            Chunk::Dense(rows) => {
                rows.extents.len() * size_of::<f32>() + rows.states.len() * size_of::<RowState>()
            }
        })
        .sum();
    store.slots.capacity() * size_of::<Option<Chunk>>()
        + store.nodes.capacity() * size_of::<Summary>()
        + rows
}

/// Heap bytes of the remembered rows alone, in rows.
fn remembered_rows(index: &LogicalRows) -> usize {
    index.store.heap_bytes / DENSE_ROW_BYTES
}

/// Structural invariants of the store: normalization, leaves, internal nodes and the
/// heap byte count, all recomputed from scratch, and the charge bounding the bytes
/// really allocated.
fn check_store(index: &LogicalRows) {
    let store = &index.store;
    assert!(store.capacity.is_power_of_two());
    assert_eq!(store.slots.len(), store.capacity);
    assert_eq!(store.slots.capacity(), store.capacity);
    assert_eq!(store.nodes.len(), store.capacity * 2);
    assert_eq!(store.nodes.capacity(), store.capacity * 2);
    let real = real_bytes(index);
    assert!(
        real <= index.remembered_bytes(),
        "{real} bytes allocated, {} charged",
        index.remembered_bytes()
    );
    assert!(
        store.capacity <= 8 || store.occupied * 8 >= store.capacity,
        "{} chunks on {} leaves",
        store.occupied,
        store.capacity
    );
    let mut bytes = 0;
    let mut occupied = 0;
    let mut previous: Option<&Chunk> = None;
    for (position, slot) in store.slots.iter().enumerate() {
        let leaf = store.nodes[store.capacity + position];
        let Some(chunk) = slot else {
            assert_eq!(leaf, Summary::default(), "stale empty leaf {position}");
            continue;
        };
        occupied += 1;
        assert!(chunk.rows() > 0, "empty chunk at {position}");
        if let Chunk::Dense(rows) = chunk {
            assert!(rows.len() <= DENSE_ROWS);
            assert_eq!(rows.extents.len(), rows.states.len());
            let mut fresh = rows.clone();
            fresh.summarize();
            assert_eq!(fresh.summary, rows.summary, "stale Dense summary");
            for offset in 0..rows.len() {
                let (state, extent) = rows.row(offset);
                if !state.measured() {
                    assert_eq!(extent.to_bits(), 0);
                }
            }
        }
        match (previous, chunk) {
            (Some(Chunk::Uniform { .. }), Chunk::Uniform { .. }) => {
                unreachable!("adjacent Uniform chunks at {position}")
            }
            (Some(Chunk::Dense(left)), Chunk::Dense(right)) => {
                assert!(
                    left.len() + right.len() > DENSE_ROWS,
                    "mergeable at {position}"
                );
            }
            _ => {}
        }
        assert_eq!(leaf, chunk.summary());
        bytes += chunk.heap_bytes();
        previous = Some(chunk);
    }
    assert_eq!(store.occupied, occupied);
    for cursor in 1..store.capacity {
        assert_eq!(
            store.nodes[cursor],
            store.nodes[cursor * 2].combine(store.nodes[cursor * 2 + 1]),
        );
    }
    assert_eq!(store.heap_bytes, bytes);
}

fn reference_seek(geometry: &Geometry, reference: &Reference, offset: f64) -> Option<u32> {
    if offset.is_nan() {
        return None;
    }
    // Ends never decrease, so the first row ending after `offset` is a partition point.
    let (mut low, mut high) = (0, reference.rows.len());
    while low < high {
        let middle = low + (high - low) / 2;
        if geometry.starts[middle] + geometry.extents[middle] <= offset {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    let first = low;
    (first..reference.rows.len())
        .find(|&index| geometry.extents[index] > 0.0)
        .map(|index| index as u32)
}

fn reference_neighbor(reference: &Reference, index: usize, after: bool) -> Option<u32> {
    if after {
        (index + 1..reference.rows.len()).find(|&other| reference.positive(other))
    } else {
        (0..index).rev().find(|&other| reference.positive(other))
    }
    .map(|other| other as u32)
}

/// Checks every query at sampled rows and offsets; exact, because stream extents,
/// estimates, gaps and paddings are short dyadic fractions.
fn verify(index: &LogicalRows, reference: &Reference, random: &mut Random) {
    check_store(index);
    let count = reference.rows.len() as u32;
    assert_eq!(index.count(), count);
    let gap = random.pick(&[0.0, 2.5]);
    let padding = random.pick(&[0.0, 3.25]);
    let geometry = reference.geometry(gap, padding);
    assert_eq!(index.visible_count(), geometry.visible);
    let total =
        padding + 1.5 + geometry.extent_sum + f64::from(geometry.visible.saturating_sub(1)) * gap;
    assert_eq!(index.total(gap, padding, 1.5).to_bits(), total.to_bits());
    if count == 0 {
        assert_eq!(index.seek(0.0, gap, padding), None);
        assert_eq!(index.select(0), None);
        return;
    }
    let mut samples: Vec<u32> = (0..48).map(|_| random.below(count)).collect();
    samples.extend([0, count - 1]);
    // Every row with state, bounded so million-row streams stay quick.
    samples.extend(
        reference
            .rows
            .iter()
            .enumerate()
            .filter(|(_, reference)| **reference != ReferenceRow::default())
            .map(|(position, _)| position as u32)
            .take(256),
    );
    let mut offsets = vec![-1.0, 0.0, padding, f64::INFINITY, f64::NAN];
    for &sample in &samples {
        let position = sample as usize;
        let reference_row = reference.rows[position];
        let start = geometry.starts[position];
        let extent = geometry.extents[position];
        assert_eq!(
            index.start(row(sample), gap, padding),
            Ok(start),
            "start {sample}"
        );
        assert_eq!(index.end(row(sample), gap, padding), Ok(start + extent));
        assert_eq!(index.rank(row(sample)), Ok(geometry.ranks[position]));
        assert_eq!(
            index.row_info(row(sample)),
            Ok(RowInfo {
                visible: !reference_row.collapsed,
                extent: reference_row.measured.map_or(reference.estimate, f64::from),
                remembered: reference_row.measured.is_some(),
            })
        );
        if !reference_row.collapsed {
            assert_eq!(index.select(geometry.ranks[position]), Some(row(sample)));
        }
        for after in [false, true] {
            assert_eq!(
                index.positive_neighbor(row(sample), after),
                Ok(reference_neighbor(reference, position, after).map(row)),
                "neighbor of {sample}, after {after}"
            );
        }
        offsets.extend([
            start,
            start + extent,
            start + extent / 2.0,
            start + extent + gap / 2.0,
        ]);
    }
    let last = geometry.starts[count as usize - 1] + geometry.extents[count as usize - 1];
    offsets.extend((0..16).map(|_| random.unit() * (last + 10.0)));
    for offset in offsets {
        assert_eq!(
            index.seek(offset, gap, padding),
            reference_seek(&geometry, reference, offset).map(row),
            "seek {offset}, gap {gap}"
        );
    }
    assert_eq!(index.select(geometry.visible), None);
    assert_eq!(
        index.start(row(count), gap, padding),
        Err(LogicalRowsError::RowOutOfRange { row: count, count })
    );
}

fn random_splices(random: &mut Random, count: u32, splices: usize) -> Vec<Splice> {
    let mut result = Vec::with_capacity(splices);
    let mut running = count;
    let mut cursor = 0;
    for _ in 0..splices {
        if cursor > running {
            break;
        }
        // Skew towards short hops, so some commits cluster and some spread out.
        let room = running - cursor;
        let hop = if random.below(2) == 0 {
            random.through(room.min(8))
        } else {
            random.through(room)
        };
        let at = cursor + hop;
        let remove = random.through((running - at).min(5));
        let mut insert = random.through(5);
        if remove == 0 && insert == 0 {
            insert = 1;
        }
        result.push(Splice { at, remove, insert });
        running = running - remove + insert;
        cursor = at + insert;
    }
    result
}

const EXTENTS: [f64; 6] = [0.0, 12.5, 40.0, 97.25, 3.0, 0.75];

fn run_stream(seed: u64, count: u32, operations: usize, verify_every: usize) {
    let mut random = Random(seed);
    let estimate = 40.0;
    let mut index = LogicalRows::new(count, estimate).unwrap_or_else(|_| unreachable!("valid"));
    let mut reference = Reference::new(count, estimate);
    for operation in 0..operations {
        let current = index.count();
        let choice = random.below(100);
        if choice < 40 && current > 0 {
            let target = random.below(current);
            let extent = random.pick(&EXTENTS);
            assert_eq!(index.set_extent(row(target), extent), Ok(()));
            reference.rows[target as usize].measured = Some(extent as f32);
        } else if choice < 50 && current > 0 {
            let target = random.below(current);
            let collapsed = random.below(2) == 0;
            assert_eq!(index.set_collapsed(row(target), collapsed), Ok(()));
            reference.rows[target as usize].collapsed = collapsed;
        } else if choice < 80 {
            let splices = if random.below(5) == 0 {
                1 + random.below(8) as usize
            } else {
                1
            };
            let splices = random_splices(&mut random, current, splices);
            let expected = splices.iter().fold(current, |running, splice| {
                running - splice.remove + splice.insert
            });
            assert_eq!(index.splice(&splices), Ok(expected), "{splices:?}");
            reference.splice(&splices);
        } else if choice < 90 {
            let estimate = random.pick(&[1.0, 40.0, 300.0, 12.25]);
            assert_eq!(index.set_estimate(estimate), Ok(()));
            reference.estimate = estimate;
        } else if choice < 95 {
            let viewport = random.below(current.max(1));
            let cap = index.remembered_bytes() / 2;
            index.enforce_cap(row(viewport), cap);
            check_store(&index);
            // Evicted rows read the estimate again; nothing else changes.
            for (position, reference_row) in reference.rows.iter_mut().enumerate() {
                if reference_row.measured.is_some() {
                    let info = index
                        .row_info(row(position as u32))
                        .unwrap_or_else(|_| unreachable!("in range"));
                    if !info.remembered {
                        assert!(!reference_row.collapsed, "evicted a collapsed row");
                        reference_row.measured = None;
                    }
                }
            }
        }
        if operation % verify_every == 0 || operation + 1 == operations {
            verify(&index, &reference, &mut random);
        }
    }
}

#[test]
fn random_streams_match_the_naive_reference() {
    for seed in 0..40 {
        let count = [0, 1, 1000, 1000, 5000][seed as usize % 5];
        run_stream(seed, count, 400, 1);
    }
}

#[test]
fn random_streams_over_a_hundred_thousand_rows_match_the_reference() {
    for seed in 100..106 {
        run_stream(seed, 100_000, 400, 10);
    }
}

#[test]
fn random_streams_over_a_million_rows_match_the_reference() {
    for seed in 200..203 {
        run_stream(seed, 1_000_000, 300, 30);
    }
}

#[test]
fn a_million_never_measured_rows_are_one_chunk_of_constant_size() {
    let heap = |index: &LogicalRows| {
        index.store.slots.capacity() * size_of::<Option<Chunk>>()
            + index.store.nodes.capacity() * size_of::<Summary>()
    };
    let one = LogicalRows::new(1, 40.0).unwrap_or_else(|_| unreachable!("valid"));
    let mut million = LogicalRows::new(1_000_000, 40.0).unwrap_or_else(|_| unreachable!("valid"));
    assert_eq!(million.store.occupied, 1);
    assert_eq!(heap(&million), heap(&one));
    assert_eq!(million.store.heap_bytes, 0);
    assert!(million.remembered_bytes() <= 4 * LEAF_BYTES);
    // The model's middle splice: inserted rows merge into the surrounding run.
    assert_eq!(
        million.splice(&[Splice {
            at: 500_000,
            remove: 3,
            insert: 7
        }]),
        Ok(1_000_004)
    );
    assert_eq!(million.store.occupied, 1);
    assert_eq!(million.store.heap_bytes, 0);
    assert!(million.remembered_bytes() <= 4 * LEAF_BYTES);
    assert!(million.store.slots.capacity() <= 4);
    assert_eq!(million.start(row(999_999), 0.0, 0.0), Ok(999_999.0 * 40.0));
    // Collapsing and restoring a row leaves no Dense chunk after the next pass.
    assert_eq!(million.set_collapsed(row(10), true), Ok(()));
    // The window [0, 64) starts the list: one Dense chunk, then the rest of the run.
    assert_eq!(million.store.occupied, 2);
    assert_eq!(million.set_collapsed(row(10), false), Ok(()));
    assert_eq!(
        million.splice(&[Splice {
            at: 0,
            remove: 0,
            insert: 1
        }]),
        Ok(1_000_005)
    );
    assert_eq!(million.store.occupied, 1);
    assert_eq!(million.store.heap_bytes, 0);
    assert!(million.remembered_bytes() <= 4 * LEAF_BYTES);
}

#[test]
fn first_measurement_densifies_one_aligned_window() -> Result<(), LogicalRowsError> {
    let mut index = LogicalRows::new(1000, 10.0)?;
    index.set_extent(row(130), 25.0)?;
    let rows: Vec<_> = index.store.chunks().map(Chunk::rows).collect();
    assert_eq!(rows, [128, 64, 808]);
    let before = index.store.occupied;
    // A neighbour in the same window edits in place.
    let steps = counter(&CHUNK_STEPS);
    index.set_extent(row(191), 5.0)?;
    assert_eq!(counter(&CHUNK_STEPS), steps);
    assert_eq!(index.store.occupied, before);
    // A window clipped by the run's start, then one by the list's end.
    index.set_extent(row(0), 1.0)?;
    index.set_extent(row(999), 1.0)?;
    let rows: Vec<_> = index.store.chunks().map(Chunk::rows).collect();
    assert_eq!(rows, [64, 64, 64, 768, 40]);
    // Windows align to absolute indices, so a run that starts mid-window clips.
    let mut shifted = LogicalRows::new(200, 10.0)?;
    shifted.set_extent(row(70), 1.0)?;
    shifted.splice(&[Splice {
        at: 0,
        remove: 0,
        insert: 10,
    }])?;
    shifted.set_extent(row(150), 1.0)?;
    let rows: Vec<_> = shifted.store.chunks().map(Chunk::rows).collect();
    assert_eq!(rows, [74, 64, 54, 18]);
    check_store(&shifted);
    // Row 0, rows 1..130 at the estimate, row 130, rows 131..191, then row 191.
    assert_eq!(
        index.start(row(192), 0.0, 0.0),
        Ok(1.0 + 129.0 * 10.0 + 25.0 + 60.0 * 10.0 + 5.0)
    );
    Ok(())
}

#[test]
fn splices_apply_in_running_coordinates_and_merge_neighbours() -> Result<(), LogicalRowsError> {
    let mut index = LogicalRows::new(100, 10.0)?;
    for target in [10, 11, 70] {
        index.set_extent(row(target), 1.0)?;
    }
    // Windows [0, 64) and [64, 100): adjacent, but 100 rows do not fit in one chunk.
    assert_eq!(index.store.occupied, 2);
    // Prepend one row, then remove the old rows 64..100 (now 65..101): rows 10 and 11
    // shift to 11 and 12, and the second Dense chunk goes entirely.
    index.splice(&[
        Splice {
            at: 0,
            remove: 0,
            insert: 1,
        },
        Splice {
            at: 65,
            remove: 36,
            insert: 0,
        },
    ])?;
    assert_eq!(index.count(), 65);
    assert_eq!(index.row_info(row(11))?.extent, 1.0);
    assert_eq!(index.row_info(row(12))?.extent, 1.0);
    assert!(!index.row_info(row(10))?.remembered);
    check_store(&index);
    // Removing the rows between two Dense pieces makes them adjacent; they fit in one.
    let mut index = LogicalRows::new(128, 10.0)?;
    index.set_extent(row(0), 1.0)?;
    index.set_extent(row(127), 2.0)?;
    index.splice(&[Splice {
        at: 20,
        remove: 88,
        insert: 0,
    }])?;
    let rows: Vec<_> = index.store.chunks().map(Chunk::rows).collect();
    assert_eq!(rows, [40]);
    assert_eq!(index.row_info(row(39))?.extent, 2.0);
    check_store(&index);
    Ok(())
}

/// Spreads `chunks` Dense windows over a list, every other aligned window.
fn spread(chunks: u32) -> LogicalRows {
    let count = chunks * DENSE_ROWS * 2;
    let mut index = LogicalRows::new(count, 10.0).unwrap_or_else(|_| unreachable!("valid"));
    for window in 0..chunks {
        let target = window * DENSE_ROWS * 2 + 3;
        index
            .set_extent(row(target), 7.0)
            .unwrap_or_else(|_| unreachable!("in range"));
    }
    index
}

#[test]
fn a_commit_of_many_splices_is_one_linear_pass() -> Result<(), LogicalRowsError> {
    let mut index = spread(1024);
    let chunks = index.store.occupied;
    assert_eq!(chunks, 2048);
    let mut random = Random(7);
    let splices = random_splices(&mut random, index.count(), 256);
    assert_eq!(splices.len(), 256);
    let (chunk_steps, row_steps) = (counter(&CHUNK_STEPS), counter(&ROW_STEPS));
    index.splice(&splices)?;
    let chunk_steps = counter(&CHUNK_STEPS) - chunk_steps;
    let row_steps = counter(&ROW_STEPS) - row_steps;
    // One pass: every old chunk is pulled once and pushed at most once, plus two
    // splits and one insertion per splice. Per-splice rebuilding would cost S·C.
    let budget = 2 * chunks + 8 * splices.len() + 4;
    assert!(
        chunk_steps <= budget,
        "{chunk_steps} chunk steps > {budget}"
    );
    assert!(budget * 32 < splices.len() * chunks);
    // Splits and merges copy and summarize at most a few 64-row chunks per splice.
    let row_budget = splices.len() * 8 * DENSE_ROWS as usize;
    assert!(
        row_steps <= row_budget,
        "{row_steps} row steps > {row_budget}"
    );
    check_store(&index);
    Ok(())
}

#[test]
fn seeks_and_queries_cost_log_chunks_plus_one_chunk() -> Result<(), LogicalRowsError> {
    let index = spread(4096);
    let chunks = index.store.occupied;
    let height = index.store.capacity.trailing_zeros() as usize;
    let total = index.total(1.0, 0.0, 0.0);
    let mut random = Random(11);
    for _ in 0..200 {
        let offset = random.unit() * total;
        let (visits, rows) = (counter(&TREE_VISITS), counter(&ROW_STEPS));
        let found = index.seek(offset, 1.0, 0.0);
        assert!(found.is_some());
        let (visits, rows) = (counter(&TREE_VISITS) - visits, counter(&ROW_STEPS) - rows);
        assert!(
            visits <= 4 * height + 4,
            "{visits} tree visits for {chunks} chunks"
        );
        assert!(rows <= DENSE_ROWS as usize, "{rows} row steps");
        let target = row(random.below(index.count()));
        let (visits, rows) = (counter(&TREE_VISITS), counter(&ROW_STEPS));
        index.start(target, 1.0, 0.0)?;
        index.rank(target)?;
        index.positive_neighbor(target, true)?;
        let (visits, rows) = (counter(&TREE_VISITS) - visits, counter(&ROW_STEPS) - rows);
        assert!(
            visits <= 8 * height + 8,
            "{visits} tree visits for {chunks} chunks"
        );
        assert!(rows <= 3 * DENSE_ROWS as usize, "{rows} row steps");
    }
    Ok(())
}

#[test]
fn an_estimate_edit_touches_no_chunk() -> Result<(), LogicalRowsError> {
    let mut index = spread(512);
    let chunks = format!("{:?}", index.store.slots);
    let nodes = index.store.nodes.clone();
    let target = row(index.count() - 1);
    let before = index.start(target, 0.0, 0.0)?;
    let steps = (
        counter(&TREE_VISITS),
        counter(&CHUNK_STEPS),
        counter(&ROW_STEPS),
    );
    index.set_estimate(20.0)?;
    assert_eq!(
        (
            counter(&TREE_VISITS),
            counter(&CHUNK_STEPS),
            counter(&ROW_STEPS)
        ),
        steps
    );
    assert_eq!(format!("{:?}", index.store.slots), chunks);
    assert_eq!(index.store.nodes, nodes);
    let unknown_before = f64::from(target.0 - 512);
    assert_eq!(
        index.start(target, 0.0, 0.0)?,
        before + unknown_before * 10.0
    );
    // Measured rows keep their extents across the edit.
    assert_eq!(index.row_info(row(3))?.extent, 7.0);
    assert_eq!(index.row_info(row(4))?.extent, 20.0);
    Ok(())
}

#[test]
fn cap_eviction_forgets_the_farthest_chunks_first() -> Result<(), LogicalRowsError> {
    let mut index = spread(64);
    // A collapsed row pins the farthest chunk: it is mounted state, not memory.
    index.set_collapsed(row(4), true)?;
    let viewport = 40 * 128 + 10;
    let full = index.remembered_bytes();
    let cap = full / 3;
    // Enforcement is one farthest eviction after another, stopping at the first
    // state under the cap: replayed step by step on a copy.
    let mut stepped = index.clone();
    let mut steps = 0;
    while stepped.remembered_bytes() > cap {
        let before = stepped.remembered_bytes();
        assert!(stepped.evict_farthest(row(viewport)));
        assert!(
            stepped.remembered_bytes() < before,
            "an eviction frees bytes"
        );
        steps += 1;
    }
    let freed = index.enforce_cap(row(viewport), cap);
    assert_eq!(freed, full - index.remembered_bytes());
    assert!(index.remembered_bytes() <= cap);
    assert_eq!(
        format!("{:?}", index.store.slots),
        format!("{:?}", stepped.store.slots)
    );
    assert_eq!(remembered_rows(&index), (64 - steps) * 64);
    check_store(&index);
    let mut kept = Vec::new();
    let mut evicted = Vec::new();
    for window in 0..64 {
        let target = window * 128 + 3;
        let info = index.row_info(row(target))?;
        let span = distance(window * 128, window * 128 + 64, viewport);
        if info.remembered {
            assert_eq!(info.extent, 7.0);
            kept.push((window, span));
        } else {
            assert_eq!(info.extent, 10.0, "an evicted row takes the estimate");
            evicted.push(span);
        }
    }
    assert_eq!(kept.first(), Some(&(0, distance(0, 64, viewport))));
    let nearest_evicted = evicted.iter().copied().min().unwrap_or(u32::MAX);
    assert!(
        kept.iter()
            .skip(1)
            .all(|&(_, span)| span <= nearest_evicted)
    );
    assert!(!index.row_info(row(4))?.visible);
    // Under the cap nothing happens; a zero cap forgets all but the pinned chunk.
    assert_eq!(index.enforce_cap(row(viewport), cap), 0);
    assert!(index.enforce_cap(row(viewport), 0) > 0);
    assert_eq!(remembered_rows(&index), 64);
    assert_eq!(index.store.occupied, 2);
    check_store(&index);
    Ok(())
}

#[test]
fn eviction_ties_and_the_list_cap() -> Result<(), LogicalRowsError> {
    // Windows [0, 64) and, after one prepended row in the gap, [129, 193).
    let tied = || -> Result<LogicalRows, LogicalRowsError> {
        let mut index = spread(2);
        index.splice(&[Splice {
            at: 64,
            remove: 0,
            insert: 1,
        }])?;
        Ok(index)
    };
    for (viewport, left_evicted) in [(96, true), (95, false), (97, true), (0, false), (300, true)] {
        let mut index = tied()?;
        assert_eq!(remembered_rows(&index), 128);
        // One byte over the cap: exactly one chunk goes.
        let cap = index.remembered_bytes() - 1;
        assert!(index.enforce_cap(row(viewport), cap) > 0);
        assert_eq!(remembered_rows(&index), 64);
        assert_eq!(
            index.row_info(row(3))?.remembered,
            !left_evicted,
            "viewport {viewport}"
        );
        assert_eq!(
            index.row_info(row(132))?.remembered,
            left_evicted,
            "viewport {viewport}"
        );
    }
    // The list budget is a real cap: past it, the next enforcement evicts.
    let mut index = spread(1);
    assert_eq!(index.enforce_cap(row(0), LIST_REMEMBERED_BYTES), 0);
    let charged = index.remembered_bytes();
    assert!(index.enforce_cap(row(0), charged - 1) > 0);
    assert_eq!(remembered_rows(&index), 0);
    check_store(&index);
    Ok(())
}

#[test]
fn every_invalid_input_is_a_typed_error_and_changes_nothing() -> Result<(), LogicalRowsError> {
    assert_eq!(
        LogicalRows::new(MAX_LOGICAL_ROWS + 1, 1.0).err(),
        Some(LogicalRowsError::TooManyRows {
            count: u64::from(MAX_LOGICAL_ROWS) + 1
        })
    );
    assert!(LogicalRows::new(MAX_LOGICAL_ROWS, 1.0).is_ok());
    for extent in [f64::NAN, f64::INFINITY, -1.0, MAX_MAGNITUDE * 2.0] {
        assert!(matches!(
            LogicalRows::new(1, extent),
            Err(LogicalRowsError::InvalidExtent { .. })
        ));
    }
    let mut index = spread(4);
    index.set_collapsed(row(5), true)?;
    let snapshot = format!("{:?}", index.store.slots);
    let estimate = index.estimate();
    let count = index.count();
    let out = row(count);
    let range = Err(LogicalRowsError::RowOutOfRange { row: count, count });
    assert_eq!(index.set_extent(out, 1.0), range);
    assert_eq!(index.set_collapsed(out, true), range);
    assert_eq!(index.row_info(out).err(), range.err());
    assert_eq!(index.rank(out).err(), range.err());
    assert_eq!(index.end(out, 0.0, 0.0).err(), range.err());
    assert_eq!(index.positive_neighbor(out, true).err(), range.err());
    for extent in [f64::NAN, f64::NEG_INFINITY, -0.5, MAX_MAGNITUDE + 1.0] {
        assert!(matches!(
            index.set_extent(row(0), extent),
            Err(LogicalRowsError::InvalidExtent { .. })
        ));
        assert!(matches!(
            index.set_estimate(extent),
            Err(LogicalRowsError::InvalidExtent { .. })
        ));
    }
    let splice = |at, remove, insert| Splice { at, remove, insert };
    let cases = [
        (
            vec![splice(0, 0, 1), splice(3, 0, 0)],
            LogicalRowsError::EmptySplice { splice: 1 },
        ),
        // The second `at` precedes the first's inserted rows in running coordinates.
        (
            vec![splice(10, 0, 5), splice(14, 1, 0)],
            LogicalRowsError::SpliceNotAscending { splice: 1 },
        ),
        (
            vec![splice(10, 2, 0), splice(9, 0, 1)],
            LogicalRowsError::SpliceNotAscending { splice: 1 },
        ),
        (
            vec![splice(count, 1, 0)],
            LogicalRowsError::SpliceOutOfRange { splice: 0 },
        ),
        (
            vec![splice(count + 1, 0, 1)],
            LogicalRowsError::SpliceOutOfRange { splice: 0 },
        ),
        // Valid against the old count, but the first splice shrank the running count.
        (
            vec![splice(0, 10, 0), splice(count - 10, 1, 0)],
            LogicalRowsError::SpliceOutOfRange { splice: 1 },
        ),
        (
            vec![splice(0, 0, u32::MAX)],
            LogicalRowsError::TooManyRows {
                count: u64::from(count) + u64::from(u32::MAX),
            },
        ),
        (
            vec![
                splice(0, 0, MAX_LOGICAL_ROWS),
                splice(MAX_LOGICAL_ROWS, 0, 1),
            ],
            LogicalRowsError::TooManyRows {
                count: u64::from(count) + u64::from(MAX_LOGICAL_ROWS) + 1,
            },
        ),
    ];
    for (splices, error) in cases {
        assert_eq!(index.splice(&splices), Err(error), "{splices:?}");
    }
    assert_eq!(format!("{:?}", index.store.slots), snapshot);
    assert_eq!(index.estimate().to_bits(), estimate.to_bits());
    assert_eq!(index.count(), count);
    // Boundary cases that are valid: removing up to the count, and an `at` equal to the
    // previous `at + insert`.
    assert_eq!(
        index.splice(&[splice(10, 0, 5), splice(15, 1, 0)]),
        Ok(count + 4)
    );
    assert_eq!(index.splice(&[splice(0, count + 4, 0)]), Ok(0));
    assert_eq!(index.splice(&[]), Ok(0));
    assert_eq!(index.store.heap_bytes, 0);
    assert!(index.remembered_bytes() <= 4 * LEAF_BYTES);
    check_store(&index);
    Ok(())
}

#[test]
fn zero_extent_rows_and_zero_estimates_seek_past_them() -> Result<(), LogicalRowsError> {
    let mut index = LogicalRows::new(50_000, 0.0)?;
    assert_eq!(index.seek(0.0, 0.0, 0.0), None);
    assert_eq!(index.positive_neighbor(row(0), true), Ok(None));
    index.set_extent(row(45_000), 8.0)?;
    index.set_extent(row(3), 0.0)?;
    let visits = counter(&TREE_VISITS);
    assert_eq!(index.seek(0.0, 2.0, 0.0), Some(row(45_000)));
    assert!(counter(&TREE_VISITS) - visits < 64);
    assert_eq!(index.positive_neighbor(row(0), true), Ok(Some(row(45_000))));
    assert_eq!(
        index.positive_neighbor(row(49_999), false),
        Ok(Some(row(45_000)))
    );
    assert_eq!(index.positive_neighbor(row(45_000), true), Ok(None));
    // Collapsed rows take no gap: 45,000 visible rows of zero extent before it, minus one.
    index.set_collapsed(row(10), true)?;
    assert_eq!(index.start(row(45_000), 2.0, 0.0), Ok(44_999.0 * 2.0));
    assert_eq!(index.rank(row(45_000)), Ok(44_999));
    assert_eq!(index.select(44_999), Some(row(45_000)));
    assert_eq!(index.visible_count(), 49_999);
    Ok(())
}

/// Extents in units of 2^-48: every f32 value at or above 2^-20 and below 2^24 is an
/// integer in these units, so i128 sums are exact references.
fn exact_units(extent: f32) -> i128 {
    let value = f64::from(extent) * (1_u64 << 48) as f64;
    assert_eq!(value.fract(), 0.0);
    value as i128
}

fn from_units(units: i128) -> f64 {
    units as f64 / (1_u64 << 48) as f64
}

#[test]
fn a_million_fractional_extents_stay_within_row_index_tolerance() -> Result<(), LogicalRowsError> {
    let count = 1_000_000_u32;
    let mut random = Random(0x5eed);
    let mut extents: Vec<f32> = (0..count)
        .map(|_| (0.001 + random.unit() * 199.0) as f32)
        .collect();
    // Built directly from Dense chunks: measuring each row through the API would
    // densify 15,625 windows and only slow the test down.
    let chunks = extents
        .chunks(DENSE_ROWS as usize)
        .map(|window| {
            Chunk::Dense(DenseRows::new(
                window.into(),
                vec![RowState::Measured; window.len()].into_boxed_slice(),
            ))
        })
        .collect();
    let mut index = LogicalRows {
        store: ChunkStore::new(chunks),
        estimate: 40.0,
    };
    check_store(&index);
    // History: swing rows between a huge and a tiny extent. Delta-adjusted sums would
    // drift by an ulp of the root per swing; recomputed ones keep no history.
    for _ in 0..50_000 {
        let target = random.below(count);
        index.set_extent(row(target), 16_000_000.0)?;
        let extent = (0.001 + random.unit()) as f32;
        index.set_extent(row(target), f64::from(extent))?;
        extents[target as usize] = extent;
    }
    // Every node equals its children's combination bit for bit, as a fresh build would
    // compute it, so the edit history left no trace in any sum.
    check_store(&index);
    let mut prefix = vec![0_i128; count as usize + 1];
    for (position, &extent) in extents.iter().enumerate() {
        prefix[position + 1] = prefix[position] + exact_units(extent);
    }
    let mut targets: Vec<u32> = (0..2000).map(|_| random.below(count)).collect();
    targets.extend([0, count - 1, count / 2]);
    for target in targets {
        let expected = from_units(prefix[target as usize]);
        let actual = index.start(row(target), 0.0, 0.0)?;
        assert!(
            (actual - expected).abs() <= 1e-6,
            "row {target}: {actual} != {expected}"
        );
    }
    let total = index.store.root().measured_sum;
    assert!((total - from_units(prefix[count as usize])).abs() <= 1e-6);
    Ok(())
}

#[test]
fn sizes_are_as_reported() {
    // Recorded in the stage report; a change here should update it.
    assert_eq!(size_of::<Summary>(), 24);
    assert!(size_of::<Chunk>() <= 64, "{}", size_of::<Chunk>());
    assert_eq!(size_of::<Option<Chunk>>(), 64);
    assert_eq!(LEAF_BYTES, 112);
    assert_eq!(DENSE_ROW_BYTES, 5);
}

/// What a naive splice of a row vector says each row became.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tag {
    Old(u32),
    /// Inserted by the splice at this position in the commit.
    Inserted(usize),
}

fn naive_splice(count: u32, splices: &[Splice]) -> Vec<Tag> {
    let mut rows: Vec<Tag> = (0..count).map(Tag::Old).collect();
    for (index, splice) in splices.iter().enumerate() {
        let at = splice.at as usize;
        rows.splice(
            at..at + splice.remove as usize,
            std::iter::repeat_n(Tag::Inserted(index), splice.insert as usize),
        );
    }
    rows
}

fn naive_survivor(rows: &[Tag], old: u32) -> Option<Survivor> {
    rows.iter()
        .position(|&tag| tag == Tag::Old(old))
        .map(|new| Survivor {
            old: row(old),
            new: row(new as u32),
        })
}

fn naive_map(rows: &[Tag], count: u32, old: u32) -> Mapped {
    match naive_survivor(rows, old) {
        Some(survivor) => Mapped::Kept(survivor.new),
        None => Mapped::Removed {
            next: (old + 1..count).find_map(|candidate| naive_survivor(rows, candidate)),
            previous: (0..old)
                .rev()
                .find_map(|candidate| naive_survivor(rows, candidate)),
        },
    }
}

fn naive_origin(rows: &[Tag], new: usize) -> Origin {
    match rows[new] {
        Tag::Old(old) => Origin::Survived(row(old)),
        Tag::Inserted(splice) => {
            let first = rows
                .iter()
                .position(|&tag| tag == Tag::Inserted(splice))
                .unwrap_or_else(|| unreachable!("the row itself has the tag"));
            let end = rows
                .iter()
                .rposition(|&tag| tag == Tag::Inserted(splice))
                .unwrap_or_else(|| unreachable!("the row itself has the tag"))
                + 1;
            Origin::Inserted {
                previous: first.checked_sub(1).map(|previous| row(previous as u32)),
                next: (end < rows.len()).then(|| row(end as u32)),
            }
        }
    }
}

#[test]
fn splice_maps_match_a_naive_reference() -> Result<(), LogicalRowsError> {
    let mut random = Random(0x0a11_c4c4);
    for count in [0, 1, 2, 3, 7, 30, 200] {
        for _ in 0..300 {
            let length = 1 + random.below(8) as usize;
            let splices = random_splices(&mut random, count, length);
            let mut index = LogicalRows::new(count, 10.0)?;
            let map = index.splice_map(&splices)?;
            let rows = naive_splice(count, &splices);
            assert_eq!(map.old_count(), count);
            assert_eq!(map.new_count(), rows.len() as u32);
            assert_eq!(index.splice(&splices)?, map.new_count());
            for old in 0..count {
                assert_eq!(
                    map.map_row(row(old)),
                    naive_map(&rows, count, old),
                    "row {old} of {count} through {splices:?}"
                );
            }
            for new in 0..rows.len() {
                assert_eq!(
                    map.origin(row(new as u32)),
                    naive_origin(&rows, new),
                    "new row {new} through {splices:?}"
                );
            }
        }
    }
    // Touching splices: an insertion between two removals, and an insertion right
    // after a removal, which a survivor search must step over.
    let touching = [
        Splice {
            at: 2,
            remove: 2,
            insert: 0,
        },
        Splice {
            at: 2,
            remove: 0,
            insert: 3,
        },
        Splice {
            at: 5,
            remove: 1,
            insert: 0,
        },
    ];
    let map = LogicalRows::new(8, 1.0)?.splice_map(&touching)?;
    let rows = naive_splice(8, &touching);
    for old in 0..8 {
        assert_eq!(map.map_row(row(old)), naive_map(&rows, 8, old));
    }
    assert_eq!(
        map.map_row(row(3)),
        Mapped::Removed {
            next: Some(Survivor {
                old: row(5),
                new: row(5),
            }),
            previous: Some(Survivor {
                old: row(1),
                new: row(1),
            }),
        }
    );
    let identity = LogicalRows::new(3, 1.0)?.splice_map(&[])?;
    assert_eq!(identity.map_row(row(2)), Mapped::Kept(row(2)));
    assert_eq!(identity.origin(row(2)), Origin::Survived(row(2)));
    Ok(())
}

#[test]
fn a_rejected_commit_has_no_splice_map() -> Result<(), LogicalRowsError> {
    let index = LogicalRows::new(4, 1.0)?;
    let cases = [
        (
            vec![Splice {
                at: 0,
                remove: 0,
                insert: 0,
            }],
            LogicalRowsError::EmptySplice { splice: 0 },
        ),
        (
            vec![
                Splice {
                    at: 1,
                    remove: 0,
                    insert: 2,
                },
                Splice {
                    at: 2,
                    remove: 1,
                    insert: 0,
                },
            ],
            LogicalRowsError::SpliceNotAscending { splice: 1 },
        ),
        (
            vec![Splice {
                at: 3,
                remove: 2,
                insert: 0,
            }],
            LogicalRowsError::SpliceOutOfRange { splice: 0 },
        ),
        (
            vec![Splice {
                at: 0,
                remove: 0,
                insert: MAX_LOGICAL_ROWS,
            }],
            LogicalRowsError::TooManyRows {
                count: u64::from(MAX_LOGICAL_ROWS) + 4,
            },
        ),
    ];
    for (splices, error) in cases {
        assert_eq!(
            index.splice_map(&splices).map(|map| map.new_count()),
            Err(error)
        );
        assert_eq!(index.clone().splice(&splices), Err(error));
    }
    Ok(())
}

#[test]
fn mapping_costs_splices_not_rows() -> Result<(), LogicalRowsError> {
    let mut random = Random(0xc057);
    let splices = random_splices(&mut random, 1000, 256);
    let bound = 2 * splices.len() + 2 * (usize::BITS - splices.len().leading_zeros()) as usize + 4;
    let mut probes = Vec::new();
    for count in [1000, 1_000_000] {
        let map = LogicalRows::new(count, 10.0)?.splice_map(&splices)?;
        let before = counter(&HUNK_PROBES);
        for old in (0..1000).step_by(7) {
            let start = counter(&HUNK_PROBES);
            map.map_row(row(old));
            assert!(counter(&HUNK_PROBES) - start <= bound);
        }
        for new in (0..1000).step_by(7) {
            let start = counter(&HUNK_PROBES);
            map.origin(row(new));
            assert!(counter(&HUNK_PROBES) - start <= bound);
        }
        probes.push(counter(&HUNK_PROBES) - before);
    }
    // The same commit over a thousand times more rows costs exactly the same.
    assert_eq!(probes[0], probes[1]);
    // Worst case: 256 touching removals; finding the survivor after them walks each
    // splice once, and still never looks at a row.
    let run = vec![
        Splice {
            at: 0,
            remove: 1,
            insert: 0,
        };
        256
    ];
    let map = LogicalRows::new(1_000_000, 10.0)?.splice_map(&run)?;
    let start = counter(&HUNK_PROBES);
    assert_eq!(
        map.map_row(row(0)),
        Mapped::Removed {
            next: Some(Survivor {
                old: row(256),
                new: row(0),
            }),
            previous: None,
        }
    );
    assert!(counter(&HUNK_PROBES) - start <= bound);
    let start = counter(&HUNK_PROBES);
    assert_eq!(
        map.map_row(row(255)),
        Mapped::Removed {
            next: Some(Survivor {
                old: row(256),
                new: row(0),
            }),
            previous: None,
        }
    );
    assert!(counter(&HUNK_PROBES) - start <= bound);
    // Touching removals of 300,000 rows on each side of a one-row removal: the
    // survivors on both sides are found from the splices, never by stepping over
    // removed rows.
    let map = LogicalRows::new(1_000_000, 10.0)?.splice_map(&[
        Splice {
            at: 10,
            remove: 300_000,
            insert: 0,
        },
        Splice {
            at: 10,
            remove: 1,
            insert: 0,
        },
        Splice {
            at: 10,
            remove: 300_000,
            insert: 2,
        },
    ])?;
    let start = counter(&HUNK_PROBES);
    assert_eq!(
        map.map_row(row(300_010)),
        Mapped::Removed {
            next: Some(Survivor {
                old: row(600_011),
                new: row(12),
            }),
            previous: Some(Survivor {
                old: row(9),
                new: row(9),
            }),
        }
    );
    assert!(counter(&HUNK_PROBES) - start <= 16);
    Ok(())
}

#[test]
fn last_positive_skips_trailing_zero_and_collapsed_rows() -> Result<(), LogicalRowsError> {
    assert_eq!(LogicalRows::new(0, 10.0)?.last_positive(), None);
    assert_eq!(LogicalRows::new(1000, 0.0)?.last_positive(), None);
    let mut index = LogicalRows::new(100_000, 10.0)?;
    assert_eq!(index.last_positive(), Some(row(99_999)));
    for collapsed in 99_990..100_000 {
        index.set_collapsed(row(collapsed), true)?;
    }
    index.set_extent(row(99_989), 0.0)?;
    assert_eq!(index.last_positive(), Some(row(99_988)));
    let mut zeros = LogicalRows::new(100_000, 0.0)?;
    zeros.set_extent(row(17), 3.0)?;
    assert_eq!(zeros.last_positive(), Some(row(17)));
    Ok(())
}

#[test]
fn bulk_collapse_matches_single_edits_and_rejects_invalid_edits_atomically()
-> Result<(), LogicalRowsError> {
    let mut rows = LogicalRows::new(1_000, 10.0)?;
    rows.set_extent(LogicalRow(20), 30.0)?;
    let mut reference = rows.clone();
    let edits: Vec<_> = (0..1_000)
        .step_by(3)
        .map(|row| (LogicalRow(row), true))
        .collect();
    rows.set_collapsed_many(edits.clone())?;
    for (row, collapsed) in edits {
        reference.set_collapsed(row, collapsed)?;
    }
    for row in 0..1_000 {
        assert_eq!(
            rows.row_info(LogicalRow(row))?,
            reference.row_info(LogicalRow(row))?
        );
        assert_eq!(
            rows.start(LogicalRow(row), 2.0, 4.0)?,
            reference.start(LogicalRow(row), 2.0, 4.0)?
        );
    }
    for edits in [
        vec![(LogicalRow(3), false), (LogicalRow(3), true)],
        vec![(LogicalRow(3), false), (LogicalRow(2), true)],
        vec![(LogicalRow(3), false), (LogicalRow(1_000), true)],
    ] {
        assert!(rows.set_collapsed_many(edits).is_err());
        assert!(!rows.row_info(LogicalRow(3))?.visible);
    }
    rows.set_collapsed_many((0..1_000).map(|row| (LogicalRow(row), false)))?;
    assert_eq!(rows.visible_count(), 1_000);
    assert_eq!(rows.row_info(LogicalRow(20))?.extent, 30.0);
    Ok(())
}

#[test]
fn bulk_collapse_of_a_large_reservoir_has_linear_chunk_work() -> Result<(), LogicalRowsError> {
    let mut rows = LogicalRows::new(1_000_000, 10.0)?;
    let before = counter(&CHUNK_STEPS);
    rows.set_collapsed_many((0..100_000).map(|row| (LogicalRow(row * 2), true)))?;
    assert_eq!(rows.visible_count(), 900_000);
    assert!(rows.store.slots.capacity() <= rows.store.occupied * 4);
    assert!(counter(&CHUNK_STEPS) - before < 1_000_000);
    Ok(())
}

/// Probes one Uniform seek may make: the guess check, the opposite neighbour, then a
/// binary search over at most the whole chunk.
fn uniform_seek_budget(rows: u32) -> usize {
    2 + rows.next_power_of_two().trailing_zeros() as usize
}

#[test]
fn rounding_ties_in_a_uniform_run_seek_in_log_rows() -> Result<(), LogicalRowsError> {
    // The review's case: `estimate + gap` is far below half an ulp of the base, so
    // about 4.66M consecutive rows round to one end and the guess is that far off.
    let rows = MAX_LOGICAL_ROWS;
    let padding = f64::from(1_u32 << 23);
    for (estimate, gap) in [(2e-16, 0.0), (1e-15, 0.0), (1e-16, 1e-16)] {
        let index = LogicalRows::new(rows, estimate)?;
        let last = index.end(row(rows - 1), gap, padding)?;
        for offset in [
            padding - 1.0,
            padding,
            padding.next_up(),
            last.next_down(),
            last,
        ] {
            let steps = counter(&ROW_STEPS);
            let found = index.seek(offset, gap, padding);
            let steps = counter(&ROW_STEPS) - steps;
            assert!(
                steps <= uniform_seek_budget(rows),
                "{steps} row steps for estimate {estimate}, offset {offset}"
            );
            // The contract, read back through `end`: the first row ending after.
            match found {
                Some(found) => {
                    assert!(index.end(found, gap, padding)? > offset);
                    if let Some(previous) = found.0.checked_sub(1) {
                        assert!(index.end(row(previous), gap, padding)? <= offset);
                    }
                }
                None => assert!(last <= offset, "no row ends after {offset}"),
            }
        }
    }
    let index = LogicalRows::new(rows, 2e-16)?;
    let found = index.seek(padding, 0.0, padding);
    assert!(found.is_some_and(|found| found.0 > 4_000_000), "{found:?}");
    Ok(())
}

/// First positive row whose end, as `end` reports it, is after `offset`: a linear
/// scan over precomputed ends, so it shares no search code with `seek`.
fn linear_seek(ends: &[f64], positive: &[bool], offset: f64) -> Option<LogicalRow> {
    if offset.is_nan() {
        return None;
    }
    (0..ends.len())
        .find(|&index| positive[index] && ends[index] > offset)
        .map(|index| row(index as u32))
}

/// How a randomized seek case picks its numbers and chunks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SeekCase {
    /// One Uniform chunk, any values: seek must match `end` bit for bit.
    Uniform,
    /// Dense chunks too, with short dyadic values, so every sum is exact.
    MixedExact,
    /// Dense chunks with arbitrary values. A Dense chunk's row walk and the summary
    /// that places the next chunk round differently, so only the result's own chunk
    /// is held to `end` exactly.
    MixedRounded,
}

#[test]
fn seek_agrees_with_a_linear_scan_over_extreme_extents() -> Result<(), LogicalRowsError> {
    let mut random = Random(41);
    let counts = [1, 2, 3, 63, 64, 65, 1000, 4096];
    for case in 0..600 {
        let kind = [
            SeekCase::Uniform,
            SeekCase::MixedExact,
            SeekCase::MixedRounded,
        ][case % 3];
        let count = random.pick(&counts);
        let (padding, estimate, gap) = if kind == SeekCase::MixedExact {
            (
                random.pick(&[0.0, 3.25, 1000.0, f64::from(1_u32 << 23)]),
                random.pick(&[40.0, 0.75, 12.25, 0.25]),
                random.pick(&[0.0, 2.5]),
            )
        } else {
            let padding = random.pick(&[0.0, 3.25, 1000.0, f64::from(1_u32 << 23), MAX_MAGNITUDE]);
            // Most cases put `estimate + gap` within a few binades of the base's ulp,
            // where runs of rows tie; the rest are ordinary or extreme values.
            let ulp = padding.max(1.0).next_up() - padding.max(1.0);
            let tiny = ulp * (random.unit() - f64::from(random.below(14))).exp2();
            (
                padding,
                random.pick(&[
                    tiny,
                    tiny,
                    tiny,
                    40.0,
                    0.75,
                    1.0 / 3.0,
                    0.1,
                    1e-300,
                    4.9e-324,
                ]),
                random.pick(&[0.0, 0.0, 2.5, tiny, 1e-9, 1.0 / 7.0]),
            )
        };
        let mut index = LogicalRows::new(count, estimate)?;
        if kind != SeekCase::Uniform {
            for _ in 0..=random.below(5) {
                let target = row(random.below(count));
                match random.below(3) {
                    0 => index.set_extent(target, random.pick(&[0.0, 12.5, 0.75]))?,
                    1 => index.set_collapsed(target, true)?,
                    _ => index.set_extent(target, f64::from(to_f32(estimate)))?,
                }
            }
        }
        let mut ends = Vec::with_capacity(count as usize);
        let mut positive = Vec::with_capacity(count as usize);
        for target in (0..count).map(row) {
            let info = index.row_info(target)?;
            ends.push(index.end(target, gap, padding)?);
            positive.push(info.visible && info.extent > 0.0);
        }
        let mut offsets = vec![-1.0, 0.0, padding, f64::INFINITY, f64::NAN];
        offsets.extend((0..12).map(|_| ends[random.below(count) as usize]));
        let samples = offsets.clone();
        // Exact boundaries: on an end, and the neighbouring floats on either side.
        offsets.extend(samples.iter().map(|&offset| offset.next_up()));
        offsets.extend(samples.iter().map(|&offset| offset.next_down()));
        let last = ends.last().copied().unwrap_or(padding);
        offsets.extend((0..8).map(|_| padding + random.unit() * (last - padding)));
        for offset in offsets {
            let found = index.seek(offset, gap, padding);
            let context = format!(
                "case {case} {kind:?}: count {count}, estimate {estimate}, gap {gap}, \
                 padding {padding}, offset {offset}"
            );
            if kind != SeekCase::MixedRounded {
                assert_eq!(found, linear_seek(&ends, &positive, offset), "{context}");
                continue;
            }
            let Some(found) = found else {
                continue;
            };
            let at = found.0 as usize;
            assert!(positive[at] && ends[at] > offset, "{context}");
            let located = index.locate(found);
            let chunk_start = at - located.offset as usize;
            assert_eq!(
                linear_seek(&ends[chunk_start..at], &positive[chunk_start..at], offset),
                None,
                "{context}"
            );
        }
    }
    Ok(())
}

#[test]
fn batched_extents_match_single_edits_keep_collapse_and_reject_atomically()
-> Result<(), LogicalRowsError> {
    let mut rows = LogicalRows::new(5_000, 10.0)?;
    rows.set_collapsed(LogicalRow(70), true)?;
    rows.set_extent(LogicalRow(200), 3.0)?;
    let mut reference = rows.clone();
    let edits: Vec<_> = (0..5_000)
        .step_by(7)
        .map(|row| (LogicalRow(row), 1.0 + f64::from(row % 9) * 0.25))
        .collect();
    rows.set_extents(&edits)?;
    for &(row, extent) in &edits {
        reference.set_extent(row, extent)?;
    }
    check_store(&rows);
    for row in 0..5_000 {
        assert_eq!(
            rows.row_info(LogicalRow(row))?,
            reference.row_info(LogicalRow(row))?
        );
    }
    assert!(!rows.row_info(LogicalRow(70))?.visible);
    assert_eq!(rows.total(2.0, 1.0, 1.0), reference.total(2.0, 1.0, 1.0));
    let bytes = rows.remembered_bytes();
    for edits in [
        vec![(LogicalRow(3), 1.0), (LogicalRow(3), 2.0)],
        vec![(LogicalRow(4), 1.0), (LogicalRow(3), 2.0)],
        vec![(LogicalRow(3), 1.0), (LogicalRow(5_000), 2.0)],
        vec![(LogicalRow(3), 1.0), (LogicalRow(4), f64::NAN)],
        vec![(LogicalRow(3), 1.0), (LogicalRow(4), -1.0)],
    ] {
        assert!(rows.set_extents(&edits).is_err());
        assert_eq!(
            rows.row_info(LogicalRow(3))?,
            reference.row_info(LogicalRow(3))?
        );
        assert_eq!(rows.remembered_bytes(), bytes);
    }
    // Rows that all lie in Dense chunks are edited in place: no chunk is moved.
    let steps = counter(&CHUNK_STEPS);
    rows.set_extents(&[(LogicalRow(0), 9.0), (LogicalRow(71), 9.0)])?;
    assert_eq!(counter(&CHUNK_STEPS), steps);
    assert_eq!(rows.row_info(LogicalRow(71))?.extent, 9.0);
    rows.set_extents(&[])?;
    check_store(&rows);
    Ok(())
}

#[test]
fn batched_first_measurements_of_many_rows_cost_one_linear_pass() -> Result<(), LogicalRowsError> {
    let mut work = Vec::new();
    for count in [32_768_u32, 131_072] {
        let mut rows = LogicalRows::new(count * 2, 10.0)?;
        let extents: Vec<_> = (0..count)
            .map(|row| (LogicalRow(row), 5.0 + f64::from(row % 3)))
            .collect();
        let (chunks, row_steps) = (counter(&CHUNK_STEPS), counter(&ROW_STEPS));
        rows.set_extents(&extents)?;
        let chunks = counter(&CHUNK_STEPS) - chunks;
        let row_steps = counter(&ROW_STEPS) - row_steps;
        check_store(&rows);
        let windows = (count / DENSE_ROWS) as usize;
        // One take and one push per window, plus the split remainder: linear in the
        // windows. A rebuild per newly touched window would cost windows² / 2.
        assert!(
            chunks <= 3 * windows + 8,
            "{chunks} chunk steps for {count} rows"
        );
        assert!(row_steps <= 2 * count as usize * DENSE_ROWS as usize);
        let measured: f64 = (0..count).map(|row| 5.0 + f64::from(row % 3)).sum();
        assert_eq!(
            rows.total(0.0, 0.0, 0.0),
            measured + f64::from(count) * 10.0
        );
        work.push(chunks);
    }
    assert!(work[1] <= 4 * work[0] + 8, "{work:?} is not linear");
    Ok(())
}

/// Chunk work on this thread so far: builder pushes and source takes, chunks the
/// store moves, and leaves it scans.
fn chunk_work() -> usize {
    counter(&CHUNK_STEPS) + counter(&STORE_MOVES) + counter(&SLOT_STEPS)
}

/// `pairs` Dense windows of measured rows, each followed by a Uniform run of three
/// windows, built directly so the setup costs one rebuild.
fn sparse(pairs: u32) -> LogicalRows {
    let chunks = (0..pairs)
        .flat_map(|_| {
            [
                Chunk::Dense(DenseRows::new(
                    vec![7.0; DENSE_ROWS as usize].into_boxed_slice(),
                    vec![RowState::Measured; DENSE_ROWS as usize].into_boxed_slice(),
                )),
                Chunk::Uniform {
                    count: 3 * DENSE_ROWS,
                },
            ]
        })
        .collect();
    LogicalRows {
        store: ChunkStore::new(chunks),
        estimate: 10.0,
    }
}

#[test]
fn a_measurement_pass_touches_its_windows_not_every_chunk() -> Result<(), LogicalRowsError> {
    let pairs = 6000;
    let mut index = sparse(pairs);
    let chunks = index.store.occupied;
    assert!(chunks >= 10_000);
    let (passes, per_pass) = (400_u32, 3_u32);
    let before = chunk_work();
    for pass in 0..passes {
        // Three far-apart fresh windows per pass, each the middle of a Uniform run, so
        // every one splits its run in three and the store must make room.
        let edits: Vec<_> = [pass, pairs / 2 + pass, pairs - 1 - pass]
            .into_iter()
            .map(|pair| (row(pair * 4 * DENSE_ROWS + 2 * DENSE_ROWS + 5), 3.0))
            .collect();
        index.set_extents(&edits)?;
    }
    let work = chunk_work() - before;
    check_store(&index);
    assert_eq!(
        index.store.occupied,
        chunks + 2 * (passes * per_pass) as usize
    );
    // A merge pass per measurement pass would move every chunk: passes · C. The local
    // edits' amortized O(log² C) moves stay far under a few hundred per window.
    let budget = (passes * per_pass) as usize * 400;
    assert!(work <= budget, "{work} chunk steps > {budget}");
    assert!(budget * 8 < passes as usize * chunks);
    for pair in [0, pairs / 2 + 7, pairs - 1] {
        let measured = row(pair * 4 * DENSE_ROWS + 2 * DENSE_ROWS + 5);
        assert_eq!(index.row_info(measured)?.extent, 3.0);
        assert!(!index.row_info(row(measured.0 + 1))?.remembered);
    }
    let expected = f64::from(pairs) * (64.0 * 7.0 + 192.0 * 10.0)
        - f64::from(passes * per_pass) * (10.0 - 3.0);
    assert_eq!(index.total(0.0, 0.0, 0.0), expected);
    Ok(())
}

#[test]
fn far_jumps_with_prepends_between_passes_match_the_reference() -> Result<(), LogicalRowsError> {
    let mut random = Random(0xc16);
    let count = 200_000;
    let mut index = LogicalRows::new(count, 40.0)?;
    let mut reference = Reference::new(count, 40.0);
    for step in 0..400 {
        let current = index.count();
        // Alternate between the two ends, one fresh window each.
        let base = if step % 2 == 0 {
            random.below(current / 8)
        } else {
            current - 1 - random.below(current / 8)
        };
        let window = base - base % DENSE_ROWS;
        let mut rows: Vec<u32> = (0..=random.below(4))
            .map(|_| (window + random.below(DENSE_ROWS)).min(current - 1))
            .collect();
        rows.sort_unstable();
        rows.dedup();
        let edits: Vec<_> = rows
            .iter()
            .map(|&target| (row(target), random.pick(&EXTENTS)))
            .collect();
        index.set_extents(&edits)?;
        for &(target, extent) in &edits {
            reference.rows[target.0 as usize].measured = Some(extent as f32);
        }
        if step % 5 == 0 {
            let target = row(random.below(current));
            index.set_collapsed(target, true)?;
            reference.rows[target.0 as usize].collapsed = true;
        }
        // A JS that prepends or trims the head between passes.
        let splice = if step % 3 == 0 {
            Splice {
                at: 0,
                remove: random.below(3),
                insert: random.below(3) + 1,
            }
        } else {
            Splice {
                at: 0,
                remove: 0,
                insert: 1,
            }
        };
        index.splice(&[splice])?;
        reference.splice(&[splice]);
        if step % 7 == 0 {
            let cap = index.remembered_bytes() * 3 / 4;
            index.enforce_cap(row(random.below(index.count())), cap);
            assert!(index.remembered_bytes() <= cap || index.store.root().evictable == 0);
            for (position, reference_row) in reference.rows.iter_mut().enumerate() {
                if reference_row.measured.is_some()
                    && !index.row_info(row(position as u32))?.remembered
                {
                    assert!(!reference_row.collapsed, "evicted a collapsed row");
                    reference_row.measured = None;
                }
            }
        }
        if step % 40 == 0 {
            check_store(&index);
            verify(&index, &reference, &mut random);
        }
    }
    check_store(&index);
    verify(&index, &reference, &mut random);
    Ok(())
}

/// Most bytes one eviction can free without shrinking the store: a whole window's
/// rows plus the reserved leaves of the two chunks its rewrite can merge away.
const MOST_FREED_BY_ONE_EVICTION: usize = DENSE_ROWS as usize * DENSE_ROW_BYTES
    + (2 * RESERVED_LEAVES).div_ceil(RESERVED_PER) * LEAF_BYTES;

#[test]
fn a_million_row_scroll_through_plateaus_under_the_list_cap() -> Result<(), LogicalRowsError> {
    let count = 1_000_000;
    let mut index = LogicalRows::new(count, 40.0)?;
    let per_pass = 48;
    let mut plateau = None;
    let mut evicted_rows = 0;
    let mut most_real = 0;
    let before = chunk_work();
    let mut first = 0;
    while first < count {
        let end = (first + per_pass).min(count);
        let edits: Vec<_> = (first..end)
            .map(|target| (row(target), 10.0 + f64::from(target % 20)))
            .collect();
        index.set_extents(&edits)?;
        let measured = remembered_rows(&index);
        let capacity = index.store.capacity;
        let freed = index.enforce_cap(row(first), LIST_REMEMBERED_BYTES);
        evicted_rows += measured - remembered_rows(&index);
        let bytes = index.remembered_bytes();
        let real = real_bytes(&index);
        most_real = most_real.max(real);
        // The charge bounds the bytes really allocated, and the cap bounds the charge.
        assert!(real <= bytes, "{real} > {bytes} at row {first}");
        assert!(
            bytes <= LIST_REMEMBERED_BYTES,
            "{bytes} bytes at row {first}"
        );
        if freed > 0 {
            // Whole windows go, so the list sits within one of the cap, unless the
            // last eviction shrank the store.
            assert!(
                index.store.capacity < capacity
                    || bytes + MOST_FREED_BY_ONE_EVICTION > LIST_REMEMBERED_BYTES
            );
            plateau.get_or_insert(first);
        }
        first = end;
    }
    let work = chunk_work() - before;
    check_store(&index);
    let plateau = plateau.unwrap_or_else(|| unreachable!("a million rows exceed the cap"));
    let kept = remembered_rows(&index);
    assert_eq!(kept % DENSE_ROWS as usize, 0);
    // Eviction starts once the kept windows are measured, and forgets the rest.
    assert!(plateau.abs_diff(kept as u32) <= 2 * DENSE_ROWS);
    assert_eq!(evicted_rows + kept, count as usize);
    // The plateau, recorded in the stage report: the store really holds most of the
    // cap, so the charge is not loose by more than a quarter.
    assert_eq!(kept, 433_856);
    assert!(most_real * 4 > LIST_REMEMBERED_BYTES * 3, "{most_real}");
    // Far rows read the estimate again; the latest stay remembered.
    assert_eq!(index.row_info(row(0))?.extent, 40.0);
    let oldest_kept = count - kept as u32;
    assert!(!index.row_info(row(oldest_kept - 1))?.remembered);
    assert!(index.row_info(row(oldest_kept))?.remembered);
    assert_eq!(index.row_info(row(count - 1))?.extent, 10.0 + 19.0);
    // Every window is densified once and forgotten once, each with amortized
    // O(log² C) store moves: linear in the windows. A merge pass per measurement
    // pass, or an eviction pass over every chunk, would cost passes · C.
    let windows = (count / DENSE_ROWS) as usize;
    let budget = windows * 1000;
    assert!(work <= budget, "{work} chunk steps for {windows} windows");
    let passes = count.div_ceil(per_pass) as usize;
    assert!(budget * 8 < passes * kept / DENSE_ROWS as usize);
    Ok(())
}

#[test]
fn far_jumps_under_the_cap_never_allocate_more_than_it() -> Result<(), LogicalRowsError> {
    // Every pass measures one viewport somewhere in a million rows, so every window
    // stands alone between Uniform runs: the most leaves per remembered row.
    let count = 1_000_000;
    let mut index = LogicalRows::new(count, 40.0)?;
    let mut random = Random(17);
    let mut most_real = 0;
    let mut evicting = false;
    for pass in 0..30_000 {
        let at = random.below(count - 48);
        let edits: Vec<_> = (at..at + 48)
            .map(|target| (row(target), 5.0 + f64::from(target % 7)))
            .collect();
        index.set_extents(&edits)?;
        evicting |= index.enforce_cap(row(at), LIST_REMEMBERED_BYTES) > 0;
        let real = real_bytes(&index);
        most_real = most_real.max(real);
        assert!(real <= index.remembered_bytes(), "pass {pass}");
        assert!(
            index.remembered_bytes() <= LIST_REMEMBERED_BYTES,
            "pass {pass}"
        );
        if pass % 5_000 == 0 {
            check_store(&index);
        }
    }
    assert!(evicting, "the jumps outgrow the cap");
    check_store(&index);
    assert!(most_real * 2 > LIST_REMEMBERED_BYTES, "{most_real}");
    Ok(())
}

#[test]
fn a_store_growth_never_makes_enforcement_forget_a_burst() -> Result<(), LogicalRowsError> {
    // Across caps, wherever the store happens to grow relative to the cap, one pass
    // that measures 48 new rows forgets at most about as many old ones: a charge that
    // followed the allocated leaves alone would jump by half of them at a growth and
    // forget a third of the remembered rows in that pass.
    let count = 200_000;
    let per_pass = 48;
    for cap in (0..24).map(|step| (64 << 10) + step * (40 << 10)) {
        let mut index = LogicalRows::new(count, 40.0)?;
        let mut first = 0;
        while first < count {
            let end = (first + per_pass).min(count);
            let edits: Vec<_> = (first..end).map(|target| (row(target), 12.0)).collect();
            let before = remembered_rows(&index);
            index.set_extents(&edits)?;
            let measured = remembered_rows(&index);
            index.enforce_cap(row(first), cap);
            let forgotten = measured - remembered_rows(&index);
            assert!(
                forgotten <= measured - before + 2 * DENSE_ROWS as usize,
                "cap {cap}: {forgotten} rows forgotten at row {first}"
            );
            first = end;
        }
        check_store(&index);
    }
    Ok(())
}

#[test]
fn a_local_rewrite_reaches_past_an_all_unknown_neighbour() -> Result<(), LogicalRowsError> {
    let mut index = LogicalRows::new(1000, 10.0)?;
    index.set_collapsed(row(70), true)?;
    // Restoring edits in place and leaves an all-Unknown Dense window between runs.
    index.set_collapsed(row(70), false)?;
    let rows: Vec<_> = index.store.chunks().map(Chunk::rows).collect();
    assert_eq!(rows, [64, 64, 872]);
    // Densifying the next run rebuilds that window as Uniform, which then merges with
    // the run before it too, as a whole rebuild would.
    index.set_extent(row(300), 5.0)?;
    let rows: Vec<_> = index.store.chunks().map(Chunk::rows).collect();
    assert_eq!(rows, [256, 64, 680]);
    check_store(&index);
    assert_eq!(index.start(row(301), 0.0, 0.0)?, 300.0 * 10.0 + 5.0);
    Ok(())
}
