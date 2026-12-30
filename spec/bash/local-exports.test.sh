#### a local without a value leaves the exported variable it hides to programs
export A=1
g() { env | grep ^A=; echo "[${A-unset}]"; }
f() { local A; g; ( env | grep ^A= ); echo "$(env | grep ^A=)"; declare -p A; }
f
env | grep ^A=
## STDOUT:
A=1
[unset]
A=1
A=1
declare -x A
A=1
## END

#### so does one that declare or typeset makes, whatever its attributes
export A=1
f() { "$1" $2 A; env | grep ^A=; }
f declare; f typeset; f local -x; f local +x; f local -a; f local -A; f local -i; f local -r; f local -n
## STDOUT:
A=1
A=1
A=1
A=1
A=1
A=1
A=1
A=1
A=1
## END

#### a local with a value takes its place, if it is exported
export A=1
f() { local A=2; env | grep ^A=; }; f
f() { local A; A=2; env | grep ^A=; A=; env | grep ^A=; }; f
f() { local +x A=2; env | grep ^A=; export A; env | grep ^A=; export -n A; env | grep ^A=; }; f
env | grep ^A=
## STDOUT:
A=2
A=2
A=
A=1
A=2
A=1
A=1
## END

#### programs get the innermost of the variables that are exported and have a value
export A=1
g() { local $1 A$2; env | grep ^A=; }
f() { local A=2; g; g +x =3; g '' =3; env | grep ^A=; }; f
f() { local A; g; g +x =3; }; f
f() { local +x A=2; g; g -x; g '' =3; }; f
env | grep ^A=
## STDOUT:
A=2
A=2
A=3
A=2
A=1
A=1
A=1
A=1
A=1
A=1
## END

#### unset of a local gives programs the variable that it hid
export A=1
f() { local A=2; unset A; env | grep ^A=; A=3; env | grep ^A=; local A; env | grep ^A=; echo "[${A-unset}]"; }; f
g() { unset A; env | grep ^A=; echo "$A"; }
f() { local A=2; g; }; f
env | grep ^A=
## STDOUT:
A=1
A=1
A=1
[3]
A=1
1
A=1
## END

#### nothing comes from a variable that is not exported or was unset
A=1
f() { local A; env | grep ^A=; echo $?; local -x B; env | grep ^B=; echo $?; }; f
export A
f() { export -n A; local A; env | grep ^A=; echo $?; }; f
export A
f() { unset A; local A; env | grep ^A=; echo $?; }; f
## STDOUT:
1
1
1
1
## END

#### an exported array hides the variable from programs, for which it has no form
export A=1
f() { local -a A=(1 2); env | grep ^A=; echo $?; }; f
f() { local -a A; A[3]=x; env | grep ^A=; echo $?; }; f
f() { local +x -a A=(1 2); env | grep ^A=; echo $?; }; f
## STDOUT:
1
1
A=1
0
## END

#### declare -g and an assignment in front of the program change what it gets
export A=1
f() { local A; A=7 env | grep ^A=; env | grep ^A=; declare -g A=9; env | grep ^A=; echo "[${A-unset}]"; }; f
env | grep ^A=
## STDOUT:
A=7
A=1
A=9
[unset]
A=9
## END

#### an assignment in front of a function is what programs get behind its local
export A=1
f() { local A; env | grep ^A=; }
A=2 f
env | grep ^A=
unset A
A=3 f
env | grep ^A=
echo $?
## STDOUT:
A=2
A=1
A=3
1
## END

#### exec and command give a program the same variables
export A=1
f() { local A; command env | grep ^A=; ( exec env ) | grep ^A=; }; f
## STDOUT:
A=1
A=1
## END

