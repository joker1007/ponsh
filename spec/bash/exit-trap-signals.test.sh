# The EXIT trap of a shell that a signal ends.

#### the trap runs, and the shell still dies of the signal
for signal in HUP INT USR1 USR2 PIPE ALRM TERM VTALRM; do
  "$BASH" -c 'trap "echo ex" EXIT; kill -s '$signal' $$; echo no'
  echo $signal $?
done 2>/dev/null
## STDOUT:
ex
HUP 129
ex
INT 130
ex
USR1 138
ex
USR2 140
ex
PIPE 141
ex
ALRM 142
ex
TERM 143
ex
VTALRM 154
## END

#### the trap runs at once, whatever the shell waits for
ended() {
  SECONDS=0
  "$BASH" -c "trap 'echo ex' EXIT; (sleep 0.2; kill \$\$) > /dev/null & $1; echo no" 2>/dev/null
  echo $? $((SECONDS >= 5))
}
ended 'sleep 8 > /dev/null'
ended 'sleep 8 > /dev/null | cat > /dev/null'
ended '(sleep 8 > /dev/null; :)'
ended 'sleep 8 > /dev/null & wait'
ended 'sleep 8 > /dev/null & wait -n'
ended 'x=$(sleep 8)'
ended 'x=$(sleep 8; echo a)'
ended 'read x < <(sleep 8)'
ended 'mapfile x < <(sleep 8)'
ended 'while :; do :; done'
ended 'f() { while :; do :; done; }; x=$(f)'
## STDOUT:
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
ex
143 0
## END

#### the trap runs also while there is always something to read or to go on with
ended() {
  timeout -s KILL 5 "$BASH" -c "trap 'echo ex' EXIT; (sleep 0.2; kill \$\$) > /dev/null & $1; echo no" 2>/dev/null
  echo $?
}
ended 'x=$(while echo a; do sleep 0.01; done)'
ended 'mapfile x < <(while echo a; do sleep 0.01; done)'
ended 'for ((;;)); do continue; done'
ended 'mkfifo p; . ./p'; rm p
ended 'mkfifo p; echo no$(< p)'; rm p
## STDOUT:
ex
143
ex
143
ex
143
ex
143
ex
143
## END

#### a trap for a signal runs in a loop that only continues
timeout -s KILL 5 "$BASH" -c 'trap "echo term; exit 4" TERM; (sleep 0.2; kill $$) & for ((;;)); do continue; done'; echo $?
## STDOUT:
term
4
## END

#### a subshell does not die of a signal that came for the shell
"$BASH" -c 'trap "echo t" TERM; echo $(kill $$) $(trap "echo sub" EXIT; echo hi); echo end'
## STDOUT:
hi sub
t
end
## END

#### the trap of a subshell writes to the substitution the subshell is in
f() { local y=$(trap "echo sub" EXIT; echo a); echo "<$y>"; }
x=$(f); echo "[$x]"
g() { (trap "echo sub" EXIT; echo a); }
x=$(g); echo "[$x]"
## STDOUT:
[<a
sub>]
[a
sub]
## END

#### nothing after the signal runs
"$BASH" -c 'trap "echo ex" EXIT; kill $$ && echo no'; echo $?
"$BASH" -c 'trap "echo ex" EXIT; if kill $$; then echo no; fi'; echo $?
"$BASH" -c 'mkfifo p; trap "rm p; echo ex" EXIT; (sleep 0.2; kill $$) & cat < p || echo no'; echo $?
## STDOUT:
ex
143
ex
143
ex
143
## END

#### the status in the trap is that of the command before, and exit does not change the signal
"$BASH" -c 'trap "echo \$?" EXIT; (sleep 0.2; kill $$) & false; sleep 8 > /dev/null'; echo $?
"$BASH" -c 'trap "exit 5" EXIT; kill $$'; echo $?
## STDOUT:
1
143
143
## END

#### the trap runs where the signal finds the shell
"$BASH" -c 'f() { kill $$; echo no; }; trap "echo \$FUNCNAME" EXIT; f'; echo $?
"$BASH" -c 'trap "echo out; echo err >&2" EXIT; { kill $$; echo no; } > /dev/null' 2>&1; echo $?
## STDOUT:
f
143
err
143
## END

#### a signal with a trap of its own, or one that is ignored, does not end the shell
"$BASH" -c 'trap "echo ex" EXIT; trap "echo term" TERM; kill $$; echo on'; echo $?
"$BASH" -c 'trap "echo ex" EXIT; trap "" TERM; kill $$; echo on'; echo $?
"$BASH" -c 'trap "" TERM; exec "$BASH" -c "trap \"echo ex\" EXIT; kill \$\$; echo on"'; echo $?
"$BASH" -c 'trap "echo ex" EXIT; trap "echo term" TERM; trap - TERM; kill $$; echo no'; echo $?
## STDOUT:
term
on
ex
0
on
ex
0
on
ex
0
ex
143
## END

