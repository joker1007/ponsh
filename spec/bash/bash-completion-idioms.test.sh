# What the bash-completion scripts rely on

## dialect: bash

#### bashcomp 1
f() { local x=1; g; echo "f:$x"; }; g() { unset x; x=5; }; x=0; f; echo "top:$x"
## STDOUT:
f:5
top:5
## END

#### bashcomp 2
f() { local x=1; g; echo "f:${x-unset}"; }; g() { unset x; }; f; echo "top:${x-unset}"
## STDOUT:
f:unset
top:unset
## END

#### bashcomp 3
f() { local x=1; unset x; x=2; echo "f:$x"; }; x=0; f; echo "top:$x"
## STDOUT:
f:2
top:0
## END

#### bashcomp 4
up() { unset -v "$1" && eval "$1"=\"\$2\"; }; f() { local cur; g; echo "f:$cur"; }; g() { local "cur" && up cur value; }; f; echo "top:${cur-unset}"
## STDOUT:
f:value
top:unset
## END

#### bashcomp 5
a() { local v=a; b; echo "a:$v"; }; b() { local v=b; c; echo "b:$v"; }; c() { unset v; echo "c:$v"; unset v; echo "c2:${v-unset}"; }; v=g; a; echo "top:$v"
## STDOUT:
c:a
c2:g
b:g
a:g
top:g
## END

#### bashcomp 6
f() { local x; x=1; unset x; declare -p x 2>/dev/null || echo gone; }; f
## STDOUT:
declare -- x
## END

#### bashcomp 7
f() { local -a arr=(1 2); g; echo "${arr[*]-none}"; }; g() { unset arr; arr=(9 8 7); }; f; echo "${arr[*]}"
## STDOUT:
9 8 7
9 8 7
## END

#### bashcomp 8
f() { local x=1; unset x; echo "${x-unset}"; [[ -v x ]] || echo not-set; }; x=outer; f; echo "$x"
## STDOUT:
unset
not-set
outer
## END

#### bashcomp 9
line="  -x, --extract, --get       extract files"; if [[ $line =~ ^[[:blank:]]{1,10}(((,[[:blank:]])?(--?([\]\[a-zA-Z0-9?=-]+))(,[[:space:]])?)+).*$ ]]; then echo "m=[${BASH_REMATCH[1]}]"; else echo nomatch; fi
## STDOUT:
m=[-x, --extract, --get]
## END

#### bashcomp 10
[[ "ab]c" =~ [\]\[a-z]+ ]] && echo "${BASH_REMATCH[0]}"; [[ "a[b" =~ ^[][a-z]+$ ]] && echo ok2
## STDOUT:
ab]c
ok2
## END

#### bashcomp 11
[[ "a.b" =~ a\.b ]] && echo esc; [[ "axb" =~ a\.b ]] || echo no; [[ "a.b" =~ a"."b ]] && echo q; [[ "axb" =~ a"."b ]] || echo no2
## STDOUT:
esc
no
q
no2
## END

#### bashcomp 12
[[ "x+y" =~ [+]y ]] && echo plus; [[ "a-b" =~ ^[a"-"b]+$ ]] && echo dash; [[ "a*b" =~ a[\*]b ]] && echo star
## STDOUT:
plus
star
## END

#### bashcomp 13
[[ "foo:bar" =~ ^[[:alpha:]]+:([[:alnum:]_]+)$ ]] && echo "${BASH_REMATCH[1]}"
## STDOUT:
bar
## END

#### bashcomp 14
v="[x]"; [[ "[x]" =~ "$v" ]] && echo lit; [[ "x" =~ $v ]] && echo re
## STDOUT:
lit
re
## END

#### bashcomp 15
[[ "a]" =~ ^[^]]+\]$ ]] && echo neg; [[ "]" =~ []] ]] && echo first; [[ "a\\b" =~ a[\\]b ]] && echo bs
## STDOUT:
neg
first
bs
## END

#### bashcomp 16
[[ "tab	x" =~ [[:space:]] ]] && echo sp; [[ "1.5" =~ ^[0-9]+([.][0-9]+)?$ ]] && echo num
## STDOUT:
sp
num
## END

