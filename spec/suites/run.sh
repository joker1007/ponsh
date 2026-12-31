#!/usr/bin/env bash
# Runs the test suites of tools written in bash in ponsh and in bash, and compares.
#
# usage: spec/suites/run.sh [--update] [SUITE...]
#
# The suites are bats-core, ble and modernish, all of them if none is named. Each runs in a
# container without a network, in which ponsh stands in the place of /usr/bin/bash: the
# tests, what runs them, and the scripts they start all run in it. What passes in bash and
# not in ponsh has to be named in known-failures/SUITE.txt, or this fails. --update writes
# that file anew from what was found.
#
# The suites are fetched into target/suites and are not part of this repository. What bash
# makes of them is kept there too, until this file or the Containerfile changes.
#
# It needs podman. PONSH names the shell under test (target/release/ponsh). It has to be a
# program that runs in the container, whose C library is that of Debian 13.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=$root/target/suites
ponsh=$(realpath "${PONSH:-$root/target/release/ponsh}")

update=false
suites=()
for argument; do
  case $argument in
    --update) update=true ;;
    bats-core | ble | modernish) suites+=("$argument") ;;
    *) echo "usage: $0 [--update] [bats-core] [ble] [modernish]" >&2; exit 2 ;;
  esac
done
if [ "${#suites[@]}" = 0 ]; then suites=(bats-core ble modernish); fi
mkdir -p "$work" "$here/known-failures"

# repository DIRECTORY URL COMMIT: the files of one commit, unless they are there.
repository() {
  local directory=$work/$1 url=$2 commit=$3
  if [ "$(cat "$directory/.fetched" 2> /dev/null)" = "$commit" ]; then return; fi
  rm -rf "$directory"
  git init --quiet "$directory"
  git -C "$directory" fetch --quiet --depth 1 "$url" "$commit"
  git -C "$directory" -c advice.detachedHead=false checkout --quiet FETCH_HEAD
  echo "$commit" > "$directory/.fetched"
}

fetch() {
  case $1 in
    bats-core) # 1.14.0, MIT
      repository bats-core https://github.com/bats-core/bats-core \
        eb7f42f8d608ac693d7a4b67474f6714ea68cfc5
      ;;
    ble) # after 0.4.0-devel3, BSD-3-Clause
      repository ble https://github.com/akinomyoga/ble.sh \
        152942758f567e51fd17bdc7b3783d27b3c476aa
      repository ble/contrib https://github.com/akinomyoga/blesh-contrib \
        d2109203480a7dfe1dead5f5f8f9f15a9146c90d
      ;;
    modernish) # 0.16.5, ISC
      repository modernish https://github.com/modernish/modernish \
        bcbcab32698d717fd2b72f15646c638e19cc82e2
      ;;
  esac
}

# How each suite is run, by the sh of the container in a copy of its files, and for how
# many seconds. bash needs 100 for bats-core and a few for the others. A suite that is cut
# short counts with what it did until then.
declare -A command=(
  [bats-core]='bin/bats --tap test'
  [ble]='make > /tmp/make.log 2>&1 || { cat /tmp/make.log; exit 1; }
    bash out/ble.sh --test'
  [modernish]='mkdir /w/installed &&
    bash install.sh -s /usr/bin/bash -d /w/installed -n &&
    bash /w/installed/bin/modernish --test'
)
declare -A seconds=([bats-core]=400 [ble]=90 [modernish]=90)

# suite NAME SHELL OUTPUT: runs a suite in bash or ponsh and keeps what it printed.
suite() {
  local name=$1 shell=$2 output=$3 place=()
  if [ "$shell" = ponsh ]; then place=(--volume "$ponsh:/usr/bin/bash:ro"); fi
  timeout --kill-after=10 $((seconds[$name] + 30)) \
    podman run --rm --init --network=none --timeout "${seconds[$name]}" \
    --user tester --pids-limit 4000 --memory 8g \
    --tmpfs /w:rw,exec,mode=1777 --env HOME=/w/home --env LANG=C.UTF-8 --env TERM=xterm \
    --volume "$work/$name:/suite:ro" "${place[@]}" "$image" \
    sh -c 'mkdir /w/home && cp -r /suite /w/suite && cd /w/suite &&
      git config --global user.name tester &&
      git config --global user.email tester@example.com &&
      eval "$1"' sh "${command[$name]}" \
    < /dev/null > "$output" 2>&1 || true
}

