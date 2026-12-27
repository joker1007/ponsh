# What bash has beyond the everyday: the rest of its builtins, variables and commands

## dialect: bash

#### bash-rest 1
echo "${BASH_VERSINFO[0]}" "${#BASH_VERSINFO[@]}"
[[ -n $BASH_VERSION && -n $BASH ]] && echo set
(echo "$BASH_SUBSHELL"; (echo "$BASH_SUBSHELL"))
echo "$BASH_SUBSHELL"
## STDOUT:
5 6
set
1
2
0
## END

#### bash-rest 2
f() {
  echo "${FUNCNAME[0]} ${FUNCNAME[1]} ${BASH_LINENO[0]}"
  caller 0 | cut -d" " -f1,2
}
g() {
  f
}
g
caller 5
echo "none=$?"
## STDOUT:
f g 6
6 g
none=1
## END

#### bash-rest 3
f() { trap "echo returned" RETURN; echo body; }
f
echo after
trap -p RETURN
## STDOUT:
body
returned
after
trap -- 'echo returned' RETURN
## END

#### bash-rest 4
trap "echo dbg" DEBUG
:
trap - DEBUG
echo end
## STDOUT:
dbg
dbg
end
## END

#### bash-rest 5
trap "echo exit" EXIT
trap "echo err" ERR
(trap -p | sort)
trap -p EXIT
## STDOUT:
trap -- 'echo err' ERR
trap -- 'echo exit' EXIT
trap -- 'echo exit' EXIT
exit
## END

#### bash-rest 6
ulimit -c 0
ulimit -c
ulimit -S -n 256
ulimit -n
ulimit -Sn
ulimit -p
ulimit -z 2>/dev/null
echo "st=$?"
ulimit -n abc 2>/dev/null
echo "st=$?"
## STDOUT:
0
256
256
8
st=2
st=1
## END

#### bash-rest 7
(ulimit -n 64; ulimit -n; ulimit -Hn; ulimit -n 128 2>/dev/null; echo "raise=$?")
ulimit -a | grep -c .
## STDOUT:
64
64
raise=1
17
## END

#### bash-rest 8
printf "%(%Y-%m-%d %H:%M:%S)T\n" 0
printf "%(%s)T|%10(%Y)T|%-6(%y)T|\n" 1234567 0 0
printf "%(%F)T %s\n" 0 x
[[ $(printf "%(%Y)T") -ge 2024 ]] && echo now
[[ $(printf "%(%Y)T" -2) -ge 2024 ]] && echo started
## STDOUT:
1970-01-01 00:00:00
1234567|      1970|70    |
1970-01-01 x
now
started
## END

#### bash-rest 9
type -a echo | head -1
type -at echo | head -2
type -a nosuchcmd 2>/dev/null
echo "st=$?"
type -t ulimit caller enable
## STDOUT:
echo is a shell builtin
builtin
file
st=1
builtin
builtin
builtin
## END

#### bash-rest 10
umask 027
umask -p
umask -S
umask -p -S
## STDOUT:
umask 0027
u=rwx,g=rx,o=
umask -S u=rwx,g=rx,o=
## END

#### bash-rest 11
cd /tmp
pushd /usr >/dev/null
pushd /etc >/dev/null
dirs
dirs -v
dirs -p
dirs -c
dirs -v | wc -l
dirs -x 2>/dev/null
echo "st=$?"
## STDOUT:
/etc /usr /tmp
 0  /etc
 1  /usr
 2  /tmp
/etc
/usr
/tmp
1
st=2
## END

#### bash-rest 12
f() { echo "in f: $1"; }
export -f f
bash -c "f a"
declare -F f
export -fn f
bash -c "f b" 2>/dev/null
echo "st=$?"
declare -F nosuch
echo "st=$?"
## STDOUT:
in f: a
f
st=127
st=1
## END

#### bash-rest 13
g() { for i in 1 2; do echo $i; done | cat; case $1 in a|b) echo ab;; *) echo other;; esac; }
declare -fx g
bash -c "g a; declare -F g"
unset -f g
bash -c "g a" 2>/dev/null
echo "st=$?"
## STDOUT:
1
2
ab
g
st=127
## END

#### bash-rest 14
f() { echo one; }
readonly -f f
unset -f f 2>/dev/null
echo "st=$?"
f() { echo two; } 2>/dev/null
f
## STDOUT:
st=1
one
## END

#### bash-rest 15
f() { local -; set -f; set -u; echo "in:$-" | tr -d himBHsc; }
f
echo "out:$-" | tr -d himBHsc
## STDOUT:
n:fu
out:
## END

#### bash-rest 16
enable -n echo
type -t echo
enable echo
type -t echo
enable nosuch 2>/dev/null
echo "st=$?"
enable -n test
enable -n | head -1
enable test
## STDOUT:
file
builtin
st=1
enable -n test
## END

#### bash-rest 17
a=(1 "two three" 4)
echo "${a[@]@A}"
s="x y"
echo "${s@A}"
declare -i n=5
echo "${n@A}"
echo "${a[@]@Q}"
echo "${a[*]@K}"
echo "${s@a}|${a@a}|${n@a}"
## STDOUT:
declare -a a=([0]="1" [1]="two three" [2]="4")
s='x y'
declare -i n='5'
'1' 'two three' '4'
0 "1" 1 "two three" 2 "4"
|a|i
## END

#### bash-rest 18
select x in a b c; do echo "got [$x] $REPLY"; [[ $REPLY == 3 ]] && break; done 2>&1 <<EOF
9

3
EOF
echo "st=$?"
## STDOUT:
1) a
2) b
3) c
#? got [] 9
#? 1) a
2) b
3) c
#? got [c] 3
st=0
## END

