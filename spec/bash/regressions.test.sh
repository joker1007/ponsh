# Bugs that a review or daily use found, each pinned by the script that showed it.

## dialect: bash

#### a writer dies of SIGPIPE when its reader is gone
yes | head -1; echo ${PIPESTATUS[0]}
## STDOUT:
y
141
## END

#### a subshell writing to a closed pipe is killed
(sleep 0.1; echo x; echo after >&2) | true; echo "st=$?"
## STDOUT:
st=0
## END

#### printf takes huge widths and precisions
printf '%.70000d' 1 | wc -c; printf '%.70000f' 1 | wc -c; printf '%70000s|' x | wc -c; printf '%05.3d|%.0d|%.2x\n' 7 0 255
## STDOUT:
70000
70002
70001
  007||ff
## END

#### the top index of an array can be the largest integer
a[9223372036854775807]=x; echo "${a[-1]}"; echo ${#a[@]}
## STDOUT:
x
1
## END

#### redirections are undone when a later one fails to expand
nosuchcmd >out.txt <$((1/0))
echo visible; cat out.txt 2>/dev/null | wc -c
## STDOUT:
visible
0
## END

#### process substitutions in loop redirections are closed
for i in 1 2 3 4 5 6 7 8 9 10; do while read l; do :; done < <(echo hi); done; for f in /proc/$BASHPID/fd/*; do n=$((n+1)); done; [ $n -lt 8 ] && echo few
## STDOUT:
few
## END

#### process substitution keeps clear of the low descriptors
cat <(echo a) 3</dev/null; cat <(echo b) <(echo c); diff <(echo x) <(echo x) && echo same
## STDOUT:
a
b
c
same
## END

#### background commands leave no zombies
true & true & sleep 0.3; ps --ppid $$ -o stat= | grep -c Z
## STDOUT:
0
## END
## status: 1

#### process substitutions leave no zombies
cat <(echo x) >/dev/null; cat <(echo x) >/dev/null; sleep 0.2; ps --ppid $$ -o stat= | grep -c Z
## STDOUT:
0
## END
## status: 1

#### wait returns the status of a command that already ended
true & p=$!; sleep 0.2; wait $p; echo $?; (exit 7) & p=$!; sleep 0.2; wait $p; echo $?; wait; echo $?
## STDOUT:
0
7
0
## END

#### the ERR trap does not fire inside a function
trap 'echo err' ERR; f() { false; }; f; echo end
## STDOUT:
err
end
## END

#### the ERR trap fires where the function call fails
trap 'echo err' ERR; f() { false; true; }; f; echo end; false; echo last
## STDOUT:
end
err
last
## END

#### -v on an array asks for element zero
declare -A m=([k]=1); [[ -v m ]] && echo set; a=([1]=x); [[ -v a ]] && echo aset; b=(y); [[ -v b ]] && echo bset; echo done
## STDOUT:
bset
done
## END

#### a NUL ends an ANSI-C quoted string
echo $'a\0b' | od -c | head -1
## STDOUT:
0000000   a  \n
## END

#### replacing in a long string is not quadratic
x=$(printf '%030000d' 0); y=${x//1/2}; echo ${#y}; z=${x//0/ab}; echo ${#z}; echo ${x/#000/X} | cut -c1-5; p='0*'; echo "[${x/$p/}]"
## STDOUT:
30000
60000
X0000
[]
## END

#### replacement forms on simple patterns
x=aXbXc; echo ${x/X/-} ${x//X/-} ${x/#a/A} ${x/%c/C} ${x/*X/<} ${x/X*/>} ${x//X*/>} ${x//*X/<} ${x/b/} ${x//[XY]/_}
## STDOUT:
a-bXc a-b-c AXbXc aXbXC <c a> a> <c aXXc a_b_c
## END

#### the status of a subshell that wrote output
(printf '%s' x >/dev/null; exit 3); echo $?; echo hi | (cat; exit 4); echo $?
## STDOUT:
3
hi
4
## END

#### writing to a closed descriptor fails
exec 3>&1; { echo to-three >&3; } 2>/dev/null; exec 3>&-; { echo closed >&3; } 2>/dev/null; echo "st=$?"
## STDOUT:
to-three
st=1
## END

#### the first stage of a pipeline is killed when the last has read enough
seq 1 100000 | head -3; echo "${PIPESTATUS[*]}" | tr ' ' '\n' | tail -1
## STDOUT:
1
2
3
0
## END

#### getopts sets the OPTARG that a calling function made its own
parse() { getopts ':a:' opt -a value; }
caller() { local OPTARG=before; parse; echo "caller sees $OPTARG"; }
caller
echo "outside: ${OPTARG-unset}"
## STDOUT:
caller sees value
outside: unset
## END

#### getopts unsets OPTARG when the options have ended
OPTARG=before
getopts a opt
echo "none: ${OPTARG-unset}"
OPTARG=before
getopts a opt -- word
echo "dashes: ${OPTARG-unset}"
## STDOUT:
none: unset
dashes: unset
## END

#### BASHOPTS lists the options of shopt that are on
shopt -s nullglob
case ":$BASHOPTS:" in *:nullglob:*) echo on ;; *) echo off ;; esac
shopt -u nullglob
case ":$BASHOPTS:" in *:nullglob:*) echo on ;; *) echo off ;; esac
## STDOUT:
on
off
## END

