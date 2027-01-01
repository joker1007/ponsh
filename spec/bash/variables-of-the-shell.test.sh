## dialect: bash

# Variables the shell gives a value: the groups, the directory stack, the arguments.

#### GROUPS holds the groups of the user, the own one first
[[ "${GROUPS[0]}" == "$(id -g)" ]]; echo $?
[[ "$(printf '%s\n' "${GROUPS[@]}" | sort)" == "$(id -G | tr ' ' '\n' | sort)" ]]; echo $?
[[ $GROUPS == "${GROUPS[0]}" && -v GROUPS && ${GROUPS@a} == a ]]; echo $?
echo "${!GROUP*}"
[[ $(declare -p GROUPS) == "declare -a GROUPS=([0]=\"$GROUPS\""* ]]; echo $?
## STDOUT:
0
0
0
GROUPS
0
## END

#### assigning to GROUPS changes nothing and is no error
own=$GROUPS
GROUPS=x; echo $?
GROUPS[0]=x; echo $?
GROUPS=(x y); echo $?
declare GROUPS=x; echo $?
[[ $GROUPS == "$own" ]]; echo $?
## STDOUT:
0
0
0
0
0
## END

#### GROUPS cannot be local
f() { local GROUPS=x; echo $?; }
f 2> /dev/null
## stdout: 1

#### GROUPS is a variable like any other once it was unset
unset GROUPS
echo "<${GROUPS-unset}>"
GROUPS=(1 2)
echo "${GROUPS[@]}"
unset GROUPS
echo "<${GROUPS-unset}>"
## STDOUT:
<unset>
1 2
<unset>
## END

#### DIRSTACK is the directory stack with the current directory first
cd /
pushd /usr > /dev/null
echo "${DIRSTACK[@]}" "${#DIRSTACK[@]}" "$DIRSTACK" "${DIRSTACK[-1]}"
for i in "${!DIRSTACK[@]}"; do echo "$i ${DIRSTACK[i]}"; done
declare -p DIRSTACK
popd > /dev/null
echo "${DIRSTACK[@]}"
## STDOUT:
/usr / 2 /usr /
0 /usr
1 /
declare -a DIRSTACK=([0]="/usr" [1]="/")
/
## END

#### DIRSTACK has the home directory in full
HOME=/usr
cd /usr
echo "$DIRSTACK"
## stdout: /usr

#### an assignment to an element of DIRSTACK changes the stack
cd /
pushd /usr > /dev/null
DIRSTACK[1]=/tmp; dirs
DIRSTACK[1]+=/x; dirs
DIRSTACK[-1]=/etc; dirs
DIRSTACK[0]=/no DIRSTACK[7]=/no; dirs
DIRSTACK=/no; dirs
DIRSTACK=(a b c); dirs
## STDOUT:
/usr /tmp
/usr /tmp/x
/usr /etc
/usr /etc
/usr /etc
/usr b
## END

#### a local DIRSTACK is not the directory stack
cd /
f() { local DIRSTACK=3; echo "$DIRSTACK"; }
f
echo "$DIRSTACK"
## STDOUT:
3
/
## END

#### unsetting DIRSTACK leaves the stack
cd /
unset DIRSTACK
pushd /usr
echo "<${DIRSTACK[*]}>"
## STDOUT:
/usr /
<>
## END

#### BASH_ARGV has the arguments, the last one first
set -- a 'b c'
printf '<%s>' "${BASH_ARGV[@]}" "$BASH_ARGV" "${BASH_ARGC[@]}"; echo
set -- d
echo "${BASH_ARGV[@]}" "${BASH_ARGC[@]}"
## STDOUT:
<b c><a><b c><2>
b c a 2
## END

#### a function that asks first finds no arguments
f() { echo "<${BASH_ARGV[*]}><${BASH_ARGC[*]}>"; }
set -- a b
f x
: "$BASH_ARGV"
f x
## STDOUT:
<><>
<b a><2>
## END

#### BASH_ARGV without arguments
echo "${#BASH_ARGV[@]} ${BASH_ARGC[@]} <${BASH_ARGV-unset}>"
## stdout: 0 0 <unset>

#### BASH_ARGV under set -u
set -u
echo "$BASH_ARGV"
echo not reached
## status: 127
## STDOUT:
## END

#### BASH_ARGV and BASH_ARGC cannot be changed
set -- a b
BASH_ARGV=x; echo $?
unset BASH_ARGV 2> /dev/null; echo $?
unset BASH_ARGC 2> /dev/null; echo $?
echo "${BASH_ARGV[@]}"
## STDOUT:
0
1
1
b a
## END

