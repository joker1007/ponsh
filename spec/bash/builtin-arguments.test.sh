## dialect: bash

# What builtins do with arguments, options and input that they cannot use.

#### an argument of exit, return or shift that is no number is an error, and the shell goes on
exit abc; echo "exit $?"
exit 99999999999999999999; echo "large $?"
exit '' 2; echo "empty $?"
f() { exit abc; echo "in f $?"; }; f
(exit abc; echo "subshell $?")
set -- a b; shift abc; echo "shift $? $#"
g() { return abc; echo no; }; g; echo "return $?"
trap 'exit abc' EXIT
exit 3
## STDOUT:
exit 2
large 2
empty 2
in f 2
subshell 2
shift 2 2
return 2
## END
## status: 3

#### an argument of exit that is no number ends the shell under errexit
set -e
exit abc
echo no
## stdout:
## status: 2

#### a second argument of exit abandons the line, through eval, source and functions
cat > script <<'END'
exit 1 2 || echo no; echo no
echo "exit $?"
eval 'exit 1 2; echo no
echo no'; echo no
echo "eval $?"
f() { shift 1 2; echo no; }; f || echo no
echo "function $?"
echo 'return 1 2
echo no' > sourced; . ./sourced; echo no
echo "source $?"
for i in 1 2; do continue 1 2; echo no; done; echo no
echo "continue $?"
if command exit 1 2; then echo no; fi; echo no
(exit 1 2
echo no); echo "subshell $?"
set -e; exit 1 2; echo no
echo "errexit $?"
trap 'exit 1 2; echo no' EXIT
exit 3
END
"$BASH" ./script; echo "status $?"
## STDOUT:
exit 2
eval 2
function 2
source 2
continue 2
subshell 2
errexit 2
status 3
## END

#### a second argument of exit ends a shell that was started with -c
(exit 1 2; echo no); echo "subshell $?"
"$BASH" -c 'exit 1 2; echo no
echo no'; echo "exit $?"
"$BASH" -c 'eval "return 1 2"; echo no'; echo "return $?"
"$BASH" -c 'trap "exit 1 2; echo no" EXIT; exit 3'; echo "trap $?"
## STDOUT:
subshell 1
exit 1
return 1
trap 3
## END

#### break looks at its argument only in a loop, and there ends the shell for one that is no number
break abc; echo "outside $?"
(for i in 1 2; do break abc; echo no; done; echo no); echo "break $?"
(for i in 1 2; do continue abc; echo no; done; echo no); echo "continue $?"
## STDOUT:
outside 0
break 2
continue 2
## END

#### a loop count below one leaves all the loops with a failure
f() {
  while :; do
    for i in 1 2; do "$@"; echo no; done
    echo no
  done
  echo "$*: $?"
}
for count in 0 -1 '-- -3'; do
  f break $count; f continue $count
done
for i in 1 2; do eval 'break 0'; echo no; done; echo "eval $?"
for i in 1 2; do break 0 || echo no; done; echo "or $?"
f() { while :; do break 0; done; echo "function $?"; }; f
for i in 1 2; do f; done
while break 0; do echo no; done; echo "condition $?"
trap 'echo ERR' ERR; for i in 1 2; do break 0; done; trap - ERR
(set -e; for i in 1 2; do break 0; done; echo no); echo "errexit $?"
(set -e; for i in 1 2; do break 0 || :; done; echo "guarded $?")
## STDOUT:
break 0: 1
continue 0: 1
break -1: 1
continue -1: 1
break -- -3: 1
continue -- -3: 1
eval 1
or 1
function 1
function 1
function 1
condition 0
errexit 1
guarded 1
## END

#### enable -n turns off the builtins that declare variables too
x='1 2'
enable -n export declare local typeset readonly
f() { local a=1 && echo no; }
for name in export declare local typeset readonly; do
  "$name" a=1 2>/dev/null; echo "$name $?"
done
declare a=$x 2>/dev/null; echo "word $?"
f 2>/dev/null; echo "in f $?"
command export a=1 2>/dev/null; echo "command $?"
builtin export a=1 2>/dev/null; echo "builtin $?"
y=$(export a=1 2>/dev/null; echo "substitution $?"); echo "$y"
y=$(export a=1 2>/dev/null); echo "alone $?"
export a=1 2>/dev/null | cat; echo "pipe ${PIPESTATUS[0]}"
type -t export; echo "type $?"
command -v export; echo "command -v $?"
echo "[$a]"
enable export; export a=1; echo "on $? $a"
## STDOUT:
export 127
declare 127
local 127
typeset 127
readonly 127
word 127
in f 127
command 127
builtin 1
substitution 127
alone 127
pipe 127
type 1
command -v 1
[]
on 0 1
## END

