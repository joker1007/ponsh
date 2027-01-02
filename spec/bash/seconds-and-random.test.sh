## dialect: bash

# The two variables that the shell computes and that can be assigned. Where time has to go by, the
# tests compare with a limit: bash counts when the second of the clock changes. So the
# others first wait for the next second if less than half of this one is left.

#### SECONDS goes on from what is assigned
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=10; echo $SECONDS; sleep 1.1; echo $((SECONDS >= 11 && SECONDS < 15))
SECONDS=0; echo $SECONDS; SECONDS=-5; echo $SECONDS; SECONDS=+4; echo $SECONDS
## STDOUT:
10
1
0
-5
4
## END

#### what is no number is 0 before SECONDS was read, and an expression after that
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=3+4; echo $SECONDS; SECONDS=3+4; echo $SECONDS; x=6; SECONDS=x; echo $SECONDS
SECONDS=' 8 '; echo $SECONDS; SECONDS=; echo $SECONDS; SECONDS=0x10; echo $SECONDS
SECONDS='SECONDS * 2'; echo $SECONDS
## STDOUT:
0
7
6
8
0
16
32
## END

#### += puts text behind SECONDS before it was read, and adds after that
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=10; SECONDS+=5; echo $SECONDS; SECONDS+=5; echo $SECONDS
## STDOUT:
105
110
## END

#### what counts as reading SECONDS
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
for command in '((SECONDS=10))' 'let SECONDS=10' 'declare SECONDS=10' 'export SECONDS=10' 'SECONDS=10; f() { local SECONDS; }; f' 'SECONDS=10; declare -n r=SECONDS; r+=0' 'SECONDS=10; SECONDS=3 :'; do
  "$BASH" -c "$command; SECONDS+=5; echo \$SECONDS"
done
## STDOUT:
15
15
15
15
15
15
15
## END

#### a wrong expression for SECONDS ends nothing and gives 0
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
: $SECONDS; SECONDS=7; SECONDS=5x; echo $? $SECONDS
for SECONDS in 1 2/0 3; do echo $SECONDS; done
(set -e; SECONDS=1+; echo on); (SECONDS+=5x; echo no); echo $?
## STDOUT:
0 0
1
0
3
on
1
## END

#### a wrong expression for RANDOM leaves the sequence as it is
RANDOM=3; a=$RANDOM; RANDOM=3; RANDOM=5x; echo $?; [ $a = $RANDOM ]; echo $?
## STDOUT:
0
0
## END

#### a subshell has its own SECONDS
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
(SECONDS=5; echo $SECONDS); SECONDS=20; (echo $SECONDS; SECONDS=9; echo $SECONDS); echo $SECONDS
x=$(SECONDS=3; echo $SECONDS); echo $x $SECONDS; SECONDS=60 | cat; echo $SECONDS
f() (SECONDS=4; echo $SECONDS); f; { SECONDS=70; }; echo $SECONDS
## STDOUT:
5
20
9
20
3 20
20
4
70
## END

#### reading SECONDS in a substitution does not count for the next assignment
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=1; f() { echo $SECONDS; }; x=$(echo $SECONDS)$(f)$(/bin/echo $SECONDS); SECONDS+=5; echo $x $SECONDS
## STDOUT:
111 15
## END

#### ways to assign SECONDS
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
((SECONDS=5)); echo $? $SECONDS; ((SECONDS+=5)); echo $SECONDS; echo $((SECONDS++)) $SECONDS; let SECONDS=3; echo $SECONDS
read SECONDS <<< 12; echo $SECONDS; read a SECONDS <<< '1 13'; echo $SECONDS; printf -v SECONDS %s 14; echo $SECONDS
for SECONDS in 1 7; do echo $SECONDS; done; echo $SECONDS; eval SECONDS=8; echo $SECONDS
declare SECONDS=9; echo $SECONDS; declare -i SECONDS=3+3; echo $SECONDS; f() { declare -g SECONDS=4; }; f; echo $SECONDS
declare -n r=SECONDS; r=44; echo $r $SECONDS; for ((SECONDS=3; SECONDS < 5; SECONDS++)); do echo $SECONDS; done
## STDOUT:
0 5
10
10 11
3
12
13
14
1
7
7
8
9
6
4
44 44
3
4
## END

#### SECONDS of a function is a variable like any other
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=50
f() { local SECONDS; echo "[$SECONDS]"; SECONDS=3+4; echo $SECONDS; declare -p SECONDS; unset SECONDS; echo "[$SECONDS]"; }; f; echo $SECONDS
f() { local SECONDS=7; g; sleep 1.1; echo $SECONDS; }; g() { echo $SECONDS; SECONDS+=1; }; f; echo $((SECONDS >= 51))
f() { local SECONDS=7; g; echo $((SECONDS >= 51)); }; g() { unset SECONDS; }; f; echo $((SECONDS >= 51))
f() { local -i SECONDS; SECONDS=4+4; echo $SECONDS; declare -g SECONDS=90; echo $SECONDS; }; f; echo $SECONDS
## STDOUT:
[]
3+4
declare -- SECONDS="3+4"
[]
50
7
71
1
1
1
8
8
90
## END

