## dialect: bash

# What happens when something would write to a readonly variable. The errors that end the line
# are in line-sensitive.test.sh.

#### read reports it and goes on
readonly x=1
read x <<< a; echo $? $x
read y x <<< 'a b'; echo $? $y
read x y <<< 'c d'; echo $? $y
read -a x <<< 'a b'; echo $? $x
readonly REPLY=r; read <<< q; echo $? $REPLY
declare -n ref=x; read ref <<< a; echo $? $x
## STDOUT:
1 1
1 a
2 a
1 1
2 r
1 1
## END

#### read takes its line all the same, and mapfile does not
readonly x
{ read x; read y; echo $y; } <<< $'a\nb'
{ mapfile x; read y; echo $y; } <<< $'a\nb'
echo $?
mapfile -n 1 x <<< a; echo $?
## STDOUT:
b
a
0
1
## END

#### printf -v
readonly x=1
printf -v x hi; echo $? $x
printf -v 'x[0]' hi; echo $? $x
## STDOUT:
1 1
1 1
## END

#### a function cannot have a local of the name of a readonly global
readonly x=1
f() { local x; echo $? $x; local x=2 y=3; echo $? $x $y; }; f
g() { declare x=2; echo $? $x; typeset -i x; echo $?; local -r x; echo $?; }; g
h() { local x=(1 2); echo $? $x; }; h
( set -e; i() { local x=2; echo no; }; i ); echo $?
## STDOUT:
1 1
1 1 3
1 1
1
1
1 1
1
## END

#### a local of the name of a local readonly variable
f() { local -r x=1; g; local x=3; echo $? $x; }
g() { local x=2; echo $? $x; }
f
## STDOUT:
0 2
1 1
## END

#### declare does not change the attributes that matter for the value
readonly x=1
for option in -i -a -A -l -u +i +a -ri; do declare $option x; echo $?; done
declare -p x
declare x; echo $?
declare -rx x; echo $?; declare -p x
## STDOUT:
1
1
1
1
1
1
1
1
declare -r x="1"
0
0
declare -rx x="1"
## END

#### getopts
readonly x=1
getopts a x -a; echo $? $x $OPTIND
OPTIND=1; getopts a x; echo $? $x
OPTIND=1; readonly OPTARG=z; getopts a: y -a b; echo $? $y $OPTARG $OPTIND
readonly OPTIND=1; getopts b y -b; echo $? $y $OPTIND
## STDOUT:
2 1 2
1 1
0 a z 3
0 b 1
## END

#### a loop over a readonly variable has failed
readonly x=1
for x in 1 2; do echo no; done; echo $? $x
for x in; do echo no; done; echo $?
select x in a b; do echo no; done <<< 1 2> /dev/null; echo $?
( set -e; for x in 1; do :; done; echo no ); echo $?
## STDOUT:
1 1
0
1
1
## END

#### redirections that would keep a descriptor in it
readonly x=1
{ echo no; } {x}> /dev/null; echo $? $x
exec {x}> /dev/null; echo $? $x
## STDOUT:
1 1
1 1
## END

#### wait -p, compgen -V and BASH_REMATCH
readonly x=1
wait -n -p x; echo $? $x
compgen -V x -W 'a b'; echo $? $x
[[ a =~ a ]]; readonly BASH_REMATCH; [[ b =~ b ]]; echo $? $BASH_REMATCH
## STDOUT:
1 1
1 1
0 a
## END

#### wait -n -p unsets the variable if there is nothing to wait for
x=1; wait -n -p x; echo $? "${x-unset}"
## stdout: 127 unset

#### expressions
readonly x=1
((x = 2)); echo $? $x
let x=2; echo $? $x
unset x; echo $? $x
## STDOUT:
1 1
1 1
1 1
## END

