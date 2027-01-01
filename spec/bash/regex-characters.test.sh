# What [[ =~ ]] takes for a character: one of UTF-8, or a byte in the locale C.

## dialect: bash

#### a dot, a bracket expression and a count take whole characters
LC_ALL=C.UTF-8
[[ é =~ ^.$ ]]; echo $?
[[ 日本語 =~ ^.{3}$ ]]; echo $?
[[ 日本語 =~ ^.{4}$ ]]; echo $?
[[ aあb =~ a[^b]b ]]; echo $?
[[ あ =~ ^[あい]$ ]]; echo $?
[[ う =~ [あい] ]]; echo $?
[[ ああ =~ ^あ{2}$ ]]; echo $?
[[ '' =~ ^あ?$ ]]; echo $?
## STDOUT:
0
0
1
0
0
1
0
0
## END

#### BASH_REMATCH holds whole characters
LC_ALL=C.UTF-8
show() { printf '<%s>' "${BASH_REMATCH[@]}"; echo; }
[[ éa =~ (.)a ]]; show
[[ xあいう =~ あ?(.)$ ]]; show
[[ xあいうy =~ (い)(.) ]]; show
[[ あいう =~ (x)?(う) ]]; show
[[ あいう =~ (あ|あい)(う|いう) ]]; show
[[ '名前: 山田 太郎' =~ ^([^:]+):\ (.)(.*)$ ]]; show
[[ aあ =~ x*$ ]]; show
## STDOUT:
<éa><é>
<う><う>
<いう><い><う>
<う><><う>
<あいう><あ><いう>
<名前: 山田 太郎><名前><山><田 太郎>
<>
## END

#### classes and words know the letters beyond ASCII
LC_ALL=C.UTF-8
[[ é =~ ^[[:alpha:]]$ ]]; echo $?
[[ É =~ ^[[:upper:]]$ ]]; echo $?
[[ É =~ ^[[:lower:]]$ ]]; echo $?
[[ 。 =~ ^[[:punct:]]$ ]]; echo $?
[[ １ =~ ^[[:digit:]]$ ]]; echo $?
word='^\w+$'; [[ 日本 =~ $word ]]; echo $?
start='\<あ'; [[ 'a あ' =~ $start ]]; echo $?
## STDOUT:
0
0
1
0
1
0
0
## END

#### a back reference takes the same characters again
LC_ALL=C.UTF-8
twice='^(.)\1$'
[[ ああ =~ $twice ]]; echo "$? ${BASH_REMATCH[1]}"
[[ あい =~ $twice ]]; echo $?
## STDOUT:
0 あ
1
## END

#### a regular expression in a variable and a quoted part of one
LC_ALL=C.UTF-8
p='^.い$'
[[ あい =~ $p ]]; echo $?
[[ あい =~ "$p" ]]; echo $?
[[ 'x^.い$' =~ "$p" ]]; echo "$? ${BASH_REMATCH[0]}"
[[ あ.い =~ ^."."い ]]; echo $?
[[ あxい =~ ^."."い ]]; echo $?
[[ い =~ ^["あい"]$ ]]; echo $?
[[ あ =~ ^\あ$ ]]; echo $?
## STDOUT:
0
1
0 ^.い$
0
1
0
0
## END

#### bytes that are no characters match only themselves
LC_ALL=C.UTF-8
x=$'a\xffb'
[[ $x =~ ^a.b$ ]]; echo $?
[[ $x =~ ^a[^x]b$ ]]; echo $?
[[ $x =~ ^(.*)$ ]]; echo $?
[[ $x =~ $'\xff'(b) ]]; echo "$? ${BASH_REMATCH[1]}"
[[ $'あ\xffい' =~ (い) ]]; echo "$? ${BASH_REMATCH[1]}"
[[ abc =~ $'\xff' ]]; echo $?
[[ $'\xe3\x81' =~ ^..$ ]]; echo $?
## STDOUT:
1
1
1
0 b
0 い
1
1
## END

#### a wrong regular expression with characters beyond ASCII gives 2
LC_ALL=C.UTF-8
for x in 'あ(' '[あ' 'あ{2,1}' '[[:あ:]]' '[ん-ぁ]' '[é-a]'; do
  [[ あ =~ $x ]]; echo $?
done
## STDOUT:
2
2
2
2
2
2
## END

#### nocasematch goes for letters beyond ASCII
LC_ALL=C.UTF-8
[[ É =~ é ]]; echo $?
shopt -s nocasematch
[[ É =~ é ]]; echo $?
[[ é =~ ^[É]$ ]]; echo $?
[[ É =~ ^[^é]$ ]]; echo $?
[[ Σς =~ ^σΣ$ ]]; echo $?
[[ xÉa =~ (é)A ]]; echo "${BASH_REMATCH[1]}"
twice='^(.)\1$'; [[ éÉ =~ $twice ]]; echo $?
LC_ALL=C
[[ É =~ é ]]; echo $?
[[ éA =~ éa ]]; echo $?
## STDOUT:
1
0
0
1
0
É
0
1
0
## END

#### the same regular expression matches bytes after a change to the locale C
LC_ALL=C.UTF-8
one='^.$' three='^...$'
try() { [[ あ =~ $one ]]; echo -n "$? "; [[ あ =~ $three ]]; echo $?; }
try
LC_ALL=C; try
LC_ALL=POSIX; try
LC_ALL=C.UTF-8; try
local_c() { local LC_ALL=C; try; }
local_c; try
LC_ALL=C try; try
LC_ALL=C eval try; try
(LC_ALL=C; try); try
## STDOUT:
0 1
1 0
1 0
0 1
1 0
0 1
1 0
0 1
1 0
0 1
1 0
0 1
## END

#### groups and classes are of bytes in the locale C
LC_ALL=C
[[ éa =~ (.)a ]]; printf '%q\n' "${BASH_REMATCH[1]}"
[[ é =~ [[:alpha:]] ]]; echo $?
[[ $'a\xffb' =~ ^a(.)b$ ]]; printf '%q\n' "${BASH_REMATCH[1]}"
[[ é =~ ^[é]{2}$ ]]; echo $?
## STDOUT:
$'\251'
1
$'\377'
0
## END

#### a subshell matches characters whether or not the shell did before
LC_ALL=C.UTF-8
( [[ あ =~ ^.$ ]]; echo $? )
echo "$([[ あ =~ ^.$ ]]; echo $?)"
[[ あ =~ ^.$ ]]; echo $?
( [[ あ =~ ^.$ ]]; echo $? )
echo あ | while read -r x; do [[ $x =~ ^.$ ]]; echo $?; done
{ [[ あ =~ ^.$ ]]; echo $?; } & wait
## STDOUT:
0
0
0
0
0
0
## END
