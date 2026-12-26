# A broad sweep over the shell language and the builtins.
#
# Each case was written to probe one corner of the language; what it expects is what
# bash 5.3 printed. The number in a name only tells the cases apart.

## dialect: bash

#### 000: echo hello; echo "a b" 'c d' e\ f
echo hello; echo "a  b" 'c  d' e\ f
## STDOUT:
hello
a  b c  d e f
## END

#### 001: x=1; y=$x$x; echo $y "$y" '$y'
x=1; y=$x$x; echo $y "$y" '$y'
## STDOUT:
11 11 $y
## END

#### 003: set -- a b c; echo "$@" "$*" $#; IFS=,; echo "$*"; echo $*
set -- a b c; echo "$@" "$*" $#; IFS=,; echo "$*"; echo $*
## STDOUT:
a b c a b c 3
a,b,c
a b c
## END

#### 004: set -- 'a b' c; for x in "$@"; do echo "[$x]"; done; for x in $@; do e
set -- 'a b' c; for x in "$@"; do echo "[$x]"; done; for x in $@; do echo "[$x]"; done; for x in "$*"; do echo "[$x]"; done
## STDOUT:
[a b]
[c]
[a]
[b]
[c]
[a b c]
## END

#### 005: set --; for x in "$@"; do echo no; done; echo "[$@]" "[$*]"; set -- "$
set --; for x in "$@"; do echo no; done; echo "[$@]" "[$*]"; set -- "$@"; echo $#; set -- "" "$@"; echo $#
## STDOUT:
[] []
0
1
## END

#### 006: x=; echo "[${x:-d}]" "[${x-d}]" "[${y:-d}]" "[${y-d}]" "[${x:+a}]" "[$
x=; echo "[${x:-d}]" "[${x-d}]" "[${y:-d}]" "[${y-d}]" "[${x:+a}]" "[${x+a}]" "[${y+a}]"
## STDOUT:
[d] [] [d] [d] [] [a] []
## END

#### 007: echo ${x:=5} $x; echo ${y?} 
echo ${x:=5} $x; echo ${y?} 
## STDOUT:
5 5
## END
## status: 127

#### 008: : ${z:?custom msg}; echo not reached
: ${z:?custom msg}; echo not reached
## stdout:
## status: 127

#### 009: x=/a/b/c.tar.gz; echo ${x#*/} ${x##*/} ${x%.*} ${x%%.*} ${#x}
x=/a/b/c.tar.gz; echo ${x#*/} ${x##*/} ${x%.*} ${x%%.*} ${#x}
## STDOUT:
a/b/c.tar.gz c.tar.gz /a/b/c.tar /a/b/c 13
## END

#### 010: x=hello; echo ${x:1} ${x:1:2} ${x: -2} ${x:0:-1} ${x:10}
x=hello; echo ${x:1} ${x:1:2} ${x: -2} ${x:0:-1} ${x:10}
## STDOUT:
ello el lo hell
## END

#### 011: x=aXbXc; echo ${x/X/-} ${x//X/-} ${x/#a/Z} ${x/%c/Z} ${x/X} ${x//X}
x=aXbXc; echo ${x/X/-} ${x//X/-} ${x/#a/Z} ${x/%c/Z} ${x/X} ${x//X}
## STDOUT:
a-bXc a-b-c ZXbXc aXbXZ abXc abc
## END

#### 012: x=hello; echo ${x^} ${x^^} ${x,} ; y=HELLO; echo ${y,,} ${y,}
x=hello; echo ${x^} ${x^^} ${x,} ; y=HELLO; echo ${y,,} ${y,}
## STDOUT:
Hello HELLO hello
hello hELLO
## END

#### 013: a=(1 2 3); echo ${a[0]} ${a[@]} ${#a[@]} ${a[*]} ${!a[@]} ${a[-1]}
a=(1 2 3); echo ${a[0]} ${a[@]} ${#a[@]} ${a[*]} ${!a[@]} ${a[-1]}
## STDOUT:
1 1 2 3 3 1 2 3 0 1 2 3
## END

#### 014: a=(x y z); a[5]=w; echo ${#a[@]} ${!a[@]}; unset 'a[1]'; echo ${a[@]} 
a=(x y z); a[5]=w; echo ${#a[@]} ${!a[@]}; unset 'a[1]'; echo ${a[@]} ; a+=(q); echo ${!a[@]}
## STDOUT:
4 0 1 2 5
x z w
0 2 5 6
## END

#### 015: declare -A m; m[a]=1; m[b]=2; echo ${m[a]} ${#m[@]}; for k in "${!m[@]
declare -A m; m[a]=1; m[b]=2; echo ${m[a]} ${#m[@]}; for k in "${!m[@]}"; do echo $k=${m[$k]}; done | sort
## STDOUT:
1 2
a=1
b=2
## END

#### 016: a=(1 2 3 4 5); echo ${a[@]:1:2} ${a[@]:3} ${a[@]: -2}
a=(1 2 3 4 5); echo ${a[@]:1:2} ${a[@]:3} ${a[@]: -2}
## STDOUT:
2 3 4 5 4 5
## END

#### 018: i=0; while [ $i -lt 3 ]; do echo $i; i=$((i+1)); done; until [ $i -eq 
i=0; while [ $i -lt 3 ]; do echo $i; i=$((i+1)); done; until [ $i -eq 0 ]; do i=$((i-1)); done; echo $i
## STDOUT:
0
1
2
0
## END

#### 019: for i in 1 2 3; do if [ $i = 2 ]; then continue; fi; echo $i; done; fo
for i in 1 2 3; do if [ $i = 2 ]; then continue; fi; echo $i; done; for i in 1 2 3; do [ $i = 2 ] && break; echo $i; done
## STDOUT:
1
3
1
## END

#### 020: for i in 1 2; do for j in a b; do [ $j = b ] && continue 2; echo $i$j;
for i in 1 2; do for j in a b; do [ $j = b ] && continue 2; echo $i$j; done; done
## STDOUT:
1a
2a
## END

#### 021: for i in 1 2; do for j in a b; do [ $j = b ] && break 2; echo $i$j; do
for i in 1 2; do for j in a b; do [ $j = b ] && break 2; echo $i$j; done; done; echo end
## STDOUT:
1a
end
## END

#### 022: case abc in a*) echo 1;; *) echo 2;; esac; case x in a|x) echo m;; esa
case abc in a*) echo 1;; *) echo 2;; esac; case x in a|x) echo m;; esac; case x in [a-z]) echo cls;; esac
## STDOUT:
1
m
cls
## END

#### 023: case a in a) echo 1;& b) echo 2;;& c) echo 3;; a) echo 4;; esac
case a in a) echo 1;& b) echo 2;;& c) echo 3;; a) echo 4;; esac
## STDOUT:
1
2
4
## END

#### 024: f() { echo "f: $1 $#"; return 3; }; f a b; echo $?
f() { echo "f: $1 $#"; return 3; }; f a b; echo $?
## STDOUT:
f: a 2
3
## END

#### 025: f() { local x=1; g; echo $x; }; g() { x=2; }; x=0; f; echo $x
f() { local x=1; g; echo $x; }; g() { x=2; }; x=0; f; echo $x
## STDOUT:
2
0
## END

#### 026: f() { local x; echo "[${x-unset}]"; x=5; }; f; echo "[${x-unset}]"
f() { local x; echo "[${x-unset}]"; x=5; }; f; echo "[${x-unset}]"
## STDOUT:
[unset]
[unset]
## END

#### 027: fact() { if [ $1 -le 1 ]; then echo 1; else echo $(( $1 * $(fact $(( $
fact() { if [ $1 -le 1 ]; then echo 1; else echo $(( $1 * $(fact $(( $1 - 1 ))) )); fi; }; fact 10
## STDOUT:
3628800
## END

