## dialect: bash

# Functions, variable scope and bash built-ins.

#### local variables shadow and vanish
x=global
f() { local x=inner; echo "$x"; }
f; echo "$x"
## STDOUT:
inner
global
## END

#### dynamic scope reaches the caller's locals
outer() { local v=outer; inner; }
inner() { echo "$v"; }
outer
## stdout: outer

#### function keyword
function greet { echo "hi $1"; }
greet you
## stdout: hi you

#### FUNCNAME names the call stack
a() { b; }
b() { echo "${FUNCNAME[0]} ${FUNCNAME[1]}"; }
a
## stdout: b a

#### PIPESTATUS holds every status of a pipeline
true | false | (exit 3)
echo "${PIPESTATUS[*]}"
## stdout: 0 1 3

#### pipefail
set -o pipefail
false | true
echo $?
## stdout: 1

#### declare with integer attribute
declare -i n=5
n+=3
echo "$n"
## stdout: 8

#### nameref
target=1
set_it() { local -n ref=$1; ref=2; }
set_it target
echo "$target"
## stdout: 2

#### printf -v assigns to a variable
printf -v out '%03d' 5
echo "$out"
## stdout: 005

#### printf %q quotes for reuse
printf '%q\n' 'a b'
## stdout: a\ b

#### combined redirection of stdout and stderr
{ echo out; echo err >&2; } &> f
sort f
## STDOUT:
err
out
## END

#### ERR trap
trap 'echo caught' ERR
false
echo after
## STDOUT:
caught
after
## END

#### type identifies builtins, functions and keywords
f() { :; }
type -t cd f if
## STDOUT:
builtin
function
keyword
## END

#### pushd and popd keep a directory stack
mkdir a
pushd a >/dev/null
basename "$PWD"
popd >/dev/null
basename "$PWD"
## STDOUT:
a
work
## END

#### case fall-through operators
case a in
  a) echo one ;&
  b) echo two ;;&
  a) echo three ;;
  *) echo never ;;
esac
## STDOUT:
one
two
three
## END
