//! Typed modules: a module that declares each function's parameter and result types in Rust,
//! and [`Typed`], which turns it into a [`Module`] that decodes every argument before the
//! function runs.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::arguments::Arguments;
use crate::error::ModuleError;
use crate::event::{Context, EventName};
use crate::module::Module;
use crate::native::{Expected, Native, Path};
use crate::types::{EventType, FunctionType, ModuleTypes, Parameter, Type, TypeSet};
use crate::value::Value;

/// The error code of a call whose function returned a value with no JavaScript form.
const INVALID_RESULT: &str = "invalid_result";

/// A module whose functions and events are declared with Rust types. Wrap it in [`Typed`]
/// to register it.
///
/// ```
/// use std::sync::Arc;
///
/// use dekto_module::{
///     Arguments, Context, Emitter, Event, EventName, EventSink, Events, Functions, Module,
///     ModuleError, PostError, Typed, TypedModule, Value,
/// };
///
/// dekto_module::string_enum! { pub enum Encoding { Utf8 = "utf8", Latin1 = "latin1" } }
/// dekto_module::record! {
///     pub struct ReadOptions {
///         pub encoding: Encoding,
///         pub max_bytes: Option<u32> = "maxBytes",
///     }
/// }
///
/// pub const CHANGED: EventName<Vec<String>> = EventName::new("changed");
///
/// pub struct Files;
///
/// impl Files {
///     fn read_text(
///         &mut self,
///         _: &Context,
///         path: String,
///         options: Option<ReadOptions>,
///     ) -> Result<String, ModuleError> {
///         let limit = options.and_then(|options| options.max_bytes).unwrap_or(u32::MAX);
///         Ok(format!("{path}, at most {limit} bytes"))
///     }
/// }
///
/// impl TypedModule for Files {
///     const NAME: &'static str = "files";
///     const VERSION: u32 = 1;
///     fn declare(functions: &mut Functions<Self>, events: &mut Events) {
///         functions.add("readText", ["path", "options"], Self::read_text);
///         events.add(CHANGED);
///     }
/// }
///
/// struct Dropped;
/// impl EventSink for Dropped {
///     fn post(&self, _: Event) -> Result<(), PostError> {
///         Ok(())
///     }
/// }
///
/// let mut files = Typed::new(Files);
/// assert_eq!(files.functions(), ["readText"]);
/// assert!(dekto_module::check_registry([&files as &dyn Module]).is_ok());
///
/// let context = Context::new(Emitter::new("files", Arc::new(Dropped)));
/// let path = Value::String("notes.txt".to_owned());
/// let text = files.call("readText", Arguments::new(vec![path]), &context);
/// assert_eq!(text, Ok(Value::String("notes.txt, at most 4294967295 bytes".to_owned())));
///
/// let refused = files.call("readText", Arguments::new(vec![Value::Null]), &context);
/// assert_eq!(
///     refused.unwrap_err().message(),
///     "argument 0 (path): expected a string, found null"
/// );
/// ```
pub trait TypedModule: Send + Sized + 'static {
    /// The module's name, as [`Module::name`] gives it.
    const NAME: &'static str;

    /// The module's version, as [`Module::version`] gives it.
    const VERSION: u32;

    /// Declares the module's functions and events, in the order JavaScript lists them.
    ///
    /// [`Typed::new`] calls it once. Nothing here checks the names or counts;
    /// [`check_registry`](crate::check_registry) refuses a declaration that breaks a rule.
    fn declare(functions: &mut Functions<Self>, events: &mut Events);
}

/// A handler erased to one signature: it decodes the arguments, runs the function and
/// encodes its result.
type Invoke<M> = Box<dyn Fn(&mut M, &Context, Vec<Value>) -> Result<Value, ModuleError> + Send>;

