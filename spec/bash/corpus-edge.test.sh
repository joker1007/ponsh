# Edge cases of expansion, redirection, options, traps and builtins.
#
# Each case was written to probe one corner of the language; what it expects is what
# bash 5.3 printed. The number in a name only tells the cases apart.

## dialect: bash

#### 000: x=1; f() { echo $x; }; x=2 f; echo $x; x=3 eval 'echo $x'; echo $x; x=
x=1; f() { echo $x; }; x=2 f; echo $x; x=3 eval 'echo $x'; echo $x; x=4 : ; echo $x
## STDOUT:
2
1
3
1
1
## END

#### 001: f() { local x=inner; unset x; echo "[${x-unset}]"; }; x=outer; f; echo
f() { local x=inner; unset x; echo "[${x-unset}]"; }; x=outer; f; echo $x
## STDOUT:
[unset]
outer
## END

#### 002: f() { x=global; }; g() { local x=local; f; echo $x; }; g; echo "[${x-u
f() { x=global; }; g() { local x=local; f; echo $x; }; g; echo "[${x-unset}]"
## STDOUT:
global
[unset]
## END

#### 003: a=1; b=$((a+=1, a*2)); echo $a $b; c=$(( (a=5) + a )); echo $c
a=1; b=$((a+=1, a*2)); echo $a $b; c=$(( (a=5) + a )); echo $c
## STDOUT:
2 4
10
## END

