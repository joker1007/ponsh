# Parameter expansion (POSIX 2.6.2).

#### default value for unset and empty
unset u; e=
echo "${u-a} ${u:-b} [${e-c}] ${e:-d}"
## stdout: a b [] d

#### assign default
unset u
echo "${u:=x}"; echo "$u"
## STDOUT:
x
x
## END

#### alternative value
unset u; s=set
echo "[${u+alt}] [${s+alt}] [${s:+alt}]"
## stdout: [] [alt] [alt]

#### error when unset
unset u
(echo "${u?gone}") 2>/dev/null
echo "status=$?"
## stdout: status=1

#### string length
s=hello; e=
echo "${#s} ${#e}"
## stdout: 5 0

#### remove smallest and largest prefix
p=/usr/local/bin/tool
echo "${p#*/} ${p##*/}"
## stdout: usr/local/bin/tool tool

#### remove smallest and largest suffix
f=archive.tar.gz
echo "${f%.*} ${f%%.*}"
## stdout: archive.tar archive

#### pattern in a variable is matched as a pattern unless quoted
v='a*b'; star='*'
echo "${v#a$star} ${v#a"$star"}"
## stdout: *b b

#### positional parameters and their count
set -- a b c
echo "$# $1 $3 ${2}"
shift
echo "$# $1"
## STDOUT:
3 a c b
2 b
## END

#### quoted at-sign keeps each argument
set -- 'a b' c
for x in "$@"; do echo "<$x>"; done
## STDOUT:
<a b>
<c>
## END

#### quoted star joins with the first IFS character
set -- a b c
IFS=,
echo "$*"
## stdout: a,b,c

#### exit status and shell pid parameters
false
echo "$?"
test "$$" -gt 0 && echo pid-ok
## STDOUT:
1
pid-ok
## END
