# The status of a shell that ends in a trap.

#### exit without a status in the EXIT trap gives what the shell ended with
(trap 'false; exit' EXIT; exit 3); echo $?
(trap 'true; exit' EXIT; false); echo $?
(trap '(exit 4); exit' EXIT); echo $?
(trap 'false; exit --' EXIT; exit 3); echo $?
(trap 'f() { (exit 4); return; }; f; exit' EXIT; exit 3); echo $?
(trap 'f() { (exit 4); exit; }; f' EXIT; exit 3); echo $?
(trap 'eval "false; exit"' EXIT; exit 3); echo $?
(set -e; trap 'true; exit' EXIT; (exit 3); echo no); echo $?
"$BASH" -c 'trap "(exit 4); exit" EXIT; exit 3'; echo $?
## STDOUT:
3
1
0
3
3
3
3
3
3
## END

#### a status that the trap names or a failure under set -e counts
(trap 'exit 5' EXIT; exit 3); echo $?
(trap 'exit $?' EXIT; exit 3); echo $?
(trap 'false; exit $?' EXIT; exit 3); echo $?
(set -e; trap '(exit 4); echo no' EXIT; exit 3); echo $?
(trap 'false' EXIT; exit 3); echo $?
## STDOUT:
5
3
1
4
3
## END

#### an expansion that fails in the EXIT trap leaves the status
(set -u; trap 'echo $nope; echo no' EXIT; exit 3) 2>/dev/null; echo $?
(trap 'echo ${nope?}; echo no' EXIT; exit 3) 2>/dev/null; echo $?
(trap 'echo ${nope:?word}' EXIT) 2>/dev/null; echo $?
"$BASH" -uc 'trap "echo \$nope" EXIT; exit 3' 2>/dev/null; echo $?
(trap 'echo ${nope?}' USR1; kill -USR1 $BASHPID; echo no) 2>/dev/null; echo $?
## STDOUT:
3
3
0
3
1
## END

#### a part of a pipeline and a command in the background
{ trap 'false; exit' EXIT; (exit 3); } | cat; echo "${PIPESTATUS[0]}"
: | { trap 'true; exit' EXIT; (exit 3); }; echo $?
trap '(exit 4); exit' EXIT | cat; echo "${PIPESTATUS[0]}"
{ trap 'false; exit' EXIT; (exit 3); } & wait $!; echo $?
## STDOUT:
3
3
0
3
## END

#### a subshell in the trap ends with its own status
trap '(false; exit); echo $?; { false; exit; } | cat; echo "${PIPESTATUS[0]}"' EXIT; (exit 3)
## STDOUT:
1
1
## END
## status: 3

#### exit in the trap of a signal gives the status from before it
"$BASH" -c 'trap "(exit 4); exit" USR1; (exit 6); kill -USR1 $$; echo no'; echo $?
"$BASH" -c 'trap "(exit 4); exit" EXIT; trap "exit 7" USR1; kill -USR1 $$; echo no'; echo $?
"$BASH" -c 'trap "trap \"false; exit\" EXIT; (exit 9); exit" USR1; kill -USR1 $$'; echo $?
## STDOUT:
0
7
0
## END

#### exit in the traps ERR and RETURN gives the status from before them
(trap '(exit 4); exit' ERR; (exit 6); echo no); echo $?
(f() { trap '(exit 4); exit' RETURN; (exit 6); }; f; echo no); echo $?
(f() { trap '(exit 4); exit' RETURN; (exit 6); return 7; }; f; echo no); echo $?
(trap '(exit 4); exit' DEBUG; echo no); echo $?
## STDOUT:
6
6
6
4
## END
