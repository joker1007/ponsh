## dialect: bash

# What a name given as text, and a name reference, stand for: a variable or an element of one.

#### read puts fields into elements
read 'a[0]' <<< 7; echo "$?"; declare -p a
declare -A h; read 'h[k]' 'h[x y]' rest <<< '1 2 3 4'; declare -p h | grep -o 'x y'; echo "${h[k]} ${h[x y]} $rest"
a=(1 2 3); read 'a[-1]' <<< last; declare -p a
v=1; read 'v[2]' <<< 5; declare -p v
f() { local b; read 'b[1]' <<< in; declare -p b; }; f; echo "${b-unset}"
## STDOUT:
0
declare -a a=([0]="7")
x y
1 2 3 4
declare -a a=([0]="1" [1]="2" [2]="last")
declare -a v=([0]="1" [2]="5")
declare -a b=([1]="in")
unset
## END

#### a subscript that read is given is evaluated once, when its turn comes
i=0; while read "l[i++]"; do :; done <<< $'x\ny\nz'; declare -p l i
i=0; read "m[i++]" "m[i++]" rest <<< 'a b c d'; declare -p m i rest
read x 'n[x]' <<< '3 three'; declare -p n
## STDOUT:
declare -a l=([0]="x" [1]="y" [2]="z" [3]="")
declare -- i="4"
declare -a m=([0]="a" [1]="b")
declare -- i="2"
declare -- rest="c d"
declare -a n=([3]="three")
## END

#### the fields of read go to elements as to variables
IFS=:
read 'a[0]' 'a[1]' <<< 'x:y:z:'; declare -p a
read 'a[0]' 'a[1]' 'a[2]' <<< 'x:y'; declare -p a
read 'a[1]' < /dev/null; echo $?; declare -p a
read -n 2 'a[1]' <<< abcd; declare -p a
read -r 'a[1]' <<< 'a\b'; echo "${a[1]}"
## STDOUT:
declare -a a=([0]="x" [1]="y:z:")
declare -a a=([0]="x" [1]="y" [2]="")
1
declare -a a=([0]="x" [1]="" [2]="")
declare -a a=([0]="x" [1]="ab" [2]="")
a\b
## END

#### an element gets what the attributes of its array make of the value
declare -ai i; read 'i[1]' <<< 2+3; declare -p i
declare -au u; read 'u[1]' <<< xY; declare -p u
declare -al l; declare -n r='l[1]'; read r <<< ABC; declare -p l
declare -ai j; read -a j <<< '1+1 2*3'; declare -p j
declare -ai k; mapfile -t k <<< 4+4; declare -p k
declare -au w; read -a w <<< 'xY z'; declare -p w
## STDOUT:
declare -ai i=([1]="5")
declare -au u=([1]="XY")
declare -al l=([1]="abc")
declare -ai j=([0]="2" [1]="6")
declare -ai k=([0]="8")
declare -au w=([0]="XY" [1]="Z")
## END

#### the subscript in a text is expanded once
declare -A h; k=zz; read 'h[$k]' <<< 1; printf -v 'h[$k$k]' 2; declare 'h[${k}3]=3'
echo "${h[zz]} ${h[zzzz]} ${h[zz3]}"
declare -A q; q2='$k'; printf -v "q[$q2]" x; echo "${!q[@]}"
declare -A w; read 'w["a b"]' <<< 1; echo "${!w[@]}"; unset w
declare -A w; read 'w[a;b & c|d <e >f (g) {h}]' <<< 1; echo "${!w[@]}"; unset w
declare -A w; read 'w["]"]' <<< 1; echo "${!w[@]}"; unset w
declare -A w; printf -v 'w[[b]]' 1; echo "${!w[@]}"
read 'a[$(echo once >&2; echo 2)]' <<< 7 2>&1; declare -p a
set -- 'a[$(echo 2)]'; echo "${!1}"
## STDOUT:
1 2 3
zz
a b
a;b & c|d <e >f (g) {h}
]
[b]
once
declare -a a=([2]="7")
7
## END

#### a name that is none is refused
{ for name in 1x 'a b' 'a[0' 'a]' 'a[0]x' 'a[]' 'a[b]c]' 'a["]' 'a[1]=x b[2]' ''; do
  read "$name" <<< 7; echo "$?"; printf -v "$name" x; echo "$?"
done; } 2> /dev/null
declare -p a 2> /dev/null; echo $?
{ read 1y 2> /dev/null; read x; } <<< $'1\n2'; echo "$x"
{ read x 1y 2> /dev/null; echo $?; read z; } <<< $'1 2\n3'; echo "$x $z"
read -a 1y <<< a 2> /dev/null; echo $?
read -a 'a[1]' <<< a 2> /dev/null; echo $?
mapfile 1y <<< a 2> /dev/null; echo $?
mapfile 'a[1]' <<< a 2> /dev/null; echo $?
set -e; read 1x <<< 7 2> /dev/null || echo caught
## STDOUT:
1
2
1
2
1
2
1
2
1
2
1
2
1
2
1
2
1
2
1
2
1
1
1
1 3
1
1
1
1
caught
## END

#### a subscript that leads nowhere fails the command
{ read 'a[-1]' <<< 7; echo $?; read 'a[@]' <<< 7; echo $?; printf -v 'a[-1]' x; echo $?
read x 'a[-5]' y <<< '1 2 3'; echo "$? $x [$y]"; } 2> /dev/null
declare -p a 2> /dev/null; echo $?
(read 'a[1/0]' <<< 7; echo not reached) 2> /dev/null; echo $?
## STDOUT:
1
1
1
2 1 []
1
1
## END

#### a readonly array keeps its elements
readonly a=(1 2); declare -n r='a[0]' q=a
{ read 'a[0]' <<< 7; echo $?; read x 'a[0]' y <<< '1 2 3'; echo "$? $x [$y]"
read r <<< 7; echo $?; read -a q <<< 7; echo $?; } 2> /dev/null
(r=3; echo not reached) 2> /dev/null; echo $?
declare -p a
set -e; read 'a[0]' <<< 7 2> /dev/null || echo not reached
## status: 1
## STDOUT:
1
2 1 []
1
1
1
declare -ar a=([0]="1" [1]="2")
## END

#### a list does not replace an associative array
declare -A h=([k]=1); declare -n r=h
{ read -a h <<< 'a b'; echo $?; read -a r <<< 'a b'; echo $?; mapfile h <<< a; echo $?; } 2> /dev/null
echo "${h[k]} ${#h[@]}"
## STDOUT:
1
1
1
1 1
## END

#### builtins fill the array that a reference leads to
f() { local -n o=$1; read -ra o <<< 'x y'; }; f r; declare -p r
f() { local -n o=$1; o+=($2); mapfile -t -O 1 o <<< z; }; f m 1; declare -p m
declare -n q=p; declare -n s=q; read 's[1]' <<< v; declare -p p
## STDOUT:
declare -a r=([0]="x" [1]="y")
declare -a m=([0]="1" [1]="z")
declare -a p=([1]="v")
## END

