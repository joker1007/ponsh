# What the shell does without a subshell or a copy of itself gives what bash gives with one

## dialect: bash

#### fast-paths 1
x=$(echo a); echo "[$x] $?"
x=$(printf '%s-%s\n' a b); echo "[$x]"
x=$(printf 'a\n\n\n'); echo "[$x]"
x=$(echo -n "a b"   c); echo "[$x]"
## STDOUT:
[a] 0
[a-b]
[a]
[a b c]
## END

#### fast-paths 2
x=$(printf -v y hi); echo "[$x][$y]"
f='-v'; x=$(printf $f z hi); echo "[$x][$z]"
x=$(printf "-v" w hi); echo "[$x][$w]"
## STDOUT:
[][]
[][]
[][]
## END

#### fast-paths 3
echo() { builtin echo "fn:$*"; }
x=$(echo a); builtin echo "[$x]"
unset -f echo
enable -n echo; x=$(echo a 2>/dev/null); enable echo; printf '[%s]\n' "$x"
## STDOUT:
[fn:a]
[a]
## END

#### fast-paths 4
i=1; x=$(echo $((i++))); echo "[$x] $i"
x=$(echo ${y:=set}); echo "[$x] [$y]"
x=$(echo ${y:-def} ${i:+alt}); echo "[$x] [$y]"
## STDOUT:
[1] 1
[set] []
[def alt] []
## END

