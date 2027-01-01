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