/// The functions a [`TypedModule`] declares, each with its parameter names and the method
/// or function that handles it.
pub struct Functions<M> {
    /// The names, in declaration order, repeats included, so the registry check sees them.
    names: Vec<&'static str>,
    signatures: Vec<FunctionType>,
    /// The handler for each name; the first one declared under a name keeps it.
    handlers: HashMap<&'static str, Invoke<M>>,
    types: TypeSet,
}

impl<M: 'static> Functions<M> {
    fn new() -> Self {
        Self {
            names: Vec::new(),
            signatures: Vec::new(),
            handlers: HashMap::new(),
            types: TypeSet::new(),
        }
    }

    /// Declares the function `name`, whose parameters are named `parameters` and which
    /// `handler` runs.
    ///
    /// `handler` takes `&mut M`, the call's [`Context`] and one [`Native`] value per
    /// parameter, and returns `Result<R, ModuleError>` for a [`Native`] `R`; a method
    /// `fn hello(&mut self, context: &Context, name: String) -> Result<String,
    /// ModuleError>` is one. It takes at most [`MAX_PARAMETERS`](crate::MAX_PARAMETERS)
    /// parameters, and `parameters` holds exactly one name per parameter: a list of
    /// another length is a compile error.
    ///
    /// A trailing parameter of type `Option<T>` may be left out of a call, which passes
    /// `None`. Parameter names are checked at registration with the other names.
    pub fn add<Parameters, H: Handler<M, Parameters>>(
        &mut self,
        name: &'static str,
        parameters: H::Names,
        handler: H,
    ) -> &mut Self {
        let (parameter_types, result) = H::describe(parameters, &mut self.types);
        self.names.push(name);
        self.signatures.push(FunctionType {
            name,
            parameters: parameter_types,
            result,
        });
        if let Entry::Vacant(vacant) = self.handlers.entry(name) {
            vacant.insert(Box::new(move |module, context, arguments| {
                handler.invoke(module, context, parameters, arguments)
            }));
        }
        self
    }
}

/// The events a [`TypedModule`] declares, each with the type of its payload.
pub struct Events {
    declared: Vec<DeclaredEvent>,
}

/// One declared event, whose payload is described after the functions, into the same
/// [`TypeSet`].
struct DeclaredEvent {
    name: &'static str,
    describe: fn(&mut TypeSet) -> Type,
}

impl Events {
    fn new() -> Self {
        Self {
            declared: Vec::new(),
        }
    }

    /// Declares `event`, whose payload is a `T`. The module sends it with
    /// [`Emitter::send`](crate::Emitter::send). Event names are checked at registration with
    /// the other names.
    pub fn add<T: Native>(&mut self, event: EventName<T>) -> &mut Self {
        self.declared.push(DeclaredEvent {
            name: event.name(),
            describe: T::describe,
        });
        self
    }
}

/// A [`TypedModule`] as a [`Module`]: it lists the functions the module declares, reports
/// their types, and decodes every argument against its declared type before the function
/// runs.
///
/// A call runs in this order, and the first refusal ends it:
///
/// 1. a function the module does not declare is `unknown_function`;
/// 2. more arguments than the function's parameters is `invalid_argument`;
/// 3. each argument is decoded in order. An argument that does not fit is
///    `invalid_argument` with its path (`argument 1 (options).maxBytes: expected an integer
///    from 0 to 4294967295, found a string`), and a missing one is `invalid_argument`
///    unless it is an `Option`, which is `None`;
/// 4. the function runs, and an error it returns is the call's error;
/// 5. its result is encoded. A result with no JavaScript form (a NaN, an integer outside
///    ±[`MAX_SAFE_INTEGER`](crate::MAX_SAFE_INTEGER), a map key over
///    [`MAX_KEY_BYTES`](crate::MAX_KEY_BYTES)) is the error code `invalid_result` with its
///    path.
///
/// No message shows a value or object key JavaScript sent.
pub struct Typed<M> {
    module: M,
    names: Vec<&'static str>,
    handlers: HashMap<&'static str, Invoke<M>>,
    types: ModuleTypes,
}

