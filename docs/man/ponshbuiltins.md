---
title: PONSHBUILTINS
section: 1
date: 2026-12-29
footer: ponsh
header: ponsh manual
---

# NAME

ponshbuiltins - commands that are built into ponsh

# DESCRIPTION

These commands run in the shell itself. The first section has the ones that bash does
not have; they change nothing for a script that was written for bash. The second has
those of bash, with the options that work here. Unless something else is said, the
status is 0 for success, 1 for a failure and 2 for wrong usage.

`help` shows the text of this page, below a line of usage. For the builtins of bash it is
the line that bash shows, with options that are not there; this page has those that are.

# BUILTINS OF PONSH

## `abbr`

```
abbr [-g] name=expansion
abbr erase [-g] name
abbr expand name
abbr list
abbr clear
```

Defines an abbreviation: a word that the line editor replaces by *expansion* when a
blank or Return is typed after it, so that what will run is seen. It is replaced where a
command can start, or, with `-g`, anywhere in the line. Without arguments, and with
`list`, the abbreviations are shown as the commands that define them. `expand` prints
what one stands for, and `clear` removes them all.

```sh
abbr g=git
abbr -g G='| grep'
```

## `add-zsh-hook`

```
add-zsh-hook [-d] event function
```

The name zsh has for `hook` `add` and, with `-d`, for `hook` `remove`.

## `bindkey`

```
bindkey [-s] key widget
bindkey -r key
bindkey [-L] [key]
```

Binds a sequence of keys to a widget of the line editor, or with `-s` to text that is
read as if it were typed. `-r` removes a binding. With *key* alone the binding is shown,
and without arguments all of them, with `-L` as commands. `-l` lists the keymaps. There
is one keymap, that of emacs: `-e` and `-M` *emacs* are taken, bindings for another `-M`
are left out, and `-v` is refused. The notation of keys and the widgets are in
[ponshline(1)](ponshline.md).

## `completer`

```
completer
completer carapace | bash | files name ...
completer -r name ...
completer -e | -d program ...
```

Says where the words that complete the arguments of the command *name* come from: from
carapace, from a completion function for bash, or from the names of files. `-r` takes
that back. `-d` turns off a program that completion asks, for all commands, and `-e`
turns it on again. The only such program is `carapace`, which is on by default. Without
arguments, all of this is listed.

## `defer`

```
defer [-12] name [arg ...]
defer [-12] -c command
```

Puts a command off until the prompt is shown and no key is waiting, so that a slow part
of the configuration does not hold up the first prompt. What is put off runs in order,
and in any case before the next command line runs and before a word is completed. A
command that is put off by one that was itself put off waits for the next prompt.

The input is empty and the output is dropped: `-1` keeps the standard output and `-2`
the standard error. With `-c` the argument is read as shell code. A shell that is not
interactive runs the command at once.

## `eval-cached`

```
eval-cached command [argument ...]
eval-cached --clear
```

Runs a program and evaluates what it writes, as `eval` with a command substitution does,
but keeps the output, and uses it the next time without running the program. It runs
again when its file changes. What a command that fails writes is neither evaluated nor
kept. The environment is not looked at: use `eval` for a program whose output depends on
it.

With the option `--clear` everything that was kept is forgotten.

## `hook`

```
hook add event function
hook remove event function
hook list [event]
```

Has a function called at certain moments of an interactive shell. The events are:

- `precmd`: Before each prompt.
- `preexec`: Before a command line that was typed runs. The line is the argument.
- `chpwd`: After the working directory changed, in a script too.
- `addhistory`: Before a command line goes into the history. The line is the argument,
  and a status other than 0 keeps it out.

## `path`

```
path
path prepend | append | remove dir ...
path dedup
```

Changes `PATH`. `prepend` and `append` add those of the directories that exist, and
`remove` removes directories. No directory is in the result twice, and `dedup` does
nothing else than that. Without arguments, the directories are listed, one on a line.

## `setopt`

```
setopt [option ...]
```

Turns on options by the names zsh has for them, or lists those that are on. See
[ponshoptions(1)](ponshoptions.md).

## `unsetopt`

