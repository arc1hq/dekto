//! What `dekto-runner --module-types` prints: every registered module's declarations as one
//! line of JSON, format 1 of docs/dev.md "Module types", which `dekto dev` reads to write the
//! app's TypeScript declarations.
//!
//! Each member is written by hand, like [`ModuleVersions`](super::ModuleVersions), so the
//! member order is the documented one and dekto-module needs no serde.
use super::Modules;
use dekto_module::{
    Definition, DefinitionKind, EventType, Field, FunctionType, Module, ModuleTypes, Parameter,
    RegistryError, Type, check_registry,
};
use serde::ser::{Serialize, SerializeStruct, Serializer};

/// The format of the document, its `format` member.
const FORMAT: u32 = 1;

/// The exact text `dekto-runner --module-types` prints for `modules`: one line of compact
/// JSON in format 1, ending in `\n`. Modules come in registration order, functions and
/// events in declaration order, and definitions in the order they were first described,
/// so the same registry always gives the same bytes. A typed module states `events` and
/// `definitions` even when they are empty; an untyped one states its function names only.
///
/// # Errors
///
/// [`ModuleTypesError::Registry`] when [`check_registry`] refuses `modules`, as the runner
/// would before printing anything, and [`ModuleTypesError::Json`] when serde cannot write
/// the text.
pub fn module_types_json(modules: &Modules) -> Result<String, ModuleTypesError> {
    let registry = || modules.0.iter().map(AsRef::as_ref);
    check_registry(registry())?;
    Ok(json(registry())?)
}

/// Why [`module_types_json`] wrote no text.
#[derive(Debug, thiserror::Error)]
pub enum ModuleTypesError {
    /// The registry breaks a rule of [`check_registry`].
    #[error(transparent)]
    Registry(#[from] RegistryError),
    /// serde could not write the JSON.
    #[error("could not write the module types: {0}")]
    Json(#[from] serde_json::Error),
}

/// The text [`module_types_json`] describes, for `modules`, which
/// [`check_registry`] accepted: that check bounds how deep the writer recurses.
pub(super) fn json<'module>(
    modules: impl Iterator<Item = &'module dyn Module>,
) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(&Document(modules.map(Declared).collect()))?;
    text.push('\n');
    Ok(text)
}

/// The whole document.
struct Document<'module>(Vec<Declared<'module>>);

impl Serialize for Document<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut document = serializer.serialize_struct("Document", 2)?;
        document.serialize_field("format", &FORMAT)?;
        document.serialize_field("modules", &self.0)?;
        document.end()
    }
}

/// One module, typed or not.
struct Declared<'module>(&'module dyn Module);

impl Serialize for Declared<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let module = self.0;
        let types = module.types();
        let members = if types.is_some() { 6 } else { 4 };
        let mut declared = serializer.serialize_struct("Module", members)?;
        declared.serialize_field("name", module.name())?;
        declared.serialize_field("version", &module.version())?;
        declared.serialize_field("typed", &types.is_some())?;
        match types {
            Some(types) => typed_members(&mut declared, types)?,
            None => declared.serialize_field(
                "functions",
                &List(module.functions().iter().map(|&name| Untyped(name))),
            )?,
        }
        declared.end()
    }
}

/// A typed module's `functions`, `events` and `definitions`.
fn typed_members<S: SerializeStruct>(
    declared: &mut S,
    types: &ModuleTypes,
) -> Result<(), S::Error> {
    declared.serialize_field("functions", &List(types.functions().iter().map(Function)))?;
    declared.serialize_field("events", &List(types.events().iter().map(Event)))?;
    declared.serialize_field(
        "definitions",
        &List(types.definitions().iter().map(Defined)),
    )
}

/// A JSON array of the items an iterator gives, written as it goes.
struct List<Items>(Items);

impl<Items, Item> Serialize for List<Items>
where
    Items: Iterator<Item = Item> + Clone,
    Item: Serialize,
{
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.clone())
    }
}

/// A function of an untyped module: its name only.
struct Untyped(&'static str);

impl Serialize for Untyped {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut function = serializer.serialize_struct("Function", 1)?;
        function.serialize_field("name", self.0)?;
        function.end()
    }
}

struct Function<'types>(&'types FunctionType);

impl Serialize for Function<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut function = serializer.serialize_struct("Function", 3)?;
        function.serialize_field("name", self.0.name)?;
        function.serialize_field(
            "parameters",
            &List(self.0.parameters.iter().map(Named::parameter)),
        )?;
        function.serialize_field("result", &Inline(&self.0.result))?;
        function.end()
    }
}

struct Event<'types>(&'types EventType);

impl Serialize for Event<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Named {
            key: "name",
            name: self.0.name,
            value_type: &self.0.payload,
        }
        .serialize(serializer)
    }
}

/// A parameter, an event or a record field: `{ <key>: name, "type": type }`.
struct Named<'types> {
    key: &'static str,
    name: &'static str,
    value_type: &'types Type,
}

impl<'types> Named<'types> {
    fn parameter(parameter: &'types Parameter) -> Self {
        Self {
            key: "name",
            name: parameter.name,
            value_type: &parameter.value_type,
        }
    }

    fn field(field: &'types Field) -> Self {
        Self {
            key: "key",
            name: field.key,
            value_type: &field.value_type,
        }
    }
}

impl Serialize for Named<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut named = serializer.serialize_struct("Named", 2)?;
        named.serialize_field(self.key, self.name)?;
        named.serialize_field("type", &Inline(self.value_type))?;
        named.end()
    }
}

/// A record or enum definition.
struct Defined<'types>(&'types Definition);

impl Serialize for Defined<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut definition = serializer.serialize_struct("Definition", 3)?;
        definition.serialize_field("name", self.0.name)?;
        match &self.0.kind {
            DefinitionKind::Record { fields } => {
                definition.serialize_field("kind", "record")?;
                definition.serialize_field("fields", &List(fields.iter().map(Named::field)))?;
            }
            DefinitionKind::Enum { values } => {
                definition.serialize_field("kind", "enum")?;
                definition.serialize_field("values", values)?;
            }
        }
        definition.end()
    }
}

/// An inline type. It recurses once per nesting level, which [`check_registry`] bounds by
/// `MAX_VALUE_DEPTH`.
struct Inline<'types>(&'types Type);

impl Serialize for Inline<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (kind, members) = match self.0 {
            Type::Null => ("null", 1),
            Type::Boolean => ("boolean", 1),
            Type::Number => ("number", 1),
            Type::Integer { .. } => ("integer", 3),
            Type::String => ("string", 1),
            Type::Bytes => ("bytes", 1),
            Type::Array { .. } => ("array", 2),
            Type::Optional { .. } => ("optional", 2),
            Type::Map { .. } => ("map", 2),
            Type::Ref { .. } => ("ref", 2),
            Type::Any => ("any", 1),
        };
        let mut inline = serializer.serialize_struct("Type", members)?;
        inline.serialize_field("kind", kind)?;
        match self.0 {
            Type::Integer { min, max } => {
                inline.serialize_field("min", min)?;
                inline.serialize_field("max", max)?;
            }
            Type::Array { items } => inline.serialize_field("items", &Inline(items))?,
            Type::Optional { of } => inline.serialize_field("of", &Inline(of))?,
            Type::Map { values } => inline.serialize_field("values", &Inline(values))?,
            Type::Ref { name } => inline.serialize_field("name", name)?,
            Type::Null | Type::Boolean | Type::Number | Type::String | Type::Bytes | Type::Any => {}
        }
        inline.end()
    }
}
