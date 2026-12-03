//! A module call's request and arguments decoded from JS, and its result and a module's
//! events encoded back.
//!
//! Decoding builds dekto-module values under [`Budget::call`], charging every part before
//! it is allocated: a string by its UTF-16 length before it is converted, an array by its
//! length before its elements, an object by its key count before its members. A value
//! is data, as structured cloning sees it: `null`, booleans, finite numbers, well-formed
//! strings, `Uint8Array` and `ArrayBuffer` bytes, arrays and plain objects. Anything else
//! is `invalid_argument`, and so is `undefined`, wherever it appears.

use std::sync::Arc;

use dekto_core::HostApiError;
use dekto_module::{
    Arguments, Budget, Event, Finite, LimitError, MAX_KEY_BYTES, MAX_NAME_BYTES, Map,
};
use rquickjs::{Atom, Ctx, Filter, Object, Value};

use super::module_calls::CallError;
use super::{ServiceKeys, out_of_memory, service_string};
use crate::module::{ModuleHost, NativeModules};
use crate::properties::define_own;

/// A decoded call, for a registered module and function.
pub(super) struct Request {
    pub(super) module: &'static str,
    pub(super) function: &'static str,
    pub(super) arguments: Arguments,
    pub(super) host: Arc<dyn ModuleHost>,
}

impl From<LimitError> for CallError {
    fn from(_: LimitError) -> Self {
        Self::Host(HostApiError::TooLarge)
    }
}

const fn invalid() -> CallError {
    CallError::Host(HostApiError::InvalidArgument)
}

/// Decodes `{ module, function, arguments }`. The object's own keys must be exactly those
/// three, symbols and non-enumerable keys included. `module` and `function` must be strings;
/// one that names nothing registered is `no_module`, found before `arguments` is read.
pub(super) fn request(
    value: Value<'_>,
    modules: &NativeModules,
    keys: &ServiceKeys,
) -> Result<Request, CallError> {
    if value.is_proxy() || value.is_array() || value.is_function() {
        return Err(invalid());
    }
    let object = value.into_object().ok_or_else(invalid)?;
    let mut present = 0_u8;
    for key in object.own_keys::<Atom>(Filter::new().string().symbol()) {
        let key = rquickjs::Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        present |= if key == keys.module {
            1
        } else if key == keys.function {
            2
        } else if key == keys.arguments {
            4
        } else {
            return Err(invalid());
        };
    }
    if present != 7 {
        return Err(invalid());
    }
    let module = name(read(&object, &keys.module)?, keys)?;
    let function = name(read(&object, &keys.function)?, keys)?;
    let found = module
        .zip(function)
        .and_then(|(module, function)| modules.find(&module, &function))
        .ok_or(CallError::NoModule)?;
    let (module, function, host) = (found.module, found.function, found.host.clone());
    let arguments = read(&object, &keys.arguments)?;
    let mut decoder = Decoder {
        keys,
        budget: Budget::call(),
    };
    let arguments = decoder.arguments(arguments)?;
    Ok(Request {
        module,
        function,
        arguments,
        host,
    })
}

fn read<'js>(
    object: &Object<'js>,
    key: &rquickjs::Persistent<Atom<'static>>,
) -> Result<Value<'js>, CallError> {
    key.clone()
        .restore(object.ctx())
        .and_then(|atom| object.get(atom))
        .map_err(|_| invalid())
}

/// A module or function name: a string, which is `None` when it cannot be a registered
/// name (too long, or not well formed) and so names nothing. It is converted only within
/// [`MAX_NAME_BYTES`].
fn name(value: Value<'_>, keys: &ServiceKeys) -> Result<Option<String>, CallError> {
    if !value.is_string() {
        return Err(invalid());
    }
    Ok(service_string(value, MAX_NAME_BYTES, keys).ok())
}

struct Decoder<'keys> {
    keys: &'keys ServiceKeys,
    budget: Budget,
}