#### a reference to an element reads it
a=(1 '2 x' 3); declare -n r='a[1]'
echo $r "$r" "x${r}y" ${#r} "${r/2/z}" "${r:2}" "${r-unset}" "${r+set}"; printf '<%s>' $r "$r"; echo
cat <<< "$r"; case $r in '2 x') echo case;; esac; [[ $r == 2* ]] && echo match
echo "${!r} ${r@Q}"; echo "[${r[0]}] [${r[@]}] ${#r[@]}"
declare -n e='a[7]'; echo "[$e] [${e-unset}] [${e+set}]"
declare -n all='a[@]'; printf '<%s>' "$all"; echo
declare -A h=([k y]=v); declare -n r='h[k y]'; echo "$r"
## STDOUT:
2 x 2 x x2 xy 3 z x x 2 x set
<2><x><2 x>
2 x
case
match
a[1] '2 x'
[] [] 0
[] [unset] []
<1><2 x><3>
v
## END

#### a reference to an element assigns to it
a=(1 2 3); declare -n r='a[1]'
r=x; echo "${a[*]}"; r+=y; echo "${a[*]}"; read r <<< z; echo "${a[*]}"; printf -v r p; echo "${a[*]}"
r=5; ((r++, r += 2)); echo "${a[*]} $((r * 2))"; let r=3; echo "${a[*]}"
declare r=d; echo "${a[*]}"; declare -p r
f() { local -n o=$1; o=$2; }; f r in; echo "${a[*]}"; f 'a[0]' first; echo "${a[*]}"
declare -n e='a[5]'; : "${e:=new}"; echo "${a[5]}"
set -- -a; getopts a r; echo "${a[*]}"
select r in one two; do break; done <<< 2 2> /dev/null; echo "${a[*]}"
unset r; echo "${!a[*]}"; declare -p r
declare -n n='none[2]'; n=v; declare -p none
## STDOUT:
1 x 3
1 xy 3
1 z 3
1 p 3
1 8 3 16
1 3 3
1 d 3
declare -n r="a[1]"
1 in 3
first in 3
new
first a 3 new
first two 3 new
0 2 5
declare -n r="a[1]"
declare -a none=([2]="v")
## END

#### each use of a reference evaluates the subscript once
i=0; a=(1 2 3); declare -n r='a[i++]'
echo $r $r; r=5; echo "${a[2]} $i"
declare -A h=([zz]=1); k=zz; declare -n r='h[$k]'; echo $r; r=5; echo "${h[zz]}"; k=new; r=6; echo "${h[new]}"
a=(1 2 3); declare -n r='a[$(echo ran >&2; echo 1)]'; { echo $r; r=7; } 2>&1; echo "${a[1]}"
## STDOUT:
1 2
5 3
1
5
6
ran
2
ran
7
## END

#### a reference to an element evaluates its subscript for each read and write of an expression
a=(1 2 3); i=0; declare -n r='a[i++]'; ((r += 5)); echo "$i ${a[*]}"
declare -n r='a[$(echo ran >&2; echo 1)]'; { ((r++)); ((r = 9)); } 2>&1; echo "${a[*]}"
## STDOUT:
2 1 6 3
ran
ran
ran
1 9 3
## END

#### a reference to an element is no array
a=(1 2 3); declare -n r='a[1]'
(r[0]=9; echo not reached) 2> /dev/null; echo $?
(r=(7 8); echo not reached) 2> /dev/null; echo $?
{ read -a r <<< 'x y'; echo $?; read 'r[2]' <<< x; echo $?; printf -v 'r[0]' x; echo $?; mapfile r <<< x; echo $?; } 2> /dev/null
declare -p a r
## STDOUT:
1
1
1
1
1
1
declare -a a=([0]="1" [1]="2" [2]="3")
declare -n r="a[1]"
## END

#### set -u and a reference to an element
a=(1); declare -n r='a[1]'
(set -u; echo $r; echo not reached) 2> /dev/null; echo $(( $? != 0 ))
(set -u; echo "${r-unset}"; r=2; echo $r)
(set -u; read 'a[$x]' <<< 7; echo not reached) 2> /dev/null; echo $(( $? != 0 ))
## STDOUT:
1
unset
2
1
## END

#### an assignment in front of a command makes no element
a=(1 2 3); declare -n r='a[1]'; f() { echo "$r"; }
r=9 f; r=9 eval 'echo "$r"'; r=9 env | grep '^r='; declare -p a r
## STDOUT:
9
9
r=9
declare -a a=([0]="1" [1]="2" [2]="3")
declare -n r="a[1]"
## END

#### getopts takes no element, except through a reference
set -- -a -b
getopts ab 'o[1]' 2> /dev/null; echo "$? $OPTIND"; declare -p o 2> /dev/null; getopts ab o; echo "$? $o"
OPTIND=1; declare -n r='a[1]'; getopts ab r; echo $?; declare -p a r
getopts ab 1x 2> /dev/null; echo $?
## STDOUT:
1 2
0 b
0
declare -a a=([1]="a")
declare -n r="a[1]"
1
## END

#### wait -p takes an element
i=0; true & wait -n -p 'a[i++]'; echo $?; [[ ${a[0]} == $! ]] && echo same; echo $i
true & wait -n -p 1x 2> /dev/null; echo $?
## STDOUT:
0
same
1
1
## END

#### coproc follows a reference
declare -n r=a; coproc r { read -r; }; echo "${#a[@]} ${a_PID+set}"; declare -p r; echo >&"${a[1]}"; wait
## STDOUT:
2 set
declare -n r="a"
## END

#### a loop makes a reference stand for one variable after the other
x=1 y=2 a=(3 4); declare -n r
for r in x y 'a[1]'; do echo "$r"; r=new; done; echo "$x $y ${a[1]}"; declare -p r
for r in x '1 y' z; do echo in; done 2> /dev/null; echo $?; declare -p r
## STDOUT:
1
2
4
new new new
declare -n r="a[1]"
in
1
declare -n r="x"
## END

#### a declaration is about what a reference stands for
declare -n r=a; declare r=5; declare -p r a
declare -i r; r=2+3; declare r+=1; export r; declare -p r a
readonly r=7; declare -p r a
declare -n q=b; f() { declare -g q=1; declare q=own; declare -p q; }; f; declare -p q b
c=1; f() { local -n o=$1; export o; }; f c; declare -p c
## STDOUT:
declare -n r="a"
declare -- a="5"
declare -n r="a"
declare -ix a="6"
declare -n r="a"
declare -irx a="7"
declare -- q="own"
declare -n q="b"
declare -- b="1"
declare -x c="1"
## END

