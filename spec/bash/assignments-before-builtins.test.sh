## dialect: bash

# Assignments in front of a builtin: what the builtin assigns, what redirections see, and the
# POSIX mode.

#### let assigns to the variable behind the assignment in front of it
x=a let x=1+2; echo "$x"
y=1; y=5 let y+=2; echo "$y"
z=1; z=5 let q=z; echo "$z $q"
z=1; z=5 command let z=z+1; echo "$z"
## STDOUT:
3
7
1 5
6
## END

#### printf -v, getopts and wait -p do so too
x=a printf -v x hi; echo "$x"
o=q getopts ab o -b; echo "$o"
true & w=0 wait -n -p w; [[ $w == $! ]]; echo $?
## STDOUT:
hi
b
0
## END

#### the variable behind it keeps its attributes
declare -i n=1; n=5 let n+=1; declare -p n
x=a let x=2; declare -p x
x=0; f() { local x=1; x=5 let x+=1; echo "$x"; }; f; echo "$x"
## STDOUT:
declare -i n="6"
declare -- x="2"
6
0
## END

#### read, mapfile, eval and unset do not
x=1; x=a read x <<< hi; echo "$x"
x=1; x=a eval 'let x=3'; echo "$x"
x=1; x=a mapfile x <<< hi; echo "$x"
x=1; x=a unset x; echo "$x"
f() { let x=9; }; x=1; x=a f; echo "$x"
## STDOUT:
1
1
1
1
1
## END

#### a redirection does not see the assignments in front of the command
x=a
x=b export y=1 > "$x"
x=c eval 'echo "$x"' > "$x"2
x=d :> "$x"3
f() { echo "$x"; }
x=e f > "$x"4
x=g command echo hi > "$x"5
for name in *; do echo "$name $(< "$name")"; done
## STDOUT:
a 
a2 c
a3 
a4 e
a5 hi
## END

#### the value of the assignment does come first
x=a
x=${x}${z:=c} export y=$x > "$x$z"
echo "$y" *
## stdout: a ac

#### what a redirection assigns stays
x=1; x=b export y <<< $((x=5)); echo "$x"
x=1; x=b : <<< $((x=6)); echo "$x"
f() { echo "$x"; }; x=1; x=b f <<< $((x=7)); echo "$x"
x=1; x=b eval 'echo $x' <<< $((x=8)); echo "$x"
unset x; x=b : <<< ${x:=new}; echo "$x"
## STDOUT:
5
6
7
7
8
8
new
## END

#### IFS in front of read is not that of the redirection
IFS=: read -r a b <<< "1:2$IFS"; echo "$a"
s='a b:c d'; IFS=: read -r a b <<< $s; echo "$a|$b"
## STDOUT:
1
a b|c d
## END

#### a redirection that fails leaves no assignment behind
x=1; x=b : > /nosuch/dir/file; echo "$x"
x=1; x=b export y > /nosuch/dir/file; echo "$x"
## STDOUT:
1
1
## END

#### in the POSIX mode, an assignment in front of a special builtin stays
set -o posix
x=5 :; declare -p x
y=6 eval 'echo $y'; declare -p y
z=1; z=7 export w; declare -p z
f() { local l=1; l=2 :; echo "$l"; }; f; echo "${l-unset}"
set +o posix
x=9 :; echo "$x"
## STDOUT:
declare -x x="5"
6
declare -x y="6"
declare -x z="7"
2
unset
5
## END

#### in the POSIX mode, one in front of another command does not stay
set -o posix
x=1
x=5 true; echo "$x"
x=5 command :; echo "$x"
f() { :; }; x=5 f; echo "$x"
x=5 env > /dev/null; echo "$x"
## STDOUT:
1
1
1
1
## END

#### a builtin that assigns to an element leaves the others of the array
x=(1 2 3); x=5 let 'x[1]=9'; echo "${x[@]}"
x=(1 2 3); x=5 printf -v 'x[2]' 9; echo "${x[@]}"
x=(1 2 3); x=5 let 'x[0]=9'; echo "${x[@]}"
x=(1 2 3); x=5 let 'x[1]=9' x=7; echo "${x[@]}"
unset x; x=0; x=5 let 'x[1]=9'; echo "${x[@]}"
## STDOUT:
1 9 3
1 2 9
9 2 3
7 9 3
0 9
## END

#### what a builtin assigns through a name reference does not stay
declare -n r=x
x=1; r=5 let r=6; echo $x
x=1; x=5 let r=6; echo $x
x=1; r=5 printf -v r 6; echo $x
x=1; r=5 let x=6; echo $x
## STDOUT:
1
1
1
6
## END

#### two assignments to one variable in front of a builtin
x=2 x=3 eval 'echo $x' <<< $((x=7)); echo $x
x=0; x=2 x=3 let x+=1; echo $x
x=0; x=2 x=3 :; echo $x
## STDOUT:
7
7
4
0
## END

#### in the POSIX mode, none stays if a redirection cannot be made
"$BASH" -c 'set -o posix; x=2 : > /nosuch/file; echo "$x"' 2> /dev/null | grep -c 2
## status: 1
## stdout: 0
