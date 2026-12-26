# Redirection, pipelines and command substitution (POSIX 2.6.3, 2.7, 2.9.2).

#### output redirection truncates and append adds
echo one > f; echo two > f; echo three >> f
cat f
## STDOUT:
two
three
## END

#### input redirection
printf 'a\nb\n' > f
while read -r line; do echo "<$line>"; done < f
## STDOUT:
<a>
<b>
## END

#### stderr can be redirected to stdout
{ echo out; echo err >&2; } 2>&1 | sort
## STDOUT:
err
out
## END

#### redirection order matters
{ echo err >&2; } 2>&1 >/dev/null | cat
## stdout: err

#### here-document expands parameters
x=world
cat <<EOF
hello $x
$((1 + 1))
EOF
## STDOUT:
hello world
2
## END

#### quoted here-document delimiter disables expansion
cat <<'EOF'
$x $(echo no)
EOF
## stdout: $x $(echo no)

#### here-document with tab stripping
cat <<-EOF
	indented
	EOF
## stdout: indented

#### pipeline status is that of the last command
false | true; echo $?
true | false; echo $?
## STDOUT:
0
1
## END

#### pipeline connects several commands
printf '3\n1\n2\n' | sort | head -n 2 | tr '\n' ' '; echo
## STDOUT:
1 2 
## END

#### command substitution strips trailing newlines only
x=$(printf 'a\n\nb\n\n\n')
echo "<$x>"
## STDOUT:
<a

b>
## END

#### command substitution nests
echo "$(echo "$(echo inner)" outer)"
## stdout: inner outer

#### unquoted command substitution is split
set -- $(echo a b c)
echo $#
## stdout: 3

#### command substitution runs in a subshell
x=1
y=$(x=2; echo "$x")
echo "$x $y"
## stdout: 1 2

#### file descriptor duplication and closing
exec 3>f
echo via-three >&3
exec 3>&-
cat f
## stdout: via-three
