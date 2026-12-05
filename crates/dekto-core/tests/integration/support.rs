//! Builders that every test module needs: node ids and batches at the current protocol
//! version, typed or decoded from the wire.
use dekto_core::{Batch, NodeId, Op, PROTOCOL_VERSION};

pub mod fixture;

/// The node id `value`. Panics if `value` is not a valid id, which is a broken fixture.
pub fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

/// A batch of typed `ops` at the current protocol version.
pub fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

/// Batches that go through serde decoding, as the JSON wire fixtures do.
pub mod wire {
    use dekto_core::{ApplyError, Batch, ChangeSet, PROTOCOL_VERSION, Reason, Tree};
    use serde_json::{Value, json};

    /// Decodes a batch at the current protocol version whose `ops` are the JSON array
    /// `ops`. Panics if the ops do not decode, which is a broken fixture.
    pub fn batch(ops: impl Into<Value>) -> Batch {
        let mut object = serde_json::Map::new();
        object.insert("version".into(), json!(PROTOCOL_VERSION));
        object.insert("ops".into(), ops.into());
        serde_json::from_value(Value::Object(object)).unwrap()
    }

    /// Applies the JSON `ops`, decoded by [`batch`], to `tree`.
    pub fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
        tree.apply(batch(ops))
    }

    /// Applies the failing JSON `ops` and checks that op `op` failed for `reason` and
    /// that `tree` rolled back completely.
    pub fn rejects(tree: &mut Tree, ops: Value, op: usize, reason: Reason) {
        let before = tree.clone();
        assert_eq!(apply(tree, ops), Err(ApplyError::Op { op, reason }));
        assert_eq!(*tree, before);
    }
}
