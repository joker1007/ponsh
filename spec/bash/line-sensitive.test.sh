# Cases whose meaning depends on how the script is cut into lines.
#
# bash reads and runs a script line by line: an error in an expansion or an assignment to a
# readonly variable abandons the rest of its line, `shopt -s extglob` changes how the lines
# after it are read, and LINENO counts them. Printing these scripts one command to a line
# would change what they do, so the syntax oracle test leaves this file out.

## dialect: bash

#### basic 031: echo $((1/0)); echo after
echo $((1/0)); echo after
## stdout:
## status: 1

#### basic 071: readonly r=1; r=2; echo $? $r; unset r; echo $r
readonly r=1; r=2; echo $? $r; unset r; echo $r
## stdout:
## status: 1

#### basic 114: shopt -s nullglob; echo none*; shopt -u nullglob; echo none*; shopt -s
shopt -s nullglob; echo none*; shopt -u nullglob; echo none*; shopt -s extglob; touch a1 a2 b1; echo !(a*); echo @(a|b)1
## stdout:
## status: 2

#### basic 121: echo $LINENO
echo $LINENO
echo $LINENO
f() { echo $LINENO; }
f
## STDOUT:
1
2
3
## END

#### edge 099: x=1; readonly x; x=2 2>/dev/null; echo "still $x"
x=1; readonly x; x=2 2>/dev/null; echo "still $x"
## stdout:
## status: 1

#### edge 101: f() { local r=1; readonly r; r=2; }; f 2>/dev/null; echo "after $?"
f() { local r=1; readonly r; r=2; }; f 2>/dev/null; echo "after $?"
## stdout:
## status: 1

#### edge 113: shopt -s extglob; touch a.c b.h c.o; echo !(*.o); echo *.@(c|h); echo 
shopt -s extglob; touch a.c b.h c.o; echo !(*.o); echo *.@(c|h); echo ?(a|b).c; echo +(a|b|c).?; echo *(z).c
## stdout:
## status: 2

#### edge 114: shopt -s extglob; x=aaabbb; echo ${x##+(a)} ${x%%+(b)} ${x/+(a)/X}; [[
shopt -s extglob; x=aaabbb; echo ${x##+(a)} ${x%%+(b)} ${x/+(a)/X}; [[ foo.c == *.@(c|h) ]] && echo m; case foo in !(bar)) echo notbar;; esac
## stdout:
## status: 2

#### edge 116: shopt -s failglob; echo nomatch* 2>/dev/null; echo "st=$?"
shopt -s failglob; echo nomatch* 2>/dev/null; echo "st=$?"
## stdout:
## status: 1

#### edge 133: echo "$" "$ " $ "a$" "\$" '$' "$'x'" "${}" 2>/dev/null; echo "$[1+1]"
echo "$" "$ " $ "a$" "\$" '$' "$'x'" "${}" 2>/dev/null; echo "$[1+1]"
## stdout:
## status: 1

#### edge 223: declare x=1 y=2; echo $x $y; declare -r ro=1; ro=2 2>/dev/null; echo $
declare x=1 y=2; echo $x $y; declare -r ro=1; ro=2 2>/dev/null; echo $ro; declare -x ex=1; sh -c 'echo $ex'; declare -p x; declare -p ro ex | sort
## STDOUT:
1 2
## END
## status: 1

#### a killed job is listed by jobs when the commands share a line
sleep 5 & sleep 0.1; kill -9 %1; sleep 0.1; jobs; echo end
## STDOUT:
[1]+  Killed                     sleep 5
end
## END

#### set -v writes the lines as they are read
exec 2>&1
set -v
echo a \
  b; echo c

# comment
if true; then
  echo d
fi
cat <<END
e $((1 + 1))
END
x=$(echo sub); y=`echo sub`
eval 'echo f
echo g'
set +v
echo h
## STDOUT:
echo a \
  b; echo c
a b
c

# comment
if true; then
  echo d
fi
d
cat <<END
e $((1 + 1))
END
e 2
x=$(echo sub); y=`echo sub`
eval 'echo f
echo g'
echo f
f
echo g
g
set +v
h
## END

#### set -v does not write what an alias stands for
exec 2>&1
shopt -s expand_aliases
alias e='echo q'
set -v
e
## STDOUT:
e
q
## END

#### a trap names the line and the command that failed
set -E
trap 'echo "$LINENO $BASH_COMMAND"' ERR

false
f() {
  [[ a = b ]]
  true
}
f
true |
  false
x=$(exit 3)
trap 'echo a $LINENO
echo b $LINENO' ERR
false
## STDOUT:
4 false
6 [[ a = b ]]
11 false
12 x=$(exit 3)
a 15
b 16
## END
## status: 1

#### the lines of eval are numbered from its own
eval 'echo $LINENO
echo $LINENO'
eval 'f() {
  echo $LINENO
}'
f; eval 'eval "echo \$LINENO"'; x=$(eval 'echo $LINENO'); echo "$x"
## STDOUT:
1
2
4
6
6
## END