impl Decoder<'_> {
    /// The positional arguments: a genuine array, each element one entry; the list itself
    /// is not a level of nesting.
    fn arguments(&mut self, value: Value<'_>) -> Result<Arguments, CallError> {
        let array = self.array(value)?;
        let length = length(&array)?;
        self.budget.charge_entries(length)?;
        let mut values = Vec::with_capacity(length);
        for index in (0_u32..).take(length) {
            let element = array.get(index).map_err(|_| invalid())?;
            values.push(self.value(element)?);
        }
        Ok(Arguments::new(values))
    }

    /// `value` as an array whose prototype is `Array.prototype`; never a proxy.
    fn array<'js>(&self, value: Value<'js>) -> Result<Object<'js>, CallError> {
        if value.is_proxy() || !value.is_array() {
            return Err(invalid());
        }
        let object = value.into_object().ok_or_else(invalid)?;
        let prototype = self
            .keys
            .array_prototype
            .clone()
            .restore(object.ctx())
            .map_err(|_| invalid())?;
        if object.get_prototype().as_ref() != Some(&prototype) {
            return Err(invalid());
        }
        Ok(object)
    }

    fn value(&mut self, value: Value<'_>) -> Result<dekto_module::Value, CallError> {
        if value.is_null() {
            return Ok(dekto_module::Value::Null);
        }
        if let Some(flag) = value.as_bool() {
            return Ok(dekto_module::Value::Bool(flag));
        }
        if let Some(number) = value.as_int() {
            return Ok(dekto_module::Value::Number(Finite::from(number)));
        }
        if let Some(number) = value.as_float() {
            return Finite::new(number)
                .map(dekto_module::Value::Number)
                .map_err(|_| invalid());
        }
        if value.is_string() {
            return self.string(value).map(dekto_module::Value::String);
        }
        // Checked before any other object operation, so no trap of a proxy runs.
        if value.is_proxy() {
            return Err(invalid());
        }
        if value.is_array() {
            return self.list(value).map(dekto_module::Value::Array);
        }
        if value.is_function() {
            return Err(invalid());
        }
        let object = value.into_object().ok_or_else(invalid)?;
        if let Some(bytes) = object.as_typed_array::<u8>() {
            let length = probed(object.ctx(), bytes.as_raw())?.map(std::ptr::NonNull::len);
            return self
                .bytes(bytes.as_object(), length)
                .map(dekto_module::Value::Bytes);
        }
        if let Some(buffer) = probed(object.ctx(), object.as_array_buffer().cloned())? {
            let view =
                rquickjs::TypedArray::<u8>::from_arraybuffer(buffer).map_err(|_| invalid())?;
            let length = view.as_raw().map(std::ptr::NonNull::len);
            return self
                .bytes(view.as_object(), length)
                .map(dekto_module::Value::Bytes);
        }
        self.object(&object).map(dekto_module::Value::Object)
    }

    /// A string, refused by its UTF-16 length before it is converted: each code unit needs
    /// at least one UTF-8 byte, so the copy is at most three bytes per unit of what the
    /// budget has left. Its exact UTF-8 length is then charged.
    fn string(&mut self, value: Value<'_>) -> Result<String, CallError> {
        let left = self.budget.kind().byte_limit() - self.budget.bytes();
        let text = service_string(value, left, self.keys)?;
        self.budget.charge_bytes(text.len())?;
        Ok(text)
    }

    fn list(&mut self, value: Value<'_>) -> Result<Vec<dekto_module::Value>, CallError> {
        let array = self.array(value)?;
        let length = length(&array)?;
        self.budget.enter()?;
        self.budget.charge_entries(length)?;
        let mut items = Vec::with_capacity(length);
        for index in (0_u32..).take(length) {
            // Reading a hole, or an element a getter removed, gives `undefined`: refused.
            let element = array.get(index).map_err(|_| invalid())?;
            items.push(self.value(element)?);
        }
        self.budget.leave();
        Ok(items)
    }

    /// The bytes of a `Uint8Array` view of `length` bytes (`None` once detached), read one
    /// element at a time: an integer-indexed read runs no JS, and safe Rust has no other
    /// way to copy them. The length is charged before anything is allocated.
    fn bytes(&mut self, view: &Object<'_>, length: Option<usize>) -> Result<Vec<u8>, CallError> {
        let length = length.ok_or_else(invalid)?;
        self.budget.charge_bytes(length)?;
        let mut bytes = Vec::with_capacity(length);
        for index in (0_u32..).take(length) {
            bytes.push(view.get::<_, u8>(index).map_err(|_| invalid())?);
        }
        Ok(bytes)
    }

    /// A plain object: its prototype is `Object.prototype` or `null`, and every own key is
    /// an enumerable string. Its members keep their own-key order; each value is read with
    /// `[[Get]]`, so a getter runs, while the call is still being decoded.
    fn object(&mut self, object: &Object<'_>) -> Result<Map, CallError> {
        let prototype = self
            .keys
            .object_prototype
            .clone()
            .restore(object.ctx())
            .map_err(|_| invalid())?;
        match object.get_prototype() {
            None => {}
            Some(found) if found == prototype => {}
            Some(_) => return Err(invalid()),
        }
        let every = object
            .own_keys::<Atom>(Filter::new().string().symbol())
            .count();
        let enumerable = object
            .own_keys::<Atom>(Filter::new().string().enum_only())
            .count();
        if every != enumerable {
            return Err(invalid());
        }
        self.budget.enter()?;
        self.budget.charge_entries(enumerable)?;
        let mut members = Map::with_capacity(enumerable);
        for key in object.own_keys::<Atom>(Filter::new().string().enum_only()) {
            let key = key.map_err(|_| invalid())?;
            let name = key.to_js_string().map_err(|_| invalid()).and_then(|name| {
                service_string(name.into_value(), MAX_KEY_BYTES, self.keys).map_err(CallError::from)
            })?;
            self.budget.charge_key(name.len())?;
            let member = object.get(key).map_err(|_| invalid())?;
            let member = self.value(member)?;
            // Own keys are distinct and this one is within `MAX_KEY_BYTES`, so the map
            // cannot refuse it; were it to, the call is refused rather than cut short.
            let inserted = members.insert(name, member);
            debug_assert!(
                inserted.is_ok(),
                "own keys are distinct and within the key cap"
            );
            inserted.map_err(|_| invalid())?;
        }
        self.budget.leave();
        Ok(members)
    }
}