#### getopts comes to an end with a readonly OPTIND
readonly OPTIND
while getopts ab o -a -b; do echo $o $OPTIND; done
while getopts abc o -a -bc; do echo $o; done
"$BASH" -c 'readonly OPTIND=2; while getopts a:b o -a -a x -b; do echo $o $OPTARG; done' 2> /dev/null
f() { local -r OPTIND=1; while getopts ab o; do echo $o; done; }
"$BASH" -c "$(declare -f f)"'; f -a; f -b; getopts ab o -b; echo $o' 2> /dev/null
## STDOUT:
a 1
b 1
a x
b
a
b
b
## END

#### a loop over a readonly variable does not run the ERR trap
trap 'echo ERR' ERR
readonly x=1
for x in 1 2; do echo no; done; echo $?
select x in a b; do echo no; done <<< 1 2> /dev/null; echo $?
f() { for x in 1; do echo no; done; }; f; echo $?
## STDOUT:
1
1
ERR
1
## END

#### under set -e, a refused assignment ends the shell where the status is tested too
readonly x=1
t() { ( set -e; eval "f() { $1; }"; f || echo no; echo no ) 2> /dev/null; echo $?; }
t 'read x <<< a'; t 'read -a x <<< a'; t 'printf -v x a'; t 'mapfile x <<< a'
t 'getopts a x -a'; t 'compgen -V x -W a'; t 'for x in 1; do :; done'
t 'select x in a; do :; done <<< 1'; t '{ :; } {x}> /dev/null'; t ': {x}> /dev/null'
t 'builtin read x <<< a'; t 'readonly BASH_REMATCH; [[ a =~ a ]]'
( set -e; while read x; do echo no; done <<< a; echo no ) 2> /dev/null; echo $?
( set -e; if read x <<< a; then :; fi; echo no ) 2> /dev/null; echo $?
( set -e; ! read x <<< a; echo no ) 2> /dev/null; echo $?
( set -e; trap 'echo ERR' ERR; read x <<< a; echo no ) 2> /dev/null; echo $?
## STDOUT:
1
1
1
1
1
1
1
1
1
1
1
1
1
1
1
1
## END

#### so does one in an expression, of export and to an element there cannot be
readonly x=1
t() { ( set -e; eval "f() { $1; }"; f || echo no; echo no ) 2> /dev/null; echo $?; }
t '((x = 2))'; t 'let x=2'; t '[[ x=2 -eq 2 ]]'; t 'for ((x = 0; ; )); do :; done'
t 'y=$((x = 2))'; t 'export x=2'; t 'readonly x=2'; t "declare 'a[-5]=1'"
t 'declare -i i=x=2'; t 'm[]=1'; t 'declare -A m; m[$none]=1'; t "declare 'm[]=1'"
## STDOUT:
1
1
1
1
1
1
1
1
1
1
1
1
## END

#### but not one of declare, local, unset or behind command
readonly x=1
t() { ( set -e; eval "f() { $1; }"; f || echo yes; echo on ) 2> /dev/null; echo $?; }
t 'local x'; t 'local x=2'; t 'declare -g x=2'; t 'unset x'
t 'command read x <<< a'; t 'command export x=2'; t '((1 / 0))'
## STDOUT:
yes
on
0
yes
on
0
yes
on
0
yes
on
0
yes
on
0
yes
on
0
yes
on
0
## END

#### nor one in eval or a file, if the status of that is tested
readonly x=1
echo 'read x <<< a; echo in' > file
( set -e; eval 'read x <<< a; echo in' || echo no; echo on ) 2> /dev/null; echo $?
( set -e; eval '((x = 2)); echo in' || echo no; echo on ) 2> /dev/null; echo $?
( set -e; . ./file || echo no; echo on ) 2> /dev/null; echo $?
( set -e; eval 'read x <<< a || echo no; echo no'; echo no ) 2> /dev/null; echo $?
( set -e; y=$(read x <<< a || echo in) || echo no; echo "$y" ) 2> /dev/null; echo $?
( set -e; trap 'read x <<< a; echo no' USR1; { kill -USR1 $BASHPID; :; } || echo no; echo no ) 2> /dev/null; echo $?
## STDOUT:
in
on
0
in
on
0
in
on
0
1
in
0
1
## END