#### bashcomp 17
a=(x y); b=("${a[@]/%/ }"); printf "[%s]" "${b[@]}"; echo; b=("${a[@]/#/-}"); printf "[%s]" "${b[@]}"; echo; v=abc; echo "${v/%/Z}|${v/#/A}|${v/%c/Z}|${v/#a/A}|${v//}|${v/}"
## STDOUT:
[x ][y ]
[-x][-y]
abcZ|Aabc|abZ|Abc|abc|abc
## END

#### bashcomp 18
kill -l | tr "\n\t" "  " | tr -s " "; echo; kill -l 9; kill -l KILL; kill -l 137; kill -L | wc -l
## STDOUT:
 1) SIGHUP 2) SIGINT 3) SIGQUIT 4) SIGILL 5) SIGTRAP 6) SIGABRT 7) SIGBUS 8) SIGFPE 9) SIGKILL 10) SIGUSR1 11) SIGSEGV 12) SIGUSR2 13) SIGPIPE 14) SIGALRM 15) SIGTERM 16) SIGSTKFLT 17) SIGCHLD 18) SIGCONT 19) SIGSTOP 20) SIGTSTP 21) SIGTTIN 22) SIGTTOU 23) SIGURG 24) SIGXCPU 25) SIGXFSZ 26) SIGVTALRM 27) SIGPROF 28) SIGWINCH 29) SIGIO 30) SIGPWR 31) SIGSYS 34) SIGRTMIN 35) SIGRTMIN+1 36) SIGRTMIN+2 37) SIGRTMIN+3 38) SIGRTMIN+4 39) SIGRTMIN+5 40) SIGRTMIN+6 41) SIGRTMIN+7 42) SIGRTMIN+8 43) SIGRTMIN+9 44) SIGRTMIN+10 45) SIGRTMIN+11 46) SIGRTMIN+12 47) SIGRTMIN+13 48) SIGRTMIN+14 49) SIGRTMIN+15 50) SIGRTMAX-14 51) SIGRTMAX-13 52) SIGRTMAX-12 53) SIGRTMAX-11 54) SIGRTMAX-10 55) SIGRTMAX-9 56) SIGRTMAX-8 57) SIGRTMAX-7 58) SIGRTMAX-6 59) SIGRTMAX-5 60) SIGRTMAX-4 61) SIGRTMAX-3 62) SIGRTMAX-2 63) SIGRTMAX-1 64) SIGRTMAX 
KILL
9
KILL
13
## END

#### bashcomp 19
kill -l TERM INT; kill -l 15 2; kill -l SIGRTMIN; kill -l 34; kill -l 64; kill -l nosuch 2>/dev/null; echo "st=$?"
## STDOUT:
15
2
TERM
INT
34
RTMIN
RTMAX
st=1
## END

#### bashcomp 20
kill -l | head -2
## STDOUT:
 1) SIGHUP	 2) SIGINT	 3) SIGQUIT	 4) SIGILL	 5) SIGTRAP
 6) SIGABRT	 7) SIGBUS	 8) SIGFPE	 9) SIGKILL	10) SIGUSR1
## END

#### bashcomp 21
help -s declare; help -s cd; help nosuch 2>/dev/null; echo "st=$?"
## STDOUT:
declare: declare [-aAfFgiIlnrtux] [name[=value] ...] or declare -p [-aAfFilnrtux] [name ...]
cd: cd [-L|[-P [-e]]] [-@] [dir]
st=1
## END

#### bashcomp 22
compgen -A signal | head -20 | tr "\n" " "; compgen -A signal | tail -4 | tr "\n" " "; echo .
## STDOUT:
EXIT SIGHUP SIGINT SIGQUIT SIGILL SIGTRAP SIGABRT SIGBUS SIGFPE SIGKILL SIGUSR1 SIGSEGV SIGUSR2 SIGPIPE SIGALRM SIGTERM SIGSTKFLT SIGCHLD SIGCONT SIGSTOP SIGRTMAX DEBUG ERR RETURN .
## END

