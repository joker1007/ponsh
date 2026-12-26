## dialect: bash

# Indexed and associative arrays.

#### indexed array literal, length and elements
a=(x 'y z' w)
echo "${#a[@]} ${a[0]} ${a[1]} ${a[-1]}"
## stdout: 3 x y z w

#### a bare array name means element zero
a=(first second)
echo "$a"
## stdout: first

#### quoted at-sign expansion keeps elements
a=('a b' c)
for x in "${a[@]}"; do echo "<$x>"; done
## STDOUT:
<a b>
<c>
## END

#### append and assign by index
a=(1)
a+=(2 3)
a[5]=6
echo "${a[@]} | ${!a[@]}"
## stdout: 1 2 3 6 | 0 1 2 5

#### slicing
a=(a b c d e)
echo "${a[@]:1:2} | ${a[@]: -2}"
## stdout: b c | d e

#### unset an element leaves a hole
a=(a b c)
unset 'a[1]'
echo "${#a[@]} ${a[@]}"
## stdout: 2 a c

#### associative array
declare -A m=([one]=1 [two]=2)
m[three]=3
echo "${m[two]} ${#m[@]}"
for k in one two three; do printf '%s=%s ' "$k" "${m[$k]}"; done; echo
## STDOUT:
2 3
one=1 two=2 three=3 
## END

#### arithmetic on array elements
a=(1 2 3)
(( a[1] += 10 ))
echo "${a[1]} $(( a[0] + a[2] ))"
## stdout: 12 4

#### read into an array
read -ra words <<< 'a b  c'
echo "${#words[@]}:${words[2]}"
## stdout: 3:c

#### mapfile reads lines
mapfile -t lines < <(printf 'x\ny\n')
echo "${#lines[@]} ${lines[1]}"
## stdout: 2 y
