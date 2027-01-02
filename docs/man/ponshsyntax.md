---
title: PONSHSYNTAX
section: 1
date: 2026-12-29
footer: ponsh
header: ponsh manual
---

# NAME

ponshsyntax - the language of ponsh

# DESCRIPTION

The language is that of bash, which has that of the POSIX shell in it. This page is an
overview of what there is, with what goes beyond POSIX; the manual of bash describes the
details.

# COMMANDS

A simple command is a list of words, with assignments in front and redirections
anywhere. A pipeline joins commands by `|`, or by `|&` to pass the standard error too.
`!` in front turns its status around, and `time` measures it. Both can stand without a
command. Lists join pipelines by `;`, `&`, `&&` and `||`.

- `( list )`: Runs in a subshell.
- `{ list; }`: Groups commands in the shell itself.
- `if list; then list; elif list; then list; else list; fi`: Runs what follows the first
  condition that succeeds.
- `case word in pattern) list ;; esac`: Runs the list of the first pattern that matches.
  `;&` in place of `;;` goes on with the next list, and `;;&` with the next pattern that
  matches.
- `for name in words; do list; done`: Runs once for each word.
- `for ((init; test; step)); do list; done`: Counts, with arithmetic.
- `while list; do list; done`: Runs as long as the condition succeeds, or with `until`
  as long as it fails.
- `select name in words; do list; done`: Shows a menu and runs for each choice.
- `[[ expression ]]`: Tests a condition without splitting words. `==` and `!=` match a
  pattern, `=~` a regular expression, whose groups go to `BASH_REMATCH`. `&&`, `||`, `!`
  and parentheses combine tests.
- `(( expression ))`: Evaluates arithmetic. The status is 1 if the result is 0.
- `name() { list; }`: Defines a function. `function name` does so too.
- `coproc NAME { list; }`: Runs in the background, with its input and output in the
  array *NAME*.

# QUOTING

- `'text'`: Everything is literal.
- `"text"`: Only parameters, commands and arithmetic are expanded, and a word stays one
  word.
- `$'text'`: Escapes with a backslash are read as in C.
- `\`: Makes the next character literal, or joins two lines.

# EXPANSION

Words are expanded in this order: braces, tildes, then parameters, commands and
arithmetic, then splitting into words, then file names.

- `{a,b}`, `{1..9..2}`: A word for each part, or for each number or letter of a range.
- `~`, `~user`: A home directory. In the value of an assignment, and in an argument that
  looks like an assignment, also after each colon: `PATH=~/bin:~/lib`. Under `set -o posix`
  such an argument is like any other.
- `$(list)`: What a command prints. `$(<file)` is the text of a file.
- `$((expression))`: The result of arithmetic.
- `<(list)`, `>(list)`: The name of a file that is the output, or the input, of a
  command.

## Parameters

- `${name}`: The value. An element of an array is `${name[index]}`, and all of them are
  `${name[@]}`.
- `${name:-word}`: The value, or *word* if it is not set or empty. `:=` assigns *word*
  too, `:?` makes it an error, and `:+` is *word* if there is a value. Without the colon
  an empty value counts as one.
- `${#name}`: The length, or the number of elements.
- `${name:offset:length}`: A part of the value, or of the elements.
- `${name#pattern}`, `${name%pattern}`: The value without the shortest match at its
  start or its end, and with the sign doubled without the longest.
- `${name/pattern/text}`: The value with the first match replaced, or with `//` all.
  `/#` and `/%` match only at the start and the end. In *text*, `&` is what matched.
- `${name^}`, `${name,}`: The first letter in upper or lower case, or all of them with
  the sign doubled.
- `${!name}`: The value of the variable that *name* names. `${!prefix*}` is the names
  that start so, and `${!name[@]}` the indices of an array.
- `${name@Q}`: The value changed as the letter says: `Q` quotes it, `E` reads escapes,
  `P` expands it as a prompt, `A` is a declaration, `a` the attributes, `U`, `u` and `L`
  change its case, and `K` and `k` list an array.

The substitutions `${ list; }` and `${| list; }` of bash 5.3 are not there.

# PATTERNS

Patterns match file names, and are used by `case`, `[[` and parameters.

- `*`: Any text.
- `?`: One character.
- `[...]`: One of these characters, of a range, or of a class such as `[:alpha:]`. `!`
  or `^` in front turns it around.
- `**`: With `shopt -s globstar`, directories at any depth.

With `shopt -s extglob` there are lists of patterns, separated by `|`:

- `?(list)`: None or one of them.
- `*(list)`: Any number of them.
- `+(list)`: One or more of them.
- `@(list)`: One of them.
- `!(list)`: Anything but them.

The qualifiers of zsh, such as `*(.)`, are not there.

# REDIRECTION

A number, or a name in braces that is given a free one, in front says which file
descriptor is meant.

- `< file`, `> file`, `>> file`: Reads, writes, or appends to a file. `>|` overwrites in
  spite of `noclobber`, and `<>` opens for both.
- `&> file`, `&>> file`: Writes or appends the standard output and the standard error.
- `<& n`, `>& n`: Copies a file descriptor. `n-` moves it, and `-` closes it.
- `<< word`: The lines up to *word* are the input. They are not expanded if *word* is
  quoted, and `<<-` removes tabs in front.
- `<<< word`: The word is the input.

The files of bash for connections, `/dev/tcp` and `/dev/udp`, are not there.

# ARITHMETIC

Numbers are integers of 64 bits, also written as `0x1f`, `017` or `2#101`. The operators
are those of C, with `**` for powers. Names of variables need no dollar sign.

# ALIASES, HISTORY AND COMMENTS

In an interactive shell, and in a script with `shopt -s expand_aliases`, the name of a
command that is an alias is replaced by the text of the alias. This happens when the line
is read, not when it runs. So an alias can be used from the line after the one that defines
it, and a function keeps what its aliases stood for when it was defined. The commands in
`$(...)`, `<(...)` and `>(...)` are read again when they run, with the aliases of that time.
Where `name` is an alias, `name() { ...; }` is an error, because the name is replaced there
too; write `function name { ...; }` instead. The text can be any part of a command, such as `{` or `cat >`. If it ends in a blank, the
word behind it is looked up too. A name with a quote or a backslash in it is no alias.

In an interactive shell, `!!`, `!n`, `!text` and `^old^new` stand for earlier commands.
`#` at the start of a word begins a comment.

# COMING FROM ZSH

A variable without quotes is split into words, arrays start at 0 and an array without an
index is its first element. `ponsh --lint` points out much of what a script needs
changed. Global aliases are `abbr -g`, and hooks, widgets and options have the names of
zsh. See [ponshbuiltins(1)](ponshbuiltins.md).

# SEE ALSO

**bash**(1), [ponsh(1)](ponsh.md), [ponshbuiltins(1)](ponshbuiltins.md),
[ponshline(1)](ponshline.md), [ponshoptions(1)](ponshoptions.md)