#### a reference can stand only for what can be assigned
for name in 1x 'a b' 'a[1]x' 'a[]' '' r; do declare -n r="$name" 2> /dev/null; echo $?; declare -p r 2> /dev/null; done
a=(1 2); declare -n a=b 2> /dev/null; echo $?; declare -p a
x=5; declare -n x 2> /dev/null; echo $?; declare -p x
declare -n r; r=x; declare -p r; r=6; echo $x
declare -n e; read e <<< 'x y' 2> /dev/null; echo $?; printf -v e 'x[1]'; declare -p e; e=7; declare -p x
## STDOUT:
1
1
1
1
1
1
1
declare -a a=([0]="1" [1]="2")
1
declare -- x="5"
declare -n r="x"
6
1
declare -n e="x[1]"
declare -a x=([0]="6" [1]="7")
## END

#### a reference without a target becomes the array that it gets
declare -n r; { r=(1 2); } 2> /dev/null; declare -p r
declare -n q; read -a q <<< '1 2' 2> /dev/null; declare -p q
declare -n m; { mapfile -t m <<< 1; } 2> /dev/null; declare -p m
## STDOUT:
declare -a r=([0]="1" [1]="2")
declare -a q=([0]="1" [1]="2")
declare -a m=([0]="1")
## END

#### references in a circle lead nowhere
declare -n r=s; declare -n s=r
{ echo "[$r] ${r-unset}"; read r <<< 3; echo $?; printf -v r 3; echo $?; } 2> /dev/null
(r=3; echo not reached) 2> /dev/null; echo $?
declare -p r s
{ read -a r <<< 3; echo $?; } 2> /dev/null; declare -p r s
## STDOUT:
[] unset
1
1
1
declare -n r="s"
declare -n s="r"
0
declare -a r=([0]="3")
declare -n s="r"
## END

#### a subscript that leads back to itself is an error
declare -n r='a[r]' q='b[p]' p='a[q]'
(echo "[$r]"; echo not reached) 2> /dev/null; echo $?
(r=1; echo not reached) 2> /dev/null; echo $?
(echo "[$q]"; echo not reached) 2> /dev/null; echo $?
a=(1); x='a[x]'; (echo $((x)); echo not reached) 2> /dev/null; echo $?
## STDOUT:
1
1
1
1
## END

#### the name behind a reference
a=5; declare -n r=a; declare -n q=r; echo "${!r} ${!q} $q"; b=a; declare -n r=b; echo "${!r}"
declare -n n=nosuch; echo "${!n}"
## STDOUT:
a a 5
b
nosuch
## END

#### a declaration runs the subscript only for an element that gets a value
exec 3>&1
k='$(echo ran >&3; echo 1)'
declare -A h; declare "h[$k]"; declare -A "h[$k]"; declare -p h
declare -i "x[$k]"; f() { local "x[$k]"; typeset "y[$k]"; declare -g "z[$k]"; }; f
readonly w=1; declare "w[$k]=1" 2> /dev/null; echo $?
readonly -A v=([1]=1); declare "v[$k]=1" 2> /dev/null; echo $?
g() { local w; declare -g "w[$k]=1"; }; g 2> /dev/null; echo $?
a=(1); declare -A "a[$k]=1" 2> /dev/null; echo $?
export "x[$k]=1" 2> /dev/null; readonly "x[$k]=1" 2> /dev/null
declare -n "r[$k]=x" 2> /dev/null; echo $?
echo now; declare "a[$k]=2"; declare -p a
## STDOUT:
declare -A h
1
1
1
1
1
now
ran
declare -a a=([0]="1" [1]="2")
## END

#### a reference runs its subscript only for what is there
exec 3>&1
declare -n r='w[$(echo ran >&3; echo 1)]'
unset r; echo "${#r}"; export r 2> /dev/null; declare -i 'r[0]' 2> /dev/null; echo $?
readonly -a w=(1 2); declare r=1 2> /dev/null; echo $?
echo now; echo "${#r}"
f() { local -n p; declare 'p[$(echo ran >&3; echo 1)]=5' 2> /dev/null; echo $?; }; f
declare -n p; declare 'p[$(echo ran >&3; echo 1)]=5' 2> /dev/null; echo $?; declare -p p
( set -u; declare -n q='none[$(echo ran >&3; echo 1)]'; echo $((q)) ) 2> /dev/null; echo $?
## STDOUT:
0
1
1
now
ran
1
1
ran
0
declare -a p=([1]="5")
1
## END

#### only read and mapfile convert the elements of a list
declare -u BASH_REMATCH; [[ abc =~ b ]]; echo "${BASH_REMATCH[0]}"
declare -au u; compgen -V u -W 'ab c'; declare -p u
declare -ai i; compgen -V i -W '1+1 2'; declare -p i
read -a i <<< '1+1 2'; declare -p i; mapfile -t u <<< ab; declare -p u
## STDOUT:
b
declare -au u=([0]="ab" [1]="c")
declare -ai i=([0]="1+1" [1]="2")
declare -ai i=([0]="2" [1]="2")
declare -au u=([0]="AB")
## END

#### an error in an integer array keeps the elements before it
( declare -ai a=(7 8); trap 'declare -p a' EXIT; read -a a <<< '1 1/0 3'; echo not reached ) 2> /dev/null
( declare -ai a=(7 8); trap 'declare -p a' EXIT; mapfile a <<< $'2\n1/0\n3'; echo not reached ) 2> /dev/null; echo $?
## STDOUT:
declare -ai a=([0]="1")
declare -ai a=([0]="2")
1
## END

#### a string is the first element of the array that it becomes
v=1; v[-1]=5; declare -p v; v=1; read 'v[-1]' <<< 6; declare -p v; declare x; x[-1]=7; declare -p x
declare y; declare 'y[-1]=1' 2> /dev/null; echo $?
( set -e; v=1; (exit 3) & wait -n -p 'v[-1]' || echo "rc $?"; echo "${#v[@]}" )
( set -e; v=1; (exit 3) & wait -n -p 'v[-2]' || echo not reached; echo not reached ) 2> /dev/null; echo $?
## STDOUT:
declare -a v=([0]="5")
declare -a v=([0]="6")
declare -a x=([0]="7")
1
rc 3
1
1
## END

#### an element cannot become a reference
v=1; declare -n 'v[0]=w' 2> /dev/null; echo $?; declare -p v
declare -n 'u[0]=w' 2> /dev/null; echo $?; declare -p u 2> /dev/null || echo none
f() { local -n 'v[0]=w' 2> /dev/null; echo $?; declare -p v; }; f
declare -n r=v; declare -n 'r[0]=w' 2> /dev/null; echo $?; declare -p r
## STDOUT:
1
declare -- v="1"
1
none
1
declare -- v="1"
1
declare -n r="v"
## END