#### what a trap refuses while an eval runs whose status is tested ends nothing either
readonly x=1
( set -e; eval 'trap "read x <<< a; echo in" USR1; kill -USR1 $BASHPID; echo on' || echo no; echo end ) 2> /dev/null; echo $?
"$BASH" -c 'set -e; eval "trap \"echo \\\${!none}; echo no\" USR1; kill -USR1 \$\$; echo on" || echo no; echo end' 2> /dev/null; echo $?
( set -e; trap 'echo ${!none}; echo no' USR1; { kill -USR1 $BASHPID; :; } || echo no; echo no ) 2> /dev/null; echo $?
## STDOUT:
in
on
end
0
on
end
0
1
## END

#### a loop over a readonly variable with the DEBUG trap
readonly x=1
trap 'echo "D $BASH_COMMAND"' DEBUG
for x in 1 2; do echo no; done 2> /dev/null
echo $?
## STDOUT:
D for x in 1 2
D echo $?
1
## END

#### under set -e, a trap for DEBUG refuses as the command does that it runs for
readonly x=1
( set -e; trap 'read x <<< a; echo no' DEBUG; echo no || echo no ) 2> /dev/null; echo $?
( set -e; eval 'trap "read x <<< a; echo in" DEBUG; echo on' || echo no ) 2> /dev/null; echo $?
## STDOUT:
1
in
on
0
## END

#### under set -e, a refusal ends the shell with the status before it, or with 1
readonly x=1
t() { ( set -e; eval "f() { $1; }"; (exit 7) || f; echo no ) 2> /dev/null; echo "$1: $?"; }
t 'x=2'; t 'read x <<< a'; t '((x = 2))'; t 'export x=2'; t 'printf -v x a'; t 'echo $((x = 2))'; t 'x=2 echo no'; t 'echo ${!none}'
t 'x=$(exit 5)'; t 'y=$(exit 6) x=2'; t ':; x=2'; t '(x=2)'; t 'eval "x=2"'
## STDOUT:
x=2: 7
read x <<< a: 7
((x = 2)): 7
export x=2: 7
printf -v x a: 7
echo $((x = 2)): 7
x=2 echo no: 7
echo ${!none}: 7
x=$(exit 5): 5
y=$(exit 6) x=2: 6
:; x=2: 1
(x=2): 7
eval "x=2": 7
## END

#### so does one in a trap for EXIT
readonly x=1
t() { "$BASH" -c "readonly x=1; set -e; trap '$1; echo no' EXIT; $2" 2> /dev/null; echo "$1, $2: $?"; }
for refused in 'x=2' 'read x <<< a' '((x = 1))' 'export x=1' 'echo ${!none}' 'x=2 echo no'; do
  t "$refused" 'echo hi'; t "$refused" 'exit 3'
done
t 'false || x=2' 'echo hi'; t '(exit 4) || :; x=2' 'exit 3'; t '(exit 4) || x=2' 'exit 3'
( set -e; trap 'echo ${!none}' EXIT; echo hi ) 2> /dev/null; echo "out $?"
( set -e; trap 'x=2' EXIT; exit 6 ) 2> /dev/null; echo "out $?"
( trap 'x=2' EXIT; echo hi ) 2> /dev/null; echo "out $?"
## STDOUT:
hi
x=2, echo hi: 1
x=2, exit 3: 3
hi
read x <<< a, echo hi: 1
read x <<< a, exit 3: 3
hi
((x = 1)), echo hi: 1
((x = 1)), exit 3: 3
hi
export x=1, echo hi: 1
export x=1, exit 3: 3
hi
echo ${!none}, echo hi: 1
echo ${!none}, exit 3: 3
hi
x=2 echo no, echo hi: 1
x=2 echo no, exit 3: 3
hi
false || x=2, echo hi: 1
(exit 4) || :; x=2, exit 3: 1
(exit 4) || x=2, exit 3: 4
hi
out 1
out 6
hi
out 0
## END

#### and one in a trap for ERR, where the status is the one that the trap is for
readonly x=1
f() { return 7; }
for refused in 'x=2' 'read x <<< a' '((x = 2))' 'echo ${!none}'; do
  ( set -e; trap "$refused; echo no" ERR; f; echo no ) 2> /dev/null; echo $?
  ( set -e; trap 'echo "E $?"' EXIT; trap "$refused" ERR; f; echo no ) 2> /dev/null; echo $?
