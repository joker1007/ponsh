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