#### bashcomp 23
set -o | grep nolog
## STDOUT:
nolog          	off
## END

#### bashcomp 24
set -o
## STDOUT:
allexport      	off
braceexpand    	on
emacs          	off
errexit        	off
errtrace       	off
functrace      	off
hashall        	on
histexpand     	off
history        	off
ignoreeof      	off
interactive-comments	on
keyword        	off
monitor        	off
noclobber      	off
noexec         	off
noglob         	off
nolog          	off
notify         	off
nounset        	off
onecmd         	off
physical       	off
pipefail       	off
posix          	off
privileged     	off
verbose        	off
vi             	off
xtrace         	off
## END

#### bashcomp 25
set +o
## STDOUT:
set +o allexport
set -o braceexpand
set +o emacs
set +o errexit
set +o errtrace
set +o functrace
set -o hashall
set +o histexpand
set +o history
set +o ignoreeof
set -o interactive-comments
set +o keyword
set +o monitor
set +o noclobber
set +o noexec
set +o noglob
set +o nolog
set +o notify
set +o nounset
set +o onecmd
set +o physical
set +o pipefail
set +o posix
set +o privileged
set +o verbose
set +o vi
set +o xtrace
## END

#### bashcomp 26
set -o vi; set -o | grep -w vi; set +o vi; shopt -o | head -3; shopt -o -s posix 2>/dev/null; shopt -qo emacs; echo $?
## STDOUT:
vi             	on
allexport      	off
braceexpand    	on
emacs          	off
1
## END

#### bashcomp 27
set -o nosuch 2>/dev/null; echo $?; echo $SHELLOPTS
## STDOUT:
2
braceexpand:hashall:interactive-comments
## END

#### bashcomp 28
set -f; echo "$SHELLOPTS"; o=$SHELLOPTS; set +f; [[ :$o: == *:noglob:* ]] && echo had; set -eu; echo "$SHELLOPTS"; [[ -v SHELLOPTS ]] && echo set
## STDOUT:
braceexpand:hashall:interactive-comments:noglob
had
braceexpand:errexit:hashall:interactive-comments:nounset
set
## END

#### bashcomp 29
compgen -W 'abc abd xyz' -- "''"; echo "st=$?"
## STDOUT:
abc
abd
xyz
st=0
## END

#### bashcomp 30
compgen -W 'abc abd xyz' -- "'a'"; compgen -W 'abc abd xyz' -- 'a\b'; compgen -W 'abc abd xyz' -- '"ab"'
## STDOUT:
abc
abd
abc
abd
abc
abd
## END

#### bashcomp 31
mkdir -p "d d"; touch "d d/f1"; compgen -f -- "d\ d/"; compgen -f -- "'d d'/"
## STDOUT:
d\ d/f1
'd d'/f1
## END

#### bashcomp 32
f1() { :; }; compgen -A function -- "'f'"
## STDOUT:
f1
## END

#### bashcomp 33
words() { echo one two; }; compgen -W '$(words) three' -- t; x="p q"; compgen -W '$x ${x}r' -- q; compgen -W '"$x"' -- p
## STDOUT:
two
three
q
qr
p q
## END

#### bashcomp 34
opts=(--color --all); cur=--c; compgen -W '"${opts[@]}"' -- "$cur"
## STDOUT:
--color
## END

#### bashcomp 35
[[ -v RANDOM ]] && echo r; [[ -v nosuch ]] || echo n; a=(1); [[ -v a ]] && echo a; declare -A m; [[ -v m ]] || echo m; f() { [[ -v FUNCNAME ]] && echo fn; }; f; x=; [[ -v x ]] && echo x
## STDOUT:
r
n
a
m
fn
x
## END

#### bashcomp 36
[[ $OSTYPE == *linux* ]] && echo linux; [[ -n $HOSTTYPE && -n $MACHTYPE ]] && echo set
## STDOUT:
linux
set
## END

#### bashcomp 37
printf '%s\n' '  --color[=WHEN]  x' '  -a, --all' | while read -r line; do [[ $line =~ --[A-Za-z0-9]+([-_][A-Za-z0-9]+)*=? ]] && printf '%s\n' "${BASH_REMATCH[0]}"; done
## STDOUT:
--color
--all
## END

