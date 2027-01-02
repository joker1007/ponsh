---
title: PONSHLINE
section: 1
date: 2026-12-29
footer: ponsh
header: ponsh manual
---

# NAME

ponshline - the line editor of ponsh

# DESCRIPTION

An interactive shell reads commands with this editor. It colors the line as it is typed,
suggests the rest of it from the history, and completes words. Every key runs a widget.
Keys are bound by `bindkey`, and `zle` makes functions into widgets; see
[ponshbuiltins(1)](ponshbuiltins.md).

A command that is not finished, such as one with an open quote, goes on in the next
line. The whole of it can be edited until it runs. Text that is pasted is inserted as it
is and does not run by itself.

# KEYS

In the notation of `bindkey`, `^X` is Control-X, `^?` the Backspace key of most
terminals, `^[` or `\e` Escape, and `\M-x` Escape and then x, which is what Alt-X sends.
`\C-x`, `\n`, `\t`, `\r`, `\xHH` and `\NNN` are understood too. `bindkey` without
arguments lists all bindings. The common ones are:

- Tab: `expand-or-complete`
- Shift-Tab: `reverse-menu-complete`
- Escape: `cancel-completion`
- Up: `up-line-or-beginning-search`
- Down: `down-line-or-beginning-search`
- Control-R: `history-incremental-search-backward`
- Control-A: `beginning-of-line`
- Control-E: `end-of-line`
- Control-Left: `backward-word`
- Control-Right: `forward-word`
- Control-W: `backward-kill-word`
- Control-U: `kill-whole-line`
- Control-K: `kill-line`
- Control-Y: `yank`
- Control-_: `undo`
- Control-X Control-E: `edit-command-line`
- Control-C: `send-break`
- Control-D: `delete-char-or-list`
- Alt-Return: `self-insert-unmeta`

# WIDGETS

Where several names stand together, they do the same or differ as described.

## Moving

- `backward-char`, `forward-char`: Moves by a character. At the end of the line,
  `forward-char` takes the suggestion.
- `backward-word`, `emacs-backward-word`, `forward-word`, `emacs-forward-word`: Moves by
  a word. `forward-word` goes to the start of the next word and `emacs-forward-word` to
  the end of this one. At the end of the line they take a word of the suggestion.
- `beginning-of-line`, `end-of-line`: Goes to the start or the end of the line. At its
  end, `end-of-line` takes the suggestion.
- `beginning-of-buffer`, `end-of-buffer`, `beginning-of-buffer-or-history`,
  `end-of-buffer-or-history`: Goes to the start or the end of all lines.

## Changing the text

- `self-insert`: Inserts the character that was typed.
- `self-insert-unmeta`: Inserts a line break.
- `magic-space`: Expands an abbreviation and references to the history, and inserts a
  blank.
- `quoted-insert`: Inserts the next key as it is.
- `bracketed-paste`: Inserts pasted text.
- `backward-delete-char`, `delete-char`: Deletes a character.
- `delete-char-or-list`: Deletes a character, or ends the shell if the line is empty.
- `kill-line`, `backward-kill-line`, `kill-whole-line`, `kill-buffer`: Kills to the end
  of the line, to its start, the whole line, or all lines.
- `kill-word`, `backward-kill-word`: Kills a word.
- `unix-word-rubout`: Kills back to a blank.
- `yank`, `yank-pop`: Inserts what was killed last; after that, puts what was killed
  before in its place.
- `transpose-chars`: Exchanges two characters.
- `capitalize-word`, `up-case-word`, `down-case-word`: Changes the case of a word.
- `copy-prev-shell-word`: Inserts the word before the cursor again.
- `insert-last-word`: Inserts the last word of the command before, and pressed again of
  the one before that.
- `expand-abbreviation`: Expands an abbreviation.
- `undo`, `redo`: Takes a change back, or makes it again.
- `edit-command-line`: Edits the line in `VISUAL` or `EDITOR`.

## History

- `up-line-or-history`, `down-line-or-history`, `up-history`, `down-history`: Goes to
  the line above or below, and from the first or last one to another command. The short
  names always go to another command.
- `up-line-or-beginning-search`, `down-line-or-beginning-search`, `up-line-or-search`,
  `down-line-or-search`: The same, but only to commands that start with what is before
  the cursor.
- `history-beginning-search-backward`, `history-beginning-search-forward`,
  `history-search-backward`, `history-search-forward`: Goes to a command that starts
  with what is before the cursor, which stays where it is.
- `history-incremental-search-backward`, `history-incremental-search-forward`: Searches
  the history for text that is typed.

All but the last two also go to the lines that this shell ran and did not keep in the
history; see THE HISTORY below.

## Completion and the line

- `expand-or-complete`, `complete-word`, `menu-complete`, `menu-expand-or-complete`,
  `list-choices`, `reverse-menu-complete`: Completes the word before the cursor. In the
  menu they go to the next match, and `reverse-menu-complete` to the one before.
- `cancel-completion`: Stops a completion that is waited for, or leaves the menu.
- `autosuggest-accept`: Takes the suggestion.
- `accept-line`: Runs the line.
- `send-break`: Gives the line up.
- `clear-screen`: Clears the screen.
- `redisplay`: Draws the line again.
- `reset-prompt`: Makes the prompt anew and draws it.

# WIDGETS OF YOUR OWN

A function that `zle -N` made into a widget sees the line in these variables, and
changes it by assigning to them.