#### a function declares what its own reference stands for
f() { local -n r=$1; declare r=5; echo "$? ${v-unset}"; declare -p r; }; v=1; f v; echo $v
f() { local -n r=$1; local r=abc; echo "$? ${v-unset}"; }; f v; echo $v
f() { local -n r=$1; local r; echo "$? ${v-unset}"; }; f v; echo $v
f() { local -n r=$1; declare -i r=2+3; declare -p v; declare r+=4; declare -p v; }; f v; echo $v
f() { local -n r=$1; declare -a r=(1 2); declare -p v; declare 'r[1]=x'; declare -p v; }; f v; echo $v
f() { local -n r=$1; declare +n r; declare -p r; local -n r=w; declare -p r; }; f v
f() { local -n r=$1; g; }; g() { declare r=5; echo "$r $v"; }; f v
f() { local -n r='a[1]'; declare r=5; echo $?; declare -p r; }; a=(1 2); f; declare -p a
f() { local -n r; declare r=5 2> /dev/null; echo $?; declare r=v; echo "$r"; }; f
readonly w=1; f() { local -n r=w; declare r=5 2> /dev/null; echo "$? $w"; }; f
## STDOUT:
0 5
declare -n r="v"
1
0 abc
1
0 unset
1
declare -i v="5"
declare -i v="9"
1
declare -a v=([0]="1" [1]="2")
declare -a v=([0]="1" [1]="x")
1
declare -- r="v"
declare -n r="w"
5 1
0
declare -n r="a[1]"
declare -a a=([0]="1" [1]="2")
1
1
1 1
## END

#### with assoc_expand_once the subscript of a reference stands for itself
shopt -s assoc_expand_once; k=x; declare -n r='h[$k]'
keys() { [[ -v h[x] ]] && echo "x: ${h[x]}"; echo "${#h[@]}"; }
declare -A h; read r <<< 2; keys; printf -v r 3; keys; declare r=4; keys
r=5; keys; export r=6 2> /dev/null; keys; set -- -a; getopts a r; keys
unset r; keys
## STDOUT:
1
1
1
x: 5
2
x: 6
2
x: a
2
x: a
1
## END

#### wait -n -p makes a reference to no variable a variable
is_pid() { [[ $1 == [1-9]*([0-9]) ]] && echo pid; }
declare -n r; (exit 3) & wait -n -p r; echo $?; is_pid "$r"; echo "${!r-none}"
declare -n s=none; (exit 3) & wait -n -p s; echo $?; is_pid "$s"; echo "${none-unset}"
declare -n t=v; v=1; (exit 3) & wait -n -p t; echo $?; is_pid "$v"; declare -p t
## STDOUT:
3
pid
none
3
pid
unset
3
pid
declare -n t="v"
## END

#### unset leaves a reference that has no element
declare -n r; unset 'r[1]'; echo $?; declare -p r; unset 'r[@]'; declare -p r
declare -n q='a[1]'; a=(1 2); unset 'q[1]'; echo $?; declare -p a; unset q; declare -p a q
## STDOUT:
0
declare -n r
declare -n r
0
declare -a a=([0]="1" [1]="2")
declare -a a=([0]="1")
declare -n q="a[1]"
## END

#### export -n makes no variable
declare -n r=nope; export -n r; echo $?; declare -p nope 2> /dev/null || echo none
export -n nope; echo $?; declare -p nope 2> /dev/null || echo none
export -n nope=1; declare -p nope
## STDOUT:
0
none
0
none
declare -- nope="1"
## END

#### a loop changes the last of several references
x=1 y=2 z=3; declare -n a=b b=x; for a in y z; do echo $a $b; done; declare -p a b x
declare -n b=x; for a in b; do echo not reached; done 2> /dev/null; echo $?; declare -p a b
## STDOUT:
2 2
3 3
declare -n a="b"
declare -n b="z"
declare -- x="1"
1
declare -n a="b"
declare -n b="x"
## END

#### an array does not become one of the other kind
a=(1 2); declare -A a 2> /dev/null; echo $?; declare -p a
declare -A h=([x]=1); declare -a h 2> /dev/null; echo $?; echo "${h[x]}"; readonly -a h; echo $?; echo "${h[x]}"
f() { local -A a=([x]=1); echo "${a[x]}"; local -a a=(1) 2> /dev/null; echo $?; }; f
( declare -A a=([x]=1); echo not reached ) 2> /dev/null; echo $?
## STDOUT:
1
declare -a a=([0]="1" [1]="2")
1
1
0
1
1
1
1
## END

#### an expression has its value although the reference leads nowhere
declare -n r=s s=r; echo $((r=5)) 2> /dev/null; ((r=5)) 2> /dev/null; echo $?
declare -n q; echo $((q=5)) 2> /dev/null; declare -p q
## STDOUT:
5
0
5
declare -n q
## END

#### a quoted list for an array drops the subscript unread
exec 3>&1
t=e; declare -a 't[$(echo ran >&3; echo 1)]=(1 2)'; echo $?; declare -p t
declare -a 't[$(echo ran >&3; echo 1)]+=(3)'; declare -p t
declare -A 'h[$(echo ran >&3; echo 1)]=([a]=1)'; echo $?; declare -p h
f() { local i=7; local -a 'v[$(echo ran >&3; echo 1)]=(1 2)'; declare -p v; declare -ga 'g[$(echo ran >&3; echo 1)]=($i [i]=3)'; }; f; declare -p g
t=s; declare -n r=t; declare -a 'r=(4 5)'; declare -p r t
declare -a 'r[$(echo ran >&3; echo 1)]=(6)' 2> /dev/null; echo $?; declare -p r t
declare -n q='t[1]'; declare -a 'q=(7)'; declare -p q t
readonly t; declare -a 't[$(echo ran >&3; echo 1)]=($(echo ran >&3; echo 1))' 2> /dev/null; echo $?; declare -p t
## STDOUT:
0
declare -a t=([0]="1" [1]="2")
declare -a t=([0]="1" [1]="2" [2]="3")
0
declare -A h=([a]="1" )
declare -a v=([0]="1" [1]="2")
declare -a g=([0]="7" [7]="3")
declare -n r="t"
declare -a t=([0]="4" [1]="5")
0
declare -a r=([0]="6")
declare -a t=([0]="4" [1]="5")
declare -n q="t[1]"
declare -a t=([0]="7")
1
declare -ar t=([0]="7")
## END