```
unsetopt [option ...]
```

Turns off options by the names zsh has for them, or lists those that are off.

## `zle`

```
zle -N widget [function]
zle -D widget ...
zle -l
zle -M message
zle widget [arg ...]
zle
```

Works with the widgets of the line editor. `-N` makes a function a widget, by default
the one of the same name. `-D` removes such a widget and `-l` lists them.

Within a widget, `-M` shows a message below the line, and a name runs another widget; a
dot in front of the name asks for the one of the editor where a function has taken its
place. Without arguments, the status is 0 within a widget and 1 outside. The options
`-I`, `-U`, `-K` and `-F` of zsh are taken and change nothing. See
[ponshline(1)](ponshline.md).

## `zsh-defer`

```
zsh-defer [-12] [-c] command [arg ...]
```

The name zsh users know for `defer`.

# BUILTINS OF BASH

## `:`

```
: [argument ...]
```

Does nothing, with the status 0. The arguments are expanded.

## `.`, `source`

```
. filename [argument ...]
source filename [argument ...]
```

Runs the commands of a file in this shell. A name without a slash is looked for in
`PATH`, then in the current directory. The arguments, if there are any, are the
positional parameters meanwhile.

## `[`

```
[ expression ]
```

The same as `test`, with `]` as the last argument.

## `alias`

```
alias [-p] [name[=value] ...]
```

Defines aliases, or shows them. A new one is known from the next line that is read on. See
[ponshsyntax(1)](ponshsyntax.md).

## `bg`

```
bg [job ...]
```

Continues stopped jobs in the background.

## `bind`

```
bind key:function
bind -x key:command
bind -r key
bind -X
```

Binds a key sequence, in the notation of readline, to the widget that does what a
function of readline does, or with `-x` to a command, which sees and changes the line in
`READLINE_LINE` and `READLINE_POINT`. `-r` removes a binding. `-X` lists the keys that
`-x` bound to commands, in a form that `-x` takes too. The other options that list
something, or name keymaps and files, are taken and change nothing, and so do settings of
readline variables. New configurations are better off with `bindkey`.

## `break`

```
break [n]
```

Leaves a loop, or *n* of them.

## `builtin`

```
builtin name [argument ...]
```

Runs a builtin even where a function has its name.

## `caller`

```
caller [n]
```

Prints the line and the file from which the running function was called, and with *n*
the name of the function too, *n* calls further out.

## `cd`

```
cd [-L | -P [-e]] [dir]
```

Changes the working directory, to `HOME` without an argument and to the one before with
`-` as the argument. A relative name is also looked for in `CDPATH`. `-P` follows
symbolic links and `-L`, the default, keeps their names. With `-e` the status of `cd -P`
is 1 if the new directory has no name any more. With a directory stack, `cd -N`
and `cd +N` go to an entry of it: `+` counts from the newest entry, as `dirs -v` numbers
them, and `-` from the oldest, or the other way around with `setopt pushdminus`.

## `command`

```
command [-p] [-v | -V] name [argument ...]
```

Runs a command even where a function has its name. `-v` prints what the name stands for,
and `-V` says it in words. With `-p`, programs are looked for in `/bin` and `/usr/bin`,
whatever `PATH` is.

## `compgen`

```
compgen [option ...] [word]
```

Prints the words that a specification for `complete` gives for *word*. `-V` *name* puts
them into an array.

## `complete`

```
complete [option ...] name ...
complete -p | -r [name ...]
```

Says how the arguments of commands are completed. `-p` prints and `-r` removes what was
said. In place of names, `-D` is for commands without a specification of their own, `-E`
for an empty line and `-I` for the first word.

- `-F` *function*: A function that puts the words into `COMPREPLY`.
- `-C` *command*: A command that prints the words.
- `-W` *list*: The words themselves.
- `-G` *pattern*: The names of files that match.
- `-A` *action*: Words of a kind, such as `alias`, `command`, `directory`, `file`,
  `function` or `variable`. The most common have a letter: `-a`, `-c`, `-d`, `-f` and
  others.