- `BUFFER`: The whole text.
- `LBUFFER`, `RBUFFER`: What is before and after the cursor.
- `CURSOR`: Where the cursor is, in characters.
- `KEYS`: The keys that led to the widget.
- `WIDGET`: The name of the widget.

```sh
insert-date() { LBUFFER+=$(date +%F); }
zle -N insert-date
bindkey '^Xd' insert-date
```

# COMPLETION

If there is one match, it is inserted. If there are more, a menu opens: typing narrows
it, Tab and the arrows move in it, Return or a blank takes a match, a slash goes on into
a directory, and Escape leaves it.

The words for the arguments of a command come from what `completer` says for it, or else
from what was registered with `complete`, and after that only from the names of files. For
other commands these are asked in turn, and the first that knows the command decides, even
if it has no match:

1. The shell itself, for commands such as `cd`, `fg` or `unset`.
2. The program carapace, if it is installed and `completer -d` has not turned it off.
3. A completion of the bash-completion package, or one that is loaded on demand.
4. The names of files.

# THE HISTORY

The history file has the time, the duration, the status and the directory of each
command, and all shells of a user add to it. What the others ran is seen at the next
prompt; `unsetopt sharehistory` turns that off. `HISTCONTROL`, `HISTSIZE` and
`HISTFILESIZE` say what is kept, and `hook add addhistory` has a function decide.

A line that is not kept, such as one that starts with a blank or one that is run after
`set +o history`, can still be recalled in the shell that ran it, with the keys that go
through the history line by line, such as Up and Control-P. It comes back as it was
typed, so with its blank it is not kept the next time either. One that was left out by
`set +o history` has no blank, and is kept if it is run again after `set -o history`. It
is only in the memory of that shell: it is never written to a file, and the lists of
`history` and `fc`, references such as `!!`, suggestions, Control-R and
`insert-last-word` do not have it. The last 1000 such lines are remembered, or the last
`HISTSIZE` if that is less, and `history -c` forgets them.

A line with a reference to the history, such as `!!`, is shown expanded first, and runs
with the next Return, unless `unsetopt histverify` is given.

# PROMPTS

With `PONSH_PROMPT=starship`, starship draws the prompt, a right prompt and the one for
further lines. The shell does not wait for it longer than `PONSH_PROMPT_WAIT` says: it
shows the prompt as it was last, and corrects it when the new one is there. The first
prompt has none before it to show, and waits for up to two seconds. Otherwise the prompt
is `PS1`, and `PS2` for further lines. Variables and commands in them are expanded, unless
`shopt -u promptvars` is given, and these escapes:

- `\u`: The user, from `USER`.
- `\h`, `\H`: The host, up to the first dot or in full.
- `\w`, `\W`: The working directory, or its last part.
- `\$`: `#` for root, and a dollar sign for others.
- `\t`, `\T`, `\@`, `\A`: The time: with 24 hours, with 12 hours, with 12 hours and am
  or pm, and without seconds.
- `\d`: The date.
- `\D{format}`: The time in a format of **strftime**(3).
- `\j`: The number of jobs.
- `\!`, `\#`: The number of the command in the history.
- `\s`: The name of the shell.
- `\v`, `\V`: The version of bash that the shell says it is.
- `\n`, `\r`, `\a`, `\e`: A line break, a carriage return, a bell and Escape.
- `\NNN`: The character with this octal number, which has three digits.
- `\[`, `\]`: Go around what does not move the cursor, such as colors.

The user, the host, the directory and the name of the shell are text, also in the commands
of a prompt: the shell runs and expands nothing in them. A control character in them stands
as a caret and a character, such as `^J` for a line break.

A command that reads its arguments or its input as a program, such as `eval`, `sh -c` or
`awk`, can still run a part of such a name. Do not write these escapes into a program.
Take the directory from `$PWD` there, as in `sh -c 'basename "$PWD"'`. In single quotes and
in a here-document with a quoted delimiter, a backslash stands before `$`, a backquote, a
double quote and a backslash of the name, and in single quotes an underscore in the place of
a single quote.

# COLORS

`PONSH_COLORS` changes the colors. It has names with the numbers of a style of the
terminal, separated by colons. A name with nothing after the equals sign has no style.

```sh
PONSH_COLORS='command=1;32:unknown=31:file=4'
```

The names for the command line are:

- `command`: A command that exists.
- `unknown`: A word in the place of a command that names none.
- `keyword`: A word of the language.
- `quoted`: Quoted text.
- `variable`: A parameter.
- `comment`: A comment.
- `file`: A word that names a file.

And for what is around it:

- `suggestion`: The suggestion from the history.
- `mark`: The mark after output that did not end its line.
- `selected`: The chosen match of the menu.
- `description`: The descriptions of matches.
- `group`: The headings of the menu.
- `status`: The line below the menu.

Files in the menu are colored by `LS_COLORS`.

# TERMINALS THAT CAN ONLY PRINT

Where `TERM` is `dumb`, nothing is colored or drawn again, and there is no menu: the
matches are printed below the line. Only the simple keys for moving, deleting, the
history and completion are there, and they cannot be bound.

# SEE ALSO

[ponsh(1)](ponsh.md), [ponshbuiltins(1)](ponshbuiltins.md),
[ponshoptions(1)](ponshoptions.md), [ponshsyntax(1)](ponshsyntax.md), **strftime**(3)
