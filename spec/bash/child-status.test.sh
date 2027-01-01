# How the status of a child gets to the shell where the signal for children is ignored, and where
# the shell waits for other children before.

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

#### the commands of a pipeline whose last one waits in the shell
shopt -s lastpipe
/bin/false | { /bin/sleep 0.05 & wait; }; echo ${PIPESTATUS[*]}
(exit 3) | (exit 4) | { /bin/sleep 0.05 & wait $!; (exit 5); }; echo ${PIPESTATUS[*]} $?
(/bin/sleep 0.1; exit 3) | { (exit 4) & wait $!; echo $?; }; echo ${PIPESTATUS[*]}
(kill -TERM $BASHPID) | { /bin/sleep 0.05 & wait; }; echo ${PIPESTATUS[*]}
(exit 3) | while :; do /bin/sleep 0.05 & wait; break; done; echo ${PIPESTATUS[*]}
(exit 3) | { /bin/cat <(/bin/sleep 0.05; echo a); :; /bin/cat <(echo b); }; echo ${PIPESTATUS[*]}
## STDOUT:
1 0
3 4 5 5
4
3 0
143 0
3 0
a
b
3 0
## END

#### the same with pipefail, in a function and within another such pipeline
shopt -s lastpipe; set -o pipefail
(exit 3) | (exit 5) | { /bin/sleep 0.05 & wait; /bin/true; }; echo $?
f() { (exit 4) | { /bin/sleep 0.05 & wait; }; echo ${PIPESTATUS[*]}; }
(exit 3) | f; echo ${PIPESTATUS[*]}
(exit 3) | { (exit 4) | { /bin/sleep 0.05 & wait; }; echo ${PIPESTATUS[*]}; /bin/sleep 0.02 & wait; }
echo ${PIPESTATUS[*]}
(exit 3) | { (/bin/sleep 0.05 & wait; (exit 4) | { /bin/sleep 0.05 & wait; }; echo ${PIPESTATUS[*]}); }
echo ${PIPESTATUS[*]}
! (exit 3) | { /bin/sleep 0.05 & wait; }; echo $? ${PIPESTATUS[*]}
## STDOUT:
5
4 0
3 0
4 0
3 0
4 0
3 0
0 3 0
## END

#### what runs in the background is not lost to the commands of such a pipeline
shopt -s lastpipe
(exit 7) & before=$!
(exit 3) | (exit 4) | { /bin/sleep 0.2 & /bin/sleep 0.05; :; :; }; echo ${PIPESTATUS[*]}
jobs -r | wc -l
wait $before; echo $?
wait; jobs; echo $?
## STDOUT:
3 4 0
1
7
0
## END
