# Arithmetic expansion (POSIX 2.6.4).

#### basic operators and precedence
echo $((1 + 2 * 3)) $(((1 + 2) * 3)) $((7 / 2)) $((7 % 3)) $((-7 / 2))
## stdout: 7 9 3 1 -3

#### variables with and without dollar
x=5
echo $((x + 1)) $(($x * 2))
## stdout: 6 10

#### comparison and logical operators
echo $((1 < 2)) $((2 <= 1)) $((1 == 1)) $((1 != 1)) $((1 && 0)) $((1 || 0)) $((!5))
## stdout: 1 0 1 0 0 1 0

#### bitwise operators
echo $((6 & 3)) $((6 | 3)) $((6 ^ 3)) $((~0)) $((1 << 4)) $((256 >> 2))
## stdout: 2 7 5 -1 16 64

#### ternary operator
echo $((1 ? 10 : 20)) $((0 ? 10 : 20))
## stdout: 10 20

#### assignment inside arithmetic
x=1
echo $((x = x + 4)) $((x += 2)) "$x"
## stdout: 5 7 7

#### octal and hexadecimal constants
echo $((010)) $((0x1f))
## stdout: 8 31

#### unset variable counts as zero
unset u
echo $((u + 1))
## stdout: 1
