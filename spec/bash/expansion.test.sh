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

#### an octal escape of a prompt has three digits, or ends it
LC_ALL=C.UTF-8
for p in '\1-\12-\101' '\18' '\08x' '\19' '\400x' '\777' '\401' '\0123' '\1\101' '\12\' '\1' '\00' '\3\251' '\303\251'; do
  printf '%s -> ' "$p"; printf '%s' "${p@P}" | od -An -tx1
done
p='$(echo ab | sed -e "s/\(.\)\(.\)/[\2\1]/")'; echo "${p@P}"
## STDOUT:
\1-\12-\101 ->  5c 31 2d 5c 31 32 2d 41
\18 ->  5c 31 38
\08x ->  5c 30 38 78
\19 ->  5c 31 39
\400x ->  78
\777 ->  ff
\401 ->  01
\0123 ->  0a 33
\1\101 ->  5c 31 41
\12\ ->  5c 31 32 5c
\1 ->  01
\00 -> \3\251 ->  5c 33 a9
\303\251 ->  c3 a9
[ba]
## END

#### the name of a variable goes on into what braces make of the word
x1=a; x2=b; x=q
echo $x{1,2} $x{1..2} $x{1,2}$x
xac=Z; xbc=Y
echo $x{a,b}c $x{,1} {a,$x}1
for i in $x{1,2}; do echo "$i"; done
list=($x{1,2}); echo "${#list[@]}"
## STDOUT:
a b a b aq bq
Z Y q a a1 a
a
b
2
## END

#### what cannot be part of a name does not go on into braces
x1=a; x=q; set -- p
echo ${x}{1,2} "$x"{1,2} $x"y"{1,2} $x{"1",-} $1{1,2} $x{1}
## stdout: q1 q2 q1 q2 qy1 qy2 q1 q- p1 p2 q{1}

#### braces around parts of names are left alone where they do not expand
x1=a; x=q
y=$x{1,2}; echo "$y" "$x{1,2}"
[[ $x{1,2} == 'q{1,2}' ]] && echo same
## STDOUT:
q{1,2} q{1,2}
same
## END

#### a name that braces complete is unset like any other
( set -u; x=q; echo $x{1,2}; echo no ) 2> err
grep -c 'x1: unbound variable' err
## stdout: 1

#### a negative offset into the positional parameters counts $0
show() { for word; do [ "$word" = "$0" ] && word=zero; printf '[%s]' "$word"; done; echo; }
set --
show "${@: -1}" "${*: -1}"
show ${@: -2}
set -- a b
show "${@: -1}"; show "${@: -2}"; show "${@: -3}"; show ${*: -3}; show "${@: -4}"
show "${@:0}"; show "${@: -3:2}"
## STDOUT:
[zero][zero]

[b]
[a][b]
[zero][a][b]
[zero][a][b]

[zero][a][b]
[zero][a]
## END

#### a pattern that starts with a star replaces an empty value
x=
echo "[${x/*/-}][${x//*/-}][${x/#*/-}][${x/%*/-}]"
echo "[${x//**/-}][${x//*/<&>}][${x//*}]"
echo "[${x//?/-}][${x//a/-}][${x//*a/-}][${x//"*"/-}][${x//\*/-}]"
echo "[${x///-}][${x/#/-}][${x/%/-}]"
set -- '' a ''; echo "${@//*/-}"
list=('' b); echo "${list[@]/*/-}"
shopt -s extglob
echo "[${x//*(a)/-}][${x//+(a)/-}]"
## STDOUT:
[-][-][-][-]
[-][<>][]
[][][][][]
[][-][-]
- - -
- -
[-][]
## END

#### replacing in a variable that is not set gives nothing
unset x; list=(a)
echo "[${x//*/-}][${x/#/-}][${x/%/-}][${1/#/-}][${list[5]/#/-}]"
## stdout: [][][][][]

#### set +B turns brace expansion off
echo {a,b}; set +B; echo {a,b} {1..3} x{1,2}
f() { set -B; echo {a,b}; set +B; echo {a,b}; }; f
set -o braceexpand; echo {a,b}; set +o braceexpand; echo {a,b}
x=q; echo $x{1,2}
list=({a,b}); echo "${#list[@]}"
for i in {a,b}; do echo "$i"; done
echo $(set -B; echo {a,b}) {a,b}
eval 'set -B; echo {a,b}'
## STDOUT:
a b
{a,b} {1..3} x{1,2}
a b
{a,b}
a b
{a,b}
q{1,2}
1
{a,b}
a b {a,b}
a b
## END

#### the state of brace expansion shows, and local - puts it back
show() { case $- in *B*) printf 'B ';; *) printf -- '- ';; esac; [[ -o braceexpand ]] && printf on || printf off; echo " $SHELLOPTS" | grep -c braceexpand; }
show; set +B; show; set +o | grep braceexpand; set -B
f() { local -; set +B; echo {a,b}; }
f; echo {a,b}
## STDOUT:
B on1
- off0
set +o braceexpand
{a,b}
a b
## END

