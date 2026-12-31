#### what read leaves in a pipe is for the next reader
for i in {1..60}; do echo "line $i"; done | {
  for i in {1..20}; do read -r x; done; echo "$x"
  head -c 8; read -r x; echo "$x"
  ( read -r x; echo "sub $x" ); read -r x; echo "$x"
  echo "$(read -r x; echo "in $x")"; read -r x; echo "$x"
  while read -r x; do [ "$x" = 'line 40' ] && break; done; cat | head -n 1
}
## STDOUT:
line 20
line 21
line 22
sub line 23
line 24
in line 25
line 26
line 41
## END

#### programs within the loop get what follows its line
for i in {1..40}; do echo "a longer line than most: $i"; done |
  while read -r x; do case $x in *:\ 3[0-3]) echo "$x"; head -n 0; sed -n 1q;; *39) cat;; esac; done
## STDOUT:
a longer line than most: 30
## END

#### lines of all lengths, with and without an end
gen() { local n line; for n in 0 1 15 16 17 100 4095 4096 4097 9000 65535 70000; do printf -v line '%*s' "$n" ''; printf '%s\n' "${line// /x}"; done; printf 'no end'; }
gen | { while read -r x; do printf '%s ' "${#x}"; done; echo "[$x]"; }
## STDOUT:
0 1 15 16 17 100 4095 4096 4097 9000 65535 70000 [no end]
## END

#### backslashes, line continuations and NUL
printf 'a long enough beginning\none \\\ntwo\\ three \\a\nx\0y\0z of the third line\nlast\n' | {
  read x; read x; echo "<$x>"; read x; echo "<$x>"; cat; }
printf 'a long enough beginning\none \\\ntwo\n' | { read x; read -r x; echo "<$x>"; cat; }
## STDOUT:
<one two three a>
<xyz of the third line>
last
<one \>
two
## END

#### a delimiter, a count and an exact count
export LC_ALL=C.UTF-8
printf 'the first part of it;second;あいうえお;tail of it all\nnext\n' | {
  read -rd ';' x; echo "$x"; read -rd ';' x; echo "$x"
  read -rn 2 x; echo "$x"; read -rn 9 -d ';' x; echo "$x"
  read -rN 4 x; echo "$x"; read -rn 3 x; echo "[$x]"; read -rN 20 x; echo "[$x]"; }
printf 'a line that is long enough\nabcdef\n' | { read -r x; read -rn 0 x; echo "$? [$x]"; read -rn 6 x; echo "$x"; read -r x; echo "$? [$x]"; }
printf 'zero\0delimited words of some length\0rest' | { read -rd '' x; echo "$x"; read -rd '' x; echo "$x"; cat; echo; }
## STDOUT:
the first part of it
second
あい
うえお
tail
[of]
[ it all
next
]
0 []
abcdef
0 []
zero
delimited words of some length
rest
## END

#### bytes that are no characters do not make a count read on
export LC_ALL=C.UTF-8
printf 'something long to begin with\n\xe3a\xe3\x81bcdefgh\n' | { read -r x; for i in 1 2 3; do read -rn 1 x; printf %s "$x" | od -An -tx1; done; cat; }
## STDOUT:
 e3 61
 e3 81 62
 63
defgh
## END

#### a writer that takes its time, in the middle of a line too
{ printf 'a first line that is long\nsec'; sleep 0.05; printf 'ond li'; sleep 0.05; printf 'ne\n\n'; sleep 0.05; printf 'third'; } |
  { while read -r x; do echo "[$x]"; done; echo "end [$x]"; }
## STDOUT:
[a first line that is long]
[second line]
[]
end [third]
## END

#### time that runs out keeps what came
{ printf 'a first line that is long\nbeginning of a line'; sleep 0.6; printf ' and its end\n'; } |
  { read -r x; read -rt 0.2 x; echo "$? [$x]"; read -rt 0; echo $?; read -rt 5 x; echo "$? [$x]"; read -rt 5 x; echo "$? [$x]"; }
## STDOUT:
142 [beginning of a line]
1
0 [and its end]
1 []
## END

#### -u, -a, names and IFS
while IFS=: read -ru 7 a b c; do echo "$a|$b|$c"; done 7< <(printf 'one:two:three:four and more\n:x:\nlast:line of the pipe\n')
printf 'some words to be split\nand  others  here\n' | while read -ra x; do echo "${#x[@]} ${x[*]}"; done
## STDOUT:
one|two|three:four and more
|x|
last|line of the pipe|
5 some words to be split
3 and others here
## END

#### loops within loops and functions read from pipes of their own
f() { local y; while read -r y; do printf '%s,' "$y"; done < <(printf 'inner line %s of many\n' "$1" 2); echo; }
printf 'outer line %s of many\n' 1 2 3 | while read -r x; do echo "$x"; f "${x//[!0-9]}"; done
## STDOUT:
outer line 1 of many
inner line 1 of many,inner line 2 of many,
outer line 2 of many
inner line 2 of many,inner line 2 of many,
outer line 3 of many
inner line 3 of many,inner line 2 of many,
## END

#### the number of a new descriptor does not depend on what was read
printf 'a line of some length %s\n' 1 2 3 | while read -r x; do exec {fd}</dev/null; echo "$fd"; exec {fd}<&-; done
printf 'a line of some length %s\n' 1 2 3 | { read -r x; exec 50>&1 51>&1 52>&1; echo a >&50; while read -r x; do echo "$x" >&51; done; exec 50>&-; echo b >&52; }
## STDOUT:
10
10
10
a
a line of some length 2
a line of some length 3
b
## END

