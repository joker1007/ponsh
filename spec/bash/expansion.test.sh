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