- `-X` *pattern*: Leaves out words that match, or with `!` in front those that do not.
- `-P` *prefix*: Goes in front of each word.
- `-S` *suffix*: Goes after each word.
- `-o` *option*: Changes how the words are used: `nospace`, `filenames`, `default` and
  others.

## `compopt`

```
compopt [-o | +o option] [-DEI] [name ...]
```

Changes the options of a specification, within a completion function those of the
running one.

## `continue`

```
continue [n]
```

Goes on with the next turn of a loop, or of the *n*th loop around it, counted from the
innermost.

## `declare`, `typeset`

```
declare [-aAgilnrux] [name[=value] ...]
declare -p [name ...]
declare -f | -F [name ...]
typeset [option ...] [name[=value] ...]
```

Declares variables. `-a` makes an indexed array, `-A` an associative one, `-i` an
integer, `-l` and `-u` a value in lower or upper case, `-n` a reference to another
variable or an element of an array, `-r` a read-only and `-x` an exported one. `+` in place of the dash takes the
attribute away. In a function the variable is local, unless `-g` is given. An array of one
kind does not become one of the other, and `+a` and `+A` are refused for an array. With
`-a` or `-A`, an argument whose value is the text of a list, as in `declare -a 'x=(1 2)'`,
is read as that list. `-p` prints
declarations, `-f` functions and `-F` their names. `-c`, `-I` and `-t` are not there.

## `dirs`

```
dirs [-clpv]
```

Prints the directory stack. `-l` writes the home directory in full, `-p` puts one entry
on a line, `-v` numbers them, and `-c` empties the stack.

## `disown`

```
disown [-ar] [-h] [job ...]
```

Removes jobs from the table of the shell: `-a` all, `-r` the running ones. With `-h`
they stay in it. The shell does not send its jobs the hang-up signal in any case.

## `echo`

```
echo [-neE] [argument ...]
```

Prints its arguments. `-n` leaves the newline out, `-e` reads escapes with a backslash
and `-E` does not.

## `enable`

```
enable [-an] [name ...]
```

Turns builtins on, or off with `-n`. Without names they are listed, with `-a` those that
are off too. Builtins cannot be loaded from files.

## `eval`

```
eval [argument ...]
```

Joins the arguments and runs them as a command.

## `exec`

```
exec [-c] [-l] [-a name] [command [argument ...]]
```

Puts a command in the place of the shell. `-a` gives it another name, `-c` an empty
environment and `-l` a name that starts with a dash. Without a command, redirections
apply to the shell. If the command cannot be started, the shell ends, unless it is
interactive or the option `execfail` is on.

## `exit`

```
exit [n]
```

Ends the shell with the status *n*, or that of the last command. An interactive shell
with stopped jobs first only says that there are some, as for control-D on an empty line,
and ends when it is told again right after that or after `jobs`. What runs around the
lines that are typed, such as `PROMPT_COMMAND` and hooks, changes nothing about that, and
`exit` in it or in a trap ends the shell at once.

## `export`

```
export [-n] [name[=value] ...]
export -f name ...
export -p
```

Puts variables into the environment of commands, or with `-f` functions. `-n` takes them
out again, and `-p` lists them.

## `false`

```
false
```

Does nothing, with the status 1.

## `fc`

```
fc [-e editor] [-r] [first] [last]
fc -l [-nr] [first] [last]
fc -s [pat=rep ...] [command]
```

Works with the commands of the history. `-l` lists them, the last 16 by default, without
numbers with `-n` and in the other order with `-r`. `-s` runs one again, with *pat*
replaced by *rep*. Otherwise the commands are edited and then run. The editor is that of
`-e`, `FCEDIT` or `EDITOR`. A command is named by its number, by a negative number that
counts back, or by how it starts.

## `fg`

```
fg [job]
```

Continues a job in the foreground.

## `getopts`

```
getopts optstring name [argument ...]
```

Reads the next option of the positional parameters, or of the arguments, into *name*,
with its value in `OPTARG` and the place to go on in `OPTIND`.

## `hash`

```
hash [-r] [-d | -t] [name ...]
hash -p path name ...
```

