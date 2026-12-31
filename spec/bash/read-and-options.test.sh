## dialect: bash

# What read, mapfile, type and unset do with their options, and set -n.

#### read -n and -N count characters
LC_ALL=C.UTF-8
read -n 1 x <<< あい; echo "$x"
read -N 2 x <<< あいう; echo "$x"
{ read -n 1 x; read -r y; } <<< あいう; echo "$x $y"
printf 'ab\ncd' | { read -N 4 x; echo "$x"; }
read -n 2 x <<< 'a\bc'; echo "$x"
## STDOUT:
あ
あい
あ いう
ab
c
ab
## END

#### read -n takes a broken character as one
LC_ALL=C.UTF-8
printf 'a\xff\xe3\x81bc' | { read -n 3 x; printf %s "$x" | od -An -tx1; }
## STDOUT:
 61 ff e3 81 62
## END

#### read -t gives up and keeps what has come
{ printf 'ab cd'; sleep 1; } | { read -t 0.2 a b; echo "$? [$a][$b]"; }
{ printf 'ab cd'; sleep 1; } | { read -t 0.2 -a a; echo "$? ${#a[@]}"; }
{ printf 'abc'; sleep 1; } | { read -t 0.2 -N 5 a; echo "$? [$a]"; }
sleep 1 | { read -t .2; echo "$? [$REPLY]"; }
read -t 5 a <<< in-time; echo "$? $a"
## STDOUT:
142 [ab][cd]
142 2
142 [abc]
142 []
0 in-time
## END

#### read -t 0 tells whether there is input and takes none
x=old
echo a | { sleep 0.1; read -t 0 x; echo "$? [$x]"; read -r y; echo "$y"; }
sleep 1 | { read -t 0; echo $?; }
read -t 0 < /dev/null; echo $?
## STDOUT:
0 [old]
a
1
0
## END

#### read refuses a time that is none
for time in -1 abc 1.5x; do read -t "$time" x <<< a 2> /dev/null; echo $?; done
## STDOUT:
1
1
1
## END

#### mapfile -C calls back before a line is assigned
f() { echo "$1:$2:${#a[@]}"; }
mapfile -t -s 1 -n 3 -O 3 -C f -c 1 a < <(seq 9); declare -p a
mapfile -t -C 'echo cb' -c 2 a < <(seq 5)
mapfile -t -d , -C echo -c 1 a <<< 'p,q  r,$HOME'
## STDOUT:
3:2:0
4:3:1
5:4:2
declare -a a=([3]="2" [4]="3" [5]="4")
cb 1 2
cb 3 4
0 p
1 q  r
2 $HOME

## END

#### mapfile goes on whatever its callback returns, and takes no quantum of 0
g() { return 3; }
mapfile -C g -c 1 a <<< x; echo "$? ${#a[@]}"
mapfile -C g -c 0 a <<< x 2> /dev/null; echo $?
mapfile -C g a <<< x; echo $?
## STDOUT:
0 1
1
0
## END

#### mapfile -O keeps the elements that are there
a=(1 2 3); mapfile -t -O 0 a <<< x; echo "${a[*]}"
a=(1 2 3); mapfile -t a <<< x; echo "${a[*]}"
## STDOUT:
x 2 3
x
## END

#### mapfile with a callback or a count leaves the rest of its input
printf '%s\n' a b c d | { mapfile -t -C 'read -r z; echo "z=$z"' -c 1 x; declare -p x; }
seq 4 | { mapfile -t -n 2 x; read -r y; echo "${x[*]} $y"; }
seq 4 > f; { mapfile -t -s 1 -n 1 x; read -r y; echo "${x[*]} $y"; } < f
mapfile -O 0 z < /dev/null; declare -p z
declare -n r=t; mapfile -t r <<< a; declare -p t
## STDOUT:
z=b 0 a
z=d 1 c
declare -a x=([0]="a" [1]="c")
1 2 3
2 3
declare -a z=()
declare -a t=([0]="a")
## END