#### the shell starts without brace expansion if asked
/proc/$$/exe +B -c 'echo {a,b}'; /proc/$$/exe +o braceexpand -c 'echo {a,b}'
## STDOUT:
{a,b}
{a,b}
## END

#### an indirect expansion of a variable that is not there is an error
( echo "${!nope}"; echo no ) 2> err; echo $?
( echo ${!nope:-d}; echo no ) 2>> err; echo $?
( y=${!nope}; echo no ) 2>> err; echo $?
( echo ${!nope[0]}; echo no ) 2>> err; echo $?
( set -u; echo ${!nope}; echo no ) 2>> err; echo $?
sed 's/^.*nope/nope/' err
## STDOUT:
1
1
1
1
1
nope: invalid indirect expansion
nope: invalid indirect expansion
nope: invalid indirect expansion
nope[0]: invalid indirect expansion
nope: invalid indirect expansion
## END

#### an indirect expansion of a variable without a value is empty
declare x; declare -i i; empty=(); list=(a); declare -A map
f() { local l; echo "[${!l}]"; }; f
echo "[${!x}][${!i}][${!empty}][${!list[4]}][${!map}][${!1}][${!x:-d}]"
## STDOUT:
[]
[][][][][][][d]
## END

#### ~ swaps the case of characters
x=aBc
echo "${x~}" "${x~~}" ${x~~}
echo "${x~[a]}" "${x~~b}" "${x~~[ab]}" "${x~~[B]}" "${x~*}" "${x~B}"
p='[aB]'; echo "${x~~$p}" "${x~~"$p"}"
list=(ab Cd); echo "${list[@]~}" "${list[*]~~}" "${list[1]~~}"
set -- xY Zw; echo "${@~}" "${1~~}"
n=x; echo "[${!n~~}][${none~~}]"
## STDOUT:
ABc AbC AbC
ABc aBc ABc abc ABc aBc
Abc aBc
Ab cd AB cD cD
XY zw Xy
[AbC][]
## END

#### ~ swaps the case of characters of several bytes
LC_ALL=C.UTF-8
x='éÀß'; echo "${x~}" "${x~~}"
x='ŉıİſ'; echo "${x~~}"
## STDOUT:
ÉÀß Éàß
ŉIiS
## END

#### quotes quote in the replacement of a pattern, also in double quotes
x=abc; y='&'; z='\&'; w='\\&'; v='\n'
echo "${x/b/'q'}" "${x/b/'a"b'}" "${x/b/'}'}" "${x/b/"}"}" "${x/b/'$x'}" "${x/b/$'<\x41>'}"
echo "${x/b/<&>}" "${x/b/'&'}" "${x/b/"&"}" "${x/b/\&}" "${x/b/\\&}" "${x/b/$'<'&$'>'}"
echo "${x/b/$y}" "${x/b/$z}" "${x/b/$w}" "${x/b/$v}" "${x/b/"$y"}" "${x/b/"$z"}"
echo ${x/b/$y} ${x/b/$z} ${x/b/$w} ${x/b/$v} ${x/b/"$y"} ${x/b/"$z"}
echo "${x/b/\n}" "${x/b/\\}" "${x/b/\"}" "${x/b/ a  b }" "${x/b/$(echo 'a  b')}"
echo "${x/b/${none:-'q'}}" "${x:+${x/b/'}'}}"
cat <<END
${x/b/'q'} ${x/b/$'\x41'} ${x/b/"&"}
END
q="a'b"; echo "${q//\'/\'\\\'\'}" "${q//\'/'"'}" "${q//"'"/"'\''"}"
## STDOUT:
aqc aa"bc a}c a}c a$xc a<A>c
a<b>c a&c a&c a&c a\bc a<b>c
abc a&c a\bc a\nc a&c a\&c
abc a&c a\bc a\nc a&c a\&c
anc a\c a"c a a  b c aa  bc
aqc a}c
aqc aAc a&c
a'\''b a"b a'\''b
## END

#### quotes in a pattern can hold a brace, also in double quotes
x='}a}'; list=('}b')
echo "${x#'}'}" "${x%'}'}" "${x/'}'/<}" "${list[0]#'}'}" "${list[@]/'}'/'}}'}"
## STDOUT:
a} }a <a} b }}b
## END

