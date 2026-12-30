# What a builtin or a function writes for a command substitution is taken without a subshell,
# and gives what it gives with one

## dialect: bash

#### the builtins that tell where things are, in a command substitution
cd /usr/bin; x=$(pwd); echo "1 $x $?"; x=$(pwd -P); echo "2 $x"; x=$(pwd -L); echo "3 $x"
d=$(mktemp -d); ln -s "$d" "$d/link"; cd "$d/link"
[ "$(pwd)" = "$d/link" ] && [ "$(pwd -P)" = "$(realpath "$d")" ] && echo 4 ok
cd /; rm -rf "$d"
f() { :; }; alias al='echo aliased'; shopt -s expand_aliases
for name in f al cd if; do echo "5 $(command -v "$name") $(command -v -- $name) $(type -t $name)"; done
[ "$(command -v ls)" = "$(type -p ls)" ] && [ "$(type -P ls)" = "$(command -v -- ls)" ] && echo 6 ok
echo "7 $(command -V cd)"; echo "8 $(type cd if)"; echo "9 $(type -t ls cd nothing)"
echo "10 $(type f)"; echo "11 $(type -f cd)"; [ -n "$(type -a ls)" ] && echo 12 ok
echo "13 $(command -v cd nothing f)"; opts=(-t cd f); echo "14 $(type "${opts[@]}")"
v=-t; echo "15 $(type $v cd)"
## STDOUT:
1 /usr/bin 0
2 /usr/bin
3 /usr/bin
4 ok
5 f f function
5 alias al='echo aliased' alias al='echo aliased' alias
5 cd cd builtin
5 if if keyword
6 ok
7 cd is a shell builtin
8 cd is a shell builtin
if is a shell keyword
9 file
builtin
10 f is a function
f () 
{ 
    :
}
11 cd is a shell builtin
12 ok
13 cd
f
14 builtin
function
15 builtin
## END

#### the status and the errors of the builtins that tell where things are
x=$(command -v nothing); echo "1 [$x] $?"; x=$(command -v nothing) || echo 2 failed
x=$(type nothing 2>&1); echo "3 $? ${x##*: }"; x=$(command -V nothing 2>&1); echo "4 $? ${x##*: }"
{ x=$(type nothing); } 2>err; echo "5 [$x] $?"; [ -s err ] && echo 5 told; rm -f err
x=$(type -t nothing); echo "6 [$x] $?"; x=$(type cd nothing 2>/dev/null); echo "7 [$x] $?"
x=$(command -v); echo "8 [$x]"; x=$(type); echo "9 [$x] $?"
(set -e; x=$(command -v nothing); echo not here); echo "10 $?"
(set -e; f() { x=$(command -v nothing); echo here; }; f || :); echo "11 $?"
trap 'echo trapped' ERR; x=$(command -v nothing); trap - ERR
echo "$(command -v nothing)"; echo "12 $?"; false; x=$(pwd); echo "13 $?"
type() { echo mine; }; echo "14 $(type cd)"; unset -f type
enable -n type; x=$(type cd >/dev/null 2>&1; echo off); enable type; echo "15 $x"
alias pwd='echo aliased'; shopt -s expand_aliases
eval 'echo "16 $(pwd)"'; unalias pwd
true | false; x=$(command -v cd); echo "17 ${PIPESTATUS[*]}"
## STDOUT:
1 [] 1
2 failed
3 1 not found
4 1 not found
5 [] 1
5 told
6 [] 1
7 [cd is a shell builtin] 1
8 []
9 [] 0
10 1
here
11 0
trapped

12 0
13 0
14 mine
15 off
16 aliased
17 0
## END