done
## STDOUT:
7
E 7
7
7
E 7
7
7
E 7
7
7
E 7
7
## END

#### an eval whose status is tested runs a command without the assignment that is refused
readonly x=a
f() { echo "f $?"; }
for script in 'x=1 echo cmd' 'x=1 /bin/echo cmd' '(exit 3) || x=1 f' 'y=5 x=1 env | grep ^y=' 'x=1 export y=2' '(x=1 echo sub)' 'x=1 eval "echo in \$x"'; do
  ( set -e; eval "$script; echo in" || echo or; echo on ) 2> /dev/null; echo $?
  ( set -e; eval "$script; echo no"; echo no ) 2> /dev/null; echo $?
done
## STDOUT:
cmd
in
on
0
1
cmd
in
on
0
1
f 3
in
on
0
3
y=5
in
on
0
1
in
on
0
1
sub
in
on
0
1
in a
in
on
0
1
## END

#### with an attribute for its value, readonly and export are refused as other commands
readonly x=a
for script in 'readonly -a x=1' 'readonly -A x=1' 'export -a x=1' 'readonly -a "x=(1)"' 'readonly -a x+=1' 'declare -i x=1'; do
  ( set -e; eval "f() { $script; }"; f || echo or; echo on ) 2> /dev/null; echo $?
done
( set -e; readonly x=1 || echo no; echo no ) 2> /dev/null; echo $?
## STDOUT:
or
on
0
or
on
0
or
on
0
or
on
0
or
on
0
or
on
0
1
## END

#### a subshell that ends in an eval whose status is tested refuses nothing in its trap either
readonly x=1
for script in 'exit 3' 'x=2' 'echo ${!none}' 'eval "exit 3"'; do
  ( set -e; trap '((x = 2)); echo in' EXIT; eval "$script" ) 2> /dev/null || echo $?
  ( set -e; trap '((x = 2)); echo no' EXIT; eval "$script" ) 2> /dev/null; echo $?
done
"$BASH" -c 'readonly x=1; set -e; trap "((x = 2)); echo no" EXIT; eval "exit 3" || :' 2> /dev/null; echo $?
( set -e; f() { eval 'return 3' || :; }; f || read x <<< a; echo no ) 2> /dev/null; echo $?
## STDOUT:
in
3
3
in
1
1
in
1
1
in
3
3
3
3
## END

#### the subscript of a read-only array is evaluated before the assignment is refused
a=(1 2); readonly a; i=0
eval 'a[i++]=5' 2> /dev/null; echo $i
{ ((a[i++] = i)); echo $i; read 'a[i++]' <<< 5; echo $i; printf -v 'a[i++]' 5; echo $i; } 2> /dev/null
declare 'a[i++]=5' 2> /dev/null; echo $i; unset 'a[i++]' 2> /dev/null; echo $i
{ declare -n r='a[i++]'; ((r = 5)); echo "$i ${a[*]}"; } 2> /dev/null
## STDOUT:
1
2
3
4
4
4
5 1 2
## END

#### an error in the subscript of a read-only array
x=(1 2 3); readonly x
for e in -9 @ '*'; do
  eval "x[$e]=5" 2> /dev/null; echo $?
  read "x[$e]" 2> /dev/null <<< 5; echo $?
  printf -v "x[$e]" 5 2> /dev/null; echo $?
done
for e in 1/0 -9 @; do
  (eval "x[$e]=5"; exit 9) 2> /dev/null; echo $?
done
(read 'x[1/0]' <<< 5; echo not reached) 2> /dev/null; echo $?
(printf -v 'x[1/0]' 5; echo not reached) 2> /dev/null; echo $?
declare 'x[1/0]=5' 2> /dev/null; echo "$? ${x[*]}"
## STDOUT:
1
1
1
1
1
1
1
1
1
1
1
1
1
1
1 1 2 3
## END
