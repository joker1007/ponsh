# ponsh

[![CI](https://github.com/joker1007/ponsh/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/joker1007/ponsh/actions/workflows/ci.yml?query=branch%3Amain)

A shell that runs bash scripts and bash configuration as they are, with the interactive
comfort of a tuned zsh setup built in, and that is much faster than either.

The name comes from two Japanese words: *ponshu* (ポン酒), a casual word for sake, and
*ponzu* (ポン酢), the citrus and soy sauce seasoning. It ends in `sh`, as a shell should.

ponsh is written in Rust. It was started to replace a zsh configuration with syntax
highlighting, autosuggestions, a completion menu, abbreviations and a starship prompt, which
took 90 ms to show its first prompt and 200 ms until everything was loaded.

> ponsh is a personal project under active development. It is the author's daily shell,
> but its interfaces may still change.

## Key features

- **bash compatible.** The language and builtins of bash 5.x, with POSIX sh as a subset:
  `[[ ]]`, `(( ))`, arrays and associative arrays, the whole of parameter expansion,
  `extglob` and `globstar`, process substitution, here-strings, `coproc`, `select`, namerefs,
  traps (`DEBUG`, `ERR`, `RETURN`, `EXIT`), job control, history expansion, `PROMPT_COMMAND`
  and programmable completion (`complete`, `compgen`, `compopt`). bash-completion 2.x loads
  unchanged, as do scripts written for bash such as `sdkman-init.sh` and the output of
  `rbenv init - bash`.
- **A line editor of its own**, with zsh's widget names and `bindkey` syntax: syntax
  highlighting as you type, suggestions from the history, incremental and prefix history
  search, undo, a kill ring, multi-line editing with `PS2`, bracketed paste.
- **Completion with a menu that filters as you type**, in the way of fzf-tab but without
  fzf. Candidates come from [carapace](https://carapace.sh), from bash completion functions,
  or from the shell itself, with descriptions, groups and `LS_COLORS`.
- **External completers are optional.** A program that completion asks for words, which
  today is carapace, is run without being waited for and has support of its own in the
  shell, so that it is asked in the way that is fastest for it. `completer -d carapace`
  turns it off and `completer -e carapace` on again; turned off, or not installed, the other
  sources complete.
- **A plain line for a terminal that can only print.** With `TERM=dumb`, as under a
  test or in a program that shows what a shell writes, nothing is colored or drawn again: what is typed is
  written once, and the words of a completion are listed below the line as readline lists
  them.
- **A prompt that does not make you wait.** With `PONSH_PROMPT=starship` the prompt is drawn
  from what starship drew last time, and corrected when starship answers. Right prompts and
  continuation prompts are supported.
- **A history that several shells share**, kept in an append-only file with the time,
  duration, exit status and directory of every command. `history import --zsh` reads a zsh
  history file.
- **Fast.** See [Performance](#performance).

## Differences from bash

Scripts are meant to behave as in bash: the test suite records what bash 5.3 prints for
about 900 cases, and both shells have to pass it. What differs is the interactive side.

- **The line editor is not readline.** `inputrc` and readline variables are not read.
  `bind -x` with `READLINE_LINE` and `READLINE_POINT` works, and so does binding a key
  sequence to a readline function name, which is enough for the widgets that tools ship for
  bash. There is no vi mode yet.
- **Configuration files.** An interactive shell reads `$XDG_CONFIG_HOME/ponsh/env.ponsh`,
  `config.ponsh`, `conf.d/*.ponsh` in order of name, and then `~/.ponshrc`. It does not read
  `~/.bashrc` or `~/.bash_profile`. A script reads nothing, as in bash. A login shell (one
  whose name starts with `-`, or started with `-l` or `--login`) reads `/etc/profile`
  first, but only for the environment: the parts of it that set up bash are passed over. If
  it is not interactive it reads `env.ponsh` alone after that, and so does a shell that ssh
  starts to run a command. `shopt -q login_shell` tells a login shell from others.
  `--norc` keeps every one of these files from being read, `--noprofile` only
  `/etc/profile`, and `--rcfile file` has an interactive shell read that file in the place of
  yours.
- **History.** The file has ponsh's own format and is named by `PONSH_HISTFILE` (default
  `$XDG_DATA_HOME/ponsh/history`), not `HISTFILE`, so that a ponsh started from another shell
  never touches that shell's history. Every shell sees what the others ran, at its next
  prompt. With `HISTCONTROL` unset, lines that start with a blank are left out and a repeated
  command replaces its earlier entry; set it, even to nothing, for bash's meaning.
- **Completion** takes its candidates from one source for each command, chosen in this
  order: what `completer` says, what `complete` registered, what the shell knows itself (`cd`,
  `fg`, `unset`, ...), carapace, a bash completion loaded on demand, and file names.
- **`BASH_VERSION`** is `5.2.0(1)-release`, so that scripts which test for bash go on;
  `PONSH_VERSION` tells ponsh apart.
- **The build without the GPL crate** (see [Building](#building)) shows a function in a
  layout of its own; the default build lays it out as bash does.

## Extensions

None of these changes what a bash script does: they are builtins and variables with names
that bash does not have.

| | |
|---|---|
| `bindkey`, `zle` | Key bindings and widgets as in zsh. `cancel-completion`, on Escape, leaves the completion menu. `zle -N name function` makes a shell function a widget, which sees the line as `BUFFER`, `LBUFFER`, `RBUFFER`, `CURSOR` and the key as `KEYS`. Widgets written for zsh, such as those around peco or fzf, need little change. |
| `abbr` | Abbreviations that expand in the line as you type a space or Return, so that you see what will run. `abbr -g` ones expand anywhere, and stand in for zsh's global aliases. |
| `hook` | `hook add precmd\|preexec\|chpwd\|addhistory function`. `add-zsh-hook` is accepted too. |
| `defer` | Runs a command after the first prompt is drawn, while the shell waits for a key. What is still waiting runs before the next command line and before a completion, so nothing is ever missing when it is needed. `zsh-defer` is accepted too. |
| `eval-cached` | `eval-cached starship init bash` evaluates the output of a program and keeps it until the program changes. |
| `completer` | `completer carapace\|bash\|files name...` says where the completions of a command come from. `completer -d program...` turns off a program that completion asks, `completer -e` turns it on again; the only one so far is `carapace`, which is on. |
| `path` | `path prepend\|append\|remove\|dedup dir...` edits `PATH`, adding only directories that exist. |
| `setopt`, `unsetopt`, `cd -N` | zsh's option names for directories, the history and completion (`autocd`, `autopushd`, `hist_verify`, `share_history`, `always_to_end`, ...) and its way through the directory stack. An option the shell cannot follow is refused, not ignored. |
| `history import --zsh file` | Reads a zsh history file, with its times and its encoding of non-ASCII text. |
| `PONSH_PROMPT=starship` | Lets starship draw the prompt. `PONSH_PROMPT_WAIT` is how many milliseconds a prompt may wait for it. |
| `PONSH_COLORS` | The colors of the highlighting, suggestions and menu, in the format of `LS_COLORS`: `command=1;32:unknown=31:file=4`. |
| `ponsh --lint file...` | Finds what a script written for zsh needs changed: zsh-only syntax, and unquoted variables where bash splits words. |

[examples/config](examples/config) holds a configuration to start from, with a table of what to
rewrite when you come from zsh.

## Performance

Measured on the author's machine against bash 5.3, zsh 5.9 and dash. The scripts are in
`bench/scripts/`, and how they are taken is in `docs/design.md`. Times are milliseconds, those
of ponsh from 2027-01-01 and those of the others from 2026-12-30;
`make bench BENCH_SHELLS=all` takes them on yours.

| Workload | ponsh | ponsh (PGO) | bash | zsh | dash |
|---|---|---|---|---|---|
| `-c exit` | 1.1 | 1.0 | 1.1 | 1.1 | 0.6 |
| loop | 174 | 108 | 640 | 762 | 266 |
| function calls | 192 | 138 | 650 | 1223 | 176 |
| string operations | 264 | 160 | 1015 | 767 | 507 |
| word splitting | 154 | 88 | 498 | 360 | 163 |
| glob | 80 | 65 | 379 | 460 | 299 |
| `x=$(echo a)`, 2000 times | 3.0 | 2.2 | 750 | 612 | 402 |
| `x=$(f a b)`, a function, 2000 times | 7.5 | 5.2 | 814 | 708 | 438 |
| `x=$(/bin/true)`, 2000 times | 677 | 673 | 1239 | 1234 | 957 |
| `while read` over 200,000 lines | 596 | 534 | 1134 | 2966 | 204 |

Interactively, with the author's configuration: the first output after start comes after
7 ms (zsh: 50 ms), the prompt of starship after 38 ms (zsh: 85 ms), a prompt after a
command after 6.1 ms (zsh: 67 ms), and a key is drawn, with highlighting and suggestion,
in about 0.1 ms (zsh: 2 ms).

How it gets there:

- **Fewer processes.** `$(echo ...)` and `$(printf ...)` run in the shell itself when
  nothing they expand can change it, and so does `$(function ...)` when the function is
  seen to do nothing but write, test and set its own local variables. A program alone in a command substitution, the programs
  of a pipeline and plain commands are started with `posix_spawn` instead of a copy of the
  shell, also in an interactive shell, where the process group and the terminal are handed
  over by the spawn itself. Each fast path is taken only when it cannot be told from the
  slow one, and a test counts the processes with strace so that a path that silently stops
  being taken is noticed.
- **Nothing is loaded that is not used.** There are no plugins to source: highlighting,
  suggestions and the completion menu are compiled in. The history is read while the prompt
  program runs. `defer` and `eval-cached` move the rest of a configuration out of the way.
- **The prompt is predicted.** ponsh remembers what each module of starship drew and puts
  the next prompt together from that, so a command returns to a prompt at once.
- **Typing never waits for the disk.** Whether a word names a file or a program is asked on
  another thread with a deadline of 10 ms, so a dead network mount in `PATH` does not freeze
  the line. A completion that carapace is slow to answer is dropped by the next key.
- **One working thread, no async runtime.** A shell forks, and a fork with other threads
  holding locks deadlocks; an event loop over `poll` does the waiting. Start-up makes 123
  system calls.
- **Algorithms where they matter.** Pattern matching reads the text once with a bit set of
  the places it can be in, `read` takes a file in blocks and seeks back, the environment of a
  program is built once and reused until an exported variable changes, and the location of
  commands is remembered.
- **`lto = "fat"`, one codegen unit, and optionally PGO**, which takes a tenth to
  two fifths off the time the interpreter needs.

## Building

ponsh needs Linux and a recent stable Rust (edition 2024). It is developed with glibc.

```sh
make release        # target/release/ponsh
make install        # installs it as ~/.local/bin/ponsh, with the manual (PREFIX=... to change)
```

For the build with profile-guided optimization:

```sh
rustup component add llvm-tools
make pgo            # target/pgo/release/ponsh, trained on bench/scripts and the spec cases
make install-pgo
```

`declare -f`, `type` and `jobs` lay commands out exactly as bash does. The crate that
does this, `ponsh-bashfmt`, is under the GPL (see [License](#license)), and can be left
out:

```sh
make release-mit    # target/mit/release/ponsh, without ponsh-bashfmt
```

That build shows a function in a layout of its own, and a job as it was typed.

There are no binaries to download: a release is a tag, such as `0.1.0`. `ponsh --version`
says `0.1.0` for a build of the tag, and `0.1.0+12.gd9f6d08` for one of the commit
`d9f6d08`, 12 commits later. Without the tag in the history, as in a shallow clone, it is
`0.1.0+gd9f6d08`. `.dirty` at the end means that the sources were changed.

To try it, start `ponsh`; `ponsh --norc` starts without your configuration. A minimal
`~/.config/ponsh/config.ponsh`:

```sh
PONSH_PROMPT=starship
bindkey '^[[A' up-line-or-beginning-search
bindkey '^[[B' down-line-or-beginning-search
abbr g=git
eval-cached zoxide init bash
defer source /usr/share/bash-completion/bash_completion
```

## Manual

The manual is written in Markdown, in [docs/man](docs/man), and made into manual pages with
[pandoc](https://pandoc.org/) by `make man`. The pages it makes are kept in [man](man), so
`make install` needs no pandoc to install them under `~/.local/share/man`;
`make install-man` installs them alone. After a change in docs/man, run `make man` and
commit both.

| | |
|---|---|
| [ponsh(1)](docs/man/ponsh.md) | Starting the shell, the files it reads, and the variables it goes by. |
| [ponshbuiltins(1)](docs/man/ponshbuiltins.md) | The builtins: those that bash does not have, and those of bash. |
| [ponshoptions(1)](docs/man/ponshoptions.md) | The options of `setopt`, `set` and `shopt`, and which of them have no effect. |
| [ponshsyntax(1)](docs/man/ponshsyntax.md) | The language: commands, expansions, patterns, redirections. |
| [ponshline(1)](docs/man/ponshline.md) | The line editor: keys, widgets, completion, history, prompts, colors. |

## Tests and benchmarks

`make help` lists every target.

| | |
|---|---|
| `make check` | Everything a change has to pass: `fmt`, `lint`, `test`, `doc` and `spec`. |
| `make test` | `cargo test --workspace`: unit tests, property tests (proptest), scenarios driven through a pseudoterminal, and the process counts. Needs jq and column (util-linux) for the test of `make bench-compare`. |
| `make spec` | The cases of `spec/` (`#### name`, a script, the expected output) run by ponsh. |
| `make spec-bash` | The same cases run by bash, which is what they describe. |
| `make spec-completion` | The test suite of the [bash-completion](https://github.com/scop/bash-completion) package, run in bash and in ponsh. A test that bash passes on this machine and ponsh does not has to be listed in `spec/bash-completion/known-failures.txt`, so the completions that work keep working. The package (GPL) is fetched into `target/`, and its tests need [uv](https://docs.astral.sh/uv/). Not part of `make check`. |
| `make spec-tools` | Sets up zoxide, direnv, starship, fzf, navi, rbenv, nvm and sdkman with the scripts they have for bash, in bash and in ponsh, and uses them at a terminal: jumping to a directory, switching versions, choosing with a key. Both have to do the same. The tools are fetched into `target/`, in the versions of `spec/tools/fetch.sh` (Linux on x86_64). Not part of `make check`. |
| `make spec-suites` | The test suites of [bats-core](https://github.com/bats-core/bats-core), [ble.sh](https://github.com/akinomyoga/ble.sh) and [modernish](https://github.com/modernish/modernish), run in bash 5.2 and in ponsh in the place of `/usr/bin/bash` in a container. A test that passes only in bash has to be listed in `spec/suites/known-failures/`. The suites are fetched into `target/`, and it needs podman. Takes two minutes. Not part of `make check`. |
| `make lean` | Checks the Lean 4 proofs in `formal/` and builds the models of the pattern matcher and of quoting (`printf %q`, `${x@Q}`). `make test` then compares the Rust code with the proved models on generated inputs. Needs [elan](https://github.com/leanprover/elan). |
| `make fail-calls` | Runs a list of short commands and lets some kinds of system calls (opening, reading, writing, copying descriptors, pipes, starting processes, waiting) fail or be interrupted, the first of each process, then the second and so on, with the fault injection of strace. A call that is refused has to be an error of the command and leave the descriptors of the shell as they were; one that is interrupted may make no difference. `make test` tries part of the refusals, if strace is there. |
| `make fuzz FUZZ_TIME=60 JOBS=1` | Feeds the parser made-up scripts with libFuzzer, on a stable toolchain: no input may make it panic, a printed script has to parse to the same tree, and reading line by line has to agree with reading the whole. An input that fails is kept in `crates/ponsh-syntax/fuzz/artifacts/`. Not part of `make check`. |
| `make fuzz-keys FUZZ_TIME=60 JOBS=1` | Types made-up sessions at ponsh in pseudoterminals: commands, control-c and control-z at any moment, `fg` and `bg`, editing, completion, history, pastes, new window sizes. After each step the prompt has to be back, with the terminal, the descriptors and the child processes as they should be. A session that fails is cut down and printed with its seed; `SEED=number` starts from the same sessions. Not part of `make check`. |
| `make bench LABEL=name` | All benchmarks, kept in `bench/results/name/`, which git ignores. Measures ponsh only, and its PGO build if there is one; `BENCH_SHELLS=all` adds zsh, bash and, if it is installed, dash, which takes several times as long. Needs hyperfine, strace and jq. |
| `make bench-scripts` | Times `bench/scripts/*.sh`. |
| `make bench-syscalls` | Counts the system calls and processes of start-up. |
| `make bench-interactive` | Times prompts, keys and completion through a pseudoterminal, on a copy of your history. |
| `make bench-summary LABEL=name` | Prints kept results as tables. |
| `make bench-compare BASE=old LABEL=new` | Compares two kept results of one machine, and marks the times that changed by a tenth or more and beyond the spread of the runs. Set `BENCH_RESULTS` to keep or read results in another directory. |

What is left to do, and what has been proposed, is in the
[issues](https://github.com/joker1007/ponsh/issues).

## Layout

```
crates/ponsh           the binary: start-up, configuration, highlighting, the interactive loop
crates/ponsh-syntax    lexer, parser, syntax tree, formatter, lint
crates/ponsh-bashfmt   commands laid out as bash shows them (GPL, optional)
crates/ponsh-pattern   pattern matching and globbing
crates/ponsh-expand    expansions
crates/ponsh-interp    execution, variables, builtins, job control, traps
crates/ponsh-sys       the system calls; the only crate with unsafe code
crates/ponsh-line      the line editor
crates/ponsh-history   the history file and its search
crates/ponsh-complete  completion: context, sources, matching, menu
crates/ponsh-prompt    prompts and starship
crates/ponsh-testkit   pty harness, spec runner, benchmark driver
formal/                Lean 4 model and proofs
spec/                  cases checked against bash
bench/                 benchmark scripts and results
docs/design.md         the design and the reasons for it (Japanese)
CLAUDE.md              how to work on ponsh, for people and agents (Japanese)
docs/man/              the manual, in Markdown
man/                   the manual pages made of it
```

## License

ponsh is under the MIT license ([LICENSE-MIT](LICENSE-MIT)), but for one crate:
`crates/ponsh-bashfmt` is under the GNU General Public License, version 3 or later
([LICENSE-GPL-3.0](LICENSE-GPL-3.0)), as parts of it were written after the source of
bash.

The default build links that crate, so the binary it makes is distributed under the GPL,
version 3 or later. A build without the feature `bash-format` (`make release-mit`)
has none of it, and is under the MIT license alone. `ponsh --version` says which of the
two a binary is, and [LICENSE.md](LICENSE.md) has this as a table.
