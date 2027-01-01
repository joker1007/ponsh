# How the status of a child gets to the shell where the signal for children is ignored.

## dialect: bash

#### commands have their status where the signal for children is ignored
trap '' CHLD
/bin/false; echo $?
(exit 3); echo $?
x=$(/bin/true; exit 4); echo $?
x=$(/bin/false); echo $?
/bin/false | (exit 2) | /bin/true; echo ${PIPESTATUS[*]}
/bin/cat <(/bin/false; echo a); echo $?
FOO=1 /bin/sh -c 'exit 5' > /dev/null; echo $?
(trap '' CHLD; (exit 6); echo $?; (exit 7)); echo $?
## STDOUT:
1
3
4
1
1 2 0
a
0
5
6
7
## END

#### and so do those in the background
trap '' CHLD
(exit 3) & wait $!; echo $?
(exit 4) & wait; echo $?
/bin/false & wait -n; echo $?
coproc { exit 5; }; wait $!; echo $?
set -m
(exit 6) & wait $!; echo $?
(exit 7); echo $?
## STDOUT:
3
0
1
5
6
7
## END

#### programs are started with the signal for children ignored, however they are started
ignored() { /bin/grep -c '^SigIgn.*[13579bdf]....$' /proc/self/status; }
ignored
trap '' CHLD
ignored
ignored | /bin/cat
/bin/grep -c '^SigIgn.*[13579bdf]....$' /proc/self/status | /bin/cat
x=$(/bin/grep -c '^SigIgn.*[13579bdf]....$' /proc/self/status); echo $x
x=$(ignored; :); echo $x
(ignored; :)
(ignored)
FOO=1 /bin/grep -c '^SigIgn.*[13579bdf]....$' /proc/self/status 2> "${null:=/dev/null}"
ignored & wait
/bin/cat <(ignored)
coproc ignored; read -r x <&"${COPROC[0]}"; echo $x
set -m; ignored; ignored & wait; set +m
(trap - CHLD; ignored)
(exec /bin/grep -c '^SigIgn.*[13579bdf]....$' /proc/self/status)
trap - CHLD
ignored
:
## STDOUT:
0
1
1
1
1
1
1
1
1
1
1
1
1
1
0
1
0
## END

#### a trap in the place of the ignored signal runs, and one before it does not
trap '' CHLD; trap -p CHLD; trap -p
(trap -p CHLD)
trap 'echo ended' CHLD; /bin/true; echo a
trap '' CHLD; /bin/true; echo b
(trap 'echo ended' CHLD; /bin/true; echo c)
trap - CHLD; trap -p CHLD; /bin/false; echo $?
## STDOUT:
trap -- '' SIGCHLD
trap -- '' SIGCHLD
trap -- '' SIGCHLD
ended
a
b
ended
c
1
## END

#### a shell that is started with the signal for children ignored
/bin/sh -c 'trap "" CHLD; exec "$@"' sh "$BASH" -c '
/bin/false; echo $?; (exit 3); echo $?; x=$(:; exit 4); echo $?; (exit 5) & wait $!; echo $?
/bin/false | /bin/true; echo ${PIPESTATUS[*]}; trap "" CHLD; /bin/false; echo $?'
## STDOUT:
1
3
4
5
1 0
1
## END
