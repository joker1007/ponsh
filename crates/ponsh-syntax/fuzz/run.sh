#!/usr/bin/env bash
# Builds the fuzz target and runs it for a while.
#
#   run.sh [SECONDS] [JOBS]
#
# `cargo fuzz run parse` does the same and adds AddressSanitizer, but needs cargo-fuzz and a
# nightly toolchain. The parser has no unsafe code, so this script leaves the sanitizer out
# and gets by with a stable toolchain: the coverage instrumentation libFuzzer needs is
# all behind stable flags.
set -euo pipefail

seconds=${1:-60}
jobs=${2:-1}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
host=$(rustc -vV | sed -n 's/^host: //p')

flags=(
  -Cpasses=sancov-module
  -Cllvm-args=-sanitizer-coverage-level=4
  -Cllvm-args=-sanitizer-coverage-inline-8bit-counters
  -Cllvm-args=-sanitizer-coverage-pc-table
  -Cllvm-args=-sanitizer-coverage-trace-compares
  --cfg fuzzing
  -Cdebug-assertions
  -Ccodegen-units=1
)
# Naming the target keeps these flags away from build scripts.
RUSTFLAGS="${flags[*]}" cargo build --release --manifest-path "$here/Cargo.toml" --target "$host"

# Seed the corpus with real scripts: each spec case and each benchmark script.
mkdir -p "$here/corpus/parse" "$here/artifacts/parse"
for file in "$root"/spec/*/*.test.sh; do
  awk -v out="$here/corpus/parse/$(basename "$file" .test.sh)" '
    /^#### / { n++; next }
    /^## STDOUT:/ { skip = 1; next }
    /^## END/ { skip = 0; next }
    /^## / || skip { next }
    n { print > (out "-" n) }
  ' "$file"
done
cp "$root"/bench/scripts/*.sh "$here/corpus/parse/"

cd "$here"
fuzzer=target/$host/release/parse

# Every input that ever showed something new is kept, most of which later ones make
# redundant. All are read before the search starts, so that too many leave it no time.
if [ "$(find corpus/parse -type f | wc -l)" -gt 20000 ]; then
  echo "reducing the corpus to the inputs that matter"
  rm -rf corpus/reduced
  mkdir corpus/reduced
  "$fuzzer" -merge=1 -max_len=512 -artifact_prefix=artifacts/parse/ corpus/reduced corpus/parse
  rm -rf corpus/parse
  mv corpus/reduced corpus/parse
fi

args=(
  corpus/parse
  -artifact_prefix=artifacts/parse/
  -dict=shell.dict
  -max_len=512
  -timeout=10
  -max_total_time="$seconds"
)
if [ "$jobs" -gt 1 ]; then
  args+=(-jobs="$jobs" -workers="$jobs")
fi
exec "$fuzzer" "${args[@]}"
