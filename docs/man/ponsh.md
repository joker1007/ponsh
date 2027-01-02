---
title: PONSH
section: 1
date: 2026-12-29
footer: ponsh
header: ponsh manual
---

# NAME

ponsh - a fast shell that is compatible with bash

# SYNOPSIS

```
ponsh [option ...] [script [argument ...]]
ponsh [option ...] -c command [name [argument ...]]
ponsh [option ...] -s [argument ...]
ponsh --lint script ...
ponsh --help
ponsh --version
```

# DESCRIPTION

`ponsh` is a command language interpreter. It runs scripts written for bash and for the
POSIX shell, and has a line editor of its own for the terminal, in the manner of zsh. It
reads commands from *script*, from the argument of `-c`, or from the standard input.
Commands that come from the standard input run as soon as their last line is there, and can
read what follows that line themselves.
A *script* without a slash in its name that is not in the current directory is looked for
in `PATH`.

When it is started without *script* and `-c`, and the standard input and the standard
error are terminals, it is interactive: it shows a prompt and reads commands with the
line editor.

The manual is in several parts:

- [ponsh(1)](ponsh.md): How the shell is started, the files it reads, and the variables
  it goes by.
- [ponshbuiltins(1)](ponshbuiltins.md): The commands that are built in.
- [ponshoptions(1)](ponshoptions.md): The options of `setopt`, `set` and `shopt`.
- [ponshsyntax(1)](ponshsyntax.md): The language: commands, expansions, patterns and
  redirections.
- [ponshline(1)](ponshline.md): The line editor: keys, widgets, completion, history,
  prompts and colors.

The options are:

- `-c` *command*: Runs *command*. The first argument after it becomes `$0` and the
  others the positional parameters.
- `-i`: Asks for an interactive shell. It takes no *script*. With `-c` the shell reads the
  startup files, has aliases and job control, and runs *command* without a prompt; without
  `-c` it has no effect where there is no terminal.
- `-l`, `--login`: Makes this a login shell, as a name that starts with a dash does.
- `-s`: Reads the commands from the standard input; every argument is a positional
  parameter.
- `-o` *option*, `+o` *option*: Turns an option of `set -o` on or off, as in
  `-o pipefail`.
- `-O` *option*, `+O` *option*: Turns an option of `shopt` on or off.
- `-a`, `-e`, `-f`, `-n`, `-u`, `-v`, `-x` and the other letters of `set`: Turn that
  option on, and with `+` in place of the dash off. While the startup files are read, a
  command that fails does not end the shell.
- `--posix`: As `-o posix`; [ponshoptions(1)](ponshoptions.md) says how little that
  changes.
- `--verbose`: As `-v`.
- `--norc`: Reads none of the startup files, `/etc/profile` included.
- `--noprofile`: Does not read `/etc/profile`. An interactive shell still reads the files
  of the user, and any other reads no startup file at all.
- `--rcfile` *file*, `--init-file` *file*: Has an interactive shell read *file* in the place
  of all the files of the user. If it is not there, nothing is read and nothing said. The
  history file is not tidied by such a shell. With `--norc`, *file* is not read either.
- `--noediting`: Reads lines as on a terminal that can only print, whatever `TERM` is.
- `--lint` *script ...*: Runs nothing, but writes what in each *script* means another
  thing here than in zsh: syntax only zsh has, and variables without quotes, whose
  values are split into words here. There is a line for each finding.
- `--help`: Writes how the shell is started and a list of the options.
- `--version`: Writes the version and the license of this build. A build of another commit
  than the one of the release has the number of commits since and the commit after the
  version, as in `0.1.0+12.gd9f6d08`, and `.dirty` if its sources were changed. The number
  is left out, as in `0.1.0+gd9f6d08`, if the release is not in the history of the commit.

Letters can be written together, as in `-lc` and `-eo pipefail`. The options come before
*script* and before *command*; `--` or `-` ends them. `--lint` has to be the first
argument. The other long options can be written with one dash too, as in `-norc`, but only
before any letters: `-posix` after `-e` is five letters.

# STARTUP FILES

An interactive shell reads these files in this order, those that are there:

- `$XDG_CONFIG_HOME/ponsh/env.ponsh`: The environment.
- `$XDG_CONFIG_HOME/ponsh/config.ponsh`: The configuration.
- `$XDG_CONFIG_HOME/ponsh/conf.d/*.ponsh`: Parts of the configuration, in the order of
  their names.
- `~/.ponshrc`: More of the configuration.

Where `XDG_CONFIG_HOME` is not set, `~/.config` is used.

A login shell, interactive or not, reads `/etc/profile` before all of them, for the
environment of the system; `--noprofile` keeps it from that. While it does, `BASH`,
`BASH_VERSION` and `BASH_VERSINFO` are not set, so that the file does not go on to set up
bash. `PS1`, `HISTSIZE`, `HISTFILESIZE` and `HISTCONTROL` are put back afterwards;
whatever else the file changes stays.

