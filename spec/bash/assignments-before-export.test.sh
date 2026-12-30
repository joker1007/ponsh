## dialect: bash

# Assignments in front of `export`, `readonly` and `declare`.

#### export and readonly keep the assignment in front of them
x=a export x; declare -p x
x=1; x=a readonly x; declare -p x
y=0; y=a z=b export y z; declare -p y z
v=a export v w; declare -p v w
p=a export p=b; q=a export q+=b; declare -p p q
e=export; r=a $e r; declare -p r
s=a export s; "$BASH" -c 'echo "[$s]"'
## STDOUT:
declare -x x="a"
declare -rx x="a"
declare -x y="a"
declare -x z="b"
declare -x v="a"
declare -x w
declare -x p="b"
declare -x q="b"
declare -x r="a"
[a]
## END

#### an assignment to another name is gone after export
x=a export y; declare -p x 2>/dev/null; echo $?
x=1; x=a readonly z; declare -p x
x=a export y2=$x; declare -p y2
## STDOUT:
1
declare -- x="1"
declare -x y2="1"
## END

#### export -n and lists do not keep it
x=1; x=a export -n x; declare -p x
x=a export -p | grep -c ' x="a'
n=a export -p >/dev/null; declare -p n 2>/dev/null; echo $?
## STDOUT:
declare -- x="1"
0
1
## END

#### declare keeps it with -x or -r
a=1 declare -x a; declare -p a
b=0; b=1 typeset -r b; declare -p b
c=2+3 declare -xi c; declare -p c
d=0; d=1 declare d; declare -p d
e=1 declare e=2; declare -p e 2>/dev/null; echo $?
f=1 declare -x f+=2; declare -p f
g=1; g=2 declare -gx g; declare -p g
h=1 declare -xa h; declare -p h
i=1 declare -p i
## STDOUT:
declare -x a="1"
declare -rx b="1"
declare -ix c="5"
declare -- d="0"
1
declare -x f="12"
declare -x g="1"
declare -ax h=([0]="1")
declare -x i="1"
## END

#### local takes the assignment in front of it
x=1
f() { x=a local x; declare -p x; x=b; }
f; declare -p x
f() { x=a local x=c; y=a local y+=b; declare -p x y; }
f
f() { local x=2; x=a declare x; declare -p x; }
f; declare -p x
x=(1 2); f() { x=a local x; declare -p x; }
f; declare -p x
f() { x=a local y; declare -p x 2>/dev/null; echo $?; }
f
## STDOUT:
declare -x x="a"
declare -- x="1"
declare -x x="c"
declare -x y="ab"
declare -x x="a"
declare -- x="1"
declare -x x="a"
declare -a x=([0]="1" [1]="2")
declare -a x=([0]="1" [1]="2")
0
## END

#### in a function, export keeps it in the variable that is seen
g() { x=a export x; }
f() { local x=2; g; declare -p x; }
x=1; f; declare -p x
y=0; y=a g2 2>/dev/null; g3() { y=b export y; }; y=a g3; declare -p y
## STDOUT:
declare -x x="a"
declare -- x="1"
declare -- y="0"
## END

#### command and builtin in front of export
a=1 command export a; declare -p a
b=1 builtin readonly b; declare -p b
c=1 command -p -- builtin -- declare -x c; declare -p c
d=1 command -v export; declare -p d 2>/dev/null; echo $?
e=1 command eval 'export e'; declare -p e 2>/dev/null; echo $?
f() { x=1 command local x; declare -p x; }; f; declare -p x 2>/dev/null; echo $?
## STDOUT:
declare -x a="1"
declare -rx b="1"
declare -x c="1"
export
1
1
declare -x x="1"
1
## END

#### the attributes of the variable stay
declare -i a=1; a=2+3 export a; declare -p a
declare -a b=(1 2); b=x export b; declare -p b
IFS=: export IFS; set -- a:b; c=a:b; set -- $c; echo $#
## STDOUT:
declare -ix a="5"
declare -ax b=([0]="x" [1]="2")
2
## END

#### an assignment to a readonly variable in front of export
readonly x=1; x=a export x 2>/dev/null; echo "$? $x"
x=a export y=2 2>/dev/null; echo "$? $y"
## STDOUT:
0 1
0 2
## END

#### what an assignment in front of export expands is expanded
{ x=$(echo ran >&2) export y; } 2>&1; echo $?
i=1; a=$((i++)) export b; echo $i
## STDOUT:
ran
0
2
## END

#### an error in the assignment or a redirection
x=a export x 2>/dev/null >/nosuch/file; echo $?; declare -p x 2>/dev/null; echo $?
x=$((1/0)) export x 2>/dev/null
declare -p x 2>/dev/null; echo $?
## STDOUT:
1
1
1
## END

#### an assignment through a name reference in front of a command
declare -n r=x; r=a true; echo "[$x]"
x=1; r=b eval 'echo "$x"'; echo "$x"
r=a export x; declare -p r x
## STDOUT:
[]
b
1
declare -n r="x"
declare -x x="a"
## END

#### an array that declare is given is for the variable itself
x=1; x=a declare x=(5 6); declare -p x
y=1; y=a declare -a y+=(5 6); declare -p y
z=a declare -A z=([q]=6); declare -p z
## STDOUT:
declare -a x=([0]="5" [1]="6")
declare -a y=([0]="1" [1]="5" [2]="6")
declare -A z=([q]="6" )
## END

#### a value that export -n is given is for the variable itself
x=1; x=a export -n x=2; declare -p x
y=a export -n y=2; declare -p y
z=1; z=a export -n z+=2; declare -p z
## STDOUT:
declare -- x="2"
declare -- y="2"
declare -- z="12"
## END
