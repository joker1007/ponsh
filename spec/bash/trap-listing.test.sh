# What `trap` and `trap -p` list.

#### the signals come first, by number, and DEBUG and the like after them
trap 'echo a' TERM RETURN ERR USR1 INT HUP
trap 'echo b' EXIT
trap
trap - EXIT
trap 'x=1' DEBUG
trap
## STDOUT:
trap -- 'echo b' EXIT
trap -- 'echo a' SIGHUP
trap -- 'echo a' SIGINT
trap -- 'echo a' SIGUSR1
trap -- 'echo a' SIGTERM
trap -- 'echo a' ERR
trap -- 'echo a' RETURN
trap -- 'echo a' SIGHUP
trap -- 'echo a' SIGINT
trap -- 'echo a' SIGUSR1
trap -- 'echo a' SIGTERM
trap -- 'x=1' DEBUG
trap -- 'echo a' ERR
trap -- 'echo a' RETURN
## END

#### names after -p are listed in their order
trap 'echo a' INT HUP ERR
trap -p ERR INT USR1 HUP INT
## STDOUT:
trap -- 'echo a' ERR
trap -- 'echo a' SIGINT
trap -- 'echo a' SIGHUP
trap -- 'echo a' SIGINT
## END

#### a command with control characters stands in plain quotes
trap $'echo a\techo \'b\'\necho c' USR1
trap
## STDOUT:
trap -- 'echo a	echo '\''b'\''
echo c' SIGUSR1
## END

#### a command that is one quote
trap "'" USR1
trap
## STDOUT:
trap -- \' SIGUSR1
## END

#### a trap that runs is listed
trap 'trap -p; trap -p EXIT; echo $(trap)' EXIT
exit 3
## status: 3
## STDOUT:
trap -- 'trap -p; trap -p EXIT; echo $(trap)' EXIT
trap -- 'trap -p; trap -p EXIT; echo $(trap)' EXIT
trap -- 'trap -p; trap -p EXIT; echo $(trap)' EXIT
## END

#### the trap for EXIT runs once, and one that it sets does not run
trap 'echo in; trap "echo new" EXIT; trap; (exit 4); exit 5' EXIT
exit 3
## status: 5
## STDOUT:
in
trap -- 'echo new' EXIT
## END

#### the trap for EXIT can take itself away
trap 'trap - EXIT; trap; echo done' EXIT
## STDOUT:
done
## END

#### a signal in the trap for EXIT does not run it again
"$BASH" -c 'trap "echo ex; trap : USR1; kill -TERM \$\$; echo no" EXIT' 2>/dev/null
echo $?
## STDOUT:
ex
143
## END

#### a subshell in the trap for EXIT does not run it
trap 'echo ex; (echo sub); (trap "echo own" EXIT); echo $(echo cs) | cat' EXIT
## STDOUT:
ex
sub
own
cs
## END
