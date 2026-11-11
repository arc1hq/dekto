use super::{Cell, Context, Ctx, Persistent};

/// Engine heap held back from the bundle so that stopping it never needs memory the
/// bundle used up.
///
/// `QuickJS` stops running JS by throwing an uncatchable `InternalError: interrupted`,
/// which it must allocate (`JS_ThrowInterrupted`, quickjs.c:8642). When the heap is
/// full that allocation fails and `JS_ThrowError2` (quickjs.c:8439) throws a catchable
/// `null` instead, so a loop that swallows every exception, as React's render loop
/// does, would never stop. The reserve is one engine string counted against the heap
/// limit; the interrupt handler frees it just before the engine allocates that error.
pub(super) struct Reserve {
    held: Cell<Option<Persistent<rquickjs::String<'static>>>>,
    bytes: usize,
    released: Cell<bool>,
    // Memoised `exhausted` answer: the heap only shrinks once JS stopped running.
    probed: Cell<Option<bool>>,
}

/// Bytes kept back, at most a sixteenth of the heap. The interrupt error, its stack
/// of at most ten frames (`Error.stackTraceLimit`) and the unwinding after it need a
/// few KiB; the rest is margin.
const RESERVE_BYTES: usize = 64 * 1024;

impl Reserve {
    /// Allocates the reserve inside the engine heap.
    pub(super) fn arm(context: &Context, memory_bytes: usize) -> rquickjs::Result<Self> {
        let bytes = RESERVE_BYTES.min(memory_bytes / 16);
        let held = context.with(|ctx| {
            rquickjs::String::from_str(ctx.clone(), &" ".repeat(bytes))
                .map(|text| Persistent::save(&ctx, text))
        })?;
        Ok(Self {
            held: Cell::new(Some(held)),
            bytes,
            released: Cell::new(false),
            probed: Cell::new(None),
        })
    }

    /// Bytes the reserve holds back: the headroom a bundle must keep free.
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Records that JS is being stopped because the heap had less than one reserve
    /// free, so [`Self::exhausted`] answers true without probing. Called from the
    /// interrupt handler; it touches no engine state.
    pub(super) fn mark_exhausted(&self) {
        self.probed.set(Some(true));
    }

    /// Frees the reserve. Called from the interrupt handler while the engine is
    /// running: freeing a string runs no JS and takes no runtime lock, it only returns
    /// the bytes to the engine allocator. Idempotent.
    pub(super) fn release(&self) {
        self.released.set(true);
        drop(self.held.take());
    }

    /// True when the reserve was released and the heap is still too full to hold it
    /// again on top of the bytes it freed: the bundle had less than one reserve of its
    /// own budget left after the interrupted JS unwound. A native stop that interrupts
    /// JS in that state stopped a session that had exhausted its heap, whether or not
    /// the bundle let the failure escape.
    pub(super) fn exhausted(&self, ctx: &Ctx<'_>) -> bool {
        if !self.released.get() {
            return false;
        }
        if let Some(answer) = self.probed.get() {
            return answer;
        }
        let answer = rquickjs::String::from_str(ctx.clone(), &" ".repeat(self.bytes * 2)).is_err();
        // The refused allocation leaves the engine's out-of-memory value pending.
        let _ = ctx.catch();
        self.probed.set(Some(answer));
        answer
    }
}

/// Frees the reserve on every exit path, before the context and runtime it lives in.
pub(super) struct ReserveGuard<'reserve>(pub(super) &'reserve Reserve);

impl Drop for ReserveGuard<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}
