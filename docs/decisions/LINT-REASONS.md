# LINT-REASONS: A lint suppression carries its reason in the attribute

## Context

A reason written as a comment next to `#[allow]` is checked by nothing. It can be
missing, and the suppression stays after the code that needed it has changed.

## Decision

- The reason goes in the attribute: `#[allow(lint, reason = "…")]` or
  `#[expect(lint, reason = "…")]`. A suppression of `indexing_slicing` inside a type that
  upholds an invariant (AGENTS.md "Panics versus invariants") states that invariant as
  its reason.
- Use `#[expect(..)]` when the lint fires in every build configuration: all targets,
  every feature set, 32- and 64-bit. Keep `#[allow(..)]` when it fires only in some:
  target-dependent lints (`cast_precision_loss` on `usize as f64`, `large_enum_variant`
  sizes) and per-expansion use (macro-generated items).
- Test code does not suppress `unwrap_used`, `expect_used`, `panic` or
  `indexing_slicing`. The root `clippy.toml` already allows them inside `#[test]` fns
  and under a bare `#[cfg(test)]` item, so an `#[expect]` there is unfulfilled and an
  `#[allow]` is noise. Code clippy does not read as test code (benches, examples,
  `cfg(any(test, …))` and `cfg(all(test, …))` items) still needs them.

## Why

- `reason = "…"` is part of the attribute, so it moves with the attribute and clippy's
  `allow_attributes_without_reason` can require it.
- An `#[expect]` whose lint no longer fires raises `unfulfilled_lint_expectations`, a
  warning that `-D warnings` makes an error, so a stale suppression is reported instead
  of kept. On a lint that fires in only some configurations an `#[expect]` would fail
  the others, so those keep `#[allow]`.

## Status

Every suppression in the workspace follows this record. The workspace lint table denies
`allow_attributes_without_reason`, so clippy rejects a suppression without `reason =`.
Clippy sees only the attributes compiled on the host it runs on: the
`cfg_attr(not(target_os = "macos"), allow(dead_code, reason = …))` attributes in
tansy-gpui's `selection_colors` are inactive on macOS, so neither the deny nor
`unfulfilled_lint_expectations` checks them there. They stay `#[allow]`.

## Consequences

- With the pinned toolchain, `clippy::indexing_slicing` does not fire on `str` slicing:
  `editing::paragraphs::start` slices `&text[..offset]` with the lint denied and no
  suppression. Such a site needs the comment that states why the bounds are scalar
  boundaries, not an attribute.
- rustfmt puts an attribute's arguments on separate lines once they pass 70 columns
  (`attr_fn_like_width`; the repository has no `rustfmt.toml`). In a file at its
  `check-repo` size ceiling a reason must stay short enough to keep one line.
- `cargo clippy -p <crate>` also lints the workspace crates it depends on (tansy-runner
  pulls in tansy-gpui). Add `--no-deps` to lint one crate alone.
- tansy-gpui's lib tests compile without its `test-support` feature, so
  `cargo clippy -p tansy-gpui --all-targets` and `cargo test -p tansy-gpui` work without
  `--all-features` (the targets with `required-features` are skipped). A test that needs a
  feature-only `Headless` method carries `#[cfg(feature = "test-support")]`, or its whole
  file does as an inner attribute, and drops out of the featureless build. Its
  expectations are checked by the `--all-features` build (every target), the featureless
  test build and the plain lib build, the three tansy-gpui clippy runs in `pnpm check`.
- Where a reason in a file at its `check-repo` ceiling cannot fit one line, a two-lint cast
  suppression (`cast_possible_truncation` with `cast_sign_loss`) is split into one
  attribute per lint, each with its own short reason, instead of growing the file.
