# What the characters are, which the variables of the locale say: every byte is one in the
# locale C, and there is no case and no class above ASCII.

## dialect: bash

#### LC_ALL=C makes the length of a value its number of bytes
LC_ALL=C.UTF-8
x=あいう
echo ${#x}
LC_ALL=C
echo ${#x}
LC_ALL=POSIX
echo ${#x}
LC_ALL=C.UTF-8
echo ${#x}
## STDOUT:
3
9
9
3
## END

#### a local LC_ALL counts until the function returns
LC_ALL=C.UTF-8
bytes() { local LC_ALL=C; echo "${#1}"; inner "$1"; echo "${#1}"; }
inner() { echo "inner ${#1}"; local LC_ALL=C.UTF-8; echo "inner ${#1}"; }
bytes あい
x=あい; echo "${#x}"
unsets() { local LC_ALL=C; unset LC_ALL; echo "${#1}"; LC_ALL=C; }
LANG=C.UTF-8
LC_ALL=
unsets あ
x=あ; echo "${#x}"
fails() { local LC_ALL=C; return 1; }
fails; echo "$? ${#x}"
## STDOUT:
6
inner 6
inner 2
6
2
1
1
1 1
## END

#### LC_ALL comes before LC_CTYPE and that before LANG, and an empty one does not count
x=あ
show() { echo "$1 ${#x}"; }
LC_ALL=C.UTF-8; LC_CTYPE=C; LANG=C; show all
LC_ALL=; show ctype
LC_CTYPE=C.UTF-8; show ctype
LC_CTYPE=; show lang
LANG=C.UTF-8; show lang
LC_CTYPE=C; show ctype
unset LC_CTYPE; show lang
LC_ALL=C; show all
unset LC_ALL; show lang
LC_COLLATE=C; LC_MESSAGES=C; show others
## STDOUT:
all 1
ctype 3
ctype 1
lang 3
lang 1
ctype 3
lang 1
all 3
lang 1
others 1
## END

#### an assignment in front of a command counts for that command
LC_ALL=C.UTF-8
x=あ
f() { echo "${#x}"; }
LC_ALL=C f; f
LC_ALL=C eval 'f; echo "${#x}"'; f
LC_ALL=C true; f
LC_ALL=C /bin/true; f
LC_ALL=C echo "${#x}"
LC_ALL=C read -n 1 y <<< あ; echo "${#y}"; f
LC_ALL=C
LC_ALL=C.UTF-8 f; f
LC_ALL=C.UTF-8 printf '%ls|%5ls\n' あ あ; f
## STDOUT:
3
1
3
3
1
1
1
1
1
1
1
3
あ|    あ
3
## END

#### a subshell has its own locale
LC_ALL=C.UTF-8
x=あ
(LC_ALL=C; echo "${#x}"); echo "${#x}"
echo "$(LC_ALL=C; echo "${#x}") ${#x}"
echo | LC_ALL=C; echo "${#x}"
f() { LC_ALL=C; echo "${#x}"; }
y=$(f); echo "$y ${#x}"
## STDOUT:
3
1
3 1
1
3 1
## END

#### every way to assign the variable changes the locale
LC_ALL=C.UTF-8
x=あ
declare LC_ALL=C; echo "${#x}"
export LC_ALL=C.UTF-8; echo "${#x}"
read LC_ALL <<< C; echo "${#x}"
printf -v LC_ALL C.UTF-8; echo "${#x}"
for LC_ALL in C; do echo "${#x}"; done
declare -n name=LC_ALL
name=C.UTF-8; echo "${#x}"
f() { declare -g LC_ALL=C; }; f; echo "${#x}"
eval 'LC_ALL=C.UTF-8'; echo "${#x}"
LC_ALL=; LANG=C.UTF-8; : "${LC_ALL:=C}"; echo "${#x}"
LC_ALL=(C.UTF-8 C); echo "${#x}"
LC_ALL[0]=C; echo "${#x}"
## STDOUT:
3
1
3
1
3
1
3
1
3
1
3
## END

#### a shell starts with the locale of its environment
x='x=あ; echo "${#x}"'
unset LC_ALL LC_CTYPE LANG
LC_ALL=C "$BASH" -c "$x"
LANG=C "$BASH" -c "$x"
LC_ALL=C.UTF-8 "$BASH" -c "$x"
LANG=C LC_CTYPE=C.UTF-8 "$BASH" -c "$x"
LANG=C.UTF-8 LC_CTYPE=POSIX "$BASH" -c "$x"
LANG=C.UTF-8 LC_CTYPE=C LC_ALL=C.UTF-8 "$BASH" -c "$x"
## STDOUT:
3
3
1
1
3
1
## END

#### substrings are of bytes in the locale C
LC_ALL=C
x=aéb
printf '%q\n' "${x:1:1}" "${x:2}" "${x: -2}" "${x:0:-1}"
LC_ALL=C.UTF-8
printf '%q\n' "${x:1:1}" "${x:2}" "${x: -2}" "${x:0:-1}"
## STDOUT:
$'\303'
$'\251b'
$'\251b'
$'a\303\251'
é
b
éb
aé
## END

#### patterns match bytes in the locale C
LC_ALL=C
x=あ
case $x in ?) echo one;; ???) echo three;; esac
[[ $x == ??? ]] && echo three
case $x in [あ]) echo one;; [あ][あ][あ]) echo three;; esac
echo "${x//?/.} ${x//[!a]/.}"
printf '%q\n' "${x#?}" "${x%?}" "${x/?/.}" "${x/%?/.}" "${x##*[!a]}"
LC_ALL=C.UTF-8
case $x in ?) echo one;; ???) echo three;; esac
echo "${x//?/.} ${x//[!a]/.}"
## STDOUT:
three
three
three
... ...
$'\201\202'
$'\343\201'
$'.\201\202'
$'\343\201.'
''
one
. .
## END