#### fast-paths 5
set -- a b c; x=$(echo "$@" $# ${2}); echo "[$x]"
a=(1 2 3); x=$(echo "${a[@]}" ${a[1]} ${#a[@]}); echo "[$x]"
p=/a/b/c.txt; x=$(echo ${p##*/} ${p%.*} ${p//\//_} ${p^^}); echo "[$x]"
## STDOUT:
[a b c 3 b]
[1 2 3 2 3]
[c.txt /a/b/c _a_b_c.txt /A/B/C.TXT]
## END

#### fast-paths 6
x=$(echo $(echo inner) `echo bq`); echo "[$x]"
false; x=$(echo $?); echo "[$x] $?"
x=$(printf '%d\n' abc 2>/dev/null); echo "[$x] $?"
echo "$(echo "$(printf '%s' "deep")")"
## STDOUT:
[inner bq]
[1] 0
[0] 1
deep
## END

#### fast-paths 7
x=$(echo $BASHPID); [ "$x" != "$$" ] && echo differs
x=$(echo $BASH_SUBSHELL); echo "[$x]"
x=$(echo ${nope?msg} 2>/dev/null); echo "[$x] $? alive"
## STDOUT:
differs
[1]
[] 1 alive
## END

#### fast-paths 8
set -u; x=$(echo $nope 2>/dev/null); echo "[$x] $? alive"
## STDOUT:
[] 1 alive
## END

#### fast-paths 9
set -e; x=$(printf '%d' zz 2>/dev/null); echo not-reached
## status: 1

#### fast-paths 10
x=$(printf '%s\0%s' a b 2>/dev/null); echo "[$x]"
for i in 1 2 3; do s=$s$(printf '%02d,' $i); done; echo $s
x=$(echo a) y=$(printf b); echo "$x$y $?"
## STDOUT:
[ab]
01,02,03,
ab 0
## END

#### fast-paths 11
x=$(/bin/echo ext); echo "[$x] $?"
x=$(/bin/false); echo "$?"
x=$(trap 'echo t' EXIT; /bin/echo run); echo "[$x]"
x=$(FOO=1 /bin/sh -c 'echo $FOO'); echo "[$x]"
## STDOUT:
[ext] 0
1
[run
t]
[1]
## END

#### fast-paths 12
i=0; FOO=$((i++)) /bin/true; echo $i
BAR=${z:=zz} /bin/true; echo $z
/bin/true > "f$((n++))"; echo "[$n]"; ls
## STDOUT:
1
zz
[]
f0
## END

#### fast-paths 13
mkdir d; printf '#!/bin/sh\necho hi\n' > d/foo; chmod +x d/foo
PATH=$PWD/d foo; foo 2>/dev/null; echo $?
## STDOUT:
hi
127
## END

#### fast-paths 14
FOO=bar; FOO=baz /bin/sh -c 'echo $FOO'; echo "[$FOO]"
readonly R=1; R=2 /bin/sh -c 'echo "[$R]"' 2>/dev/null; echo $?
## STDOUT:
baz
[bar]
[]
0
## END

#### fast-paths 15
/bin/echo out > o.txt 2> e.txt; cat o.txt; /bin/sh -c 'echo err >&2' 2> e.txt; cat e.txt
/bin/cat <<EOF
heredoc $((1+2)) $(echo sub)
EOF
i=0; /bin/cat <<EOF
side $((i++))
EOF
echo $i
## STDOUT:
out
err
heredoc 3 sub
side 0
0
## END

#### fast-paths 16
/bin/echo x > /nonexistent/dir/file 2>/dev/null; echo $?
v='a b'; /bin/echo x > $v 2>/dev/null; echo $?
/bin/sh -c 'echo to3 >&3' 3>&1; /bin/sh -c 'echo closed >&3' 3>&- 2>/dev/null || echo failed
## STDOUT:
1
1
to3
failed
## END

#### fast-paths 17
printf 'echo no-interpreter-line $1\n' > s; chmod +x s; ./s arg; echo $?
touch noexec; ./noexec 2>/dev/null; echo $?
mkdir dd; ./dd 2>/dev/null; echo $?
/nonexistent/prog 2>/dev/null; echo $?
## STDOUT:
no-interpreter-line arg
0
126
126
127
## END

#### fast-paths 18
/bin/echo x {fd}> named; echo "${fd:+set}"; cat named
trap '' INT; /bin/sh -c 'kill -INT $$; echo survived'
## STDOUT:
x

survived
## END

#### fast-paths 19
show() { /bin/sh -c 'echo "A=[${A-unset}]"'; }
export A=1; show; A=2; show; unset A; show; A=3; show; export A; show
declare +x A; show; export A=5; export -n A; show
## STDOUT:
A=[1]
A=[2]
A=[unset]
A=[unset]
A=[3]
A=[unset]
A=[unset]
## END

#### fast-paths 20
show() { /bin/sh -c 'echo "A=[${A-unset}]"'; }
show; set -a; A=auto; show; set +a; export A=g
f() { local A=loc; show; A=loc2; show; }; f; show
A=t show; show; A=t2 /bin/sh -c 'echo $A'; show
## STDOUT:
A=[unset]
A=[auto]
A=[loc]
A=[loc2]
A=[g]
A=[t]
A=[g]
t2
A=[g]
## END

#### fast-paths 21
show() { /bin/sh -c 'echo "A=[${A-unset}]"'; }
export A=1; declare -n R=A; R=viaref; show; A+=2; show; read A <<< fromread; show
printf -v A '%s' pv; show; for A in l1 l2; do show; done; : $((A=7)); show; (A=sub; show); show
## STDOUT:
A=[viaref]
A=[viaref2]
A=[fromread]
A=[pv]
A=[l1]
A=[l2]
A=[7]
A=[sub]
A=[7]
## END

#### fast-paths 22
export LC_ALL=POSIX; f() { local LC_ALL=C; /bin/sh -c 'echo $LC_ALL'; }; f; /bin/sh -c 'echo $LC_ALL'
a=(x y); export a; /bin/sh -c 'echo "[${a-unset}]"'
cd /; cd /tmp; /bin/sh -c 'echo $OLDPWD'
## STDOUT:
C
POSIX
[unset]
/
## END

#### fast-paths 23
g() { echo fn; }; export -f g; bash -c g; export A=1; /bin/sh -c 'echo $A'
export -n -f g; bash -c 'g 2>/dev/null; echo $?'; A=2; /bin/sh -c 'echo $A'
## STDOUT:
fn
1
127
2
## END

#### fast-paths 24
unset x; y=$(printf {-v,x} hi); echo "y=[$y] x=[${x-unset}]"
## STDOUT:
y=[] x=[unset]
## END

#### fast-paths 25
HOME=-v; unset x; y=$(printf ~ x hi); echo "y=[$y] x=[${x-unset}]"
## STDOUT:
y=[] x=[unset]
## END

#### fast-paths 26
mkdir g; cd g; touch -- -v x zz; unset x; y=$(printf *); echo "y=[$y] x=[${x-unset}]"
## STDOUT:
y=[] x=[unset]
## END

#### fast-paths 27
shopt -s extglob
mkdir g; cd g; touch -- -v x zz; unset x; y=$(printf +(-v) x hi); echo "y=[$y] x=[${x-unset}]"
## STDOUT:
y=[] x=[unset]
## END

#### fast-paths 28
/bin/echo a >/dev/null 3>f3; if (: >&3) 2>/dev/null; then echo fd3-open; else echo fd3-closed; fi
echo a 3>f4; if (: >&3) 2>/dev/null; then echo fd3-open; else echo fd3-closed; fi
f() { :; }; f 3>f5; if (: >&3) 2>/dev/null; then echo fd3-open; else echo fd3-closed; fi
## STDOUT:
fd3-closed
a
fd3-closed
fd3-closed
## END

#### fast-paths 29
FOO=1 BAR=$((1/0)) /bin/true 2>/dev/null
echo "s=$? FOO=${FOO-unset}"
/usr/bin/env | grep -c '^FOO='
## STDOUT:
s=1 FOO=unset
0
## END
## status: 1

#### fast-paths 30
echo "$(echo "$(echo $BASH_SUBSHELL)")"
echo "$(echo $BASH_SUBSHELL $(echo $BASH_SUBSHELL))" $BASH_SUBSHELL
## STDOUT:
2
1 2 0
## END

#### fast-paths 31
y=$(echo "$BASH_COMMAND"); echo "$y" | cut -c1-6
## STDOUT:
echo "
## END

#### fast-paths 32
x=$(printf "%s\n" a); echo "[$x]"; x=$(printf '%s' b); echo "[$x]"; f=%s; x=$(printf $f c); echo "[$x]"; x=$(printf a/*); echo "[$x]"
## STDOUT:
[a]
[b]
[c]
[a/*]
## END

#### fast-paths 33
exec 3>&-; { echo in; } 3>g1 >&3; cat g1; if (: >&3) 2>/dev/null; then echo open; else echo closed; fi
exec 4>g2; echo x 4>g3; echo still >&4; cat g2 g3
## STDOUT:
in
closed
x
still
## END

#### fast-paths 34
printf 'one\ntwo words\nthree\\\ncont\nlast' >r1
{ read a; read b c; cat; } <r1; echo; echo "[$a][$b][$c]"
while read -r line; do echo "<$line>"; done <r1; echo "end:$line"
{ read -n 2 x; read -N 3 y; read z; } <r1; echo "[$x][$y][$z]"
exec 5<r1; read -u 5 p; head -c 3 <&5; echo; read q <&5; exec 5<&-; echo "[$p][$q]"
{ read -d o x; (read y; echo "sub:$y"); read z; } <r1; echo "[$x][$z]"
## STDOUT:
three\
cont
last
[one][two][words]
<one>
<two words>
<three\>
<cont>
end:last
[on][e
t][wo words]
two
[one][words]
sub:ne
[][two words]
## END

#### fast-paths 35
i=0; while [ $i -lt 3000 ]; do echo "line $i"; i=$((i+1)); done >r2
n=0; while read -r a b; do n=$((n+b)); done <r2; echo $n
{ read x; read y; } <r2; echo "$x/$y"
exec 6<>r2; read -u 6 first; printf X >&6; exec 6<&-; head -c 14 r2
## STDOUT:
4498500
line 0/line 1
line 0
Xine 1
## END

#### fast-paths 36
x=$(ls /nonexistent-ponsh 2>/dev/null); echo "[$x] $?"
x=$(/bin/echo out; ); echo "[$x] $?"
x=$(/bin/sh -c 'echo err >&2; echo out; exit 3' 2>&1); echo "[$x] $?"
x=$(no-such-program-ponsh 2>/dev/null); echo "[$x] $?"
x=$(cat <no-such-file 2>/dev/null); echo "[$x] $?"
x=$(seq 1 100000); echo "${#x} $?"
echo in | { x=$(cat); echo "[$x]"; }
f() { echo fn; }; x=$(f); echo "[$x]"; cat() { echo mine; }; x=$(cat /dev/null); echo "[$x]"; unset -f cat
x=$(command cat /dev/null); echo "[$x] $?"
a=1; x=$(/bin/echo "$a" ${a:-no} ${b:-yes} *nomatch*); echo "[$x]"
x=$(/bin/echo $((a += 1))); echo "[$x] $a"
x=$(/bin/sh -c 'echo $PPID'); [ "$x" = "$$" ] && echo parent
x=$(printf '%s\n' one two | sort -r | head -n 1); echo "[$x]"
## STDOUT:
[] 2
[out] 0
[err
out] 3
[] 127
[] 1
588894 0
[in]
[fn]
[mine]
[] 0
[1 1 yes *nomatch*]
[2] 1
parent
[two]
## END

#### fast-paths 37
printf 'b\na\n' | sort | tr a-z A-Z; echo "${PIPESTATUS[*]}"
false | true | sh -c 'exit 3'; echo "$? ${PIPESTATUS[*]}"
sh -c 'exit 2' | cat; echo "$? ${PIPESTATUS[*]}"
no-such-program-ponsh 2>/dev/null | cat; echo "${PIPESTATUS[*]}"
cat <no-such-file 2>/dev/null | wc -l | tr -d ' '; echo "${PIPESTATUS[*]}"
sh -c 'echo out; echo err >&2' |& sort; echo "${PIPESTATUS[*]}"
sh -c 'echo out; echo err >&2' 2>/dev/null | cat
echo data | cat | { read x; echo "[$x]"; }
n=0; /bin/echo $((n += 1)) | cat; echo "n=$n"
set -o pipefail; sh -c 'exit 4' | cat; echo "$?"; set +o pipefail
seq 1 100000 | wc -l | tr -d ' '
/bin/echo a >p1 | cat; cat p1
! /bin/true | /bin/false; echo "$?"
## STDOUT:
A
B
0 0 0
3 1 0 3
0 2 0
127 0
0
1 0 0
err
out
0 0
out
[data]
1
n=0
4
100000
a
0
## END

#### fast-paths 38
echo hello | /bin/echo got $(cat)
false; /bin/echo $(true) | /bin/echo $?
(exit 3); /bin/true $(true) | /bin/true | /bin/echo $?
f() { :; }; x=$(f $(echo l >>log1)); wc -l <log1 | tr -d ' '
x=$(no-such-program-ponsh $(echo l >>log2) 2>/dev/null); wc -l <log2 | tr -d ' '
f $(echo l >>log3) | cat; x=$(command true $(echo l >>log3)); wc -l <log3 | tr -d ' '
printf 'echo s\n' >scr; chmod +x scr; set -C
./scr >new2 | cat; echo "${PIPESTATUS[*]}"; x=$(./scr >new3); echo "$?"; cat new2 new3
x=$(/bin/echo "$(echo in)" 2>"$(echo err1)"); echo "[$x]"; set +C
/bin/echo out >"$(echo o1)" | cat; cat o1
## STDOUT:
got hello
1
3
1
1
2
0 0
0
s
s
[in]
out
## END

#### a function in a command substitution gives what it would give in a subshell
plain() { echo "plain $1"; }
loc() { local a b=2; a=$1; echo "$a-$b"; }
status() { echo out; return 7; }
caller_() { local v; v=$(plain x); echo "[$v]"; plain y; }
prog() { local d; d=$(dirname /a/b/c) || return 3; echo "$d"; basename /x/y; }
cond() { local x=$1; if [[ $x == a* ]]; then echo yes; else echo no; fi; case $x in b*) echo b;; *) echo other;; esac; }
loop() { local i; for i in 1 2 3; do printf '%s,' "$i"; done; echo; while read -r i; do echo "r:$i"; done; }
impure() { glob=$1; echo set; }
cdf() { cd /; pwd; }
err() { echo oops >&2; echo fine; }
piped() { echo "b a" | tr ' ' '\n' | sort; }
sub() { (cd /; pwd); echo "$PWD" >/dev/null; }
redir() { echo hidden >/dev/null; echo shown; }
nested() { echo "$(loc 5) $(status)"; }
args() { echo "$# $1 $2 $*"; }
big() { local i; for i in 1 2 3 4 5 6 7 8 9 10; do echo "line $i ........................................"; done; }
glob=before
echo "1 $(plain a)"; echo "2 $(loc 9)"; x=$(status); echo "3 $x $?"
echo "4 $(caller_)"; echo "5 $(prog)"; echo "6 $(cond abc) $(cond bcd)"
echo "7 $(printf 'q\nw\n' | loop)"
echo "8 $(impure after) $glob"; echo "9 $(cdf) $PWD" | sed "s|$PWD|PWD|"
echo "10 $(err 2>/dev/null)"; echo "11 $(piped)"; echo "12 $(sub)"; echo "13 $(redir)"; echo "14 $(nested)"
echo "15 $(args 'a b' c)"; echo "16 $(big | wc -l) $(big | tail -1)"
v=$(loc 1); echo "17 $v ${a-unset} ${b-unset}"
f() { local r; r=$(status); echo "in:$?:$r"; }; echo "18 $(f)"
true | false; y=$(piped); echo "19 ${PIPESTATUS[*]}"
echo "20 $(plain "$(plain deep)")"
out=$(plain to-stdout); echo "21 $out"; echo "22 $(plain q)" >/dev/null; echo 23
z=$(loop </dev/null); echo "24 [$z]"
rec() { if [ "$1" -gt 0 ]; then echo "$1"; rec2 "$1"; fi; }; rec2() { echo x; }; echo "25 $(rec 2)"
## STDOUT:
1 plain a
2 9-2
3 out 7
4 [plain x]
plain y
5 /a/b
y
6 yes
other no
b
7 1,2,3,
r:q
r:w
8 set before
9 / PWD
10 fine
11 a
b
12 /
13 shown
14 5-2 out
15 2 a b c a b c
16 10 line 10 ........................................
17 1-2 unset unset
18 in:7:out
19 0
20 plain plain deep
21 plain to-stdout
23
24 [1,2,3,]
25 2
x
## END

#### a function that could leave something behind is called in a subshell
a() { echo first; echo second > /dev/stdout; echo third; }
r=$(a); echo "1 [$r]"
b() { echo first; echo second >> /dev/stdout; echo third; }
r=$(b); echo "2 [$r]"
c() { echo first; : > /dev/stdout; echo third; }
r=$(c); echo "3 [$r]"
d() { echo a | tee /dev/stdout; }
r=$(d); echo "4 [$r]"
e() { ( { sleep 0.2; echo late; } & ); echo now; }
r=$(e); echo "5 [$r]"
f() { [[ "v=7" -eq 7 ]]; echo ok; }
v=1; r=$(f); echo "6 $r $v"
g() { [[ -v 'arr[v=7]' ]]; echo ok; }
v=1; r=$(g); echo "7 $r $v"
h() { test -v 'arr[v=7]'; echo ok; }
v=1; r=$(h); echo "8 $r $v"
op=-v; i() { [ "$op" "$1" ]; echo ok; }
v=1; r=$(i 'arr[v=7]'); echo "9 $r $v"
j() { [ $1 ]; echo ok; }
v=1; r=$(j '-v arr[v=7]'); echo "10 $r $v"
count=0
bump() { local count 2>&7; count=5; echo x; }
r=$(bump 2>/dev/null); echo "11 $r $count"
k() { local x </nonexistent; x=leak; echo y; }
x=keep; r=$(k 2>/dev/null); echo "12 $r $x"
declare -i n; v=1
l() { n='v=9' /bin/true; echo z; }
r=$(l); echo "13 $r $v"
m() { echo "x" >&2; echo to-out 2>/dev/stdout; }
r=$(m 2>/dev/null); echo "14 [$r]"
o() { local s=$1; [ -n "$s" ] && [ "$s" != no ] && echo "yes:$s"; [ $# -gt 0 ] || echo none; }
echo "15 $(o a) $(o no) $(o)"
exec 3>&1 >&-
q() { echo hi; }
r=$(q) 2>/dev/null; echo "16 [$r] $?" >&3
if [ -e /proc/$$/fd/1 ]; then echo "17 open" >&3; else echo "17 closed" >&3; fi
exec >&3 3>&-
s() { local i; for i in 1 2 3; do printf '%s' "$i"; done; }
echo "18 $(s)"
## STDOUT:
1 [first
second
third]
2 [first
second
third]
3 [first
third]
4 [a
a]
5 [now
late]
6 ok 1
7 ok 1
8 ok 1
9 ok 1
10 ok 1
11 x 0
12 y keep
13 z 1
14 [to-out]
15 yes:a  none
16 [hi] 0
17 closed
18 123
## END

#### a function is not called in the shell where a copy of its output could be reached
cd "$(mktemp -d)"
y=0; a=(1 2); f1() { [ -v a"[y=5]" ] && echo set; }; out=$(f1); echo "1 y=$y $out"
k='[y=6]'; f2() { [ -v a"$k" ] && echo set; }; out=$(f2); echo "2 y=$y $out"
f3() { [ -n x -a -v a'[y=7]' ] && echo set; }; out=$(f3); echo "3 y=$y $out"
g4() { echo warn >/dev/stderr; echo val; }
f4() { echo header-long-line; local x; x=$(g4); echo "x=$x"; } 2>&1
out=$(f4); echo "4 [$out]"
f5() { echo first-long-line; echo "$(bash -c 'echo over >/dev/stderr')"; echo tail; } 2>&1
out=$(f5); echo "5 [$out]"
f6() { echo first; echo "$( sh -c '(sleep 0.2; echo late >&2) >/dev/null &' )"; echo last; } 2>&1
out=$(f6); echo "6 [$out]"
f7() { echo hello; }
out=$( ulimit -f 0; x=$(f7); echo "alive $x" ); echo "7 $out"
f8() { echo a; echo b >/dev/stdout; echo c; }
set -C; out=$(f8); set +C; echo "8 [$out]"
touch gx; G=0; gx() { G=1; echo real-gx; }; function g? { echo glob-fn; }
f9() { g?; }; out=$(f9); echo "9 G=$G $out"; rm -f gx
f10() { local e; e=$(echo inner); echo "got $e" 2>/dev/null; }
echo "10 $(f10)"
f11() { echo out; echo err >&2; } 
echo "11 $(f11 2>/dev/null)"
enable -n echo; f12() { echo hi; }; out=$(f12); hash | wc -l | tr -d ' '; enable echo
f13() { [ x"$1" = xa ] && echo eq; [ "$1" != b ] && echo ne; }
echo "13 $(f13 a)"
## STDOUT:
1 y=0 
2 y=0 
3 y=0 
4 [header-long-line
warn
x=val]
5 [first-long-line
over

tail]
6 [first

last
late]
7 alive hello
8 [a
b
c]
9 G=0 real-gx
10 got inner
11 out
3
13 eq
ne
## END
