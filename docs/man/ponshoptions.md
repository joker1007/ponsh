---
title: PONSHOPTIONS
section: 1
date: 2026-12-29
footer: ponsh
header: ponsh manual
---

# NAME

ponshoptions - options of ponsh

# DESCRIPTION

There are three sets of options, each with a builtin of its own: `setopt` has names that
zsh uses, and `set` and `shopt` have those of bash. The builtins are described in
[ponshbuiltins(1)](ponshbuiltins.md).

# OPTIONS OF SETOPT

`setopt` *option* turns an option on and `unsetopt` *option* turns it off. Case and
underscores in a name do not count, and `no` in front turns the meaning around:
`setopt no_auto_cd` is `unsetopt autocd`. Without arguments, `setopt` lists the options
that are on, and `unsetopt` those that are off.

An option that the shell cannot follow is refused with a message and the status 1, so
that a configuration does not count on what does not happen.

## Directories

- `autocd`: A command that is the name of a directory changes to it. It works in an
  interactive shell. This is `shopt -s autocd`.
- `autopushd`: `cd` puts the directory it leaves on the directory stack. `cd -N` and
  `cd +N` take an entry from it.
- `pushdignoredups`: With `autopushd`, a directory is on the stack only once.
- `pushdminus`: Exchanges the meaning of the two signs in `cd -N` and `cd +N`.
- `pushdsilent`: `pushd` and `popd` do not print the stack.

## History

- `histignorealldups`: A command that is run again takes the place of its earlier runs.
  This is the word `erasedups` of `HISTCONTROL`. On by default.
- `histignoredups`: A command that is the same as the one before is not added. This is
  the word `ignoredups` of `HISTCONTROL`.
- `histignorespace`: A line that starts with a blank is not added. This is the word
  `ignorespace` of `HISTCONTROL`. On by default.
- `histverify`: A line that refers to the history, such as `!!`, is shown with the
  commands in place before it runs. On by default.
- `sharehistory`: What other shells add to the history is taken in at each prompt. On by
  default.

## Completion, patterns and others

- `alwaystoend`: After a completion within a word the cursor goes to the end of the
  word.
- `extendedglob`: The patterns of `shopt -s extglob`. They are those of bash, not those
  of zsh.
- `globdots`: Patterns match names that start with a dot. This is `shopt -s dotglob`.
- `longlistjobs`: `jobs` shows process IDs, as with `-l`.
- `nullglob`: A pattern that matches nothing is removed. This is `shopt -s nullglob`.
- `pipefail`: This is `set -o pipefail`.
- `interactivecomments`: Stands for `shopt -s interactive_comments`, which has no
  effect: comments are always read.
- `promptsubst`: Variables and commands in prompts are expanded. This is
  `shopt -s promptvars`, which is on unless it is turned off.

## Options that are always on

The shell does this anyway. Asking for it is taken, and turning it off is refused.

- `automenu`: Completion shows a menu.
- `autoparamslash`: A completed directory ends with a slash.
- `completeinword`: Completion works within a word.
- `extendedhistory`: The history has the time and duration of each command.
- `histexpiredupsfirst`: Repeated commands leave the history first.
- `incappendhistory`: A command is added to the history file as it runs.

## Options that are always off

The shell cannot do this. Turning it off is taken, and asking for it is refused.

- `autoremoveslash`: Taking the slash after a completed directory away again.
- `flowcontrol`: Stopping the output with Control-S in the line editor.
- `menucomplete`: Inserting the first match at once.

# OPTIONS OF SET

`set -o` *option* turns an option on and `set +o` *option* turns it off. Some have a
letter: `set -e` and `set +e`. `set -o` alone lists all of them.

- `allexport`: `-a`: every variable that is assigned is exported.
- `braceexpand`: `-B`: words such as `{a,b}` and `{1..3}` are expanded. On from the
  start.
- `errexit`: `-e`: the shell exits when a command fails, except where its status is
  tested.
- `errtrace`: `-E`: functions and subshells take over the trap for `ERR`.
- `functrace`: `-T`: functions, subshells and the files that `.` reads take over the traps
  for `DEBUG` and `RETURN`.
- `histexpand`: `-H`: references to the history, such as `!!`, are expanded in the lines
  that are typed, as long as `history` is on too. On in an interactive shell; it has no
  effect in another.
- `history`: The lines that are typed go into the history. On in an interactive shell; it
  has no effect in another.
- `monitor`: `-m`: job control. On in an interactive shell. In a script, too, each command gets a
  process group of its own then, the script goes on when one is stopped, and ends when one is
  ended by the interrupt key.
