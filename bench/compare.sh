#!/usr/bin/env bash
# Compares two kept sets of results, to find what became slower.
#
# usage: bench/compare.sh BASE LABEL
#
# The times decide. A row is marked when the median moved by a tenth or more and the spreads
# of the two do not touch: two runs of the same build differ by nearly a tenth. "others" is
# how much the other shells moved in the same workload; when they moved alike, it was the
# machine. Instructions and system calls are there to tell a real change from noise.
set -euo pipefail
source "$(dirname "$0")/lib.sh"
shopt -s nullglob

usage='usage: compare.sh BASE LABEL'
base=${1:?$usage}
label=${2:?$usage}
for name in "$base" "$label"; do
  if [[ ! -f $results/$name/meta.json ]]; then
    echo "no results are kept as $name in $results" >&2
    exit 1
  fi
done

# check FILE...: stops at the first that is not JSON. Of many read at once, jq would name
# the one after it.
check() {
  local file
  for file; do
    if ! jq empty "$file"; then
      echo "cannot read $file" >&2
      exit 1
    fi
  done
}

# load LABEL: prints everything kept as LABEL, as objects to be added up.
load() {
  local dir=$results/$1 files
  jq -n --arg label "$1" --slurpfile meta "$dir/meta.json" '{label: $label, meta: $meta[0]}'
  files=("$dir"/scripts/*.json)
  check "${files[@]}"
  jq -n '{scripts: [inputs | (input_filename | sub(".*/"; "") | rtrimstr(".json")) as $workload |
    .results[] | {workload: $workload, shell: .name, summary}]}' "${files[@]:-/dev/null}"
  files=("$dir"/interactive/*.json)
  check "${files[@]}"
  jq -n '{interactive: [inputs]}' "${files[@]:-/dev/null}"
  files=("$dir"/syscalls/*.tsv)
  jq -nR '{syscalls: [inputs | split("\t") | select(.[0] != "case")]}' "${files[@]:-/dev/null}"
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
load "$base" >"$work/base"
load "$label" >"$work/new"
report=$(jq -n -r --slurpfile base <(jq -s add "$work/base") \
  --slurpfile new <(jq -s add "$work/new") -f "$root/bench/compare.jq")

# The tables of the report are lines with tabs in them.
table=()
flush() {
  if ((${#table[@]})); then
    printf '%s\n' "${table[@]}" | column -t -s $'\t'
    table=()
  fi
}
while IFS= read -r line; do
  if [[ $line == *$'\t'* ]]; then
    table+=("$line")
  else
    flush
    printf '%s\n' "$line"
  fi
done <<<"$report"
flush