#### an assignment to SECONDS in front of a command is for that command
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=50; f() { local SECONDS; echo $SECONDS; }; SECONDS=3 f; echo $SECONDS
f() { echo $SECONDS; SECONDS=3+4; echo $SECONDS; }; SECONDS=abc f; echo $SECONDS
SECONDS=5 eval 'echo $SECONDS'; echo $SECONDS; SECONDS=6 sh -c 'echo $SECONDS'; SECONDS=5 :; echo $SECONDS
SECONDS=3 export SECONDS; echo $SECONDS; declare -p SECONDS
## STDOUT:
3
50
abc
3+4
50
5
50
6
50
3
declare -ix SECONDS="3"
## END

#### in the POSIX mode SECONDS goes on from what is in front of a special builtin
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
set -o posix; SECONDS=40 :; echo $SECONDS; sleep 1.1; echo $((SECONDS >= 41)); SECONDS=5 eval 'echo $SECONDS'; echo $SECONDS
SECONDS=7 true; echo $((SECONDS < 7)); SECONDS=3 unset SECONDS; echo "[$SECONDS]"
## STDOUT:
40
1
5
5
1
[]
## END

#### unset makes SECONDS and RANDOM variables like any other
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
unset SECONDS RANDOM; echo "[$SECONDS][$RANDOM]" ${SECONDS-unset} ${RANDOM-unset}; [[ -v RANDOM ]]; echo $?
SECONDS=5 RANDOM=6; sleep 1.1; echo $SECONDS $RANDOM $RANDOM; SECONDS=a RANDOM=1+1; echo $SECONDS $RANDOM; declare -p SECONDS RANDOM
unset RANDOM; : ${RANDOM:=7}; echo $RANDOM; (unset RANDOM; echo "[$RANDOM]"); echo $RANDOM
## STDOUT:
[][] unset unset
1
5 6 6
a 1+1
declare -- SECONDS="a"
declare -- RANDOM="1+1"
7
[]
7
## END

#### unset in a subshell is for that subshell
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
(unset SECONDS; echo "[$SECONDS]"); SECONDS=4; echo $SECONDS; unset 'SECONDS[0]'; echo "[$SECONDS]"
(set -u; unset RANDOM; echo $RANDOM; echo no) 2> /dev/null || echo failed
## STDOUT:
[]
4
[]
failed
## END

#### a list or an element makes SECONDS an array
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=7; SECONDS+=(5); declare -p SECONDS; SECONDS=3; echo "${SECONDS[@]}"
(unset SECONDS; SECONDS[2]=5; declare -p SECONDS)
f() { local -a SECONDS=(1 2); echo "${SECONDS[@]}"; }; f; echo $SECONDS
## STDOUT:
declare -ai SECONDS=([0]="7" [1]="5")
3 5
declare -a SECONDS=([2]="5")
1 2
3
## END

#### an element and the attributes of SECONDS
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5; SECONDS=0
SECONDS[2]=5; declare -p SECONDS
"$BASH" -c 'declare -a SECONDS; declare -p SECONDS'
"$BASH" -c 'SECONDS=5; echo ${SECONDS[0]} "${SECONDS[@]}" ${#SECONDS[@]} "${!SECONDS[@]}" "${SECONDS[1]}"'
## STDOUT:
declare -ai SECONDS=([0]="0" [2]="5")
declare -ai SECONDS=([0]="0")
5 5 1 0 
## END

#### SECONDS that is exported or read-only
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5; SECONDS=0
(export SECONDS; /usr/bin/env | grep ^SECONDS=); export SECONDS; SECONDS=5; /usr/bin/env | grep ^SECONDS=; declare -p SECONDS
"$BASH" -c 'echo $SECONDS; SECONDS=3; echo $SECONDS'; echo $SECONDS
readonly SECONDS; (SECONDS=6; echo no) 2> /dev/null || echo refused; (unset SECONDS; echo $? $SECONDS) 2> /dev/null; SECONDS=6 true 2> /dev/null; echo $SECONDS
sleep 1.1; echo $((SECONDS >= 6))
## STDOUT:
SECONDS=0
SECONDS=5
declare -ix SECONDS="5"
5
3
5
refused
1 5
5
1
## END

#### set -a does not export SECONDS and RANDOM
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
set -a; SECONDS=4 RANDOM=4; /usr/bin/env | grep -E '^(SECONDS|RANDOM)='; declare -p SECONDS
## STDOUT:
declare -i SECONDS="4"
## END

#### lists of variables show SECONDS as it was last assigned or read
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=3; set | grep ^SECONDS=; declare -p | grep '^declare [-i]* SECONDS='; : $SECONDS; declare -p | grep '^declare [-i]* SECONDS='
## STDOUT:
SECONDS=3
declare -- SECONDS="3"
declare -i SECONDS="3"
## END