impl<M: TypedModule> Typed<M> {
    /// Wraps `module`, collecting what [`TypedModule::declare`] declares. The functions
    /// come first, then the events, so the definitions are in the order the functions'
    /// and then the events' types first name them.
    #[must_use]
    pub fn new(module: M) -> Self {
        let mut functions = Functions::new();
        let mut events = Events::new();
        M::declare(&mut functions, &mut events);
        let Functions {
            names,
            signatures,
            handlers,
            mut types,
        } = functions;
        let events = events
            .declared
            .into_iter()
            .map(|event| EventType {
                name: event.name,
                payload: (event.describe)(&mut types),
            })
            .collect();
        Self {
            module,
            names,
            handlers,
            types: ModuleTypes::new(signatures, events, types),
        }
    }
}

impl<M: TypedModule> Module for Typed<M> {
    fn name(&self) -> &'static str {
        M::NAME
    }

    fn version(&self) -> u32 {
        M::VERSION
    }

    fn functions(&self) -> &[&'static str] {
        &self.names
    }

    fn types(&self) -> Option<&ModuleTypes> {
        Some(&self.types)
    }

    fn call(
        &mut self,
        function: &str,
        arguments: Arguments,
        context: &Context,
    ) -> Result<Value, ModuleError> {
        let handler = self
            .handlers
            .get(function)
            .ok_or_else(ModuleError::unknown_function)?;
        handler(&mut self.module, context, arguments.into_values())
    }
}

mod sealed {
    /// Keeps [`Handler`](super::Handler) to the impls this crate writes, so every typed
    /// function decodes its arguments before it runs.
    pub trait Sealed<M, Parameters> {}
}

/// A function [`Functions::add`] accepts: `Fn(&mut M, &Context, A1, …, An) -> Result<R,
/// ModuleError>` for `n` from 0 to [`MAX_PARAMETERS`](crate::MAX_PARAMETERS), where every
/// `A` and `R` is [`Native`]. `Parameters` is the tuple `(A1, …, An)`.
///
/// Only this crate implements it. A function of another shape is a compile error at
/// `add`. A method that leaves out the `&Context` parameter, for example, is error E0277:
/// "the trait `Handler<Files, _>` is not implemented for fn item `fn(&mut Files, String) ->
/// Result<String, ModuleError> {Files::read}`".
pub trait Handler<M, Parameters>: sealed::Sealed<M, Parameters> + Send + 'static {
    /// One name per parameter: `[&'static str; n]`.
    type Names: Copy + Send + 'static;

    /// The parameters, named `names`, and the result, each described into `types`.
    fn describe(names: Self::Names, types: &mut TypeSet) -> (Vec<Parameter>, Type);

    /// Decodes `arguments` against the parameters named `names`, runs the function and
    /// encodes its result.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for too many arguments, one that does not fit or a missing one
    /// that is not an `Option`; the function's own error; `invalid_result` for a result
    /// with no JavaScript form.
    fn invoke(
        &self,
        module: &mut M,
        context: &Context,
        names: Self::Names,
        arguments: Vec<Value>,
    ) -> Result<Value, ModuleError>;
}

/// A call's arguments, taken one at a time as their declared types.
struct Decoder {
    arguments: std::vec::IntoIter<Value>,
    /// How many arguments the call has.
    count: usize,
}

impl Decoder {
    /// The arguments of a call to a function with `parameters` parameters.
    fn new(arguments: Vec<Value>, parameters: usize) -> Result<Self, ModuleError> {
        let count = arguments.len();
        if count > parameters {
            return Err(ModuleError::invalid_argument(match parameters {
                0 => format!("expected no arguments, found {count}"),
                1 => format!("expected at most 1 argument, found {count}"),
                _ => format!("expected at most {parameters} arguments, found {count}"),
            }));
        }
        Ok(Self {
            arguments: arguments.into_iter(),
            count,
        })
    }

