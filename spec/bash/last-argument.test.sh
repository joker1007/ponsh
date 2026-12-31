# `$_`: the last argument of the last simple command, once it is expanded.

#### the last argument of a command, or its name
: aa; echo "$_"; true; echo "$_"; true ""; echo "[$_]"; x="b c"; true a $x; echo "$_"
true "$x"; echo "$_"; true $(echo d e); echo "$_"; /bin/true f; echo "$_"; true g ${none}; echo "$_"
A=5 true h; echo "$_"; command true i; echo "$_"; nosuchprogram j 2>/dev/null; echo "$_"; true k > /nonexist/k 2>/dev/null; echo "$_"
## STDOUT:
aa
true
[]
c
b c
e
f
g
h
i
j
k
## END

#### a command without words leaves none
true a; x=1; echo "[$_]"; true a; x=$(true b); echo "[$_]"; true a; > /dev/null; echo "[$_]"
true a; x=(1 2); echo "[$_]"; true a; $none; echo "[$_]"
## STDOUT:
[]
[]
[]
[]
[]
## END

#### compound commands and subshells leave it to what runs in them
true a; [[ x ]]; echo "$_"; true a; ((1)); echo "$_"; true a; for i in 1; do :; done; echo "$_"
true a; if true b; then echo "$_"; fi; true a; case x in x) echo "$_" ;; esac; while true c; do break; done; echo "$_"
true a; (true b); echo "$_"; true a; true b | true c; echo "$_"; true a; ! true b; echo "$_"; true a && : b || : c; echo "$_"
true a; echo "$(echo "$_"; true b) $_"
## STDOUT:
a
a
:
b
a
break
a
a
b
b
a a
## END

#### a function sees the one before it, and leaves that of the call
f() { echo "$_"; true in; }; true a; f b; echo "$_"; true a; x=$(f); echo "$x"; true a; x=$(f) true c; echo "$_"
g() { return 3; }; g d; echo "$_"; h() { shift; set -- 9; }; h 1 2 e; echo "$_"; set -u; true a; f
## STDOUT:
a
b
a
c
d
e
a
## END

#### eval and a file that is read count as commands
eval "true a"; echo "$_"; eval "x=1"; echo "$_"; echo 'echo "$_"; true in' > lib; true a; . ./lib b; echo "$_"
## STDOUT:
true a
x=1
a
b
## END

#### an assignment among the arguments is there with its value
x=(a b); declare y="${x[1]}"; echo "$_"; declare -a z=(1 2); echo "$_"; export E="$y$y"; echo "$_"; f() { local v=$y; echo "$_"; }; f
## STDOUT:
y=b
z
E=bb
v=b
## END

#### as a variable
for _ in p q; do echo "$_"; done; read -r _ x <<< "1 2"; echo "$_"; _=5; echo "[$_]"; true abc; echo "${_%c} ${#_}"
true abc; [[ -v _ && $_ == abc ]] && echo same; unset _; echo "$_"; true a; echo "${_-unset}"
## STDOUT:
p
q
x
[]
ab 3
same
_
a
## END

#### the traps are commands as any other
trap 'true dbg; : "$_"' DEBUG; true w; echo "$_"; trap - DEBUG; echo "$_"; trap 'echo "in ${_/$$/pid}"' USR1; true a; kill -USR1 $$; echo "$_"
## STDOUT:
dbg
DEBUG
in pid
in pid
## END

#### the exit trap sees that of the command before
(trap 'echo $_' EXIT; true a; exit 3); echo $?
(trap 'echo $_' EXIT; f() { false b; }; set -e; f q)
(trap 'echo $_' EXIT; f() { true z; exit 4; }; f q)
declare a=5; echo $_; declare b=longer; echo $_; declare c=6; echo $_
## STDOUT:
a
3
b
z
a=5
b=longer
c=6
## END