#### a quoted list is read as one without quotes
exec 3>&1; x='1 $(echo no >&3)'
declare -a "t=(\$x 'a b' \"c d\" {e,f} [9]=g \$(echo ran >&3; echo h i) # end
j)"; declare -p t
declare -ai 'n=(1+1 2)'; declare -p n; declare -a 'e=()'; declare -p e
declare -a 'p=(1 2) ' 'o=(1 2' 'l=(3)'; declare -p p o l
declare 's=(1 2)'; declare -p s
readonly -a 'c=(1 2)'; declare -p c
(declare -a 'z=(a;echo ran >&3)'; echo not reached) 2> /dev/null; echo $?
(declare -a 'z=(a) b=(c)'; echo not reached) 2> /dev/null; echo $?
## STDOUT:
ran
declare -a t=([0]="1" [1]="\$(echo" [2]="no" [3]=">&3)" [4]="a b" [5]="c d" [6]="e" [7]="f" [9]="g" [10]="h" [11]="i" [12]="j")
declare -ai n=([0]="2" [1]="2")
declare -a e=()
declare -a p=([0]="(1 2) ")
declare -a o=([0]="(1 2")
declare -a l=([0]="3")
declare -- s="(1 2)"
declare -ar c=([0]="1" [1]="2")
1
1
## END

#### declare +a and +A do not take away an array
exec 3>&1; exec 2> /dev/null
a=(1); declare -A h=([x]=1)
declare +a 'a[$(echo ran >&3; echo 1)]=5'; echo $?; declare +a a; echo $?; declare +A 'h[$(echo ran >&3; echo 1)]=5'; echo $?; declare +A h; echo $?
declare +a a=5 b=2; echo $?; declare -p a b h
declare +A 'a[$(echo ran >&3; echo 1)]=5'; echo $?; declare -p a
declare +a 'new[$(echo ran >&3; echo 1)]=5'; echo $?; s=1; declare +a s; echo $?; declare +a 's[$(echo ran >&3; echo 1)]=5'; echo $?
declare +a l=(1 2); echo $?; declare -p l
f() { local +a a; echo $?; declare -p a; local +a 'v[$(echo ran >&3; echo 1)]=5'; echo $?; declare -g +a 'a[$(echo ran >&3; echo 1)]=5'; echo $?; }; f
declare -a +a 'a[$(echo ran >&3; echo 1)]=5'; echo $?; declare -p a
export -A 'a=($(echo ran >&3; echo 1))'; echo $?; export -A a=5; echo $?; declare -p a; readonly -a h=5; echo $?; declare -p h
## STDOUT:
1
1
1
1
1
declare -a a=([0]="1")
declare -- b="2"
declare -A h=([x]="1" )
ran
0
declare -a a=([0]="1" [1]="5")
1
0
ran
0
1
declare -a l=([0]="1" [1]="2")
0
declare -- a
1
1
2
declare -a a=([0]="1" [1]="5")
1
1
declare -ax a=([0]="1" [1]="5")
1
declare -Ar h=([x]="1" )
## END

#### declare +n with an element gives the value to what the reference stands for
exec 3>&1; exec 2> /dev/null
t=s; declare -n r='t[1]'; declare +n 'r[$(echo ran >&3; echo 1)]=5'; echo $?; declare -p r t
declare +n r=5; echo $?; declare -p r t
declare -n r=t; declare +n 'r[$(echo ran >&3; echo 1)+1]=6'; echo $?; declare -p r t
declare -n r=t; declare +n r=(1 2); declare -p r t
declare -n r=t; declare +n r; declare -p r t
declare -n r=t; declare +n 'r[-5]=6'; echo $?; declare -p r
readonly t; declare -n r=t; declare +n 'r[$(echo ran >&3; echo 1)]=5'; echo $?; declare -p r
## STDOUT:
1
declare -n r="t[1]"
declare -- t="s"
0
declare -- r="t[1]"
declare -a t=([0]="s" [1]="5")
ran
0
declare -- r="t"
declare -a t=([0]="s" [1]="5" [2]="6")
declare -- r="t"
declare -a t=([0]="1" [1]="2")
declare -- r="t"
declare -a t=([0]="1" [1]="2")
1
declare -n r="t"
1
declare -n r="t"
## END

#### the length of an element through a reference under set -u
exec 3>&1; exec 2> /dev/null; set -u
t=s; declare -n r='t[$(echo ran >&3; echo 1)]'; (echo "${#r}"; echo not reached); echo $?
declare -n q='t[0]'; (echo "${#q}"; echo not reached); echo $?
declare -A h=([k]=abc); declare -n r='h[none]'; echo "${#r}"; declare -n r='h[k]'; echo "${#r}"
a=(x); declare -n r='a[$(echo ran >&3; echo 1)]'; echo "${#r}"; (echo "$r"; echo not reached); echo $?
(echo "${#t[$(echo ran >&3; echo 1)]}"; echo not reached); echo $?; (echo "${#none[$(echo ran >&3; echo 1)]}"; echo not reached); echo $?; echo "${#a[5]}"
## STDOUT:
1
1
0
3
ran
0
ran
1
1
1
0
## END

#### a reference of a function with the name of its target stands for the global variable
f() { local -n v=$1; echo "[$v]"; v=new; echo "[$v]"; }; v=old; f v 2> /dev/null; echo "$v"
unset v; f v 2> /dev/null; echo "$v"
f() { declare -n v=$1; v+=x; ((v2 = 1)); read w <<< "$v"; printf -v v '%s-%s' "$v" "$w"; }; v=a; f v 2> /dev/null; echo "$v"
f() { local -n v=$1; ((v++)); ((v += 3)); : "${w:=$v}"; echo "$((v * 2)) $w"; }; v=1; unset w; f v 2> /dev/null; echo "$v"
f() { local -n v=$1; for v in a b; do echo "$v"; done; }; f v 2> /dev/null; echo "$v"
f() { local -n v=$1; echo "${v+set} ${v:-none} ${#v} ${v#b}"; [[ -v v ]]; echo $?; }; f v 2> /dev/null; unset v; f v 2> /dev/null
f() { local -n v=$1; set -u; echo "$v"; }; v=set; f v 2> /dev/null
## STDOUT:
[old]
[new]
new
[]
[new]
new
ax-ax
10 5
5
a
b
b
set b 1 
0
 none 0 
1
set
## END

#### a reference to an array of its own name
f() { local -n v=$1; echo "${v[@]} ${#v[@]} ${!v[@]} ${v[1]}"; v[1]=x; v+=(q); }; v=(a b c); f v 2> /dev/null; declare -p v
f() { local -n v=$1; v=(x y); }; f v 2> /dev/null; declare -p v; unset v; f v 2> /dev/null; declare -p v
f() { local -n v=$1; v[2]=x; }; unset v; f v 2> /dev/null; declare -p v
f() { local -n v=$1; mapfile -t v <<< line; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; echo "${v[k]} ${!v[@]}"; v[k]+=z; }; unset v; declare -A v=([k]=1); f v 2> /dev/null; declare -p v
f() { local -n v=$1; unset 'v[1]'; }; unset v; v=(a b c); f v 2> /dev/null; declare -p v
## STDOUT:
a b c 3 0 1 2 b
declare -a v=([0]="a" [1]="x" [2]="c" [3]="q")
declare -a v=([0]="x" [1]="y")
declare -a v=([0]="x" [1]="y")
declare -a v=([2]="x")
declare -a v=([0]="line")
1 k
declare -A v=([k]="1z" )
declare -a v=([0]="a" [2]="c")
## END

