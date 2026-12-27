## dialect: bash

# Expansions beyond POSIX.

#### substring
s=abcdef
echo "${s:1:3} ${s:4} ${s: -2}"
## stdout: bcd ef ef

#### pattern substitution
s='a-b-c'
echo "${s/-/+} ${s//-/+} ${s/#a/X} ${s/%c/Z}"
## stdout: a+b-c a+b+c X-b-c a-b-Z

#### case modification
s='hello World'
echo "${s^} ${s^^} ${s,,}"
## stdout: Hello World HELLO WORLD hello world

#### indirect expansion
name=target; target=value
echo "${!name}"
## stdout: value

#### ANSI-C quoting
printf '%s' $'a\tb\n' | od -An -c | tr -s ' '
## STDOUT:
 a \t b \n
## END

#### brace expansion
echo {a,b}{1,2} {1..4} {a..c} x{,y}
## stdout: a1 a2 b1 b2 1 2 3 4 a b c x xy

#### brace expansion happens before parameter expansion
v='{a,b}'
echo $v
## stdout: {a,b}

#### here-string
tr a-z A-Z <<< hello
## stdout: HELLO

#### process substitution
diff <(echo a) <(echo a) && echo same
## stdout: same

#### extended globs
shopt -s extglob
touch a.c b.h c.o
echo !(*.o) @(a|b).?
## stdout: a.c b.h a.c b.h

#### globstar matches nested directories
shopt -s globstar
mkdir -p d/e; touch top.x d/mid.x d/e/deep.x
echo **/*.x
## stdout: d/e/deep.x d/mid.x top.x

#### nullglob removes patterns without a match
shopt -s nullglob
set -- *.none
echo $#
## stdout: 0

#### a prompt is expanded by the P transformation
HOME=/home/me; who=me
p='\$HOME|\$who|$who|\D{%%Y lit}|\\|\101\[x\]|\D'; echo "${p@P}"
shape() { [[ ${1@P} =~ ^$2$ ]] && echo "$1 ok" || echo "$1: ${1@P}"; }
shape '\t' '[0-2][0-9]:[0-5][0-9]:[0-6][0-9]'
shape '\T' '[01][0-9]:[0-5][0-9]:[0-6][0-9]'
shape '\A' '[0-2][0-9]:[0-5][0-9]'
shape '\@' '[01][0-9]:[0-5][0-9] [AP]M'
shape '\d' '[A-Z][a-z][a-z] [A-Z][a-z][a-z] [0-3][0-9]'
shape '\D{%Y-%m}' '[0-9]{4}-[01][0-9]'
shape '\D{%H' '[0-2][0-9]'
p='$(echo sub) \w'; cd /; echo "${p@P}"; unset p; echo "[${p@P}]"
## STDOUT:
$HOME|$who|me|%Y lit|\|Ax|\D
\t ok
\T ok
\A ok
\@ ok
\d ok
\D{%Y-%m} ok
\D{%H ok
sub /
[]
## END

#### backslashes and octal escapes of a prompt
x=1
for p in '\\$x' '\\\$x' '\\$' '\"' '\q\z\\\"\x' 'a\' '\303\251' '\0' '\12' '\101\102' '\1010' '"q"'; do
  printf '%s -> ' "$p"; printf '%s' "${p@P}" | od -An -c | tr -s ' '
done
p=$'a\001b\[c\]'; printf '%s' "${p@P}" | od -An -c | tr -s ' '
## STDOUT:
\\$x ->  $ x
\\\$x ->  \ 1
\\$ ->  $
\" ->  "
\q\z\\\"\x ->  \ q \ z \ " \ x
a\ ->  a \
\303\251 ->  303 251
\0 -> \12 ->  \n
\101\102 ->  A B
\1010 ->  A 0
"q" ->  " q "
 a 001 b c
## END
