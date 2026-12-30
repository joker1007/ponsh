# Where the DEBUG trap runs, and what BASH_COMMAND is then.

#### in front of each round of a for loop
trap 'echo "[$BASH_COMMAND] $i"' DEBUG
for i in 1   "a  b"; do :; done
set -- x
for i; do :; done
for i in; do :; done
for i in $nope; do :; done
## STDOUT:
[for i in 1 "a  b"] 
[:] 1
[for i in 1 "a  b"] 1
[:] a  b
[set -- x] a  b
[for i in "$@"] a  b
[:] x
## END

#### in front of each expression of for (( ))
trap 'echo "[$BASH_COMMAND]"' DEBUG
for ((i=0; i<2 ;i++ )); do :; done
for ((;;)); do break; done
## STDOUT:
[((i=0))]
[((i<2 ))]
[:]
[((i++ ))]
[((i<2 ))]
[:]
[((i++ ))]
[((i<2 ))]
[((1))]
[((1))]
[break]
## END

#### in front of case, [[ ]], (( )) and select
trap 'echo "[$BASH_COMMAND]"' DEBUG
case   "a  $x"   in b) ;; esac
[[ a   ==   a&&-n b||c ]]
(( 1+1  ))
select x in a   b; do break; done <<< 1 2> /dev/null
select x in $nope; do break; done
## STDOUT:
[case "a  $x" in ]
[[[ a == a && -n b || -n c ]]]
[(( 1+1  ))]
[select x in a b]
[break]
[select x in $nope]
## END

#### not in front of if, while, until, groups, subshells and definitions
trap 'echo "[$BASH_COMMAND]"' DEBUG
if true; then :; fi
while false; do :; done
until true; do :; done
{ :; }
( : )
f() { :; }
## STDOUT:
[true]
[:]
[false]
[true]
[:]
## END

#### what the trap sees and changes at the head of a command
trap 'echo "$?"; x=b' DEBUG
x=a
case $x in b) echo changed ;; esac
(exit 3)
for i in 1; do echo "$?"; done
(exit 4)
[[ $? == 4 ]] && echo kept
## STDOUT:
0
0
0
changed
3
3
3
4
0
kept
## END

#### break in the trap leaves the loop
trap '[[ $BASH_COMMAND == for* && $i == 2 ]] && break' DEBUG
for i in 1 2 3; do echo $i; done
echo end
## STDOUT:
1
2
end
## END

#### the command runs before a break or continue of the trap takes effect
trap '[[ $BASH_COMMAND == *hit* ]] && continue' DEBUG
for i in 1 2; do echo a$i; echo hit; echo b; done
until ((hit++ > 1)); do echo body; done
echo $hit
hit=0
while :; do for ((; hit < 2; hit++)); do echo body; done; break; done
trap '[[ $BASH_COMMAND == for* || $BASH_COMMAND == *m++* ]] && break' DEBUG
for i in 3 4; do echo $i; done
echo $i
until ((m++ > 1)); do echo body; done
echo $m
## STDOUT:
a1
hit
a2
hit
3
body
body
3
1
## END

#### break in front of the first expression of for (( ))
trap '[[ $BASH_COMMAND == *=0* ]] && break' DEBUG
for ((i=0; i<2; i++)); do echo body; done
echo $i
for x in 1 2; do for ((i=0; i<2; i++)); do echo body; done; echo $x; done
## STDOUT:
0
1
2
## END

#### PIPESTATUS is not changed by the trap
trap ': | : | :' DEBUG
trap ':' ERR
(exit 3) | (exit 4)
echo "${PIPESTATUS[*]}"
## STDOUT:
3 4
## END

#### continue in the condition of a loop that is over
n=0
until continue; do echo body; done
while ((n++ < 2)) && continue; do echo body; done
echo $n
## STDOUT:
3
## END

#### the output of the trap goes where the redirections of the command go
trap 'echo trap' DEBUG
case a in a) ;; esac > /dev/null
for i in 1 2; do :; done > /dev/null
[[ a ]] > /dev/null
## STDOUT:
## END

#### in the shell itself for the simple commands of a pipeline
trap 'n=$((n+1)); [ $BASHPID = $$ ] || echo subshell' DEBUG
: | :
echo $n
x=1 | { cat; } | ( : ) | :
echo $n
f() { :; }
f | :
echo $n
## STDOUT:
3
6
9
## END

#### in the shell itself for a simple command in the background
trap 'n=$((n+1))' DEBUG
: & wait
echo $n
{ :; } & wait
echo $n
: && : & wait
echo $n
: | : & wait
echo $n
! : & wait
echo $n
## STDOUT:
3
5
7
11
14
## END

#### once for each command with functrace too
set -T
trap 'echo "$BASH_COMMAND" >> trapped' DEBUG
: a & wait
: b | cat
{ : c; } & wait
{ : d; } | cat
trap - DEBUG
LC_ALL=C sort trapped
## STDOUT:
: a
: b
: c
: d
cat
cat
trap - DEBUG
wait
wait
## END

