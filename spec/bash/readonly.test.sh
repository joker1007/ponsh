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
