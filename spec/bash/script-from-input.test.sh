# A script that is read from the standard input, which its commands read from as well. Where it is
# a file, bash forgets for some of them to put the position of the file right; those are only run
# from a pipe here, and from a file in crates/ponsh/tests/script_input.rs.

#### read gets the line behind its own
printf '%s\n' 'read x' hello 'echo "[$x]"' | "$BASH"
printf '%s\n' 'read x' hello 'echo "[$x]"' > script; "$BASH" < script
"$BASH" -s a b <<'END'
read x; echo "<$x> $*"
hello
echo "[$x]"
END
"$BASH" <<< $'read x\nhello\necho "[$x]"'
"$BASH" < <(cat script)
cat script | "$BASH" /dev/stdin c
## STDOUT:
[hello]
[hello]
<hello> a b
[hello]
[hello]
[hello]
[hello]
## END

#### the line that a read is on is over first
run() { printf '%s\n' "$@" > script; "$BASH" < script; cat script | "$BASH"; }
run 'while read x; do' ' [ "$x" = end ] && break; echo "w $x"' 'done' a b end 'echo after'
run 'cat <<E; read x' 'body $x' E line 'echo "[$x]"'
run 'f() {' ' read x' ' echo "f $x $LINENO"' '}' 'f; f' one two 'echo "$LINENO"'
run 'read \' x '# a' 'echo "$x"' '' '# b' 'read y' '# c' 'echo "$y"'
run 'shopt -s expand_aliases' "alias r='read x' rr='read x" "echo \"in \$x\"'" r one 'echo "$x"' rr two 'echo "$x"'
run 'echo "a' 'b"; read x' "it's" 'echo "$x"' 'for ((i = 0;' ' i < 2; i++)); do read x; echo "$x"; done' '(' ')'
## STDOUT:
w a
w b
after
w a
w b
after
body 
[line]
body 
[line]
f one 3
f two 3
6
f one 3
f two 3
6
# a
# c
# a
# c
one
in two
two
one
in two
two
a
b
it's
(
)
a
b
it's
(
)
## END

#### whoever reads goes on where the script is
run() { printf '%s\n' "$@" > script; "$BASH" < script; cat script | "$BASH"; }
run '(read x; echo "sub $x")' one 'y=$(read x; echo "$x")' two 'echo "$y"' 'y=`read x; echo "$x"`' three 'echo "$y"'
run 'head -c 4; echo is' one 'read x < <(head -c 4)' two 'echo "$x"'
run 'sh -c "read x; echo sh \$x"' one 'sh -c "read x; echo \$x" | cat' two 'echo over'
run 'echo a; cat; echo b' 'echo c' 'echo d'
run 'exec cat' 'echo c' 'echo d'
run 'cat & wait' 'echo c'
run 'exec 3<&0' 'read x <&3' one 'echo "$x"'
run 'shopt -s lastpipe; echo p | read x' 'read y' one 'echo "$x $y"'
cat <(printf '%s\n' 'mapfile -tn 2 a' one two 'echo "${a[*]}"; mapfile a; echo "${#a[@]}"' x y z) | "$BASH"
run() { printf '%s\n' "$@" | "$BASH"; }
run 'exec {v}<&0; read x <&$v' two 'echo "$x"'
run 'trap "read x; echo \"E \$x\"" EXIT; read x' one 'echo "$x"; exit' two 'echo no'
## STDOUT:
sub one
two
three
sub one
two
three
one
is
two
one
is
two
sh one
two
over
sh one
two
over
a
echo c
echo d
b
a
echo c
echo d
b
echo c
echo d
echo c
echo d
c
c
one
one
p one
p one
one two
3
two
one
E two
## END

#### the rest is left for the next program
for end in 'exit 3' '${x?no}' 'fi' 'set -e; false' 'exec < /dev/null' 'exec <&-'; do
  printf '%s\n' 'echo a' "$end" 'echo rest' | { "$BASH" 2>/dev/null; echo "$?"; cat; }