- `noclobber`: `-C`: `>` does not overwrite a file. `>|` does.
- `noexec`: `-n`: nothing more runs, but the rest of a script is still read, which finds
  the syntax errors in it. An interactive shell ignores it.
- `noglob`: `-f`: file names are not matched.
- `nounset`: `-u`: a parameter that is not set is an error.
- `pipefail`: The status of a pipeline is that of the last command in it that failed.
- `verbose`: `-v`: input is written to the standard error as it is read.
- `xtrace`: `-x`: each command is written to the standard error before it runs, with what
  its words expand to. So are assignments, the tests of `[[ ]]`, expressions, and the first
  line of `for`, `case` and `select`. In front stands the value of `PS4`, which is expanded
  as a prompt is. Its first character is there once more for each command substitution,
  `eval`, `.` or trap that the command is in. The `EXIT` trap of the shell itself does not
  count, only that of a subshell.

## Without effect

These options of bash are taken and listed, so that scripts go on, but change nothing:

- `emacs`: The line editor always has the keys of emacs.
- `hashall`: Where commands are is always remembered.
- `ignoreeof`: Control-D on an empty line ends the shell.
- `interactive-comments`: Comments are always read.
- `keyword`: Only assignments before a command go to its environment.
- `nolog`: It has no effect in bash either.
- `notify`: The end of a job is told before the next prompt.
- `onecmd`: The shell goes on after one command.
- `physical`: Use `cd -P`.
- `posix`: The rules are always those of bash, but an assignment in front of a special
  builtin, such as `:`, `eval` or `export`, stays after it, as POSIX asks, and in
  `"${x:-'}'}"` the first brace ends the expansion. That holds for what is read after
  the option is set, not for the rest of its line or for functions defined before. Turning
  it on turns on `expand_aliases` too.
- `privileged`: It changes nothing.
- `vi`: There is no vi mode.

# OPTIONS OF SHOPT

`shopt -s` *option* turns an option on and `shopt -u` *option* turns it off. `shopt`
alone lists all of them.

- `array_expand_once`, `assoc_expand_once`: With either, the subscript of an element that is
  named to `read`, `printf -v` or `wait -p` is not expanded, and neither is the key of an
  associative array that is named to `unset` or `test -v`, or the subscript of a
  reference that is read in an expression of `let`. Off by default.
- `autocd`: A command that is the name of a directory changes to it. It works in an
  interactive shell. Off by default.
- `cdable_vars`: Where `cd` finds no directory, its argument may be the name of a
  variable with the directory in it, which is then shown.
- `dotglob`: Patterns match names that start with a dot.
- `execfail`: An `exec` that fails does not end the shell. An interactive shell never ends
  there.
- `expand_aliases`: Aliases are expanded. On in an interactive shell.
- `extglob`: The patterns with a list in parentheses. See
  [ponshsyntax(1)](ponshsyntax.md).
- `failglob`: A pattern that matches nothing is an error.
- `globstar`: `**` matches directories at any depth.
- `inherit_errexit`: A command substitution keeps `errexit`.
- `lastpipe`: The last command of a pipeline runs in the shell itself, where there is no
  job control.
- `nocaseglob`: File names are matched without regard to case.
- `nocasematch`: `case` and `[[` match without regard to case.
- `nullglob`: A pattern that matches nothing is removed.
- `promptvars`: Variables and commands in `PS1`, `PS2` and `PS4` are expanded, after the
  escapes. On at the start.

## Without effect

These options of bash are taken and listed, so that scripts go on, but change nothing,
whether they are on or off:

- `bash_source_fullpath`,
  `cdspell`, `checkhash`, `checkjobs`, `checkwinsize`, `cmdhist`, `compat31`,
  `compat32`, `compat40`, `compat41`, `compat42`, `compat43`, `compat44`,
  `complete_fullquote`, `direxpand`, `dirspell`, `extdebug`, `extquote`,
  `force_fignore`, `globasciiranges`, `globskipdots`, `gnu_errfmt`, `histappend`,
  `histreedit`, `histverify`, `hostcomplete`, `huponexit`, `interactive_comments`,
  `lithist`, `localvar_inherit`, `localvar_unset`, `login_shell`, `mailwarn`,
  `no_empty_cmd_completion`, `noexpand_translation`, `patsub_replacement`, `progcomp`,
  `progcomp_alias`, `restricted_shell`, `shift_verbose`, `sourcepath`,
  `varredir_close`, `xpg_echo`: `login_shell` tells whether this is a login shell. Use
  `setopt histverify` for what `histverify` does in bash.

# SEE ALSO

[ponsh(1)](ponsh.md), [ponshbuiltins(1)](ponshbuiltins.md),
[ponshline(1)](ponshline.md), [ponshsyntax(1)](ponshsyntax.md)
