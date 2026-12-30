#!/usr/bin/env bash
# Measures interactive latency through a pseudoterminal with ponsh-ptybench.
#
# usage: bench/run-interactive.sh LABEL [RUNS]
# Results go to LABEL/ in bench/results or $BENCH_RESULTS: interactive/*.json.
#
# With BENCH_SHELLS=all, zsh runs too, with the user's real configuration. Set ZSH_PROMPT_MARKER to the text that ends
# its prompt (default: the last line of the starship prompt in ~/dotfiles).
# The shells start in BENCH_CWD (default: the home directory), because the prompt's cost
# depends on the directory.
set -euo pipefail
source "$(dirname "$0")/lib.sh"

label=${1:?usage: run-interactive.sh LABEL [RUNS]}
runs=${2:-20}
out=$(results_dir "$label/interactive")
write_meta "$(results_dir "$label")"

cargo build --quiet --release --manifest-path "$root/Cargo.toml" --package ponsh-testkit --bin ponsh-ptybench
ptybench=$root/target/release/ponsh-ptybench
# What an earlier run under this label measured is not a part of this one.
rm -f "$out"/*.json

cd "${BENCH_CWD:-$HOME}"

# The multiplexer integrations rename the tab the benchmark was started from, so they are
# switched off by hiding the variables that enable them. The commands the benchmark types
# start with a space, which keeps them out of the history when the shell ignores such lines
# (zsh: hist_ignore_space, as in ~/dotfiles).
isolate=(--unset-env HERDR_ENV --unset-env HERDR_TAB_ID --unset-env HERDR_PANE_ID --unset-env ZELLIJ)

if [[ $bench_shells == all ]]; then
  "$ptybench" --label zsh --runs "$runs" "${isolate[@]}" \
    --prompt-marker "${ZSH_PROMPT_MARKER:-└>}" \
    --completion-input "git checko" \
    --output "$out/zsh.json" -- zsh -i

  "$ptybench" --label bash-norc --runs "$runs" "${isolate[@]}" --env HISTFILE=/dev/null \
    --prompt-marker '$ ' \
    --output "$out/bash-norc.json" -- bash --norc --noprofile -i
fi

# ponsh adds every line that does not start with a blank to its history, so set
# PONSH_HISTFILE to a copy of the history to keep the real one as it is.
for build in ponsh:release ponsh-pgo:pgo/release; do
  name=${build%%:*}
  binary=$root/target/${build#*:}/ponsh
  if [[ -x $binary ]]; then
    "$ptybench" --label "$name" --runs "$runs" "${isolate[@]}" \
      --prompt-marker "${PONSH_PROMPT_MARKER:-└>}" \
      --completion-input "git checko" \
      --output "$out/$name.json" -- "$binary" -i
  fi
done
