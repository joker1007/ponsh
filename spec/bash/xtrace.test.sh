# What set -x shows.

#### the assignments in front of a command
exec 2>&1
x='a b'
f() { :; }
set -x
y=1 z="$x" :
y=2 f
y=3 /bin/true
y=4
y+=5 :
## STDOUT:
+ y=1
+ z='a b'
+ :
+ y=2
+ f
+ :
+ y=3
+ /bin/true
+ y=4
+ y=45
+ :
## END

#### an assignment in front of a command that fails is not shown
readonly r=1
x=$( { set -x; r=2 :; } 2>&1 )
case $x in *'+ r='*) echo shown ;; *'+ :') echo command ;; esac
## STDOUT:
command
## END

#### assignments have their values
exec 2>&1
x='a b'
set -x
y=$x z= w=\'
y+="c d"
y=$'a\tb'
a[1+1]=$x
a=(1   "$x"  [5]=$x)
a+=( )
## STDOUT:
+ y='a b'
+ z=
+ w=\'
+ y+='c d'
+ y=$'a\tb'
+ a[1+1]='a b'
+ a=(1 "$x" [5]=$x)
+ a+=()
## END

#### assignments to the builtins that declare variables
exec 2>&1
x='a b'
f() {
  local y=$x z
  declare -a a=(1 "$x" [5]=c) b=$x
  local -A m=([k]="$x")
}
set -x
f
export y=$x z
readonly w=1
declare -a a+=(d)
command export v="$x"
## STDOUT:
+ f
+ local 'y=a b' z
+ a=('1' 'a b' ['5']='c')
+ declare -a a 'b=a b'
+ m=(['k']='a b')
+ local -A m
+ export 'y=a b' z
+ y='a b'
+ readonly w=1
+ w=1
+ a+=('d')
+ declare -a a
+ command export 'v=a b'
+ v='a b'
## END

#### each test of [[ ]] that is made
exec 2>&1
x='a b'
set -x
[[ a ]]
[[ $x == a* && ! -z $x || nope ]]
[[ ! ( a == b ) ]]
[[ ! ! '' ]]
[[ '' -lt 1 ]]
[[ $x < "c d" ]]
## status: 0
## STDOUT:
+ [[ -n a ]]
+ [[ a b == a* ]]
+ [[ ! -z a b ]]
+ [[ a == b ]]
+ [[ -n '' ]]
+ [[ '' -lt 1 ]]
+ [[ a b < c d ]]
## END

#### what is quoted in a pattern has backslashes
exec 2>&1
x='a*'
set -x
[[ a == $x"$x" ]]
[[ a != "." ]]
[[ a = 'b c'[a-c]"[" ]]
[[ a =~ ^"a.b"\.. ]]
[[ a == '' ]]
## status: 1
## STDOUT:
+ [[ a == a*a\* ]]
+ [[ a != \. ]]
+ [[ a = b c[a-c]\[ ]]
+ [[ a =~ ^a\.b\.. ]]
+ [[ a == '' ]]
## END

#### arithmetic commands and the expressions of loops
exec 2>&1
n=2
set -x
((n+1))
(( $n + "1" ))
for ((i=0;   i < $n - 1 ;i++)); do :; done
for (( ; ; )); do break; done
while ((n++ < 3)); do :; done
## STDOUT:
+ (( n+1 ))
+ ((  2 + 1  ))
+ (( i=0 ))
+ (( i < 2 - 1  ))
+ :
+ (( i++ ))
+ (( i < 2 - 1  ))
+ (( 1 ))
+ (( 1 ))
+ break
+ (( n++ < 3 ))
+ :
+ (( n++ < 3 ))
## END

#### the heads of for, case and select
exec 2>&1
x='a b'
set -- 1
set -x
for i in   "$x" b; do :; done
for i; do :; done
case   $x   in c) ;; *) : ;; esac
select i in $nope; do :; done
for i in; do :; done
## STDOUT:
+ for i in "$x" b
+ :
+ for i in "$x" b
+ :
+ for i in "$@"
+ :
+ case $x in
+ :
+ select i in $nope
## END

