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
