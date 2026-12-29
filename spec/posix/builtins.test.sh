# Special and regular built-ins (POSIX 2.14 and utilities).

#### cd changes PWD and OLDPWD
mkdir sub
cd sub
basename "$PWD"
cd - >/dev/null
basename "$PWD"
## STDOUT:
sub
work
## END

#### export passes a variable to child processes
x=local; export y=exported
sh -c 'echo "[$x] [$y]"'
## stdout: [] [exported]

#### assignment before a command is temporary
x=1
x=2 sh -c 'echo "$x"'
echo "$x"
## STDOUT:
2
1
## END

#### unset removes variables and functions
x=1; f() { :; }
unset x; unset -f f
echo "[${x-unset}]"; f 2>/dev/null; echo $?
## STDOUT:
[unset]
127
## END

#### readonly rejects assignment
readonly r=1
(r=2) 2>/dev/null
echo "$? $r"
## stdout: 1 1

#### read splits on IFS and the last variable takes the rest
echo 'a b c d' | { read -r x y z; echo "$x|$y|$z"; }
## stdout: a|b|c d

#### eval parses its arguments again
cmd='echo $((1 + 1))'
eval "$cmd"
## stdout: 2

#### dot runs a file in the current shell
echo 'v=sourced' > lib.sh
. ./lib.sh
echo "$v"
## stdout: sourced

#### set -e exits on failure
set -e
false
echo unreachable
## stdout:
## status: 1

#### set -u rejects unset variables
set -u
echo "$nope" 2>/dev/null
echo unreachable
## stdout:
## status: 127

#### trap on exit runs when the shell exits
trap 'echo bye' EXIT
echo hi
## STDOUT:
hi
bye
## END

#### printf formats and reuses its format
printf '%s=%d\n' a 1 b 2
printf '%5s|%-5s|%03d\n' x y 7
## STDOUT:
a=1
b=2
    x|y    |007
## END

#### test compares strings, numbers and files
touch f
[ abc = abc ] && [ 2 -lt 10 ] && [ -f f ] && [ ! -d f ] && [ -n x ] && [ -z "" ] && echo ok
## stdout: ok

#### command not found sets status 127
no-such-command-here 2>/dev/null
echo $?
## stdout: 127

#### getopts parses options
set -- -a -b arg rest
while getopts ab: opt; do echo "$opt:${OPTARG-}"; done
shift $((OPTIND - 1))
echo "$1"
## STDOUT:
a:
b:arg
rest
## END

#### wait returns the status of a background job
(exit 4) &
wait $!
echo $?
## stdout: 4

#### eval and dot see the status of the command before them
echo 'echo "in the file: $?"' > file
f() { return "$?"; }
false; eval 'echo "in eval: $?"'
false; . ./file
(exit 7); eval f; echo "$?"
## STDOUT:
in eval: 1
in the file: 1
7
## END

#### eval and dot without a command in them succeed
printf '# nothing\n\n' > file
false; eval ''; echo "$?"
false; eval ' # nothing'; echo "$?"
false; . ./file; echo "$?"
## STDOUT:
0
0
0
## END