#### the same seed gives the same random numbers
draw() { echo $RANDOM $RANDOM $RANDOM $RANDOM; }
RANDOM=42; a=$(RANDOM=42; draw); RANDOM=42; b=$RANDOM; b+=" $RANDOM $RANDOM $RANDOM"; [[ $a == "$b" ]]; echo $?
RANDOM=43; [[ $a == "$RANDOM $RANDOM $RANDOM $RANDOM" ]]; echo $?
((RANDOM=42)); [[ $a == "$RANDOM $RANDOM $RANDOM $RANDOM" ]]; echo $?
read RANDOM <<< 42; [[ $a == "$RANDOM $RANDOM $RANDOM $RANDOM" ]]; echo $?
RANDOM=40+2; [[ $a == "$RANDOM $RANDOM $RANDOM $RANDOM" ]]; echo $?
RANDOM=0; [[ $RANDOM$RANDOM$RANDOM == 000 ]]; echo $?
## STDOUT:
0
1
0
0
0
1
## END

#### += makes a seed of the sum
RANDOM=7; b=$RANDOM; RANDOM=3; RANDOM+=4; [ $b = $RANDOM ]; echo $?
RANDOM=3; a=$RANDOM; RANDOM+=4; b=$RANDOM; RANDOM=$((a + 4)); [ $b = $RANDOM ]; echo $?
## STDOUT:
0
0
## END

#### a subshell has other random numbers than the shell
RANDOM=42; a="$RANDOM $RANDOM $RANDOM"; RANDOM=42
b=$(echo $RANDOM $RANDOM $RANDOM); c=$(:; echo $RANDOM $RANDOM $RANDOM); d=$(/bin/echo $RANDOM $RANDOM $RANDOM)
f() { echo $RANDOM $RANDOM $RANDOM; }; e=$(f); g=$(f); h=$( (f) )
printf '%s\n' "$a" "$b" "$c" "$d" "$e" "$g" "$h" | sort -u | wc -l
[[ $a == "$RANDOM $RANDOM $RANDOM" ]]; echo $?
## STDOUT:
7
0
## END

#### RANDOM of a function is a variable like any other
f() { local RANDOM; echo "[$RANDOM]"; RANDOM=5; echo $RANDOM $RANDOM; }; f; f() { echo $RANDOM $RANDOM; }; RANDOM=3+4 f
a=$RANDOM$RANDOM$RANDOM; [[ $a == $RANDOM$RANDOM$RANDOM ]]; echo $?
## STDOUT:
[]
5 5
3+4 3+4
1
## END

#### SECONDS from the environment is where the shell starts
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=33 "$BASH" -c 'echo $SECONDS; sleep 1.1; echo $((SECONDS >= 34))'; SECONDS=x "$BASH" -c 'echo $SECONDS'
SECONDS=3+4 "$BASH" -c '/usr/bin/env | grep ^SECONDS='
## STDOUT:
33
1
0
SECONDS=3+4
## END

#### with set -a only declare with a value exports SECONDS and RANDOM
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
show() { declare -p $1 | sed 's/=.*//'; }
set -a; SECONDS=5; read SECONDS <<< 4; printf -v SECONDS 3; for SECONDS in 1; do :; done; ((SECONDS=3)); declare SECONDS; show SECONDS
(readonly SECONDS=5; show SECONDS); (declare SECONDS=5; show SECONDS; /usr/bin/env | grep ^SECONDS=); (typeset RANDOM=5; show RANDOM)
f() { declare -g SECONDS=6; }; (f; /usr/bin/env | grep ^SECONDS=); (declare SECONDS+=5; show SECONDS)
f() { local SECONDS=5; }; f; show SECONDS
## STDOUT:
declare -i SECONDS
declare -ir SECONDS
declare -ix SECONDS
SECONDS=5
declare -ix RANDOM
SECONDS=6
declare -ix SECONDS
declare -i SECONDS
## END

#### programs get SECONDS from the environment as it is until something is assigned
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
# With this variable, bash makes the environment for programs anew at the start.
unset LC_ALL
for command in 'f() { local SECONDS=3; }; f' 'f() { local SECONDS; }; f' 'SECONDS=3 true' 'SECONDS+=2 true' 'export SECONDS' 'declare SECONDS' 'readonly SECONDS' ': $SECONDS' 'SECONDS=6' 'SECONDS+=2'; do
  SECONDS=5x "$BASH" -c "$command; /usr/bin/env | grep ^SECONDS="
done
SECONDS=33 "$BASH" -c 'sleep 1.1; f() { local SECONDS; }; f; /usr/bin/env | grep ^SECONDS='
## STDOUT:
SECONDS=5x
SECONDS=5x
SECONDS=5x
SECONDS=5x
SECONDS=5x
SECONDS=5x
SECONDS=5x
SECONDS=5x
SECONDS=6
SECONDS=0
SECONDS=33
## END

#### declare -A keeps SECONDS as an element
[[ ${EPOCHREALTIME#*[.,]} < 5 ]] || sleep 0.5
SECONDS=7; declare -A SECONDS; declare -p SECONDS; declare -A RANDOM; echo ${#RANDOM[@]}
## STDOUT:
declare -Ai SECONDS=([0]="7" )
1
## END