#### the variable of an assignment in front of a function is one of the function
f() { local LC_TIME=C; unset LC_TIME; printenv LC_TIME; echo "end $?"; }; LC_TIME=POSIX f
f() { local +x A=8; env | grep ^A=; echo "$A"; }; A=5 f
f() { local $1 A; echo "[$A]"; declare -p A; }
A=1 f; A=1 f +x; A=1 f -i; A=1 f -r; A=1 f -a; A=1 f -A
f() { A=2; local A; echo "[$A]"; A=3; }; A=1 f; echo "${A-unset}"
f() { local A+=2; echo "$A"; env | grep ^A=; }; A=1 f
f() { local IFS; set -- $1; echo $#; }; IFS=: f a:b
f() { local; unset A; local A; echo "[${A-unset}]"; }; A=1 f
## STDOUT:
end 1
8
[1]
declare -x A="1"
[1]
declare -- A="1"
[1]
declare -ix A="1"
[1]
declare -rx A="1"
[]
declare -ax A=()
[]
declare -Ax A=()
[2]
unset
12
A=12
2
[unset]
## END

#### a function that it calls gets a local with a copy of the value
g() { local A; echo "[$A]"; A=7; h; }
h() { local A; echo "<$A>"; }
f() { g; echo "$A"; }; A=1 f
f() { local A; g; echo "$A"; }; A=1 f
f() { local A=2; g; echo "$A"; }; A=1 f
f() { local A=2; g; echo "$A"; }; f
f() { unset A; g; echo "${A-unset}"; }; A=1 f
g() { local +x A=7; env | grep ^A=; }
f() { g; }; A=1 f
g() { local -a A; env | grep ^A=; echo $?; }; A=1 f
echo "${A-unset}"
## STDOUT:
[1]
<>
1
[1]
<>
1
[2]
<>
2
[]
<>
2
[]
<>
unset
A=1
1
unset
## END

#### the variable of an assignment in front of eval or . is the local that these declare
echo 'local A; echo "[$A]"' > file
f() { A=5 eval 'local A'; env | grep ^A=; echo "${A-unset}"; }; f
f() { A=5 . ./file; env | grep ^A=; echo "${A-unset}"; }; f
f() { A=5 eval 'local A=6; echo "$A"'; echo "${A-unset}"; A=4; }; f; echo "${A-unset}"
unset A
f() { local A=1; A=5 eval 'local A; echo "[$A]"; A=3'; echo "$A"; }; f; echo "${A-unset}"
export A=0
f() { A=5 eval 'local A; echo "[$A]"; env | grep ^A='; echo "$A"; env | grep ^A=; }; f; echo "$A"
g() { local A; echo "[$A]"; A=7; }
A=5 eval 'g; echo "$A"'; echo "$A"
f() { A=5 eval 'local A; g; echo "$A"'; echo "$A"; }; f; echo "$A"
## STDOUT:
unset
[5]
unset
6
unset
4
[5]
1
unset
[5]
A=5
0
A=0
0
[5]
5
0
[5]
5
0
0
## END

#### unset in the function takes it away and brings back what it hid
export A=0
f() { unset A; echo "$A"; env | grep ^A=; A=2; }; A=1 f; echo "$A"
f() { local A; unset A; echo "${A-unset}"; env | grep ^A=; A=3; }; A=1 f; echo "$A"
f() { local A; g; echo "$A"; }; g() { unset A; echo "$A"; }; A=1 f; echo "$A"
f() { declare -g A=4; echo "$A"; }; A=1 f; echo "$A"
## STDOUT:
0
A=0
2
unset
A=2
2
2
2
2
1
4
## END

#### an array keeps its variable from programs once a builtin wrote to it behind an assignment
export A=1
f() { local $1 A; A=x printf -v A y; env | grep ^A=; echo $?; }; f -a; f -A
f() { local -a A; A=x getopts a A -a; env | grep ^A=; echo $?; }; f
f() { local -a A; A=x let A=3; env | grep ^A=; echo $?; }; f
f() { local -a A; A=x :; env | grep ^A=; echo $?; }; f
## STDOUT:
1
1
1
1
A=1
0
## END

#### in the POSIX mode, a variable that stays after its command is one like any other
set -o posix
f() { local A; echo "[$A]"; }
A=1 :; f; echo "$A"
A=2 eval f; f; echo "$A"
## STDOUT:
[]
1
[2]
[]
2
## END

#### a variable of eval that the function has declared stays its local when it is unset
A=0
f() { A=5 eval 'local A; unset A; declare -p A > /dev/null; echo $?; A=3; local A=4; echo $A'; echo $A; }; f; echo $A
f() { A=5 eval 'unset A; declare -p A' 2> /dev/null; }; unset A; f; echo $?
## STDOUT:
0
4
0
0
1
## END

#### so does an array that takes the place of a value
export A=1
f() { local A=3; declare -A A; declare -p A; env | grep ^A=; echo $?; }; f
f() { local -a A=3; env | grep ^A=; echo $?; }; f
## STDOUT:
declare -Ax A=()
1
1
## END

#### an assignment in front of unset is for that, and not for the function that runs it
f() { A=2 unset A; echo "${A-unset}"; }; A=1 f; echo "${A-unset}"
A=0; f() { A=2 unset A; echo "${A-unset}"; local A; A=2 unset A; echo "${A-unset}"; }; A=1 f; echo "${A-unset}"
## STDOUT:
1
unset
1
1
0
## END

#### an array that a function declares does not keep the value from before it was one
f() { local A; $1 A$2; declare -p A; }
A=1 f 'local -a'; A=1 f 'local -a' +=2; A=1 f 'declare -A'
f() { local A=3; local -a A; declare -p A; }; f
f() { A=5 eval 'local A; local -a A; declare -p A'; }; f
f() { local A=(4 5); local -a A; declare -p A; }; f
## STDOUT:
declare -ax A=()
declare -ax A=([0]="2")
declare -Ax A=()
declare -a A=()
declare -ax A=()
declare -a A=([0]="4" [1]="5")
## END