#### without the trap the signal ends the shell as ever
"$BASH" -c 'trap "echo ex" EXIT; trap - EXIT; kill $$; echo no'; echo $?
"$BASH" -c 'trap "" EXIT; kill $$; echo no'; echo $?
## STDOUT:
143
143
## END

#### a signal that comes while the trap runs ends the shell at once
"$BASH" -c 'trap "echo ex; kill \$\$; echo no" EXIT; kill $$'; echo $?
"$BASH" -c 'trap "echo ex; kill \$\$; echo no" EXIT; exit 3'; echo $?
## STDOUT:
ex
143
ex
143
## END

#### a subshell runs its own trap and not that of the shell
(trap 'echo sub' EXIT; kill $BASHPID; echo no) 2>/dev/null; echo $?
"$BASH" -c 'trap "echo ex" EXIT; (kill $BASHPID; echo no) & wait $!; echo $?' 2>/dev/null
"$BASH" -c 'trap "echo ex" EXIT; x=$(kill $BASHPID; echo no); echo "[$x] $?"' 2>/dev/null
"$BASH" -c 'x=$(trap "echo sub" EXIT; kill $BASHPID); echo "[$x] $?"' 2>/dev/null
"$BASH" -c '{ trap "echo sub" EXIT; kill $BASHPID; } | cat; echo ${PIPESTATUS[0]}' 2>/dev/null
## STDOUT:
sub
143
143
ex
[] 143
ex
[sub] 143
sub
143
## END

#### programs get the signals as they were
"$BASH" -c 'trap "echo ex" EXIT; sh -c "kill \$\$; echo no"; echo $?' 2>/dev/null
"$BASH" -c 'trap "echo ex" EXIT; exec sh -c "kill \$\$; echo no"'; echo $?
## STDOUT:
143
ex
143
## END

#### the interrupt key ends the shell only if it ends the program that runs
"$BASH" -c 'trap "echo ex" EXIT; (sleep 0.2; kill -INT $$) & sleep 0.6; echo on'; echo $?
"$BASH" -c 'trap "echo ex" EXIT; sh -c "kill -INT \$PPID; kill -INT \$\$"; echo no'; echo $?
## STDOUT:
on
ex
0
ex
130
## END

#### a signal for a subshell in the background reaches its trap
( trap 'echo in; exit 3' TERM; sleep 2 & wait ) & sleep 0.3; kill $!; wait $!; echo $?
( trap 'echo in; exit 4' TERM; sleep 2 & wait ) > out & sleep 0.3; kill $!; wait $!; echo $?; cat out
## STDOUT:
in
3
4
in
## END

#### a subshell with a process of its own is one level
(echo $BASH_SUBSHELL) & wait; (echo $BASH_SUBSHELL) | cat; ((echo $BASH_SUBSHELL); :) & wait; { echo $BASH_SUBSHELL; } | cat
(echo $BASHPID > a; sh -c 'echo $PPID' > b; :) & wait; cmp a b && echo same; (echo $BASHPID > a; :) & wait; [ $(cat a) = $! ] && echo same
(trap 'echo end' EXIT; false) > out & wait $!; echo $?; cat out; (:) > /nonexist/x 2>/dev/null & wait $!; echo $?
## STDOUT:
1
1
2
1
same
same
1
end
1
## END

#### a subshell with a process of its own that cannot redirect runs no trap
set -E; trap 'echo ERR' ERR; { ( : ) > /nonexist/x | cat; } 2> /dev/null; { ( : ) > /nonexist/x & } 2> /dev/null; wait $!; echo $?
## STDOUT:
ERR
1
## END

#### the subshell of a coprocess is two levels
coproc ( echo $BASH_SUBSHELL ); cat <&${COPROC[0]}; wait
## STDOUT:
2
## END

#### command -p does not change where the EXIT trap looks for programs
mkdir b; printf '#!/bin/sh\necho cleaned\n' > b/mycleanup; chmod +x b/mycleanup
PATH=$PWD/b:/usr/bin:/bin
{ (trap mycleanup EXIT; me=$BASHPID; { sleep 0.2; kill -TERM $me; } & command -p sleep 1); } 2> /dev/null
trap mycleanup USR1; { sleep 0.2; kill -USR1 $$; } & command -p sleep 0.5; mycleanup
## STDOUT:
cleaned
cleaned
cleaned
## END
