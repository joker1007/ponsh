# Field splitting and pathname expansion (POSIX 2.6.5, 2.6.6).

#### unquoted expansion splits on whitespace
x=' a  b	c '
set -- $x
echo "$#:$1:$2:$3"
## stdout: 3:a:b:c

#### non-whitespace IFS delimits empty fields
IFS=:
x='a::b:'
set -- $x
echo "$#:$1:$2:$3"
## stdout: 3:a::b

#### mixed whitespace and non-whitespace IFS
IFS=' ,'
x='a , b,,c'
set -- $x
echo "$#:$1:$2:$3:$4"
## stdout: 4:a:b::c

#### empty IFS disables splitting
IFS=
x='a b'
set -- $x
echo "$#"
## stdout: 1

#### quoted expansion is never split
x='a b'
set -- "$x"
echo "$#"
## stdout: 1

#### unquoted empty expansion disappears
e=
set -- $e a $e
echo "$#"
## stdout: 1

#### glob matches files in sorted order
touch b.txt a.txt c.log
echo *.txt
## stdout: a.txt b.txt

#### glob without a match stays literal
echo *.none
## stdout: *.none

#### question mark and bracket patterns
touch a1 a2 b1
echo a? [ab]1 [!a]1
## stdout: a1 a2 a1 b1 b1

#### glob skips dotfiles unless the dot is explicit
touch .hidden shown
echo * .h*
## stdout: shown .hidden

#### quoting disables globbing
touch a.txt
echo '*.txt' "*.txt"
## stdout: *.txt *.txt

#### set -f disables globbing
touch a.txt
set -f
echo *.txt
## stdout: *.txt