#### dollar quotes in the word of a test inside double quotes
x=1; unset y
echo "${x:+$'a\tb'}" "${y:-$'a\tb'}" "${y-$'<\x41>'}" "${x:+$"a b"}"
echo "${y:=$'a\tb'}" "$y"; unset y
( : "${y:?$'a\tb'}" ) 2>&1 | sed 's/.*y: //'
echo "${x:+<$'a'"$'b'"$'c'>}" "${x:+${x:+$'a\tb'}}"
echo pre"${x:+$'a
b'}"post
## STDOUT:
a	b a	b <A> a b
a	b a	b
a	b
<a$'b'c> a	b
prea
bpost
## END

#### dollar quotes stand for themselves elsewhere inside double quotes
x=1
echo "$'a\tb'" "${x:+\$'b'}" "${x:+a$ }" "${x:+'$'}" "${x:+'$'a'$'}"
echo "${x:+'q' $'\x41'}" "${x:+\' $'\x41'}" "${x:+'${x:+$'\x41'}'}"
cat <<END
${x:+$'\x41'} ${y:-$'\x41'} $'\x41'
END
## STDOUT:
$'a\tb' $'b' a$  '$' '$'a'$'
'q' A \' A '$'\x41''
$'\x41' $'\x41' $'\x41'
## END

#### a failed indirect expansion ends the shell under set -e
trap 'echo "trap $?"' EXIT
set -e
echo ${!nope} || echo or
echo no
## status: 1
## stdout: trap 1

#### a name that is none ends the shell under set -e too
x=1a; set -e
if echo ${!x}; then :; fi
echo no
## status: 1
## stdout:

#### under set -e, a tested eval gives up only the line of a failed indirect expansion
set -e
eval 'echo ${!nope}' || echo no
eval 'echo ${!nope} || echo inner' || echo no
eval 'x=1a; echo ${!x}' || echo no
command eval 'echo ${!nope}' || echo no
if eval 'echo ${!nope}'; then echo yes; else echo no; fi
! eval 'echo ${!nope}'
while eval 'echo ${!nope}'; do echo body; done
eval 'echo ${!nope}' && echo and
eval 'echo a
echo ${!nope}; echo same line
echo b' || echo no
eval "eval 'echo \${!nope}'; echo c" || echo no
printf '%s\n' 'echo ${!nope}' 'echo second' > lines
. ./lines || echo no
f() { eval 'echo ${!nope}' || echo no; eval 'echo ${!nope}'; echo in; }
f || echo no
g() { echo ${!nope}; echo not here; }
eval g || echo no
echo next
## STDOUT:
no
no
no
no
no
a
b
c
second
no
in
no
next
## END

#### under set -e, an eval that is not tested ends the shell with the indirect expansion
set -e
printf '%s\n' 'set -e' "eval 'echo \${!nope} || echo inner'" 'echo no' > one
printf '%s\n' 'set -e' "eval 'echo ok' || :" 'echo ${!nope} || echo no' 'echo no' > two
printf '%s\n' 'echo ${!nope}' 'echo no' > three
( . ./one ) || echo one
( . ./two ) || echo two
. ./three
echo no
## status: 1
## STDOUT:
one
ok
two
## END

