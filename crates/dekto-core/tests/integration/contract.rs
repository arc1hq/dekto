//! Cross-language decode, application and rollback contract tests.
use dekto_core::*;
use proptest::prelude::*;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

mod common;
use common::*;
mod changes;
mod fixtures;
use changes::Mirror;
mod model;
mod transactions;
mod values;