Looks commands up and remembers where they are. `-r` forgets all, `-d` the names, `-t`
prints what is remembered and `-p` says where a name is.

## `help`

```
help [-dms] [pattern ...]
```

Prints how the builtins are called whose name is *pattern*, or starts with it, or else
matches it, and what this page says of them. It fails if there is none for any *pattern*. `-s` prints the usage alone, `-d` one sentence, and `-m` what
looks like a page of a manual. Without a pattern the usage of all is printed.

## `history`

```
history [n]
history -c | -w
history -d offset
history -p | -s argument ...
history import --zsh file
history export --bash [file]
```

Lists the history, or its last *n* commands. `-c` empties the list, `-d` deletes an
entry or a range such as `3-5`, negative numbers counting from the end, `-p` prints the
arguments with references to the history expanded, and `-s` adds the arguments as one
entry. `-w` writes the file anew. The file is always up to date, so `-a`, `-n` and `-r`
have nothing to do.

`import` adds the commands of a history file of zsh, with their times. `export` writes
the history in the format of bash.

## `jobs`

```
jobs [-lprs] [job ...]
```

Lists jobs. `-l` shows process IDs too, `-p` only them, `-r` the running jobs and `-s`
the stopped ones. `-n` changes nothing, and `-x` is not there.

## `kill`

```
kill [-s signal | -signal] pid | job ...
kill -l [signal ...]
```

Sends a signal, `TERM` by default, to processes or jobs. `-l` lists the signals, or
translates between their names and numbers.

## `let`

```
let expression ...
```

Evaluates arithmetic. The status is 1 if the last result is 0.

## `local`

```
local [option ...] [name[=value] ...]
```

Declares variables of the running function, with the options of `declare`. A variable that
an assignment in front of the call has made is one of the function already, and keeps its
value: `f() { local a; echo "$a"; }; a=1 f` prints `1`. `local -` restores the options of
`set` when the function returns.

## `mapfile`, `readarray`

```
mapfile [-t] [-d delim] [-n count] [-O origin] [-s count] [-u fd]
        [-C callback] [-c count] [array]
readarray [option ...] [array]
```

Reads lines into an array, by default `MAPFILE`. `-t` removes the delimiter, `-d` sets
it, `-n` is how many lines are read, `-O` the index of the first, `-s` how many are
skipped and `-u` the file descriptor. `-C` names a command that is run before every
5000th line is assigned, or with `-c` before every so many, with the index and the line
as arguments.

## `popd`

```
popd [-n] [+N | -N]
```

Removes an entry from the directory stack and changes to the one that is then on top.
With `-n` the directory stays.

## `printf`

```
printf [-v name] format [argument ...]
```

Prints the arguments as *format* says, which is used again while arguments are left.
Besides the formats of C there are `%b` for escapes, `%q` for quoting and `%(format)T`
for times. The width and the precision of a text are in bytes, and with `%ls` in
characters. `-v` puts the result into a variable or an element of an array.

## `pushd`

```
pushd [-n] [+N | -N | dir]
```

Puts a directory on the stack and changes to it, or turns the stack until entry *N* is
on top. Without arguments the two on top change places. With `-n` the directory stays.

## `pwd`

```
pwd [-LP]
```

Prints the working directory, with `-P` without symbolic links.

## `read`

```
read [-rs] [-a array] [-d delim] [-n count | -N count] [-p prompt] [-t timeout]
     [-u fd] [name ...]
```

Reads a line and splits it into the variables, or into an array with `-a`. Without names
it goes into `REPLY`. `-r` leaves backslashes alone, `-d` ends the line at another
character, `-n` after so many characters, `-N` after exactly so many whatever they are,
`-p` shows a prompt if the input is a terminal, and `-u` reads another file descriptor.
With `-s` a terminal does not show what is typed.

`-t` gives up after so many seconds, which may have a fraction. The status is then 142,
and the variables get what has come so far. With 0 it reads nothing and only tells by
its status whether there is something to read. The options `-e` and `-i` are taken and
change nothing.