#### exit in the trap for a part of a pipeline ends the shell
trap '[[ $BASH_COMMAND == *b* ]] && exit 5' DEBUG
: a | :
echo a
: | : b
echo no
## status: 5
## STDOUT:
a
## END

#### with lastpipe the last command runs it by itself
shopt -s lastpipe
exec 2>&1
trap 'echo "[$BASH_COMMAND]" >&2' DEBUG
: | for i in 1; do : $i; done
: | : last
## STDOUT:
[:]
[for i in 1]
[: $i]
[:]
[: last]
## END

#### once for an alias
shopt -s expand_aliases
alias say='echo said'
trap 'echo "[$BASH_COMMAND]"' DEBUG
say   a
## STDOUT:
[echo said a]
said a
## END

#### for what an alias stands for in a pipeline and in the background
shopt -s expand_aliases
alias e='echo al' in='e in' two='true 1; echo' group='{ echo x; }' piped='echo a | sed s/a/b/'
trap 'echo "[$LINENO $BASH_COMMAND]"' DEBUG
e   y | cat
true | in z
two | cat
group | cat
piped | cat
e b > /dev/null &
wait
## STDOUT:
[4 echo al y]
[4 cat]
al y
[5 true]
[5 echo al in z]
al in z
[6 true 1]
[6 echo]
[6 cat]

[7 cat]
x
[8 echo a]
[8 sed s/a/b/]
[8 cat]
b
[9 echo al b > /dev/null]
[10 wait]
## END

#### within the group that an alias stands for with functrace
shopt -s expand_aliases
alias group='{ echo x; }' e='echo al'
set -T
trap 'echo "$BASH_SUBSHELL $BASH_COMMAND" >&2' DEBUG
{ group | cat; e | cat; } 2>&1 | sort
## STDOUT:
1 cat
1 cat
1 echo al
2 echo x
al
x
## END

#### a pipeline in the background that is timed runs it in its own process
TIMEFORMAT=
trap 'n=$((n+1))' DEBUG
time true | true &
wait
echo $n
time true &
wait
echo $n
! true | true &
wait
echo $n
set -T
trap 'echo "$BASH_SUBSHELL $BASH_COMMAND" >> out' DEBUG
time true | : &
wait
trap - DEBUG
sort out
## STDOUT:
2
4
8
0 trap - DEBUG
0 wait
1 :
1 true
## END

#### within the traps for ERR and RETURN, but not within itself
trap 'echo "D $BASH_COMMAND"' DEBUG
trap 'echo "E $BASH_COMMAND"; :' ERR
false
trap - ERR
set -T
trap ':' RETURN
f() { echo f; }
f
## STDOUT:
D trap 'echo "E $BASH_COMMAND"; :' ERR
D false
D false
E false
D false
D trap - ERR
D set -T
D trap ':' RETURN
D f
D f
D echo f
f
D echo f
## END

#### the RETURN trap does not run within the DEBUG trap
set -T
f() { :; }
trap 'echo "R $BASH_COMMAND"' RETURN
trap 'f; echo D' DEBUG
: a
## STDOUT:
D
## END

#### the ERR trap runs within the DEBUG trap
trap 'echo "E $BASH_COMMAND"' ERR
trap 'false; echo "D $BASH_COMMAND"' DEBUG
echo a
## STDOUT:
E echo a
D echo a
a
## END

#### the trap of a signal has the command that it interrupted
trap 'echo   "$BASH_COMMAND"' USR1
kill   -USR1 $$
for i in 1   2; do kill -USR1   $$; done
## STDOUT:
kill -USR1 $$
kill -USR1 $$
kill -USR1 $$
## END

#### BASH_COMMAND has the blanks that bash gives it
trap 'echo "[$BASH_COMMAND]"' DEBUG
:   a  'b  c'   "$x"   \
  d
x=1    y=2
z=1   :   2>/dev/null   >&2 </dev/null
: 2>&1   <<<   a   >>/dev/null
echo   "$BASH_COMMAND"
## STDOUT:
[: a 'b  c' "$x" d]
[x=1 y=2]
[z=1 : 2> /dev/null 1>&2 < /dev/null]
[: 2>&1 <<< a >> /dev/null]
[echo "$BASH_COMMAND"]
echo "$BASH_COMMAND"
## END

#### BASH_COMMAND has the text of a here-document
trap 'echo "[$BASH_COMMAND]"' DEBUG
if :   <<A; :   b <<-"B" >/dev/null; then :; fi
$x
A
	b
	B
## STDOUT:
[: <<A
$x
A
]
[: b <<-'B' > /dev/null
b
B
]
[:]
## END

#### BASH_COMMAND in the ERR trap
trap 'echo "[$BASH_COMMAND]"' ERR
false   a
(exit   3)
[[ a   ==   b ]]
((  0  ))
## status: 1
## STDOUT:
[false a]
[( exit 3 )]
[[[ a == b ]]]
[((  0  ))]
## END

#### BASH_COMMAND outside of traps
case   "$BASH_COMMAND" in *case*) echo   "$BASH_COMMAND" ;; esac
## STDOUT:
echo "$BASH_COMMAND"
## END