#### a reference to its own name skips the variables of the functions around it
f() { local -n v=$1; echo "f $v"; v=new; }; g() { local v=mid; f v; echo "g $v"; }; v=old; g 2> /dev/null; echo "$v"
f() { local -n v=$1; v[1]=x; }; g() { local -a v=(l); f v; declare -p v; }; v=(old); g 2> /dev/null; declare -p v
g() { local -n v=$1; echo "g $v"; v+=g; }; f() { local -n v=$1; echo "f $v"; g v; v+=f; }; unset v; v=old; f v 2> /dev/null; echo "$v"
f() { local -n v=$1; v+=x; if ((n++ < 3)); then f v; fi; v+=y; }; f v 2> /dev/null; echo "$v"
g() { echo "g $v"; v=new; }; f() { local -n v=$1; g; }; v=old; f v 2> /dev/null; echo "$v"
g() { local v=5; echo "g $v"; v=6; declare -g v=7; }; f() { local -n v=$1; g; echo "f $v"; }; v=old; f v 2> /dev/null; echo "$v"
g() { echo "g $v"; v=8; }; f() { local -n v=$1; v=7 g; echo "f $v"; v=9 eval 'echo "eval $v"'; echo "f $v"; }; v=old; f v 2> /dev/null; echo "$v"
f() { local -n v=$1; (v=sub; echo "$v"); echo "$v $(echo "$v"; v=sub)"; }; f v 2> /dev/null
h() { unset v; echo "h $v"; v=h; }; f() { local -n v=$1; h; echo "f $v"; declare -p v; }; g() { local v=mid; f v; declare -p v; }; v=old; g 2> /dev/null; echo "$v"
## STDOUT:
f old
g mid
new
declare -a v=([0]="l")
declare -a v=([0]="old" [1]="x")
f old
g old
oldgf
oldgfxxxxyyyy
g old
new
g 5
f 7
7
g 7
f old
eval 9
f old
old
sub
old old
h mid
f h
declare -- v="h"
declare -- v="h"
old
## END

#### what is about the reference itself leaves the variable of its name alone
f() { local -n v=$1; declare -p v; [[ -R v ]]; echo $?; local; }; v=old; f v 2> /dev/null; declare -p v
f() { local -n v=$1; unset v; declare -p v; v=5; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; unset -n v; echo "[$v]"; v=5; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; declare -n v=w; v=5; }; f v 2> /dev/null; declare -p v w
f() { local -n v=w; local -n v=v; v=6; }; f 2> /dev/null; declare -p v w
f() { local -n v=$1; local v=9; declare -p v; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; declare +n v; declare -p v; v=7; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; declare -i v; v=1+1; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; declare -r v; v=3; echo in; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; v=3 declare -p v; v=4 local v; echo "$v"; }; f v 2> /dev/null; declare -p v
f() { local -n v=$1; export v; readonly v; unset v; echo $?; }; f v 2> /dev/null; declare -p v
## STDOUT:
declare -n v="v"
0
declare -n v="v"
declare -- v="old"
declare -- v
declare -- v="old"
[]
declare -- v="old"
declare -- v="old"
declare -- w="5"
declare -- v="6"
declare -- w="5"
declare -n v="v"
declare -- v="6"
declare -- v="v"
declare -- v="6"
declare -- v="1+1"
in
declare -- v="3"
declare -x v="3"
4
declare -- v="3"
1
declare -rx v="3"
## END

#### a reference that an assignment in front of a command hid leaves no trace
h() { :; }
try() {
  w=W v=V; export w; f v; echo "$1: ${w@A} ${v@A}"
}
f() { local -n v=$1; g w; }
g() { local -n w=$1; v=1 true; w=G; }; try true
g() { local -n w=$1; v=1 h; w=G; }; try function
g() { local -n w=$1; v=1 eval 'v=2'; w=G; }; try eval
g() { local -n w=$1; v=3 w=4 true; w=G; }; try both
g() { local -n w=$1; w=4 v=3 h; w=G; v=F; }; try 'other order'
file=$(mktemp); echo 'w=S' > "$file"
g() { local -n w=$1; v=4 . "$file"; }; try file; rm "$file"
g() { local -n w=$1; IFS=, a=1 v=2 read x w <<< 1,2; }; try read
g() { local -n w=$1; v=1 true; w=G; return 3; }; try return
g() { local -n w=$1; v=1 h; w=G; unset v; }; try unset
## STDOUT:
true: declare -x w='G' v='V'
function: declare -x w='G' v='V'
eval: declare -x w='G' v='V'
both: declare -x w='G' v='V'
other order: declare -x w='G' v='F'
file: declare -x w='S' v='V'
read: declare -x w='2' v='V'
return: declare -x w='G' v='V'
unset: declare -x w='G' v='V'
## END

#### the globals are there again after functions that end early
f() { local -n v=$1; g w; }
g() { local -n w=$1; v=1 true; w=G; : ${none?}; }
(w=W v=V; trap 'echo "${w@A} ${v@A}"' EXIT; f v) 2> /dev/null; echo $?
g() { local -n w=$1; v=1 true; w=G; : $((1 / 0)); }
w=W v=V; f v 2> /dev/null
echo "${w@A} ${v@A}"
g() { local -n w=$1; v=1 true; w=G; exit 4; }
(w=W v=V; trap 'w=T; echo "$w $v"' EXIT; f v); echo $?
## STDOUT:
w='G' v='V'
1
w='G' v='V'
T V
4
## END

#### references to their own names over many calls with assignments in front
a=A b=B c=C
f1() { local -n a=$1; f2 b; a+=1; b+=1; c+=1; }
f2() { local -n b=$1; f3 c; a=x true; b+=2; }
f3() { local -n c=$1; a=x b=y true; b=z f4; c+=3; a+=3; }
f4() { a=q c=q eval 'a+=4'; b+=4; }
f1 a; echo "$a $b $c"; f1 a; echo "$a $b $c"; declare -p a b c
r() { local -n a=$1; if (($2)); then b=x r a $(($2 - 1)); a=y true; fi; a+=$2; }
a=A b=B; r a 3; echo "$a $b"; declare -p a b
r() { local -n "$1=$1"; local k=$2; if ((k)); then a=x b=y true; r "$3" $((k - 1)) "$1"; a=z true; fi; a+=$k; b+=$k; }
a=A b=B; r a 4 b; echo "$a $b"; declare -p a b
## STDOUT:
A31 B21 C31
A3131 B2121 C3131
declare -- a="A3131"
declare -- b="B2121"
declare -- c="C3131"
A0123 B
declare -- a="A0123"
declare -- b="B"
A01234 B01234
declare -- a="A01234"
declare -- b="B01234"
## END