    /// The next argument, at `index` and named `name`, decoded as `T`; a missing one is
    /// [`Native::absent`] when that is `Some`.
    fn next<T: Native>(&mut self, index: usize, name: &'static str) -> Result<T, ModuleError> {
        let mut path = Path::argument(index, name);
        match self.arguments.next() {
            Some(value) => T::from_value(value, &mut path)
                .map_err(|error| ModuleError::invalid_argument(error.to_string())),
            None => T::absent().ok_or_else(|| {
                let count = self.count;
                let noun = if count == 1 { "argument" } else { "arguments" };
                ModuleError::invalid_argument(format!(
                    "{path}: expected {}, but the call has {count} {noun}",
                    Expected::of::<T>()
                ))
            }),
        }
    }
}

/// `result` as the value a call resolves to.
fn encode<R: Native>(result: R) -> Result<Value, ModuleError> {
    result.into_value().map_err(|error| {
        ModuleError::new(
            INVALID_RESULT,
            format!("the result has no JavaScript form: {error}"),
        )
    })
}

/// Implements [`Handler`] for functions of one arity: `count; (A1 a1 n1), …` names each
/// argument's type parameter, its binding and its parameter name's binding.
macro_rules! handler {
    ($count:literal; $(($index:literal $Argument:ident $argument:ident $name:ident)),*) => {
        impl<M, F, R, $($Argument),*> sealed::Sealed<M, ($($Argument,)*)> for F
        where
            F: Fn(&mut M, &Context $(, $Argument)*) -> Result<R, ModuleError> + Send + 'static,
            R: Native,
            $($Argument: Native,)*
        {
        }

        impl<M, F, R, $($Argument),*> Handler<M, ($($Argument,)*)> for F
        where
            F: Fn(&mut M, &Context $(, $Argument)*) -> Result<R, ModuleError> + Send + 'static,
            R: Native,
            $($Argument: Native,)*
        {
            type Names = [&'static str; $count];

            fn describe(names: Self::Names, types: &mut TypeSet) -> (Vec<Parameter>, Type) {
                let [$($name),*] = names;
                let parameters = vec![$(Parameter {
                    name: $name,
                    value_type: $Argument::describe(types),
                }),*];
                (parameters, R::describe(types))
            }

            fn invoke(
                &self,
                module: &mut M,
                context: &Context,
                names: Self::Names,
                arguments: Vec<Value>,
            ) -> Result<Value, ModuleError> {
                let [$($name),*] = names;
                #[allow(
                    unused_mut,
                    unused_variables,
                    reason = "a function without parameters takes nothing from the decoder"
                )]
                let mut decoder = Decoder::new(arguments, $count)?;
                $(let $argument = decoder.next::<$Argument>($index, $name)?;)*
                encode(self(module, context $(, $argument)*)?)
            }
        }
    };
}

handler!(0;);
handler!(1; (0 A1 a1 n1));
handler!(2; (0 A1 a1 n1), (1 A2 a2 n2));
handler!(3; (0 A1 a1 n1), (1 A2 a2 n2), (2 A3 a3 n3));
handler!(4; (0 A1 a1 n1), (1 A2 a2 n2), (2 A3 a3 n3), (3 A4 a4 n4));
handler!(5; (0 A1 a1 n1), (1 A2 a2 n2), (2 A3 a3 n3), (3 A4 a4 n4), (4 A5 a5 n5));
handler!(6; (0 A1 a1 n1), (1 A2 a2 n2), (2 A3 a3 n3), (3 A4 a4 n4), (4 A5 a5 n5),
    (5 A6 a6 n6));
handler!(7; (0 A1 a1 n1), (1 A2 a2 n2), (2 A3 a3 n3), (3 A4 a4 n4), (4 A5 a5 n5),
    (5 A6 a6 n6), (6 A7 a7 n7));
handler!(8; (0 A1 a1 n1), (1 A2 a2 n2), (2 A3 a3 n3), (3 A4 a4 n4), (4 A5 a5 n5),
    (5 A6 a6 n6), (6 A7 a7 n7), (7 A8 a8 n8));

#[cfg(test)]
mod tests;