# passed NAME: reads the output of a suite and prints the tests that passed.
passed() {
  case $1 in
    bats-core) sed -n '/ # skip/d; s/^ok [0-9]* //p' ;;
    modernish)
      awk '/^\* .*\.t *$/ { sub(".*/", "", $2); file = $2 }
        / - ok(:.*)?$/ { sub(/^ */, ""); sub(/ *- ok(:.*)?$/, ""); print file ": " $0 }'
      ;;
    # It names only the tests that fail, so here is what it says of its sections: how many
    # tests each has.
    ble) plain | sed -En 's|^ *[0-9.]+% \[section\] (.*): [0-9]+/([0-9]+) .*|section \1: \2 tests|p' ;;
  esac | LC_ALL=C sort -u
}

# failed NAME: reads the output of a suite and prints the tests that it says failed.
failed() {
  case $1 in
    bats-core) sed -n 's/^not ok [0-9]* //p' ;;
    modernish) ;;
    ble) plain | sed -En 's|^/w/suite/out/lib/(test-[^ ]*:[0-9]+: .*)|\1|p' ;;
  esac | LC_ALL=C sort -u
}

# Leaves out the colors, and shows a ? for other control characters.
plain() {
  LC_ALL=C sed 's/\x1b\[[0-9;]*m//g; s/\x1b(B//g; s/[\x01-\x1f\x7f]/?/g'
}

# difference NAME BASH PONSH: what passes in the first output and not in the second. A
# test of ble that fails has a name only then, so it is one that bash does not fail.
difference() {
  {
    LC_ALL=C comm -23 <(passed "$1" < "$2") <(passed "$1" < "$3")
    LC_ALL=C comm -13 <(failed "$1" < "$2") <(failed "$1" < "$3")
  } | LC_ALL=C sort -u
}

echo "building the container and fetching the suites"
image=$(podman build --quiet "$here" 2> "$work/build.log" | tail -n 1) || {
  cat "$work/build.log" >&2
  exit 1
}
for name in "${suites[@]}"; do fetch "$name"; done

version=$(cat "$here/run.sh" "$here/Containerfile" | sha256sum | cut -d ' ' -f 1)
for name in "${suites[@]}"; do
  if [ "$(cat "$work/$name.bash.version" 2> /dev/null)" != "$version" ]; then
    rm -f "$work/$name.bash.version"
    suite "$name" bash "$work/$name.bash.log" &
  fi
  suite "$name" ponsh "$work/$name.ponsh.log" &
done
wait

# A suite that did not run in bash would say that ponsh passes everything.
declare -A least=([bats-core]=450 [ble]=20 [modernish]=340)
status=0
for name in "${suites[@]}"; do
  bash_log=$work/$name.bash.log ponsh_log=$work/$name.ponsh.log
  known=$here/known-failures/$name.txt
  touch "$known"
  count=$(passed "$name" < "$bash_log" | wc -l)
  if [ "$count" -lt "${least[$name]}" ]; then
    echo "$name does not run in bash: see $bash_log" >&2
    status=1
    continue
  fi
  echo "$version" > "$work/$name.bash.version"

  difference "$name" "$bash_log" "$ponsh_log" > "$work/$name.failing"
  if $update; then cp "$work/$name.failing" "$known"; fi
  new=$(LC_ALL=C comm -23 "$work/$name.failing" "$known")
  if [ -n "$new" ]; then
    # Some of the tests are about time and fail when the machine is busy: a test has to
    # fail twice.
    suite "$name" ponsh "$work/$name.ponsh-again.log"
    new=$(LC_ALL=C comm -12 <(echo "$new") \
      <(difference "$name" "$bash_log" "$work/$name.ponsh-again.log"))
  fi
  fixed=$(LC_ALL=C comm -13 "$work/$name.failing" "$known")

  echo "$name: $(wc -l < "$work/$name.failing") fail in ponsh only," \
    "$(wc -l < "$known") are known"
  if [ -n "$fixed" ]; then
    echo "These pass now and can leave $known (run with --update):"
    echo "$fixed"
  fi
  if [ -n "$new" ]; then
    echo "These pass in bash and not in ponsh, and are not known to (see $ponsh_log):"
    echo "$new"
    status=1
  fi
done
exit "$status"