#### a byte within a character is found in the locale C
LC_ALL=C
x=あ
byte=$'\x81'
printf '%q\n' "${x%"$byte"*}" "${x#*$byte}" "${x//$byte/.}" "${x/$byte/.}"
[[ $x == *$byte* ]]; echo "$?"
[[ $x == *$'\x82' ]]; echo "$?"
## STDOUT:
$'\343'
$'\202'
$'\343.\202'
$'\343.\202'
0
0
## END

#### groups match bytes in the locale C
shopt -s extglob
LC_ALL=C
x=あ
echo "${x//@(?)/.} <${x##+(?)}>"
case $x in @(??|?)) echo short;; @(???)) echo three;; esac
## STDOUT:
... <>
three
## END

#### no byte above ASCII is in a class in the locale C
LC_ALL=C
for class in alnum alpha blank cntrl digit graph lower print punct space upper word xdigit; do
  [[ é == *[[:$class:]]* ]] && echo "$class"
done
[[ é == [![:alpha:]][![:alpha:]] ]] && echo none
LC_ALL=C.UTF-8
[[ é == [[:alpha:]] ]] && echo alpha
## STDOUT:
none
alpha
## END

#### pathname expansion matches bytes in the locale C
LC_ALL=C
mkdir locale-names && cd locale-names && touch é ab z
echo ? ; echo ??; echo [[:alpha:]]*
LC_ALL=C.UTF-8
echo ?; echo ??
cd ..; rm -r locale-names
## STDOUT:
z
ab é
ab z
z é
ab
## END

#### only the letters of ASCII have a case in the locale C
LC_ALL=C
x=éab y=ÉAB
echo "${x^^} ${x^} ${x@U} ${y,,} ${y,} ${y@L}"
declare -u upper=éa; declare -l lower=ÉA; echo "$upper $lower"
shopt -s nocasematch
[[ É == é ]]; echo "$?"
[[ éA == éa ]]; echo "$?"
LC_ALL=C.UTF-8
echo "${x^^} ${x^} ${y,,} ${y,}"
upper=é lower=É; echo "$upper $lower"
## STDOUT:
éAB éab éAB Éab ÉAB Éab
éA Éa
1
0
ÉAB Éab éab éAB
É é
## END

