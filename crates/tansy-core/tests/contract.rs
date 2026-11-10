//! Cross-language decode, application and rollback contract tests.
// Assertions and indexing in tests make failure locations explicit.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use proptest::prelude::*;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use tansy_core::*;

mod contract {
    use super::*;
    mod common;
    use common::*;
    mod changes;
    mod fixtures;
    use changes::Mirror;
    mod model;
    mod transactions;
    mod values;
}
