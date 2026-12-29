#!/usr/bin/env bash
# Runs the tests of the bash-completion package in ponsh and in bash, and compares.
#
# usage: spec/bash-completion/run.sh [--update]
#
# The tests drive an interactive shell at a terminal whose TERM is dumb: they source
# bash_completion, complete lines for some seven hundred commands with Tab, and call the
# functions of the package. A test counts only if bash passes it here, as what there is
# to complete depends on the commands this machine has. Such a test that ponsh does not
# pass has to be named in known-failures.txt, or this fails. --update writes that file
# anew from what was found.
#
# The package is under the GPL, version 2 or later. It is fetched into target/ and is not
# part of this repository. The tests need uv, which fetches pytest and pexpect.
#
# PONSH names the shell under test (target/release/ponsh), JOBS how many tests run at once
# (the number of processors), and MIN_PASSED how many tests bash has to pass for the run
# to count (1000). The path of the shell must not have a single quote in it.
set -euo pipefail

version=2.18.0
sha512=82060ef5664d99ee0c35de132a2a75df31e253276f0fc7040b2c2293f9942873afaeede9428b1990007e4a6fa6452c7942d34f3884e7cedebfa9b0d24e719ebe
url=https://github.com/scop/bash-completion/releases/download/$version/bash-completion-$version.tar.xz

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
known=$here/known-failures.txt
work=$root/target/bash-completion
archive=$work/bash-completion-$version.tar.xz
package=$work/bash-completion-$version
ponsh=${PONSH:-$root/target/release/ponsh}
jobs=${JOBS:-$(nproc)}

update=false
case ${1-} in
  '') ;;
  --update) update=true ;;
  *) echo "usage: $0 [--update]" >&2; exit 2 ;;
esac

mkdir -p "$work"
if [ ! -d "$package" ]; then
  if [ ! -f "$archive" ]; then
    curl --fail --silent --show-error --location --output "$archive.part" "$url"
    mv "$archive.part" "$archive"
  fi
  echo "$sha512  $archive" | sha512sum --check --quiet -
  # Unpacked aside, so that an unpacking that was cut short is not taken for the package.
  rm -rf "$work/unpacking"
  mkdir "$work/unpacking"
  tar -xJf "$archive" -C "$work/unpacking"
  mv "$work/unpacking/bash-completion-$version" "$package"
  rmdir "$work/unpacking"
fi

# The shells get a home of their own: no startup file and no history of the user's. What
# uv has fetched stays where it keeps it.
uv_cache=$(uv cache dir)
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
mkdir -p "$home/.config/ponsh"
# The suite tests the completions of the package, not those of another program.
echo 'completer -d carapace' > "$home/.config/ponsh/config.ponsh"
# The suite starts its shell with --norc after the name. This one is to read the file
# above, so it is started by a ponsh that leaves the option out. A script of /bin/sh would
# not do: bash drops PS1 when nobody types to it, and the suite waits for its prompt.
under_test="'$ponsh' -c 'exec \"\$0\"' '$ponsh'"

# suite SHELL OUTPUT TESTS...: runs TESTS of the suite in SHELL and keeps what pytest
# printed in OUTPUT.
suite() {
  local shell=$1 output=$2
  shift 2
  (
    cd "$package/test/t"
    env -u XDG_CONFIG_HOME -u PONSH_PROMPT -u BASH_ENV -u ENV \
      HOME="$home" PONSH_HISTFILE="$home/history" BASH_COMPLETION_TEST_BASH="$shell" \
      UV_CACHE_DIR="$uv_cache" \
      timeout 1800 uv run --quiet --no-project \
      --with pytest --with pexpect --with pytest-xdist --with pytest-timeout \
      python -I -m pytest -p no:cacheprovider --timeout=60 -q -rp "$@" \
      > "$output" 2>&1 || status=$?
    # pytest ends with 1 when tests failed, which they do; with more when it was cut
    # short, as timeout cuts it, and then what it printed says nothing.
    if [ "${status:-0}" -gt 1 ]; then
      echo "the suite did not finish in $shell (status $status): see $output" >&2
      exit 1
    fi
  )
}

# passed SHELL OUTPUT: runs the suite in SHELL and prints the tests that passed. A few
# tests come first: a shell that does not get as far as its prompt would keep every test
# waiting for it.
passed() {
  local shell=$1 output=$2
  suite "$shell" "$output" -x unit/test_unit_quote.py || exit 1
  if ! grep -q '^PASSED ' "$output"; then
    echo "the suite does not run in $shell: see $output" >&2
    exit 1
  fi
  suite "$shell" "$output" -n "$jobs" . || exit 1
  sed -n 's/^PASSED //p' "$output" | LC_ALL=C sort -u
}

passed bash "$work/bash.log" > "$work/bash.passed"
passed "$under_test" "$work/ponsh.log" > "$work/ponsh.passed"

# A machine with few commands has fewer tests, but not this few: something is wrong with
# the run, and what it says about ponsh would mean nothing.
if [ "$(wc -l < "$work/bash.passed")" -lt "${MIN_PASSED:-1000}" ]; then
  echo "bash passed fewer than ${MIN_PASSED:-1000} tests: see $work/bash.log" >&2
  exit 1
fi

# What bash passes and ponsh does not.
LC_ALL=C comm -23 "$work/bash.passed" "$work/ponsh.passed" > "$work/failing"
if $update; then
  cp "$work/failing" "$known"
fi
new=$(LC_ALL=C comm -23 "$work/failing" <(LC_ALL=C sort -u "$known"))
if [ -n "$new" ] && ! $update; then
  # A test may fail for the load of all the others: what is new is run again, alone.
  mapfile -t again <<< "$new"
  suite "$under_test" "$work/ponsh-again.log" "${again[@]}" || exit 1
  new=$(LC_ALL=C comm -23 <(echo "$new") <(sed -n 's/^PASSED //p' "$work/ponsh-again.log" | LC_ALL=C sort -u))
fi
fixed=$(LC_ALL=C comm -12 "$work/ponsh.passed" <(LC_ALL=C sort -u "$known"))

echo "bash passes $(wc -l < "$work/bash.passed") tests, ponsh $(wc -l < "$work/ponsh.passed");" \
  "$(wc -l < "$work/failing") pass in bash only, $(wc -l < "$known") of those are known"
if [ -n "$fixed" ]; then
  echo
  echo "These pass now and can leave $known (run with --update):"
  echo "$fixed"
fi
if [ -n "$new" ]; then
  echo
  echo "These pass in bash and not in ponsh, and are not known to (see $work/ponsh.log):"
  echo "$new"
  exit 1
fi