#### bashcomp 38
x=$(LC_ALL=C echo hi 2>&1 | while read -r line; do echo "got $line"; done); echo "$x"
## STDOUT:
got hi
## END

#### bashcomp 39
f() { local x=$(LC_ALL=C $1 --help 2>&1 | head -1); echo "[$x]"; }; f echo
## STDOUT:
[--help]
## END

#### bashcomp 41
shopt -s extglob
prev=--Color; case "${prev,,}" in --help) echo help;; --!(no-*)dir*) echo dir;; --+([-a-z0-9_])) echo opt;; *) echo other;; esac
## stdout: opt

#### bashcomp 42
shopt -s extglob
prev=--no-dir; case "$prev" in --!(no-*)dir*) echo dir;; *) echo other;; esac; prev=--work-dir; case "$prev" in --!(no-*)dir*) echo dir;; *) echo other;; esac
## STDOUT:
other
dir
## END

#### bashcomp 43
shopt -s extglob; [[ ls == *@(rmdir|chroot) ]] || echo no; [[ /bin/rmdir == *@(rmdir|chroot) ]] && echo yes
## STDOUT:
no
yes
## END

#### bashcomp 44
line='  -x, --extract, --get  extract'; [[ $line == *([[:blank:]])-* ]] && echo blank-ok
## STDOUT:
blank-ok
## END

#### bashcomp 45
_line='  -f FOO, --foo=FOO  desc'; while [[ $_line =~ ((^|[^-])-[A-Za-z0-9?][[:space:]]+)(\[,?)?[A-Z0-9+]+([,_-]+[A-Z0-9]+)?(\.\.+)?\]* ]]; do _line=${_line/"${BASH_REMATCH[0]}"/"${BASH_REMATCH[1]}"}; done; echo "[$_line]"
## STDOUT:
[  -f , --foo=FOO  desc]
## END

#### bashcomp 46
option='--[no-]foo=BAR'; if [[ $option =~ (\[((no|dont)-?)\]). ]]; then echo "${BASH_REMATCH[1]}|${BASH_REMATCH[2]}"; option2=${option/"${BASH_REMATCH[1]}"/}; option2=${option2%%[<{().[]*}; echo "${option2/=*/=}"; fi
## STDOUT:
[no-]|no-
--foo=
## END

#### bashcomp 47
option='--color[=WHEN]'; [[ $option =~ ^([^=<{().[]|\.[A-Za-z0-9])+=? ]] && echo "$BASH_REMATCH"
## STDOUT:
--color
## END

#### bashcomp 48
option='--extract'; [[ $option =~ ^([^=<{().[]|\.[A-Za-z0-9])+=? ]] && echo "$BASH_REMATCH"
## STDOUT:
--extract
## END

#### bashcomp 49
a=(x y); a+=("z"); echo "${a[@]}"; f() { local -a arr; arr+=(1); arr+=(2); echo "${#arr[@]}"; }; f
## STDOUT:
x y z
2
## END

#### bashcomp 50
IFS=$' \t\n,/|' read -r -a array <<< "-x, --extract, --get"; declare -p array
## STDOUT:
declare -a array=([0]="-x" [1]="--extract" [2]="--get")
## END

#### bashcomp 51
x="a b"; y=${x// or /, }; echo "$y"; z="-a or -b"; echo "${z// or /, }"
## STDOUT:
a b
-a, -b
## END

#### bashcomp 52
set -- -- --help; case ${1-} in -) echo dash;; --) shift 1 ;& *) echo "star $*";; esac
## STDOUT:
star --help
## END

#### bashcomp 53
f() { local REPLY; g; echo "${REPLY[@]}"; }; g() { REPLY=(a b); }; f
## STDOUT:
a b
## END

#### bashcomp 54
v=x; printf -v "$v" '%s' hello; echo "$x"; printf -v 'arr[2]' '%s' el; echo "${arr[2]}"
## STDOUT:
hello
el
## END