#### BASH_EXECUTION_STRING is the argument of -c
"$BASH" -c 'echo "$BASH_EXECUTION_STRING"; declare -p BASH_EXECUTION_STRING'
BASH_EXECUTION_STRING=old "$BASH" -c 'echo "$BASH_EXECUTION_STRING"'
"$BASH" -uc '[[ -v BASH_EXECUTION_STRING ]]; echo $? "${#BASH_EXECUTION_STRING}" ${!BASH_EX*}'
## STDOUT:
echo "$BASH_EXECUTION_STRING"; declare -p BASH_EXECUTION_STRING
declare -- BASH_EXECUTION_STRING="echo \"\$BASH_EXECUTION_STRING\"; declare -p BASH_EXECUTION_STRING"
echo "$BASH_EXECUTION_STRING"
0 80 BASH_EXECUTION_STRING
## END

#### BASH_EXECUTION_STRING can be changed, exported and unset
"$BASH" -c 'BASH_EXECUTION_STRING+=" #"; echo "$BASH_EXECUTION_STRING"'
"$BASH" -c 'export BASH_EXECUTION_STRING; env | grep ^BASH_EXEC'
"$BASH" -c 'unset BASH_EXECUTION_STRING; echo "${BASH_EXECUTION_STRING-unset}"'
## STDOUT:
BASH_EXECUTION_STRING+=" #"; echo "$BASH_EXECUTION_STRING" #
BASH_EXECUTION_STRING=export BASH_EXECUTION_STRING; env | grep ^BASH_EXEC
unset
## END

#### a script file has no BASH_EXECUTION_STRING
echo 'echo "${BASH_EXECUTION_STRING-unset}"' > script
"$BASH" script
## stdout: unset

#### a negative index of PIPESTATUS counts from the end
true | false
echo "${PIPESTATUS[-1]} ${PIPESTATUS[-2]}"
## stdout: 1 0

#### DIRSTACK in front of a command is a variable of that command
DIRSTACK=x printenv DIRSTACK
f() { echo "$DIRSTACK"; }; DIRSTACK=x f
DIRSTACK=x eval 'cd /; echo "$DIRSTACK"; dirs'
DIRSTACK=x :; echo "$DIRSTACK"
"$BASH" -c 'BASH_EXECUTION_STRING=x printenv BASH_EXECUTION_STRING'
## STDOUT:
x
x
x
/
/
x
## END

#### an assignment to the others in front of a command is without effect
set -- a b
groups=$GROUPS
f() { [ "$GROUPS" = "$groups" ] && echo same; }
GROUPS=x f
GROUPS=x eval f
GROUPS=x printenv GROUPS; echo $?
echo "$BASH_ARGV" > /dev/null
BASH_ARGV=x eval 'echo "$BASH_ARGV $BASH_ARGC"'
BASH_ARGV=x BASH_ARGC=x printenv BASH_ARGV BASH_ARGC; echo $?
## STDOUT:
same
same
1
b 2
1
## END

#### a substitution that reads BASH_ARGV does not settle it for the shell
set -- a b; x=$(echo "${BASH_ARGV[*]}"); echo "$x"; set -- c; echo "${BASH_ARGV[*]}"
"$BASH" -c 'set -- a b; x=$(printenv "$BASH_ARGV"); set -- c; echo "${BASH_ARGV[*]}"'
"$BASH" -c 'set -- a b; cat <<< "${BASH_ARGV[*]}"; set -- c; echo "${BASH_ARGV[*]}"'
"$BASH" -c 'set -- a b; (echo "$BASH_ARGV"; set -- c; echo "$BASH_ARGV"); set -- d; echo "$BASH_ARGV"'
## STDOUT:
b a
c
c
b a
c
b
b
d
## END

#### set -x does not show an assignment to GROUPS in front of a command
{ set -x; GROUPS=1 true; DIRSTACK=1 true; } 2>&1
## STDOUT:
+ true
+ DIRSTACK=1
+ true
## END

#### the arrays of the shell in compound assignments evaluate the subscript once
i=0; ((PIPESTATUS[i++] += 1)); echo $i; ((PIPESTATUS[i++ + 9]++)); echo $i
pushd / > /dev/null; i=0; ((DIRSTACK[1] = 5)); ((DIRSTACK[++i] += 2)); echo "$i ${DIRSTACK[1]}"
((DIRSTACK[-1]++)); echo "${DIRSTACK[1]}"; ((DIRSTACK[i++ + 9]++)); echo "$i"
true | false; ((PIPESTATUS[-1] += 1)); echo $?
## STDOUT:
1
2
1 7
8
2
0
## END