A shell that is not interactive reads `env.ponsh` alone of the files above, and that only
if it is a login shell or if ssh starts it to run a command: with `-c`, where `SSH_CLIENT`
is set and `SHLVL` is 1, as in the first shell of a session. What the files write to the
standard output then gets in the way of programs such as `scp`. Any other shell reads
nothing. The files of bash, such as `~/.bashrc`, are not read, and neither is what
`BASH_ENV` or `ENV` names.

A small configuration:

```sh
PONSH_PROMPT=starship
setopt autocd autopushd pushdignoredups
bindkey '^[[A' up-line-or-beginning-search
abbr g=git
eval-cached zoxide init bash
defer source /usr/share/bash-completion/bash_completion
```

# ENVIRONMENT

The variables below are those that are ponsh's own, and those of other shells that
change what the interactive shell does. They need not be exported.

- `CARAPACE_BRIDGES`: If it is set, carapace is asked about commands it does not list
  too, as it may get their completions from another shell.
- `CDPATH`: The directories, separated by colons, in which `cd` looks for a relative
  name.
- `FCEDIT`, `VISUAL`, `EDITOR`: The editors. `fc` uses `FCEDIT` or `EDITOR`, and the
  widget `edit-command-line` uses `VISUAL` or `EDITOR`. Without them it is `vi`.
- `HISTCONTROL`: What is left out of the history, as words separated by colons:
  `ignorespace` for lines that start with a blank, `ignoredups` for a command that is
  the same as the one before, `ignoreboth` for both, and `erasedups` for all earlier
  runs of a command. Not set, it is `ignorespace:erasedups`. A line that is left out can
  be recalled in the same shell all the same: see [ponshline(1)](ponshline.md).
- `HISTFILESIZE`: How many commands the history file is left with when it is tidied. Not
  set, it is as `HISTSIZE`, and where that is not set either, nothing is cut from the
  file.
- `HISTSIZE`: How many commands are remembered. The default is 100000, and a negative
  number means all. With 0 nothing is, not even the lines that are left out of the history.
- `LC_ALL`, `LC_CTYPE`, `LANG`: The locale, of which the first that is not empty counts.
  In the locales `C` and `POSIX` each byte of a value is a character to the script: for
  the length and the parts of a value, patterns, the regular expressions of `=~`, the case
  of letters and `read -n`. In any other, and if none is set, the characters are those of
  UTF-8. The line editor always takes them as UTF-8. The order of letters is that of
  Unicode in every locale, so `[a-z]` has no `é`, and `[ぁ-ん]` can be written. Where the
  system has no locale for UTF-8, `=~` matches bytes.
- `LS_COLORS`: The colors of files in the completion menu.
- `PONSH_COLORS`: The colors of the line editor. See [ponshline(1)](ponshline.md).
- `PONSH_COMPLETE_WAIT`: How many milliseconds completion waits for carapace. The
  default is 3000.
- `PONSH_HISTFILE`: The file the history is kept in. The default is
  `$XDG_DATA_HOME/ponsh/history`, with `~/.local/share` where `XDG_DATA_HOME` is not
  set. `HISTFILE` is not used.
- `PONSH_PROMPT`: The program that draws the prompt, such as `starship`. Not set, empty
  or `ps1`, the prompt comes from `PS1`.
- `PONSH_PROMPT_WAIT`: How many milliseconds a prompt waits for that program before the
  last one is shown in its place. The default is 50. The first prompt waits for up to
  two seconds.
- `PONSH_VERSION`: The version of ponsh, without what `--version` adds about the commit. It
  is set by the shell, and tells it apart from bash.
- `PROMPT_COMMAND`: A command that runs before each prompt, or an array of them.
- `PS1`, `PS2`: The prompt, and the one for the further lines of a command. See
  [ponshline(1)](ponshline.md).
- `PATH`: The directories in which commands are looked for. If it is not set at the start,
  it is `/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, which programs that
  the shell starts do not get.
- `TERM`: If it is `dumb`, the line editor only prints: no colors, and nothing is drawn
  again.
- `TIMEFORMAT`: The format in which `time` writes its result.
- `WORDCHARS`: The characters that are part of a word for the widgets, besides letters
  and digits.

`BASH_VERSION` is `5.2.0(1)-release`, so that scripts that ask for bash go on.

# FILES

- `$XDG_DATA_HOME/ponsh/history`: The history, unless `PONSH_HISTFILE` says otherwise.
- `$XDG_CACHE_HOME/ponsh/eval-cached`: What `eval-cached` keeps. Where `XDG_CACHE_HOME`
  is not set, it is under `~/.cache`.

# EXIT STATUS

The status is that of the last command that ran, or the one given to `exit`. It is 127
for a command that is not found, 126 for one that cannot be run, and 128 and the number
of the signal for one that a signal ended. With `--lint` it is 0 if nothing was found, 1
if something was, and 2 if a script cannot be read.

# DIFFERENCES FROM BASH

The line editor is not readline: `inputrc` is not read and there is no vi mode. The
history has a file and a format of its own. Some options are taken and change nothing;
[ponshoptions(1)](ponshoptions.md) says which.

# SEE ALSO

**bash**(1), [ponshbuiltins(1)](ponshbuiltins.md), [ponshline(1)](ponshline.md),
[ponshoptions(1)](ponshoptions.md), [ponshsyntax(1)](ponshsyntax.md)
