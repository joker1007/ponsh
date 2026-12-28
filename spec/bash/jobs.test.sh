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

#### a trap ends a wait however close to its start the signal comes
trap ':' USR1; n=0
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  sleep 4 & p=$!; (kill -USR1 $$) & wait $p; [ $? = 138 ] && n=$((n+1)); kill $p
done
echo $n
## STDOUT:
20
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
kill -STOP $p; sleep 0.2; jobs; jobs -l | sed 's/[0-9][0-9][0-9]*/N/'
kill -TTIN $p; kill -CONT $p; sleep 0.2; kill -TTIN $p; sleep 0.2; jobs; jobs -l | sed 's/[0-9][0-9][0-9]*/N/'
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

#### a trap for children that changed state does not end a wait
trap 'echo child' CHLD; sleep 0.2 & sleep 0.4 & wait; echo $?
## STDOUT:
child
child
0
## END