#### 028: echo $((1+2*3)) $(( (1+2)*3 )) $((10/3)) $((10%3)) $((2**10)) $((1<<4)
echo $((1+2*3)) $(( (1+2)*3 )) $((10/3)) $((10%3)) $((2**10)) $((1<<4)) $((5>3)) $((5&3)) $((5|3)) $((5^3)) $((~5)) $((!5))
## STDOUT:
7 9 3 1 1024 16 1 1 7 6 -6 0
## END

#### 029: x=5; echo $((x++)) $x $((++x)) $x $((x--)) $((--x)) $((x+=10)) $x $((x
x=5; echo $((x++)) $x $((++x)) $x $((x--)) $((--x)) $((x+=10)) $x $((x>5?1:2))
## STDOUT:
5 6 7 7 7 5 15 15 1
## END

#### 030: echo $((0x10)) $((010)) $((2#101)) $((16#ff)) $((1,2)) $(( 1 && 0 )) $
echo $((0x10)) $((010)) $((2#101)) $((16#ff)) $((1,2)) $(( 1 && 0 )) $(( 1 || 0 ))
## STDOUT:
16 8 5 255 2 0 1
## END

#### 032: x=3; (( x > 2 )) && echo yes; (( x == 0 )) || echo no; ((x++)); echo $
x=3; (( x > 2 )) && echo yes; (( x == 0 )) || echo no; ((x++)); echo $x; let x+=1 y=x*2; echo $x $y
## STDOUT:
yes
no
4
5 10
## END

#### 033: for ((i=0;i<3;i++)); do echo $i; done
for ((i=0;i<3;i++)); do echo $i; done
## STDOUT:
0
1
2
## END

#### 034: echo a | cat; echo a b c | tr a-z A-Z | rev; false | true; echo $?; tr
echo a | cat; echo a b c | tr a-z A-Z | rev; false | true; echo $?; true | false; echo $?
## STDOUT:
a
C B A
0
1
## END

#### 035: set -o pipefail; false | true; echo $?; echo ${PIPESTATUS[@]}
set -o pipefail; false | true; echo $?; echo ${PIPESTATUS[@]}
## STDOUT:
1
0
## END

#### 036: true | false | true; echo ${PIPESTATUS[@]} ${PIPESTATUS[1]}
true | false | true; echo ${PIPESTATUS[@]} ${PIPESTATUS[1]}
## STDOUT:
0 1 0 1
## END

#### 037: x=$(echo a; echo b); echo "$x"; echo $(echo c d); y=`echo e`; echo $y
x=$(echo a; echo b); echo "$x"; echo $(echo c   d); y=`echo e`; echo $y
## STDOUT:
a
b
c d
e
## END

#### 038: x=$(exit 3); echo $?; echo $(exit 4) $?; x=$(false) y=2; echo $? $y
x=$(exit 3); echo $?; echo $(exit 4) $?; x=$(false) y=2; echo $? $y
## STDOUT:
3
4
1 2
## END

#### 039: echo "$(echo "a b" "$(echo 'c d')")"
echo "$(echo "a b" "$(echo 'c  d')")"
## STDOUT:
a b c  d
## END

#### 040: echo `echo \`echo nested\``
echo `echo \`echo nested\``
## STDOUT:
nested
## END

#### 041: echo hi > f; cat f; echo more >> f; cat < f; cat f f > g; wc -l < g
echo hi > f; cat f; echo more >> f; cat < f; cat f f > g; wc -l < g
## STDOUT:
hi
hi
more
4
## END

#### 042: echo out; echo err >&2; echo both > o 2>&1; cat o; ls nonexist 2>/dev/
echo out; echo err >&2; echo both > o 2>&1; cat o; ls nonexist 2>/dev/null; echo $?
## STDOUT:
out
both
2
## END

#### 043: exec 3>f3; echo a >&3; echo b >&3; exec 3>&-; cat f3; exec 4<f3; read 
exec 3>f3; echo a >&3; echo b >&3; exec 3>&-; cat f3; exec 4<f3; read l <&4; echo $l; exec 4<&-
## STDOUT:
a
b
a
## END

#### 045: cat <<'EOF'
cat <<'EOF'
raw $HOME $(x)
EOF
cat <<-EOF
	tabbed
	  $((2+2))
	EOF
## STDOUT:
raw $HOME $(x)
tabbed
  4
## END

#### 046: cat <<< "here string $((1+1))"; read a b <<< "x y z"; echo "$a|$b"
cat <<< "here string $((1+1))"; read a b <<< "x y z"; echo "$a|$b"
## STDOUT:
here string 2
x|y z
## END

#### 047: x='a b c'; echo $x; echo "$x"; IFS=:; y=a:b::c; echo $y; set -- $y; ec
x='a b  c'; echo $x; echo "$x"; IFS=:; y=a:b::c; echo $y; set -- $y; echo $#
## STDOUT:
a b c
a b  c
a b  c
4
## END

#### 048: IFS=' :'; x='a : b:c'; set -- $x; echo $# "$1" "$2" "$3"
IFS=' :'; x='a : b:c'; set -- $x; echo $# "$1" "$2" "$3"
## STDOUT:
3 a b c
## END

#### 049: x=' a b '; set -- $x; echo $#; IFS=; set -- $x; echo $# "[$1]"
x=' a b '; set -- $x; echo $#; IFS=; set -- $x; echo $# "[$1]"
## STDOUT:
2
1 [ a b ]
## END

#### 050: touch a.txt b.txt c.md; echo *.txt; echo *.none; echo "*.txt"; echo ?.
touch a.txt b.txt c.md; echo *.txt; echo *.none; echo "*.txt"; echo ?.md; echo [ab].txt
## STDOUT:
a.txt b.txt
*.none
*.txt
c.md
a.txt b.txt
## END

#### 051: mkdir d; touch d/x d/.h; echo d/*; echo d/.*; cd d; echo *; pwd | sed 
mkdir d; touch d/x d/.h; echo d/*; echo d/.*; cd d; echo *; pwd | sed 's|.*/||'
## STDOUT:
d/x
d/.h
x
d
## END

#### 052: echo {a,b,c} {1..5} {a..e} x{1,2}y {1..10..3} {05..07} {a,b}{1,2}
echo {a,b,c} {1..5} {a..e} x{1,2}y {1..10..3} {05..07} {a,b}{1,2}
## STDOUT:
a b c 1 2 3 4 5 a b c d e x1y x2y 1 4 7 10 05 06 07 a1 a2 b1 b2
## END

#### 054: [ -n "" ] ; echo $?; [ -z "" ]; echo $?; [ a = a -a b = b ]; echo $?; 
[ -n "" ] ; echo $?; [ -z "" ]; echo $?; [ a = a -a b = b ]; echo $?; [ a = b -o b = b ]; echo $?; [ ! a = b ]; echo $?
## STDOUT:
1
0
0
0
0
## END

#### 055: test 5 -gt 3 && echo gt; test -e /etc/passwd && echo e; [ -d /tmp ] &&
test 5 -gt 3 && echo gt; test -e /etc/passwd && echo e; [ -d /tmp ] && echo d; [ -f /tmp ] || echo notf; [ -x /bin/sh ] && echo x
## STDOUT:
gt
e
d
notf
x
## END

#### 056: [[ abc == a* ]] && echo 1; [[ abc == "a*" ]] || echo 2; [[ abc =~ ^a(b
[[ abc == a* ]] && echo 1; [[ abc == "a*" ]] || echo 2; [[ abc =~ ^a(b)c$ ]] && echo ${BASH_REMATCH[0]} ${BASH_REMATCH[1]}
## STDOUT:
1
2
abc b
## END

#### 057: x="a b"; [[ $x == "a b" ]] && echo ok; [[ -z $y ]] && echo empty; [[ 3
x="a b"; [[ $x == "a b" ]] && echo ok; [[ -z $y ]] && echo empty; [[ 3 -lt 10 ]] && echo num; [[ a < b && b > a ]] && echo str
## STDOUT:
ok
empty
num
str
## END

#### 058: [[ -f /etc/passwd && ! -d /etc/passwd ]] && echo f; [[ ( 1 -eq 1 || 1 
[[ -f /etc/passwd && ! -d /etc/passwd ]] && echo f; [[ ( 1 -eq 1 || 1 -eq 2 ) && -n x ]] && echo g
## STDOUT:
f
g
## END

#### 059: x=5; [[ x -eq 5 ]] && echo arith; [[ "abc" != abd ]] && echo ne; [[ ab
x=5; [[ x -eq 5 ]] && echo arith; [[ "abc" != abd ]] && echo ne; [[ abc == *(a|b|c) ]] && echo ext
## STDOUT:
arith
ne
ext
## END

#### 060: printf '%s\n' a b c; printf '%d %5d|%-5d|%05d\n' 1 2 3 4; printf '%x %
printf '%s\n' a b c; printf '%d %5d|%-5d|%05d\n' 1 2 3 4; printf '%x %o %X %c\n' 255 8 255 hello
## STDOUT:
a
b
c
1     2|3    |00004
ff 10 FF h
## END

#### 061: printf '%5s|%-5s|%.2s\n' ab cd efgh; printf '%s %s\n' a; printf 'no ar
printf '%5s|%-5s|%.2s\n' ab cd efgh; printf '%s %s\n' a; printf 'no args\n'; printf '%b\n' 'a\tb\x41'
## STDOUT:
   ab|cd   |ef
a 
no args
a	bA
## END

#### 062: printf '%.2f %e %g %g\n' 3.14159 1234.5 0.0001 100000000; printf '%q\n
printf '%.2f %e %g %g\n' 3.14159 1234.5 0.0001 100000000; printf '%q\n' "a b'c"; printf -v v '%03d' 7; echo $v
## STDOUT:
3.14 1.234500e+03 0.0001 1e+08
a\ b\'c
007
## END

#### 063: printf '%d\n' 0x10 010 "'A" -5; printf '%u\n' 5; printf '%%|%5.1f|\n' 
printf '%d\n' 0x10 010 "'A" -5; printf '%u\n' 5; printf '%%|%5.1f|\n' 2.55
## STDOUT:
16
8
65
-5
5
%|  2.5|
## END

#### 064: echo -n a; echo -e 'b\tc\n'; echo -e "x\0101y"; echo -E 'a\nb'; echo -
echo -n a; echo -e 'b\tc\n'; echo -e "x\0101y"; echo -E 'a\nb'; echo -ne 'z\n'
## STDOUT:
ab	c

xAy
a\nb
z
## END

#### 065: read a b c <<EOF
read a b c <<EOF
1 2 3 4 5
EOF
echo "$a|$b|$c"; printf 'x\\y z\n' | { read -r l; echo "$l"; }; printf 'p q\n' | { read; echo "$REPLY"; }
## STDOUT:
1|2|3 4 5
x\y z
p q
## END

#### 066: printf 'a:b:c\n' | { IFS=: read x y z; echo "$x $y $z"; }; printf 'l1\
printf 'a:b:c\n' | { IFS=: read x y z; echo "$x $y $z"; }; printf 'l1\nl2\n' | while read l; do echo "<$l>"; done
## STDOUT:
a b c
<l1>
<l2>
## END

#### 067: printf 'no newline' | { read x; echo "$? [$x]"; }; printf '' | { read 
printf 'no newline' | { read x; echo "$? [$x]"; }; printf '' | { read x; echo "$? [$x]"; }
## STDOUT:
1 [no newline]
1 []
## END

#### 068: printf 'a b c\n' | { read -a arr; echo ${#arr[@]} ${arr[1]}; }; printf
printf 'a b c\n' | { read -a arr; echo ${#arr[@]} ${arr[1]}; }; printf 'abcdef' | { read -n 3 x; echo $x; }
## STDOUT:
3 b
abc
## END

#### 069: mapfile -t lines < <(printf 'a\nb\nc\n'); echo ${#lines[@]} ${lines[2]
mapfile -t lines < <(printf 'a\nb\nc\n'); echo ${#lines[@]} ${lines[2]}
## STDOUT:
3 c
## END

#### 070: x=1; export Y=2; env | grep -E '^(x|Y)='; export x; env | grep -c '^x=
x=1; export Y=2; env | grep -E '^(x|Y)='; export x; env | grep -c '^x='; Z=3 env | grep '^Z='; echo "[$Z]"
## STDOUT:
Y=2
1
Z=3
[]
## END

#### 072: x=1; unset x; echo "[${x-u}]"; f() { :; }; unset -f f; type f 2>/dev/n
x=1; unset x; echo "[${x-u}]"; f() { :; }; unset -f f; type f 2>/dev/null; echo $?
## STDOUT:
[u]
1
## END

#### 073: set -e; true; false; echo not reached
set -e; true; false; echo not reached
## stdout:
## status: 1

#### 074: set -e; if false; then :; fi; false || true; ! false; false && true; e
set -e; if false; then :; fi; false || true; ! false; false && true; echo reached; f() { false; echo in-f; }; f; echo no
## STDOUT:
reached
## END
## status: 1

#### 075: set -e; x=$(false); echo no
set -e; x=$(false); echo no
## stdout:
## status: 1

#### 076: set -e; echo $(false); echo yes; (exit 3); echo no
set -e; echo $(false); echo yes; (exit 3); echo no
## STDOUT:

yes
## END
## status: 3

#### 077: set -u; x=1; echo $x ${y-d}; echo $z; echo no
set -u; x=1; echo $x ${y-d}; echo $z; echo no
## STDOUT:
1 d
## END
## status: 127

#### 078: set -x; echo traced 2>/dev/null; x=1
set -x; echo traced 2>/dev/null; x=1
## STDOUT:
traced
## END

#### 079: trap 'echo bye' EXIT; echo hi; exit 3
trap 'echo bye' EXIT; echo hi; exit 3
## STDOUT:
hi
bye
## END
## status: 3

#### 080: trap 'echo exit trap' EXIT; (trap 'echo sub' EXIT; echo in); echo out
trap 'echo exit trap' EXIT; (trap 'echo sub' EXIT; echo in); echo out
## STDOUT:
in
sub
out
exit trap
## END

#### 081: f() { return 5; }; f; echo $?; (exit 7); echo $?; ! true; echo $?; { f
f() { return 5; }; f; echo $?; (exit 7); echo $?; ! true; echo $?; { false; }; echo $?
## STDOUT:
5
7
1
1
## END

#### 082: eval 'x=1; echo $x'; eval echo '$x' "y"; cmd='echo a | tr a b'; eval "
eval 'x=1; echo $x'; eval echo '$x' "y"; cmd='echo a | tr a b'; eval "$cmd"
## STDOUT:
1
1 y
b
## END

#### 083: echo 'echo sourced $1; v=9' > lib.sh; . ./lib.sh arg; echo $v; source 
echo 'echo sourced $1; v=9' > lib.sh; . ./lib.sh arg; echo $v; source ./lib.sh; echo "[$1]"
## STDOUT:
sourced arg
9
sourced
[]
## END

#### 084: echo 'return 4; echo no' > r.sh; . ./r.sh; echo $?
echo 'return 4; echo no' > r.sh; . ./r.sh; echo $?
## STDOUT:
4
## END

#### 085: getopts ab:c opt -a -b val -c rest; echo $opt $OPTIND; while getopts a
getopts ab:c opt -a -b val -c rest; echo $opt $OPTIND; while getopts ab:c opt -a -b val -c rest; do echo "$opt ${OPTARG-}"; done; echo $OPTIND
## STDOUT:
a 2
b val
c 
5
## END

#### 086: f() { local OPTIND=1 o; while getopts :xy: o; do echo "$o [${OPTARG-}]
f() { local OPTIND=1 o; while getopts :xy: o; do echo "$o [${OPTARG-}]"; done; shift $((OPTIND-1)); echo "rest: $*"; }; f -x -y 1 -z -y; f -xy2 a b
## STDOUT:
x []
y [1]
? [z]
: [y]
rest: 
x []
y [2]
rest: a b
## END

#### 088: f() { echo func; }; command echo cmd; builtin echo bi; alias; cd() { e
f() { echo func; }; command echo cmd; builtin echo bi; alias; cd() { echo mycd; }; cd; builtin cd /; pwd
## STDOUT:
cmd
bi
mycd
/
## END

#### 089: cd /tmp; pwd; cd /; echo $OLDPWD; cd - >/dev/null; pwd; cd /usr/../etc
cd /tmp; pwd; cd /; echo $OLDPWD; cd - >/dev/null; pwd; cd /usr/../etc; pwd; cd ..; pwd
## STDOUT:
/tmp
/tmp
/tmp
/etc
/
## END

#### 090: umask 027; umask; umask -S; touch u; ls -l u | cut -c1-10
umask 027; umask; umask -S; touch u; ls -l u | cut -c1-10
## STDOUT:
0027
u=rwx,g=rx,o=
-rw-r-----
## END

#### 092: { echo a; echo b; } | wc -l; (echo c; echo d) | wc -l; { echo e; } > f
{ echo a; echo b; } | wc -l; (echo c; echo d) | wc -l; { echo e; } > f; cat f
## STDOUT:
2
2
e
## END

#### 093: if true; then echo t; elif false; then echo e; else echo f; fi; if fal
if true; then echo t; elif false; then echo e; else echo f; fi; if false; then :; fi; echo $?
## STDOUT:
t
0
## END

#### 094: while false; do :; done; echo $?; until true; do :; done; echo $?; for
while false; do :; done; echo $?; until true; do :; done; echo $?; for x in; do :; done; echo $?
## STDOUT:
0
0
0
## END

#### 095: x=abc; echo ${x:1:1}${x:0:1} "${x}d" ${x}_ $x-
x=abc; echo ${x:1:1}${x:0:1} "${x}d" ${x}_ $x-
## STDOUT:
ba abcd abc_ abc-
## END

#### 096: echo "a\"b" 'c"d' "e'f" a\'b "\$x \\ \a"
echo "a\"b" 'c"d' "e'f" a\'b "\$x \\ \a"
## STDOUT:
a"b c"d e'f a'b $x \ \a
## END

#### 097: echo $'a\tb\n' $'\x41\101' $'\'q\''
echo $'a\tb\n' $'\x41\101' $'\'q\''
## STDOUT:
a	b
 AA 'q'
## END

#### 098: x='*'; echo $x "$x"; set -f; echo *; set +f; echo "$-" | tr -d 'hB'
x='*'; echo $x "$x"; set -f; echo *; set +f; echo "$-" | tr -d 'hB'
## STDOUT:
* *
*
c
## END

#### 099: a=1 b=2; echo $a$b; a=3 echo $a; f() { echo $a; }; a=9 f; echo $a
a=1 b=2; echo $a$b; a=3 echo $a; f() { echo $a; }; a=9 f; echo $a
## STDOUT:
12
1
9
1
## END

#### 100: x=5 y=$((x+1)); echo $y; z=$x$y w="$z"; echo $w
x=5 y=$((x+1)); echo $y; z=$x$y w="$z"; echo $w
## STDOUT:
6
56
## END

#### 101: x=a; x+=b; echo $x; declare -i n=5; n+=3; echo $n; n="2*4"; echo $n
x=a; x+=b; echo $x; declare -i n=5; n+=3; echo $n; n="2*4"; echo $n
## STDOUT:
ab
8
8
## END

#### 102: declare -r c=1; declare -p c; declare -x e=2; declare -p e; declare -a
declare -r c=1; declare -p c; declare -x e=2; declare -p e; declare -a arr=(1 2); declare -p arr
## STDOUT:
declare -r c="1"
declare -x e="2"
declare -a arr=([0]="1" [1]="2")
## END

#### 103: declare -l low=ABC; echo $low; declare -u up=abc; echo $up; declare -i
declare -l low=ABC; echo $low; declare -u up=abc; echo $up; declare -i i=1+1; echo $i
## STDOUT:
abc
ABC
2
## END

#### 104: f() { declare loc=1; declare -g glob=2; }; f; echo "[${loc-}] $glob"
f() { declare loc=1; declare -g glob=2; }; f; echo "[${loc-}] $glob"
## STDOUT:
[] 2
## END

#### 105: a=(a b c); for i in "${!a[@]}"; do echo "$i=${a[i]}"; done; echo "${a[
a=(a b c); for i in "${!a[@]}"; do echo "$i=${a[i]}"; done; echo "${a[@]/b/X}" "${a[@]^}" "${#a[1]}"
## STDOUT:
0=a
1=b
2=c
a X c A B C 1
## END

#### 106: a=("x y" z); set -- "${a[@]}"; echo $#; b=("${a[@]}" w); echo ${#b[@]}
a=("x y" z); set -- "${a[@]}"; echo $#; b=("${a[@]}" w); echo ${#b[@]}; c=(${a[@]}); echo ${#c[@]}
## STDOUT:
2
3
3
## END

#### 107: a=(1 2 3); a=("${a[@]:1}"); echo "${a[@]}"; unset a; echo "[${a[@]}]";
a=(1 2 3); a=("${a[@]:1}"); echo "${a[@]}"; unset a; echo "[${a[@]}]"; a=(); echo ${#a[@]}
## STDOUT:
2 3
[]
0
## END

#### 108: s="a b c"; arr=($s); echo ${#arr[@]}; IFS=, read -ra parts <<< "x,y,z"
s="a b c"; arr=($s); echo ${#arr[@]}; IFS=, read -ra parts <<< "x,y,z"; echo ${parts[2]} ${#parts[@]}
## STDOUT:
3
z 3
## END

#### 109: declare -A m=([k1]=v1 [k2]="v 2"); echo "${m[k2]}"; unset 'm[k1]'; ech
declare -A m=([k1]=v1 [k2]="v 2"); echo "${m[k2]}"; unset 'm[k1]'; echo ${!m[@]}; m[k3]=x; echo ${#m[@]}
## STDOUT:
v 2
k2
2
## END

#### 110: x=name; name=val; echo ${!x}; a=(1 2); r='a[1]'; echo ${!r}; echo ${!n
x=name; name=val; echo ${!x}; a=(1 2); r='a[1]'; echo ${!r}; echo ${!na*}
## STDOUT:
val
2
name
## END

#### 111: declare -n ref=target; target=5; echo $ref; ref=6; echo $target
declare -n ref=target; target=5; echo $ref; ref=6; echo $target
## STDOUT:
5
6
## END

#### 112: echo ${#} ${#@} $# "${0##*/}" | sed 's/[a-z0-9.]*sh$/SH/'
echo ${#} ${#@} $# "${0##*/}" | sed 's/[a-z0-9.]*sh$/SH/'
## STDOUT:
0 0 0 SH
## END

#### 113: x=abc; echo ${x@Q} ${x@U} ${x@u}; y="a'b"; echo ${y@Q}
x=abc; echo ${x@Q} ${x@U} ${x@u}; y="a'b"; echo ${y@Q}
## STDOUT:
'abc' ABC Abc
'a'\''b'
## END

#### 115: shopt -s dotglob; touch .hid vis; echo *; shopt -u dotglob; echo *
shopt -s dotglob; touch .hid vis; echo *; shopt -u dotglob; echo *
## STDOUT:
.hid vis
vis
## END

#### 116: mkdir -p g/a/b; touch g/1 g/a/2 g/a/b/3; shopt -s globstar; echo g/**;
mkdir -p g/a/b; touch g/1 g/a/2 g/a/b/3; shopt -s globstar; echo g/**; echo g/**/3
## STDOUT:
g/ g/1 g/a g/a/2 g/a/b g/a/b/3
g/a/b/3
## END

#### 117: echo a; exit 2; echo b
echo a; exit 2; echo b
## STDOUT:
a
## END
## status: 2

#### 118: false; echo $?; true; echo $?; nosuchcmd; echo $?; /etc/passwd; echo $
false; echo $?; true; echo $?; nosuchcmd; echo $?; /etc/passwd; echo $?; /nonexistent/x; echo $?
## STDOUT:
1
0
127
126
127
## END

#### 119: x=$(printf 'a\n\n\n'); echo "[$x]"; y="$(printf ' a ')"; echo "[$y]"
x=$(printf 'a\n\n\n'); echo "[$x]"; y="$(printf ' a ')"; echo "[$y]"
## STDOUT:
[a]
[ a ]
## END

#### 120: f() { echo "$FUNCNAME ${FUNCNAME[0]} $#"; }; f a b; echo "[${FUNCNAME-
f() { echo "$FUNCNAME ${FUNCNAME[0]} $#"; }; f a b; echo "[${FUNCNAME-}]"
## STDOUT:
f f 2
[]
## END

#### 122: x=1; { x=2; }; echo $x; (x=3); echo $x; x=4 | cat; echo $x
x=1; { x=2; }; echo $x; (x=3); echo $x; x=4 | cat; echo $x
## STDOUT:
2
2
2
## END

#### 123: echo ${undefined:-"a b"} | wc -w; set -- ${undefined:-a b}; echo $#; s
echo ${undefined:-"a b"} | wc -w; set -- ${undefined:-a b}; echo $#; set -- "${undefined:-a b}"; echo $#
## STDOUT:
2
2
1
## END

#### 124: x='a b'; set -- ${x:+"$x"} ; echo $#; set -- ${x:+$x}; echo $#; set --
x='a b'; set -- ${x:+"$x"} ; echo $#; set -- ${x:+$x}; echo $#; set -- "${x:+$x c}"; echo $#
## STDOUT:
1
2
1
## END

#### 125: echo "${x:-'q'}" ${x:-'q'} "${x:-"q"}" "${x:-\"}"
echo "${x:-'q'}" ${x:-'q'} "${x:-"q"}" "${x:-\"}"
## STDOUT:
'q' q q "
## END

#### 126: x=abc; echo "${x#"a"}" "${x%'c'}" ${x#\a} "${x/"b"/"*"}"
x=abc; echo "${x#"a"}" "${x%'c'}" ${x#\a} "${x/"b"/"*"}"
## STDOUT:
bc ab bc a*c
## END

#### 127: x='a*b'; echo "${x#a\*}" "${x#a*}" "${x##a*}" ; p='*'; echo "${x#a$p}"
x='a*b'; echo "${x#a\*}" "${x#a*}" "${x##a*}" ; p='*'; echo "${x#a$p}" "${x#a"$p"}"
## STDOUT:
b *b 
*b b
## END

#### 128: echo ok | { cat; echo done; }; echo a | (read x; echo "got $x")
echo ok | { cat; echo done; }; echo a | (read x; echo "got $x")
## STDOUT:
ok
done
got a
## END

#### 129: echo a > "f g"; cat "f g"; x="f g"; cat "$x"; cat < "$x"; echo b > $x.
echo a > "f g"; cat "f g"; x="f g"; cat "$x"; cat < "$x"; echo b > $x.out 2>/dev/null; ls | sort
## STDOUT:
a
a
a
f g
## END

#### 130: echo hi >/dev/null 2>&1; echo $?; echo x > /nonexistent/dir/f; echo $?
echo hi >/dev/null 2>&1; echo $?; echo x > /nonexistent/dir/f; echo $?; echo after
## STDOUT:
0
1
after
## END

#### 131: cat < nonexistent; echo $?; : > empty; wc -c < empty; echo a >| clob; 
cat < nonexistent; echo $?; : > empty; wc -c < empty; echo a >| clob; set -C; echo b > clob; echo $?; echo c >| clob; cat clob
## STDOUT:
1
0
1
c
## END

#### 132: echo a 1>&2 2>/dev/null; { echo out; echo err >&2; } 2>&1 | sort; echo
echo a 1>&2 2>/dev/null; { echo out; echo err >&2; } 2>&1 | sort; echo x &> both; cat both; echo y &>> both; wc -l < both
## STDOUT:
err
out
x
2
## END

#### 133: exec > out.txt; echo to file; exec >&2; cat out.txt >&2
exec > out.txt; echo to file; exec >&2; cat out.txt >&2
## stdout:

#### 134: f() { echo in f; } > ff; f; cat ff; while read l; do echo "$l!"; done 
f() { echo in f; } > ff; f; cat ff; while read l; do echo "$l!"; done < ff
## STDOUT:
in f
in f!
## END

#### 135: n=0; while read l; do n=$((n+1)); done <<EOF
n=0; while read l; do n=$((n+1)); done <<EOF
a
b
EOF
echo $n
## STDOUT:
2
## END

#### 136: x=$(cat <<EOF
x=$(cat <<EOF
in heredoc $((1+1))
EOF
); echo "$x"
## STDOUT:
in heredoc 2
## END

#### 137: cat <<A; cat <<B
cat <<A; cat <<B
first
A
second
B
## STDOUT:
first
second
## END

#### 138: x=1; case $x in 1) echo one ;; esac; case "a b" in "a b") echo q;; esa
x=1; case $x in 1) echo one ;; esac; case "a b" in "a b") echo q;; esac; case a in *) ;; esac; echo $?
## STDOUT:
one
q
0
## END

#### 139: if ! false; then echo neg; fi; ! true || echo or
if ! false; then echo neg; fi; ! true || echo or
## STDOUT:
neg
or
## END

#### 140: i=10; while :; do i=$((i-1)); [ $i -gt 5 ] && continue; break; done; e
i=10; while :; do i=$((i-1)); [ $i -gt 5 ] && continue; break; done; echo $i
## STDOUT:
5
## END

#### 141: f() { for x in 1 2; do return 7; done; }; f; echo $?; g() { while true
f() { for x in 1 2; do return 7; done; }; f; echo $?; g() { while true; do return; done; }; false; g; echo $?
## STDOUT:
7
0
## END

#### 142: echo $(( 9223372036854775807 + 1 )) $(( -7 / 2 )) $(( -7 % 2 )) $(( 1 
echo $(( 9223372036854775807 + 1 )) $(( -7 / 2 )) $(( -7 % 2 )) $(( 1 << 63 ))
## STDOUT:
-9223372036854775808 -3 -1 -9223372036854775808
## END

#### 143: a=5; b=a; echo $((b + 1)) $((a == 5 ? 10 : 20)) $(( (a > 3) + (a < 3) 
a=5; b=a; echo $((b + 1)) $((a == 5 ? 10 : 20)) $(( (a > 3) + (a < 3) ))
## STDOUT:
6 10 1
## END

#### 144: arr=(3 4); i=1; echo $(( arr[i] * 2 )) $(( arr[0]++ )) ${arr[0]}; (( a
arr=(3 4); i=1; echo $(( arr[i] * 2 )) $(( arr[0]++ )) ${arr[0]}; (( arr[1] += 5 )); echo ${arr[1]}
## STDOUT:
8 3 4
9
## END

#### 145: echo $(( )) $(( 5 )) $(( -3 )) $(( +3 )) $(( 1 ? 2 : 3 ? 4 : 5 ))
echo $(( )) $((  5  )) $(( -3 )) $(( +3 )) $(( 1 ? 2 : 3 ? 4 : 5 ))
## STDOUT:
0 5 -3 3 2
## END

#### 146: x="1 + 2"; echo $((x * 2)) $(($x * 2))
x="1 + 2"; echo $((x * 2)) $(($x * 2))
## STDOUT:
6 5
## END

#### 147: echo "$(( 1 + $(echo 2) ))" $(( ${undefined:-7} )) $(( "3" + 1 ))
echo "$(( 1 + $(echo 2) ))" $(( ${undefined:-7} )) $(( "3" + 1 ))
## STDOUT:
3 7 4
## END

#### 148: times >/dev/null; echo $?; hash -r; echo $?; true; : arg; echo $?
times >/dev/null; echo $?; hash -r; echo $?; true; : arg; echo $?
## STDOUT:
0
0
0
## END

#### 151: trap '' INT; trap; trap - INT; trap 'echo x' EXIT; trap -p; trap - EXI
trap '' INT; trap; trap - INT; trap 'echo x' EXIT; trap -p; trap - EXIT
## STDOUT:
trap -- '' SIGINT
trap -- 'echo x' EXIT
## END

#### 153: x=10; f() { local x=$x; x=$((x+1)); echo $x; }; f; echo $x
x=10; f() { local x=$x; x=$((x+1)); echo $x; }; f; echo $x
## STDOUT:
11
10
## END

#### 154: f() { local a=(1 2) b; b=("${a[@]}" 3); echo ${#b[@]}; }; f; echo "[${
f() { local a=(1 2) b; b=("${a[@]}" 3); echo ${#b[@]}; }; f; echo "[${a[@]-}]"
## STDOUT:
3
[]
## END

#### 155: f() { echo $1; shift; [ $# -gt 0 ] && f "$@"; }; f a b c
f() { echo $1; shift; [ $# -gt 0 ] && f "$@"; }; f a b c
## STDOUT:
a
b
c
## END
## status: 1

#### 157: export A=1 B; B=2; env | grep -E '^[AB]=' | sort; export -n A; env | g
export A=1 B; B=2; env | grep -E '^[AB]=' | sort; export -n A; env | grep -c '^A='
## STDOUT:
A=1
B=2
0
## END
## status: 1

#### 158: echo a\
echo a\
b; echo "c\
d"; echo 'e\
f'
## STDOUT:
ab
cd
e\
f
## END

#### 159: # comment
# comment
echo a # trailing
echo b#notcomment
## STDOUT:
a
b#notcomment
## END

#### 160: x=a;y=b;echo $x$y;{ echo g;};(echo s)
x=a;y=b;echo $x$y;{ echo g;};(echo s)
## STDOUT:
ab
g
s
## END

#### 161: if [ 1 = 1 ] && [ 2 = 2 ] || [ 3 = 4 ]; then echo yes; fi; true && fal
if [ 1 = 1 ] && [ 2 = 2 ] || [ 3 = 4 ]; then echo yes; fi; true && false || echo c; false || false; echo $?
## STDOUT:
yes
c
1
## END

#### 162: echo "${x:-$(echo def)}" "${x:-${y:-nested}}" "${x:-$((1+2))}"
echo "${x:-$(echo def)}" "${x:-${y:-nested}}" "${x:-$((1+2))}"
## STDOUT:
def nested 3
## END

#### 163: a=" x "; echo "[${a# }]" "[${a% }]" "[${a// /_}]"; b=aaa; echo ${b/a/b
a=" x "; echo "[${a# }]" "[${a% }]" "[${a// /_}]"; b=aaa; echo ${b/a/b} ${b//a/b} ${b/#a/b} ${b/%a/b}
## STDOUT:
[x ] [ x] [_x_]
baa bbb baa aab
## END

#### 164: p=/a/b/c; echo ${p//\//:} "${p/\/a/X}" ${p/b*/Z}
p=/a/b/c; echo ${p//\//:} "${p/\/a/X}" ${p/b*/Z}
## STDOUT:
:a:b:c X/b/c /a/Z
## END

#### 165: v="hello world"; echo ${v:6} ${v:0:5} ${v: -5:3} ${#v} ${v%% *} ${v#* 
v="hello world"; echo ${v:6} ${v:0:5} ${v: -5:3} ${#v} ${v%% *} ${v#* }
## STDOUT:
world hello wor 11 hello world
## END

#### 166: unset u; echo ${u:-} "[${u:-}]" ${#u}; e=''; echo ${#e} ${e:-empty} ${
unset u; echo ${u:-} "[${u:-}]" ${#u}; e=''; echo ${#e} ${e:-empty} ${e-notunset}
## STDOUT:
[] 0
0 empty
## END

#### 167: echo ${HOME:+set} ${NOPE:+set} ${#HOME} | sed 's/[0-9]*$/N/'
echo ${HOME:+set} ${NOPE:+set} ${#HOME} | sed 's/[0-9]*$/N/'
## STDOUT:
set N
## END

#### 168: printf '%s\n' "a b" c | while IFS= read -r line; do echo "<$line>"; do
printf '%s\n' "a b" c | while IFS= read -r line; do echo "<$line>"; done
## STDOUT:
<a b>
<c>
## END

#### 169: printf ' lead\ttab \n' | { IFS= read -r l; echo "[$l]"; }; printf ' le
printf '  lead\ttab  \n' | { IFS= read -r l; echo "[$l]"; }; printf '  lead  \n' | { read l; echo "[$l]"; }
## STDOUT:
[  lead	tab  ]
[lead]
## END

#### 170: printf 'a\\\nb\n' | { read l; echo "[$l]"; }; printf 'a b\\ c d\n' | {
printf 'a\\\nb\n' | { read l; echo "[$l]"; }; printf 'a b\\ c d\n' | { read x y z; echo "[$x][$y][$z]"; }
## STDOUT:
[ab]
[a][b c][d]
## END

#### 171: printf 'x\0y' | { read -d '' v; echo "$? [$v]"; }; printf 'a;b;c' | { 
printf 'x\0y' | { read -d '' v; echo "$? [$v]"; }; printf 'a;b;c' | { IFS=';' read -ra f; echo ${#f[@]}; }
## STDOUT:
0 [x]
3
## END

#### 172: echo -e '1\n2\n3' | { read a; read b; echo $a $b; cat; }
echo -e '1\n2\n3' | { read a; read b; echo $a $b; cat; }
## STDOUT:
1 2
3
## END

#### 173: shift 5; echo $?; set -- a; shift; shift; echo $?
shift 5; echo $?; set -- a; shift; shift; echo $?
## STDOUT:
1
1
## END

#### 174: set -- -x; echo "$1"; set -- --; echo $#; set a b; echo $2; set -; ech
set -- -x; echo "$1"; set -- --; echo $#; set a b; echo $2; set -; echo $1
## STDOUT:
-x
1
b
a
## END

#### 175: set -o | grep -E '^(errexit|nounset)'; set -eu; set -o | grep -E '^(er
set -o | grep -E '^(errexit|nounset)'; set -eu; set -o | grep -E '^(errexit|nounset)'; set +e; echo $-| tr -d hB
## STDOUT:
errexit        	off
nounset        	off
errexit        	on
nounset        	on
uc
## END

#### 176: shopt -q extglob; echo $?; shopt -s extglob; shopt -q extglob; echo $?
shopt -q extglob; echo $?; shopt -s extglob; shopt -q extglob; echo $?; shopt extglob nullglob
## STDOUT:
1
0
extglob             	on
nullglob            	off
## END
## status: 1

#### 177: let "x = 5 + 3" "y = x * 2"; echo $x $y; let 0; echo $?; let 1; echo $
let "x = 5 + 3" "y = x * 2"; echo $x $y; let 0; echo $?; let 1; echo $?
## STDOUT:
8 16
1
0
## END

#### 178: alias ll='ls -l'; alias ll; alias | grep -c ll; unalias ll; alias ll 2
alias ll='ls -l'; alias ll; alias | grep -c ll; unalias ll; alias ll 2>/dev/null; echo $?
## STDOUT:
alias ll='ls -l'
1
1
## END

#### 179: pushd /tmp >/dev/null; pushd /usr >/dev/null; dirs; popd >/dev/null; p
pushd /tmp >/dev/null; pushd /usr >/dev/null; dirs; popd >/dev/null; pwd; popd >/dev/null; dirs | grep -c .
## STDOUT:
/usr /tmp ~
/tmp
1
## END

#### 180: exec echo replaced; echo not reached
exec echo replaced; echo not reached
## STDOUT:
replaced
## END

#### 181: (exec true); echo $?; (exec false); echo $?; (exec nonexistent-cmd 2>/
(exec true); echo $?; (exec false); echo $?; (exec nonexistent-cmd 2>/dev/null); echo $?
## STDOUT:
0
1
127
## END

#### 182: x=$(exec echo hi); echo $x; echo a | exec cat
x=$(exec echo hi); echo $x; echo a | exec cat
## STDOUT:
hi
a
## END

#### 183: f() { echo "args: $@"; }; f "$@"; g() { f "$@"; }; g 1 "2 3"; set -- "
f() { echo "args: $@"; }; f "$@"; g() { f "$@"; }; g 1 "2 3"; set -- "a b"; g "$@" c
## STDOUT:
args: 
args: 1 2 3
args: a b c
## END

#### 184: echo "${@:-none}" "${1:-none}" "${*:+some}"
echo "${@:-none}" "${1:-none}" "${*:+some}"
## STDOUT:
none none 
## END

#### 185: echo "$#: $1 | $2 | $3"; echo "${10-ten}" "${2%2}"
echo "$#: $1 | $2 | $3"; echo "${10-ten}" "${2%2}"
## STDOUT:
0:  |  | 
ten 
## END

#### 186: IFS=x; a=1x2x3; for i in $a; do echo $i; done; unset IFS; for i in $a;
IFS=x; a=1x2x3; for i in $a; do echo $i; done; unset IFS; for i in $a; do echo $i; done
## STDOUT:
1
2
3
1x2x3
## END

#### 187: IFS=:; set -- a b c; echo "$*"; x="$*"; echo $x; y=$*; echo "$y"; IFS=
IFS=:; set -- a b c; echo "$*"; x="$*"; echo $x; y=$*; echo "$y"; IFS=; echo "$*"; unset IFS; echo "$*"
## STDOUT:
a:b:c
a b c
a:b:c
abc
a b c
## END

#### 188: set -- 'a b' 'c d'; x=$@; echo "$x"; y="$@"; echo "$y"; for i in $@; d
set -- 'a b' 'c d'; x=$@; echo "$x"; y="$@"; echo "$y"; for i in $@; do echo $i; done | wc -l
## STDOUT:
a b c d
a b c d
4
## END

#### 189: echo "a$(printf 'b\nc')d"; echo a$(printf 'b\nc')d; x="$(printf 'tr\n\
echo "a$(printf 'b\nc')d"; echo a$(printf 'b\nc')d; x="$(printf 'tr\n\n')"; echo "${#x}"
## STDOUT:
ab
cd
ab cd
2
## END

#### 190: echo `echo a``echo b` "`echo "c d"`"
echo `echo a``echo b` "`echo "c d"`"
## STDOUT:
ab c d
## END

#### 194: while read -r a b; do echo "$b $a"; done < <(printf '1 2\n3 4\n')
while read -r a b; do echo "$b $a"; done < <(printf '1 2\n3 4\n')
## STDOUT:
2 1
4 3
## END

#### 195: echo ${UID:+uid} ${EUID:+euid} ${PWD##*/}
echo ${UID:+uid} ${EUID:+euid} ${PWD##*/}
## STDOUT:
uid euid work
## END

#### 196: x=(a b); echo $x ${x} "${x[@]}" ${#x}; y=scalar; echo ${y[0]} ${y[@]} 
x=(a b); echo $x ${x} "${x[@]}" ${#x}; y=scalar; echo ${y[0]} ${y[@]} ${#y[@]}
## STDOUT:
a a a b 1
scalar scalar 1
## END

#### 197: a=([2]=x [0]=y z); echo ${a[@]} ${!a[@]}; a=(1 2); a+=([5]=6); echo ${
a=([2]=x [0]=y z); echo ${a[@]} ${!a[@]}; a=(1 2); a+=([5]=6); echo ${!a[@]}
## STDOUT:
y z x 0 1 2
0 1 5
## END

#### 198: a=(a b c); unset 'a[0]'; echo ${a[@]:0:1} ${#a[@]}; echo "${a[@]:1}"; 
a=(a b c); unset 'a[0]'; echo ${a[@]:0:1} ${#a[@]}; echo "${a[@]:1}"; a[10]=z; echo ${a[@]: -1}
## STDOUT:
b 2
b c
z
## END

#### 199: str=abc; for ((i=0; i<${#str}; i++)); do printf '%s-' "${str:i:1}"; do
str=abc; for ((i=0; i<${#str}; i++)); do printf '%s-' "${str:i:1}"; done; echo
## STDOUT:
a-b-c-
## END

#### 200: n=3; while ((n--)); do echo $n; done; for ((;;)); do break; done; echo
n=3; while ((n--)); do echo $n; done; for ((;;)); do break; done; echo done
## STDOUT:
2
1
0
done
## END

#### 201: [[ $(echo a) == a ]] && echo ok; [[ -n $(true) ]] || echo empty; [[ "x
[[ $(echo a) == a ]] && echo ok; [[ -n $(true) ]] || echo empty; [[ "x" ]] && echo str; [[ ! "" ]] && echo not
## STDOUT:
ok
empty
str
not
## END

#### 202: v=abc123; [[ $v =~ ([a-z]+)([0-9]+) ]]; echo ${BASH_REMATCH[1]} ${BASH
v=abc123; [[ $v =~ ([a-z]+)([0-9]+) ]]; echo ${BASH_REMATCH[1]} ${BASH_REMATCH[2]} ${#BASH_REMATCH[@]}; [[ x =~ y ]]; echo $? ${#BASH_REMATCH[@]}
## STDOUT:
abc 123 3
1 0
## END

#### 203: re='^[0-9]+$'; [[ 123 =~ $re ]] && echo num; [[ 12a =~ $re ]] || echo 
re='^[0-9]+$'; [[ 123 =~ $re ]] && echo num; [[ 12a =~ $re ]] || echo notnum; [[ "a.c" =~ a"."c ]] && echo lit; [[ abc =~ a"."c ]] || echo nolit
## STDOUT:
num
notnum
lit
nolit
## END

#### 204: [[ a == [a-c] ]] && echo 1; [[ ab == a? ]] && echo 2; x='a?'; [[ ab ==
[[ a == [a-c] ]] && echo 1; [[ ab == a? ]] && echo 2; x='a?'; [[ ab == $x ]] && echo 3; [[ ab == "$x" ]] || echo 4
## STDOUT:
1
2
3
4
## END

#### 205: [[ -v HOME ]] && echo set; [[ -v nope ]] || echo unset; a=(1); [[ -v a
[[ -v HOME ]] && echo set; [[ -v nope ]] || echo unset; a=(1); [[ -v a[0] ]] && echo el; [[ -v a[5] ]] || echo noel
## STDOUT:
set
unset
el
noel
## END

#### 206: [ "a b" = "a b" ] && echo 1; [ a != b ] && echo 2; [ 1 -eq 1 -a 2 -eq 
[ "a b" = "a b" ] && echo 1; [ a != b ] && echo 2; [ 1 -eq 1 -a 2 -eq 2 ] && echo 3; [ \( a = a \) ] && echo 4; [ ]; echo $?; [ a ]; echo $?
## STDOUT:
1
2
3
4
1
0
## END

#### 207: [ 1 -eq a ] 2>/dev/null; echo $?; [ a b c d e ] 2>/dev/null; echo $?; 
[ 1 -eq a ] 2>/dev/null; echo $?; [ a b c d e ] 2>/dev/null; echo $?; test; echo $?; [ -n ]; echo $?; [ ! ]; echo $?
## STDOUT:
2
2
1
0
0
## END

#### 209: true && { echo a; false; } || echo b; false && echo c; echo $?
true && { echo a; false; } || echo b; false && echo c; echo $?
## STDOUT:
a
b
1
## END

#### 210: x=1; f() { x=2; return 0; echo no; }; f && echo $x
x=1; f() { x=2; return 0; echo no; }; f && echo $x
## STDOUT:
2
## END

#### 211: f() { local IFS=,; echo "$*"; }; f a b c; f2() { IFS=- ; echo "$*"; };
f() { local IFS=,; echo "$*"; }; f a b c; f2() { IFS=- ; echo "$*"; }; f2 a b; echo "$*" | wc -c
## STDOUT:
a,b,c
a-b
1
## END

#### 212: a="x y"; b=$a; c="$a"; echo "$b" "$c"; d=$a\ z; echo "$d"; e=${a}z; ec
a="x y"; b=$a; c="$a"; echo "$b" "$c"; d=$a\ z; echo "$d"; e=${a}z; echo "$e"
## STDOUT:
x y x y
x y z
x yz
## END

#### 213: cd /; echo /et[c]; echo /nonexist*; echo "/et"c* | wc -w
cd /; echo /et[c]; echo /nonexist*; echo "/et"c*  | wc -w
## STDOUT:
/etc
/nonexist*
1
## END

#### 214: touch 'a b' c; for f in *; do echo "<$f>"; done; x=*; echo $x; echo "$
touch 'a b' c; for f in *; do echo "<$f>"; done; x=*; echo $x; echo "$x"; y='a*'; echo $y
## STDOUT:
<a b>
<c>
a b c
*
a b
## END

#### 215: touch a b; echo [ab] [!a] [a-b] ? "?" \? ; echo [; echo ]; echo a[; ec
touch a b; echo [ab] [!a] [a-b] ? "?" \? ; echo [; echo ]; echo a[; echo [a
## STDOUT:
a b b a b a b ? ?
[
]
a[
[a
## END

#### 216: echo ${x=${y:-inner}} $x; echo ${a:-${b:-${c:-deep}}}
echo ${x=${y:-inner}} $x; echo ${a:-${b:-${c:-deep}}}
## STDOUT:
inner inner
deep
## END

#### 217: x=abc; y=${x/b/"$x"}; echo $y; z=${x//[ac]/_}; echo $z; echo ${x/?/Q} 
x=abc; y=${x/b/"$x"}; echo $y; z=${x//[ac]/_}; echo $z; echo ${x/?/Q} ${x/*/Q} ${x//?/Q}
## STDOUT:
aabcc
_b_
Qbc Q QQQ
## END

#### 218: echo $(echo $(echo $(echo deep))); echo "$(echo "$(echo "q u o t e")")
echo $(echo $(echo $(echo deep))); echo "$(echo "$(echo "q u o t e")")"
## STDOUT:
deep
q u o t e
## END

#### 219: echo $(case a in a) echo in-case;; esac); echo $( (echo sub) ); echo $
echo $(case a in a) echo in-case;; esac); echo $( (echo sub) ); echo $(( 1 + (2 * 3) ))
## STDOUT:
in-case
sub
7
## END

#### 220: x=$( echo a; ( echo b ) ); echo $x; echo $(echo a | (cat; echo b))
x=$( echo a; ( echo b ) ); echo $x; echo $(echo a | (cat; echo b))
## STDOUT:
a b
a b
## END

#### 221: exit_in_func() { exit 4; }; exit_in_func; echo no
exit_in_func() { exit 4; }; exit_in_func; echo no
## stdout:
## status: 4

#### 222: (exit 2) || echo "failed $?"; (echo sub; exit 1) && echo no; echo end
(exit 2) || echo "failed $?"; (echo sub; exit 1) && echo no; echo end
## STDOUT:
failed 2
sub
end
## END

#### 223: set -e; f() { return 1; }; f || echo handled; if f; then :; else echo 
set -e; f() { return 1; }; f || echo handled; if f; then :; else echo else; fi; f; echo no
## STDOUT:
handled
else
## END
## status: 1

#### 224: set -e; false | true; echo pipe-ok; true | false; echo no
set -e; false | true; echo pipe-ok; true | false; echo no
## STDOUT:
pipe-ok
## END
## status: 1

#### 225: set -e; for i in 1 2; do [ $i = 1 ] && continue; echo $i; done; while 
set -e; for i in 1 2; do [ $i = 1 ] && continue; echo $i; done; while false; do :; done; echo ok; [ a = b ]; echo no
## STDOUT:
2
ok
## END
## status: 1

#### 226: set -e; trap 'echo err-trap' ERR; false; echo no
set -e; trap 'echo err-trap' ERR; false; echo no
## STDOUT:
err-trap
## END
## status: 1

#### 227: trap 'echo err $?' ERR; false; (exit 3); echo ok; if false; then :; fi
trap 'echo err $?' ERR; false; (exit 3); echo ok; if false; then :; fi; false || true
## STDOUT:
err 1
err 3
ok
## END

#### 228: echo ${1:?no arg} ; f() { : "${1:?need arg}"; echo no; }; (f) 2>/dev/n
echo ${1:?no arg} ; f() { : "${1:?need arg}"; echo no; }; (f) 2>/dev/null; echo "st=$?"
## stdout:
## status: 127

#### 229: x=5; declare -p x; a=(1 "2 3"); declare -p a; declare -A h=([k]=v); de
x=5; declare -p x; a=(1 "2 3"); declare -p a; declare -A h=([k]=v); declare -p h; declare -p nope 2>/dev/null; echo $?
## STDOUT:
declare -- x="5"
declare -a a=([0]="1" [1]="2 3")
declare -A h=([k]="v" )
1
## END

#### 230: declare -f nofunc; echo $?; f() { :; }; declare -F f; declare -f f >/d
declare -f nofunc; echo $?; f() { :; }; declare -F f; declare -f f >/dev/null; echo $?
## STDOUT:
1
f
0
## END

#### 231: typeset -i t=3; t=t+1; echo $t; local x 2>/dev/null; echo $?
typeset -i t=3; t=t+1; echo $t; local x 2>/dev/null; echo $?
## STDOUT:
4
1
## END

#### 232: printf '%*d|%-*d|\n' 4 1 4 2; printf '%.*f\n' 1 3.14159
printf '%*d|%-*d|\n' 4 1 4 2; printf '%.*f\n' 1 3.14159
## STDOUT:
   1|2   |
3.1
## END

#### 233: printf '%s %s\n' 1 2 3 4 5; printf '%d\n'; printf '[%s]\n'; printf '%s
printf '%s %s\n' 1 2 3 4 5; printf '%d\n'; printf '[%s]\n'; printf '%s\n' ''; printf '\x41\101\n\\\n'; printf 'a%%b\n'
## STDOUT:
1 2
3 4
5 
0
[]

AA
\
a%b
## END

#### 234: printf '%d\n' abc 2>/dev/null; echo $?; printf '%d\n' 3x 2>/dev/null; 
printf '%d\n' abc 2>/dev/null; echo $?; printf '%d\n' 3x 2>/dev/null; echo $?; printf '%+d % d %+d\n' 1 2 -3
## STDOUT:
0
1
3
1
+1  2 -3
## END

#### 235: printf '%10.3f|%-10.2e|%G\n' 3.14159 31415.9 0.00001234; printf '%#x %
printf '%10.3f|%-10.2e|%G\n' 3.14159 31415.9 0.00001234; printf '%#x %#o %x\n' 255 8 -1
## STDOUT:
     3.142|3.14e+04  |1.234E-05
0xff 010 ffffffffffffffff
## END

#### 236: printf '%q ' 'a b' "it's" '' 'x$y' 'a*b' plain; echo; printf '%b' 'a\n
printf '%q ' 'a b' "it's" '' 'x$y' 'a*b' plain; echo; printf '%b' 'a\nb\c ignored'; echo
## STDOUT:
a\ b it\'s '' x\$y a\*b plain 
a
b
## END
