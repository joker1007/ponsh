## dialect: bash

# What declare -p shows, and assignments that cannot be made. Those that end the line are in
# line-sensitive.test.sh.

#### an associative array without a value is shown without one
declare -A m n=()
declare -p m n
declare -Ax e; declare -p e
[[ -v m ]]; echo $? "${#m[@]}"
m[k]=1; unset 'm[k]'; declare -p m
f() { local -A l; declare -p l; l=(); declare -p l; }
f
declare -A m2; m2=(); declare -p m2
## STDOUT:
declare -A m
declare -A n=()
declare -Ax e
1 0
declare -A m=()
declare -A l
declare -A l=()
declare -A m2=()
## END

#### control characters are shown as escapes
x=$'a\tb\nc\001\177\e"$c\'\\'; declare -p x
a=($'\n' 'a b' $'\r'); declare -p a
declare -A m=([k]=$'\t'); declare -p m
export y=$'\a'; export -p | grep ' y='
echo "${a[@]@A}"
## STDOUT:
declare -- x=$'a\tb\nc\001\177\E"$c\'\\'
declare -a a=([0]=$'\n' [1]="a b" [2]=$'\r')
declare -A m=([k]=$'\t' )
declare -x y=$'\a'
declare -a a=([0]=$'\n' [1]="a b" [2]=$'\r')
## END

#### bytes that are no characters are shown as escapes
x=$'\xff'; declare -p x
x=$'a\xc3'; declare -p x
## STDOUT:
declare -- x=$'\377'
declare -- x=$'a\303'
## END

#### keys are quoted when they have to be
for k in 'a b' 'q"' "q'" '$x' '\' '@' 'a@' '#a' 'a#' '~a' 'a:~' 'a~' '*' 'a,b' 'a=b' $'a\tb'; do
  unset m; declare -A m=(["$k"]=1); declare -p m
