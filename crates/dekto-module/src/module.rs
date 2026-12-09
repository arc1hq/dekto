//! The trait a native module implements.

use crate::arguments::Arguments;
use crate::error::ModuleError;
use crate::event::Context;
use crate::types::ModuleTypes;
use crate::value::Value;

/// A native module: a named set of functions that JavaScript calls asynchronously.
///
/// A module is `Send + 'static` so that it can be moved to a thread of its own, and `call`
/// takes `&mut self` because one module's calls run one at a time.
///
/// Arguments come from JavaScript, so a module treats them as untrusted: their shape and
/// size can be bounded by a [`Budget`](crate::Budget), but what they mean (a path, a URL,
/// an id) is the module's to check.
pub trait Module: Send + 'static {
    /// The module's name, by which JavaScript finds it; it follows
    /// [`validate_name`](crate::validate_name) and is distinct from every other module's
    /// in the runner ([`check_registry`](crate::check_registry)).
    fn name(&self) -> &'static str;

    /// The module's version, which JavaScript and update packages compare against the
    /// minimum they need.
    fn version(&self) -> u32;

    /// The functions JavaScript may call, each following
    /// [`validate_name`](crate::validate_name) and listed once.
    ///
    /// The list may borrow from the module; the runner copies it once, when it registers
    /// the module, so it must not change afterwards. An impl that returns a
    /// `&'static [&'static str]` satisfies this signature unchanged.
    fn functions(&self) -> &[&'static str];

    /// What a typed module declares about its functions and events, or `None` (the
    /// default) for a module that decodes its own [`Arguments`].
    ///
    /// When it is `Some`, its functions are exactly [`functions`](Self::functions), in the
    /// same order, and [`check_registry`](crate::check_registry) refuses the module unless
    /// its declarations keep every rule listed there.
    fn types(&self) -> Option<&ModuleTypes> {
        None
    }

    /// Runs `function` with `arguments`. `context` gives the module its
    /// [`Emitter`](crate::Emitter), which it may use during the call or keep and use later
    /// from any thread.
    ///
    /// # Errors
    ///
    /// The module's own [`ModuleError`]: [`ModuleError::invalid_argument`] for arguments it
    /// cannot use, [`ModuleError::unknown_function`] for a name it does not handle, or any
    /// other code it chooses.
    fn call(
        &mut self,
        function: &str,
        arguments: Arguments,
        context: &Context,
    ) -> Result<Value, ModuleError>;
}
