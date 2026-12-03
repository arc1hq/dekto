#!/usr/bin/env bash
# Prints the release codegen facts the paint loop's speed depends on, so a change can
# show it left them alone (docs/gpui/components/paint-loop.md, "Codegen-unit
# sensitivity"): for `paint::drain` and `paint::emit`, the stack frame, the stack
# reloads and stores, the instruction count and the start address modulo 64 (0 when the
# function alignment of docs/decisions/PF-5.md is in effect); and the number of codegen
# units dekto-gpui was split into. With a second target directory it also says whether
# each function is instruction-identical to that build, addresses, symbol hashes and
# trailing alignment padding aside.
#
# Build first, in each target directory:
#   cargo build --release -p dekto-gpui --features test-support --example render_timing
# Then:
#   crates/dekto-gpui/scripts/paint-codegen.sh TARGET_DIR [REFERENCE_TARGET_DIR]
#
# macOS only: it reads the arm64 binary with `nm` and `lldb`.
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "usage: $0 TARGET_DIR [REFERENCE_TARGET_DIR]" >&2
  exit 2
fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

binary_of() {
  local binary="$1/release/examples/render_timing"
  if [[ ! -x $binary ]]; then
    echo "no release render_timing in $1" >&2
    exit 1
  fi
  printf '%s\n' "$binary"
}

# Writes the disassembly of the function whose v0 symbol ends in `suffix` to `out`,
# normalised so that two builds compare equal when only addresses, hashes or trailing
# alignment nops differ, and the function's start address modulo 64 to `out.start`.
disassemble() {
  local binary=$1 suffix=$2 out=$3
  local address next
  # Every reader consumes its whole input: under pipefail an early exit kills `nm`.
  address=$(nm "$binary" | awk -v pattern=" t .*${suffix}$" '$0 ~ pattern && !seen {print $1; seen = 1}')
  if [[ -z $address ]]; then
    echo "no symbol ending in ${suffix} in $binary" >&2
    exit 1
  fi
  next=$(nm -n "$binary" | awk -v start="$address" 'found && !done && $1 != start {print $1; done = 1} $1 == start {found = 1}')
  lldb --batch -o "disassemble --start-address 0x$address --end-address 0x$next" "$binary" \
    2>/dev/null >"$out.raw"
  sed -E '1,2d; s/^[^:]*: +//; s/0x[0-9a-f]+//g; s/<\+[0-9]+>//g;
    s/adrp +(x[0-9]+), [0-9]+/adrp \1/; s/anon\.[0-9a-f]+(\.[0-9]+)?( \+ [0-9]+)?/anon/;
    s/\.llvm\.[0-9]+//g; s/ +/ /g' "$out.raw" >"$out.padded"
  # Function alignment pads with nops after the last instruction; they never run.
  awk '{lines[NR] = $0} END {last = NR; while (last > 0 && lines[last] ~ /^ *nop *$/) last--;
    for (i = 1; i <= last; i++) print lines[i]}' "$out.padded" >"$out"
  echo $((16#$address % 64)) >"$out.start"
}

# The codegen-unit count of the newest dekto-gpui rlib beside the binary.
units() {
  local rlib
  rlib=$(ls -t "$1"/release/deps/libdekto_gpui-*.rlib 2>/dev/null | awk 'NR == 1')
  if [[ -z $rlib ]]; then
    echo "?"
  else
    ar t "$rlib" | grep -c 'rcgu\.o$'
  fi
}

binary=$(binary_of "$1")
reference=""
if [[ $# -eq 2 ]]; then
  reference=$(binary_of "$2")
fi

for function in drain emit; do
  suffix="paint${#function}${function}"
  disassemble "$binary" "$suffix" "$scratch/$function"
  frame=$(grep -oE 'sub +sp, sp, #0x[0-9a-f]+' "$scratch/$function.raw" | awk 'NR == 1 {print $NF}')
  reloads=$(grep -cE 'ldu?r[a-z]* .*\[sp' "$scratch/$function.raw" || true)
  stores=$(grep -cE 'stu?r[a-z]* .*\[sp' "$scratch/$function.raw" || true)
  lines=$(wc -l <"$scratch/$function" | tr -d ' ')
  line="$function frame ${frame:-none} ldr-sp $reloads str-sp $stores instructions $lines"
  line="$line start-mod-64 $(cat "$scratch/$function.start")"
  if [[ -n $reference ]]; then
    disassemble "$reference" "$suffix" "$scratch/$function.reference"
    if diff -q "$scratch/$function" "$scratch/$function.reference" >/dev/null; then
      line="$line identical-to-reference yes"
    else
      line="$line identical-to-reference no"
    fi
  fi
  echo "$line"
done
echo "dekto-gpui codegen units $(units "$1")"
