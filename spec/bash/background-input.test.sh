# What a command in the background reads. The input of the script itself is a file with a
# line in it, given with `<`, where it is of interest.

#### a command in the background does not read the input of the script
"$BASH" -c 'cat & wait; { cat & wait; }; ( cat & wait ); { cat & wait; } 2>&1; echo end' <<< script
## STDOUT:
end
## END

#### it reads the input of the commands around it
{ cat & wait; } <<< group
( cat & wait ) <<< subshell
for i in 1; do cat & wait; done <<< for
if true; then cat & wait; fi <<< if
case a in a) cat & wait;; esac <<< case
while :; do cat & wait; break; done << E
while
E
{ { cat; } & wait; } <<< nested
{ true && cat & wait; } <<< list
{ cat | cat & wait; } <<< pipeline
{ read a | cat & wait; read a; echo "[$a]"; } <<< read
## STDOUT:
group
subshell
for
if
case
while
nested
list
pipeline
[]
## END

#### it reads what a pipe brings
echo group | { cat & wait; }
echo subshell | ( cat & wait )
echo redirected | { cat & wait; } 2>&1
f() { cat & wait; }; echo function | f
echo eval | eval 'cat & wait'
echo inner | { { cat & wait; } & wait; }
echo background | { cat & wait; } & wait
## STDOUT:
group
subshell
redirected
function
eval
inner
background
## END

#### a function reads the input given with its definition, not that of a call
f() { cat & wait; } <<< definition; f
"$BASH" -c 'g() { cat & wait; }; g <<< call; { g; } <<< around'
## STDOUT:
definition
around
## END

#### a subshell in a group with input does not pass it on to its background
{ ( cat & wait ); } <<< x
{ { cat & wait; } 2>&1; } <<< x
{ ( cat & wait ) | cat; } <<< x
{ ( cat & wait ) & wait; } <<< x
printf '1\n2\n' | while read -r a; do ( cat & wait ); echo "$a"; done
## STDOUT:
1
2
## END

#### a command substitution does
{ echo "[$(cat & wait)]"; } <<< x
echo p | { x=$(cat & wait); echo "[$x]"; }
## STDOUT:
[x]
[p]
## END

#### exec gives the shell its input, which the background does not read
"$BASH" -c 'exec <<< x; cat & wait; read a; echo "[$a]"'
{ exec <<< y; cat & wait; } <<< x
## STDOUT:
[x]
y
## END

#### which redirections give input
run() { "$BASH" -c "$1" <<< script; }
run '{ cat & wait; } <&0'
run '{ cat & wait; } 3< /dev/null'
run '{ cat & wait; } 3<&0'
run '{ cat & wait; } {v}< /dev/null'
run '{ cat & wait; } 2>&1'
## STDOUT:
script
script
## END

#### the commands after a group get what was there before
{ { cat & wait; } <<< y; cat & wait; } <<< x
## STDOUT:
y
x
## END

#### a coprocess and what it runs in the background read its pipe
coproc { cat & wait; }
echo i >&"${COPROC[1]}"; exec {COPROC[1]}>&-; cat <&"${COPROC[0]}"
## STDOUT:
i
## END

#### with job control the background reads the input of the script
"$BASH" -c 'set -m; cat & wait' <<< x
## STDOUT:
x
## END
