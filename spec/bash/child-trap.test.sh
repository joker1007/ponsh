# When the trap for CHLD runs, and how often. Each has an end of its own for a shell in which
# the trap would start itself over and over.

## dialect: bash

#### the trap does not run within itself
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; /bin/true' CHLD; /bin/true; /bin/true; trap - CHLD
echo $n
n=0
trap 't; x=$(echo 1)' CHLD; /bin/true; trap - CHLD
echo $n
n=0
trap 't; /bin/true | /bin/true' CHLD; (:); trap - CHLD
echo $n
n=0
f() { /bin/true; x=$(/bin/echo); }
trap 't; f' CHLD; x=$(/bin/true); trap - CHLD
echo $n
## STDOUT:
3
3
4
9
## END

#### it runs once for each child
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n>"' CHLD
/bin/true | /bin/true | /bin/true
echo a
(:); x=$(echo)
echo b
/bin/true & /bin/sleep 0.1
echo c
## STDOUT:
<1>
<2>
<3>
a
<4>
<5>
b
<6>
<7>
c
## END

#### children that end while the trap runs are kept for the next child after it
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n"; /bin/true; echo ">"' CHLD
/bin/true
echo a; :; echo b
/bin/true
echo c
for i in 1 2; do /bin/true; done
echo d
## STDOUT:
<1
>
a
b
<2
>
<3
>
c
<4
>
<5
>
<6
>
<7
>
<8
>
<9
>
<10
>
d
## END

#### so are those that were there before the trap ran
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n"; [ $n = 1 ] && /bin/sleep 0.3; echo ">"' CHLD
/bin/sleep 0.1 & /bin/true
echo a; :; echo b
/bin/true
echo c
## STDOUT:
<1
>
a
b
<2
>
<3
>
<4
>
c
## END

#### what is kept outlives the action, which a running trap does not change
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n>"; /bin/true; /bin/true' CHLD
/bin/true
echo a
trap - CHLD
/bin/true
trap 't; echo "{$n}"' CHLD
echo b
/bin/true
echo c
trap 't; echo "<$n>"; trap "t; echo \"{\$n}\"" CHLD; /bin/true' CHLD
/bin/true
echo d
/bin/true
echo e
## STDOUT:
<1>
a
b
{2}
{3}
{4}
c
<5>
d
{6}
{7}
e
## END

#### within a wait the trap runs for each child that is waited for
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; /bin/true' CHLD
/bin/sleep 0.1 & /bin/sleep 0.3 & /bin/sleep 0.5 & wait
echo $? $n
/bin/true
echo $n
## STDOUT:
0 3
4
## END

#### the traps of other signals do not keep it from running
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n>"' CHLD
trap 'echo u; /bin/true; /bin/true; echo v' USR1
kill -USR1 $$
echo a
trap 'echo x; /bin/true; echo y' EXIT
## STDOUT:
u
<1>
<2>
v
a
x
<3>
y
## END

#### such a trap runs within it, and its children are kept
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n"; [ $n = 1 ] && kill -USR1 $$; echo ">"' CHLD
trap 'echo u; /bin/true; echo v' USR1
/bin/true
echo a
/bin/true
echo b
## STDOUT:
<1
u
v
>
a
<2
>
<3
>
b
## END

#### a subshell in it has a trap of its own
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n"; (trap "echo S" CHLD; /bin/true; /bin/true; echo s); echo ">"' CHLD
/bin/true
echo a
## STDOUT:
<1
S
S
s
>
a
## END

#### the signal alone does not run it
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n>"' CHLD
kill -CHLD $$
echo a
/bin/true
echo b
## STDOUT:
a
<1>
b
## END

#### after an exit in it, it does not cut short the trap for the end
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 't; echo "<$n>"; exit 0' CHLD
trap 'echo x; /bin/true; /bin/true; echo y' EXIT
/bin/true
echo a
## STDOUT:
<1>
x
y
## END

#### long text that is fed to a command is no child
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
x=$(printf '%200000s' x)
trap 't; echo "<$n>"' CHLD
read y <<<"$x"
echo a
/bin/true
echo b
## STDOUT:
a
<1>
b
## END

#### traps of signals run between the parts of a list
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
trap 'echo u' USR1
kill -USR1 $$ && echo a
kill -USR1 $$ || echo b
trap 't; echo "<$n"; /bin/true; echo ">"' CHLD
/bin/true && /bin/true
echo c
## STDOUT:
u
a
u
<1
>
<2
>
<3
>
c
## END

#### a stopped child counts under job control
n=0
t() { n=$((n + 1)); if [ $n -gt 50 ]; then trap - CHLD; fi; }
set -m
trap 't; echo "<$n>"' CHLD
/bin/sleep 5 & p=$!
kill -STOP $p; wait $p
echo $?
trap - CHLD
kill -KILL $p
## STDOUT:
<1>
147
## END

#### the trap of a signal leaves the statuses of a pipeline as they are
for action in 'true | true | true' :; do
  trap "$action" USR1
  (exit 3) | (kill -USR1 $$; exit 4); echo "${PIPESTATUS[*]}"
  (exit 3) | (kill -USR1 $$; exit 4) || echo "${PIPESTATUS[*]}"
  (exit 3) | (kill -USR1 $$) && echo "${PIPESTATUS[*]}"
done
trap 'true | true | true' CHLD
(exit 3) | (exit 4); echo "${PIPESTATUS[*]}"
(exit 3) | (exit 4) || echo "${PIPESTATUS[*]}"
(exit 3) | true && echo "${PIPESTATUS[*]}"
## STDOUT:
3 4
3 4
3 0
3 4
3 4
3 0
3 4
3 4
3 0
## END

#### so it does with a pipeline that ends in the shell
shopt -s lastpipe
trap 'true | true | true' CHLD
(exit 3) | { :; (exit 5); }; echo "${PIPESTATUS[*]}"
(exit 3) | { :; (exit 5); } || echo "${PIPESTATUS[*]}"
## STDOUT:
3 5
3 5
## END

#### the trap of a signal sees the statuses, and the last argument and the status stay too
trap 'echo "${PIPESTATUS[*]}"; (exit 9)' USR1
(exit 3) | (kill -USR1 $$; exit 4); echo $?
trap 'false' USR1
: a; kill -USR1 $$; echo "$?"
## STDOUT:
3 4
4
0
## END
