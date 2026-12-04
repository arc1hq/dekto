//! Heap-edge tests: a limit measured after a test builds its input, instead of a fixed one.
//!
//! A fixed limit cannot test what happens at the edge of the heap. `QuickJS` checks a
//! request against the limit but then accounts the block's usable size (`js_malloc_rt`),
//! and the macOS allocator may serve a large request from a larger cached block that
//! another thread freed (an 8 MiB string has been charged 16 MiB), so a heap sized to fit
//! a test's input exactly does not always fit it.

use rquickjs::{Context, Ctx, Runtime};
use std::error::Error as StdError;

/// Runs `setup` in `context`, whose `runtime` has no heap limit, then sets the limit to the
/// heap the engine accounts at that point plus `headroom` bytes, and runs `attempt` with what
/// `setup` returned.
///
/// Measuring after `setup` absorbs whatever the allocator gave for every block `setup`
/// made, so `attempt` must make no large allocation before the one it expects the limit
/// to refuse. What `setup` returns crosses from one `with` to the next, so it holds engine
/// values only as `Persistent`s.
pub(super) fn with_headroom<Saved, Attempted>(
    runtime: &Runtime,
    context: &Context,
    setup: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<Saved>,
    headroom: usize,
    attempt: impl for<'js> FnOnce(&Ctx<'js>, Saved) -> Attempted,
) -> Result<Attempted, Box<dyn StdError>> {
    let saved = context.with(|ctx| setup(&ctx))?;
    let accounted = usize::try_from(runtime.memory_usage().malloc_size)?;
    runtime.set_memory_limit(accounted + headroom);
    Ok(context.with(|ctx| attempt(&ctx, saved)))
}