#### 004: echo "$((08))" 2>&1 | grep -c .; echo $((8#17)) $((36#z)) $((0xff)) $(
echo "$((08))" 2>&1 | grep -c .; echo $((8#17)) $((36#z)) $((0xff)) $((0XA))
## STDOUT:
0
15 35 255 10
## END

#### 005: x=5; echo $((x<<2)) $((x>>1)) $((-x>>1)) $((x==5&&x!=4)) $((x<=5)) $((
x=5; echo $((x<<2)) $((x>>1)) $((-x>>1)) $((x==5&&x!=4)) $((x<=5)) $((x>=6)) $((x%3)) $((x**0))
## STDOUT:
20 2 -3 1 1 0 2 1
## END

#### 006: i=5; ((i%2)) && echo odd; ((i==5)) && echo five; ((0)) || echo zero; (
i=5; ((i%2)) && echo odd; ((i==5)) && echo five; ((0)) || echo zero; (( i = 0 )); echo $? $i
## STDOUT:
odd
five
zero
1 0
## END

#### 007: declare -a a; a[2]=x; echo ${#a[@]} "${a[0]-unset}" ${a[2]}; a[${#a[@]
declare -a a; a[2]=x; echo ${#a[@]} "${a[0]-unset}" ${a[2]}; a[${#a[@]}]=y; echo ${!a[@]}
## STDOUT:
1 unset x
1 2
## END

#### 008: a=(a b c d); echo ${a[@]:(-2)} ${a[@]:1:1} "${a[*]:2}"; IFS=-; echo "$
a=(a b c d); echo ${a[@]:(-2)} ${a[@]:1:1} "${a[*]:2}"; IFS=-; echo "${a[*]}" "${a[*]:1:2}"
## STDOUT:
c d b c d
a-b-c-d b-c
## END

#### 009: a=(one two three); echo ${#a} ${#a[0]} ${#a[2]} ${a[1]:1} ${a[@]:0:1};
a=(one two three); echo ${#a} ${#a[0]} ${#a[2]} ${a[1]:1} ${a[@]:0:1}; echo "${a[@]#t}" "${a[@]%e}"
## STDOUT:
3 3 5 wo one
one wo hree on two thre
## END

#### 010: a=(1 2 3); for x in "${a[@]}"; do a+=("$x$x"); done; echo ${a[@]}
a=(1 2 3); for x in "${a[@]}"; do a+=("$x$x"); done; echo ${a[@]}
## STDOUT:
1 2 3 11 22 33
## END

#### 011: a=(); echo "${a[@]:-empty}" "${#a[@]}"; a=(""); echo "${a[@]:-empty}" 
a=(); echo "${a[@]:-empty}" "${#a[@]}"; a=(""); echo "${a[@]:-empty}" "${#a[@]}"; a=("" ""); echo "[${a[@]:-empty}]"
## STDOUT:
empty 0
empty 1
[ ]
## END

#### 012: declare -A m; m["a b"]=1; m[c]=2; for k in "${!m[@]}"; do echo "[$k]";
declare -A m; m["a b"]=1; m[c]=2; for k in "${!m[@]}"; do echo "[$k]"; done | sort; echo "${m[a b]}" "${m["a b"]}"
## STDOUT:
[a b]
[c]
1 1
## END

#### 013: declare -A m=([x]=1); k=x; echo ${m[$k]} ${m["$k"]}; m[$k]+=2; echo ${
declare -A m=([x]=1); k=x; echo ${m[$k]} ${m["$k"]}; m[$k]+=2; echo ${m[x]}; ((m[x]++)); echo ${m[x]}; [[ -v m[x] ]] && echo has; [[ -v m[y] ]] || echo hasnt
## STDOUT:
1 1
12
13
has
hasnt
## END

#### 014: declare -A m; m[1]=a; m[01]=b; echo ${#m[@]}; declare -a n; n[1]=a; n[
declare -A m; m[1]=a; m[01]=b; echo ${#m[@]}; declare -a n; n[1]=a; n[01]=b; echo ${#n[@]} ${n[1]}
## STDOUT:
2
1 b
## END

#### 015: x="a b c"; set -- $x; echo $#; set -- "$x"; echo $#; y=$x; set -- $y; 
x="a b c"; set -- $x; echo $#; set -- "$x"; echo $#; y=$x; set -- $y; echo $#
## STDOUT:
3
1
3
## END

#### 016: x=; set -- $x; echo $#; set -- "$x"; echo $#; set -- a "" b; echo $#; 
x=; set -- $x; echo $#; set -- "$x"; echo $#; set -- a "" b; echo $#; set -- a $x b; echo $#
## STDOUT:
0
1
3
2
## END

#### 017: IFS=,; x="a,,b,"; set -- $x; echo $# "[$1][$2][$3]"; x=",a"; set -- $x
IFS=,; x="a,,b,"; set -- $x; echo $# "[$1][$2][$3]"; x=",a"; set -- $x; echo $#
## STDOUT:
3 [a][][b]
2
## END

#### 018: IFS=' ,'; x="a , b,c ,, d"; set -- $x; echo $#; for a; do echo "[$a]";
IFS=' ,'; x="a , b,c ,, d"; set -- $x; echo $#; for a; do echo "[$a]"; done
## STDOUT:
5
[a]
[b]
[c]
[]
[d]
## END

#### 019: unset IFS; x=$(printf 'a\tb\nc'); set -- $x; echo $#; IFS=$'\n'; set -
unset IFS; x=$(printf 'a\tb\nc'); set -- $x; echo $#; IFS=$'\n'; set -- $x; echo $# "[$1]"
## STDOUT:
3
2 [a	b]
## END

#### 020: x='a b'; y="$x"' c'; echo "$y"; z=$x' c'; echo "$z"; echo $x"q"$x
x='a b'; y="$x"' c'; echo "$y"; z=$x' c'; echo "$z"; echo $x"q"$x
## STDOUT:
a b c
a b c
a bqa b
## END

#### 021: echo a{b,c}d{e,f} {a,b}{,x} {1..3}{a,b} {a,b,} {} {a} a{,}b {1..1} {3.
echo a{b,c}d{e,f} {a,b}{,x} {1..3}{a,b} {a,b,} {} {a} a{,}b {1..1} {3..1} {a..c..2} {-2..2}
## STDOUT:
abde abdf acde acdf a ax b bx 1a 1b 2a 2b 3a 3b a b {} {a} ab ab 1 3 2 1 a c -2 -1 0 1 2
## END

#### 022: echo {a,b}$HOME | sed "s|$HOME|H|g"; x=1; echo {$x,2} "{a,b}" '{a,b}' 
echo {a,b}$HOME | sed "s|$HOME|H|g"; x=1; echo {$x,2} "{a,b}" '{a,b}' \{a,b} {a\,b}; echo ${x}{a,b}
## STDOUT:
aH bH
1 2 {a,b} {a,b} {a,b} {a,b}
1a 1b
## END

#### 023: echo ~root | grep -c /; echo ~nonexistentuser99; x=a:~:b; echo "$x" | 
echo ~root | grep -c /; echo ~nonexistentuser99; x=a:~:b; echo "$x" | sed "s|$HOME|H|g"; PATH2=~/bin:~/sbin; echo $PATH2 | sed "s|$HOME|H|g"
## STDOUT:
1
~nonexistentuser99
a:H:b
H/bin:H/sbin
## END

#### 024: cd /tmp && echo ~+ ; cd / && echo ~- ; echo ~/ | sed "s|$HOME|H|"
cd /tmp && echo ~+ ; cd / && echo ~- ; echo ~/ | sed "s|$HOME|H|"
## STDOUT:
/tmp
/tmp
H/
## END

#### 025: f() { return $1; }; f 0 && echo zero; f 1 || echo one; f 255; echo $?;
f() { return $1; }; f 0 && echo zero; f 1 || echo one; f 255; echo $?; f 256; echo $?; f 300; echo $?
## STDOUT:
zero
one
255
0
44
## END

#### 027: true; echo $? $?; false; x=$?; echo $x $?; false || echo $?; ! false; 
true; echo $? $?; false; x=$?; echo $x $?; false || echo $?; ! false; echo $?
## STDOUT:
0 0
1 0
1
0
## END

#### 028: if false; then echo a; elif true; then echo b; fi; echo $?; if false; 
if false; then echo a; elif true; then echo b; fi; echo $?; if false; then :; else false; fi; echo $?
## STDOUT:
b
0
1
## END

#### 029: while read -r line; do echo "[$line]"; done <<'EOF'
while read -r line; do echo "[$line]"; done <<'EOF'
 a  b 
\n
EOF
## STDOUT:
[a  b]
[\n]
## END

#### 030: cat <<EOF | tr a-z A-Z
cat <<EOF | tr a-z A-Z
piped heredoc
EOF
cat <<EOF > hf; cat hf
to file
EOF
## STDOUT:
PIPED HEREDOC
to file
## END

#### 031: x=val; cat <<EOF
x=val; cat <<EOF
"quoted" 'single' ${x} $x \$x \\ `echo cmd`
  indented
EOF
## STDOUT:
"quoted" 'single' val val $x \ cmd
  indented
## END

#### 032: cat <<EOF
cat <<EOF
line1 \
continued
EOF
cat <<'EOF'
line1 \
not continued
EOF
## STDOUT:
line1 continued
line1 \
not continued
## END

#### 033: cat <<-EOF
cat <<-EOF
		two tabs
	one $(echo tab)
EOF
cat <<"EOF"
$nothing
EOF
## STDOUT:
two tabs
one tab
$nothing
## END

#### 034: f() { cat; }; f <<EOF
f() { cat; }; f <<EOF
in func
EOF
g() { cat <<EOF
body $1
EOF
}; g arg
## STDOUT:
in func
body arg
## END

#### 035: echo one; cat <<A; echo two; cat <<B
echo one; cat <<A; echo two; cat <<B
a
A
b
B
echo three
## STDOUT:
one
a
two
b
three
## END

#### 036: exec 3<<EOF
exec 3<<EOF
fd3 content
EOF
cat <&3; exec 3<&-
## STDOUT:
fd3 content
## END

#### 037: echo a >f1; echo b >f2; cat f1 f2 >f3 2>&1; cat <f3 >f4; cat f4; >f5; 
echo a >f1; echo b >f2; cat f1 f2 >f3 2>&1; cat <f3 >f4; cat f4; >f5; [ -f f5 ] && echo created; 2>f6 ls /nonexistent; [ -s f6 ] && echo err
## STDOUT:
a
b
created
err
## END

#### 038: echo x 3>&1 1>&2 2>&3 | cat; { echo out; echo err >&2; } 3>&1 1>&2 2>&
echo x 3>&1 1>&2 2>&3 | cat; { echo out; echo err >&2; } 3>&1 1>&2 2>&3 | sed 's/^/piped:/'
## STDOUT:
piped:err
## END

#### 039: exec 5>&1; echo via5 >&5; exec 5>&-; echo x >&5; echo $?
exec 5>&1; echo via5 >&5; exec 5>&-; echo x >&5; echo $?
## STDOUT:
via5
1
## END

#### 040: echo a > f; exec 6<f; read x <&6; echo $x; exec 6<&-; { read y; echo $
echo a > f; exec 6<f; read x <&6; echo $x; exec 6<&-; { read y; echo $y; } < f; read z < f; echo $z
## STDOUT:
a
a
a
## END

#### 041: echo hello > f; cat < f > g; cat g; cat 0<f; echo n 1>h; cat h; : >| h
echo hello > f; cat < f > g; cat g; cat 0<f; echo n 1>h; cat h; : >| h; wc -c < h
## STDOUT:
hello
hello
n
0
## END

#### 042: ls /nonexistent 2>&1 >/dev/null | wc -l; ls /nonexistent >/dev/null 2>
ls /nonexistent 2>&1 >/dev/null | wc -l; ls /nonexistent >/dev/null 2>&1 | wc -l
## STDOUT:
1
0
## END

#### 043: { echo a; echo b >&2; } 2>/dev/null; ( echo c; echo d >&2 ) 2>/dev/nul
{ echo a; echo b >&2; } 2>/dev/null; ( echo c; echo d >&2 ) 2>/dev/null; f() { echo e >&2; }; f 2>/dev/null; echo done
## STDOUT:
a
c
done
## END

#### 044: for i in 1 2; do echo $i; done > loop.out; cat loop.out; while read x;
for i in 1 2; do echo $i; done > loop.out; cat loop.out; while read x; do echo "r$x"; done < loop.out; if true; then echo if; fi > if.out; cat if.out
## STDOUT:
1
2
r1
r2
if
## END

#### 045: { echo first; } >> app; { echo second; } >> app; cat app; case x in x)
{ echo first; } >> app; { echo second; } >> app; cat app; case x in x) echo c;; esac > cf; cat cf
## STDOUT:
first
second
c
## END

#### 046: x=$(echo out; echo err >&2) 2>/dev/null; echo "[$x]"; y=$(echo a 2>&1 
x=$(echo out; echo err >&2) 2>/dev/null; echo "[$x]"; y=$(echo a 2>&1 >/dev/null); echo "[$y]"
## STDOUT:
[out]
[]
## END

#### 047: echo "{var}" ; exec {fd}>fdfile; echo hi >&$fd; exec {fd}>&-; cat fdfi
echo "{var}" ; exec {fd}>fdfile; echo hi >&$fd; exec {fd}>&-; cat fdfile; [ $fd -ge 10 ] && echo high
## STDOUT:
{var}
hi
high
## END

#### 048: set -e; f() { false; return 0; }; f; echo no
set -e; f() { false; return 0; }; f; echo no
## stdout:
## status: 1

#### 049: set -e; f() { false || return 0; echo x; }; f; echo ok; g() { if false
set -e; f() { false || return 0; echo x; }; f; echo ok; g() { if false; then :; fi; }; g; echo ok2
## STDOUT:
ok
ok2
## END

#### 050: set -e; (false; echo no); echo "after $?"
set -e; (false; echo no); echo "after $?"
## stdout:
## status: 1

#### 051: set -e; { false; echo no; }; echo no2
set -e; { false; echo no; }; echo no2
## stdout:
## status: 1

#### 052: set -e; x=$(true; false; echo sub); echo "[$x]"; y=$(set -e; false; ec
set -e; x=$(true; false; echo sub); echo "[$x]"; y=$(set -e; false; echo no); echo no
## STDOUT:
[sub]
## END
## status: 1

#### 053: set -e; false && echo no; echo ok; true && false; echo no
set -e; false && echo no; echo ok; true && false; echo no
## STDOUT:
ok
## END
## status: 1

#### 054: set -e; ! true; echo ok; f() { ! true; }; f; echo ok2
set -e; ! true; echo ok; f() { ! true; }; f; echo ok2
## STDOUT:
ok
## END
## status: 1

#### 055: set -e; until true; do :; done; while false; do :; done; case x in y) 
set -e; until true; do :; done; while false; do :; done; case x in y) ;; esac; echo ok; [[ a == b ]]; echo no
## STDOUT:
ok
## END
## status: 1

#### 056: set -e; echo a | grep -q b; echo no
set -e; echo a | grep -q b; echo no
## stdout:
## status: 1

#### 057: set -e; (( 0 )); echo no
set -e; (( 0 )); echo no
## stdout:
## status: 1

#### 058: set -e; (( 1 )); let "x=0" || true; echo ok; x=$((0)); echo ok2
set -e; (( 1 )); let "x=0" || true; echo ok; x=$((0)); echo ok2
## STDOUT:
ok
ok2
## END

#### 059: set -e; local_fail() { local x=$(false); echo "local ok $?"; }; local_
set -e; local_fail() { local x=$(false); echo "local ok $?"; }; local_fail; export y=$(false); echo export-ok
## STDOUT:
local ok 0
export-ok
## END

#### 060: set -e; trap 'echo exit:$?' EXIT; false; echo no
set -e; trap 'echo exit:$?' EXIT; false; echo no
## STDOUT:
exit:1
## END
## status: 1

#### 061: set -u; echo "${x:-default}" "${#}" "$@" "$*" "${arr[@]:-}"; set -- ; 
set -u; echo "${x:-default}" "${#}" "$@" "$*" "${arr[@]:-}"; set -- ; echo "$@"; echo ok
## STDOUT:
default 0  

ok
## END

#### 062: set -u; a=(); echo "${a[@]}" ${#a[@]}; echo ok; echo ${a[0]}; echo no
set -u; a=(); echo "${a[@]}" ${#a[@]}; echo ok; echo ${a[0]}; echo no
## STDOUT:
0
ok
## END
## status: 127

#### 063: set -u; f() { echo "$1"; }; f; echo no
set -u; f() { echo "$1"; }; f; echo no
## stdout:
## status: 127

#### 064: set -o errexit -o nounset; set +o errexit; false; echo "ok $-" | tr -d
set -o errexit -o nounset; set +o errexit; false; echo "ok $-" | tr -d hB
## STDOUT:
ok uc
## END

#### 065: set -euo pipefail; echo start; true | true; echo mid; false | true; ec
set -euo pipefail; echo start; true | true; echo mid; false | true; echo no
## STDOUT:
start
mid
## END
## status: 1

#### 066: set -o noglob; echo *; set +o noglob; touch zz; echo z*; set -o noclob
set -o noglob; echo *; set +o noglob; touch zz; echo z*; set -o noclobber; echo a > zz 2>/dev/null || echo clobber-refused
## STDOUT:
*
zz
clobber-refused
## END

#### 067: trap 'echo trapped' EXIT; trap; exit
trap 'echo trapped' EXIT; trap; exit
## STDOUT:
trap -- 'echo trapped' EXIT
trapped
## END

#### 068: trap 'echo a' EXIT; trap 'echo b' EXIT; echo main
trap 'echo a' EXIT; trap 'echo b' EXIT; echo main
## STDOUT:
main
b
## END

#### 069: trap 'echo in-trap; exit 5' EXIT; exit 1
trap 'echo in-trap; exit 5' EXIT; exit 1
## STDOUT:
in-trap
## END
## status: 5

#### 070: f() { trap 'echo func-exit' EXIT; }; f; echo main
f() { trap 'echo func-exit' EXIT; }; f; echo main
## STDOUT:
main
func-exit
## END

#### 071: trap 'echo t1' EXIT; ( echo subshell ); echo $(echo cmdsub); echo main
trap 'echo t1' EXIT; ( echo subshell ); echo $(echo cmdsub); echo main
## STDOUT:
subshell
cmdsub
main
t1
## END

#### 072: trap 'echo "exit $?"' EXIT; false
trap 'echo "exit $?"' EXIT; false
## STDOUT:
exit 1
## END
## status: 1

#### 073: (trap 'echo sub-exit' EXIT; exit 3); echo "st=$?"
(trap 'echo sub-exit' EXIT; exit 3); echo "st=$?"
## STDOUT:
sub-exit
st=3
## END

#### 077: trap "echo int" 2; trap -p INT; trap 2; trap -p INT; echo done
trap "echo int" 2; trap -p INT; trap 2; trap -p INT; echo done
## STDOUT:
trap -- 'echo int' SIGINT
done
## END

#### 078: eval "echo a; echo b"; eval; echo $?; eval 'false'; echo $?; eval 'f()
eval "echo a; echo b"; eval; echo $?; eval 'false'; echo $?; eval 'f() { echo dyn; }'; f; eval "x='a b'"; echo "$x"
## STDOUT:
a
b
0
1
dyn
a b
## END

#### 079: x='$y'; y=final; eval "echo $x"; eval 'eval "echo \$y"'; cmd="echo 'a 
x='$y'; y=final; eval "echo $x"; eval 'eval "echo \$y"'; cmd="echo 'a  b'"; eval $cmd
## STDOUT:
final
final
a b
## END

#### 080: eval 'for i in 1 2; do echo $i; done'; eval "if true; then echo t; fi"
eval 'for i in 1 2; do echo $i; done'; eval "if true; then echo t; fi"; eval 'exit 3'; echo no
## STDOUT:
1
2
t
## END
## status: 3

#### 081: echo 'x=sourced; return 2 2>/dev/null; echo no' > s.sh; . ./s.sh; echo
echo 'x=sourced; return 2 2>/dev/null; echo no' > s.sh; . ./s.sh; echo "$? $x"; echo 'exit 4' > e.sh; (. ./e.sh; echo no); echo $?
## STDOUT:
2 sourced
4
## END

#### 082: mkdir p; echo 'echo from-path' > p/lib; PATH=$PWD/p:$PATH; . lib; sour
mkdir p; echo 'echo from-path' > p/lib; PATH=$PWD/p:$PATH; . lib; source lib
## STDOUT:
from-path
from-path
## END

#### 083: . ./nonexistent 2>/dev/null; echo $?; echo after
. ./nonexistent 2>/dev/null; echo $?; echo after
## STDOUT:
1
after
## END

#### 084: echo 'echo "$# $1 $2"' > a.sh; set -- x y; . ./a.sh; . ./a.sh p q r; e
echo 'echo "$# $1 $2"' > a.sh; set -- x y; . ./a.sh; . ./a.sh p q r; echo "$# $1"
## STDOUT:
2 x y
3 p q
2 x
## END

#### 085: f() { echo ${FUNCNAME[@]}; g; }; g() { echo ${FUNCNAME[@]} ${#FUNCNAME
f() { echo ${FUNCNAME[@]}; g; }; g() { echo ${FUNCNAME[@]} ${#FUNCNAME[@]}; }; f
## STDOUT:
f
g f 2
## END

#### 086: f() { local a b=2 c; echo "${a-u} $b ${c-u}"; local a=1; echo $a; }; f
f() { local a b=2 c; echo "${a-u} $b ${c-u}"; local a=1; echo $a; }; f
## STDOUT:
u 2 u
1
## END

#### 087: f() { local x=1; local x; echo $x; local y=$x; echo $y; }; f
f() { local x=1; local x; echo $x; local y=$x; echo $y; }; f
## STDOUT:
1
1
## END

#### 088: x=1; f() { local x; x=2; g; }; g() { echo $x; x=3; }; f; echo $x
x=1; f() { local x; x=2; g; }; g() { echo $x; x=3; }; f; echo $x
## STDOUT:
2
1
## END

#### 089: f() { typeset v=1; declare w=2; echo $v $w; }; f; echo "[${v-}${w-}]"
f() { typeset v=1; declare w=2; echo $v $w; }; f; echo "[${v-}${w-}]"
## STDOUT:
1 2
[]
## END

#### 090: f() { echo "$@"; }; f a "b c" d | wc -w; g() { f "$@"; }; g "x y" | wc
f() { echo "$@"; }; f a "b c" d | wc -w; g() { f "$@"; }; g "x y" | wc -w; h() { f $@; }; h "x y" | wc -w
## STDOUT:
4
2
2
## END

#### 091: f() { echo $#; }; f "" ; f "$nope"; f $nope; f "$@"; f "a$@b"; set -- 
f() { echo $#; }; f "" ; f "$nope"; f $nope; f "$@"; f "a$@b"; set -- 1 2; f "a$@b"; f "$@$@"
## STDOUT:
1
1
0
0
1
2
3
## END

#### 092: f() if true; then echo short; fi; f; g() ( echo subshell-body; exit 3 
f() if true; then echo short; fi; f; g() ( echo subshell-body; exit 3 ); g; echo $?; function h { echo kw; }; h; function k() { echo both; }; k
## STDOUT:
short
subshell-body
3
kw
both
## END

#### 093: f() { echo redirected; } > fout; f; f; cat fout; g() { cat; } < fout; 
f() { echo redirected; } > fout; f; f; cat fout; g() { cat; } < fout; g
## STDOUT:
redirected
redirected
## END

#### 094: f() { return; }; false; f; echo $?; g() { false; return; }; g; echo $?
f() { return; }; false; f; echo $?; g() { false; return; }; g; echo $?; h() { true; return $?; }; h; echo $?
## STDOUT:
1
1
0
## END

#### 095: f() { f() { echo second; }; echo first; }; f; f
f() { f() { echo second; }; echo first; }; f; f
## STDOUT:
first
second
## END

#### 096: unset -f nope; echo $?; f() { :; }; unset f; type f >/dev/null 2>&1; e
unset -f nope; echo $?; f() { :; }; unset f; type f >/dev/null 2>&1; echo $?
## STDOUT:
0
1
## END

#### 097: echo() { builtin echo "wrapped: $*"; }; echo hi; unset -f echo; echo h
echo() { builtin echo "wrapped: $*"; }; echo hi; unset -f echo; echo hi
## STDOUT:
wrapped: hi
hi
## END

#### 098: cd() { builtin cd "$@" && builtin echo "now in $PWD"; }; cd /tmp; comm
cd() { builtin cd "$@" && builtin echo "now in $PWD"; }; cd /tmp; command cd /; pwd
## STDOUT:
now in /tmp
/
## END

#### 100: readonly a=1 b=2; echo $a $b; (a=5) 2>/dev/null; echo $?; unset a 2>/d
readonly a=1 b=2; echo $a $b; (a=5) 2>/dev/null; echo $?; unset a 2>/dev/null; echo $? $a
## STDOUT:
1 2
1
1 1
## END

#### 102: export x=1; sh -c 'echo $x'; y=2; sh -c 'echo "[$y]"'; export y; sh -c
export x=1; sh -c 'echo $x'; y=2; sh -c 'echo "[$y]"'; export y; sh -c 'echo $y'; unset x; sh -c 'echo "[$x]"'
## STDOUT:
1
[]
2
[]
## END

#### 103: x=1 y=2 sh -c 'echo $x $y'; echo "[$x$y]"; export z=3; z=4 sh -c 'echo
x=1 y=2 sh -c 'echo $x $y'; echo "[$x$y]"; export z=3; z=4 sh -c 'echo $z'; sh -c 'echo $z'
## STDOUT:
1 2
[]
4
3
## END

#### 104: f() { sh -c 'echo "[$v]"'; }; v=1 f; export -f f 2>/dev/null; echo ok
f() { sh -c 'echo "[$v]"'; }; v=1 f; export -f f 2>/dev/null; echo ok
## STDOUT:
[1]
ok
## END

#### 105: a=1; export a; a=2; sh -c 'echo $a'; declare -x b=3; sh -c 'echo $b'; 
a=1; export a; a=2; sh -c 'echo $a'; declare -x b=3; sh -c 'echo $b'; declare +x b; sh -c 'echo "[$b]"'
## STDOUT:
2
3
[]
## END

#### 106: env -i X=1 sh -c 'echo $X'; X=2 env | grep '^X='; unset X; env | grep 
env -i X=1 sh -c 'echo $X'; X=2 env | grep '^X='; unset X; env | grep -c '^X='
## STDOUT:
1
X=2
0
## END
## status: 1

#### 107: printf '%s\n' *.none; touch 1.x 2.x 10.x; printf '%s ' *.x; echo; prin
printf '%s\n' *.none; touch 1.x 2.x 10.x; printf '%s ' *.x; echo; printf '%s ' [0-9].x; echo; printf '%s ' ?.x; echo
## STDOUT:
*.none
1.x 10.x 2.x 
1.x 2.x 
1.x 2.x 
## END

#### 108: mkdir -p d1/d2; touch d1/f d1/d2/g; echo d1/*; echo d1/*/; echo */; ec
mkdir -p d1/d2; touch d1/f d1/d2/g; echo d1/*; echo d1/*/; echo */; echo d1/*/*; echo ./d1/f; echo d1//f; echo d?/f
## STDOUT:
d1/d2 d1/f
d1/d2/
d1/
d1/d2/g
./d1/f
d1//f
d1/f
## END

#### 109: touch .a .b c; echo *; echo .* | tr ' ' '\n' | grep -v '^\.\.\?$' | tr
touch .a .b c; echo *; echo .*  | tr ' ' '\n' | grep -v '^\.\.\?$' | tr '\n' ' '; echo; echo .[a-z]
## STDOUT:
c
.a .b 
.a .b
## END

#### 110: touch 'a*b' axb; echo a\*b; echo "a*b"; echo a*b; x='a*b'; echo $x; ec
touch 'a*b' axb; echo a\*b; echo "a*b"; echo a*b; x='a*b'; echo $x; echo "$x"
## STDOUT:
a*b
a*b
a*b axb
a*b axb
a*b
## END

#### 111: touch a b c; set -- *; echo $#; x="*"; set -- $x; echo $#; set -- "$x"
touch a b c; set -- *; echo $#; x="*"; set -- $x; echo $#; set -- "$x"; echo $#; set -f; set -- $x; echo $#
## STDOUT:
3
3
1
1
## END

#### 112: touch A b; echo [[:upper:]]; echo [[:lower:]]; echo [^[:upper:]]; echo
touch A b; echo [[:upper:]]; echo [[:lower:]]; echo [^[:upper:]]; echo [a-z]; echo [!a-z]
## STDOUT:
A
b
b
b
A
## END

#### 115: shopt -s nocaseglob; touch Abc; echo a*; shopt -u nocaseglob; echo a*;
shopt -s nocaseglob; touch Abc; echo a*; shopt -u nocaseglob; echo a*; shopt -s nocasematch; [[ ABC == abc ]] && echo ci; case ABC in abc) echo case-ci;; esac
## STDOUT:
Abc
a*
ci
case-ci
## END

#### 117: x=abcabc; echo ${x#*b} ${x##*b} ${x%b*} ${x%%b*} ${x#abc} ${x%abc} ${x
x=abcabc; echo ${x#*b} ${x##*b} ${x%b*} ${x%%b*} ${x#abc} ${x%abc} ${x#x} ${x%x} "${x#*}" "${x##*}"
## STDOUT:
cabc c abca a abc abc abcabc abcabc abcabc 
## END

#### 118: x=a.b.c; echo ${x%.*} ${x%%.*} ${x#*.} ${x##*.}; y=/usr/lib/; echo ${y
x=a.b.c; echo ${x%.*} ${x%%.*} ${x#*.} ${x##*.}; y=/usr/lib/; echo ${y%/} ${y%%/} ${y#/} ${y##/}
## STDOUT:
a.b a b.c c
/usr/lib /usr/lib usr/lib/ usr/lib/
## END

#### 119: x='a b'; echo ${x// /-} "${x/ /_}" ${x/a b/c}; y='a/b/c'; echo ${y//\/
x='a b'; echo ${x// /-} "${x/ /_}" ${x/a b/c}; y='a/b/c'; echo ${y//\//.} ${y/\//.}; z=aaa; echo ${z//a/aa} ${z/a/}
## STDOUT:
a-b a_b c
a.b.c a.b/c
aaaaaa aa
## END

#### 120: x=abc; echo ${x/b/[&]} ${x//?/<&>} "${x/b/\&}"
x=abc; echo ${x/b/[&]} ${x//?/<&>} "${x/b/\&}"
## STDOUT:
a[b]c <a><b><c> a&c
## END

#### 121: x=hello; echo ${x:0:1} ${x:1:-1} ${x:(-3)} ${x: -3:2} ${x:5} "[${x:6}]
x=hello; echo ${x:0:1} ${x:1:-1} ${x:(-3)} ${x: -3:2} ${x:5} "[${x:6}]" ${x:0:0}z ${x::2}
## STDOUT:
h ell llo ll [] z he
## END

#### 122: x=12345; i=1; n=2; echo ${x:i:n} ${x:$i:$n} ${x:i+1} ${x:${#x}-1} ${x:
x=12345; i=1; n=2; echo ${x:i:n} ${x:$i:$n} ${x:i+1} ${x:${#x}-1} ${x:n*2}
## STDOUT:
23 23 345 5 5
## END

#### 124: unset x; echo "${x:-a b}" ${x:-a b} "${x:+a}" ${x-$(echo cmd)} ${x:-${
unset x; echo "${x:-a b}" ${x:-a b} "${x:+a}" ${x-$(echo cmd)} ${x:-${HOME:+h}}; x=''; echo "[${x:-e}] [${x-u}] [${x:+s}] [${x+s}]"
## STDOUT:
a b a b  cmd h
[e] [] [] [s]
## END

#### 125: unset x; : ${x:=default}; echo $x; : ${y=a b}; echo "$y"; z=''; : ${z:
unset x; : ${x:=default}; echo $x; : ${y=a b}; echo "$y"; z=''; : ${z:=filled} ${w:=$z}; echo $z $w
## STDOUT:
default
a b
filled filled
## END

#### 126: x=5; echo ${#x} ${#} ${#@} ${#*} ${#HOME} | sed 's/[0-9]*$/N/'; set --
x=5; echo ${#x} ${#} ${#@} ${#*} ${#HOME} | sed 's/[0-9]*$/N/'; set -- a b c; echo ${#} ${#@} ${#1}
## STDOUT:
1 0 0 0 N
3 3 1
## END

#### 127: x=var; var=value; echo ${!x} ${!x:-d} ${!x/val/VAL} ${#x}; unset var; 
x=var; var=value; echo ${!x} ${!x:-d} ${!x/val/VAL} ${#x}; unset var; echo "[${!x:-default}]"
## STDOUT:
value value VALue 3
[default]
## END

#### 128: a1=x a2=y b1=z; echo ${!a*} ${!a@}; echo "${!a@}" | wc -w; set -- ${!a
a1=x a2=y b1=z; echo ${!a*} ${!a@}; echo "${!a@}" | wc -w; set -- ${!a*}; echo $#
## STDOUT:
a1 a2 a1 a2
2
2
## END

#### 129: x='a b'; echo ${x@Q}; y=$'a\nb'; echo ${y@Q}; z="q'q"; echo ${z@Q}; ec
x='a b'; echo ${x@Q}; y=$'a\nb'; echo ${y@Q}; z="q'q"; echo ${z@Q}; echo ${x@E} ${x@A} ${x@a}; declare -i n=3; echo "${n@a}"
## STDOUT:
'a b'
$'a\nb'
'q'\''q'
a b x='a b'
i
## END

#### 130: echo "${x?unset message}" 2>&1 | sed 's/^[^:]*: //'; echo after
echo "${x?unset message}" 2>&1 | sed 's/^[^:]*: //'; echo after
## STDOUT:
after
## END

#### 131: echo ${x:?} 2>&1 | grep -c 'x'; ( : ${y?} ) 2>/dev/null; echo $?; ( : 
echo ${x:?} 2>&1 | grep -c 'x'; ( : ${y?} ) 2>/dev/null; echo $?; ( : ${z:?msg}; echo no ) 2>&1 | grep -c msg
## STDOUT:
0
1
1
## END

#### 132: x=abc; echo "${x:1:1}${x:0:1}" "$x$x" "${x}${x}" "$x"y "${x}y" $x.$x $
x=abc; echo "${x:1:1}${x:0:1}" "$x$x" "${x}${x}" "$x"y "${x}y" $x.$x ${x}_ "$x-"
## STDOUT:
ba abcabc abcabc abcy abcy abc.abc abc_ abc-
## END

#### 134: echo "a\tb" 'a\tb' a\tb "a\\b" "a\"b" "a\$b" "a\`b" "a\!b" "a\nb"
echo "a\tb" 'a\tb' a\tb "a\\b" "a\"b" "a\$b" "a\`b" "a\!b" "a\nb"
## STDOUT:
a\tb a\tb atb a\b a"b a$b a`b a\!b a\nb
## END

#### 135: echo $'\a\b\e\f\v' | od -An -c | tr -s ' '; echo $'a\'b' $'c\\d' $'\x4
echo $'\a\b\e\f\v' | od -An -c | tr -s ' '; echo $'a\'b' $'c\\d' $'\x41\x4a' $'\101' $'tab\there' $'\cA' | od -An -c | tr -s ' '
## STDOUT:
 \a \b 033 \f \v \n
 a ' b c \ d A J A t a b
 \t h e r e 001 \n
## END

#### 136: echo "$(echo "\"quoted\"")" "$(echo '$x')" "$(echo "\$x")" `echo "\$HO
echo "$(echo "\"quoted\"")" "$(echo '$x')" "$(echo "\$x")" `echo "\$HOME" | wc -c | tr -d ' ' | sed 's/[0-9]*/N/'`
## STDOUT:
"quoted" $x $x N
## END

#### 137: echo 'single '"'"' quote' "double \" quote" mixed'a'"b"c\ d; echo ''; 
echo 'single '"'"' quote' "double \" quote" mixed'a'"b"c\ d; echo ''; echo "" ''""; echo a''b a""b
## STDOUT:
single ' quote double " quote mixedabc d

 
ab ab
## END

#### 138: x='"'; echo "$x" $x '$x' "\"$x\""; y="'"; echo "$y" $y "'$y'"
x='"'; echo "$x" $x '$x' "\"$x\""; y="'"; echo "$y" $y "'$y'"
## STDOUT:
" " $x """
' ' '''
## END

#### 139: echo \a\b \\ \ x \; \& \| \< \> \( \) \$ \` \" \' \# \~ \* \? \[ \{
echo \a\b \\ \ x \; \& \| \< \> \( \) \$ \` \" \' \# \~ \* \? \[ \{
## STDOUT:
ab \  x ; & | < > ( ) $ ` " ' # ~ * ? [ {
## END

#### 140: echo a#b a #comment; echo 'a #not'; echo "a #not"; echo a \#not; echo 
echo a#b a #comment; echo 'a #not'; echo "a #not"; echo a \#not; echo ${#}
## STDOUT:
a#b a
## END

#### 141: echo -n; echo -n ""; echo; echo -- a; echo - a; echo -x; echo -nn x; e
echo -n; echo -n ""; echo; echo -- a; echo - a; echo -x; echo -nn x; echo; echo -e; echo -en 'a\n'; echo -ne; echo "-n"
## STDOUT:

-- a
- a
-x
x

a
## END

#### 142: echo -e 'a\cb'; echo; echo -e '\101\0101\x41\e[0m' | od -An -c | tr -s
echo -e 'a\cb'; echo; echo -e '\101\0101\x41\e[0m' | od -An -c | tr -s ' '; echo -e '\\' '\q' '\'
## STDOUT:
a
 \ 1 0 1 A A 033 [ 0 m \n
\ \q \
## END

#### 143: printf '%s|%s|\n' a; printf '%s\n' a b c; printf '%d|%d\n' 1; printf '
printf '%s|%s|\n' a; printf '%s\n' a b c; printf '%d|%d\n' 1; printf '%5s|%-5s|%05d|%+d|% d\n' a b 42 42 42
## STDOUT:
a||
a
b
c
1|0
    a|b    |00042|+42| 42
## END

#### 144: printf '%c%c\n' abc def; printf '%%\n'; printf '%s\n' '%d'; printf 'a\
printf '%c%c\n' abc def; printf '%%\n'; printf '%s\n' '%d'; printf 'a\nb\tc\\d\x41\101\n'; printf '%b\n' '\0101\x42\n\tC'
## STDOUT:
ad
%
%d
a
b	c\dAA
AB
	C
## END

#### 145: printf '%3d|%-3d|%03d|%.3d|%+.2d\n' 5 5 5 5 5; printf '%x|%X|%#x|%o|%#
printf '%3d|%-3d|%03d|%.3d|%+.2d\n' 5 5 5 5 5; printf '%x|%X|%#x|%o|%#o|%08.3f\n' 255 255 255 8 8 3.14159
## STDOUT:
  5|5  |005|005|+05
ff|FF|0xff|10|010|0003.142
## END

#### 146: printf '%s\n' "$(printf '%q' 'a b')" "$(printf '%q' "a'b")" "$(printf 
printf '%s\n' "$(printf '%q' 'a b')" "$(printf '%q' "a'b")" "$(printf '%q' '')" "$(printf '%q' 'a$b')" "$(printf '%q' 'tab	x')"
## STDOUT:
a\ b
a\'b
''
a\$b
$'tab\tx'
## END

#### 147: printf '%.3s|%10.3s|%-10.3s|\n' abcdef abcdef abcdef; printf '%*s|%-*s
printf '%.3s|%10.3s|%-10.3s|\n' abcdef abcdef abcdef; printf '%*s|%-*s|\n' 5 a 5 b; printf '%.*s\n' 2 abcdef
## STDOUT:
abc|       abc|abc       |
    a|b    |
ab
## END

#### 148: printf '%d %d %d\n' 0x1f 017 -0; printf '%d\n' "'a" '"b'; printf '%i\n
printf '%d %d %d\n' 0x1f 017 -0; printf '%d\n' "'a" '"b'; printf '%i\n' 42; printf '%5.2f|%-8.1f|%e\n' 3.14159 2.5 12345.678
## STDOUT:
31 15 0
97
98
42
 3.14|2.5     |1.234568e+04
## END

#### 149: printf '%s' a b c; echo; printf '%s %s\n' 1 2 3; printf '\n' x y; prin
printf '%s' a b c; echo; printf '%s %s\n' 1 2 3; printf '\n' x y; printf 'no-format-args\n' ignored 2>&1 | head -1
## STDOUT:
abc
1 2
3 

no-format-args
## END

#### 150: printf -v x '%s-%s' a b; echo $x; printf -v 'arr[1]' '%d' 5; echo ${ar
printf -v x '%s-%s' a b; echo $x; printf -v 'arr[1]' '%d' 5; echo ${arr[1]}; printf -v y '%s\n' line; echo "[$y]"
## STDOUT:
a-b
5
[line
]
## END

#### 152: read -r a b <<< " x y z "; echo "[$a][$b]"; IFS= read -r c <<< " keep 
read -r a b <<< "  x   y  z  "; echo "[$a][$b]"; IFS= read -r c <<< "  keep  "; echo "[$c]"; read d <<< "a\\b"; echo "[$d]"
## STDOUT:
[x][y  z]
[  keep  ]
[ab]
## END

#### 153: IFS=: read -r a b c <<< "1:2:3:4"; echo "[$a][$b][$c]"; IFS=: read -r 
IFS=: read -r a b c <<< "1:2:3:4"; echo "[$a][$b][$c]"; IFS=: read -r a b c <<< "1:2"; echo "[$a][$b][$c]"; IFS=: read -r a b <<< "1:2:"; echo "[$b]"; IFS=: read -r a b <<< "1:2::"; echo "[$b]"
## STDOUT:
[1][2][3:4]
[1][2][]
[2]
[2::]
## END

#### 154: read -r -a arr <<< "a b c"; echo ${#arr[@]} ${arr[2]}; read -ra arr <<
read -r -a arr <<< "a b c"; echo ${#arr[@]} ${arr[2]}; read -ra arr <<< ""; echo ${#arr[@]}; IFS=, read -ra arr <<< "x,,y"; echo ${#arr[@]} "[${arr[1]}]"
## STDOUT:
3 c
0
3 []
## END

#### 155: read -n 2 x <<< "abcdef"; echo $x; read -N 3 y <<< "abcdef"; echo $y; 
read -n 2 x <<< "abcdef"; echo $x; read -N 3 y <<< "abcdef"; echo $y; read -d : z <<< "ab:cd"; echo $z; read -rd '' w <<< "multi
line"; echo "$w" | wc -l
## STDOUT:
ab
abc
ab
2
## END

#### 156: echo "a b" | { read x; echo $x; }; echo "a b" | { read x y z; echo "[$
echo "a b" | { read x; echo $x; }; echo "a b" | { read x y z; echo "[$x][$y][$z]"; }; read x < /dev/null; echo "$? [$x]"
## STDOUT:
a b
[a][b][]
1 []
## END

#### 157: read -p "prompt> " x <<< "val"; echo $x; read -s y <<< "secret"; echo 
read -p "prompt> " x <<< "val"; echo $x; read -s y <<< "secret"; echo $y; read -t 1 z <<< "timed"; echo $z; read -u 0 w <<< "fd"; echo $w
## STDOUT:
val
secret
timed
fd
## END

#### 158: printf 'a\nb\nc\n' > f; while IFS= read -r l; do echo "$l"; done < f |
printf 'a\nb\nc\n' > f; while IFS= read -r l; do echo "$l"; done < f | wc -l; { read a; read b; } < f; echo $a $b; exec 3<f; read -u 3 x; read -u 3 y; echo $x $y
## STDOUT:
3
a b
a b
## END

#### 159: mapfile -t a <<< "x
mapfile -t a <<< "x
y
z"; echo ${#a[@]} ${a[1]}; mapfile b <<< "p"; echo "[${b[0]}]" | od -An -c | tr -s ' '; mapfile -t -n 2 c < <(seq 5); echo ${c[@]}; mapfile -t -s 2 d < <(seq 5); echo ${d[@]}; readarray -t e < <(seq 3); echo ${#e[@]}
## STDOUT:
3 y
 [ p \n ] \n
1 2
3 4 5
3
## END

#### 160: getopts a: o -a; echo "$? $o [${OPTARG-unset}]" 2>&1; OPTIND=1; getopt
getopts a: o -a; echo "$? $o [${OPTARG-unset}]" 2>&1; OPTIND=1; getopts :a: o -a; echo "$? $o $OPTARG"; OPTIND=1; getopts ab o -ab; echo $o $OPTIND; getopts ab o -ab; echo $o $OPTIND; getopts ab o -ab; echo "$? $o $OPTIND"
## STDOUT:
0 ? [unset]
0 : a
a 1
b 2
1 ? 2
## END

#### 161: while getopts "vf:" o -v -f file -- -x; do echo "$o ${OPTARG-}"; done;
while getopts "vf:" o -v -f file -- -x; do echo "$o ${OPTARG-}"; done; echo $OPTIND; OPTIND=1; while getopts "v" o -x 2>/dev/null; do echo "o=$o"; done
## STDOUT:
v 
f file
5
o=?
## END

#### 162: set -- -a -b val pos1 pos2; while getopts "ab:" opt; do case $opt in a
set -- -a -b val pos1 pos2; while getopts "ab:" opt; do case $opt in a) echo A;; b) echo "B=$OPTARG";; esac; done; shift $((OPTIND - 1)); echo "$@"
## STDOUT:
A
B=val
pos1 pos2
## END

#### 164: command -v sh | grep -c /; command -v if; command -V echo; command -v 
command -v sh | grep -c /; command -v if; command -V echo; command -v nonexistent; echo $?; command -p echo ok; command nonexistent 2>/dev/null; echo $?
## STDOUT:
1
if
echo is a shell builtin
1
ok
127
## END

#### 165: command true; echo $?; command false; echo $?; f() { echo func; }; com
command true; echo $?; command false; echo $?; f() { echo func; }; command -v f; command f 2>/dev/null; echo $?; builtin true; echo $?; builtin nope 2>/dev/null; echo $?
## STDOUT:
0
1
f
127
0
1
## END

#### 166: hash ls; hash -r; hash nonexistent 2>/dev/null; echo $?; hash 2>/dev/n
hash ls; hash -r; hash nonexistent 2>/dev/null; echo $?; hash 2>/dev/null | grep -c . ; echo ok
## STDOUT:
1
1
ok
## END

#### 168: mkdir -p a/b; ln -s a/b link; cd link; pwd | sed 's|.*/||'; pwd -P | s
mkdir -p a/b; ln -s a/b link; cd link; pwd | sed 's|.*/||'; pwd -P | sed 's|.*/||'; cd ..; pwd | sed 's|.*/||'; cd link; cd -P ..; pwd | sed 's|.*/||'
## STDOUT:
link
b
work
a
## END

#### 170: pushd /tmp; pushd /; dirs; dirs -c; dirs; popd 2>/dev/null; echo $?; p
pushd /tmp; pushd /; dirs; dirs -c; dirs; popd 2>/dev/null; echo $?; pushd 2>/dev/null; echo $?
## STDOUT:
/tmp ~
/ /tmp ~
/ /tmp ~
/
1
1
## END

#### 171: umask; umask 077; umask; (umask 022; umask); umask; umask -S; umask u=
umask; umask 077; umask; (umask 022; umask); umask; umask -S; umask u=rwx,g=rx,o= 2>/dev/null; umask
## STDOUT:
0022
0077
0022
0077
u=rwx,g=,o=
0027
## END

#### 177: x=1; (x=2; echo $x); echo $x; ( cd /tmp; pwd ); pwd | grep -c tmp; ( e
x=1; (x=2; echo $x); echo $x; ( cd /tmp; pwd ); pwd | grep -c tmp; ( exit 3 ); echo $?; ( f() { echo sub; }; f ); f 2>/dev/null; echo $?
## STDOUT:
2
1
/tmp
1
3
sub
127
## END

#### 178: ( ( echo nested ) ); ( echo a; ( echo b; exit 2 ); echo "c $?" ); (exi
( ( echo nested ) ); ( echo a; ( echo b; exit 2 ); echo "c $?" ); (exit 1) || (exit 2) || echo both
## STDOUT:
nested
a
b
c 2
both
## END

#### 179: x=$(x=inner; echo $x); echo $x; y=$( (echo sub) ); echo $y; z=$( { ech
x=$(x=inner; echo $x); echo $x; y=$( (echo sub) ); echo $y; z=$( { echo grp; } ); echo $z; echo $(echo a)$(echo b) $(echo "c d")
## STDOUT:
inner
sub
grp
ab c d
## END

#### 180: echo $(echo a; exit 3); echo $?; x=$(echo a; exit 3); echo $?; echo "$
echo $(echo a; exit 3); echo $?; x=$(echo a; exit 3); echo $?; echo "$(false)$(true)"; echo $?; : $(false); echo $?
## STDOUT:
a
0
3

0
0
## END

#### 181: x=$(printf 'a\nb\n\n\n'); echo "$x" | wc -l; y=$(printf '\n\na'); echo
x=$(printf 'a\nb\n\n\n'); echo "$x" | wc -l; y=$(printf '\n\na'); echo "$y" | wc -l; z=$(printf 'a\0b' 2>/dev/null); echo ${#z}
## STDOUT:
2
3
2
## END

#### 182: echo "$(cat <<EOF
echo "$(cat <<EOF
heredoc in cmdsub
EOF
)"; x=$(echo a | tr a b); echo $x; echo $(echo \$HOME | cut -c1-5)
## STDOUT:
heredoc in cmdsub
b
$HOME
## END

#### 183: echo `echo a b` "`echo 'c d'`" `echo \`echo nested\`` `echo "\$((1+1))
echo `echo a b` "`echo 'c  d'`" `echo \`echo nested\`` `echo "\$((1+1))"` `echo \\\\`
## STDOUT:
a b c  d nested 2 \
## END

#### 184: echo $(( $(echo 1) + $(echo 2) )) $(( `echo 3` * 2 )) "$(( 1 + 1 ))" '
echo $(( $(echo 1) + $(echo 2) )) $(( `echo 3` * 2 )) "$(( 1 + 1 ))" '$((1+1))'
## STDOUT:
3 6 2 $((1+1))
## END

#### 185: echo a | cat | cat | cat; echo a | (cat; echo b) | wc -l; { echo a; ec
echo a | cat | cat | cat; echo a | (cat; echo b) | wc -l; { echo a; echo b; } | { read x; read y; echo "$y $x"; }; echo x | while read l; do echo "<$l>"; done
## STDOUT:
a
2
b a
<x>
## END

#### 186: x=0; echo a | read x; echo $x; echo a | { read x; echo $x; }; x=0; whi
x=0; echo a | read x; echo $x; echo a | { read x; echo $x; }; x=0; while read l; do x=$((x+1)); done <<< "a"; echo $x; echo b | while read l; do x=9; done; echo $x
## STDOUT:
0
a
1
1
## END

#### 187: true | true; echo ${PIPESTATUS[*]}; false | true | false; echo ${PIPES
true | true; echo ${PIPESTATUS[*]}; false | true | false; echo ${PIPESTATUS[*]} ${#PIPESTATUS[@]}; false; echo ${PIPESTATUS[0]}; ! true | false; echo $? ${PIPESTATUS[*]}
## STDOUT:
0 0
1 0 1 3
1
0 0 1
## END

#### 188: echo a |& cat; ls /nonexistent |& wc -l; { echo o; echo e >&2; } |& so
echo a |& cat; ls /nonexistent |& wc -l; { echo o; echo e >&2; } |& sort
## STDOUT:
a
1
e
o
## END

#### 189: ! true; echo $?; ! false; echo $?; ! ! true; echo $?; ! echo a | grep 
! true; echo $?; ! false; echo $?; ! ! true; echo $?; ! echo a | grep -q b; echo $?; if ! false; then echo y; fi
## STDOUT:
1
0
0
0
y
## END

#### 190: time -p true 2>&1 | grep -c real; { time true; } 2>&1 | grep -c real; 
time -p true 2>&1 | grep -c real; { time true; } 2>&1 | grep -c real; time (exit 3) 2>/dev/null; echo $?
## STDOUT:
0
1
3
## END

#### 191: true && echo a || echo b; false && echo a || echo b; true || echo a &&
true && echo a || echo b; false && echo a || echo b; true || echo a && echo b; false || false || echo c; true && true && echo d; false; true && echo "e $?"
## STDOUT:
a
b
b
c
d
e 0
## END

#### 192: a=1; [ $a = 1 ] && { echo yes; a=2; } || { echo no; }; echo $a; [ $a =
a=1; [ $a = 1 ] && { echo yes; a=2; } || { echo no; }; echo $a; [ $a = 1 ] && echo x; echo "st=$?"
## STDOUT:
yes
2
st=1
## END

#### 193: case "$1" in a*) echo starts-a;; *) echo other;; esac; case $# in 0) e
case "$1" in a*) echo starts-a;; *) echo other;; esac; case $# in 0) echo none;; [1-9]) echo some;; esac; case "" in "") echo empty;; esac
## STDOUT:
other
none
empty
## END

#### 194: x='a b'; case $x in 'a b') echo 1;; esac; case $x in a\ b) echo 2;; es
x='a b'; case $x in 'a b') echo 1;; esac; case $x in a\ b) echo 2;; esac; case $x in "a"*) echo 3;; esac; case $x in a?b) echo 4;; esac; p='a*'; case $x in $p) echo 5;; esac; case $x in "$p") echo no;; *) echo 6;; esac
## STDOUT:
1
2
3
4
5
6
## END

#### 195: case x in (x) echo paren;; esac; case a in b) ;; a|c) echo alt;; esac;
case x in (x) echo paren;; esac; case a in b) ;; a|c) echo alt;; esac; case abc in *b*) echo mid;; esac; case a in [[:alpha:]]) echo cls;; esac; case 'a|b' in 'a|b') echo pipe;; esac
## STDOUT:
paren
alt
mid
cls
pipe
## END

#### 196: case x in x) echo a;& y) echo b;& z) echo c;; w) echo d;; esac; case x
case x in x) echo a;& y) echo b;& z) echo c;; w) echo d;; esac; case x in x) echo 1;;& y) echo 2;;& *) echo 3;; esac; case x in y) ;; esac; echo $?; case x in x) false;; esac; echo $?
## STDOUT:
a
b
c
1
3
0
1
## END

#### 197: for x in a b c; do echo $x; done; for x in "a b" c; do echo "[$x]"; do
for x in a b c; do echo $x; done; for x in "a b" c; do echo "[$x]"; done; for x in; do echo no; done; for x do echo "arg:$x"; done; echo "last=$x"
## STDOUT:
a
b
c
[a b]
[c]
last=c
## END

#### 198: for i in $(seq 3); do echo $i; done; for f in /etc/pass*; do echo $f; 
for i in $(seq 3); do echo $i; done; for f in /etc/pass*; do echo $f; done; for x in {1..3}; do printf $x; done; echo; for ((i=3;i>0;i--)); do printf $i; done; echo
## STDOUT:
1
2
3
/etc/passwd
/etc/passwd-
123
321
## END

#### 200: i=0; while [ $i -lt 3 ]; do i=$((i+1)); [ $i -eq 2 ] && continue; echo
i=0; while [ $i -lt 3 ]; do i=$((i+1)); [ $i -eq 2 ] && continue; echo $i; done; while true; do break; done; echo $?; while false; do :; done; echo $?; i=0; until [ $i -ge 2 ]; do i=$((i+1)); done; echo $i
## STDOUT:
1
3
0
0
2
## END

#### 201: i=0; while [ $((i+=1)) -le 3 ]; do echo $i; done; while read x && [ "$
i=0; while [ $((i+=1)) -le 3 ]; do echo $i; done; while read x && [ "$x" != stop ]; do echo $x; done <<< "a
b
stop
c"
## STDOUT:
1
2
3
a
b
## END

#### 202: for i in 1 2 3; do for j in 1 2 3; do [ $j -eq 2 ] && continue 2; [ $i
for i in 1 2 3; do for j in 1 2 3; do [ $j -eq 2 ] && continue 2; [ $i -eq 3 ] && break 2; echo $i$j; done; done; for i in 1; do break 5; done; echo ok; break 2>/dev/null; echo "b=$?"; continue 2>/dev/null; echo "c=$?"
## STDOUT:
11
21
ok
b=0
c=0
## END

#### 203: f() { for i in 1 2 3; do [ $i = 2 ] && return 5; echo $i; done; }; f; 
f() { for i in 1 2 3; do [ $i = 2 ] && return 5; echo $i; done; }; f; echo $?; g() { while :; do return 6; done; }; g; echo $?; for i in 1 2; do (break); echo $i; done 2>/dev/null
## STDOUT:
1
5
6
1
2
## END

#### 205: { echo a; echo b; }; { echo c; } ; { { echo nested; }; }; { echo d; fa
{ echo a; echo b; }; { echo c; } ; { { echo nested; }; }; { echo d; false; }; echo $?; { :; } && echo e
## STDOUT:
a
b
c
nested
d
1
e
## END

#### 206: if true; then if false; then echo a; else echo b; fi; fi; if false; th
if true; then if false; then echo a; else echo b; fi; fi; if false; then :; elif false; then :; elif true; then echo c; else echo d; fi; if true; then :; fi; echo $?
## STDOUT:
b
c
0
## END

#### 207: if echo cond; then echo body; fi; if ! true; then echo a; else echo b;
if echo cond; then echo body; fi; if ! true; then echo a; else echo b; fi; if true && false; then echo c; elif true || false; then echo d; fi; if (exit 2); then :; else echo "e $?"; fi
## STDOUT:
cond
body
b
d
e 2
## END

#### 208: [[ a == a && b == b ]] && echo 1; [[ a == b || b == b ]] && echo 2; [[
[[ a == a && b == b ]] && echo 1; [[ a == b || b == b ]] && echo 2; [[ ! a == b ]] && echo 3; [[ ( a == a ) ]] && echo 4; [[ -n a && ( -z "" || x == y ) ]] && echo 5
## STDOUT:
1
2
3
4
5
## END

#### 209: x='a b'; [[ $x == 'a b' ]] && echo 1; [[ $x == a\ b ]] && echo 2; [[ $
x='a b'; [[ $x == 'a b' ]] && echo 1; [[ $x == a\ b ]] && echo 2; [[ $x = a* ]] && echo 3; [[ $x != b* ]] && echo 4; [[ -n $x ]] && echo 5; [[ $x ]] && echo 6; [[ $x > a ]] && echo 7
## STDOUT:
1
2
3
4
5
6
7
## END

#### 210: [[ abc == a?c ]] && echo 1; [[ abc == [a-c]bc ]] && echo 2; [[ abc == 
[[ abc == a?c ]] && echo 1; [[ abc == [a-c]bc ]] && echo 2; [[ abc == *c ]] && echo 3; [[ abc == 'a*' ]] || echo 4; p='a*'; [[ abc == $p ]] && echo 5; [[ abc == "$p" ]] || echo 6; [[ 'a*' == "$p" ]] && echo 7
## STDOUT:
1
2
3
4
5
6
7
## END

#### 211: [[ 10 -gt 9 ]] && echo 1; [[ 10 > 9 ]] || echo 2; [[ 1+1 -eq 2 ]] && e
[[ 10 -gt 9 ]] && echo 1; [[ 10 > 9 ]] || echo 2; [[ 1+1 -eq 2 ]] && echo 3; x=5; [[ x -gt 3 ]] && echo 4; [[ $x -eq 5 ]] && echo 5; [[ 0x10 -eq 16 ]] && echo 6; [[ a -eq 0 ]] && echo 7
## STDOUT:
1
2
3
4
5
6
7
## END

#### 212: [[ abc =~ b ]] && echo 1; [[ abc =~ ^b ]] || echo 2; [[ abc =~ ^a.c$ ]
[[ abc =~ b ]] && echo 1; [[ abc =~ ^b ]] || echo 2; [[ abc =~ ^a.c$ ]] && echo 3; [[ abc =~ (a)(b)(c) ]] && echo ${BASH_REMATCH[@]}; [[ a.c =~ a\.c ]] && echo 5; [[ abc =~ a\.c ]] || echo 6; r='a.c'; [[ abc =~ $r ]] && echo 7; [[ abc =~ "$r" ]] || echo 8
## STDOUT:
1
2
3
abc a b c
5
6
7
8
## END

#### 214: [[ -e /etc/passwd ]] && echo e; [[ -d /etc ]] && echo d; [[ -f /etc ]]
[[ -e /etc/passwd ]] && echo e; [[ -d /etc ]] && echo d; [[ -f /etc ]] || echo notf; [[ -r /etc/passwd ]] && echo r; [[ -s /etc/passwd ]] && echo s; [[ -x /bin/sh ]] && echo x; [[ -L /nonexistent ]] || echo notL; [[ /etc/passwd -ef /etc/passwd ]] && echo ef
## STDOUT:
e
d
notf
r
s
x
notL
ef
## END

#### 215: [[ -z "" ]] && echo z; [[ -n "" ]] || echo notn; unset u; [[ -z $u ]] 
[[ -z "" ]] && echo z; [[ -n "" ]] || echo notn; unset u; [[ -z $u ]] && echo zu; [[ -n $u ]] || echo notnu; [[ $u == "" ]] && echo eq; [[ -v u ]] || echo notv; u=; [[ -v u ]] && echo v; [[ -o errexit ]] || echo noe
## STDOUT:
z
notn
zu
notnu
eq
notv
v
noe
## END

#### 216: x=; [ -z $x ] && echo 1; [ -n $x ] && echo 2-quirk; [ -n "$x" ] || ech
x=; [ -z $x ] && echo 1; [ -n $x ] && echo 2-quirk; [ -n "$x" ] || echo 3; [ $x = "" ] 2>/dev/null; echo "4:$?"; [ "$x" = "" ] && echo 5; [ ! -z a ] && echo 6; [ a = a ] && [ b != c ] && echo 7
## STDOUT:
1
2-quirk
3
4:2
5
6
7
## END

#### 217: [ 1 -lt 2 ] && echo 1; [ 2 -le 2 ] && echo 2; [ 3 -gt 2 ] && echo 3; [
[ 1 -lt 2 ] && echo 1; [ 2 -le 2 ] && echo 2; [ 3 -gt 2 ] && echo 3; [ 3 -ge 3 ] && echo 4; [ 1 -ne 2 ] && echo 5; [ 01 -eq 1 ] && echo 6; [ " 1 " -eq 1 ] && echo 7; [ -1 -lt 0 ] && echo 8
## STDOUT:
1
2
3
4
5
6
7
8
## END

#### 218: [ a \< b ] && echo 1; [ b \> a ] && echo 2; [ a = a -a b = b -a c = c 
[ a \< b ] && echo 1; [ b \> a ] && echo 2; [ a = a -a b = b -a c = c ] && echo 3; [ a = b -o c = c ] && echo 4; [ ! a = b -a c = c ] && echo 5; [ \( a = b -o c = c \) -a d = d ] && echo 6; [ -n a -a -z "" ] && echo 7
## STDOUT:
1
2
3
4
5
6
7
## END

#### 219: [ -f /etc/passwd -a -r /etc/passwd ] && echo 1; [ -d /nonexistent -o -
[ -f /etc/passwd -a -r /etc/passwd ] && echo 1; [ -d /nonexistent -o -d /tmp ] && echo 2; [ ! -e /nonexistent ] && echo 3; [ -e ] && echo 4; [ -z ] && echo 5; [ = ] && echo 6; [ a = ] 2>/dev/null; echo "7:$?"; [ "(" ] && echo 8; [ ! ] && echo 9; [ "!" = "!" ] && echo 10
## STDOUT:
1
2
3
4
5
6
7:2
8
9
10
## END

#### 220: test -n "a" -a -n "b"; echo $?; test ! -n ""; echo $?; test a = a; ech
test -n "a" -a -n "b"; echo $?; test ! -n ""; echo $?; test a = a; echo $?; test; echo $?; test ""; echo $?; test "x"; echo $?; test -t 99; echo $?; test 1 -eq 1 -a 2 -eq 3; echo $?
## STDOUT:
0
0
0
1
1
0
1
1
## END

#### 221: let x=5; echo $x; let x++ y=x*2; echo $x $y; let "z = x > 3 ? 1 : 0"; 
let x=5; echo $x; let x++ y=x*2; echo $x $y; let "z = x > 3 ? 1 : 0"; echo $z; let x=0; echo $?; let x=1; echo $?; let 'a = 2 ** 3' 'b = a % 3'; echo $a $b
## STDOUT:
5
6 12
1
1
0
8 2
## END

#### 222: declare -i x=5 y; y=x+1; echo $y; x+=5; echo $x; x=abc; echo $x; decla
declare -i x=5 y; y=x+1; echo $y; x+=5; echo $x; x=abc; echo $x; declare -i z="3 * 4"; echo $z; declare +i x; x=1+1; echo $x
## STDOUT:
6
10
0
12
1+1
## END

#### 224: declare -a arr=(a b); declare -p arr; declare -A map=([k]=v); declare 
declare -a arr=(a b); declare -p arr; declare -A map=([k]=v); declare -p map; declare -i int=5; declare -p int; declare -l low=ABC; declare -p low; declare -u up=abc; echo $up; declare -ir both=3; declare -p both
## STDOUT:
declare -a arr=([0]="a" [1]="b")
declare -A map=([k]="v" )
declare -i int="5"
declare -l low="abc"
ABC
declare -ir both="3"
## END

#### 226: f() { declare -g g=global; declare l=local; local -a arr=(1 2); echo $
f() { declare -g g=global; declare l=local; local -a arr=(1 2); echo ${#arr[@]}; declare -A map; map[k]=v; echo ${map[k]}; }; f; echo "$g [${l-}] [${arr[@]-}] [${map[k]-}]"
## STDOUT:
2
v
global [] [] []
## END

#### 227: declare -n ref=target; target=1; echo $ref; ref=2; echo $target; decla
declare -n ref=target; target=1; echo $ref; ref=2; echo $target; declare -p ref; unset -n ref; echo "[${ref-}] $target"; f() { local -n r=$1; r=changed; }; v=orig; f v; echo $v
## STDOUT:
1
2
declare -n ref="target"
[] 2
changed
## END

#### 228: f() { local -n arr=$1; arr+=(new); echo ${#arr[@]}; }; a=(1 2); f a; e
f() { local -n arr=$1; arr+=(new); echo ${#arr[@]}; }; a=(1 2); f a; echo ${a[@]}; g() { local -n out=$1; out="result"; }; g res; echo $res
## STDOUT:
3
1 2 new
result
## END

#### 230: typeset -i n=1; typeset -r c=2; typeset -x e=3; typeset -a ta=(1); typ
typeset -i n=1; typeset -r c=2; typeset -x e=3; typeset -a ta=(1); typeset -p n c e | sort; typeset +x e; typeset -p e
## STDOUT:
declare -i n="1"
declare -r c="2"
declare -x e="3"
declare -- e="3"
## END

#### 231: export -p | grep -c '^declare -x HOME'; export a=1; export -p | grep '
export -p | grep -c '^declare -x HOME'; export a=1; export -p | grep '^declare -x a'; export -n a; export -p | grep -c '^declare -x a='; readonly r=1; readonly -p | grep ' r='; readonly | grep -c ' r='
## STDOUT:
1
declare -x a="1"
0
declare -r r="1"
1
## END

#### 233: unset x y; x=1 y=2; unset x y; echo "[${x-}${y-}]"; a=(1 2 3); unset '
unset x y; x=1 y=2; unset x y; echo "[${x-}${y-}]"; a=(1 2 3); unset 'a[1]'; echo ${a[@]} ${#a[@]}; unset a; echo ${#a[@]}; declare -A m=([k]=v); unset 'm[k]'; echo ${#m[@]}; unset -v nonexistent; echo $?
## STDOUT:
[]
1 3 2
0
0
0
## END

#### 234: x=1; f() { unset x; echo "[${x-unset}]"; }; f; echo "[${x-unset}]"; g(
x=1; f() { unset x; echo "[${x-unset}]"; }; f; echo "[${x-unset}]"; g() { local x=2; unset x; echo "[${x-unset}]"; }; x=1; g; echo $x
## STDOUT:
[unset]
[unset]
[unset]
1
## END

#### 235: set -- a b c; echo "$@"; set -- "$@" d; echo $#; set --; echo $#; set 
set -- a b c; echo "$@"; set -- "$@" d; echo $#; set --; echo $#; set -- -e; echo $1; set a; echo $1; set -x 2>/dev/null; set +x 2>/dev/null; set -- ; echo "[$*]"
## STDOUT:
a b c
4
0

a
[]
## END

#### 236: set a b c; shift; echo $@; shift 2; echo "[$@]"; shift 2>/dev/null; ec
set a b c; shift; echo $@; shift 2; echo "[$@]"; shift 2>/dev/null; echo $?; set 1 2 3; shift 0; echo $#; shift 3; echo $#; shift -1 2>/dev/null; echo $?
## STDOUT:
b c
[]
1
3
0
1
## END

#### 237: set -o | wc -l | grep -c .; set +o | head -2 | wc -l; set -o posix 2>/
set -o | wc -l | grep -c .; set +o | head -2 | wc -l; set -o posix 2>/dev/null; set +o posix; set -o nonexistent 2>/dev/null; echo $?; set -z 2>/dev/null; echo $?; echo ${-//[^eux]/}
## STDOUT:
1
2
2
2

## END

#### 238: shopt -s extglob nullglob; shopt extglob nullglob; shopt -u extglob; s
shopt -s extglob nullglob; shopt extglob nullglob; shopt -u extglob; shopt -q extglob; echo $?; shopt -q nullglob; echo $?; shopt nonexistent 2>/dev/null; echo $?; shopt -p extglob; shopt -s | grep -c nullglob; shopt -o errexit; shopt -so errexit; shopt -po errexit
## STDOUT:
extglob             	on
nullglob            	on
1
0
1
shopt -u extglob
1
errexit             	off
set -o errexit
## END

#### 239: alias a='echo aliased'; alias a; alias b=c d=e; alias | sort; unalias 
alias a='echo aliased'; alias a; alias b=c d=e; alias | sort; unalias a; alias a 2>/dev/null; echo $?; unalias -a; alias | wc -l; unalias nope 2>/dev/null; echo $?
## STDOUT:
alias a='echo aliased'
alias a='echo aliased'
alias b='c'
alias d='e'
1
0
1
## END

#### 240: exec 2>/dev/null; ls /nonexistent; echo still; exec >out; echo in-file
exec 2>/dev/null; ls /nonexistent; echo still; exec >out; echo in-file; exec >&2; exec 3<out; cat <&3 >/dev/null; echo done >&2
## STDOUT:
still
## END

#### 241: exec true; echo no
exec true; echo no
## stdout:

#### 242: exec /nonexistent/cmd 2>/dev/null; echo "no $?"
exec /nonexistent/cmd 2>/dev/null; echo "no $?"
## stdout:
## status: 127

#### 243: (exec sh -c 'exit 5'); echo $?; (exec -a custom sh -c 'echo $0') 2>/de
(exec sh -c 'exit 5'); echo $?; (exec -a custom sh -c 'echo $0') 2>/dev/null; (exec env -i sh -c 'echo "[${HOME-}]"'); exec 2>&1; exec; echo "$?"
## STDOUT:
5
custom
[]
0
## END

#### 244: exit; echo no
exit; echo no
## stdout:

#### 246: f() { exit 3; }; (f); echo $?; (f; echo no); echo $?; x=$(f; echo no);
f() { exit 3; }; (f); echo $?; (f; echo no); echo $?; x=$(f; echo no); echo "$? [$x]"; f | cat; echo $?; echo a | f; echo "no"
## STDOUT:
3
3
3 []
0
no
## END

#### 247: return 2>/dev/null; echo "$?"; f() { return 3; echo no; }; f; echo $?;
return 2>/dev/null; echo "$?"; f() { return 3; echo no; }; f; echo $?; g() { return 256; }; g; echo $?; h() { return abc; } 2>/dev/null; h 2>/dev/null; echo $?; k() { false; return; }; k; echo $?
## STDOUT:
2
3
0
2
1
## END

#### 248: : ; echo $?; : a b c; echo $?; : > colon.out; [ -f colon.out ] && echo
: ; echo $?; : a b c; echo $?; : > colon.out; [ -f colon.out ] && echo created; : $(echo sub > sub.out); cat sub.out; : ${x:=def}; echo $x; true a b; echo $?; false a b; echo $?
## STDOUT:
0
0
created
sub
def
0
1
## END

#### 253: x=1 ; x=2 echo a; echo $x; x=3; y=$x z=$y; echo "$y[$z]"; a=1 b=$a; ec
x=1 ; x=2 echo a; echo $x; x=3; y=$x z=$y; echo "$y[$z]"; a=1 b=$a; echo "[$b]"; c=$((a+1)) d=$c; echo $d
## STDOUT:
a
1
3[3]
[1]
2
## END

#### 254: x=(1 2); y=("${x[@]}"); z=${x[@]}; echo ${#y[@]} "$z"; w="${x[*]}"; ec
x=(1 2); y=("${x[@]}"); z=${x[@]}; echo ${#y[@]} "$z"; w="${x[*]}"; echo "$w"; v=(${x[*]}); echo ${#v[@]}; u=("a b" c); t=(${u[@]}); echo ${#t[@]}; s=("${u[@]}"); echo ${#s[@]}
## STDOUT:
2 1 2
1 2
2
3
2
## END

#### 255: a=(1 2 3); b=(${a[@]/2/x}); echo ${b[@]}; c=("${a[@]:1}"); echo ${c[0]
a=(1 2 3); b=(${a[@]/2/x}); echo ${b[@]}; c=("${a[@]:1}"); echo ${c[0]}; d=(${a[@]} ${a[@]}); echo ${#d[@]}; e=(${!a[@]}); echo ${e[@]}; f=($(echo x y z)); echo ${#f[@]}; g=(*nonexistent*); echo ${g[0]}
## STDOUT:
1 x 3
2
6
0 1 2
3
*nonexistent*
## END

#### 256: a=(a b c); a[1]=B; echo ${a[@]}; a[3]=d; a+=(e); echo ${#a[@]} ${a[4]}
a=(a b c); a[1]=B; echo ${a[@]}; a[3]=d; a+=(e); echo ${#a[@]} ${a[4]}; a=([1]=x); echo ${#a[@]} ${!a[@]}; a[i=2]=y 2>/dev/null; echo ${a[2]-}; i=0; a[i++]=p; a[i++]=q; echo ${a[0]}${a[1]} $i
## STDOUT:
a B c
5 e
1 1
y
pq 2
## END

#### 257: a=(x y z); echo ${a[-1]} ${a[-2]} ${a[@]: -1}; a[-1]=Z; echo ${a[@]}; 
a=(x y z); echo ${a[-1]} ${a[-2]} ${a[@]: -1}; a[-1]=Z; echo ${a[@]}; unset 'a[-1]'; echo ${a[@]}; echo ${a[5]-unset} "${a[5]:-default}"; echo ${a[1+1-1]} ${a[${#a[@]}-1]}
## STDOUT:
z y z
x y Z
x y
unset default
y y
## END

#### 258: a=(1 2 3); echo "${a[@]}" | wc -w; echo "${a[*]}" | wc -w; IFS=,; echo
a=(1 2 3); echo "${a[@]}" | wc -w; echo "${a[*]}" | wc -w; IFS=,; echo "${a[*]}"; echo "${a[@]}"; echo ${a[*]}; b="${a[*]}"; echo $b; unset IFS; for x in "${a[@]}"; do printf '[%s]' "$x"; done; echo; for x in "${a[*]}"; do printf '[%s]' "$x"; done; echo
## STDOUT:
3
3
1,2,3
1 2 3
1 2 3
1 2 3
[1][2][3]
[1 2 3]
## END

#### 259: a=("a b" "c d"); for x in ${a[@]}; do printf '[%s]' "$x"; done; echo; 
a=("a b" "c d"); for x in ${a[@]}; do printf '[%s]' "$x"; done; echo; for x in "${a[@]}"; do printf '[%s]' "$x"; done; echo; printf '[%s]' "${a[@]/ /_}"; echo; printf '[%s]' "${a[@]:1}"; echo; printf '[%s]' "${a[@]^}"; echo; printf '[%s]' "x${a[@]}y"; echo
## STDOUT:
[a][b][c][d]
[a b][c d]
[a_b][c_d]
[c d]
[A b][C d]
[xa b][c dy]
## END

#### 260: a=(3 1 2); IFS=$'\n' sorted=($(sort <<< "${a[*]}")); unset IFS; echo $
a=(3 1 2); IFS=$'\n' sorted=($(sort <<< "${a[*]}")); unset IFS; echo ${sorted[@]}; str="a,b,c"; IFS=, read -ra parts <<< "$str"; echo ${#parts[@]}; joined=$(IFS=-; echo "${parts[*]}"); echo $joined
## STDOUT:
1 2 3
3
a-b-c
## END

#### 261: declare -A m=([a]=1 [b]=2 [c]=3); echo ${#m[@]}; for k in $(echo ${!m[
declare -A m=([a]=1 [b]=2 [c]=3); echo ${#m[@]}; for k in $(echo ${!m[@]} | tr ' ' '\n' | sort); do echo "$k=${m[$k]}"; done; unset 'm[b]'; echo ${#m[@]}; m[d]=4; [[ -v m[d] ]] && echo d; echo "${m[nope]-unset}"; m=(); echo ${#m[@]}
## STDOUT:
3
a=1
b=2
c=3
2
d
unset
0
## END

#### 263: declare -A m=([k1]=v1); declare -A copy; for k in "${!m[@]}"; do copy[
declare -A m=([k1]=v1); declare -A copy; for k in "${!m[@]}"; do copy[$k]=${m[$k]}; done; echo ${copy[k1]}; f() { local -A lm=([a]=b); echo ${lm[a]}; }; f; echo "[${lm[a]-}]"; m+=([k2]=v2); echo ${#m[@]}; declare -A e=(); echo ${#e[@]}
## STDOUT:
v1
b
[]
2
0
## END
