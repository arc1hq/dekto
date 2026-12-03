# dekto-js

Owns the dedicated QuickJS-NG thread, direct live-value protocol decoding, host
functions, scheduling and bounded owned native transport. No engine types escape
this crate. The runner supplies startup roots and routes batches and native events.

Normative contracts: [host interface](../../docs/host.md) and
[wire protocol](../../docs/protocol.md). Run `cargo bench -p dekto-js --bench host`
for cold-start, decode, event and timer measurements.