#### the commands of for, case and select see the status from before
(exit 3); for i in 1 2; do echo "for $?"; (exit "$i"); done; echo "$?"
(exit 3); for ((i = 0; i < 1; i++)); do echo "arithmetic for $?"; done
(exit 3); case x in x) echo "case $?" ;; esac
(exit 3); case $? in 3) echo "word $?" ;; esac
(exit 3); case $(exit 4) in *) echo "substitution $?" ;; esac
(exit 3); for i in a $(exit 4); do echo "words $?"; done
(exit 3); select x in a; do echo "select $?"; break; done <<< 1 2> /dev/null
## STDOUT:
for 3
for 1
2
arithmetic for 3
case 3
word 3
substitution 4
words 4
select 3
## END

#### for, case and select that run nothing succeed
(exit 3); for i in; do :; done; echo "$?"
(exit 3); for ((i = 0; i < 0; i++)); do :; done; echo "$?"
(exit 3); select x in; do :; done; echo "$?"
(exit 3); case x in y) ;; esac; echo "$?"
(exit 3); case x in x) ;; esac; echo "$?"
case x in x) false ;;& y) ;; esac; echo "$?"
case x in x) false ;;& *) ;; esac; echo "$?"
## STDOUT:
0
0
0
0
0
1
0
## END

#### an error ends the line of eval, dot or a trap and not what is around it
exec 2> /dev/null
eval 'echo $((1/0)); echo unreached'; echo "eval $?"
printf 'echo $((1/0)); echo unreached\necho "next $?"\n' > file
. ./file; echo "dot $?"
f() { eval 'echo $((1/0))'; echo "function $?"; }; f
trap 'echo $((1/0)); echo unreached' USR1; kill -USR1 $$; echo "trap $?"
readonly r=1; eval 'r=2; echo unreached'; echo "readonly $?"
for i in 1 2; do eval 'echo $((1/0))'; echo "loop $i"; done
eval 'echo $((1/0))' || echo or
eval 'eval "echo \$((1/0)); echo unreached"; echo inner'; echo "outer $?"
## STDOUT:
eval 1
next 1
dot 0
function 1
trap 0
readonly 1
loop 1
loop 2
or
inner
outer 0
## END

#### an error in eval ends a subshell, and in an alias the line
exec 2> /dev/null
( eval 'echo $((1/0)); echo unreached'; echo unreached ); echo "subshell $?"
x=$(eval 'echo $((1/0))'; echo unreached); echo "[$x]"
shopt -s expand_aliases
alias fails='echo $((1/0))'
fails || echo unreached
echo "alias $?"
( set -e; eval 'echo $((1/0))'; echo unreached ); echo "errexit $?"
eval 'echo ${unset?message}'; echo unreached
## STDOUT:
subshell 1
[]
alias 1
errexit 1
## END
## status: 127

