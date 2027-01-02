# Background jobs and the builtins that deal with them, outside an interactive shell.

## dialect: bash

#### jobs 1
sleep 0.1 & wait $!; echo $?
## STDOUT:
0
## END

#### jobs 2
(exit 3) & wait %1; echo $?
## STDOUT:
3
## END

#### jobs 3
sleep 5 & kill %1; wait %1; echo $?
## STDOUT:
143
## END

#### jobs 4
sleep 5 & kill %1; wait; echo $?
## STDOUT:
0
## END

#### jobs 5
sleep 30 & sleep 0.2; cat /proc/$!/comm; kill $!; wait $!; echo $?
## STDOUT:
sleep
143
## END

#### jobs 6
sleep 30 | cat & sleep 0.2; kill %1; wait %1; echo $?
## STDOUT:
143
## END

#### jobs 7
sleep 0.3 & jobs; wait; jobs; echo end
## STDOUT:
[1]+  Running                    sleep 0.3 &
end
## END

#### jobs 8
sleep 0.3 & sleep 0.2 & jobs; wait
## STDOUT:
[1]-  Running                    sleep 0.3 &
[2]+  Running                    sleep 0.2 &
## END

#### jobs 10
sleep 0.2 & (exit 7) & wait -n; echo $?; wait -n; echo $?; wait -n; echo $?
## STDOUT:
7
0
127
## END

#### jobs 11
wait 99999; echo $?
## STDOUT:
127
## END

#### jobs 12
wait %3; echo $?
## STDOUT:
127
## END

#### jobs 13
trap 'echo got' USR1; sleep 1 & kill -USR1 $$; wait; echo $?; wait; echo $?
## STDOUT:
got
0
0
## END

#### jobs 14
trap 'echo got' USR1; sleep 1 & (sleep 0.2; kill -USR1 $$) & wait %1; echo $?
## STDOUT:
got
138
## END

#### jobs 15
set -m; sleep 0.1 & wait; echo $?; echo $-
## STDOUT:
0
hmBc
## END

#### jobs 16
set -m; sleep 5 & kill %1; wait %1; echo $?
## STDOUT:
143
## END

#### jobs 17
set -m; (sleep 0.1; exit 3); echo $?; true | false | (exit 5); echo "${PIPESTATUS[@]}"
## STDOUT:
3
0 1 5
## END

#### jobs 18
set -m; sleep 0.2 & sleep 0.1; jobs; fg >/dev/null; echo $?
## STDOUT:
[1]+  Running                    sleep 0.2 &
0
## END

#### jobs 19
set -m; x=$(echo a | cat); echo $x; f() { echo in | tr a-z A-Z; }; f | cat
## STDOUT:
a
IN
## END

#### jobs 20
fg; echo $?; bg; echo $?
## STDOUT:
1
1
## END

#### jobs 21
sleep 5 & disown; jobs; kill $!; wait; echo $?
## STDOUT:
0
## END

#### jobs 22
sleep 0.1 & wait %%; echo $?; sleep 0.1 & wait %+; echo $?
## STDOUT:
0
0
## END

#### jobs 23
echo a | (read x; echo $x) | cat; echo "${PIPESTATUS[@]}"
## STDOUT:
a
0 0 0
## END

#### jobs 24
true & wait $!; echo $?; false & wait $!; echo $?
## STDOUT:
0
1
## END

#### jobs 25
sleep 5 & jobs -p >/dev/null; jobs -l | sed 's/[0-9][0-9]*/N/g; s/  */ /g'; kill %1
## STDOUT:
[N]+ N Running sleep N &
## END

#### jobs 26
cat /dev/null | sleep 0.1 & wait $!; echo $? $(jobs | wc -l)
## STDOUT:
0 0
## END

#### jobs 27
echo hi | cat & wait; echo done
## STDOUT:
hi
done
## END

#### jobs 28
x=1; x=2 env | grep -c '^x=2' & wait
## STDOUT:
1
## END

#### jobs 29
{ sleep 0.1; echo late; } & echo early; wait
## STDOUT:
early
late
## END

#### jobs 30
nosuchcmd_zz & wait $!; echo $?
## STDOUT:
127
## END

#### jobs 31
nosuchcmd_zz | cat; echo "${PIPESTATUS[@]}"
## STDOUT:
127 0
## END

#### jobs 32
exec 3>&1; echo x | cat >&3; { echo y; } | { cat; echo z; }
## STDOUT:
x
y
z
## END