#### words are quoted only if they have to be
exec 2>&1
LC_ALL=C.UTF-8
set -x
: a#b '#a' a~b '~a' a:~ 'a=~' é ',' '' 'a b' "it's" '{a}' '[' '!' = @ % $'a\001' $'\200é'
## STDOUT:
+ : a#b '#a' a~b '~a' 'a:~' 'a=~' é , '' 'a b' 'it'\''s' '{a}' '[' '!' = @ % $'a\001' $'\200é'
## END

#### PS4 is expanded for each command
exec 2>&1
set -x
PS4='$n$((n+=1))> '
: a
: $n
PS4='$(echo sub; false)\$ '
false
: $?
PS4=
: b
unset PS4
: c
## STDOUT:
+ PS4='$n$((n+=1))> '
1> : a
12> : 1
23> PS4='$(echo sub; false)\$ '
sub$ false
sub$ : 1
sub$ PS4=
: b
unset PS4
: c
## END

#### PS4 starts once more for each level
exec 2>&1
f() { eval ': f'; }
g() { echo "$1"; }
trap ': trap' ERR
set -x
x=$(echo $(echo a))
x=$(f; eval ': b'; g c)
eval 'eval ": d"'
f
( : e )
false
. /dev/stdin <<< ': h'
## STDOUT:
+++ echo a
++ echo a
+ x=a
++ f
++ eval ': f'
+++ : f
++ eval ': b'
+++ : b
++ g c
++ echo c
+ x=c
+ eval 'eval ": d"'
++ eval ': d'
+++ : d
+ f
+ eval ': f'
++ : f
+ : e
+ false
++ : trap
+ . /dev/stdin
++ : h
## END

#### the first character of PS4 may take several bytes, or come of an expansion
exec 2>&1
LC_ALL=C.UTF-8
set -x
PS4='é '
x=$(:)
p='>- '
PS4='$p'
x=$(:)
## STDOUT:
+ PS4='é '
éé :
é x=
é p='>- '
é PS4='$p'
>>- :
>- x=
## END

#### the trap for EXIT is nested only in a subshell
exec 2>&1
set -x
( trap ': a' EXIT )
trap ': b' EXIT
## STDOUT:
+ trap ': a' EXIT
++ : a
+ trap ': b' EXIT
+ : b
## END

#### with the DEBUG trap, which comes first
exec 2>&1
trap ': $BASH_COMMAND' DEBUG
set -x
for i in 1; do :; done
[[ a ]]
## STDOUT:
++ : for i in 1
+ for i in 1
++ : :
+ :
++ : '[[' -n a ']]'
+ [[ -n a ]]
## END

#### the redirections of a compound command are for what it shows
exec 2>&1
set -x
case a in a) : ;; esac 2> /dev/null
[[ a ]] 2> /dev/null
: end
## STDOUT:
+ : end
## END

#### blanks alone are no expression of a loop
for (( ; ; )); do echo in; break; done
for ((i=0;	; )); do echo $((i++)); [ $i = 2 ] && break; done
## STDOUT:
in
0
1
## END

#### expressions of a loop that expand to nothing are not left out
exec 2>&1
x= y='  '
set -x
for ((;$x;)); do echo in; done
for (( $x; $y;)); do echo in; done
for ((;n++<1; $x )); do :; done
## STDOUT:
+ (( 1 ))
+ ((  ))
+ ((  ))
+ ((    ))
+ (( 1 ))
+ (( n++<1 ))
+ :
+ ((   ))
+ (( n++<1 ))
## END

#### characters that do not show are written as octal numbers
export LC_ALL=C.UTF-8
exec 2>&1
set -x
: $'a\302\205b' $'\302\200\302\237\303\251' $'\342\200\250' $'\303\251'
## STDOUT:
+ : $'a\302\205b' $'\302\200\302\237é' $'\342\200\250' é
## END

#### bytes in PS4 that are no text
x=$'\377'
PS4='[$x] '
(set -x; :) 2>&1 | od -An -tx1
## STDOUT:
 5b ff 5d 20 3a 0a
## END

#### quotes in the commands and expansions of PS4
exec 2>&1
n=abc PS4='+$(echo "a  b")"c"${u:-"d  e"}${n/"a"/"  "}> '; set -x
: 1
shopt -u promptvars
: 2
## STDOUT:
+a  b"c"d  e  bc> : 1
+a  b"c"d  e  bc> shopt -u promptvars
+$(echo "a  b")"c"${u:-"d  e"}${n/"a"/"  "}> : 2
## END
