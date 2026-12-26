#!/usr/bin/env bash
# Prints the results of one label as tables.
#
# usage: bench/summarize.sh LABEL
set -euo pipefail
source "$(dirname "$0")/lib.sh"

label=${1:?usage: summarize.sh LABEL}
dir=$root/bench/results/$label

if [[ -d $dir/scripts ]]; then
  {
    printf 'workload\tshell\tmean ms\tmin ms\tmax ms\tinstructions (M)\n'
    for file in "$dir"/scripts/*.json; do
      jq -r --arg workload "$(basename "$file" .json)" '
        def ms: . * 100000 | round / 100;
        .results[] | .summary as $s |
        [$workload, .name, ($s.time_wall_clock.mean | ms), ($s.time_wall_clock.min | ms),
          ($s.time_wall_clock.max | ms), ($s.instructions.mean / 10000 | round / 100)] | @tsv
      ' "$file"
    done
  } | column -t -s $'\t'
fi

if [[ -d $dir/interactive ]]; then
  echo
  {
    printf 'shell\tmetric\tmedian ms\tp95 ms\tsamples\n'
    for file in "$dir"/interactive/*.json; do
      jq -r '
        .label as $label | .metrics | to_entries[] |
        [$label, .key, (.value.median_us / 10 | round / 100), (.value.p95_us / 10 | round / 100), .value.count] | @tsv
      ' "$file"
    done
  } | column -t -s $'\t'
fi

if [[ -f $dir/syscalls/summary.tsv ]]; then
  echo
  column -t -s $'\t' "$dir/syscalls/summary.tsv"
fi
