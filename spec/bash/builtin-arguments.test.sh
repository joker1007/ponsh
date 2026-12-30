## dialect: bash

# What builtins do with arguments, options and input that they cannot use.

#### an argument of exit, return or shift that is no number is an error, and the shell goes on
exit abc; echo "exit $?"
exit 99999999999999999999; echo "large $?"
exit '' 2; echo "empty $?"
f() { exit abc; echo "in f $?"; }; f
(exit abc; echo "subshell $?")
set -- a b; shift abc; echo "shift $? $#"
g() { return abc; echo no; }; g; echo "return $?"
trap 'exit abc' EXIT
exit 3
## STDOUT:
exit 2
large 2
empty 2
in f 2
subshell 2
shift 2 2
return 2
## END
## status: 3

#### an argument of exit that is no number ends the shell under errexit
set -e
exit abc
echo no
## stdout:
## status: 2

#### a second argument of exit abandons the line, through eval, source and functions
cat > script <<'END'
exit 1 2 || echo no; echo no
echo "exit $?"
eval 'exit 1 2; echo no
echo no'; echo no
echo "eval $?"
f() { shift 1 2; echo no; }; f || echo no
echo "function $?"
echo 'return 1 2
echo no' > sourced; . ./sourced; echo no
echo "source $?"
for i in 1 2; do continue 1 2; echo no; done; echo no
echo "continue $?"
if command exit 1 2; then echo no; fi; echo no
(exit 1 2
echo no); echo "subshell $?"
set -e; exit 1 2; echo no
echo "errexit $?"
trap 'exit 1 2; echo no' EXIT
exit 3
END
"$BASH" ./script; echo "status $?"
## STDOUT:
exit 2
eval 2
function 2
source 2
continue 2
subshell 2
errexit 2
status 3
## END

#### a second argument of exit ends a shell that was started with -c
(exit 1 2; echo no); echo "subshell $?"
"$BASH" -c 'exit 1 2; echo no
echo no'; echo "exit $?"
"$BASH" -c 'eval "return 1 2"; echo no'; echo "return $?"
"$BASH" -c 'trap "exit 1 2; echo no" EXIT; exit 3'; echo "trap $?"
## STDOUT:
subshell 1
exit 1
return 1
trap 3
## END

#### break looks at its argument only in a loop, and there ends the shell for one that is no number
break abc; echo "outside $?"
(for i in 1 2; do break abc; echo no; done; echo no); echo "break $?"
(for i in 1 2; do continue abc; echo no; done; echo no); echo "continue $?"
## STDOUT:
outside 0
break 2
continue 2
## END