#### enable -n lets a program take the place of a builtin
mkdir bin
for name in export true echo; do
  printf '#!/bin/sh\nprintf "<%%s>" %s "$@"; echo\n' "$name" > "bin/$name"
done
chmod +x bin/*
PATH=$PWD/bin:$PATH
x='1 2'
enable -n export true echo
export a=$x b="$x" c
true 1
echo a
y=$(echo b); printf '%s\n' "$y"
f() { echo c; }; y=$(f); printf '%s\n' "$y"
export d=1 | cat
y=$(export e=$x); printf '%s\n' "$y"
type -t export true echo
enable -n
## STDOUT:
<export><a=1><2><b=1 2><c>
<true><1>
<echo><a>
<echo><b>
<echo><c>
<export><d=1>
<export><e=1><2>
file
file
file
enable -n echo
enable -n export
enable -n true
## END

#### a program that takes the place of a builtin gets arrays as text
mkdir bin
printf '#!/bin/sh\nprintf "<%%s>" "$@"; echo\n' > bin/export
chmod +x bin/export
PATH=$PWD/bin:$PATH
x='p q'
# bash reads an array there only while the builtin is on.
f() {
  export a=(1 2) b c[1]=x d=() e+=(3)
  export a=($x "$x") b=("") c=(1 {2,3})
  export a=([k]=v [2]="$x" [$((1+2))]+=w)
  export a=( # a comment
    1   2
    3
  ) b
  export a=(1 2) | cat
}
enable -n export
f
## STDOUT:
<a=(1 2)><b><c[1]=x><d=()><e+=(3)>
<a=(p><q p q)><b=()><c=(1 2)><c=(1 3)>
<a=([k]=v [2]=p q [3]+=w)>
<a=(1 2 3)><b>
<a=(1 2)>
## END

#### builtin does not run what enable -n turned off
enable -n cd eval
builtin cd / 2>/dev/null; echo $?
builtin eval echo no 2>/dev/null; echo $?
enable cd; builtin cd /; echo "$? $PWD"
compgen -A disabled
compgen -A enabled eval | grep -x eval; echo $?
## STDOUT:
1
1
0 /
eval
1
## END

#### a function named as a builtin that declares gets expanded arguments
export() { printf '<%s>' "$@"; echo; }
x='1 2'
export a=$x b="$x" c=* d+=$x e[1]=$x $x f=(1 2)
enable -n export
export a=$x b="$x"
## STDOUT:
<a=1 2><b=1 2><c=*><d+=1 2><e[1]=1 2><1><2><f>
<a=1><2><b=1 2>
## END

#### cd keeps two slashes at the start of a path
for dir in // /// //usr ///usr //../usr //./usr/ //usr//bin/..; do
  cd "$dir"; echo "$dir: $PWD $(pwd) $(pwd -P)"
done
cd //usr; cd ..; echo "$PWD"
cd //usr; cd bin/..; echo "$PWD"
cd /usr; cd ..; echo "$PWD"
## STDOUT:
//: // // //
///: / / /
//usr: //usr //usr //usr
///usr: /usr /usr /usr
//../usr: //usr //usr //usr
//./usr/: //usr //usr //usr
//usr//bin/..: //usr //usr //usr
//
//usr
/
## END

#### cd -P and pwd -P keep two slashes unless a link was followed
ln -s /usr link
here=$(pwd -P)
cd -P //; echo "$PWD"
cd -P //usr; echo "$PWD"
cd -P ..; echo "$PWD"
cd //usr; cd -P /tmp; echo "$PWD"
cd "/$here/link"; pwd -P
cd -P "/$here/link"; echo "$PWD"
CDPATH=//; cd usr; echo "$PWD"
cd -; echo "$OLDPWD"
## STDOUT:
//
//usr
//
/tmp
/usr
/usr
//usr
//usr
/usr
//usr
## END

#### cd takes its options together, and refuses others
mkdir a; ln -s a l; top=$PWD
cd -Pe l; echo "$? ${PWD##*/}"; cd "$top"
cd -LP l; echo "$? ${PWD##*/}"; cd "$top"
cd -PL l; echo "$? ${PWD##*/}"; cd "$top"
cd -e -- l; echo "$? ${PWD##*/}"; cd "$top"
cd -x 2>/dev/null; echo $?
cd -Px l 2>/dev/null; echo $?
cd a l 2>/dev/null; echo $?
cd - l 2>/dev/null; echo $?
[ "$PWD" = "$top" ]; echo $?
mkdir gone; cd gone; rmdir ../gone
cd -Pe . 2>/dev/null; echo $?
cd -P . 2>/dev/null; echo $?
cd -Pe /; echo "$? $PWD"
## STDOUT:
0 a
0 a
0 l
0 l
2
2
2
2
0
1
0
0 /
## END