#### mapfile with a count, and select
printf 'item number %s\n' {1..9} | { mapfile -t -n 3 a; echo "${a[*]}"; mapfile -t -s 1 -n 2 a; echo "${a[*]}"; mapfile -t -C 'read -r y; echo "$y" #' -c 1 -n 1 a; cat; }
printf '%s\n' 'no such answer at all' 2 rest | { select x in a b; do [ "$x" ] && break; done 2>/dev/null; echo "$x"; cat; }
## STDOUT:
item number 1 item number 2 item number 3
item number 5 item number 6
item number 8
item number 9
b
rest
## END

#### a trap reads from the same pipe while read waits for more
trap 'read -r y; echo "trap [$y]"' USR1
mkfifo fifo; { printf 'a line that is long enough\n'; sleep 0.2; kill -USR1 $$; sleep 0.2; printf 'one of the lines\nanother of the lines\n'; } >fifo &
{ read -r x; echo "$x"; read -r x; echo "[$x]"; } <fifo; wait
## STDOUT:
a line that is long enough
trap [one of the lines]
[another of the lines]
## END

#### processes that share a pipe of one-byte tokens get one each
mkfifo fifo; exec 9<>fifo; rm fifo; printf '\n\n\n' >&9
for i in {1..12}; do { for j in 1 2 3 4 5; do read -ru 9 x; echo >>count; echo >&9; done; } & done; wait
wc -l <count | tr -d ' '; n=0; while read -rt 0.1 -u 9 x; do ((++n)); done; echo "$n"
## STDOUT:
60
3
## END

#### tokens of several lengths in a pipe that is open for both ways
mkfifo fifo; exec 9<>fifo; rm fifo; for i in 1 22 333333; do echo $i >&9; done
for i in {1..12}; do { for j in {1..60}; do read -t 20 -ru 9 x
  case $((RANDOM % 3)) in 0) echo 1;; 1) echo 22;; *) echo 333333;; esac >&9; done; } & done; wait
for i in 1 2 3; do read -t 20 -ru 9 x && echo got; done; read -t 0 -u 9 || echo none
## STDOUT:
got
got
got
none
## END

#### readers that share a pipe get all of its lines
{ for i in {1..5000}; do echo job; echo 'a longer job name'; done; } |
  { for w in 1 2 3 4; do { n=0; while read -r x; do n=$((n + 1)); done; echo $n >>out; } & done; wait; }
t=0; while read -r n; do ((t += n)); done <out; echo $t
## STDOUT:
10000
## END

#### tokens without an end are taken whole by an exact count
mkfifo fifo; exec 9<>fifo; rm fifo; printf 'tokentoken' >&9
for i in {1..8}; do { for j in {1..50}; do read -t 20 -rN 5 -u 9 x; [ "$x" = token ] || echo "bad $x"; printf token >&9; done; } & done; wait
for i in 1 2; do read -t 20 -rN 5 -u 9 x; echo "$x"; done
## STDOUT:
token
token
## END

#### an exact count is one of characters, and time may run out before it
export LC_ALL=C.UTF-8
{ printf 'あbい\nうabc'; sleep 0.1; printf 'def'; sleep 1; printf ghi; } | {
  read -rN 2 x; echo "$x"; read -rN 3 x; echo "$x"; read -rN 5 x; echo "$x"
  read -t 0.3 -rN 9 x; echo "$? [$x]"; cat; echo; }
printf 'a\\bc\\\ndefgh' | { read -N 5 x; echo "$x"; cat; echo; }
## STDOUT:
あb
い
う
abcde
142 [f]
ghi
abcde
fgh
## END

#### lines that are short and long by turns
for i in {1..30}; do echo; echo x; echo 'a line that is much longer'; echo 'and one more'; done | {
  n=0; while read -r x; do n=$((n + ${#x})); done; echo $n; }
## STDOUT:
1170
## END

#### functions that read a line for a substitution, and what follows them
f() { local l; read -r l; echo "$l"; }; g() { local a b; read -r a; b=$(f); echo "$a,$b"; }
h() { local l; while read -r l; do echo "<$l>"; case $l in *3) return 5;; esac; done; }
for i in {1..60}; do echo "a line of some length $i"; done | {
  a=$(f); b=$(f); read -r c; echo "$a; $b; $c"; echo "$(g) $(g)"; x=$(echo; f; f); echo "$x"
  for i in {1..12}; do a=$(f); read -r b; c=$(g); done; echo "$a; $b; $c"
  while read -r a; do b=$(f); (f); head -n 0; [[ $a = *58 ]] && break; done; echo "$a; $b"; cat; }
for i in {1..5}; do printf '%0300d\n' $i; done | { x=$(h); echo "$? ${#x}"; y=$(f); echo "${y: -2}"; cat | wc -c | tr -d ' '; }
## STDOUT:
a line of some length 1; a line of some length 2; a line of some length 3
a line of some length 4,a line of some length 5 a line of some length 6,a line of some length 7

a line of some length 8
a line of some length 9
a line of some length 54; a line of some length 55; a line of some length 56,a line of some length 57
a line of some length 60
a line of some length 58; a line of some length 59
5 908
04
301
## END
