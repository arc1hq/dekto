//! The rule for module, function and event names, and the registry check built on it.

use std::collections::HashSet;
use std::iter;

use thiserror::Error;

use crate::limits::{
    MAX_DEFINITIONS, MAX_EVENTS, MAX_FUNCTIONS, MAX_MODULES, MAX_NAME_BYTES, MAX_PARAMETERS,
    MAX_SAFE_INTEGER, MAX_TYPE_NODES, MAX_VALUE_DEPTH,
};
use crate::module::Module;
use crate::types::{DefinitionKind, ModuleTypes, Type};

/// Checks that `name` is a valid module, function or event name: an ASCII letter, then
/// ASCII letters, digits and underscores, 1 to [`MAX_NAME_BYTES`] bytes in all.
///
/// # Errors
///
/// The first rule `name` breaks, as a [`NameError`].
pub fn validate_name(name: &str) -> Result<(), NameError> {
    let Some((first, rest)) = name.as_bytes().split_first() else {
        return Err(NameError::Empty);
    };
    if name.len() > MAX_NAME_BYTES {
        return Err(NameError::TooLong { bytes: name.len() });
    }
    if !first.is_ascii_alphabetic() {
        return Err(NameError::BadStart);
    }
    match rest
        .iter()
        .position(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_'))
    {
        Some(position) => Err(NameError::BadCharacter {
            index: position + 1,
        }),
        None => Ok(()),
    }
}

/// Why [`validate_name`] refused a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NameError {
    /// The name is empty.
    #[error("name is empty")]
    Empty,
    /// The name is over [`MAX_NAME_BYTES`] bytes.
    #[error("name is {bytes} bytes; the limit is {MAX_NAME_BYTES}")]
    TooLong {
        /// The name's length in bytes.
        bytes: usize,
    },
    /// The first character is not an ASCII letter.
    #[error("name does not start with an ASCII letter")]
    BadStart,
    /// A later character is not an ASCII letter, digit or underscore.
    #[error("name has a character other than an ASCII letter, digit or underscore at byte {index}")]
    BadCharacter {
        /// The byte offset of the first such character.
        index: usize,
    },
}

/// Checks that `text` is a valid enum text: 1 to [`MAX_NAME_BYTES`] bytes of UTF-8 with no
/// control character.
fn validate_enum_text(text: &str) -> Result<(), EnumTextError> {
    if text.is_empty() {
        return Err(EnumTextError::Empty);
    }
    if text.len() > MAX_NAME_BYTES {
        return Err(EnumTextError::TooLong { bytes: text.len() });
    }
    match text
        .char_indices()
        .find(|(_, character)| character.is_control())
    {
        Some((index, _)) => Err(EnumTextError::ControlCharacter { index }),
        None => Ok(()),
    }
}

/// Why [`check_registry`] refused one text of a typed module's enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EnumTextError {
    /// The text is empty.
    #[error("text is empty")]
    Empty,
    /// The text is over [`MAX_NAME_BYTES`] bytes.
    #[error("text is {bytes} bytes; the limit is {MAX_NAME_BYTES}")]
    TooLong {
        /// The text's length in bytes.
        bytes: usize,
    },
    /// The text holds a control character.
    #[error("text has a control character at byte {index}")]
    ControlCharacter {
        /// The byte offset of the first one.
        index: usize,
    },
}

