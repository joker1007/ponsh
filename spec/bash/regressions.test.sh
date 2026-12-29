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
