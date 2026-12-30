# Shared by the benchmark scripts. Source it; do not run it.

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

# Where the results are kept. A worktree has none of its own: set BENCH_RESULTS to the
# directory of the main checkout to add to those or to compare them.
results=${BENCH_RESULTS:-$root/bench/results}
# The benchmarks change their directory.
[[ $results == /* ]] || results=$PWD/$results

# Which shells are measured: "ponsh" for its builds alone, or "all" for the others too. The
# others take most of the time, and a change of ponsh does not change them.
bench_shells=${BENCH_SHELLS:-ponsh}
case $bench_shells in
  ponsh | all) ;;
  *)
    echo "BENCH_SHELLS is ponsh or all, not $bench_shells" >&2
    exit 2
    ;;
esac

# The shells that take part: names in shell_names, command lines in shell_commands.
# Of the others, zsh and bash are required. dash and the builds of ponsh join when they are
# available.
shell_names=()
shell_commands=()
if [[ $bench_shells == all ]]; then
  shell_names+=(zsh bash)
  # Without the option, zsh does not split variables, and a loop over the words of one runs once.
  shell_commands+=("zsh -f -o shwordsplit" "bash --norc --noprofile")
  if command -v dash >/dev/null; then
    shell_names+=(dash)
    shell_commands+=(dash)
  fi
fi
if [[ -x $root/target/release/ponsh ]]; then
  shell_names+=(ponsh)
  shell_commands+=("$root/target/release/ponsh")
fi
# The build of bench/build-pgo.sh, beside the plain one.
if [[ -x $root/target/pgo/release/ponsh ]]; then
  shell_names+=(ponsh-pgo)
  shell_commands+=("$root/target/pgo/release/ponsh")
fi

# need_shells: ends the script if there is nothing to measure.
need_shells() {
  if ((${#shell_names[@]} == 0)); then
    echo "no ponsh is built in $root/target: run make release" >&2
    exit 1
  fi
}

# results_dir LABEL: creates and prints the directory for one set of results.
results_dir() {
  local dir=$results/$1
  mkdir -p "$dir"
  printf '%s\n' "$dir"
}

# write_meta DIR: records what the results in DIR were measured on.
write_meta() {
  jq -n \
    --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --arg kernel "$(uname -sr)" \
    --arg cpu "$(awk -F': ' '/^model name/ { print $2; exit }' /proc/cpuinfo)" \
    --arg threads "$(nproc)" \
    --arg zsh "$(zsh --version 2>/dev/null || true)" \
    --arg bash "$(bash --version | head -n 1)" \
    --arg hyperfine "$(hyperfine --version)" \
    --arg commit "$(git -C "$root" rev-parse --short HEAD 2>/dev/null || echo none)" \
    '{date: $date, kernel: $kernel, cpu: $cpu, threads: ($threads | tonumber), zsh: $zsh, bash: $bash, hyperfine: $hyperfine, commit: $commit}' \
    > "$1/meta.json"
}