Each *name* may be an element of an array, as in `read 'a[0]' 'h[key]'`. The subscript is
expanded and evaluated when the element gets its value. This also holds for the names
after `-v` of `printf` and `-p` of `wait`, but with
`shopt -s assoc_expand_once` the subscript is not expanded.

## `readonly`

```
readonly [-aAf] [name[=value] ...]
readonly -p
```

Makes variables, or with `-f` functions, read-only.

## `return`

```
return [n]
```

Ends a function or a file read by `source` with the status *n*.

## `set`

```
set [-abCefhkmnptuvxBEHPT] [-o option] [argument ...]
set -- argument ...
```

Sets options, and with `+` in place of the dash takes them back. What is left are the
new positional parameters. Without arguments it lists the variables. The options are in
[ponshoptions(1)](ponshoptions.md).

## `shift`

```
shift [n]
```

Removes the first *n* positional parameters, 1 by default.

## `shopt`

```
shopt [-pqsu] [-o] [option ...]
```

Turns options on with `-s` and off with `-u`, or shows them, with `-p` as commands. `-q`
prints nothing, and the status tells whether they are on. With `-o` the options are
those of `set -o`. See [ponshoptions(1)](ponshoptions.md).

## `suspend`

```
suspend [-f]
```

Stops the shell until it is continued. A login shell needs `-f`.

## `test`

```
test [expression]
```

Tests a condition. There are tests for files, such as `-e`, `-f`, `-d`, `-r`, `-w`, `-x`
and `-s`, for strings, `-n`, `-z`, `=` and `!=`, for numbers, `-eq`, `-ne`, `-lt`,
`-le`, `-gt` and `-ge`, and `-v` for whether a variable or an element of an array is
set. The key of an element of an associative array is expanded, as by `unset`.

## `times`

```
times
```

Prints the processor time used by the shell and by its children.

## `trap`

```
trap [action] signal ...
trap -p [signal ...]
trap -l
```

Runs *action* when a signal comes. An empty one ignores the signal, and a dash or none
restores what it did. Besides signals there are `EXIT`, `ERR`, `DEBUG` and `RETURN`.
The action for `EXIT` also runs when a signal without an action ends a script.
The action for `CHLD` runs once for each child that ends. For children that end while it runs,
it runs when the next one ends after it, or in the next `wait`.
An action that starts two or more programs runs about twice as often each time, and one that
always starts another in the background keeps `wait` from ending.
`-p` prints the traps and `-l` the signals.

## `true`

```
true
```

Does nothing, with the status 0.

## `type`

```
type [-aptP] name ...
```

Says what a name stands for. `-t` says it in one word, `-p` prints the path if the name
stands for a file, `-P` the path of the file of that name whatever else it stands for,
and `-a` shows everything of that name.

## `ulimit`

```
ulimit [-SHa] [-cdefilmnpqrstuvxR] [limit]
```

Shows or sets the limits of resources, the soft ones with `-S` and the hard ones with
`-H`. `-a` shows all, each with its letter.

## `umask`

```
umask [-pS] [mode]
```

Shows or sets the permissions that new files do not get, with `-S` in symbols.

## `unalias`

```
unalias [-a] name ...
```

Removes aliases, or with `-a` all of them.

## `unset`

```
unset [-f | -v | -n] name ...
```

Removes variables, or functions with `-f`. For a reference, what it refers to is
removed, or with `-n` the reference itself. An element of an array is `name[index]`.
`name[@]` and `name[*]` are all elements of an indexed array, which itself stays. In an
associative array they are the elements with these keys.

The key of an element of an associative array is expanded, so quote the whole operand:
`unset 'map[$key]'` removes the element with the key that `$key` stands for, whatever is
in it. With `shopt -s assoc_expand_once` the key is not expanded.

## `wait`

```
wait [-n] [-p name] [job | pid ...]
```

Waits for jobs to end and returns the status of the last one named. With `-n` it waits
for the next one that ends, whose process ID `-p` puts into a variable. `-f` changes
nothing.

# SEE ALSO

**bash**(1), [ponsh(1)](ponsh.md), [ponshline(1)](ponshline.md),
[ponshoptions(1)](ponshoptions.md), [ponshsyntax(1)](ponshsyntax.md)
