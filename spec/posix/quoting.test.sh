# Quoting and quote removal (POSIX 2.2).

#### single quotes keep everything literal
echo 'a  b $HOME \n "x"'
## stdout: a  b $HOME \n "x"

#### double quotes expand parameters and keep spaces
x='1  2'
echo "<$x>"
## stdout: <1  2>

#### backslash escapes one character
echo a\ \ b \$x \\
## stdout: a  b $x \

#### backslash in double quotes escapes only special characters
echo "\$ \" \\ \a"
## stdout: $ " \ \a

#### adjacent quoted parts join into one word
set -- 'a'"b"c\ d
echo "$#:$1"
## stdout: 1:abc d

#### empty quotes make an empty argument
set -- '' "" a
echo $#
## stdout: 3

#### backslash newline continues a line
echo a\
b
## stdout: ab