#### a reference that unset in another function brings back stands for the global again
f0() { local -n b=b; b=1 f1; b+=2; }
f1() { unset b; }
b=B; f0; f0; echo "$b"; declare -p b
f0() { local -n a=a; f1; a+=3; }
f1() { local a=4; f2; a+=5; }
f2() { unset a; a+=6; }
a=A; f0; echo "$a"; declare -p a
## STDOUT:
B22
declare -- b="B22"
A653
declare -- a="A653"
## END

#### a reference gets its own name as the target later
f() { local -n v; v=v; echo "$v"; v=new; }; v=old; f 2> /dev/null; echo "$v"
g() { v=v; }; f() { local -n v; g; echo "$v"; v=3; }; f 2> /dev/null; echo "$v"
f() { local v=v; local -n v; echo "$v"; v=4; }; f 2> /dev/null; echo "$v"
f() { local -n v; read v <<< v; echo "$v"; v=5; }; f 2> /dev/null; echo "$v"
declare -n r=r 2> /dev/null; echo $?
f() { declare -gn q=q; echo "[$q]"; }; f 2> /dev/null; declare -p q
## STDOUT:
old
new
new
3
3
4
4
5
1
[]
declare -n q="q"
## END

#### unset expands the key that it gets as text
show() { for key in "${!h[@]}"; do printf '<%s>\n' "$key"; done | LC_ALL=C sort | paste -sd' '; }
declare -A h=([a b]=1 [x]=2 ['$k']=3 ['a]b']=4 ['"q"']=5); k='a b'; HOME=/home/x; h[~]=6
unset 'h[$k]'; echo $?; show
k='a]b'; unset 'h["$k"]'; show
unset 'h[$(echo x)]'; show
unset 'h[\$k]' 'h[~]' "h['\"q\"']"; show
unset 'h[~]'; echo $?; echo ${#h[@]}
## STDOUT:
0
<"q"> <$k> </home/x> <a]b> <x>
<"q"> <$k> </home/x> <x>
<"q"> <$k> </home/x>

0
0
## END

#### unset expands a key only once
show() { for key in "${!h[@]}"; do printf '<%s>\n' "$key"; done | LC_ALL=C sort | paste -sd' '; }
declare -A h=([zz]=1 ['$k']=2 ['$(echo ran >&2)']=3); k=zz
x='$k'; unset 'h[$x]'; show
x='$(echo ran >&2)'; unset 'h[$x]' 2>&1; show
x='$k'; h['$k']=2; unset "h[$x]"; show
## STDOUT:
<$(echo ran >&2)> <zz>
<zz>
<$k>
## END

#### a key that unset gets in an element written out is not expanded again
show() { for key in "${!h[@]}"; do printf '<%s>\n' "$key"; done | LC_ALL=C sort | paste -sd' '; }
k=zz; code='$(echo ran >&2; echo zz)'
fill() { declare -gA h=([zz]=1 ['$k']=2 [$code]=3); }
fill; unset h["$code"] 2>&1; show
fill; command unset -v h["$code"] 2>&1; show
fill; x=1 unset x h["$code"] 'h[$k]' 2>&1; show
fill; declare -n r=h; unset r['$k'] 2>&1; show
fill; builtin unset h["$code"] 2>&1; show
fill; unset "h[$code]" 2>&1; show
fill; name=unset; $name h["$code"] 2>&1; show
## STDOUT:
<$k> <zz>
<$k> <zz>
<$k>
<$(echo ran >&2; echo zz)> <zz>
ran
<$(echo ran >&2; echo zz)> <$k>
ran
<$(echo ran >&2; echo zz)> <$k>
ran
<$(echo ran >&2; echo zz)> <$k>
## END

#### what unset does with keys that are special or no keys
show() { for key in "${!h[@]}"; do printf '<%s>\n' "$key"; done | LC_ALL=C sort | paste -sd' '; }
declare -A h=([@]=1 ['*']=2 [']']=3 [a]=4); close=']'
unset 'h[$close]'; show
unset "h[$close]"; echo $?
unset 'h[$none]' 2> /dev/null; echo $?; show
unset "h[']"; echo $?; show
declare -A e; unset 'e[$(echo ran >&2; echo a)]' 2>&1; echo $?
unset 'nothing[$(echo ran >&2; echo a)]' 2>&1; echo $?
readonly h; unset 'h[$(echo ran >&2; echo a)]' 2>&1 | grep -cx ran; show
## STDOUT:
<*> <@> <a>
0
1
<*> <@> <a>
0
<*> <@> <a>
ran
0
0
0
<*> <@> <a>
## END

#### with assoc_expand_once unset and test -v take the key as it is
show() { for key in "${!h[@]}"; do printf '<%s>\n' "$key"; done | LC_ALL=C sort | paste -sd' '; }
shopt -s assoc_expand_once
declare -A h=([zz]=1 ['$k']=2 ['$(echo ran >&2)']=3); k=zz
test -v 'h[$k]'; echo $?; unset 'h[$k]'; show; test -v 'h[$k]'; echo $?
[ -v 'h[$(echo ran >&2)]' ]; echo $?; unset 'h[$(echo ran >&2)]'; show
[[ -v 'h[$k]' ]]; echo $?
## STDOUT:
0
<$(echo ran >&2)> <zz>
1
0
<zz>
0
## END

#### test -v expands the key that it gets as text
declare -A h=([a b]=1 ['a]b']=2 ['"q"']=3 ['$k']=4); k='a b'
test -v 'h[$k]'; echo $?; [ -v 'h["$k"]' ]; echo $?; test -v "h[$k]"; echo $?
k='a]b'; test -v 'h[$k]'; echo $?; test -v "h[$k]"; echo $?
k='"q"'; test -v 'h[$k]'; echo $?; test -v "h[$k]"; echo $?
k=none; test -v 'h[$k]'; echo $?; test -v 'h[\$k]'; echo $?
test -v 'h[$(echo ran >&2; echo "a b")]' 2>&1; echo $?
declare -n r=h; k='a b'; test -v 'r[$k]'; echo $?
test -v 'h[$none]' 2> /dev/null; echo $?
[ ! -v 'h[$k]' -o -v 'h[$k]' ]; echo $?
(test -v 'h[${none?}]'; echo no) 2> /dev/null; echo $?
## STDOUT:
0
0
0
0
1
0
1
1
0
ran
0
0
1
0
1
## END