#### the parameters that a sourced file sets outlive it
echo 'set -- z y' > sets; echo 'shift; echo "in $*"' > shifts
echo 'f() { set -- q; }; f' > function; echo '. ./sets; echo "between $*"' > nested
echo '. ./sets p; echo "between $*"' > nested-args
set -- 1 2 3; . ./sets p q; echo "$*"
set -- 1 2 3; . ./shifts p q; echo "$*"
set -- 1 2 3; . ./function p q; echo "$*"
set -- 1 2 3; . ./nested p q; echo "$*"
set -- 1 2 3; . ./nested-args p q; echo "$*"
g() { . ./sets p q; echo "in a function $*"; }; g a b; echo "$*"
## STDOUT:
z y
in q
1 2 3
1 2 3
between z y
z y
between z y
1 2 3
in a function a b
1 2 3
## END

#### the trap for RETURN sees the status from before the return
trap 'echo "trap $?"' RETURN
: > file; (exit 3); . ./file; echo "$?"
echo '(exit 4)' > file; . ./file; echo "$?"
echo '(exit 5); return 7' > file; . ./file; echo "$?"
echo '(exit 5); return' > file; . ./file; echo "$?"
trap - RETURN
f() { trap 'echo "trap $?"' RETURN; (exit 5); return 7; }; f; echo "$?"
echo : > file
( trap 'exit 4' RETURN; . ./file; echo unreached ); echo "$?"
## STDOUT:
trap 3
0
trap 4
4
trap 5
7
trap 5
5
trap 5
7
4
## END

#### the letter of histexpand is among the options
set -H; echo "$-"; set +H; echo "$-"
## STDOUT:
hBHc
hBc
## END

#### only what a sourced file itself sets outlives it
echo : > noop; echo 'set -- in' > sets
t() { printf '%s\n' "$1" > file; }
t 'set -- m; . ./noop'; set -- 1 2; . ./file p; echo "$*"
t 'set -- m; . ./noop q'; set -- 1 2; . ./file p; echo "$*"
t 'set -- m; . ./sets q; echo "between $*"'; set -- 1 2; . ./file p; echo "$*"
t 'g() { . ./noop; }; set -- m; g'; set -- 1 2; . ./file p; echo "$*"
t '. ./noop; set -- m'; set -- 1 2; . ./file p; echo "$*"
## STDOUT:
1 2
1 2
between in
1 2
1 2
m
## END

#### exec that fails ends a shell that nobody types to
"$BASH" -c 'exec nosuch; echo unreached' 2>/dev/null; echo $?
"$BASH" -c 'command exec ./nosuch || echo unreached' 2>/dev/null; echo $?
"$BASH" -c 'trap "echo bye" EXIT; exec nosuch; echo unreached' 2>/dev/null; echo $?
## STDOUT:
127
127
bye
127
## END

#### exec that fails leaves an interactive shell and one with execfail as they were
try='export V=1; exec nosuch; echo $?; exec -c ./nosuch; echo $?; env | grep ^V=
exec nosuch 3>out; { echo x >&3; } 2>/dev/null || echo closed
f() { exec nosuch; echo "in $?"; }; f; exec nosuch || echo or
(exec nosuch; echo unreached); echo "sub $?"; echo "[$(exec nosuch; echo unreached)]"'
"$BASH" --norc -ic "$try" 2>/dev/null; "$BASH" -c "shopt -s execfail; $try" 2>/dev/null
## STDOUT:
127
127
V=1
closed
in 127
or
sub 127
[]
127
127
V=1
closed
in 127
or
sub 127
[]
## END

#### an interpreter that is missing is not a missing program
printf '#!/nonexistent\n' > script; chmod +x script
./script 2>/dev/null; echo $?; (exec ./script) 2>/dev/null; echo $?
## STDOUT:
126
126
## END

