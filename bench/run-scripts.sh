#!/usr/bin/env bash
# Times non-interactive workloads with hyperfine, in the shells that
# $BENCH_SHELLS names (see lib.sh).
#
# usage: bench/run-scripts.sh LABEL
# Results go to LABEL/ in bench/results or $BENCH_RESULTS: scripts/*.json.
set -euo pipefail
source "$(dirname "$0")/lib.sh"

label=${1:?usage: run-scripts.sh LABEL}
out=$(results_dir "$label/scripts")
write_meta "$(results_dir "$label")"
need_shells
# What an earlier run under this label measured is not a part of this one.
rm -f "$out"/*.json

# run NAME SUFFIX: benchmarks "<shell command> SUFFIX" for every shell.
run() {
  local name=$1 suffix=$2 args=() i
  for i in "${!shell_names[@]}"; do
    args+=(--command-name "${shell_names[i]}" "${shell_commands[i]} $suffix")
  done
  hyperfine --shell=none --warmup 3 --min-runs 10 --export-json "$out/$name.json" "${args[@]}"
  strip_runs "$out/$name.json"
}

# strip_runs FILE: drops the per-run measurements, which make up nearly all of the file.
# The summaries (mean, median, min, max of time, instructions, memory) stay.
strip_runs() {
  local stripped
  stripped=$(jq 'del(.results[].measurements)' "$1")
  printf '%s\n' "$stripped" > "$1"
}

run startup "-c exit"
for script in "$root"/bench/scripts/*.sh; do
  run "$(basename "$script" .sh)" "$script"
done

# Interactive startup with the user's real configuration, for the shells that have one.
if [[ $bench_shells == all ]]; then
  hyperfine --shell=none --warmup 3 --min-runs 10 --export-json "$out/startup-interactive.json" \
    --command-name zsh "zsh -i -c exit" \
    --command-name bash "bash -i -c exit"
  strip_runs "$out/startup-interactive.json"
fi