#### caller and BASH_LINENO know the line a file is read from
echo 'echo "${BASH_LINENO[*]}"; caller; caller 0; caller 1; caller 2; echo $?' > show
printf '%s\n' 'f() {' '  . ./show' '}' 'f' '. ./show' > main.sh
"$BASH" main.sh
"$BASH" -c '
. ./show'
## STDOUT:
2 4 0
2 main.sh
2 f main.sh
4 main main.sh
1
5 0
5 main.sh
5 main main.sh
1
2
2 NULL
1
## END

#### a list cannot be assigned to an element
a=(1 2)
a[1]=(x); echo not reached
echo $?
a[1]+=(x); echo not reached
echo $?
declare a[1]=(x); echo not reached
echo $?
declare -A m
m[k]=(x); echo not reached
echo $?
eval 'a[1]=(x)'; echo $?
echo "${a[@]}"
## STDOUT:
1
1
1
1
1
1 2
## END

#### a subscript below the start ends the line
a[-1]=y; echo not reached
echo $?
a=(5 6)
a=(1 [-7]=x 3); echo not reached
echo $? "${a[@]}"
declare b=([-1]=x); echo not reached
echo $?
## STDOUT:
1
1 1
1
## END

#### a list for an associative array with a word that has no key
declare -A m
m=([a]=1 b); echo not reached
echo $?; declare -p m
declare -A n=([a]=1 b); echo not reached
echo $?; declare -p n
m=([]=1); echo not reached
echo $?
## STDOUT:
1
declare -A m=([a]="1" )
1
declare -A n=([a]="1" )
1
## END

#### assigning a list to a readonly variable in a declaration ends the line
readonly x=1 a=(1)
declare a=(3); echo not reached
echo $? $a
readonly x=(3); echo not reached
echo $? $x
## STDOUT:
1 1
1 1
## END

#### under set -e, an assignment that cannot be made ends the script
set -e
trap 'echo end' EXIT
readonly x=1
if x=2; then echo no; fi || echo no
echo not reached
## status: 1
## stdout: end

#### so do other kinds of it, and one in front of a command
for script in 'a[-1]=y' 'a[1]=(x)' 'a=([-1]=x)' 'r=(1)' 'r=1 true' 'f() { r=1; }; f || :' 'declare r=(1)'; do
  printf '%s\n' 'set -e; readonly r' "$script" 'echo not reached' > script
  "$BASH" script 2> /dev/null; echo $?
done
## STDOUT:
1
1
1
1
1
1
1
## END

#### eval and a file that is read go on where their status is tested
printf 'x=2\necho after\n' > file
for script in '. ./file || echo no' '. ./file' 'eval "x=2" || echo tested' 'eval "x=2"'; do
  printf '%s\n' 'set -e; readonly x=1' "$script" 'echo on' > script
  "$BASH" script 2> /dev/null; echo $?
done
## STDOUT:
after
on
0
1
tested
on
0
1
## END

#### an error in an expression does not end the script under set -e
set -e
x=$((1 / 0)); echo not reached
echo on
## stdout: on

#### under set -e, a refused list ends the line if the builtin gives an attribute for values
for script in 'readonly -a x=(1)' 'declare -a x=(1)' 'declare -A x=([a]=1)' 'typeset -i x=(1)' 'declare +i x=(1)' 'export -a x=(1)' 'declare -l x=(1)' \
  'readonly x=(1)' 'declare x=(1)' 'declare +a x=(1)' 'declare -rx x=(1)' 'readonly -a y=([-5]=1)'; do
  printf '%s\n' 'set -e; readonly x=a' "$script || echo or" 'echo "on $?"' 'if '"$script; then echo no; fi" 'echo end' > script
  "$BASH" script 2> /dev/null; echo "$script: $?"
done
printf '%s\n' 'set -e; readonly x=a' 'eval "readonly -a x=(1); echo no" || echo or' 'echo on' 'eval "readonly -a x=(1)"' 'echo no' > script
"$BASH" script 2> /dev/null; echo $?
## STDOUT:
on 1
end
readonly -a x=(1): 0
on 1
end
declare -a x=(1): 0
on 1
end
declare -A x=([a]=1): 0
on 1
end
typeset -i x=(1): 0
on 1
end
declare +i x=(1): 0
on 1
end
export -a x=(1): 0
on 1
end
declare -l x=(1): 0
readonly x=(1): 1
declare x=(1): 1
declare +a x=(1): 1
declare -rx x=(1): 1
readonly -a y=([-5]=1): 1
or
on
1
## END