#### an attribute for the case keeps the bytes that are not text
LC_ALL=C.UTF-8
declare -u x=$'a\xffb'
declare -p x
## STDOUT:
declare -u x=$'A\377B'
## END

#### read counts bytes in the locale C
LC_ALL=C
read -n 1 x <<< あい; printf '%q\n' "$x"
read -N 4 x <<< あい; printf '%q\n' "$x"
printf %s あ | while read -n 1 x; do printf '%q ' "$x"; done; echo
## STDOUT:
$'\343'
$'\343\201\202\343'
$'\343' $'\201' $'\202' 
## END

#### a Unicode escape stays one in the locale C unless it is ASCII
LC_ALL=C
printf '\u00e9 \u41 \uabcd \U1f600 \U0000ffff \u80\n'
printf '%b\n' '\u00e9'
echo -e '\u00e9 \u41 \U1f600'
x='\u00e9'; echo "${x@E}"
echo $'\u00e9 \u41 \U1f600'
LC_ALL=C.UTF-8
printf '\u00e9 \u41\n'
## STDOUT:
\u00E9 A \uABCD \U0001F600 \uFFFF \u0080
\u00E9
\u00E9 A \U0001F600
\u00E9
\u00E9 A \U0001F600
é A
## END

#### printf counts bytes, and characters with an l
LC_ALL=C.UTF-8
printf '%5s|%-5s|%5b|%5c|\n' あ あ あ a
printf '%.3s|%.4b|%5.3s|\n' あいう 'あ\x41' あいう
printf '%.1ls|%5ls|%-5ls|%5.2ls|%lc|%3lc|\n' あいう あ あ あいう あいう あ
printf '%d %d\n' "'あ" '"é'
LC_ALL=C
printf '%5s|%5ls|\n' あ あ
printf '%.3ls|\n' あいう
printf '%d %d\n' "'あ" '"é'
## STDOUT:
  あ|あ  |  あ|    a|
あ|あA|  あ|
あ|    あ|あ    |   あい|あ|  あ|
12354 233
  あ|  あ|
あ|
227 195
## END

#### what is quoted to be read back is ASCII in the locale C
LC_ALL=C
x=あ
printf '%q %q\n' "$x" "a $x"
echo "${x@Q} ${x@A} ${x@K}"
declare -p x
list=($x 'b c'); declare -p list; echo "${list[@]@Q}"
declare -A map=([$x]=é); declare -p map
set | grep '^x='
y=$'あ\n'; echo "${y@Q}"
alias q=あ; alias q
## STDOUT:
$'\343\201\202' $'a \343\201\202'
$'\343\201\202' x=$'\343\201\202' $'\343\201\202'
declare -- x=$'\343\201\202'
declare -a list=([0]=$'\343\201\202' [1]="b c")
$'\343\201\202' 'b c'
declare -A map=([$'\343\201\202']=$'\303\251' )
x=$'\343\201\202'
$'\343\201\202\n'
alias q='あ'
## END

#### declare -p writes what cannot be shown as octal numbers in UTF-8
LC_ALL=C.UTF-8
for x in $'é\xe3 b' $'é\xc2\x85' $'\xe2\x80\xa8' $'é\n'; do
  declare -p x
done
## STDOUT:
declare -- x=$'é\343 b'
declare -- x=$'é\302\205'
declare -- x=$'\342\200\250'
declare -- x=$'é\n'
## END

#### set -x shows bytes in the locale C
LC_ALL=C
x=éa
PS4='é+ '
{ set -x; : "$x" a; y=$x; eval :; } 2> trace
set +x 2> /dev/null
od -An -c trace | head -1; sed 's/^[^+]*//' trace; rm trace
## STDOUT:
 303 251   +       :       $   '   \   3   0   3   \   2   5   1
+ : $'\303\251a' a
+ y=$'\303\251a'
+ eval :
+ :
## END

#### a byte after a quote is the number that printf reads for it
x=$'\xe3'
for LC_ALL in C.UTF-8 C; do
  printf '%d %.0f %.0f %.0f %.0f\n' "'$x" "'$x" "\"$x" "'あ" "'a"
done
## STDOUT:
227 227 227 12354 97
227 227 227 227 97
## END
