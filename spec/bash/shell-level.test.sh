# What the programs that a shell starts get as SHLVL.

#### a program that takes the place of the shell gets the level the shell was started with
export SHLVL=5
p='printenv SHLVL'
for script in "$p" ":; $p" ": && $p" "$p; :" "exec $p" "exec -a x $p; :" "f() { exec $p; }; f" \
  "eval 'exec $p'" "$p > /dev/stderr" "trap : EXIT; $p" "trap : EXIT; exec $p" "f() { $p; }; f"; do
  echo "$("$BASH" -c "$script" 2>&1) $script"
done
echo "$p" > script; "$BASH" ./script
echo "exec $p" > script; "$BASH" ./script
"$BASH" -c "exec \"\$BASH\" -c 'echo \$SHLVL'"
"$BASH" -c 'exec -c env'
## STDOUT:
5 printenv SHLVL
5 :; printenv SHLVL
5 : && printenv SHLVL
6 printenv SHLVL; :
5 exec printenv SHLVL
5 exec -a x printenv SHLVL; :
5 f() { exec printenv SHLVL; }; f
5 eval 'exec printenv SHLVL'
6 printenv SHLVL > /dev/stderr
6 trap : EXIT; printenv SHLVL
5 trap : EXIT; exec printenv SHLVL
6 f() { printenv SHLVL; }; f
6
5
6
## END

#### a program at the end of a subshell counts as one in its place
SHLVL=6
(printenv SHLVL); (:; printenv SHLVL); (: && printenv SHLVL); (printenv SHLVL 2>&1)
(:; printenv SHLVL 2>&1); (: & printenv SHLVL)
(printenv SHLVL; :); ({ printenv SHLVL; }); (! printenv SHLVL); (trap : EXIT; printenv SHLVL)
(printenv SHLVL) | cat; (printenv SHLVL) & wait
echo substitution $(printenv SHLVL) $(:; printenv SHLVL) $(printenv SHLVL 2>&1) $(printenv SHLVL | cat)
cat <(printenv SHLVL) <(:; printenv SHLVL 2>&1)
echo $SHLVL
## STDOUT:
5
5
5
5
6
6
6
6
6
6
5
5
substitution 5 5 6 6
5
5
6
## END

#### a program in the background counts as in the place of a shell, and one in a pipeline does not
SHLVL=6
printenv SHLVL & wait
printenv SHLVL 2>&1 & wait
SHLVL=9 printenv SHLVL & wait
: && printenv SHLVL & wait
{ printenv SHLVL; } & wait
printenv SHLVL | cat
: | printenv SHLVL
coproc printenv SHLVL; cat <&"${COPROC[0]}"
## STDOUT:
5
5
8
6
6
6
6
5
## END

#### a program in a substitution counts as one in the place of a shell, but not within a pipeline
SHLVL=6
: | echo $(printenv SHLVL); echo $(printenv SHLVL) | cat; { echo $(printenv SHLVL); } | cat
f() { echo $(:; printenv SHLVL); }; f | cat; : | echo $(echo $(printenv SHLVL)); : | cat <(printenv SHLVL)
(echo $(printenv SHLVL) | cat); echo $(echo $(printenv SHLVL) | cat)
(unset SHLVL; : | echo "[$(printenv SHLVL)]")
echo parentheses or the background
(echo $(printenv SHLVL)) | cat; : | { (echo $(printenv SHLVL)); }; : | echo $( (printenv SHLVL) )
: | { echo $(printenv SHLVL) & wait; }; echo $(printenv SHLVL) & wait; : | echo $(exec printenv SHLVL)
## STDOUT:
6
6
6
6
6
6
6
6
[]
parentheses or the background
5
5
5
5
5
5
## END

#### exec counts as below the shell only in parentheses
SHLVL=6
(exec printenv SHLVL); (exec printenv SHLVL) | cat; (exec printenv SHLVL) & wait
(echo $(exec printenv SHLVL)); (f() { exec printenv SHLVL; }; f); cat <(exec printenv SHLVL)
echo $(exec printenv SHLVL); exec printenv SHLVL | cat; : | exec printenv SHLVL
exec printenv SHLVL & wait
{ exec printenv SHLVL; } | cat; (exec printenv SHLVL | cat); (exec printenv SHLVL & wait)
## STDOUT:
6
6
6
6
6
5
5
5
5
5
5
5
5
## END

#### a level that is no number, or none, is 0 for exec
for change in 'SHLVL=abc' 'SHLVL=' 'SHLVL=0' 'SHLVL=-4' 'SHLVL=1' 'SHLVL=010' 'SHLVL=" 7 "' 'unset SHLVL' \
  'export -n SHLVL; SHLVL=3' 'declare -i SHLVL=5+5' 'SHLVL=3; readonly SHLVL'; do
  echo "$("$BASH" -c "$change; exec printenv SHLVL" 2> /dev/null) $change"
done
"$BASH" -c 'SHLVL=9 exec printenv SHLVL'
"$BASH" -c 'f() { local SHLVL=20; exec printenv SHLVL; }; f'
"$BASH" -c 'f() { local SHLVL; exec printenv SHLVL; }; f'
## STDOUT:
0 SHLVL=abc
0 SHLVL=
0 SHLVL=0
0 SHLVL=-4
0 SHLVL=1
9 SHLVL=010
6 SHLVL=" 7 "
0 unset SHLVL
2 export -n SHLVL; SHLVL=3
9 declare -i SHLVL=5+5
3 SHLVL=3; readonly SHLVL
8
19
0
## END

#### the level stays what it was where exec fails
shopt -s execfail
SHLVL=6; : > file
exec ./file 2> /dev/null; echo $? $SHLVL
exec ./none 2> /dev/null; echo $? $SHLVL
printenv SHLVL; :
## STDOUT:
126 6
127 6
6
## END

#### a change of the level, or of what is exported, reaches the next program in a substitution
p() { echo $1 $(printenv SHLVL) $(printenv X) $(printenv SHLVL); }
export X=x
SHLVL=6; p set
SHLVL=7; p changed
export -n SHLVL; p unexported
SHLVL=8; p changed-unexported
SHLVL=9 p in-front
p after
echo in-front-of-it $(SHLVL=20 printenv SHLVL) $(printenv SHLVL)
f() { local SHLVL=30; p local; SHLVL=31; p local-changed; unset SHLVL; p local-unset; }; f
p after-local
f() { local SHLVL; p local-without-value; }; f
X=y; p other
X=z p other-in-front
export SHLVL; p exported
export -n X; p other-unexported
unset SHLVL; p unset
SHLVL=3; p set-again
unset SHLVL; export SHLVL=12; p scalar
printenv SHLVL; p below
readonly SHLVL; p readonly
## STDOUT:
set 5 x 5
changed 6 x 6
unexported 6 x 6
changed-unexported 7 x 7
in-front 8 x 8
after 7 x 7
in-front-of-it 19 7
local 29 x 29
local-changed 30 x 30
local-unset 0 x 0
after-local 7 x 7
local-without-value 0 x 0
other 7 y 7
other-in-front 7 z 7
exported 7 y 7
other-unexported 7 7
unset 0 0
set-again 2 2
scalar 11 11
12
below 11 11
readonly 12 12
## END

#### an exported function reaches a program in a substitution as it is then
SHLVL=6
f() { echo one; }
p() { echo $("$BASH" -c 'f; echo $SHLVL' 2> /dev/null); }
p; export -f f; p
f() { echo two; }; p
export -fn f; p; SHLVL=8; p
## STDOUT:
7
one 7
two 7
7
9
## END
