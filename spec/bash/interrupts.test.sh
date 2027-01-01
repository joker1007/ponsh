# What the interrupt key and the quit key do to a script, and to what it has started.

#### an interrupt is for the program that runs, which may make something else of it
(sleep 0.2; kill -INT $$) & sleep 0.5; echo after $?
"$BASH" -c '(sleep 0.2; kill -INT $$) & sleep 0.5'; echo $?
"$BASH" -c '(sleep 0.2; kill -INT $$) & sh -c "sleep 0.5; exit 130"; echo after $?'
trap 'echo int' INT; trap - INT
(sleep 0.2; kill -INT $$) & sleep 0.5; echo after $?
## STDOUT:
after 0
0
after 130
after 0
## END

#### a program that dies of the interrupt takes the script along
dies='sh -c "sleep 0.5; kill -INT \$\$"'
for command in "$dies" "! $dies" "if $dies; then :; fi" "$dies || echo or" ": | $dies" \
  "(exec $dies)" "f() { $dies; }; f" "eval '$dies'" ". /dev/stdin <<< '$dies'" \
  "trap 'echo err' ERR; $dies"; do
  "$BASH" -c "(sleep 0.2; kill -INT \$\$) & $command; echo after"
  echo $?
done
## STDOUT:
130
130
130
130
130
130
130
130
130
130
## END

#### without the interrupt the script goes on after such a program
sh -c 'kill -INT $$'; echo after $?
## STDOUT:
after 130
## END

#### of a pipeline the process counts that ends last, wherever it stands
dies='sh -c "sleep 0.5; kill -INT \$\$"'
for command in "$dies | :" "$dies | sleep 0.1" ": | $dies | :" "set -o pipefail; $dies | :" \
  "trap 'echo ex' EXIT; $dies | :" "shopt -s lastpipe; $dies | :" "while :; do $dies | :; done" \
  "$dies | sleep 0.9" "sleep 0.9 | $dies" "$dies | sleep 0.9 | $dies" "sleep 0.9 | $dies | :" \
  "trap 'echo ex' EXIT; sleep 0.9 | $dies"; do
  "$BASH" -c "(sleep 0.2; kill -INT \$\$) & $command; echo after \$?"
  echo $?
done
## STDOUT:
130
130
130
130
ex
130
130
130
after 0
0
after 130
0
after 130
0
after 0
0
after 130
ex
0
## END

#### a process that only reads the others ends after them
dies='sh -c "sleep 0.5; kill -INT \$\$"'
"$BASH" -c "(sleep 0.2; kill -INT \$\$) & $dies | cat; echo after \$?"; echo $?
"$BASH" -c "set -o pipefail; (sleep 0.2; kill -INT \$\$) & $dies | cat; echo after \$?"; echo $?
"$BASH" -c "trap 'echo ex' EXIT; (sleep 0.2; kill -INT \$\$) & $dies | cat; echo after \$?"; echo $?
"$BASH" -c "(sleep 0.2; kill -INT \$\$) & sleep 0.5 | cat; echo after \$?"; echo $?
## STDOUT:
after 0
0
after 130
0
after 0
ex
0
after 0
0
## END

#### whatever runs the program, the script goes on if that does
echo 'sleep 0.5; echo in' > file
for command in 'f() { sleep 0.5; echo in; }; f' '(sleep 0.5; echo in)' '{ sleep 0.5; echo in; }' \
  '. ./file' 'eval "sleep 0.5; echo in"' 'if sleep 0.5; then echo in; fi' \
  'while sleep 0.5; do echo in; break; done' 'command sleep 0.5; echo in' \
  '{ sleep 0.5; echo in; } | cat'; do
  "$BASH" -c "(sleep 0.2; kill -INT \$\$) & $command; echo after \$?"
done
## STDOUT:
in
after 0
in
after 0
in
after 0
in
after 0
in
after 0
in
after 0
in
after 0
in
after 0
in
after 0
## END

