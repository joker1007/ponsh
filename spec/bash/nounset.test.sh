# Parameters without a value under `set -u`, and what does not count as one.

#### every operator needs a value under set -u
for e in 'x#a' 'x%%a' 'x/a/b' 'x/#/z' 'x:0:1' 'x^^' 'x,' 'x@Q' 'x@U' 'x@a' '#x' 'x[0]' '#x[0]' 'x[0]#a' '#x[@]' '#x[*]'; do
  (set -u; eval "echo \"[\${$e}]\""; echo unreached) 2>&1 | sed 's/.*: x/x/'
  (set -u; eval "echo [\${$e}]"; echo unreached) 2>/dev/null; echo $?
done | sort | uniq -c | sed 's/^ *//'
## STDOUT:
16 1
13 x: unbound variable
3 x[0]: unbound variable
## END

#### the operators that ask for a value take none under set -u
set -u; a=()
echo "[${x-d}] [${x:+a}] [${x+a}] [${a[0]-d}] [${1-d}] [${x:=v}] [$x]"
unset x; echo "[${x-${x+y}}] ${!x@} ${#} ${#@} ${#*}"
## STDOUT:
[d] [] [] [d] [d] [v] [v]
[]  0 0 0
## END

#### a list without elements is no error under set -u
set -u; a=(); set --
echo "[${a[@]#x}] [${x[@]^^}] [${x[@]:0:1}] [${*#a}] [${@/a/b}] ${#a[@]}"
unset a; a=(1); unset 'a[0]'; echo "${#a[@]}"
## STDOUT:
[] [] [] [] [] 0
0
## END

#### positional parameters, elements and references need a value for an operator
r=nothing; e='a[1]'; declare -A m=([j]=1); a=(1); declare d; declare -i i
for c in '1#a' '#1' '1:0:1' '!:0:1' 'a[1]#z' 'a[1]:0:1' 'm[k]#a' 'd#a' '#d' 'i^' '!r#a' '!e:0:1' '!r'; do
  (set -u; eval "echo \"\${$c}\""; echo unreached) 2>&1 | sed 's/.*line [0-9]*: //'
done
## STDOUT:
1: unbound variable
1: unbound variable
1: unbound variable
!: unbound variable
a[1]: unbound variable
a[1]: unbound variable
m[k]: unbound variable
d: unbound variable
d: unbound variable
i: unbound variable
!r: unbound variable
!e: unbound variable
!r: unbound variable
## END

#### the length of an element that is not set is zero if the array has a value
set -u; a=(1); declare -A m=([j]=1); x=1; echo ${#a[1]} ${#m[k]}
(echo ${#none[1]}; echo unreached) 2>/dev/null; echo $?
(echo ${#x[1]}; echo unreached) 2>/dev/null; echo $?
## STDOUT:
0 0
1
1
## END

#### the value comes before the words of the operator
set -u
(echo ${x#$y}) 2>&1 | sed 's/.*: x/x/'
(echo ${x:y}) 2>&1 | sed 's/.*: x/x/'
(echo ${x/$(echo ran >&2)/b}) 2>&1 | sed 's/.*: x/x/'
## STDOUT:
x: unbound variable
x: unbound variable
x: unbound variable
## END

#### an operator on nothing ends the shell wherever it stands
for c in 'y=${x#a}' 'a=(${#x})' 'for i in ${x^}; do :; done' 'case ${x#a} in *) echo c;; esac' \
  '[[ ${x#a} ]]' 'readonly y=${x#a}' 'f() { echo ${#x}; }; f || echo or' 'echo $(( ${#x} ))' 'echo > ${x#a}'; do
  (set -u; eval "$c"; echo unreached) 2>/dev/null; echo $?
done | uniq -c | sed 's/^ *//'
set -u; echo "[$(echo ${#x}; echo unreached)] $?" 2>/dev/null
{ echo ${#x}; echo unreached; } 2>/dev/null | cat; echo piped
## STDOUT:
9 1
[] 1
piped
## END

#### an array with a value has zeros for elements that are not set in an expression
set -u; a=(1); declare -A m=([j]=1); e=(); x=1; declare -n n=e
echo $((a[5] + 1)) $((m[k])) $((e[0])) $((e)) $((x[1]))
((m[k]++)); ((e[3] += 2)); ((n[4]++)); echo "${m[k]} ${e[@]}"
(echo $((none[0])); echo unreached) 2>/dev/null; echo $?
## STDOUT:
1 0 0 0 0
1 2 1
1
## END

#### a value or a subscript that cannot be evaluated for want of a value ends the shell
for c in 'declare -i y=x' 'typeset -i y=x || echo or' 'f() { local -i y=x; echo in; }; f' 'declare "a[x]=1"' \
  'declare -i y; y=x' 'declare -i y; readonly y=x' 'a=(1); unset "a[x]"' 'a[x]=1' 'a=([x]=1)' 'declare -a a=([x]=1)' \
  'printf -v "a[x]" 1' 'declare -i y; read y <<< x' 'declare -i y; : ${y:=x}' 'f() { declare -gi y=x; }; f'; do
  (set -u; eval "$c"; echo unreached) 2>/dev/null; echo $?
  "$BASH" -uc "$c; echo unreached" 2>/dev/null; echo $?
done | sort | uniq -c | sed 's/^ *//'
## STDOUT:
14 1
14 127
## END

#### the subscript of what is not there is not evaluated by unset
set -u; unset 'a[x]'; echo $?; declare -p a 2>/dev/null; echo $?
## STDOUT:
0
1
## END

#### a command string ends with 127 for want of a value, and with 1 under set -e
for c in 'echo $x' 'echo ${#x}' 'echo $((x))' 'a=(1); echo ${a[x]}' 'a[x]=1' ': ${x?}' ': ${x:?no}'; do
  "$BASH" -uc "$c" 2>/dev/null; echo -n "$? "
  "$BASH" -euc "$c" 2>/dev/null; echo -n "$? "
  "$BASH" -uc "($c)" 2>/dev/null; echo $?
done | uniq -c | sed 's/^ *//'
## STDOUT:
7 127 1 1
## END

#### a trap for EXIT sees the status of what had no value
"$BASH" -uc 'trap "echo \$?" EXIT; echo ${x#a}' 2>/dev/null
"$BASH" -euc 'trap "echo \$?" EXIT; echo ${x#a}' 2>/dev/null || :
## STDOUT:
127
1
## END

#### the attributes of an array without an element 0
set -u
declare -A m=([k]=v); a=([3]=1); declare -n r=m
echo "${m@a} ${a@a} ${r@a}"
[[ ${m@a} == *A* ]] && echo associative
for x in 'a=(); echo ${a@a}' 'declare -A m=(); echo ${m@a}'; do ( eval "$x" ) 2> /dev/null; echo $?; done
## STDOUT:
A a A
associative
1
1
## END

#### the length of an element that the arrays of the shell do not have
set -u
true; echo "${#PIPESTATUS[5]}"
f() { echo "${#FUNCNAME[5]}"; }; f
## STDOUT:
0
0
## END

#### export and readonly refuse an element, and do not evaluate its subscript
set -u
export "a[x]=1"; echo $?
readonly a[1]=2 b=3; echo $?
echo "${a-unset} $b"
## STDOUT:
1
1
unset 3
## END
