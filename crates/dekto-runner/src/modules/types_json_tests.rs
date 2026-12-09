//! `--module-types` output: `fixtures/module-types/example.json`, which `dekto-cli` renders,
//! from Rust modules that declare the same things, and the exact bytes of a small registry.
use super::{ModuleTypesError, Modules, Registered, module_types_json};
use dekto_module::{
    Arguments, Bytes, Context, Events, Functions, Module, ModuleError, RegistryError, Typed,
    TypedModule, Value,
};
use std::collections::BTreeMap;

dekto_module::string_enum! {
    enum Encoding { Utf8 = "utf8", Latin1 = "latin1" }
}

dekto_module::string_enum! {
    enum EntryKind { File = "file", Directory = "directory", SymbolicLink = "symbolic-link" }
}

dekto_module::record! {
    struct ReadOptions {
        encoding: Encoding,
        max_bytes: Option<u32> = "maxBytes",
        range: Option<Range>,
    }
}

dekto_module::record! {
    struct Range {
        start: u64,
        end: u64,
    }
}

dekto_module::record! {
    struct Entry {
        name: String,
        size: u64,
        modified: Option<f64>,
        kind: EntryKind,
        children: Option<Vec<Entry>>,
        attributes: BTreeMap<String, String>,
    }
}

dekto_module::record! {
    struct Progress {
        done: u32,
        total: u32,
        current: Option<Entry>,
    }
}

/// What every handler here returns: only the declarations are read.
fn unused<T>() -> Result<T, ModuleError> {
    Err(ModuleError::new(
        "unused",
        "only this module's declarations are tested",
    ))
}

/// The fixture's `files`: every kind, records in records, a record that holds itself, enums
/// and two events.
struct Files;

impl Files {
    fn read_text(
        _: &mut Self,
        _: &Context,
        _: String,
        _: Option<ReadOptions>,
    ) -> Result<String, ModuleError> {
        unused()
    }

    fn read_bytes(_: &mut Self, _: &Context, _: String) -> Result<Bytes, ModuleError> {
        unused()
    }

    fn stat(_: &mut Self, _: &Context, _: String) -> Result<Entry, ModuleError> {
        unused()
    }

    fn find(
        _: &mut Self,
        _: &Context,
        _: Option<String>,
        _: String,
        _: Option<u32>,
    ) -> Result<Vec<String>, ModuleError> {
        unused()
    }

    fn write(_: &mut Self, _: &Context, _: String, _: Bytes, _: i64) -> Result<(), ModuleError> {
        unused()
    }

    fn sizes(
        _: &mut Self,
        _: &Context,
        _: Vec<String>,
    ) -> Result<BTreeMap<String, Option<u64>>, ModuleError> {
        unused()
    }
}

impl TypedModule for Files {
    const NAME: &'static str = "files";
    const VERSION: u32 = 2;

    fn declare(functions: &mut Functions<Self>, events: &mut Events) {
        functions
            .add("readText", ["path", "options"], Self::read_text)
            .add("readBytes", ["path"], Self::read_bytes)
            .add("stat", ["path"], Self::stat)
            .add("find", ["root", "pattern", "limit"], Self::find)
            .add("write", ["path", "data", "offset"], Self::write)
            .add("sizes", ["paths"], Self::sizes);
        events
            .add(dekto_module::EventName::<Vec<String>>::new("changed"))
            .add(dekto_module::EventName::<Progress>::new("progress"));
    }
}

/// The fixture's `settings`: `any`, the scalar kinds, an `i32` and no events or definitions.
struct Settings;

impl Settings {
    fn get(_: &mut Self, _: &Context, _: String, _: Option<Value>) -> Result<Value, ModuleError> {
        unused()
    }

    fn set(_: &mut Self, _: &Context, _: String, _: Value) -> Result<(), ModuleError> {
        unused()
    }

    fn all(_: &mut Self, _: &Context) -> Result<BTreeMap<String, Value>, ModuleError> {
        unused()
    }

    fn configure(_: &mut Self, _: &Context, _: bool, _: f64, _: i32) -> Result<bool, ModuleError> {
        unused()
    }
}

impl TypedModule for Settings {
    const NAME: &'static str = "settings";
    const VERSION: u32 = 1;

    fn declare(functions: &mut Functions<Self>, _: &mut Events) {
        functions
            .add("get", ["key", "default"], Self::get)
            .add("set", ["key", "value"], Self::set)
            .add("all", [], Self::all)
            .add("configure", ["enabled", "ratio", "level"], Self::configure);
    }
}

/// An untyped module, named and listing what it is given.
struct Untyped {
    name: &'static str,
    version: u32,
    listed: &'static [&'static str],
}

impl Module for Untyped {
    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn functions(&self) -> &[&'static str] {
        self.listed
    }

    fn call(&mut self, _: &str, _: Arguments, _: &Context) -> Result<Value, ModuleError> {
        unused()
    }
}

fn parsed(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_example_fixture_is_what_modules_declaring_it_print() {
    let modules = Modules::new()
        .with(Typed::new(Files))
        .with(Typed::new(Settings))
        .with(Untyped {
            name: "legacy",
            version: 3,
            listed: &["ping", "pong"],
        });
    let text = module_types_json(&modules).unwrap();
    assert_eq!(
        parsed(&text),
        parsed(include_str!(
            "../../../../fixtures/module-types/example.json"
        ))
    );
    // The command prints the same text from the checked registry.
    let registered = Registered::check(modules).unwrap();
    assert_eq!(registered.types_json().unwrap(), text);
}

/// A typed module with one function, one event and no definitions.
struct Clock;

impl Clock {
    fn now(_: &mut Self, _: &Context, _: Option<bool>) -> Result<u8, ModuleError> {
        unused()
    }
}

impl TypedModule for Clock {
    const NAME: &'static str = "clock";
    const VERSION: u32 = 7;

    fn declare(functions: &mut Functions<Self>, events: &mut Events) {
        functions.add("now", ["utc"], Self::now);
        events.add(dekto_module::EventName::<()>::new("tick"));
    }
}

#[test]
fn the_text_is_one_compact_line_with_members_in_the_documented_order() {
    let modules = Modules::new().with(Typed::new(Clock)).with(Untyped {
        name: "legacy",
        version: 0,
        listed: &[],
    });
    assert_eq!(
        module_types_json(&modules).unwrap(),
        "{\"format\":1,\"modules\":[{\"name\":\"clock\",\"version\":7,\"typed\":true,\
         \"functions\":[{\"name\":\"now\",\"parameters\":[{\"name\":\"utc\",\"type\":\
         {\"kind\":\"optional\",\"of\":{\"kind\":\"boolean\"}}}],\"result\":{\"kind\":\
         \"integer\",\"min\":0,\"max\":255}}],\"events\":[{\"name\":\"tick\",\"type\":\
         {\"kind\":\"null\"}}],\"definitions\":[]},{\"name\":\"legacy\",\"version\":0,\
         \"typed\":false,\"functions\":[]}]}\n"
    );
    assert_eq!(
        module_types_json(&Modules::new()).unwrap(),
        "{\"format\":1,\"modules\":[]}\n"
    );
}

#[test]
fn a_registry_the_runner_refuses_prints_nothing() {
    let modules = Modules::new().with(Typed::new(Clock)).with(Untyped {
        name: "clock",
        version: 1,
        listed: &[],
    });
    assert!(matches!(
        module_types_json(&modules),
        Err(ModuleTypesError::Registry(RegistryError::DuplicateModule {
            module: "clock"
        }))
    ));
}