#### read -N does not split, and -t 0 needs a descriptor
read -N 4 x y <<< 'a b c'; echo "[$x][$y]"
read -N 4 -a a <<< 'a b c'; echo "${#a[@]}"
read -t 0 -u 99 2> /dev/null; echo $?
## STDOUT:
[a b ][]
1
1
## END

#### type -P finds the file of a name that is something else too
PATH=$PWD; for name in echo own if; do printf '#!/bin/sh\n' > $name; done
/bin/chmod +x echo own if
own() { :; }
for name in echo own if; do path=$(type -P $name); [ "$path" = "$PWD/$name" ]; echo $?; done
type -p echo own; echo "p $?"
type -P cd; echo "P $?"
type -aP cd; echo "aP $?"
path=$(type -tP echo); [ "$path" = "$PWD/echo" ]; echo $?
## STDOUT:
0
0
0
p 0
P 1
aP 1
0
## END

#### unset follows a reference
x=1; declare -n r=x; unset r; echo "[${x-unset}]"; declare -p r
a=(1 2 3); declare -n q=a; unset 'q[1]'; declare -p a; unset q; echo "${#a[@]}"
h=(a b c); declare -n el='h[1]'; unset el; declare -p h
one=1; declare -n two=one; declare -n three=two; unset three; echo "[${one-unset}]"
f() { local -n l=$1; unset l; }; g=5; f g; echo "[${g-unset}]"
b=(1 2 3); declare -n rb=b; declare -n rc='rb[1]'; unset rc; declare -p b
## STDOUT:
[unset]
declare -n r="x"
declare -a a=([0]="1" [2]="3")
0
declare -a h=([0]="a" [2]="c")
[unset]
[unset]
declare -a b=([0]="1" [2]="3")
## END

#### unset -n removes a reference and nothing else
x=1; declare -n r=x; unset -n r x; echo "$x"; declare -p r 2> /dev/null; echo $?
f() { :; }; declare -n r=f; unset r; type -t f
readonly z=1; declare -n r=z; unset r 2> /dev/null; echo $?
## STDOUT:
1
1
function
1
## END

#### unset takes its letters together, and not both kinds
unset -f -v x 2> /dev/null; echo $?
unset -fv x 2> /dev/null; echo $?
unset -x 2> /dev/null; echo $?
x=1; declare -n r=x; unset -vn r; echo "$x"
## STDOUT:
1
1
2
1
## END

#### set -n runs nothing more
echo a; set -n; echo b
echo c
set +n
echo d
## stdout: a

#### set -n reaches out of functions, loops and eval, not out of subshells
(set -n; echo sub); echo "x=$(set -n; echo x)"
f() { local -; set -n; echo f; }; f
echo restored
trap 'echo trap' EXIT
for i in 1 2; do echo $i; eval 'set -o noexec; echo e' && echo and; done; echo loop
echo after
## STDOUT:
x=
restored
1
## END

#### set -n leaves the status of set
false; set -n; false
false
## status: 0

#### printf %q quotes a tilde and a comma where they act
printf '%q\n' '~' 'a~' 'a:~/b' 'a=~' 'a,b' '#a' 'a#b'
v='/a:~/b'; eval "P=$(printf %q "$v")"; [[ $P == "$v" ]] && echo same
## STDOUT:
\~
a~
a:\~/b
a=\~
a\,b
\#a
a#b
same
## END

#### quoted text names the control characters that have a letter
x=$'\a\b\v\f\e\001'; printf '%q\n' "$x"; echo "${x@Q}"
## STDOUT:
$'\a\b\v\f\E\001'
$'\a\b\v\f\E\001'
## END

#### set -o posix turns on aliases, and set +o posix turns them off
q() { shopt -q expand_aliases; echo $?; }; q; set -o posix; q; shopt -u expand_aliases; set -o posix; q
set +o posix; q; shopt -s expand_aliases; set -o posix; set +o posix; q; shopt -so posix; q; shopt -uo posix; q
"$BASH" --posix -c 'shopt -q expand_aliases; echo $?'; "$BASH" -o posix -c 'shopt -q expand_aliases; echo $?'
## STDOUT:
1
0
1
1
1
0
1
0
0
## END