#### the redirections of exec stay when all of them could be made
exec 3>one 4>/nonexistent/x; { echo a >&3; } 2>/dev/null || echo closed
command exec 3>two; echo b >&3; cat two
f() { exec 3>three; }; f; echo c >&3; cat three
exec 3>&-; { echo d >&3; } 2>/dev/null || echo closed
## STDOUT:
closed
b
c
closed
## END

#### exec reads its options one by one
(exec -azed sh -c 'echo $0'); (exec -la zed sh -c 'echo $0'); (exec -c -- /bin/sh -c 'echo "[$HOME]"')
exec -z 2>/dev/null; echo $?; exec -a 2>/dev/null; echo $?
## STDOUT:
zed
-zed
[]
2
2
## END

#### redirections that stay need no spare descriptor
(ulimit -n 12; exec 3>a 4>b 5>c; echo $?; exec 3>d 4>e 5>f; echo $?; echo q >&5; cat f)
(exec 3>g; ulimit -n 10; exec 3>&-; echo $?)
## STDOUT:
0
0
q
0
## END

#### closing the descriptor that a variable names is undone
exec 5>out; v=5; true {v}>&-; echo a >&5; echo $?; cat out
shopt -s execfail; exec nosuch {v}>&- 2>/dev/null; echo b >&5; echo $?; exec {v}>&-; { echo c >&5; } 2>/dev/null || echo closed
## STDOUT:
0
a
0
closed
## END

#### a pipe to a coprocess stays the shell's own after a redirection is undone
shopt -s execfail; coproc cat; fd=${COPROC[1]}
eval "exec nosuch $fd>&-" 2>/dev/null
sh -c "[ -e /proc/self/fd/$fd ]" || echo private
echo hi >&$fd; read -r line <&${COPROC[0]}; echo "$line"
## STDOUT:
private
hi
## END

#### a program whose loader is missing is not found
sed 's,ld-linux,ld-nosuch,' "$(command -v true)" > prog; chmod +x prog
grep -q ld-nosuch prog || { echo 127; exit; }
./prog 2>/dev/null; echo $?
## STDOUT:
127
## END

#### the options of set are taken from the command line
"$BASH" -ec 'case $- in *e*) echo e ;; esac; false; echo unreached'; echo $?
"$BASH" -c -e 'false; echo unreached' name; echo $?
"$BASH" -eu -o pipefail -c 'true | false | true; echo unreached'; echo $?
"$BASH" -eo pipefail -c 'shopt -qo errexit pipefail && echo both'
"$BASH" -e +e -c 'false; echo "reached $0 $1"' a b
"$BASH" -xc 'echo traced' 2>&1
"$BASH" -vc 'echo shown' 2>&1
"$BASH" -nc 'echo unreached'; echo $?
"$BASH" -c -- 'echo "$0"' name
"$BASH" -O extglob -c 'shopt extglob' | tr -d ' \t'
"$BASH" +O sourcepath -c 'shopt -q sourcepath'; echo $?
"$BASH" -Z -c 'echo unreached' 2>/dev/null; echo $?
"$BASH" -o nosuch -c 'echo unreached' 2>/dev/null; echo $?
"$BASH" -O nosuch -c 'echo unreached' 2>/dev/null; echo $?
## STDOUT:
e
1
1
1
both
reached a b
+ echo traced
traced
echo shown
shown
0
name
extglobon
1
2
2
2
## END

#### a script and the standard input are run with options
printf 'echo "$*"; false; echo after\n' > s
"$BASH" -e s a b; echo $?
"$BASH" -e -- s a; echo $?
"$BASH" -n s; echo $?
"$BASH" -s a b < s; echo $?
"$BASH" -es a < s; echo $?
"$BASH" - s a; echo $?
## STDOUT:
a b
1
a
1
0
a b
after
0
a
1
a
after
0
## END