/// Checks the modules one runner registers. It refuses:
///
/// - more than [`MAX_MODULES`] modules, a module name that breaks the name rule
///   ([`validate_name`]) and a module name used twice;
/// - a module that lists more than [`MAX_FUNCTIONS`] functions, a function name that breaks
///   the rule and a function listed twice in one module.
///
/// For a typed module, one whose [`Module::types`] is `Some`, it also refuses:
///
/// - declared functions that are not exactly the listed ones, in the same order;
/// - a function with more than [`MAX_PARAMETERS`] parameters, more than [`MAX_EVENTS`]
///   events and more than [`MAX_DEFINITIONS`] record and enum definitions;
/// - more than [`MAX_TYPE_NODES`] type nodes, counted as every inline [`Type`] of every
///   parameter, result, event payload and record field counting one (so `Option<Vec<u32>>`
///   is three), plus one per record field and one per enum text; a definition itself and
///   a [`Type::Ref`]'s target count nothing more;
/// - an inline type of a parameter, result, event payload or record field nested deeper
///   than [`MAX_VALUE_DEPTH`] levels, the type itself being level one (so
///   `Option<Vec<u32>>` is three levels deep and a [`Type::Ref`] one);
/// - a [`Type::Integer`] whose `min` or `max` is outside ±[`MAX_SAFE_INTEGER`], or whose
///   `min` is greater than its `max`;
/// - a [`Type::Ref`] to a name that is none of the module's definitions;
/// - a parameter, event, definition or record field name that breaks the name rule, and a
///   parameter declared twice in one function, an event twice in one module or a field
///   twice in one record;
/// - two distinct Rust types defined under one name ([`ModuleTypes::clash`]);
/// - an enum text that is empty, over [`MAX_NAME_BYTES`] bytes or holds a control
///   character, and a text listed twice in one enum.
///
/// Each kind of name has its own scope: a function, an event and a definition may share a
/// name, and so may parameters of different functions or fields of different records.
/// Names compare byte for byte, so `files` and `Files` are distinct. It runs in time linear
/// in the number of modules and their declarations.
///
/// # Errors
///
/// The first problem found, in registration order, as a [`RegistryError`]. Within one
/// typed module the counts, the depth, the integer ranges and the refs are checked, in that
/// order, before the names.
pub fn check_registry<'module>(
    modules: impl IntoIterator<Item = &'module dyn Module>,
) -> Result<(), RegistryError> {
    let mut module_names = HashSet::new();
    // The names of one scope at a time: one module's functions or events, one function's
    // parameters, one record's fields or one enum's texts.
    let mut scope = HashSet::new();
    for module in modules {
        if module_names.len() == MAX_MODULES {
            return Err(RegistryError::TooManyModules { limit: MAX_MODULES });
        }
        let name = module.name();
        validate_name(name).map_err(|error| RegistryError::ModuleName {
            module: name,
            error,
        })?;
        if !module_names.insert(name) {
            return Err(RegistryError::DuplicateModule { module: name });
        }
        if module.functions().len() > MAX_FUNCTIONS {
            return Err(RegistryError::TooManyFunctions {
                module: name,
                limit: MAX_FUNCTIONS,
            });
        }
        scope.clear();
        for &function in module.functions() {
            validate_name(function).map_err(|error| RegistryError::FunctionName {
                module: name,
                function,
                error,
            })?;
            if !scope.insert(function) {
                return Err(RegistryError::DuplicateFunction {
                    module: name,
                    function,
                });
            }
        }
        if let Some(types) = module.types() {
            check_types(name, module.functions(), types, &mut scope)?;
        }
    }
    Ok(())
}

