# PF-5: Every function starts on a 64-byte boundary

## Context

With [PF-4](PF-4.md) in place, `paint::drain` and `paint::emit` were instruction-identical
in every pinned build, yet one of them ran the `focus_siblings` Tab and focus-visible
frames about 9 % slower in every process (0.090 against 0.083 ms at 5,000 rows, 0.348
against 0.318 ms at 20,000). The functions on that frame's path were identical between
the fast and slow builds apart from their addresses, and a profile put the extra time in
`drain` and `HitIndex::push_view`.

Shifting code by a pad, in 4-byte steps, located it:

- shifting the whole binary by N bytes made the slow build slow only at N ≡ 0 (mod 64)
  and fast at the other fifteen residues;
- shifting `paint.rs`'s code and everything after it was slow only at N = 0;
- shifting only `hit.rs` and later code was slow at every N;
- shifting the stack and environment by 0–4,032 bytes changed nothing.

So the state is set by where `drain` lands modulo 64. The slow build had it at an
address ≡ 0x10; the fast builds had 0x34, 0x3c and 0x0c. An unrelated edit moves `drain`
by some multiple of 4 bytes, so about one build in sixteen drew the slow residue. At 0x10,
seven compare-and-branch pairs in `drain` straddle a 64-byte boundary, two of them on
every node (the `Visit` dispatch, and the branch before `push_view`). That could split
fusion or a fetch block; no hardware counters were read, so the mechanism is a candidate.

A second, smaller effect is random per process: with ASLR disabled the same binaries
were fast in 126 of 128 runs, with it enabled 5–22 % of processes had a slow focus row.
No alignment setting removes it. It is the occasional single slow round in an A/B.

## Decision

`.cargo/config.toml` passes `-C llvm-args=-align-all-functions=6` to every crate, so
every function, `drain` included, starts at an address ≡ 0 (mod 64).

## Why

- Stable Rust has no per-function alignment attribute, and stable Cargo has no
  per-package or per-profile `rustflags` (`profile-rustflags` is unstable in 1.98.1), so
  the setting is workspace-wide.
- Source changes cannot pin an address modulo 64; reshaping `drain` only redraws it.
- `-align-loops=64` also fixed the state but cost about 4.7 % on the `app` no-change and
  paint-only rows, puts executed nops inside `drain`, and grew the binary 5.4 %.
- With function alignment, `drain` and `emit` keep their instructions and gain only
  trailing padding (9 and 11 nops). In 40 interleaved `--focus-only` processes each,
  the aligned build and the same build plus R-GPUI-45's commits each had one slow
  process, the unaligned build that drew 0x10 had 40, and the refactor base had 8; fast
  times matched the base to within 1 µs. Over the five standard and eight wider
  render_timing modes no mode's geometric mean moved by more than 0.4 %.
- One cost is known: the default mode's `scroll_list` middle insert and remove commits
  measured 2–4 % slower, while the same workload in `--list-only` was level.

## Consequences

- Every crate and every profile is built with the flag, including debug, test and
  `pnpm check` builds; changing it rebuilds every dependency once. The release
  render_timing binary grows about 3.4 %.
- A `RUSTFLAGS` or `CARGO_ENCODED_RUSTFLAGS` environment variable (even empty), or a
  `CARGO_TARGET_<TRIPLE>_RUSTFLAGS` that holds a flag for the triple being built, replaces
  `build.rustflags`, and the build loses the alignment (cargo 1.98.1, measured in hyg-4).
  `CARGO_BUILD_RUSTFLAGS` adds to it. The CLI names each such variable before it builds a
  runner; plain cargo commands say nothing.
- `-align-all-functions` is an LLVM option, not a stable rustc flag. After a toolchain
  upgrade, check that `crates/tansy-gpui/scripts/paint-codegen.sh` still prints
  `start-mod-64 0` for both functions.
- An edit to `drain` itself, or to anything it inlines, still changes where its hot
  branches fall inside its lines, and must be timed as before.
