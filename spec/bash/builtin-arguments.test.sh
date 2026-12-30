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

#### enable -n turns off the builtins that declare variables too
x='1 2'
enable -n export declare local typeset readonly
f() { local a=1 && echo no; }
for name in export declare local typeset readonly; do
  "$name" a=1 2>/dev/null; echo "$name $?"
done
declare a=$x 2>/dev/null; echo "word $?"
f 2>/dev/null; echo "in f $?"
command export a=1 2>/dev/null; echo "command $?"
builtin export a=1 2>/dev/null; echo "builtin $?"
y=$(export a=1 2>/dev/null; echo "substitution $?"); echo "$y"
y=$(export a=1 2>/dev/null); echo "alone $?"
export a=1 2>/dev/null | cat; echo "pipe ${PIPESTATUS[0]}"
type -t export; echo "type $?"
command -v export; echo "command -v $?"
echo "[$a]"
enable export; export a=1; echo "on $? $a"
## STDOUT:
export 127
declare 127
local 127
typeset 127
readonly 127
word 127
in f 127
command 127
builtin 1
substitution 127
alone 127
pipe 127
type 1
command -v 1
[]
on 0 1
## END

#### enable -n lets a program take the place of a builtin
mkdir bin
for name in export true echo; do
  printf '#!/bin/sh\nprintf "<%%s>" %s "$@"; echo\n' "$name" > "bin/$name"
done
chmod +x bin/*
PATH=$PWD/bin:$PATH
x='1 2'
enable -n export true echo
export a=$x b="$x" c
true 1
echo a
y=$(echo b); printf '%s\n' "$y"
f() { echo c; }; y=$(f); printf '%s\n' "$y"
export d=1 | cat
y=$(export e=$x); printf '%s\n' "$y"
type -t export true echo
enable -n
## STDOUT:
<export><a=1><2><b=1 2><c>
<true><1>
<echo><a>
<echo><b>
<echo><c>
<export><d=1>
<export><e=1><2>
file
file
file
enable -n echo
enable -n export
enable -n true
## END

#### builtin does not run what enable -n turned off
enable -n cd eval
builtin cd / 2>/dev/null; echo $?
builtin eval echo no 2>/dev/null; echo $?
enable cd; builtin cd /; echo "$? $PWD"
compgen -A disabled
compgen -A enabled eval | grep -x eval; echo $?
## STDOUT:
1
1
0 /
eval
1
## END

#### a function named as a builtin that declares gets expanded arguments
export() { printf '<%s>' "$@"; echo; }
x='1 2'
export a=$x b="$x" c=* d+=$x e[1]=$x $x f=(1 2)
enable -n export
export a=$x b="$x"
## STDOUT:
<a=1 2><b=1 2><c=*><d+=1 2><e[1]=1 2><1><2><f>
<a=1><2><b=1 2>
## END