#### what a substitution looks up is not remembered by the shell
hash -r; x=$(command -v ls); hash -t ls >/dev/null 2>&1 && echo "command -v remembers"
x=$(command -V ls); hash -t ls >/dev/null 2>&1 && echo "command -V remembers"
x=$(type ls); hash -t ls >/dev/null 2>&1 && echo "type remembers"
x=$(type -t ls); hash -t ls >/dev/null 2>&1 && echo "type -t remembers"
x=$(type -p ls); hash -t ls >/dev/null 2>&1 && echo "type -p remembers"
x=$(type -P ls); hash -t ls >/dev/null 2>&1 && echo "type -P remembers"
x=$(type -a ls); hash -t ls >/dev/null 2>&1 && echo "type -a remembers"
n=ls; x=$(command -v "$n" cat "${n}"); hash -t ls cat >/dev/null 2>&1 || echo 1 forgotten
hash ls; x=$(command -v ls); [ "$(hash -t ls)" = "$x" ] && echo 2 kept
d=$(mktemp -d); printf '#!/bin/sh\n' >"$d/ls"; chmod +x "$d/ls"
old=$PATH; PATH=$d:$PATH; [ "$(command -v ls)" = "$d/ls" ] && echo 3 found
PATH=$old; [ "$(command -v ls)" = "$x" ] && echo 4 found; rm -rf "$d"
x=$(command -v "${unset:=ls}"); echo "5 [$unset]"; x=$(pwd $((n = 5))); echo "6 $n"
## STDOUT:
1 forgotten
2 kept
3 found
4 found
5 []
6 ls
## END

#### a trap for the end of children runs after a substitution that is one builtin
trap 'echo ended' CHLD
x=$(command -v cd); :; echo "1 $x"; x=$(type -t cd); :; echo "2 $x"; x=$(pwd); :; echo 3
x=$(echo a); :; echo "4 $x"; x=$(printf '%s' a); :; echo "5 $x"
f() { echo "$1"; }; x=$(f a); :; echo "6 $x"
trap '' CHLD; x=$(pwd); :; echo 7; trap - CHLD; x=$(pwd); :; echo 8
trap 'echo ended' USR1; x=$(pwd); :; echo 9
## STDOUT:
ended
1 cd
ended
2 builtin
ended
3
ended
4 a
ended
5 a
ended
6 a
7
8
9
## END

#### a function that writes for a command substitution, with others in it
one() { echo "one $1"; }
two() { local v; v=$(one "$1"); echo "two $v"; one "$v"; printf '%s;' "$(echo in)" "$(printf p)"; echo; }
three() { local v; echo before; v=$(two x; echo sub); echo "$v"; v=$(echo a | cat); echo "$v"; echo after; }
echo "$(two a)"; echo "--"; echo "$(three)"; echo "--"
four() { echo "[$(cd /; pwd)][$(basename /a/b)]$( (one s) )"; one t; }
x=$(four); echo "$x"
five() { local v; read -r v; echo "<$v>"; echo "$(cat)"; echo end; }
x=$(printf 'l1\nl2\nl3\n' | five); echo "$x"; x=$(five <<< here); echo "$x"
six() { echo before; echo "${1?nothing given}"; echo not here; }
x=$(six 2>/dev/null); echo "[$x]"
{ x=$(six); echo "[$x]"; } 2>/dev/null
seven() { echo first; return 3; echo last; }; x=$(seven); echo "$x $?"
eight() { echo a; one b >&2; echo c; }; { x=$(eight); } 2>/dev/null; echo "$x"
nine() { local i; for i in 1 2 3; do [ $i = 2 ] && continue; one $i; done; }; x=$(nine); echo "$x"
{ ten() { printf 'a\0b\n\n\n'; }; x=$(ten); } 2>/dev/null; echo "${#x}"
## STDOUT:
two one a
one one a
in;p;
--
before
two one x
one one x
in;p;
sub
a
after
--
[/][b]one s
one t
<l1>
l2
l3
end
<here>

end
[before]
[before]
first 3
a
c
one 1
one 3
2
## END

#### what a function in a command substitution learns about standard output
a() { [ -t 1 ] && echo terminal || echo no terminal; }; echo "1 $(a)"
b() { [ -p /dev/stdout ] && echo pipe || echo no pipe; }; echo "2 $(b)"
c() { [[ -f /dev/fd/1 ]] && echo file || echo no file; }; echo "3 $(c)" >out; cat out; rm out
d() { test -p /proc/self/fd/1 && echo pipe; }; echo "4 $(d)"
e() { [[ -p "/dev/stdout" || -t 1 ]] && echo either; }; echo "5 $(e)"
f() { local fd=1 op=-t; [ "$op" "$fd" ] && echo terminal || echo no terminal; }; echo "6 $(f)"
g() { [ "$1" = /dev/stdout ] && echo same; [[ $1 == /dev/* ]] && echo device; }; echo "7 $(g /dev/stdout)"
h() { b; }; echo "8 $(h)"; x=$(b | cat); echo "9 $x"
## STDOUT:
1 no terminal
2 pipe
3 no file
4 pipe
5 either
6 no terminal
7 same
device
8 pipe
9 pipe
## END