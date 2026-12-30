# What happens when a standard stream is closed or cannot be read.

#### commands of a pipeline get their pipes though a standard stream is closed
(exec <&-; echo a | { read -r x; echo "$x"; })
(exec >&-; echo b | cat >&2) 2>&1
(exec <&- >&-; echo c | { read -r x; echo "$x" >&2; }) 2>&1
(shopt -s lastpipe; exec <&-; echo d | read -r x; echo "$x")
## STDOUT:
a
b
c
d
## END

#### substitutions work though the standard streams are closed
(
    exec <&- >&-
    x=$(echo a); echo "$x" >&2
    x=$(/bin/echo b); echo "$x" >&2
    read -r x <<<c; echo "$x" >&2
    cat <(echo d) >&2
) 2>&1
## STDOUT:
a
b
c
d
## END

#### a coprocess gets its pipes though the standard input is closed
exec <&-
coproc { read -r x; echo "$x$x"; }
echo a >&"${COPROC[1]}"
read -r y <&"${COPROC[0]}"
echo "$y"
## STDOUT:
aa
## END

#### read and mapfile say that there is nothing to read from
told() { "$@" 2>&1 >/dev/null | { read -r line && echo told; }; }
f() { read -r x </; }; f 2>/dev/null; echo $?; told f
f() { read -r x; }; f <&- 2>/dev/null; echo $?; told f <&-
f() { read -r -u 7 x; }; f 2>/dev/null; echo $?; told f
f() { mapfile -u 7 x; }; f 2>/dev/null; echo $?; told f
## STDOUT:
1
told
1
told
1
told
1
told
## END
