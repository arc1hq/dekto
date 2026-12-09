//! What a typed module declares about itself: the type of each parameter, result and event,
//! and the named record and enum definitions they refer to.
//!
//! This is inert data. Nothing here checks names, counts or duplicates; the registry check
//! reads it and refuses what breaks a rule, so a module author's mistake is reported once,
//! at startup, rather than lost in a constructor.

use std::any::TypeId;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

/// The type of one value that crosses between JavaScript and a typed module.
///
/// Each variant is one `kind` of the module types document; a named record or enum is a
/// [`Type::Ref`] to its [`Definition`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// Only `null`.
    Null,
    /// A boolean.
    Boolean,
    /// Any finite number.
    Number,
    /// An integral number from `min` to `max`, both inclusive and both within
    /// ±[`MAX_SAFE_INTEGER`](crate::MAX_SAFE_INTEGER) for the types this crate describes.
    Integer {
        /// The smallest value allowed.
        min: i64,
        /// The largest value allowed.
        max: i64,
    },
    /// A string.
    String,
    /// Raw bytes (a `Uint8Array` in JavaScript).
    Bytes,
    /// An array whose every element is `items`.
    Array {
        /// The type of each element.
        items: Box<Type>,
    },
    /// `of`, or `null`; also absent where a record field or trailing parameter may be.
    Optional {
        /// The type when the value is not `null`.
        of: Box<Type>,
    },
    /// An object used as a dictionary: any string keys, each holding `values`.
    Map {
        /// The type of each member's value.
        values: Box<Type>,
    },
    /// The record or enum [`Definition`] called `name`.
    Ref {
        /// The definition's name.
        name: &'static str,
    },
    /// Any value at all.
    Any,
}

/// A named type a [`Type::Ref`] points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    /// The name refs use, unique within one module.
    pub name: &'static str,
    /// What the definition holds.
    pub kind: DefinitionKind,
}

/// What a [`Definition`] defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinitionKind {
    /// An object with exactly these members, in this order.
    Record {
        /// The members, in declaration order.
        fields: Vec<Field>,
    },
    /// A string that is one of these texts.
    Enum {
        /// The texts, in declaration order.
        values: &'static [&'static str],
    },
}

/// One member of a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The member's key in JavaScript.
    pub key: &'static str,
    /// The member's type; a [`Type::Optional`] member may be absent.
    pub value_type: Type,
}

/// One parameter of a typed function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    /// The parameter's name, for error messages and the generated TypeScript.
    pub name: &'static str,
    /// The parameter's type.
    pub value_type: Type,
}

/// The signature of one typed function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionType {
    /// The function's name, as JavaScript calls it.
    pub name: &'static str,
    /// Its parameters, in order.
    pub parameters: Vec<Parameter>,
    /// The type of the value its promise resolves to.
    pub result: Type,
}

/// One event a typed module declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventType {
    /// The event's name, as JavaScript listens for it.
    pub name: &'static str,
    /// The type of the value each listener receives.
    pub payload: Type,
}

/// The named definitions a module's types refer to, collected while they are described.
///
/// A [`Native`](crate::Native) type that is a record or an enum registers its definition
/// here the first time it is described and is a [`Type::Ref`] every time. Definitions keep
/// the order they were first described in. A record's name is registered before its fields
/// are described, so a record that contains itself (through `Box`, `Vec` or `Option`) is a
/// ref there and describing it ends.
///
/// Two distinct Rust types registered under one name are a clash. The first keeps the name,
/// the later one becomes a ref to it, and [`clash`](Self::clash) reports the name for the
/// registry check to refuse.
#[derive(Debug, Default)]
pub struct TypeSet {
    definitions: Vec<Definition>,
    /// Each registered name and the Rust type that registered it; holds exactly the names in
    /// `definitions`.
    owners: HashMap<&'static str, TypeId>,
    clash: Option<&'static str>,
}

impl TypeSet {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The ref to the record `Owner` defines as `name`. The first time, it registers the
    /// name, then calls `fields` to describe the members, which may describe `Owner` again.
    pub fn record<Owner: ?Sized + 'static>(
        &mut self,
        name: &'static str,
        fields: impl FnOnce(&mut Self) -> Vec<Field>,
    ) -> Type {
        if let Some(position) =
            self.register::<Owner>(name, DefinitionKind::Record { fields: Vec::new() })
        {
            let described = fields(self);
            *self.kind_mut(position) = DefinitionKind::Record { fields: described };
        }
        Type::Ref { name }
    }

    /// The ref to the enum `Owner` defines as `name` with the texts `values`, registering
    /// it the first time.
    pub fn enumeration<Owner: ?Sized + 'static>(
        &mut self,
        name: &'static str,
        values: &'static [&'static str],
    ) -> Type {
        self.register::<Owner>(name, DefinitionKind::Enum { values });
        Type::Ref { name }
    }

    /// The definitions registered so far, in the order they were first described.
    #[must_use]
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// The first name two distinct Rust types registered, if any.
    #[must_use]
    pub fn clash(&self) -> Option<&'static str> {
        self.clash
    }

    /// Registers `name` for `Owner` with `kind`, returning the new definition's position;
    /// `None` if the name was registered already, by `Owner` or (a clash) by another type.
    fn register<Owner: ?Sized + 'static>(
        &mut self,
        name: &'static str,
        kind: DefinitionKind,
    ) -> Option<usize> {
        let owner = TypeId::of::<Owner>();
        match self.owners.entry(name) {
            Entry::Occupied(registered) => {
                if *registered.get() != owner && self.clash.is_none() {
                    self.clash = Some(name);
                }
                None
            }
            Entry::Vacant(vacant) => {
                vacant.insert(owner);
                self.definitions.push(Definition { name, kind });
                Some(self.definitions.len() - 1)
            }
        }
    }

    /// The kind of the definition at `position`, which [`register`](Self::register)
    /// returned.
    #[expect(
        clippy::indexing_slicing,
        reason = "register returns only indices of definitions, and definitions never shrink"
    )]
    fn kind_mut(&mut self, position: usize) -> &mut DefinitionKind {
        &mut self.definitions[position].kind
    }
}

/// Everything one typed module declares: its functions, its events and the definitions
/// their types refer to.
#[derive(Debug)]
pub struct ModuleTypes {
    functions: Vec<FunctionType>,
    events: Vec<EventType>,
    definitions: Vec<Definition>,
    clash: Option<&'static str>,
}

impl ModuleTypes {
    /// The declarations of one module, whose types were described into `types`.
    #[must_use]
    pub fn new(functions: Vec<FunctionType>, events: Vec<EventType>, types: TypeSet) -> Self {
        Self {
            functions,
            events,
            definitions: types.definitions,
            clash: types.clash,
        }
    }

    /// The functions, in declaration order.
    #[must_use]
    pub fn functions(&self) -> &[FunctionType] {
        &self.functions
    }

    /// The events, in declaration order.
    #[must_use]
    pub fn events(&self) -> &[EventType] {
        &self.events
    }

    /// The definitions, in the order they were first described.
    #[must_use]
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// The first definition name two distinct Rust types registered, if any (see
    /// [`TypeSet::clash`]).
    #[must_use]
    pub fn clash(&self) -> Option<&'static str> {
        self.clash
    }
}

#[cfg(test)]
mod tests;
