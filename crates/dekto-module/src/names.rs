//! The rule for module, function and event names, and the registry check built on it.

use std::collections::HashSet;

use thiserror::Error;

use crate::limits::{MAX_FUNCTIONS, MAX_MODULES, MAX_NAME_BYTES};
use crate::module::Module;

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

/// Checks the modules one runner registers: at most [`MAX_MODULES`] of them, each with a
/// valid, distinct name, and each with at most [`MAX_FUNCTIONS`] valid function names that
/// are distinct within it.
/// Names compare byte for byte, so `files` and `Files` are distinct. It runs in time linear
/// in the number of modules and functions.
///
/// # Errors
///
/// The first problem found, in registration order, as a [`RegistryError`].
pub fn check_registry<'module>(
    modules: impl IntoIterator<Item = &'module dyn Module>,
) -> Result<(), RegistryError> {
    let mut module_names = HashSet::new();
    let mut function_names = HashSet::new();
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
        function_names.clear();
        for &function in module.functions() {
            validate_name(function).map_err(|error| RegistryError::FunctionName {
                module: name,
                function,
                error,
            })?;
            if !function_names.insert(function) {
                return Err(RegistryError::DuplicateFunction {
                    module: name,
                    function,
                });
            }
        }
    }
    Ok(())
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
}