#### a failure in a group or a loop counts once
trap 'echo "ERR $?"' ERR
{ false; }; { { (exit 3); }; } > /dev/null; if true; then (exit 4); fi
for i in 1 2; do (exit "$i"); done; case a in a) [[ a = b ]] ;; esac
{ false && true; }; for i in 1; do false && true; done; { ! true; }
f() { return 5; }; { f; }; eval '{ (exit 6); }'
{ :; } < nosuch 2>/dev/null; true | { (exit 7); }; echo end
## STDOUT:
ERR 1
ERR 4
ERR 1
ERR 2
ERR 1
ERR 5
ERR 6
ERR 6
ERR 1
ERR 7
end
## END

#### under set -e a tested failure at the end of a group does not end the shell
set -e
{ false && true; }; echo group
if true; then false && true; fi; echo if
for i in 1; do [[ $i = 2 ]] && true; done; echo for
case a in a) false && true ;; esac; echo case
while :; do false && break; break; done; echo while
{ ! true; }; echo not
(f() { false && true; }; f; echo unreached) || echo no
(set -e; { :; } < nosuch; echo unreached) 2>/dev/null &
wait "$!" || echo "redirection $?"
(false && true); echo unreached
## STDOUT:
group
if
for
case
while
not
unreached
redirection 1
## END
## status: 1

#### functions and subshells take over the ERR trap under set -E
case $- in *E*) echo early ;; esac
set -E; [[ -o errtrace ]] && case $- in *E*) echo on ;; esac
trap 'echo "ERR $?"' ERR
f() { (exit 3); true; }; f; g() { f; return 4; }; g
(false; true); x=$(false; echo a); echo "$x"; { false; true; } | cat
false & wait "$!"
h() { trap 'echo inner' ERR; false; true; }; h; false
k() { set +E; false; f; true; }; k
i() { trap - ERR; }; set -E; i; false; echo end
## STDOUT:
on
ERR 3
ERR 3
ERR 4
ERR 1
ERR 1
a
ERR 1
ERR 1
inner
inner
inner
end
## END

#### without set -E a function hides the ERR trap of its caller
trap 'echo "ERR $?"' ERR
f() { trap -p ERR; false; return 3; }; f
g() { trap 'echo inner' ERR; false; h; true; }; h() { false; true; }; g; false
i() { trap - ERR; }; i; false; (false; true); echo end
## STDOUT:
ERR 3
inner
inner
inner
end
## END

#### functions and subshells take over the DEBUG and RETURN traps under set -T
set -T
f() { echo a; }
trap 'echo "D $BASH_COMMAND"' DEBUG
f; (echo b)
trap - DEBUG; trap 'echo "R $?"' RETURN
f; g() { f; return 3; }; g; set +T; f; case $- in *T*) echo still ;; esac
## STDOUT:
D f
D f
D echo a
a
D echo b
b
D trap - DEBUG
a
R 0
a
R 0
R 0
a
## END

#### the DEBUG trap is not for the commands of a file unless under set -T
echo 'echo in' > src
trap 'echo "D $BASH_COMMAND"' DEBUG; . ./src; set -T; . ./src
## STDOUT:
D . ./src
in
D set -T
D . ./src
D echo in
in
## END

#### the commands of an alias fail once
shopt -s expand_aliases; alias no='false' maybe='false && true'
trap 'echo ERR' ERR
no
maybe; set -e
maybe; echo end
## STDOUT:
ERR
end
## END

#### what is around $* and $@ in a word goes with the first and the last field
p() { printf '<%s>' "$@"; echo; }
set -- a b c; p x$*y; p x$@y; p $*$@; p x"$1"$*"$2"y; arr=(1 2 3); p x${arr[*]}y; p x${arr[@]:1}y
set -- a; p x$*y; set --; p x$*y; p $*
set -- '' b ''; p x$*y; p $*; IFS=:; p x$*y; p $*; IFS=; p x$*y; p $*
IFS=' :'; set -- 'a:' ':b'; p $*; p $@z
for i in x$*y; do p "$i"; done; list=(x$*y); echo "${#list[@]}"
## STDOUT:
<xa><b><cy>
<xa><b><cy>
<a><b><ca><b><c>
<xaa><b><cby>
<x1><2><3y>
<x2><3y>
<xay>
<xy>
<>
<x><b><y>
<b>
<x><b><y>
<><b>
<x><b><y>
<b>
<a><><b>
<a><><bz>
<xa>
<>
<by>
3
## END

