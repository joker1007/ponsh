#!/usr/bin/env bash
# Measures interactive latency through a pseudoterminal with ponsh-ptybench.
#
# usage: bench/run-interactive.sh LABEL [RUNS]
# Results go to bench/results/LABEL/interactive/*.json.
#
# zsh runs with the user's real configuration. Set ZSH_PROMPT_MARKER to the text that ends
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

cd "${BENCH_CWD:-$HOME}"

# The multiplexer integrations rename the tab the benchmark was started from, so they are
# switched off by hiding the variables that enable them. The commands the benchmark types
# start with a space, which keeps them out of the history when the shell ignores such lines
# (zsh: hist_ignore_space, as in ~/dotfiles).
isolate=(--unset-env HERDR_ENV --unset-env HERDR_TAB_ID --unset-env HERDR_PANE_ID --unset-env ZELLIJ)

"$ptybench" --label zsh --runs "$runs" "${isolate[@]}" \
  --prompt-marker "${ZSH_PROMPT_MARKER:-└>}" \
  --completion-input "git checko" \
  --output "$out/zsh.json" -- zsh -i

"$ptybench" --label bash-norc --runs "$runs" "${isolate[@]}" --env HISTFILE=/dev/null \
  --prompt-marker '$ ' \
  --output "$out/bash-norc.json" -- bash --norc --noprofile -i

if [[ -x $root/target/release/ponsh ]]; then
  "$ptybench" --label ponsh --runs "$runs" "${isolate[@]}" \
    --prompt-marker "${PONSH_PROMPT_MARKER:-└>}" \
    --completion-input "git checko" \
    --output "$out/ponsh.json" -- "$root/target/release/ponsh" -i
fi