#### bash-rest 19
PS3="pick> "
select x in "one two" three; do echo "$x"; done 2>&1 < /dev/null
echo "st=$?"
f() { select y; do echo "y=$y"; break; done; }
f p q <<< 1 2>/dev/null
## STDOUT:
1) one two
2) three
pick> 
st=1
y=p
## END

#### bash-rest 20
COLUMNS=30
select x in one two three four five six seven eight nine ten eleven; do :; done </dev/null 2>&1 | cat -A
## STDOUT:
1) one^I     7) seven$
2) two^I     8) eight$
3) three     9) nine$
4) four^I    10) ten$
5) five^I    11) eleven$
6) six$
#? $
## END

#### bash-rest 21
coproc cat
echo hello >&"${COPROC[1]}"
read -r line <&"${COPROC[0]}"
echo "$line"
exec {COPROC[1]}>&-
wait "$COPROC_PID"
echo "st=$?"
## STDOUT:
hello
st=0
## END

#### bash-rest 22
coproc UP { tr a-z A-Z; }
echo abc >&"${UP[1]}"
eval "exec ${UP[1]}>&-"
cat <&"${UP[0]}"
wait $UP_PID
echo "${UP[0]:-unset}"
## STDOUT:
ABC
unset
## END

#### bash-rest 23
TIMEFORMAT="r=%R u=%U s=%S l=%lR %%"
{ time true; } 2>&1 | sed "s/[0-9]/N/g"
TIMEFORMAT="%3R|%0R|%1lU"
{ time true; } 2>&1 | sed "s/[0-9]/N/g"
TIMEFORMAT=
{ time true; } 2>&1 | wc -c
## STDOUT:
r=N.NNN u=N.NNN s=N.NNN l=NmN.NNNs %
N.NNN|N|NmN.Ns
0
## END

#### bash-rest 24
shopt -s lastpipe
set +m
echo a b | read x y
echo "$x-$y"
printf "1\n2\n" | while read n; do t=$n; done
echo "t=$t"
true | false
echo "st=$? ${PIPESTATUS[*]}"
shopt -u lastpipe
echo c | read z
echo "z=$z"
## STDOUT:
a-b
t=2
st=1 0 1
z=
## END

#### bash-rest 25
exec {fd}>/dev/null
echo ok >&$fd
exec {fd}>&-
declare -a arr
exec {arr[2]}</dev/null
[[ ${arr[2]} -ge 10 ]] && echo arr
exec {arr[2]}<&-
echo {a}b
## STDOUT:
arr
{a}b
## END

#### bash-rest 26
for ((i=0;i<2;i++)) { echo $i
}
## STDOUT:
0
1
## END

#### bash-rest 27
declare -A m=([k]=v)
echo "${m['k']}" "${m["k"]}"
## STDOUT:
v v
## END

#### bash-rest 28
exec -c env | wc -l
## STDOUT:
0
## END

#### bash-rest 29
(exec -l sh -c "echo \$0")
## STDOUT:
-sh
## END

#### bash-rest 30
(exec -a custom sh -c "echo \$0")
## STDOUT:
custom
## END

#### bash-rest 31
cd /
pushd /tmp >/dev/null
pushd /usr
pushd
pushd -0
pushd +9 2>/dev/null
echo "st=$?"
popd -0
popd
popd 2>/dev/null
echo "st=$?"
popd +3 2>/dev/null
echo "st=$?"
## STDOUT:
/usr /tmp /
/tmp /usr /
/ /tmp /usr
st=1
/ /tmp
/tmp
st=1
st=1
## END

#### bash-rest 32
cd /tmp
dirs
pushd -n /usr
pushd -n /etc
dirs
popd -n
dirs
popd -n +1 2>/dev/null
dirs
## STDOUT:
/tmp
/tmp /usr
/tmp /etc /usr
/tmp /etc /usr
/tmp /usr
/tmp /usr
/tmp
/tmp
## END

#### bash-rest 33
hash -r
hash -p /bin/true mytrue
hash -t mytrue
mytrue
echo "st=$?"
hash -t ls cat | cut -f1
hash -d mytrue
hash -t nosuch 2>/dev/null
echo "st=$?"
hash -d nosuch 2>/dev/null
echo "st=$?"
## STDOUT:
/bin/true
st=0
st=1
st=1
## END

#### bash-rest 34
hash -r
ls >/dev/null
cat </dev/null
hash -t ls cat
hash -t ls
## STDOUT:
ls	/usr/bin/ls
cat	/usr/bin/cat
/usr/bin/ls
## END

#### bash-rest 35
X=1 exec -c -a renamed sh -c "echo \$0
env | grep -c X="
## STDOUT:
renamed
0
## END
## status: 1

#### bash-rest 36
[[ -n $HOSTNAME ]] && echo host
## STDOUT:
host
## END

#### bash-rest 37
coproc A { cat; }
coproc B { cat; } 2>/dev/null
exec {A[1]}>&-
read -t 2 -u ${A[0]} x
echo "eof=$?"
## STDOUT:
eof=1
## END

#### bash-rest 38
coproc cat
fd=${COPROC[1]}
pid=$COPROC_PID
eval "exec $fd>&-"
eval "exec $fd>out.txt"
wait $pid
echo hi >&$fd
cat out.txt
## STDOUT:
hi
## END

#### bash-rest 39
declare -A a
k="'x'"
a[$k]=1
a[x]=2
echo "${a[$k]}" "${a['x']}"
## STDOUT:
1 2
## END

#### bash-rest 40
TIMEFORMAT='時間 %% done %'
time true

#### bash-rest 41
trap 'echo "dbg:$BASH_COMMAND"' DEBUG
f() {
  echo inf
}
f
echo out
## STDOUT:
dbg:f
inf
dbg:echo out
out
## END