#### an error in an expression makes the command fail and no more
{ ((1/0)) || echo "arith $?"; let 1/0 || echo "let $?"; } 2>/dev/null
{ let x=1 1/0 y=2; echo "$? x$x y$y"; ((1+)); echo $?; x="1 2"; ((x)); echo $?; } 2>/dev/null
for i in 1 2; do ((i/0)); echo "in $i"; done 2>/dev/null
f() { let 1/0; echo "f $?"; }; f 2>/dev/null
readonly r=1; { ((r=2)); echo "readonly $?"; } 2>/dev/null
[[ 1/0 -eq 1 ]] 2>/dev/null; echo "cond $?"; [[ ! 1/0 -eq 1 ]] 2>/dev/null; echo "not $?"
[[ 1/0 -eq 1 || a = a ]] 2>/dev/null && echo or
if ((1/0)); then echo then; else echo else; fi 2>/dev/null
## STDOUT:
arith 1
let 1
1 x1 y
1
1
in 1
in 2
f 1
readonly 1
cond 1
not 0
or
else
## END

#### an error in the head of an arithmetic for ends the loop
set -e; trap 'echo ERR' ERR
for ((1/0;;)); do echo body; done 2>/dev/null; echo "init $?"
for ((;1/0;)); do echo body; done 2>/dev/null; echo "condition $?"
for ((i = 0; i < 2; 1/0)); do echo body; done 2>/dev/null; echo "update $?"
## STDOUT:
init 1
condition 1
body
update 1
## END

#### an error in a value is still one of the line
{ echo $((1/0)) || echo unreached; } 2>/dev/null
echo "$?"; { x=$((1/0)) || echo unreached; } 2>/dev/null
echo "$?"
## STDOUT:
1
1
## END

#### a variable without a value in an expression ends the shell under set -u
for c in '((nope))' 'let nope' '[[ nope -eq 1 ]]' 'echo $((nope))' 'for ((nope;;)); do :; done'; do
  (set -u; eval "$c" || echo or; echo unreached) 2>/dev/null; echo $?
done
"$BASH" -uc '((nope)); echo unreached' 2>/dev/null; echo $?
(set -u; ((nope = 1)); echo "set $nope")
## STDOUT:
1
1
1
1
1
127
set 1
## END

#### declare -g leaves the local variable of the same name alone
x=0; f() { local x=1; declare -g x=2; echo "f $x"; g; }
g() { local x=3; declare -g y=$x x+=5; typeset -g z=1; echo "g $x"; }; f; echo "$x $y $z"
f() { local a; declare -ga a=(1 2); declare -gA m=([k]=v); declare -gi n=2+3; echo "[$a]"; }; f
echo "${a[*]} ${m[k]} $n"
f() { local v=1; declare -gx v=2; echo "$v"; }; f; echo "$v"; env | grep ^v=
f() { local v=1; declare -g +x v; }; f; env | grep ^v= || echo "not exported"
f() { local IFS=:; declare -g IFS=,; set -- a b; echo "$*"; }; f; set -- a b; echo "$*"
f() { local u; declare -g u; }; f; declare -p u
## STDOUT:
f 1
g 3
25 3 1
[]
1 2 v 5
1
2
v=2
not exported
a:b
a,b
declare -- u
## END

#### declare -g passes over a readonly local variable
f() { local -r x=1; declare -g x=2; echo "$x"; }; f; echo "$x"
## STDOUT:
1
2
## END

