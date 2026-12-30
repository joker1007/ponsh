# A regular expression that is wrong: [[ ]] gives 2, where 1 stands for "does not match".

## dialect: bash

#### a wrong regular expression gives 2
[[ a =~ ? ]]; echo $?
[[ a =~ * ]]; echo $?
for x in '(' '[' '+' '*a' 'a{2,1}' 'a{1' '\' '[b-a]' '[[:foo:]]'; do
  [[ a =~ $x ]]; echo $?
done
## STDOUT:
2
2
2
2
2
2
2
2
2
2
2
## END

#### a regular expression that is only unusual is none that is wrong
for x in 'a**' '()' 'a|' ')' ''; do [[ a =~ $x ]]; echo $?; done
x='['; [[ a =~ "$x" ]]; echo $?
## STDOUT:
0
0
0
1
0
1
## END

#### with && and || the part that decides gives the status
x='('
[[ a =~ $x && a == a ]]; echo $?
[[ a == a && a =~ $x ]]; echo $?
[[ a == b && a =~ $x ]]; echo $?
[[ a =~ $x || a == a ]]; echo $?
[[ a =~ $x || a == b ]]; echo $?
[[ a == b || a =~ $x ]]; echo $?
[[ a =~ $x || a =~ $x ]]; echo $?
[[ (a =~ $x) ]]; echo $?
## STDOUT:
2
2
1
0
1
2
2
2
## END

#### ! takes a wrong regular expression for one that does not match
x='('
[[ ! a =~ $x ]]; echo $?
[[ ! (a =~ $x) ]]; echo $?
[[ ! (a =~ $x || a == b) ]]; echo $?
[[ ! (! a =~ $x) ]]; echo $?
[[ ! (! (a =~ $x)) ]]; echo $?
## STDOUT:
0
0
0
1
1
## END

#### two ! in a row stand for none
x='('
[[ ! ! a =~ $x ]]; echo $?
[[ ! ! (a =~ $x) ]]; echo $?
[[ (! ! a =~ $x) ]]; echo $?
[[ ! ! ! a =~ $x ]]; echo $?
[[ ! ! a == a ]]; echo $?
[[ ! ! ! a == a ]]; echo $?
## STDOUT:
2
2
2
0
0
1
## END

#### the status in if, while, a function and a pipeline
x='('
if [[ a =~ $x ]]; then echo yes; else echo "no $?"; fi
while [[ a =~ $x ]]; do echo yes; break; done; echo $?
[[ a =~ $x ]] && echo yes; echo $?
! [[ a =~ $x ]]; echo $?
f() { [[ a =~ $x ]]; }; f; echo $?
([[ a =~ $x ]]); echo $?
[[ a =~ $x ]] | :; echo "${PIPESTATUS[@]}"
echo "$([[ a =~ $x ]]; echo $?)"
## STDOUT:
no 2
0
2
0
2
2
2 0
2
## END

#### set -e ends the script with 2
set -e
x='('
if [[ a =~ $x ]]; then :; fi
[[ a =~ $x ]] || echo "$?"
[[ a =~ $x ]]
echo not here
## STDOUT:
2
## END
## status: 2

#### the ERR trap sees 2
trap 'echo "E $?"' ERR
x='('
[[ a =~ $x ]]
[[ ! a =~ $x ]]
[[ a =~ $x || b == a ]]
## STDOUT:
E 2
E 1
## END
## status: 1

#### a wrong regular expression leaves BASH_REMATCH alone
[[ abc =~ b ]]
x='('
[[ a =~ $x ]]
echo "$? ${BASH_REMATCH[@]}"
## STDOUT:
2 b
## END
