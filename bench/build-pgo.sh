#!/usr/bin/env bash
# Builds ponsh with profile-guided optimization: an instrumented build runs a training
# load, and the profile it leaves tells the compiler which paths to favour.
#
# usage: bench/build-pgo.sh
# The result is target/pgo/release/ponsh. The plain release build is left alone.
#
# The training load is the benchmark scripts and the spec tests, which between them reach
# most of the interpreter. Needs llvm-profdata of the compiler's own LLVM:
#   rustup component add llvm-tools
set -euo pipefail
source "$(dirname "$0")/lib.sh"

host=$(rustc -vV | sed -n 's/^host: //p')
profdata=$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata
if [[ ! -x $profdata ]]; then
  echo "llvm-profdata is missing; install it with: rustup component add llvm-tools" >&2
  exit 1
fi

dir=$root/target/pgo
profiles=$dir/profiles
rm -rf "$profiles"
mkdir -p "$profiles"

# The two builds differ in their flags, so each gets a directory of its own and neither
# makes cargo build the other again.
RUSTFLAGS="-Cprofile-generate=$profiles" \
  cargo build --quiet --release --manifest-path "$root/Cargo.toml" --package ponsh \
  --target-dir "$dir/instrumented"
trainee=$dir/instrumented/release/ponsh

for script in "$root"/bench/scripts/*.sh; do
  "$trainee" "$script" > /dev/null
done
cargo build --quiet --release --manifest-path "$root/Cargo.toml" --package ponsh-testkit --bin ponsh-spec
# A failing case trains as well as a passing one; the suite is judged elsewhere.
"$root/target/release/ponsh-spec" --shell "$trainee" "$root"/spec/*/*.test.sh > /dev/null || true

if ! compgen -G "$profiles/*.profraw" > /dev/null; then
  echo "the training load left no profile in $profiles" >&2
  exit 1
fi
"$profdata" merge -o "$dir/merged.profdata" "$profiles"
RUSTFLAGS="-Cprofile-use=$dir/merged.profdata" \
  cargo build --quiet --release --manifest-path "$root/Cargo.toml" --package ponsh \
  --target-dir "$dir"
echo "$dir/release/ponsh"