done
## STDOUT:
declare -A m=(["a b"]="1" )
declare -A m=(["q\""]="1" )
declare -A m=(["q'"]="1" )
declare -A m=(["\$x"]="1" )
declare -A m=(["\\"]="1" )
declare -A m=(["@"]="1" )
declare -A m=([a@]="1" )
declare -A m=(["#a"]="1" )
declare -A m=([a#]="1" )
declare -A m=(["~a"]="1" )
declare -A m=(["a:~"]="1" )
declare -A m=([a~]="1" )
declare -A m=(["*"]="1" )
declare -A m=([a,b]="1" )
declare -A m=([a=b]="1" )
declare -A m=([$'a\tb']="1" )
## END

#### the order of the attributes
declare -ux v=a; declare -p v; echo "${v@a}"
declare -xl w=A; declare -p w; echo "${w@a}"
declare -rxiu n=1; declare -p n; echo "${n@a}"
declare -axu a=(x); echo "${a@a}"
## STDOUT:
declare -xu v="A"
xu
declare -xl w="a"
xl
declare -irxu n="1"
irxu
axu
## END

#### an element in front of a command is not assigned
a=(1 2)
a[1]=x true; echo $?
a[1]=(x) true; echo $?
a[-9]=x true; echo $?
a[1]=x env | grep -c '^a'
echo "${a[@]}"
## STDOUT:
0
0
0
0
1 2
## END

#### a negative subscript in a list counts from the last element so far
a=(1 2 [-1]=9 8); declare -p a
a+=([-2]=x); declare -p a
## STDOUT:
declare -a a=([0]="1" [1]="9" [2]="8")
declare -a a=([0]="1" [1]="x" [2]="8")
## END

#### a subshell of a single command with ! turns an error around
( ! a[-1]=y ); echo $?
( ! { a[-1]=y; } ); echo $?
readonly r=1
( ! r=2 ); echo $?
( ! a[-1]=y; echo no ); echo $?
( set -e; ! a[-1]=y ); echo $?
echo $( ! a[-1]=y ) $?
## STDOUT:
0
0
0
1
1
1
## END

#### export -p and readonly -p in POSIX mode
set -o posix; export A='x y' B; declare -ix I=3; readonly R=$'a\nb' S; readonly -a L=(1 2); declare -A H=([k]=v); readonly H
export -p | grep -e ' A=' -e ' B$' -e ' I='
readonly -p | grep -A1 -e ' R=' -e ' S$' -e ' L=' -e ' H=' | grep -v -e BASH -e SHELLOPTS -e UID -e PPID -e '^--'
declare -p A I L
f() { local -x M=1; export; }; f | grep ' M='
eval "$(export -p)"; echo "$A"
## STDOUT:
export A="x y"
export B
export I="3"
readonly -A H=([k]="v" )
readonly -a L=([0]="1" [1]="2")
readonly R=$'a\nb'
readonly S
declare -x A="x y"
declare -ix I="3"
declare -ar L=([0]="1" [1]="2")
export M="1"
x y
## END

#### export -p and readonly -p with names print nothing
export A=1; readonly B=2
export -p A; echo $?
readonly -p B; echo $?
## STDOUT:
0
0
## END

#### the attributes of functions in listings
f() { :; }; g() { :; }; h() { :; }; readonly -f f; export -f f g
declare -F; export -f; readonly -f; declare -f
declare -fr h; readonly -pf | grep declare
(h() { echo no; }; h) 2> /dev/null; echo $?
set -o posix; export -f; readonly -f
## STDOUT:
declare -frx f
declare -fx g
declare -f h
f () 
{ 
    :
}
declare -frx f
g () 
{ 
    :
}
declare -fx g
f () 
{ 
    :
}
declare -frx f
f () 
{ 
    :
}
declare -frx f
g () 
{ 
    :
}
declare -fx g
h () 
{ 
    :
}
declare -frx f
declare -fr h
0
export -f f
export -f g
readonly -f f
readonly -f h
## END

#### declare -p of variables the shell computes
for name in RANDOM SRANDOM SECONDS LINENO EPOCHSECONDS EPOCHREALTIME BASHPID BASH_COMMAND BASH_SUBSHELL SHELLOPTS BASHOPTS HISTCMD _; do
  text=$(declare -p $name); echo "$? ${text%%=*}"
done
: | false; declare -p PIPESTATUS; declare -p FUNCNAME
g() { declare -p FUNCNAME; }; f() { g; }; f; declare -p BASH_SUBSHELL; (declare -p BASH_SUBSHELL); declare -p BASH_COMMAND; : last; declare -p _
echo "${RANDOM@a} ${SHELLOPTS@a} ${LINENO@a}."
## STDOUT:
0 declare -i RANDOM
0 declare -i SRANDOM
0 declare -i SECONDS
0 declare -- LINENO
0 declare -- EPOCHSECONDS
0 declare -- EPOCHREALTIME
0 declare -i BASHPID
0 declare -- BASH_COMMAND
0 declare -- BASH_SUBSHELL
0 declare -r SHELLOPTS
0 declare -r BASHOPTS
0 declare -i HISTCMD
0 declare -- _
declare -a PIPESTATUS=([0]="0" [1]="1")
declare -a FUNCNAME
declare -a FUNCNAME=([0]="g" [1]="f")
declare -- BASH_SUBSHELL="0"
declare -- BASH_SUBSHELL="1"
declare -- BASH_COMMAND="declare -p BASH_COMMAND"
declare -- _="last"
i r .
## END

#### declare -p of them with the attributes of a script
show() { local text; text=$(declare -p "$1" 2>/dev/null); echo "$? ${text%%=*}"; }
export RANDOM; show RANDOM; readonly SECONDS; show SECONDS; EPOCHSECONDS=5; show EPOCHSECONDS
f() { local LINENO=7 SRANDOM; declare -p LINENO SRANDOM; }; f; show LINENO
unset LINENO; show LINENO; LINENO=3; declare -p LINENO
f() { local -p BASHPID; }; f 2>/dev/null; echo $?; declare -p 'BASHPID[0]' 2>/dev/null; echo $?
## STDOUT:
0 declare -ix RANDOM
0 declare -ir SECONDS
0 declare -- EPOCHSECONDS
declare -- LINENO="7"
declare -- SRANDOM
0 declare -- LINENO
1 
declare -- LINENO="3"
1
1
## END

#### an array that is only declared has no list
declare -a v; declare -p v; unset 'v[0]'; declare -p v; echo "${v[@]}" $((v[2])); declare -p v; (declare -p v); echo "${v[@]@A}"
v=(); declare -p v; echo "${v[@]@A}"; unset v; declare -a v=(); declare -p v; unset v; v=(1); unset 'v[0]'; declare -p v; declare -a v; declare -p v
declare -ai n; declare -ax x; declare -al l; declare -ar r; declare -p n x l r; declare s; declare -a s; declare -p s
f() { local -a a b=(); local -A h i=(); declare -p a b h i; g; a[1]=x; unset 'a[1]'; declare -p a; }; g() { declare -p a; }; f
o=text; f() { local -a o; declare -p o; declare -ga made; }; f; declare -p made
declare -a again; eval "$(declare -p again)"; declare -p again; again+=(a); declare -p again; declare -n ref=late; declare -a late; declare -p late
## STDOUT:
declare -a v
declare -a v
0
declare -a v
declare -a v
declare -a v
declare -a v=()
declare -a v=()
declare -a v=()
declare -a v=()
declare -a v=()
declare -ai n
declare -ax x
declare -al l
declare -ar r
declare -a s
declare -a a
declare -a b=()
declare -A h
declare -A i=()
declare -a a
declare -a a=()
declare -a o
declare -a made
declare -a again
declare -a again=([0]="a")
declare -a late
## END

#### an array that is only declared is not set
declare -a v; echo "${v+set}|${v[@]+set}|${v-unset}|${#v[@]}|${!v[@]}"; [[ -v v ]]; echo $?; [[ -v v[@] ]]; echo $?; [[ -v v[0] ]]; echo $?
for x in "${v[@]}"; do echo never; done; (set -u; echo "${v[@]}"; echo on; echo "$v"; echo never) 2>/dev/null; [[ $? != 0 ]]; echo $?
(set -u; echo "${#v[@]}"; echo never) 2>/dev/null; [[ $? != 0 ]]; echo $?; v=(); (set -u; echo "${#v[@]}")
## STDOUT:
||unset|0|
1
1
1

on
0
0
0
## END

#### declare -A keeps the value of a variable as the element 0
x=5; declare -A x; declare -p x; x=; typeset -A x; unset x; x=; declare -A x; declare -p x; unset x; declare x; declare -A x; declare -p x
unset x; x=5; declare -A x+=([a]=1); declare -p x; unset x; x=5; declare -A x+=7; declare -p x; unset x; x=5; declare -A 'x[k]=1'; declare -p x
unset x; x=5; declare -A x=([a]=1); declare -p x; unset x; export x=5; declare -A x; declare -p x; unset x; declare -i x=5; declare -A x; x+=3; declare -p x
y=5; f() { local -A y; declare -p y; declare -gA y; }; f; declare -p y; f() { local z=5; local -A z; declare -p z; }; f
## STDOUT:
declare -A x=([0]="5" )
declare -A x=([0]="" )
declare -A x
declare -A x=([0]="5" [a]="1" )
declare -A x=([0]="57" )
declare -A x=([0]="5" [k]="1" )
declare -A x=([a]="1" )
declare -Ax x=([0]="5" )
declare -Ai x=([0]="8" )
declare -A y
declare -A y=([0]="5" )
declare -A z=()
## END

#### export and readonly make an array only with a value
x=5; export -A x; declare -p x; export -a x; declare -p x; export -A n; declare -p n
x=; readonly -A x; declare -p x; y=5; readonly -a y; declare -p y; z=5; readonly -A z+=([a]=1); declare -p z; v=5; export -a v=7; declare -p v
## STDOUT:
declare -x x="5"
declare -x x="5"
declare -x n
declare -rx x=""
declare -r y="5"
declare -Ar z=([0]="5" [a]="1" )
declare -ax v=([0]="7")
## END

#### local -g declares the global variable
f() { local -g x=1; echo $x; }; f; echo $x
f() { local x=mine; local -g x=2 y=3; echo $x; }; f; echo $x $y
g() { local -g x=4; echo $x; }; f() { local x=mine; g; echo $x; }; f; echo $x
f() { local -gA m=([a b]=1); local -ga l=(1 2); local -gi n=1+1; local -gx e=1; }; f; declare -p m l n e
f() { local -g x+=5; }; f; echo $x
f() { local o=-g; local $o x; x=6; }; x=; f; echo $x
x=7; y=$(f() { local -g x=8; echo $x; }; f); echo $x $y
local -g x=9 2> /dev/null; echo $? $x
## STDOUT:
1
1
mine
2 3
mine
mine
4
declare -A m=(["a b"]="1" )
declare -a l=([0]="1" [1]="2")
declare -i n="2"
declare -x e="1"
45
6
7 8
1 7
## END