done
printf '%s\n' 'if true; then' 'exit 4; fi' rest | { "$BASH"; echo "$?"; cat; }
## STDOUT:
a
3
echo rest
a
1
echo rest
a
2
echo rest
a
1
echo rest
a
0
echo rest
a
0
echo rest
4
rest
## END

#### a script that becomes another
printf '%s\n' 'echo new' 'read x' data 'echo "$x"' > other
printf '%s\n' 'echo old; exec < other; echo still' 'echo no' > script
"$BASH" < script; cat script | "$BASH"
printf '%s\n' 'exec 4<&0 < other; read x; exec <&4 4<&-; echo "$x"' 'read x < other' 'read y' here 'echo "$x $y"' > script
cat script | "$BASH"
## STDOUT:
old
still
new
data
old
still
new
data
echo new
echo new here
## END

#### the last line has no end
printf 'read x\nhello\necho "[$x]"' | "$BASH"
printf 'read x\nhello' | "$BASH"; echo "$?"
printf 'read x' | "$BASH"; echo "$?"
printf 'false\n\n# end' | "$BASH"; echo "$?"
printf 'echo a \\\n' | "$BASH"
## STDOUT:
[hello]
1
1
1
a
## END

#### the line that is waited for is not shown with set -v before it is there
printf '%s\n' 'set -v' 'read x' hello '# c' 'echo "[$x]"' 'if true' 'then :' fi | "$BASH" 2>&1
## STDOUT:
read x
# c
echo "[$x]"
[hello]
if true
then :
fi
## END

#### a text that is longer than what is read at once
{ printf 'x='; printf '%09000d\n' 0; echo 'echo "${#x}"; read y'; printf '%09000d\n' 0; echo 'echo "${#y}"'
  for ((i = 0; i < 2000; i++)); do echo ": $i; n=$((i + 1))"; done; echo 'read x; echo "$n $x"'; echo data; } > script
"$BASH" < script; cat script | "$BASH"
## STDOUT:
9000
9000
2000 data
9000
9000
2000 data
## END

#### a script that adds to itself
printf '%s\n' 'echo "echo more" >> script; echo first' > script; "$BASH" < script
## STDOUT:
first
more
## END

#### a word that goes on in the next line
printf '%s\n' 'if [[ b =~ ^(foo|' 'b)$ ]]; then echo no; fi; [[ $'"'foo\n'"' =~ ^(foo|' 'b)$ ]] && echo match' \
  "[[ b =~ 'a" "'|b ]]; echo \$?" 'read x' data 'echo "$x"' | "$BASH"
printf '%s\n' 'shopt -s extglob' 'case a in @(b|' 'c)|a) echo "a $((1 +' '2)) ${x:-' 'd}";; esac; read x' "it's" 'echo "$x"' | "$BASH"
## STDOUT:
0
data
a 3 
d
it's
## END

#### a line of other white space is a command
printf 'echo a\n \t\n\n\r\necho "$?"\n' | "$BASH" 2>/dev/null
printf 'set -e\n\f\necho no\n' | "$BASH" 2>/dev/null; echo "$?"
printf 'set -e\n\v# c\necho no\n' | "$BASH" 2>/dev/null; echo "$?"
## STDOUT:
a
127
127
127
## END

#### a comment behind a continued line, and lines that were looked at ahead
printf '%s\n' 'v=(a[1 \' "# it's" '2); read x' "it's" 'echo "${v[@]} $x $LINENO"' | "$BASH"
printf '%s\n' 'echo ${x:-$(: # it'"'"'s' ')}a' 'echo "$LINENO"' '' 'f() { echo "f $LINENO"; }' 'f; echo "$LINENO"' | "$BASH"
## STDOUT:
a[1 2 it's 4
a
3
f 5
6
## END