#### [[ -v ]] expands a key that is seen in the word only once
declare -A h=([zz]=1); k=zz; x='$k'; code='$(echo ran >&2; echo zz)'
[[ -v 'h[$k]' ]]; echo $?; [[ -v h[$k] ]]; echo $?; [[ -v "h[$k]" ]]; echo $?
t='h[$k]'; [[ -v $t ]]; echo $?; [[ -v "$t" ]]; echo $?
[[ -v h[$x] ]]; echo $?; [[ -v "h[$x]" ]]; echo $?; [[ -v h["$x"] ]]; echo $?
[[ -v h[$code] ]] 2>&1; echo $?; [[ -v "h[$code]" ]] 2>&1; echo $?
[[ -v "h["$code"]" ]] 2>&1; echo $?; t="h[$code]"; [[ -v $t ]] 2>&1; echo $?
h[$code]=1; [[ -v h[$code] ]] 2>&1; echo $?; [[ -v "h[$code]" ]] 2>&1; echo $?
[[ -v 'h[$none]' ]] 2> /dev/null; echo $?
## STDOUT:
0
0
0
0
0
1
1
1
1
1
ran
0
ran
0
0
0
1
## END

#### unset of all elements of an indexed array leaves the variable
declare -ai a=(1 2); unset 'a[@]'; echo $?; declare -p a; a[0]=1+2; declare -p a
declare -ax b=([5]=x); unset b[*]; echo $?; declare -p b
c=(1 2); declare -n r=c; unset 'r[@]'; declare -p c r
c=(1 2); declare -n e='c[@]'; unset e; echo $?; declare -p c e
unset 'c[@]'; echo $?; echo "${#c[@]} [${c-unset}]"
readonly d=(1 2); unset 'd[@]' 2> /dev/null; echo $?; declare -p d
unset 'none[@]'; echo $?; declare -p none 2> /dev/null; echo $?
## STDOUT:
0
declare -ai a=()
declare -ai a=([0]="3")
0
declare -ax b=()
declare -a c=()
declare -n r="c"
0
declare -a c=()
declare -n e="c[@]"
0
0 [unset]
1
declare -ar d=([0]="1" [1]="2")
0
1
## END

#### unset of all elements of a local array does not uncover the one outside
f() { local -a v=(1 2); unset 'v[@]'; declare -p v; v=(5); declare -p v; }; v=(7 8); f; declare -p v
g() { unset 'v[@]'; }; f() { local -a v=(1 2); g; declare -p v; }; f; declare -p v
f() { local -n v=$1; unset 'v[@]'; echo "${#v[@]}"; v+=(3); }; f v 2> /dev/null; declare -p v
## STDOUT:
declare -a v=()
declare -a v=([0]="5")
declare -a v=([0]="7" [1]="8")
declare -a v=()
declare -a v=([0]="7" [1]="8")
0
declare -a v=([0]="3")
## END

#### for unset the subscripts @ and * are keys of an associative array
declare -A h=([@]=1 ['*']=2 [a]=3)
unset 'h[*]'; echo $?; echo "${#h[@]} ${h[a]} ${h[@]:+set}"; echo "[${h['*']}]"
unset 'h[@]'; echo $?; declare -p h
unset 'h[@]'; echo $?; declare -p h
k=@; h[$k]=1; unset 'h[$k]'; declare -p h; h[$k]=1; unset h["$k"]; declare -p h
shopt -s assoc_expand_once; h[$k]=1; unset "h[$k]"; declare -p h
## STDOUT:
0
2 3 set
[]
0
declare -A h=([a]="3" )
0
declare -A h=([a]="3" )
declare -A h=([a]="3" )
declare -A h=([a]="3" )
declare -A h=([a]="3" )
## END

#### unset of all elements of a variable that is no array fails
s=7; unset 's[@]' 2> /dev/null; echo "$? $s"; unset s[*] 2>&1 | grep -c 'not an array variable'
declare t; unset 't[@]' 2> /dev/null; echo $?; declare -p t
readonly r=7; unset 'r[@]' 2> /dev/null; echo "$? $r"
declare -n e='s[@]'; unset e; echo "$? $s"
## STDOUT:
1 7
1
1
declare -- t
1 7
0 7
## END

#### unset with an empty subscript removes nothing of an array
a=(1 2); unset 'a[]'; echo $?; declare -p a; unset a[$none]; echo $?; declare -p a
declare -A h=([a]=1); unset 'h[]'; echo $?; declare -p h
readonly a; unset 'a[]'; echo $?
declare -n r=h; unset 'r[]'; echo $?; declare -p h
## STDOUT:
0
declare -a a=([0]="1" [1]="2")
0
declare -a a=([0]="1" [1]="2")
0
declare -A h=([a]="1" )
0
0
declare -A h=([a]="1" )
## END

#### the subscript of an indexed array that unset gets as text is expanded
i=1 x=y y=2 n=-1; b=(2 1); set -- p q
try() { a=(0 1 2 3); unset "$1"; echo "$? ${!a[*]}"; }
try 'a[$i]'; try 'a[${i}]'; try 'a["$i"]'; try 'a[$i+1]'; try 'a[$((i + 2))]'; try 'a[-$i]'; try 'a[$n]'
try 'a[$x]'; try 'a[${b[0]}]'; try 'a[${b[i]}]'; try 'a[${#b[@]}]'; try 'a[${none:-3}]'; try 'a[$none]'
try 'none[$i]'
f() { local a=(7 8 9) i=2; unset 'a[$i]'; echo "${a[*]}"; }; a=(1 2 3); f; echo "${a[*]}"
declare -n r=a; unset 'r[$i]'; echo "${!a[*]}"
s=5 z=0; unset 's[$i]' 2> /dev/null; echo "$? $s"; unset 's[$z]'; echo "$? ${s-unset}"; s=5; unset 's[$none]'; echo "$? ${s-unset}"
## STDOUT:
0 0 2 3
0 0 2 3
0 0 2 3
0 0 1 3
0 0 1 2
0 0 1 2
0 0 1 2
0 0 1 3
0 0 1 3
0 0 2 3
0 0 1 3
0 0 1 2
0 1 2 3
0 0 1 2 3
7 8
1 2 3
0 2
1 5
0 unset
0 unset
## END

#### a value in the subscript that unset gets does not stand for all elements
a=(1 2 3) i=@
(unset 'a[$i]') 2> /dev/null; i='*'; (unset 'a[$i]'; echo "${#a[@]}") 2> /dev/null | grep -v 3
echo "${#a[@]}"
## STDOUT:
3
## END

#### unset with the keys of an associative array that have a meaning elsewhere
declare -A h
for k in 'a b' ']' '[' @ '*' "'" '"' '$' '\' 'a]b' '~' 'x=y' '$(echo no >&2)' '$k'; do
  h=([z]=1); h[$k]=2; unset 'h[$k]'; echo -n "$? ${!h[*]} "
  h[$k]=2; unset h["$k"]; echo "$? ${!h[*]}"
done | sort | uniq -c | tr -s ' '
## STDOUT:
 14 0 z 0 z
## END