#### jobs 33
f() { return 5; }; f | f; echo $?; f & wait $!; echo $?
## STDOUT:
5
5
## END

#### jobs 34
kill -l >/dev/null; kill %9; echo $?
## STDOUT:
1
## END

#### stopped and continued 1
sleep 1 & kill -STOP $!; sleep 0.2; kill -CONT $!; wait $!; echo $?
## STDOUT:
0
## END

#### stopped and continued 2
(sleep .1; exit 3) & (sleep .4; exit 4) & wait -n $!; echo $?; wait
## STDOUT:
4
## END

#### stopped and continued 3
(sleep .1; exit 3) & (sleep .4; exit 4) & wait -n %1 %2; echo $?; wait -n; echo $?
## STDOUT:
3
4
## END

#### stopped and continued 4
set -m; sleep 0.3 & kill -STOP %1; wait %1; echo $?; kill -CONT %1; wait; echo $?
## STDOUT:
147
0
## END

#### what jobs says of a job that was stopped, with job control and without it
sleep 30 &
p=$!
kill -STOP $p; sleep 0.2
jobs
kill -CONT $p; kill $p; wait $p 2>/dev/null
echo "st $?"
set -m
sleep 30 & p=$!
kill -STOP $p; sleep 0.2; jobs; jobs -l | sed 's/^\(\[1\]+\) *[0-9]* /\1 N /'
kill -TTIN $p; kill -CONT $p; sleep 0.2; kill -TTIN $p; sleep 0.2; jobs; jobs -l | sed 's/^\(\[1\]+\) *[0-9]* /\1 N /'
wait $p; echo "w $?"
kill -CONT $p; sleep 0.1; jobs
kill $p; wait $p; echo "w $?"
## STDOUT:
[1]+  Running                    sleep 30 &
st 143
[1]+  Stopped                    sleep 30
[1]+ N Stopped (signal)           sleep 30
[1]+  Stopped                    sleep 30
[1]+ N Stopped (tty input)        sleep 30
w 149
[1]+  Running                    sleep 30 &
w 143
## END

#### job control without a terminal sees that a job in the foreground stops
set -m
/bin/sh -c 'kill -STOP $$; exit 4'; echo "a $?"; jobs | wc -l
fg > /dev/null; echo "b $?"
(kill -TSTP $BASHPID; exit 5); echo "c $?"
bg > /dev/null; wait %1; echo "d $?"
/bin/sh -c 'kill -STOP $$; exit 6' || echo "e $?"
kill -CONT %1; wait %1; echo "f $?"
f() { command /bin/sh -c 'kill -STOP $$; exit 7'; echo "g $?"; }; f
kill -CONT %1; wait; jobs
## STDOUT:
a 147
1
b 4
c 148
d 5
e 147
f 6
g 147
## END

#### a job has a process group of its own, and what runs in a subshell is in that of the subshell
set -m
group() { /bin/ps -o pgid= -p "$1" | tr -d ' '; }
shell=$(group $$)
/bin/sh -c '[ "$(/bin/ps -o pgid= -p $$ | tr -d " ")" = $$ ] && echo own'; :
(own=$(group $BASHPID); [ "$own" = $BASHPID ] && echo own
/bin/sh -c '[ "$(/bin/ps -o pgid= -p $$ | tr -d " ")" = '"$own"' ] && echo of the subshell'; :)
x=$(:; group $BASHPID); [ "$x" = "$shell" ] && echo of the shell
set +m
/bin/sh -c '[ "$(/bin/ps -o pgid= -p $$ | tr -d " ")" = '"$shell"' ] && echo of the shell'; :
## STDOUT:
own
own
of the subshell
of the shell
of the shell
## END

#### a job that the interrupt key ends takes a script with job control along
"$BASH" -c 'set -m; trap "echo bye \$?" EXIT; /bin/sh -c "kill -INT \$\$"; echo not reached'; echo $?
"$BASH" -c 'set -m; if /bin/sh -c "kill -INT \$\$" | /bin/true; then echo not reached; fi'; echo $?
"$BASH" -c 'set -m; (/bin/sh -c "kill -INT \$\$"; echo in $?); echo $?'; echo $?
"$BASH" -c 'set -m; /bin/sh -c "kill -INT \$\$" & wait $!; echo $?'; echo $?
"$BASH" -c '/bin/sh -c "kill -INT \$\$"; echo $?'; echo $?
## STDOUT:
bye 130
130
130
in 130
0
0
130
0
130
0
## END