#### cdable_vars lets cd and pushd take the name of a variable
mkdir -p a/b both; top=$PWD; both=/
name=a/b list=(a no) up=.. wrong=none
cd name 2>/dev/null; echo "off $?"
shopt -s cdable_vars
cd name; echo "$? ${PWD#"$top"}"
cd up; echo "$? ${PWD#"$top"}"
cd "$top"; cd list; echo "$? ${PWD#"$top"}"
cd "$top"; cd both; echo "$? ${PWD#"$top"}"
cd "$top"; cd wrong 2>/dev/null; echo "$?"
cd unset 2>/dev/null; echo "$?"
cd -- -x 2>/dev/null; echo "$?"
name=/; pushd name; echo "$?"
## STDOUT:
off 1
a/b
0 /a/b
..
0 /a
a
0 /a
0 /both
1
1
1
/
/ ~
0
## END

#### read leaves the variables alone when the input cannot be read
a=old REPLY=kept list=(x y)
read a <&- 2>/dev/null; echo "$? $a"
read <&- 2>/dev/null; echo "$? $REPLY"
read -a list <&- 2>/dev/null; echo "$? ${list[*]}"
read -t 1 a <&- 2>/dev/null; echo "$? $a"
read -n 1 a <&- 2>/dev/null; echo "$? $a"
read -t 0 a <&- 2>/dev/null; echo "$? $a"
read -u 9 a 2>/dev/null; echo "$? $a"
read a < / 2>/dev/null; echo "$? $a"
while read a; do echo no; done <&- 2>/dev/null; echo "$a"
exec 7<&-; read -u 7 a 2>/dev/null; echo "$? $a"
read a < /dev/null; echo "$? [$a]"
## STDOUT:
1 old
1 kept
1 x y
1 old
1 old
1 old
1 old
1 old
old
1 old
1 []
## END

#### mapfile -u refuses a descriptor that is not open
list=(x y)
mapfile -u 9 list 2>/dev/null; echo "$? ${list[*]}"
mapfile -u 9999999999 list 2>/dev/null; echo "$? ${list[*]}"
mapfile -t -u 8 list 8<<< new; echo "$? ${list[*]}"
## STDOUT:
1 x y
1 x y
0 new
## END

#### read and mapfile fail with 1 for a descriptor that is no number
for fd in abc -1 5x '' 9999999999; do
  read -u "$fd" a; echo "read $?"
  mapfile -u "$fd" a; echo "mapfile $?"
done 2>/dev/null
## STDOUT:
read 1
mapfile 1
read 1
mapfile 1
read 1
mapfile 1
read 1
mapfile 1
read 1
mapfile 1
## END

#### closing the descriptor in a variable needs a number in it
for v in '' abc -1 3x - 0x5 999999999999999999999999; do
  echo no {v}>&-; echo "[$v] $?"
done 2>/dev/null
unset v
echo no {v}>&- 2>/dev/null; echo $?
echo no {v}<&- 2>/dev/null; echo $?
{ echo no; } {v}>&- 2>/dev/null; echo $?
/bin/echo no {v}>&- 2>/dev/null; echo $?
exec {v}>&- 2>/dev/null; echo $?
v=99; echo a {v}>&-; echo $?
v=99999999999; echo a {v}>&-; echo $?
list=(1 x); echo no {list[1]}>&- 2>/dev/null; echo $?
exec {v}> out; echo a >&$v; exec {v}>&-; [ -e /dev/fd/$v ]; echo $?; cat out
## STDOUT:
[] 1
[abc] 1
[-1] 1
[3x] 1
[-] 1
[0x5] 1
[999999999999999999999999] 1
1
1
1
1
1
a
0
a
0
1
1
a
## END