#### FUNCNAME and BASH_SOURCE show the files that are read with .
echo 'echo "$1: ${FUNCNAME[*]} | ${BASH_SOURCE[*]##*/} | $FUNCNAME"' > show
echo '. ./show in-lib; lf() { . ./show in-lf; }; lf' > lib
echo '. ./show top; . ./lib; f() { . ./lib; }; f; lf; echo "[$FUNCNAME]"' > main.sh
"$BASH" main.sh
"$BASH" -c 'f() { . ./show command; echo "${FUNCNAME[*]}|${BASH_SOURCE[*]}|${#BASH_LINENO[@]}"; }; f' name
echo 'inner() { echo "${BASH_SOURCE[0]}"; }' > deff
echo 'load() { . ./deff; }; load; inner' > main.sh; "$BASH" main.sh
## STDOUT:
top:  | show main.sh | 
in-lib:  | show lib main.sh | 
in-lf: source lf source main | show lib lib main.sh | source
in-lib: source source f main | show lib main.sh main.sh | source
in-lf: source lf source f main | show lib lib main.sh main.sh | source
in-lf: source lf main | show lib main.sh | source
[]
command: source f | show name | source
f|name|1
./deff
## END

#### the subscript of an assignment reaches to the bracket that closes it
a[1&&1]=x; a[2|0]+=y; a[ 5 > 4 ? 3 : 0 ]=z b[1||0]=w; echo "${!a[*]} ${a[*]} ${!b[*]}"
a=([1&&0]=p [4&4]=q); echo "${!a[*]}"; i=1; a[i&&i]=r true; if a[1|2]=s; then echo "${a[3]}"; fi
a[1
+1]=t; echo "${a[2]}"; (a[1|2]=u; echo "${a[3]}")
declare -A m; m[a&&b]=1 m[c;d]=2; m[(]=3; echo "${m[a&&b]} ${m[c;d]} ${m["("]}"
echo a[1&&echo b]
## STDOUT:
1 2 3 x y z 1
0 4
s
t
u
1 2 3
a[1
b]
## END

#### a command that starts like an element of an array is one word
"$BASH" -c 'a[1 && 2]x y || echo $?; a[1 | cat]; echo $?; [a && echo b]' 2>/dev/null
"$BASH" -c 'echo start
a[1 && echo no' 2>/dev/null; echo $?
a=([1 2] b [ c ]); echo "${#a[@]} ${a[2]}"
## STDOUT:
127
127
start
2
3 [ c ]
## END

#### a trap for ERR that a command sets is not for that command
main() { trap 'echo in' ERR; false; }; (main; echo $?)
f() { trap 'echo in' ERR; return 3; }; (f; echo $?)
(eval 'trap "echo in" ERR; false'; echo $?)
trap 'echo out' ERR; (main; echo $?); main; echo $?
## STDOUT:
in
1
3
in
1
in
1
in
in
1
## END

#### under set -E a subshell in the background judges its status once
set -E; trap 'echo E' ERR; (exit 3) & wait $! || echo $?
(exit 4) < /dev/null & wait $! || echo $?
## STDOUT:
3
4
## END

#### BASH_COMMAND in a trap for RETURN is the last command
f() {
  trap 'echo "R $BASH_COMMAND ${FUNCNAME[*]}"' RETURN
  echo a
}
f; trap - RETURN
echo 'echo in-file' > file; set -T; trap 'echo "R $BASH_COMMAND"' RETURN; . ./file
## STDOUT:
a
R echo a f
in-file
R . ./file
## END

#### the expressions of declare -g see the local variables
sum() { local total=10; declare -gi total=total+1; }; sum; echo "$total"
f() { local n=3; declare -ga n=([n]=x); }; n=7; f; declare -p n
f() { local a=3; declare -g "b[a]=9"; }; f; declare -p b
f() { local k=3; declare -gA k=([k]=9); }; f; echo "${!k[*]}"
## STDOUT:
11
declare -a n=([3]="x")
declare -a b=([3]="9")
k
## END

#### +c takes a command string as -c does
"$BASH" +c 'echo "$1"' name word; "$BASH" +ec 'false; echo on'
## STDOUT:
word
on
## END
