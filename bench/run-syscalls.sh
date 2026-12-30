#!/usr/bin/env bash
# Counts the system calls and processes of shell startup, which do not vary between runs
# the way wall-clock time does.
#
# usage: bench/run-syscalls.sh LABEL
# Results go to LABEL/ in bench/results or $BENCH_RESULTS: syscalls/*.txt (strace -c tables) and summary.tsv.
set -euo pipefail
source "$(dirname "$0")/lib.sh"

label=${1:?usage: run-syscalls.sh LABEL}
out=$(results_dir "$label/syscalls")
write_meta "$(results_dir "$label")"
need_shells
rm -f "$out"/*.txt

# count NAME COMMAND...: writes the strace table and appends a line to the summary.
count() {
  local name=$1; shift
  strace -f -c -o "$out/$name.txt" "$@" </dev/null >/dev/null 2>&1 || true
  awk -v name="$name" '
    $NF == "total" { total = $4 }
    NF >= 5 && $1 ~ /^[0-9.]+$/ { calls[$NF] = $4 }
    END {
      forks = calls["clone"] + calls["clone3"] + calls["fork"] + calls["vfork"]
      printf "%s\t%d\t%d\t%d\n", name, total, calls["execve"], forks
    }
  ' "$out/$name.txt" >> "$out/summary.tsv"
}

printf 'case\tsyscalls\texecve\tforks\n' > "$out/summary.tsv"
for i in "${!shell_names[@]}"; do
  # shellcheck disable=SC2086  # the command line is split on purpose
  count "${shell_names[i]}-startup" ${shell_commands[i]} -c exit
done
if [[ $bench_shells == all ]]; then
  count zsh-interactive zsh -i -c exit
  count bash-interactive bash -i -c exit
fi
column -t -s $'\t' "$out/summary.tsv"