#### a program at the end of a command string takes the place of the shell with job control
"$BASH" -c 'set -m; /bin/sh -c "[ \$\$ = $$ ]"'; echo $?
"$BASH" -c 'set -m; (exit 3); A=1 /bin/sh -c "[ \$\$ = $$ ]"'; echo $?
"$BASH" -c 'set -m; trap "echo bye" EXIT; /bin/sh -c "[ \$\$ = $$ ]"'; echo $?
"$BASH" -c 'set -m; /bin/sleep 0.1 & /bin/sh -c "[ \$\$ = $$ ]"'; echo $?
"$BASH" -c 'set -m; : && /bin/sh -c "[ \$\$ = $$ ]"'; echo $?
"$BASH" -c 'set -m; ! /bin/sh -c "[ \$\$ = $$ ]"'; echo $?
printf 'a\nb\n' | "$BASH" -c 'set -m; read x; /bin/cat'
timeout 0.3 "$BASH" -c 'set -m; /bin/sh -c "trap \"echo told; exit 0\" TERM; while :; do /bin/sleep 0.01; done"'; echo $?
## STDOUT:
0
0
bye
1
1
1
0
b
told
124
## END

#### the trap for errors runs when the interrupt key ends a job and the script
trap_it() { "$BASH" -c "set -m; trap 'echo ERR \$?' ERR; $1; echo not reached"; echo $?; }
int='/bin/sh -c "kill -INT \$\$"'
trap_it "$int"
trap_it "{ $int; echo in; }"
trap_it "trap 'echo EXIT' EXIT; $int"
trap_it "trap 'exit 7' ERR; $int"
trap_it "if $int; then :; fi"
trap_it "$int || :"
trap_it "! $int"
trap_it "$int | /bin/true"
trap_it "f() { $int; echo in; }; f"
trap_it "set -E; f() { $int; echo in; }; f"
## STDOUT:
ERR 130
130
ERR 130
130
ERR 130
EXIT
130
7
130
130
130
130
130
ERR 130
130
## END

#### a trap for children that changed state does not end a wait
trap 'echo child' CHLD; sleep 0.2 & sleep 0.4 & wait; echo $?
## STDOUT:
child
child
0
## END

#### wait -p leaves the process that it waited for last in a variable
same() { [[ $v == "$1" ]]; echo "$2 $?"; }
true & p=$!; wait -p v $p; same $p $?
(exit 3) & p=$!; wait -p v %1; same $p $?
true | (exit 3) & p=$!; wait -p v %%; same $p $?
(exit 3) & p=$!; (exit 4) & q=$!; wait -p v $q $p; same $p $?
(exit 3) & p=$!; (exit 4) & q=$!; wait -p v $p $q; same $q $?
(exit 3) & p=$!; sleep 0.2; wait -p v $p; same $p $?
true & p=$!; wait -p v 1 $p 2> /dev/null; same $p $?
(exit 3) & p=$!; wait -n -p v $p; same $p $?
i=1; a=(1 2 3); true & p=$!; wait -p 'a[$i]' $p; v=${a[1]}; same $p $?; echo "${a[0]} ${a[2]}"
f() { local v; true & p=$!; wait -p v $p; same $p $?; }; v=old; f; echo $v
## STDOUT:
0 0
3 0
3 0
3 0
4 0
3 0
0 0
3 0
0 0
1 3
0 0
old
## END

#### wait -p unsets the variable if there is nothing to wait for
v=5; wait -p v; echo "$? ${v-unset}"
v=5; true & wait -p v; echo "$? ${v-unset}"
v=5; wait -p v 1 2> /dev/null; echo "$? ${v-unset}"
v=5; true & wait -p v $! %7 2> /dev/null; echo "$? ${v-unset}"
v=5; wait -n -p v; echo "$? ${v-unset}"
v=5; wait -n -p v %7 2> /dev/null; echo "$? ${v-unset}"
a=(1 2); wait -p 'a[1]' 1 2> /dev/null; echo "$? ${a[*]}"
readonly r=1; (exit 3) & wait -p r $! 2> /dev/null; echo "$? $r"
## STDOUT:
0 unset
0 unset
127 unset
127 unset
127 unset
127 unset
127 1 2
1 1
## END