#### the line that a lookup in a command substitution reports
{
x=$(command -v cd) y=$(command -V nothing)
x=$(
  command -V nothing)
x=$(

type nothing); echo "$LINENO"
} 2>err
while read -r line; do echo "${line#*: }"; done <err
## STDOUT:
7
line 2: command: nothing: not found
line 4: command: nothing: not found
line 7: type: nothing: not found
## END

#### the line numbers of what an alias stands for
cat > script <<'END'
shopt -s expand_aliases
alias n='echo $LINENO' two='echo $LINENO
echo $LINENO' open='echo $LINENO "'
n
two; n
open
"; n
{ two
n; }
f() {
  two
  n
}
f
n
END
"$BASH" script
## STDOUT:
4
5
5
5
6 

7
8
8
9
11
11
12
15
## END

#### the lines of errors behind an alias
shopt -s expand_aliases
alias two='nothing1
nothing2' doc='cat <<E
nothing in
E'
{ two; nothing3
nothing4
doc
nothing5; } 2> err
{ two; } 2>> err
while read -r line; do echo "${line#*: }"; done < err
## STDOUT:
nothing in
line 6: nothing1: command not found
line 6: nothing2: command not found
line 6: nothing3: command not found
line 7: nothing4: command not found
line 9: nothing5: command not found
line 10: nothing1: command not found
line 10: nothing2: command not found
## END

#### set -v writes the lines of a function with aliases as they were read
exec 2>&1
shopt -s expand_aliases
alias e='echo x' two='echo 1
echo 2'
set -v
f() { e
two; }
f; two
e # comment
set +v
## STDOUT:
f() { e
two; }
f; two
x
1
2
1
2
e # comment
x
set +v
## END

#### the line numbers in a substitution with aliases
cat > script <<'END'
shopt -s expand_aliases
alias e='echo E'
echo $(e $LINENO) `e $LINENO` $(echo $(e $LINENO)) $LINENO
f() {
  :
  echo $(e $LINENO) $LINENO
}
f
{ x=$(e a; nothing1); } 2> err
{ x=$(nothing2; e)
:
cat <(nothing3; e); } 2>> err
while read -r line; do echo "${line#*: }"; done < err
END
"$BASH" script
## STDOUT:
E 3 E 3 E 3 3
E 6 6
E
line 9: nothing1: command not found
line 10: nothing2: command not found
line 12: nothing3: command not found
## END

#### set -v does not write the commands of a substitution again
exec 2>&1
shopt -s expand_aliases
alias e='echo E'
set -v
echo $(e a) `e b`
set +v
## STDOUT:
echo $(e a) `e b`
E a E b
set +v
## END

#### the line numbers in the value of an alias of several lines
cat > script <<'END'
shopt -s expand_aliases
alias s='echo a $LINENO
echo b $LINENO
nothing'
:
{ s; } 2>&1
s 2>&1 \
  c
echo $LINENO
END
"$BASH" script
## STDOUT:
a 6
b 6
script: line 6: nothing: command not found
a 7
b 7
script: line 7: nothing: command not found
9
## END

#### set -v shows the line of an alias once
exec 2>&1
shopt -s expand_aliases
alias s='echo a
echo b'
set -v
s; echo c
echo d
set +v
## STDOUT:
s; echo c
a
b
c
echo d
d
set +v
## END

#### $'...' is read with the locale there is when its line is read
LC_ALL=C.UTF-8
x=é
LC_ALL=C; [[ $'\u00e9' == "$x" ]]; echo "$?"
[[ $'\u00e9' == "$x" ]]; echo "$?"
f() { [[ $'\u00e9' == "$x" ]]; echo "$?"; }
LC_ALL=C.UTF-8
f
g() { [[ $'\u00e9' == "$x" ]]; echo "$?"; }
LC_ALL=C
g
eval "[[ $'\\u00e9' == é ]]"; echo "$?"
## STDOUT:
0
1
1
0
1
## END

#### an error in the subscript of a read-only array ends the line
x=(1 2 3); readonly x
x[-9]=5; echo not reached
echo $?
x[@]=5; echo not reached
echo $?
read 'x[-9]' <<< 5; echo $?
echo "${x[*]}"
## STDOUT:
1
1
1
1 2 3
## END
