//! The files of the web prelude that load when a bundle first reads one of their globals,
//! so an app that uses none of them pays for neither their compilation nor their heap.
//!
//! `load.js` defines the accessors that stand in for those globals and holds the built-ins
//! the files may use. It runs before the bundle, as `web.js` does. Each file is one function
//! that takes those built-ins, what else it needs (what the file it builds on gives it, or a
//! native helper) and a way to tell the objects it makes, and returns the globals it defines
//! by name. Two define none: `body-streams.js` loads when a response needs a stream object, and
//! `multipart.js` when a form becomes a body.

use super::random;
use crate::properties::define_own;
use rquickjs::{Ctx, Function, Object, context::EvalOptions};

/// Defines the globals that load on first use. `web` is what `web.js` returned, which is given
/// the way to what a body needs of them. Call it before any bundle code runs. `source` gives
/// `crypto` and the boundaries of forms their random bytes, and `sockets` holds the native
/// functions of `WebSocket`.
///
/// The loaders are closure arguments of `load.js`, so no bundle can name them, and they
/// take no input. A load that fails, for example out of heap or stack, throws the engine's
/// own error out of the bundle's read and leaves every global as it was.
pub(crate) fn install<'js>(
    ctx: &Ctx<'js>,
    web: Object<'js>,
    source: random::Source,
    sockets: Object<'js>,
) -> rquickjs::Result<()> {
    let loaders = Object::new(ctx.clone())?;
    for (key, name, source) in [
        ("streams", "dekto:streams", include_str!("streams.js")),
        (
            "transforms",
            "dekto:transforms",
            include_str!("transforms.js"),
        ),
        (
            "bodies",
            "dekto:body-streams",
            include_str!("body-streams.js"),
        ),
        ("random", "dekto:random", include_str!("random.js")),
        ("clone", "dekto:clone", include_str!("clone.js")),
        ("blob", "dekto:blob", include_str!("blob.js")),
        ("multipart", "dekto:multipart", include_str!("multipart.js")),
        ("socket", "dekto:socket", include_str!("socket.js")),
    ] {
        define_own(&loaders, key, loader(ctx, name, source)?)?;
    }
    let random_bytes = random::function(ctx, source)?;
    evaluate(ctx, "dekto:load", include_str!("load.js"))?.call((
        loaders,
        web,
        random_bytes,
        sockets,
    ))
}

/// A JS function that compiles `source`, named `name` in stack traces, and returns the
/// function it holds.
fn loader<'js>(
    ctx: &Ctx<'js>,
    name: &'static str,
    source: &'static str,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |ctx: Ctx<'js>| {
        evaluate(&ctx, name, source)
    })
}

/// Compiles one prelude file, whose source is a single function expression, and returns
/// that function. `name` is the file's name in stack traces.
pub(crate) fn evaluate<'js>(
    ctx: &Ctx<'js>,
    name: &str,
    source: &str,
) -> rquickjs::Result<Function<'js>> {
    let mut options = EvalOptions::default();
    options.filename = Some(name.into());
    ctx.eval_with_options(source, options)
}
