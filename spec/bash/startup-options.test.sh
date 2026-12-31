# What the long options of the command line do. The files that a shell reads without any of
# them are not the same: these cases name the file, or read none.

#### long options that stand for others
told='shopt -qo posix && echo posix; shopt -q login_shell && echo login; echo "$*"'
"$BASH" --posix -c "$told" x a
"$BASH" -posix -c "$told" x b
"$BASH" --posix +o posix -c "$told" x c
"$BASH" --noprofile --norc -c "$told" x d
"$BASH" -noprofile -norc -c "$told" x e
"$BASH" --noprofile --norc --login -c "$told" x f
"$BASH" -noprofile -login -norc -c "$told" x g
"$BASH" --noediting -c "$told" x h
echo "$told" > script; "$BASH" --posix script i j
## STDOUT:
posix
a
posix
b
c
d
e
login
f
login
g
h
posix
i j
## END

#### --verbose
"$BASH" --verbose -c 'echo a' 2>&1
"$BASH" -verbose -c 'echo b' 2>&1
"$BASH" --verbose +v -c 'echo c' 2>&1
## STDOUT:
echo a
a
echo b
b
c
## END

#### a file in the place of the configuration
echo 'echo "read $0"; x=1' > one; echo 'echo two' > two
try() { "$BASH" --noprofile "$@" 2>/dev/null; echo "$?"; }
try --rcfile one -ic 'echo "x=$x"' name
try --init-file one -ic 'echo "x=$x"' name
try -rcfile one -ic 'echo "x=$x"' name
try --rcfile one --rcfile two -ic 'echo "x=$x"'
try --norc --rcfile one -ic 'echo "x=$x"'
try --rcfile one --norc -ic 'echo "x=$x"'
try --rcfile missing -ic 'echo "x=$x"'
HOME=$PWD try --rcfile '~/one' -ic 'echo "x=$x"' name
try --rcfile one -c 'echo "x=$x"'
try --rcfile one two
## STDOUT:
read name
x=1
0
read name
x=1
0
read name
x=1
0
two
x=
0
x=
0
x=
0
x=
0
read name
x=1
0
x=
0
two
0
## END

#### options that are not known or lack their argument
try() { "$BASH" "$@" > out 2> err; echo "$?" $(wc -l < out) $(($(wc -l < err) > 0)); }
try --rcfile
try --init-file
try --rcfile=file -c :
try --nothing -c :
try ---norc -c :
try --version --nothing
## STDOUT:
2 0 1
2 0 1
2 0 1
2 0 1
2 0 1
2 0 1
## END

#### --help and --version after another option
try() { "$BASH" "$@" > out 2> err; echo "$?" $(($(wc -l < out) > 4)) $(wc -l < err); }
try --posix --version
try -version
try --posix --help
try -help
"$BASH" --posix --help | grep -ci usage
"$BASH" --version --help | grep -ci usage
"$BASH" -c 'echo "$1"' x --help
## STDOUT:
0 1 0
0 1 0
0 1 0
0 1 0
1
1
--help
## END

#### a script without a slash is looked for in PATH
mkdir a b; echo 'echo a $0 ${BASH_SOURCE##*/} "$@"' > a/s; echo 'echo b' > b/s; echo 'echo t' > b/t; mkdir a/t
PATH=$PWD/a:$PWD/b:$PATH; "$BASH" s 1 2; "$BASH" t; echo 'echo here' > s; "$BASH" s; "$BASH" ./t 2>/dev/null; echo $?; "$BASH" nothere 2>/dev/null; echo $?
## STDOUT:
a s s 1 2
t
here
127
127
## END

#### without PATH there is a default one, for the shell alone
env -i "$BASH" -c 'type -P ls > /dev/null && echo found; env | grep ^PATH; echo $?; [[ $(declare -p PATH) == "declare -- "* ]] && echo own'
env -i PATH= "$BASH" -c 'declare -p PATH'
## STDOUT:
found
1
own
declare -x PATH=""
## END

#### a script in PATH that cannot be read is passed over
mkdir p q; echo 'echo no' > p/scr; chmod 0 p/scr; echo 'echo q' > q/scr
PATH=$PWD/p:$PWD/q:$PATH "$BASH" scr; echo $?; PATH=$PWD/p:$PATH "$BASH" scr 2> /dev/null; echo $?
## STDOUT:
q
0
127
## END

#### a program is not taken for a script
"$BASH" ls 2> /dev/null; echo $?; "$BASH" /bin/ls 2> /dev/null; echo $?; printf 'a\0b\n' > bin; "$BASH" ./bin 2> /dev/null; echo $?
## STDOUT:
126
126
126
## END
