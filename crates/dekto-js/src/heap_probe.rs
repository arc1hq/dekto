//! The only code in the workspace that calls `QuickJS` through a raw pointer.
//!
//! The interrupt handler is the only native code that runs while a bundle spins in
//! pure JS, and rquickjs gives it no view of the heap: the trampoline drops the
//! runtime pointer it receives (rquickjs-core 0.14.0 `runtime/raw.rs:435-458`), and
//! every safe `Runtime` method takes the runtime lock that the running JS already
//! holds. The engine also leaves no trace of a refused allocation: the limit check in
//! `js_malloc_rt` (quickjs.c:2018-2019) returns before any allocator runs. The only
//! exact signal is to ask the engine allocator itself, which needs the raw runtime.
//!
//! Line numbers below are for the `QuickJS` sources vendored by rquickjs-sys 0.14.0
//! (`quickjs/quickjs.c`, `quickjs/libregexp.c`) and for rquickjs-core 0.14.0, both
//! pinned by `Cargo.lock`.

#![expect(
    unsafe_code,
    reason = "probing the engine heap from the interrupt handler needs the raw runtime pointer"
)]

use rquickjs::{Context, qjs};
use std::{num::NonZeroUsize, ptr::NonNull};

/// Asks the engine allocator whether the heap has room for a block, without keeping it.
///
/// The type upholds one invariant: a probe exists only inside the interrupt handler
/// that [`set_interrupt_handler`] installs, and code reaches it only through the
/// `&HeapProbe` that handler lends during one call. It has no other constructor and
/// is neither `Clone` nor `Send` (`NonNull` is `!Send` and `!Sync`), so it cannot
/// outlive that call's runtime, be used outside an interrupt check, or leave the JS
/// thread.
pub(super) struct HeapProbe {
    runtime: NonNull<qjs::JSRuntime>,
}

impl HeapProbe {
    /// True when the engine would grant an allocation of `bytes` under its memory
    /// limit right now. Allocates and immediately frees one block; it runs no JS,
    /// throws nothing and leaves the engine's memory accounting as it found it.
    pub(super) fn has_headroom(&self, bytes: NonZeroUsize) -> bool {
        // `size_t` is `c_ulong`: 64 bits on every supported target, as wide as `usize`.
        let size = qjs::size_t::try_from(bytes.get()).unwrap_or(qjs::size_t::MAX);
        let runtime = self.runtime.as_ptr();
        // SAFETY:
        // - `runtime` is live. The probe is built in `set_interrupt_handler` from the
        //   context's own runtime and is owned by the closure installed there, which
        //   rquickjs stores in that runtime's opaque (`runtime/raw.rs:462-466`). The
        //   runtime drops the closure in `Opaque::clear` (`runtime/opaque.rs:284-286`)
        //   before `JS_FreeRuntime` (`runtime/raw.rs:139-140`), and a replaced handler
        //   is dropped when replaced, so the closure never outlives the runtime. The
        //   probe is reachable only as a `&HeapProbe` lent during a call of that
        //   closure, which only the trampoline makes (`runtime/opaque.rs:238-240`,
        //   in the crate-private `opaque` module), and `QuickJS` calls the trampoline
        //   only with this same runtime, mid-execution (quickjs.c:8648-8659 and
        //   49605-49611).
        // - Nothing is mid-allocation and no GC is running. The handler is called only
        //   at interpreter check points: function entry and backward jumps in
        //   `JS_CallInternal` (quickjs.c:18074, 19153-19242), constructor calls
        //   (21047), long builtin loops (8884, 16797, 16852, 42199, 42277,
        //   43554-43968) and regexp backtracking (libregexp.c:2798-2805). None of
        //   them is reachable from the allocator (quickjs.c:1708-2080, which calls
        //   only the system `malloc` family through `def_malloc_funcs`, 2413-2438) or
        //   from the collector, which runs no bytecode: `FinalizationRegistry`
        //   callbacks are queued as jobs (63387), not called. So `malloc_state` and
        //   the arena lists are consistent here.
        // - `js_malloc_rt` (2007-2028) and `js_free_rt` (2030-2046) only update
        //   `malloc_state`, the arena lists and the system allocator. They run no JS,
        //   throw nothing and never poll for interrupts, so they cannot re-enter this
        //   handler. A null result is the refusal, with nothing to free.
        // - The block freed is the one just returned. Its usable size, added to
        //   `malloc_size` on allocation (2026), is the same value subtracted on free
        //   (2038, 2044), so the underflow abort (2039-2042) cannot fire.
        // - Single-threaded: `Runtime` is `!Send` without rquickjs's `parallel`
        //   feature, so `QuickJS` runs, and calls this handler, only on the JS thread
        //   that owns it, and the probe itself cannot be sent elsewhere.
        unsafe {
            let block = qjs::js_malloc_rt(runtime, size);
            if block.is_null() {
                return false;
            }
            qjs::js_free_rt(runtime, block);
        }
        true
    }
}

/// Installs `handler` as the engine's interrupt handler for `context`'s runtime,
/// replacing any previous one. `QuickJS` calls it once every 10,000 interpreter checks
/// (`JS_INTERRUPT_COUNTER_INIT`, quickjs.c:556) and stops the running JS when it
/// returns true. Each call is lent the runtime's [`HeapProbe`].
pub(super) fn set_interrupt_handler(
    context: &Context,
    mut handler: impl FnMut(&HeapProbe) -> bool + 'static,
) {
    let raw = context.as_raw().as_ptr();
    // SAFETY: `raw` is the live context `context` owns while it is borrowed here.
    // `JS_GetRuntime` only reads `ctx->rt` (quickjs.c:3118-3121).
    let runtime = unsafe { qjs::JS_GetRuntime(raw) };
    // `ctx->rt` is assigned once, in `JS_NewContextRaw` (quickjs.c:2869), from the
    // runtime the context was created in, which rquickjs checked non-null
    // (`runtime/raw.rs:182-186`), and is never reassigned.
    let Some(runtime) = NonNull::new(runtime) else {
        unreachable!("a live context has a runtime");
    };
    let probe = HeapProbe { runtime };
    context
        .runtime()
        .set_interrupt_handler(Some(Box::new(move || handler(&probe))));
}