#### an interrupt ends at once what the shell itself does
mkfifo pipe
for command in 'while :; do :; done' 'x=$(echo); while :; do x=$(echo a); done' 'sleep 5 & wait' \
  'sleep 5 & wait $!' 'read x <> pipe' 'mapfile x <> pipe' ': < pipe' '. ./pipe' 'x=$(< pipe)' \
  'set -m; while :; do :; done' 'trap : INT; trap - INT; while :; do :; done'; do
  SECONDS=0
  "$BASH" -c "(sleep 0.2; kill -INT \$\$) > /dev/null & { $command; } > /dev/null; echo after"
  echo $? $((SECONDS >= 4))
done
## STDOUT:
130 0
130 0
130 0
130 0
130 0
130 0
130 0
130 0
130 0
130 0
130 0
## END

#### an interrupt during a command substitution ends the script when that is over
for command in 'x=$(sleep 0.5; echo in >&2)' 'x=$(sh -c "sleep 0.5; echo in >&2")' \
  'echo $(sleep 0.5; echo in >&2)' 'set -m; x=$(sleep 0.5; echo in >&2)' \
  'x=$(echo $(sleep 0.5; echo in >&2))' 'trap "echo ex" EXIT; x=$(sh -c "sleep 0.5; echo in >&2")'; do
  "$BASH" -c "(sleep 0.2; kill -INT \$\$) & $command; echo after" 2>&1
  echo $?
done
## STDOUT:
in
130
in
130
in
130
in
130
in
130
in
ex
130
## END

#### a substitution that has closed its output is as any other program
"$BASH" -c '(sleep 0.2; kill -INT $$) & x=$(exec >&-; sleep 0.5); echo after $?'; echo $?
"$BASH" -c '(sleep 0.2; kill -INT $$) & x=$(sh -c "exec >&-; sleep 0.5"); echo after $?'; echo $?
"$BASH" -c '(sleep 0.2; kill -INT $$) & x=$(sh -c "exec >&-; sleep 0.5; kill -INT \$\$"); echo after $?'
echo $?
## STDOUT:
after 0
0
after 0
0
130
## END

#### a subshell takes an interrupt as the script does
( (sleep 0.2; kill -INT $(< pid)) & echo $BASHPID > pid; sleep 0.5; echo in); echo $?
( (sleep 0.2; kill -INT $(< pid)) & echo $BASHPID > pid; while :; do :; done; echo in); echo $?
## STDOUT:
in
0
130
## END

#### an interrupt during the trap EXIT is for the program that runs there
"$BASH" -c 'trap "(sleep 0.2; kill -INT \$\$) & sleep 0.5; echo ex" EXIT; echo a'; echo $?
"$BASH" -c 'trap "(sleep 0.2; kill -INT \$\$) & while :; do :; done; echo ex" EXIT; echo a'; echo $?
## STDOUT:
a
ex
0
a
130
## END

#### another signal still ends the script at once
"$BASH" -c '(sleep 0.2; kill -INT $$; sleep 0.1; kill -TERM $$) > /dev/null & sleep 5 > /dev/null; echo after'
echo $?
## STDOUT:
143
## END

#### a program at the end of -c takes the place of the shell
pid='sh -c "echo \$\$"'
same() {
  local out
  out=$("$BASH" -c "echo \$\$; $1" | uniq | wc -l)
  echo $((out == 1))
}
same "$pid"
same "$pid;"
same "A=1 $pid"
same "sleep 0 & wait; $pid"
same "trap '' INT; $pid"
echo --
same "$pid & wait"
same ": && $pid"
same "sleep 0 & $pid"
same "trap : EXIT; $pid"
same "trap : INT; $pid"
same "if :; then $pid; fi"
same "{ $pid; }"
same "$pid 2> /dev/null"
echo --
"$BASH" -c 'cd / && test "$PWD" = / && sh -c "kill -INT \$\$"; echo after' 
"$BASH" -c 'cd / && sh -c "kill -TERM \$\$"'; echo $?
"$BASH" -c 'false && sh -c "echo no"'; echo $?
printf 'a\nb\nc\n' | "$BASH" -c 'read x; cat'
## STDOUT:
1
1
1
1
1
--
0
0
0
0
0
0
0
0
--
after
143
1
b
c
## END