#### bind -X lists the keys that run commands
{
bind -X; echo $?
bind -x '"\C-t": echo "hi"'
bind -x '"\ea":ls \n'
bind -X; echo $?
bind '"\C-t": abort'
bind -X
bind -r '\ea'
bind -X; echo $?
} 2>/dev/null
## STDOUT:
0
"\C-t" "echo \"hi\""
"\ea" "ls \\n"
0
"\ea" "ls \\n"
0
## END

#### bind -x takes what bind -X lists
{
bind -x '"\C-t": echo "hi"	a
b \n ^x'
bind -X | tee list
bind -r '\C-t'
bind -X
while IFS= read -r line; do bind -x "$line"; echo $?; done < list
bind -X | cmp - list; echo $?
bind -x '"\ea"   "ls"'; bind -X | tail -n 1
bind -x '"\C-g" ls'; echo $?
} 2>/dev/null
## STDOUT:
"\C-t" "echo \"hi\"\C-ia\C-jb \\n ^x"
0
0
"\ea" "ls"
1
## END

#### time and ! can stand alone
{
time; echo "time $?"
false; time; echo "after false $?"
time -p; echo "time -p $?"
!; echo "! $?"
! !; echo "! ! $?"
time !; echo "time ! $?"
! time; echo "! time $?"
time # a comment
time --
time &
wait $!; echo "background $?"
true && time; echo "&& $?"
if time; then echo then; fi
until !; do echo until; break; done
(time;); { time; }
f() { !; }; f; echo "function $?"
x=$(f); echo "substitution $?"
eval time; echo "eval $?"
set -e; !; echo "errexit"
} 2>/dev/null
time
## STDOUT:
time 0
after false 0
time -p 0
! 1
! ! 0
time ! 1
! time 1
background 0
&& 0
then
until
function 1
substitution 1
eval 0
errexit
## END

#### what time writes when it stands alone
TIMEFORMAT=took
{ time; time !; time & wait; time; } 2>&1
{ time -p; time --; time -p -- true; } 2>&1 | cut -d ' ' -f 1
## STDOUT:
took
took
took
took
real
user
sys
real
user
sys
real
user
sys
## END

#### time and ! need a command before an operator
for script in 'time | a' 'time && a' '! || a' '(time)' 'time;;'; do
  eval "$script" 2>/dev/null; echo $?
done
## STDOUT:
2
2
2
2
2
## END

#### a function shows time and ! that stand alone
f() { time; a; time -p; time -- b; time !; !; time & c; if time; then !; fi; time -- -p d; }
declare -f f
## STDOUT:
f () 
{ 
    time ;
    a;
    time -p ;
    time -p b;
    time ! ;
    ! ;
    time  & c;
    if time ; then
        ! ;
    fi;
    time -p -p d
}
## END

#### help takes patterns and passes over what matches nothing
help -s 'c?' 'pus[h]d' | grep -o '^[a-z]*:'
help -s nosuch cd 2>&1 | grep -o '^[a-z]*:'
help -d nosuch cd >/dev/null 2>&1; echo $?
help -d cd 'zz*' >/dev/null 2>&1; echo $?
help 'zz*' nosuch >/dev/null 2>&1; echo $?
## STDOUT:
cd:
pushd:
cd:
0
0
1
## END

#### kill takes -- after the signal
sleep 5 & kill -s 0 -- $!; echo $?; kill -0 -- $!; echo $?; kill -n 0 -- $!; echo $?; kill -s TERM -- 2>/dev/null; echo $?
kill -s 0 -- -- $! 2>/dev/null; kill -s TERM -- $!; echo $?; wait $! 2>/dev/null; echo $?
## STDOUT:
0
0
0
2
0
143
## END

#### command takes its options in one word and looks for programs with -p
PATH=/nonexistent
command -pv :; command -pv nosuch; echo $?
command -vp ls > /dev/null; echo $?
command -p env | command -p grep ^PATH
ls() { echo function; }; command -p ls -d /
command -p eval 'command -v env'; echo $?
command -x ls 2> /dev/null; echo $?
## STDOUT:
:
1
0
PATH=/nonexistent
/
1
2
## END