/// The typed-module part of [`check_registry`] for module `module`, whose listed functions
/// are `functions` and have passed the name checks already.
fn check_types(
    module: &'static str,
    functions: &[&'static str],
    types: &ModuleTypes,
    scope: &mut HashSet<&'static str>,
) -> Result<(), RegistryError> {
    let declared = types.functions();
    if declared.len() != functions.len()
        || declared
            .iter()
            .zip(functions)
            .any(|(function, &listed)| function.name != listed)
    {
        return Err(RegistryError::FunctionTypesMismatch { module });
    }
    if let Some(function) = declared
        .iter()
        .find(|function| function.parameters.len() > MAX_PARAMETERS)
    {
        return Err(RegistryError::TooManyParameters {
            module,
            function: function.name,
            limit: MAX_PARAMETERS,
        });
    }
    if types.events().len() > MAX_EVENTS {
        return Err(RegistryError::TooManyEvents {
            module,
            limit: MAX_EVENTS,
        });
    }
    // Before the node count, whose walk visits every definition: an empty record or enum
    // charges no node, so only this bounds that walk.
    if types.definitions().len() > MAX_DEFINITIONS {
        return Err(RegistryError::TooManyDefinitions {
            module,
            limit: MAX_DEFINITIONS,
        });
    }
    if !within_type_node_limit(types) {
        return Err(RegistryError::TooManyTypeNodes {
            module,
            limit: MAX_TYPE_NODES,
        });
    }
    // These three walk every inline type, so they run after the node count bounds them.
    if !within_depth_limit(types) {
        return Err(RegistryError::TypeTooDeep {
            module,
            limit: MAX_VALUE_DEPTH,
        });
    }
    check_integer_ranges(module, types)?;
    check_refs(module, types, scope)?;
    check_signature_names(module, types, scope)?;
    if let Some(definition) = types.clash() {
        return Err(RegistryError::DefinitionClash { module, definition });
    }
    check_definition_names(module, types, scope)
}

/// The names of `types`' parameters and events, for [`check_types`].
fn check_signature_names(
    module: &'static str,
    types: &ModuleTypes,
    scope: &mut HashSet<&'static str>,
) -> Result<(), RegistryError> {
    for function in types.functions() {
        scope.clear();
        for parameter in &function.parameters {
            validate_name(parameter.name).map_err(|error| RegistryError::ParameterName {
                module,
                function: function.name,
                parameter: parameter.name,
                error,
            })?;
            if !scope.insert(parameter.name) {
                return Err(RegistryError::DuplicateParameter {
                    module,
                    function: function.name,
                    parameter: parameter.name,
                });
            }
        }
    }
    scope.clear();
    for event in types.events() {
        validate_name(event.name).map_err(|error| RegistryError::EventName {
            module,
            event: event.name,
            error,
        })?;
        if !scope.insert(event.name) {
            return Err(RegistryError::DuplicateEvent {
                module,
                event: event.name,
            });
        }
    }
    Ok(())
}

/// The names of `types`' definitions, record fields and enum texts, for [`check_types`].
fn check_definition_names(
    module: &'static str,
    types: &ModuleTypes,
    scope: &mut HashSet<&'static str>,
) -> Result<(), RegistryError> {
    // Definition names are distinct already: a `TypeSet` registers each name once.
    for definition in types.definitions() {
        validate_name(definition.name).map_err(|error| RegistryError::DefinitionName {
            module,
            definition: definition.name,
            error,
        })?;
        scope.clear();
        match &definition.kind {
            DefinitionKind::Record { fields } => {
                for field in fields {
                    validate_name(field.key).map_err(|error| RegistryError::FieldName {
                        module,
                        definition: definition.name,
                        field: field.key,
                        error,
                    })?;
                    if !scope.insert(field.key) {
                        return Err(RegistryError::DuplicateField {
                            module,
                            definition: definition.name,
                            field: field.key,
                        });
                    }
                }
            }
            DefinitionKind::Enum { values } => {
                for &text in *values {
                    validate_enum_text(text).map_err(|error| RegistryError::EnumText {
                        module,
                        definition: definition.name,
                        text,
                        error,
                    })?;
                    if !scope.insert(text) {
                        return Err(RegistryError::DuplicateEnumText {
                            module,
                            definition: definition.name,
                            text,
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

/// Whether `types` holds at most [`MAX_TYPE_NODES`] type nodes, counted as
/// [`check_registry`] says. Counting stops one node past the limit, so a module however
/// large costs at most that many steps after its functions, parameters and events are
/// bounded.
fn within_type_node_limit(types: &ModuleTypes) -> bool {
    let mut nodes = NodeBudget {
        remaining: MAX_TYPE_NODES,
    };
    types.functions().iter().all(|function| {
        function
            .parameters
            .iter()
            .all(|parameter| nodes.charge_type(&parameter.value_type))
            && nodes.charge_type(&function.result)
    }) && types
        .events()
        .iter()
        .all(|event| nodes.charge_type(&event.payload))
        && types
            .definitions()
            .iter()
            .all(|definition| match &definition.kind {
                DefinitionKind::Record { fields } => fields
                    .iter()
                    .all(|field| nodes.charge(1) && nodes.charge_type(&field.value_type)),
                DefinitionKind::Enum { values } => nodes.charge(values.len()),
            })
}

/// Whether every inline type `types` declares is nested at most [`MAX_VALUE_DEPTH`] levels
/// deep, as [`check_registry`] counts them, which is the depth the CLI that reads the
/// module types allows.
fn within_depth_limit(types: &ModuleTypes) -> bool {
    inline_types(types).all(|value_type| nesting(value_type).count() <= MAX_VALUE_DEPTH)
}

/// Refuses the first [`Type::Integer`] `types` declares whose ends are not both within
/// ±[`MAX_SAFE_INTEGER`] with `min` at most `max`, the ranges the CLI that reads the module
/// types allows.
fn check_integer_ranges(module: &'static str, types: &ModuleTypes) -> Result<(), RegistryError> {
    let safe = -MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER;
    for innermost in innermost_types(types) {
        match *innermost {
            Type::Integer { min, max }
                if !(safe.contains(&min) && safe.contains(&max) && min <= max) =>
            {
                return Err(RegistryError::IntegerRange { module, min, max });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Refuses the first [`Type::Ref`] `types` declares whose name is none of its definitions'.
/// A ref to the definition it stands in, or to one described after it, is valid.
fn check_refs(
    module: &'static str,
    types: &ModuleTypes,
    scope: &mut HashSet<&'static str>,
) -> Result<(), RegistryError> {
    scope.clear();
    scope.extend(types.definitions().iter().map(|definition| definition.name));
    for innermost in innermost_types(types) {
        match *innermost {
            Type::Ref { name } if !scope.contains(name) => {
                return Err(RegistryError::UnknownDefinition {
                    module,
                    definition: name,
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Every inline type `types` declares: each function's parameters and result, then each
/// event's payload, then each record field's type.
fn inline_types(types: &ModuleTypes) -> impl Iterator<Item = &Type> {
    let signatures = types.functions().iter().flat_map(|function| {
        function
            .parameters
            .iter()
            .map(|parameter| &parameter.value_type)
            .chain(iter::once(&function.result))
    });
    let payloads = types.events().iter().map(|event| &event.payload);
    let fields = types
        .definitions()
        .iter()
        .flat_map(|definition| match &definition.kind {
            DefinitionKind::Record { fields } => fields.as_slice(),
            DefinitionKind::Enum { .. } => &[],
        })
        .map(|field| &field.value_type);
    signatures.chain(payloads).chain(fields)
}

/// The innermost type of each of [`inline_types`], where every [`Type::Integer`] and
/// [`Type::Ref`] stands, since neither holds another type.
fn innermost_types(types: &ModuleTypes) -> impl Iterator<Item = &Type> {
    inline_types(types).map(innermost)
}

/// The last type of [`nesting`]`(value_type)`: the one that holds no other.
fn innermost(value_type: &Type) -> &Type {
    let mut node = value_type;
    while let Type::Array { items: inner }
    | Type::Optional { of: inner }
    | Type::Map { values: inner } = node
    {
        node = inner;
    }
    node
}

/// `value_type`, then each type nested in it, outermost first: one per level. Every
/// compound [`Type`] holds exactly one inner type, so this is a chain, walked without
/// recursion.
fn nesting(value_type: &Type) -> impl Iterator<Item = &Type> {
    iter::successors(Some(value_type), |&node| match node {
        Type::Array { items: inner }
        | Type::Optional { of: inner }
        | Type::Map { values: inner } => Some(&**inner),
        Type::Null
        | Type::Boolean
        | Type::Number
        | Type::Integer { .. }
        | Type::String
        | Type::Bytes
        | Type::Ref { .. }
        | Type::Any => None,
    })
}

/// The type nodes a module may still declare.
struct NodeBudget {
    remaining: usize,
}

impl NodeBudget {
    /// Takes `nodes` from what remains; `false`, taking nothing, when fewer remain.
    fn charge(&mut self, nodes: usize) -> bool {
        match self.remaining.checked_sub(nodes) {
            Some(remaining) => {
                self.remaining = remaining;
                true
            }
            None => false,
        }
    }

    /// Takes one node for `value_type` and one for each type nested in it; `false` once
    /// none remain.
    fn charge_type(&mut self, value_type: &Type) -> bool {
        nesting(value_type).all(|_| self.charge(1))
    }
}

/// Why [`check_registry`] refused a set of modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RegistryError {
    /// More than [`MAX_MODULES`] modules.
    #[error("more than {limit} native modules are registered")]
    TooManyModules {
        /// [`MAX_MODULES`].
        limit: usize,
    },
    /// A module's name breaks the name rule.
    #[error("native module name {module:?} is invalid: {error}")]
    ModuleName {
        /// The module's name.
        module: &'static str,
        /// The rule it breaks.
        error: NameError,
    },
    /// Two modules have the same name.
    #[error("two native modules are named {module:?}")]
    DuplicateModule {
        /// The repeated name.
        module: &'static str,
    },
    /// A module lists more than [`MAX_FUNCTIONS`] functions.
    #[error("native module {module:?} lists more than {limit} functions")]
    TooManyFunctions {
        /// The module's name.
        module: &'static str,
        /// [`MAX_FUNCTIONS`].
        limit: usize,
    },
    /// A function's name breaks the name rule.
    #[error("function name {function:?} of native module {module:?} is invalid: {error}")]
    FunctionName {
        /// The module's name.
        module: &'static str,
        /// The function's name.
        function: &'static str,
        /// The rule it breaks.
        error: NameError,
    },
    /// One module lists the same function twice.
    #[error("native module {module:?} lists function {function:?} twice")]
    DuplicateFunction {
        /// The module's name.
        module: &'static str,
        /// The repeated function name.
        function: &'static str,
    },
    /// A typed module's declared functions are not exactly its listed functions, in order.
    #[error("native module {module:?} declares types for functions other than those it lists")]
    FunctionTypesMismatch {
        /// The module's name.
        module: &'static str,
    },
    /// A typed function declares more than [`MAX_PARAMETERS`] parameters.
    #[error(
        "function {function:?} of native module {module:?} declares more than {limit} parameters"
    )]
    TooManyParameters {
        /// The module's name.
        module: &'static str,
        /// The function's name.
        function: &'static str,
        /// [`MAX_PARAMETERS`].
        limit: usize,
    },
    /// A typed module declares more than [`MAX_EVENTS`] events.
    #[error("native module {module:?} declares more than {limit} events")]
    TooManyEvents {
        /// The module's name.
        module: &'static str,
        /// [`MAX_EVENTS`].
        limit: usize,
    },
    /// A typed module declares more than [`MAX_DEFINITIONS`] records and enums.
    #[error("native module {module:?} declares more than {limit} record and enum definitions")]
    TooManyDefinitions {
        /// The module's name.
        module: &'static str,
        /// [`MAX_DEFINITIONS`].
        limit: usize,
    },
    /// A typed module declares an inline type nested deeper than [`MAX_VALUE_DEPTH`] levels.
    #[error("native module {module:?} declares a type nested deeper than {limit} levels")]
    TypeTooDeep {
        /// The module's name.
        module: &'static str,
        /// [`MAX_VALUE_DEPTH`].
        limit: usize,
    },
    /// A typed module's declarations hold more than [`MAX_TYPE_NODES`] type nodes.
    #[error("native module {module:?} declares more than {limit} type nodes")]
    TooManyTypeNodes {
        /// The module's name.
        module: &'static str,
        /// [`MAX_TYPE_NODES`].
        limit: usize,
    },
    /// A typed module declares a [`Type::Integer`] whose `min` or `max` is outside
    /// ±[`MAX_SAFE_INTEGER`], or whose `min` is greater than its `max`.
    #[error(
        "native module {module:?} declares integers from {min} to {max}; a range must run \
         upward within -{MAX_SAFE_INTEGER} to {MAX_SAFE_INTEGER}"
    )]
    IntegerRange {
        /// The module's name.
        module: &'static str,
        /// The type's `min`.
        min: i64,
        /// The type's `max`.
        max: i64,
    },
    /// A typed module declares a [`Type::Ref`] to a name that is none of its definitions.
    #[error(
        "native module {module:?} refers to {definition:?}, which is not one of its definitions"
    )]
    UnknownDefinition {
        /// The module's name.
        module: &'static str,
        /// The name the ref gives.
        definition: &'static str,
    },
    /// A parameter's name breaks the name rule.
    #[error(
        "parameter name {parameter:?} of function {function:?} of native module {module:?} is \
         invalid: {error}"
    )]
    ParameterName {
        /// The module's name.
        module: &'static str,
        /// The function's name.
        function: &'static str,
        /// The parameter's name.
        parameter: &'static str,
        /// The rule it breaks.
        error: NameError,
    },
    /// One function declares the same parameter name twice.
    #[error(
        "function {function:?} of native module {module:?} declares parameter {parameter:?} twice"
    )]
    DuplicateParameter {
        /// The module's name.
        module: &'static str,
        /// The function's name.
        function: &'static str,
        /// The repeated parameter name.
        parameter: &'static str,
    },
    /// An event's name breaks the name rule.
    #[error("event name {event:?} of native module {module:?} is invalid: {error}")]
    EventName {
        /// The module's name.
        module: &'static str,
        /// The event's name.
        event: &'static str,
        /// The rule it breaks.
        error: NameError,
    },
    /// One module declares the same event twice.
    #[error("native module {module:?} declares event {event:?} twice")]
    DuplicateEvent {
        /// The module's name.
        module: &'static str,
        /// The repeated event name.
        event: &'static str,
    },
    /// Two distinct Rust types in one module are defined under the same name.
    #[error("two distinct types of native module {module:?} are defined as {definition:?}")]
    DefinitionClash {
        /// The module's name.
        module: &'static str,
        /// The name both use.
        definition: &'static str,
    },
    /// A record's or enum's name breaks the name rule.
    #[error("definition name {definition:?} of native module {module:?} is invalid: {error}")]
    DefinitionName {
        /// The module's name.
        module: &'static str,
        /// The definition's name.
        definition: &'static str,
        /// The rule it breaks.
        error: NameError,
    },
    /// A record field's key breaks the name rule.
    #[error(
        "field name {field:?} of record {definition:?} of native module {module:?} is invalid: \
         {error}"
    )]
    FieldName {
        /// The module's name.
        module: &'static str,
        /// The record's name.
        definition: &'static str,
        /// The field's key.
        field: &'static str,
        /// The rule it breaks.
        error: NameError,
    },
    /// One record declares the same field key twice.
    #[error("record {definition:?} of native module {module:?} declares field {field:?} twice")]
    DuplicateField {
        /// The module's name.
        module: &'static str,
        /// The record's name.
        definition: &'static str,
        /// The repeated key.
        field: &'static str,
    },
    /// An enum text is empty, too long or holds a control character.
    #[error("text {text:?} of enum {definition:?} of native module {module:?} is invalid: {error}")]
    EnumText {
        /// The module's name.
        module: &'static str,
        /// The enum's name.
        definition: &'static str,
        /// The text.
        text: &'static str,
        /// The rule it breaks.
        error: EnumTextError,
    },
    /// One enum lists the same text twice.
    #[error("enum {definition:?} of native module {module:?} lists text {text:?} twice")]
    DuplicateEnumText {
        /// The module's name.
        module: &'static str,
        /// The enum's name.
        definition: &'static str,
        /// The repeated text.
        text: &'static str,
    },
}
