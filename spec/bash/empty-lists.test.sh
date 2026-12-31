# `"$@"` and `"${a[@]}"` without elements inside the operators that ask for a value.

#### the alternative of a list without elements is no word
n() { echo "$#"; }; t=(); set --
n "${t[@]+${t[@]}}"; n "${@+$@}"; n "${t[@]+a}"; n "${@:+a}"; n "$none${@+a}"; n "${@+a}${@+a}"; n "x${t[@]+a}"
T=("${t[@]+${t[@]}}"); echo "${#T[@]}"; n "${*+a}"; n "${t[*]+a}"; n "${none+a}"; n "${t[1]+a}"
## STDOUT:
0
0
0
0
0
0
1
0
1
1
1
1
## END

#### the word of an operator is one, also if it has no elements
n() { echo "$#"; }; t=(); set --; x=1
n "${none-${t[@]}}"; n "${none:-$@}"; n "${t[@]-${t[@]}}"; n "${@:-$@}"; n "${x:+${t[@]}}"; n "${x:+$@}"
n "${none-$@}$@"; n "$@${none-$@}"; n "$@${none-}"; n "$@${x+}"; n "${none-$none${t[@]}}"; n ${none-"$@"}; n "${none-"$@"}"
## STDOUT:
1
1
1
1
1
1
1
1
0
0
1
0
1
## END

#### elements stay words
n() { echo "$#"; }; set -- a "" b; n "${@+$@}"; n "${none-$@}"; set -- ""; n "${@+$@}"; n "${@:+$@}"; n "${none-$@}"; n "${@:+a}"
IFS=; set --; n "${@+$@}"; n "${none-$@}"; n ${none-$@}; n ${@+$@}
## STDOUT:
3
3
1
1
1
1
0
1
0
0
## END

#### an operator that leaves nothing of a value still makes a word
n() { printf ' %s' $#; }; set --; t=()
for v in '' x; do for op in %x '%%*' '#x' '##*' /x //x/ '/*/' /y/z :0:0 :0 :1 :5 ^ ^^ , ,, '~' @U @L @u @E @P @a := = :- - + :+; do
printf '%s%s:' "$v" "$op"; for form in '"${V}$@"' '"$@${V}"' '"${V}${t[@]}"' '"$q${V}$@"'; do e=$v; eval "n ${form//V/e$op}"; done; echo; done; done
## STDOUT:
%x: 0 0 0 0
%%*: 0 0 0 0
#x: 0 0 0 0
##*: 0 0 0 0
/x: 1 1 1 1
//x/: 1 1 1 1
/*/: 1 1 1 1
/y/z: 1 1 1 1
:0:0: 1 1 1 1
:0: 1 1 1 1
:1: 0 0 0 0
:5: 0 0 0 0
^: 1 1 1 1
^^: 1 1 1 1
,: 1 1 1 1
,,: 1 1 1 1
~: 1 1 1 1
@U: 1 1 1 1
@L: 1 1 1 1
@u: 1 1 1 1
@E: 0 0 0 0
@P: 0 0 0 0
@a: 0 0 0 0
:=: 1 1 1 1
=: 0 0 0 0
:-: 0 0 0 0
-: 0 0 0 0
+: 0 0 0 0
:+: 0 0 0 0
x%x: 1 1 1 1
x%%*: 1 1 1 1
x#x: 1 1 1 1
x##*: 1 1 1 1
x/x: 1 1 1 1
x//x/: 1 1 1 1
x/*/: 1 1 1 1
x/y/z: 1 1 1 1
x:0:0: 1 1 1 1
x:0: 1 1 1 1
x:1: 1 1 1 1
x:5: 0 0 0 0
x^: 1 1 1 1
x^^: 1 1 1 1
x,: 1 1 1 1
x,,: 1 1 1 1
x~: 1 1 1 1
x@U: 1 1 1 1
x@L: 1 1 1 1
x@u: 1 1 1 1
x@E: 1 1 1 1
x@P: 1 1 1 1
x@a: 0 0 0 0
x:=: 1 1 1 1
x=: 1 1 1 1
x:-: 1 1 1 1
x-: 1 1 1 1
x+: 0 0 0 0
x:+: 0 0 0 0
## END

#### an operator on what is not set makes none, but an assignment does
n() { printf ' %s' $#; }; set --
for op in %x '#x' /x :0 ^ , @U @E := = :- - + :+; do printf '%s:' "$op"; unset e; eval "n \"\${e$op}\$@\""; unset e; eval "n \"\$@\${e$op}\""; echo; done
## STDOUT:
%x: 0 0
#x: 0 0
/x: 0 0
:0: 0 0
^: 0 0
,: 0 0
@U: 0 0
@E: 0 0
:=: 1 1
=: 1 1
:-: 0 0
-: 0 0
+: 0 0
:+: 0 0
## END

#### the elements that are joined make a word, also if all are empty
n() { printf ' %s' $#; }; t=(); d=('') b=('' ''); set --
for i in "$IFS" '' :; do IFS=$i; printf :; n "${b[*]}$@"; n "${d[*]}$@"; n "${t[*]}$@"; n "$@${d[*]}"; n "${d[0]}$@"; set -- ''; n "$*${t[@]}"; set --; n "$*${t[@]}"; echo; done
## STDOUT:
: 1 1 0 1 0 1 0
: 1 1 0 1 0 1 0
: 1 1 0 1 0 1 0
## END
