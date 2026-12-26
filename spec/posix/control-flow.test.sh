# Compound commands, lists and functions (POSIX 2.9).

#### if elif else
for n in 1 2 3; do
  if [ "$n" -eq 1 ]; then echo one
  elif [ "$n" -eq 2 ]; then echo two
  else echo many
  fi
done
## STDOUT:
one
two
many
## END

#### while with break and continue
i=0
while :; do
  i=$((i + 1))
  [ "$i" -eq 2 ] && continue
  [ "$i" -gt 4 ] && break
  echo "$i"
done
## STDOUT:
1
3
4
## END

#### until loop
i=3
until [ "$i" -eq 0 ]; do printf '%s ' "$i"; i=$((i - 1)); done; echo
## STDOUT:
3 2 1 
## END

#### for without in iterates the positional parameters
set -- x y
for a; do echo "$a"; done
## STDOUT:
x
y
## END

#### case with patterns and alternatives
for w in apple banana cherry 42; do
  case $w in
    a*) echo "a-word" ;;
    banana|cherry) echo "fruit" ;;
    [0-9]*) echo "number" ;;
    *) echo "other" ;;
  esac
done
## STDOUT:
a-word
fruit
fruit
number
## END

#### and-or lists short-circuit left to right
true && echo a || echo b
false && echo c || echo d
false || true && echo e
## STDOUT:
a
d
e
## END

#### negation inverts the status
! false; echo $?
! true; echo $?
## STDOUT:
0
1
## END

#### function arguments and return status
f() { echo "$# $1"; return 3; }
f a b
echo $?
## STDOUT:
2 a
3
## END

#### function sees and changes global variables
x=1
f() { x=2; }
f
echo "$x"
## stdout: 2

#### positional parameters are restored after a function call
f() { set -- inner; }
set -- outer
f
echo "$1"
## stdout: outer

#### recursion
fact() { if [ "$1" -le 1 ]; then echo 1; else echo $(($1 * $(fact $(($1 - 1))))); fi; }
fact 6
## stdout: 720

#### subshell does not change the parent
x=1
(x=2; cd /; exit 5)
echo "$x $? $(basename "$PWD")"
## stdout: 1 5 work

#### brace group shares the environment
x=1
{ x=2; }
echo "$x"
## stdout: 2

#### exit status of the script is that of the last command
false
## status: 1

#### exit with an explicit status
exit 7
## stdout:
## status: 7