/// What an rquickjs buffer probe found. A probe that finds nothing (not a buffer, or a
/// detached one) throws a `TypeError` in the engine as it returns `None`; that throw is
/// the probe's own answer and is cleared here, so a decode that goes on leaves no
/// exception pending. An engine failure (memory exhaustion, an interrupt) stays pending
/// and refuses the call, so the caller's heap policy sees it.
fn probed<T>(ctx: &Ctx<'_>, found: Option<T>) -> Result<Option<T>, CallError> {
    if found.is_some() {
        return Ok(found);
    }
    let pending = ctx.catch();
    if pending.is_uncatchable_error() || out_of_memory(ctx, &pending) {
        drop(ctx.throw(pending));
        return Err(invalid());
    }
    Ok(None)
}

/// The length of a genuine array, an own data property no getter can replace.
fn length(array: &Object<'_>) -> Result<usize, CallError> {
    let length: Value = array.get("length").map_err(|_| invalid())?;
    let number = length.as_number().ok_or_else(invalid)?;
    if !(0.0..=f64::from(u32::MAX)).contains(&number) || number.fract() != 0.0 {
        return Err(invalid());
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an integral number in the u32 range converts exactly"
    )]
    Ok(number as u32 as usize)
}

/// A module's result as JS data: every array element and object member is an own data
/// property, so no inherited setter runs; bytes become a `Uint8Array` whose buffer is a copy
/// on the engine heap, so the heap limit still bounds what JS keeps. The result passed
/// [`Budget::result`], so the recursion is at most `MAX_VALUE_DEPTH` deep.
pub(super) fn encode<'js>(
    ctx: &Ctx<'js>,
    value: &dekto_module::Value,
) -> rquickjs::Result<Value<'js>> {
    Ok(match value {
        dekto_module::Value::Null => Value::new_null(ctx.clone()),
        dekto_module::Value::Bool(flag) => Value::new_bool(ctx.clone(), *flag),
        // `new_float` keeps `-0`, which `new_number` would turn into `0`.
        dekto_module::Value::Number(number) => Value::new_float(ctx.clone(), number.get()),
        dekto_module::Value::String(text) => {
            rquickjs::String::from_str(ctx.clone(), text)?.into_value()
        }
        dekto_module::Value::Bytes(bytes) => {
            rquickjs::TypedArray::<u8>::new_copy(ctx.clone(), bytes)?.into_value()
        }
        dekto_module::Value::Array(items) => {
            let array = rquickjs::Array::new(ctx.clone())?;
            for (index, item) in (0_u32..).zip(items) {
                define_own(array.as_object(), index, encode(ctx, item)?)?;
            }
            array.into_value()
        }
        dekto_module::Value::Object(members) => {
            let object = Object::new(ctx.clone())?;
            for (key, member) in members.iter() {
                define_own(&object, key, encode(ctx, member)?)?;
            }
            object.into_value()
        }
    })
}

/// A module's event as JS receives it, `{ module, event, value }`, as own data; the value
/// is encoded as a call's result is.
pub(crate) fn event<'js>(ctx: &Ctx<'js>, event: &Event) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "module", event.module())?;
    define_own(&object, "event", event.name())?;
    define_own(&object, "value", encode(ctx, event.value())?)?;
    Ok(object.into_value())
}