#### a here-document that cannot be expanded does not keep the script from running
y=foo; unset e
{
cat <<END; echo "status $?"
${y/foo/it's}
END
cat <<END; echo "status $?"
${y#*'} z
END
cat <<END; echo "status $?"
${e:-${y%'}}
END
cat <<END; echo "status $?"
"${y//'}"
END
cat <<END; echo "status $?"
$(echo "${y%'}")
END
f() {
  cat <<END
${y%'}
END
  echo "in f $?"
}
f
if false; then
  cat <<END
${y%'}
END
fi
} 2> /dev/null
cat <<END
${y#*'} and ${y%'} ${y/f/'g'}
END
echo last
## STDOUT:
status 1
status 1
status 1
status 1
status 1
in f 1
foo goo
last
## END

#### double quotes in an expansion of a here-document leave dollar quotes alone
x=1; unset e
cat <<END
${e:-"${e:-$'b'}"} ${x:+"${x:+$'b'}"}
$(echo "${e:-$'\x41'}")
END
echo "${e:-"${e:-$'\x41'}"}"
## STDOUT:
$'b' $'b'
A
A
## END

#### a name that braces complete is that of the subshell in a substitution
here=$BASHPID
v=$(echo $BASH{PID,x}); [ "${v%% *}" = "$here" ] && echo same || echo other
v=$(echo {$BASH,x}PID); [ "${v%% *}" = "$here" ] && echo same || echo other
v=$(printf '%s ' $BASH{PID,x}); [ "${v%% *}" = "$here" ] && echo same || echo other
echo $(echo $BASH_SUB{SHELL,x})
f() { echo $BASH{PID,x}; }
v=$(f); [ "${v%% *}" = "$here" ] && echo same || echo other
## STDOUT:
other
other
other
1
other
## END

#### quoted characters between brackets stand for themselves
case b in ['a-c'] | ["!"a] | ["^"a] | [a'-'c]) echo no;; [a-c]) echo yes;; esac
case - in ['a-c']) echo yes;; esac
case ! in ["!"a]) echo yes;; esac
x='a-c'; case b in ["$x"]) echo no;; [$x]) echo yes;; esac
[[ b == ['a-c'] ]]; echo $?
x=abc-; echo "${x//['a-c']/_}" "${x//[a-c]/_}" "${x#["!"b]}"
## STDOUT:
yes
yes
yes
yes
1
_b__ ___- abc-
## END

#### a here-document does not end in a line that continues another
cat <<E
a\
E
b\\
E
cat <<-E
	def \
	ghi
	jkl\
	E
	E
cat <<E
x
\
E
echo out
cat <<'E'
a\
E
f() { cat <<E
y
\
E
}
eval "$(declare -f f)"; f
## STDOUT:
aE
b\
def 	ghi
jkl	E
x
out
a\
y
## END

#### a slash behind // is the start of the pattern
x=a//b p=/ q='a b'
echo "${x////_}" ${x////_} "${x///_}" "${x/////_}" "${x///b/_}" "${x////b/_}"
echo "${x///}" "${x////}" "${x///$p}" "${x//$p/_}" "${x/$p/_}" "${q///_}"
echo "${x//\//_}" "${x/\//_}" "${x//"/"/_}" "${x/"/"/_}" "${x//}" "${x/}"
echo "${x/#//_}" "${x/%//_}" "${x/a//_}" "${x//a//_}" "${x////&&}"
echo "${x//\
//_}"
a=(/a/ b//b c); echo "${a[@]////_}" "${a[*]////}" "${a[@]/#//_}"
declare -A h=([k]=//v); echo "${h[k]////_}"
set -- /usr/lib b; echo "${@////.}" "${1////-}"
f() { echo "${x////_}" "${x/#//_}"; }; eval "$(declare -f f)"; f
cat <<E
${x////_}
E
## STDOUT:
a__b a__b a//b a/_/_b a/_ ab/_b/_b
ab ab ab a__b a_/b a b
a__b a_/b a__b a_/b a//b a//b
/_a//b a//b/_ /_//b /_//b a////b
a__b
_a_ b__b c a bb c /_/a/ /_b//b /_c
__v
.usr.lib b -usr-lib
a__b /_a//b
a__b
## END

#### a tilde at the start of a pattern or a replacement
HOME=/h z='~/a' y=/h/a u='a~b~'
echo "${z/#~/$HOME}" ${z/#~/$HOME} "${y/#~/X}" ${y/#~/X} "${z/#~}" "${u/%~/X}" "${z/#~\//X}"
echo "${z/~/X}" "${z//~/X}" "${y/~/X}" ${y//~/X} "${y/"~"/X}" "${z/#"~"/X}" "${z/#\~/X}"
echo "${y#~}" ${y##~/} "${z#~}" "${z#\~}" "${u%~}" "${u%"~"}"
echo "${y/a/~}" ${y/a/~/b} "${y/#$HOME/~}" "${y/#$HOME/\~}" "${y/a/x~}"
echo "${y/#${n:-~}/X}" "${z/#${n:-~}/X}" "${z/#"${n:-~}"/X}" "${z/#~$n/X}"
v=${z/#~/X} w=${y/#~/X}; echo "$v" "$w"
a=(/h/b '~/c'); echo "${a[@]/#~/X}" ${a[@]#~}
[[ ${y/#~/X} == "$y" ]]; echo $?
HOME=; echo ${z/#~/X}
## STDOUT:
/h/a /h/a /h/a /h/a /a a~bX Xa
~/a ~/a X/a X/a /h/a X/a X/a
/a a ~/a /a a~b~ a~b
/h//h /h//h/b /h/a ~/a /h/x~
X/a ~/a X/a X/a
X/a /h/a
/h/b X/c /b ~/c
0
X/a
## END

#### a tilde prefix ends at a colon
HOME=/h PWD=/p y=/h/a w=/h:b
echo "${w#~:}" "${w/~:b/X}" "${w/#~:/X}" "${y/a/~:b}" "${y/a/~+:b}" ${y/a/b:~}
case $w in ~:b) echo prefix;; esac
case a:/h in a:~) echo no;; a:"~") echo no;; *) echo behind a colon;; esac
[[ $w == ~:b ]]; echo $?
echo ~:b ~:~ ~/c:~ a:~ '~':b ~"":b ${n:-~:b} "${n:-~:b}"
echo ~:"b" ~:b\c ~:b/"c" ~:/\c "${y/a/~:"b"}"; [[ /h:b == ~:"b" ]]; echo $?
v=~:~; echo "$v"; v=~:"b"; echo "$v"
## STDOUT:
b X /h:b /h//h:b /h//p:b /h/b:~
prefix
behind a colon
0
/h:b /h:~ /h/c:~ a:~ ~:b ~:b /h:b ~:b
~:b ~:bc /h:b/c /h:/c /h/~:b
1
/h:/h
/h:b
## END

#### quotes in the commands and expansions of a prompt
v=abc PS1=
p() { for PS1; do echo "[${PS1@P}]"; done; }
p '$(echo "a  b")' '"$(echo "a  b")"' '`echo "a  b"`' '`echo \"a  b\"`' '$(/bin/sh -c "exit 3")x'
p '$(echo "$(echo "x  y")")' "$(printf %s '$(echo ' "'a\"b'" ')')" '$(echo ")")' '$(echo "\"")' '\[$(echo "a  b")\]c'
p '${n:-"a  b"}' '"${n:-"a  b"}"' '${v:+"}"}' '${v/"a"/"}  "}' '${v#"a"}' "\${n:-'a  b'}" '${n:-"$(echo "k  l")"}'
p 'a"b"c' '\"' '\\"' '"' 'a\' '"\' '$"hi"' '\$(echo "a")' '\\$v' '\042x\042' '$((1+"2"))"'
p '$(printf "%s\n" "a  b")' '$(printf "a\nb")' '$(case a in a) echo "x  y";; esac)"z"'
p '$(cat <<"E"
"q"  $v
E
)'
## STDOUT:
[a  b]
["a  b"]
[a  b]
["a b"]
[x]
[x  y]
[a"b]
[)]
["]
[a  bc]
[a  b]
["a  b"]
[}]
[}  bc]
[bc]
['a  b']
[k  l]
[a"b"c]
["]
["]
["]
[a\]
["\]
[$"hi"]
[$(echo "a")]
[$v]
["x"]
[3"]
[a  b]
[a
b]
[x  y"z"]
["q"  $v]
## END

#### the directory in a prompt is text, whatever its name has
mkdir 'a"b' 'c$v`d' 'e\f'; v=abc; PS1='\W $(echo "\W") ${v:+"\W"} $(echo \W)'
for d in 'a"b' 'c$v`d' 'e\f'; do (cd "$d"; echo "${PS1@P}"); done
## STDOUT:
a"b a"b a"b a"b
c$v`d c$v`d c$v`d c$v`d
e\f e\f e\f e\f
## END

#### control characters of a value show as a caret and a character in a prompt
d=$'a\nR\eb\x7f\x01\tc'; mkdir "$d"; cd "$d"
R() { echo ran; }
for p in '\W' '$(printf %s "\W")' "\$(printf %s '\\W')" '`printf %s "\W"`' '$(echo $(echo "\W"))' '${u-\W}' '$(cat <<E
\W
E
)'; do printf '[%s]\n' "${p@P}"; done
PS4='+\W '; (set -x; :) 2>&1
shopt -u promptvars; p='\W $(echo \W)'; echo "${p@P}"
## STDOUT:
[a^JR^[b^?^A	c]
[a^JR^[b^?^A	c]
[a^JR^[b^?^A	c]
[a^JR^[b^?^A	c]
[a^JR^[b^?^A c]
[a^JR^[b^?^A	c]
[a^JR^[b^?^A	c]
+a^JR^[b^?^A	c :
a^JR^[b^?^A	c $(echo a^JR^[b^?^A	c)
## END

#### a value that is no text keeps its bytes in a prompt
LC_ALL=C.UTF-8; mkdir $'a\xffb' é; HOME=/nowhere
for d in $'a\xffb' é; do (cd "$d"; p='\W$(printf %s "\W")'; printf %s "${p@P}" | od -An -tx1); done
## STDOUT:
 61 ff 62 61 ff 62
 c3 a9 c3 a9
## END

#### the directory in the commands of a prompt is no command
touch() { echo ran >&2; }
p='<\W> $(echo "\W") ${u-"\W"} $(echo "$(echo "\W")")'
for d in ';touch x;' '$(touch x)' '`touch x`' '"; touch x; "' "'; touch x; '" ')$(touch x)' '\$(touch x)'; do
  mkdir "$d"; (cd "$d"; echo "${p@P}")
done 2>&1
## STDOUT:
<;touch x;> ;touch x; ;touch x; ;touch x;
<$(touch x)> $(touch x) $(touch x) $(touch x)
<`touch x`> `touch x` `touch x` `touch x`
<"; touch x; "> "; touch x; " "; touch x; " "; touch x; "
<'; touch x; '> '; touch x; ' '; touch x; ' '; touch x; '
<)$(touch x)> )$(touch x) )$(touch x) )$(touch x)
<\$(touch x)> \$(touch x) \$(touch x) \$(touch x)
## END

#### a program in quotes gets the directory of a prompt with its backslashes
R() { echo ran; }; export -f R
for d in 'a$5' 'c"d' 'e\f' '$(R)'; do
  mkdir "$d"; cd "$d"
  for p in "\$(echo '\\W')" $'$(cat <<\'v\'\n\\W\nv\n)' $'$(cat <<v\n\\W\nv\n)' "\$(eval 'echo \"\\W\"')"; do
    printf '%s ' "${p@P}"
  done
  echo; cd ..
done
## STDOUT:
a\$5 a\$5 a$5 a$5 
c\"d c\"d c\"d c"d 
e\\f e\\f e\f e\f 
\$(R) \$(R) $(R) $(R) 
## END

#### the directory of a prompt is the key of an array
declare -A icon=(["My Docs"]=D ["a;b"]=S ['x"y']=Q ['c$d']=V)
for d in "My Docs" "a;b" 'x"y' 'c$d'; do
  mkdir "$d"; cd "$d"; p='${icon[\W]-none} ${icon["\W"]-none} $(echo "${icon[\W]-none}")'; echo "${p@P}"; cd ..
done
## STDOUT:
D D D
S S S
Q Q Q
V V V
## END

#### without promptvars a prompt is not expanded
shopt -u promptvars; v=abc; mkdir 'a"$v'; cd 'a"$v'
PS1='"\W" $v \$v \\$v `echo` $(echo "x") \044v\$ \[x\]\"'; echo "${PS1@P}"
shopt -s promptvars; PS1='$v'; echo "${PS1@P}"
## STDOUT:
"a"$v" $v $v \$v `echo` $(echo "x") $v$ x\"
abc
## END

#### tildes in an argument that looks like an assignment
HOME=/h v=V; a=x
printf '<%s>' PREFIX=~/local x=~ x=a:~/b:~ x=~:~/b x+=~/a _1=~ x=~root if=~; echo
printf '<%s>' a[1]=~/b a[1]+=~/b a[]=~ a["x y"]=~ a[$v]=~ a[b[1]]=~ a["="]=~ a[:~/b]=c; echo
printf '<%s>' x=~/"y z" x=~/$v:~ x=$v:~ x="a":~ x=~/{a} x=~/b{; echo
PWD=/p OLDPWD=/o; printf '<%s>' x=~+/a x=~-:~+; echo
set -- x=~/a:~; echo "$1"; for i in x=~ a-b=~; do echo "$i"; done; : x=~/b; echo "$_"
d=declare; $d y=~/a:~; echo "$y"; env z=~/a:~ printenv z; alias n=~/a:~/b; alias n
[ x=~ = x=/h ]; echo $?; echo $(echo x=~/y) "$(echo x=~)"
## STDOUT:
<PREFIX=/h/local><x=/h><x=a:/h/b:/h><x=/h:/h/b><x+=/h/a><_1=/h><x=/root><if=/h>
<a[1]=/h/b><a[1]+=/h/b><a[]=/h><a[x y]=/h><a[V]=/h><a[b[1]]=/h><a[=]=/h><a[:/h/b]=c>
<x=/h/y z><x=/h/V:/h><x=V:/h><x=a:/h><x=/h/{a}><x=/h/b{>
<x=/p/a><x=/o:/p>
x=/h/a:/h
x=/h
a-b=~
x=/h/b
/h/a:/h
/h/a:/h
alias n='/h/a:/h/b'
0
x=/h/y x=/h
## END

#### tildes in an argument that does not
HOME=/h v=V t='~/b'; unset u OLDPWD
printf '<%s>' a-b=~/x --prefix=~/x 1a=~/x =~/x a.b=~/x a:~/x x:y=~/x a[1]b=~ a[1]]=~ a[b=c]=~; echo
printf '<%s>' "x"=~/y x"y"=~/y \x=~/y x\=~/y x"="~/y x="~"/y x=\~/y x=""~/y x=a":"~/y x=a\:~/y; echo
printf '<%s>' x=~"/y" x=~""/y x=~$v x=$v~/y $v=~/y a$v=~/y x=$t x=~no_such_user/b x=~-; echo
printf '<%s>' x=b~/c x=a=~/b x=~/a=~/b x=*~/; echo
printf '<%s>' x={~/a,~/b} x=~/{a,b} {x,y}=~ x={a,b}:~ ${u:-x=~/y} x=${u:-a:~} "x=~"; echo
a=(x=~/y [3]=x=~); echo "${a[@]}"; compgen -W 'x=~/y ~'
cat <<E
x=~/y a:~ ${u:-~/y}
E
## STDOUT:
<a-b=~/x><--prefix=~/x><1a=~/x><=~/x><a.b=~/x><a:~/x><x:y=~/x><a[1]b=~><a[1]]=~><a[b=c]=~>
<x=~/y><xy=~/y><x=~/y><x=~/y><x=~/y><x=~/y><x=~/y><x=~/y><x=a:~/y><x=a:~/y>
<x=~/y><x=~/y><x=~V><x=V~/y><V=~/y><aV=~/y><x=~/b><x=~no_such_user/b><x=~->
<x=b~/c><x=a=~/b><x=/h/a=~/b><x=*~/>
<x=~/a><x=~/b><x=~/a><x=~/b><x=~><y=~><x=a:~><x=b:~><x=~/y><x=a:~><x=~>
x=~/y x=~
x=~/y
/h
x=~/y a:~ ~/y
## END

#### before =~ a tilde prefix in an argument ends
HOME=/h
printf '<%s>' ~=~ ~=~/b ~=b ~root=~ ~no_such_user=~ ~/=~ x=~=~ x=~=~/b x=~a=~ x=~a=b=~ x=a=~b=~ x=a:~b=~ x=~a/b=~; echo
x=~=~ y=~a=~; echo "$x" "$y"; cat <<< ~=~
## STDOUT:
</h=~></h=~/b><~=b></root=~><~no_such_user=~></h/=~><x=/h=/h><x=/h=/h/b><x=~a=/h><x=~a=b=/h><x=a=~b=~><x=a:~b=/h><x=~a/b=~>
~=~ ~a=~
~=~
## END

#### the home directory of an argument is neither split nor a pattern
HOME='/u*  /'; printf '<%s>' x=~ x=~/a x=a:~ ~; echo
HOME=/h IFS=/=; printf '<%s>' x=~/a:~ ~/a; echo; unset IFS
mkdir d x=d; touch d/f x=d/f; HOME=d; echo ~/* x=~/* ~/[f]
HOME=; printf '<%s>' x=~ x=~/a x=b:~:c ~; echo
## STDOUT:
<x=/u*  /><x=/u*  //a><x=a:/u*  /></u*  />
<x=/h/a:/h></h/a>
d/f x=d/f d/f
<x=><x=/a><x=b::c><>
## END

#### a tilde without HOME is the home directory of the user
name=$(id -un); eval "home=~$name"; unset HOME
for dir in ~ ~/; do [[ $dir == "$home" || $dir == "$home/" ]]; echo $?; done
x=~/a:~; [[ $x == "$home/a:$home" ]]; echo $? "${HOME-unset}"; case $home in ~) echo same;; esac
## STDOUT:
0
0
0 unset
same
## END

#### tildes in a here-string
HOME=/h v=V; cat <<< host:~/x; cat <<< ~:~/x; cat <<< "a":~; cat <<< $v:~; cat <<< {a,~}:~
cat <<< x=~/x; cat <<< 'a:~/x'; cat <<< "a:~/x"; cat <<< a:\~; cat <<< a:~$v; cat <<< a~
## STDOUT:
host:/h/x
/h:/h/x
a:/h
V:/h
{a,~}:/h
x=~/x
a:~/x
a:~/x
a:~
a:~V
a~
## END

#### tildes in case and [[ ]]
HOME=/h
case x=~:~ in x=/h:/h) echo subject;; esac; case x=/h/b in x=~/*) echo pattern;; esac
case 'x=~' in x=~) echo wrong;; x='~') echo literal;; esac; case a:~ in a:/h) echo wrong;; 'a:~') echo none;; esac
[[ x=~ == x=/h ]]; echo $?; [[ x=/h == x=~ ]]; echo $?; [[ x=/h =~ x=~$ ]]; echo $?; [[ -n x=~ && a:~ == 'a:~' ]]; echo $?
## STDOUT:
subject
pattern
literal
none
0
0
1
0
## END

#### what follows a tilde up to the slash is no pattern
HOME=/h; w=/h:b
case $w in ~:*) echo wrong;; ~:?) echo wrong;; ~:[b]) echo wrong;; ~:b) echo text;; esac
case '/h:*' in ~:*) echo star;; esac; case /h:b/c in ~:b/*) echo behind;; esac; case '~no_such_user:b' in ~no_such_user:*) echo none;; esac
[[ $w == ~:* ]]; echo $?; [[ x=$w == x=~:* ]]; echo $?; echo "${w#~:*}" "${w#~:}"
## STDOUT:
text
star
behind
none
1
0
/h:b b
## END

#### tildes in the name of a file
HOME=$PWD; mkdir x=$PWD 2>/dev/null; mkdir -p "x=$PWD"; echo hi > x=~/f; cat "x=$PWD/f"; echo "$(< x=~/f)"
## STDOUT:
hi
hi
## END

#### tildes of arguments under set -o posix
set -o posix; HOME=/h; unset u
printf '<%s>' x=~/a x=a:~ ~/a a[1]=~ ~=~; echo; x=~/a:~; echo "$x"; export y=~/a:~; echo "$y"; cat <<< a:~
case 'x=~' in x=~) echo literal;; esac; [[ x=~ == 'x=~' ]]; echo $?; x=${u:-a:~}; echo "$x"; x=${u:-~:~}; echo "$x"
## STDOUT:
<x=~/a><x=a:~></h/a><a[1]=~></h=~>
/h/a:/h
/h/a:/h
a:/h
literal
0
a:~
/h:~
## END

#### single quotes hide a brace in the word of an expansion in double quotes
x=1 y=Y; unset e
echo "${e:-'{}'}" "${e-'}'}" "${x:+'}'}" "${x+a'}'b}" "${e:='$y}'}" "$e"; unset e
echo "${e:-'{"k": {"v": "$y"}}'}" "${e:-{"k": {}}}" "${e:-{\"k\": {}}}"
echo "${e:-'{
  "k": {},
  "l": "${y:-}"
}'}"
z="${e:-'}'}"; declare w="${x:+'}'}"; echo "$z$w"; [[ "${e:-'}'}" == "'}'" ]] && echo same
echo "${e:-${x:+'}'}}" "${e:-"${x:+'}'}"}" ${e:-"${x:+'}'}"} "${y/Y/${x:+'}'}}" "$(echo "${x:+'}'}")"
f() { echo "${e:-'{}'}"; }; f; eval "$(declare -f f)"; f; eval 'echo "${e:-"{}"}"'
cat <<E
${e:-'{}'} "${x:+'}'}" ${y:+$'a"b'}
E
## STDOUT:
'{}' '}' '}' a'}'b 'Y}' 'Y}'
'{k: {v: Y}}' {k: {}} {"k": {}}
'{
  k: {},
  l: Y
}'
'}''}'
same
'}' '}' '}' } '}'
'{}'
'{}'
{}
'{}' "'}'" $'ab'
## END

#### a double quote between single quotes in the word of an expansion
x=1 y=Y
echo "${x:+'"'}" "${x:+'a"b'}" "${x:+'a"}'b}" "${x:+'"$y}'}" "${x:+'"}"'}" "${x:+'a"b'c"d\/'e'"}"
cat <<E
${x:+'"'} ${x:+'a"}'b}
E
## STDOUT:
'' 'ab' 'a}'b 'Y}' '}' 'ab'cd\/'e'
'' 'a}'b
## END

#### double quotes in the word of an expansion in double quotes
x=1 y=Y
echo "${x:+"\/"}" "${x:+"$y\/\a\}\'\$\"\\"}" "${x:+\/\a\}}" "${x:+"${y:+"\/"}"}" "${x:+"${y:+\/}"}" "${x:+'"\/"'}" "${x:+$"\/"}" "${x:+"$(echo "\/")"}"
echo ${x:+"\/"} "${y/Y/"\/"}"; z=${x:+"\/"}; echo "$z"
echo "${x:+"${y:+"}"}"}" "${x:+"$(echo "}")"}" ${x:+"<${y:+"}"}>"}
cat <<E
${x:+"\/"} "${x:+"\a\}"}" ${x:+\/}
E
## STDOUT:
/ Y/a}'$"\ \/\a} / \/ '/' / \/
\/ \/
\/
} } <}>
/ "a}" \/
## END

#### quotes are quotes in the message of an expansion in double quotes
unset e; y=Y
{
  (: "${e:?'{}'}"); (: "${e?'a  b' "c" $y'z'}"); (: "${e:?'$y' \a}"); (: "${e:?"\/"}"); (: "${e:?''}"); (: "${e:?}")
} 2>&1 | sed 's/.*: //'
## STDOUT:
{}
a  b c Yz
$y a
\/

parameter null or not set
## END

#### single quotes in the word of an expansion under set -o posix
set -o posix; x=1 y=Y; unset e
echo "${e:-'{}'}" "${x:+'}'}" "${x:+it's}" "${x:+"\/"}" "${x:+"'}'"}" "${x:+$'a}b'}" ${x:+'}'} "${y/Y/'}'}"
cat <<E
${e:-'{}'} ${x:+it's}
E
set +o posix
echo "${e:-'{}'}"
## STDOUT:
'{'} ''} it's / '}' $'ab'} } }
'{'} it's
'{}'
## END

#### an expansion that single quotes leave open in a word that is not used
a= b=B c=C
echo "user=${a:+'}$a${a:+'}"; echo "${b:-it's} ${c:-don't}"; echo "${b:-'} ${c:-'} ${b:-'}|${b:-'}"
f() { echo "${1:+'}$1${1:+'}"; }; f; f ""
cat <<E
user=${a:+'}$a${a:+'}
${b:-it's} ${c:-don't}
E
## STDOUT:
user=
B
B B


user=
B
## END

#### an expansion that single quotes leave open fails once its word is used
a=A
(echo "user=${a:+'}$a${a:+'}"; echo no) 2>/dev/null
echo "status $?"
## STDOUT:
status 1
## END
