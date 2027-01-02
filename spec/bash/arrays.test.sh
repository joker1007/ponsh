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

#### a compound assignment in an expression evaluates the subscript once
for operator in += -= '*=' /= %= '<<=' '>>=' '&=' ^= '|='; do
  x=(7 2 3); i=0; echo "$operator $((x[i++] $operator 5)) $i ${x[*]}"
done
for w in a b a; do ((count[j++] += 1)); done; echo "$j ${count[*]}"
declare -i n=5; i=0; ((n[i++] += 2)); declare -p n
declare -a none; i=0; ((none[i++] += 2)); declare -p none
declare -n r=x; x=(1 2 3); i=0; ((r[i++] += 5)); echo "$i ${x[*]}"
## STDOUT:
+= 12 1 12 2 3
-= 2 1 2 2 3
*= 35 1 35 2 3
/= 1 1 1 2 3
%= 2 1 2 2 3
<<= 224 1 224 2 3
>>= 0 1 0 2 3
&= 5 1 5 2 3
^= 2 1 2 2 3
|= 7 1 7 2 3
3 1 1 1
declare -ai n=([0]="7")
declare -a none=([0]="2")
1 6 2 3
## END

#### an increment in an expression evaluates the subscript once
try() { x=(1 2 3); y=(2 1 0); i=0; echo "$1: $(($1)) $i ${x[*]}"; }
for e in 'x[i++]++' '++x[i++]' 'x[i++]--' '--x[i++]' 'x[i+=1]++' 'x[y[i++]]++' 'x[x[i++]]++' \
  'x[-i++ - 1]++' 'x[i++]++ + x[i++]' 'x[i++]++, x[i++]++' '1 ? x[i++]++ : x[i++]--' \
  '0 ? x[i++]++ : x[i++]--' '0 && x[i++]++' '1 || x[i++]++' '1 && x[i++]++' 'x[9 + i++]++'
do
  try "$e"
done
x=(1 2 3); i=0; let 'x[i++]++'; echo "$i ${x[*]}"
for ((x[i++]++; x[i++]++ < 0; )); do :; done; echo "$i ${x[*]}"
[[ x[i=0,i++]++ -eq 2 ]]; echo "$? $i ${x[*]}"
s=abcdef; i=0; echo "${s:x[i++]++:x[i++]--} $i ${x[*]}"
i=0; echo "${x[y[i++]++]} $i ${y[*]}"
i=0; declare -i n='x[i++]++'; echo "$n $i ${x[*]}"
## STDOUT:
x[i++]++: 1 1 2 2 3
++x[i++]: 2 1 2 2 3
x[i++]--: 1 1 0 2 3
--x[i++]: 0 1 0 2 3
x[i+=1]++: 2 1 1 3 3
x[y[i++]]++: 3 1 1 2 4
x[x[i++]]++: 2 1 1 3 3
x[-i++ - 1]++: 3 1 1 2 4
x[i++]++ + x[i++]: 3 2 2 2 3
x[i++]++, x[i++]++: 2 2 2 3 3
1 ? x[i++]++ : x[i++]--: 1 1 2 2 3
0 ? x[i++]++ : x[i++]--: 1 1 0 2 3
0 && x[i++]++: 0 0 1 2 3
1 || x[i++]++: 1 0 1 2 3
1 && x[i++]++: 1 1 2 2 3
x[9 + i++]++: 0 1 1 2 3 1
1 2 2 3
3 2 3 4
0 1 3 3 4
def 2 4 2 4
4 1 3 1 0
4 1 5 2 4
## END

#### the subscript of a compound assignment comes before the value
try() { x=(1 2 3); i=0; echo "$1: $(($1)) $i ${x[*]}"; }
for e in 'x[i++] += i' 'x[i] += i++' 'x[i++] = i' 'x[i] = i++' 'x[i] = (i = 2)' 'x[i] += (i = 2)' \
  'x[i++] += x[i++]' 'x[i++] += x[i++] += x[i++]' 'x[i++] = x[i++] = x[i++]' 'x[0] += x[0] = 9' \
  'x[x[0]] += x[0] = 7' 'x[-1] += x[5] = 1' 'x[-1] = x[5] = 1'
do
  try "$e"
done
## STDOUT:
x[i++] += i: 2 1 2 2 3
x[i] += i++: 1 1 1 2 3
x[i++] = i: 0 1 0 2 3
x[i] = i++: 0 1 1 0 3
x[i] = (i = 2): 2 2 1 2 2
x[i] += (i = 2): 3 2 3 2 3
x[i++] += x[i++]: 3 2 3 2 3
x[i++] += x[i++] += x[i++]: 6 3 6 5 3
x[i++] = x[i++] = x[i++]: 1 3 1 1 1
x[0] += x[0] = 9: 10 0 10 2 3
x[x[0]] += x[0] = 7: 9 0 7 9 3
x[-1] += x[5] = 1: 4 0 1 2 4 1
x[-1] = x[5] = 1: 1 0 1 2 3 1
## END

#### what an expression changed before its error stays
x=(1 2 3); i=0
for e in 'x[i++] += 1 / 0' 'x[i++] /= 0' 'x[i++] %= 0' 'x[0]++, x[i++] += 1 / 0'; do
  let "$e" 2> /dev/null; echo "$? $i ${x[*]}"
done
readonly x; ((x[i++] += 1)) 2> /dev/null; echo "$? $i ${x[*]}"
## STDOUT:
1 1 1 2 3
1 2 1 2 3
1 3 1 2 3
1 4 2 2 3
1 5 2 2 3
## END

#### keys of an associative array in compound assignments
declare -A h=([a b]=1); k='a b'; i=0
((h[$k]++, h[a b] += 2)); echo "${h[a b]}"
((h[i++]++, h[i++] += 5)); echo "${h[i++]} $i"
for k in '$x' '$(echo ran >&2)' "'" '"' '`' '\' @ '*'; do ((h[$k] += 2, h[$k]++)); echo "$k ${h[$k]}"; done
((h[$(echo ran >&2; echo c)] += 1)) 2>&1; ((h[$(echo ran >&2; echo c)]++)) 2>&1; echo "${h[c]}"
((h[a] += h[b] = 3)); echo "${h[a]} ${h[b]}"
declare -n r=h; ((r[i++] += 1)); echo "${h[i++]}"
## STDOUT:
4
6 0
$x 3
$(echo ran >&2) 3
' 3
" 3
` 3
\ 3
@ 3
* 3
ran
ran
2
3 3
7
## END

#### a subscript does not make the variable that it is for
echo "$((a[(a[1] = 5) && 1])) ${a[*]}"
echo "$((b[(b[1] = 5) && 1] += 2)) ${b[*]}"
echo "${c[c[1] = 5, 1]-unset} ${c[*]}"
[[ -v d[d[1]=5,1] ]]; echo "$? ${d[*]}"
declare -a e; echo "$((e[(e[1] = 5) && 1]))"; f=7; echo "$((f[(f[1] = 5) && 1]))"
## STDOUT:
0 5
2 2
unset 5
1 5
5
5
## END

#### a negative index counts from the last element when the subscript has been evaluated
a=(1 2); echo "${a[a[5] = 5, -1]}"; a[a[7]=7,-1]=x; echo "${a[*]}"
a=(1 2); ((a[a[5] = 5, -1]++)); echo "${a[*]}"; unset "a[a[9]=9,-1]"; echo "${a[*]}"
a=7; echo "$((a[a[5] = 5, -1] += 1)) ${a[*]}"
## STDOUT:
5
1 2 5 x
1 2 6
1 2 6
6 7 2 6
## END

#### read into an array
read -ra words <<< 'a b  c'
echo "${#words[@]}:${words[2]}"
## stdout: 3:c

#### mapfile reads lines
mapfile -t lines < <(printf 'x\ny\n')
echo "${#lines[@]} ${lines[1]}"
## stdout: 2 y

#### unset takes only element 0 of a variable that is no array
try() { unset "s[$1]" 2> /dev/null; echo "$1: $? $(declare -p s 2> /dev/null || echo gone)"; }
for e in 0 1 -1 -2 's=9' 's[3]=2,-1' 's[3]=2,-4' 's[3]=2,3' 's[3]=2,1' 's[3]=2,0' 's[0]=4,0'; do
  unset s; s=7; try "$e"
  unset s; declare -i s; try "$e"
done
f() { local s=7; try 's[3]=2,-1'; }; unset s; s=global; f; echo "$s"
unset s; s=7; declare -n r=s; unset 'r[s[3]=2,-1]' 2> /dev/null; echo "$? ${s[*]}"
## STDOUT:
0: 0 gone
0: 0 gone
1: 1 declare -- s="7"
1: 1 declare -i s
-1: 1 declare -- s="7"
-1: 1 declare -i s
-2: 1 declare -- s="7"
-2: 1 declare -i s
s=9: 1 declare -- s="9"
s=9: 1 declare -i s="9"
s[3]=2,-1: 1 declare -a s=([0]="7" [3]="2")
s[3]=2,-1: 1 declare -ai s=([3]="2")
s[3]=2,-4: 1 declare -a s=([0]="7" [3]="2")
s[3]=2,-4: 1 declare -ai s=([3]="2")
s[3]=2,3: 1 declare -a s=([0]="7" [3]="2")
s[3]=2,3: 1 declare -ai s=([3]="2")
s[3]=2,1: 1 declare -a s=([0]="7" [3]="2")
s[3]=2,1: 1 declare -ai s=([3]="2")
s[3]=2,0: 0 gone
s[3]=2,0: 0 gone
s[0]=4,0: 0 gone
s[0]=4,0: 0 gone
s[3]=2,-1: 1 declare -a s=([0]="7" [3]="2")
global
1 7 2
## END

#### unset with an empty subscript leaves a variable that is no array
s=7; unset 's[]'; echo "$? $(declare -p s)"
declare t; unset 't[]'; echo "$? $(declare -p t)"
## STDOUT:
0 declare -- s="7"
0 declare -- t
## END

#### unset of a reference to an element of a variable that is no array
for e in 0 1 -1 's[3]=2,-1' 's[3]=2,3' 's[3]=2,0' '$(echo ran >&2; echo 1)' '$(echo ran >&2; echo 0)'; do
  for with in =7 ''; do
    unset -n r; unset s; declare "s$with"; declare -n r="s[$e]"
    unset r 2>&1; echo "$e: $? $(declare -p s 2> /dev/null || echo gone)"
  done
done
## STDOUT:
0: 0 gone
0: 0 gone
1: 0 declare -- s="7"
1: 0 declare -- s
-1: 0 declare -- s="7"
-1: 0 declare -- s
s[3]=2,-1: 0 declare -a s=([0]="7" [3]="2")
s[3]=2,-1: 0 declare -a s=([3]="2")
s[3]=2,3: 0 declare -a s=([0]="7" [3]="2")
s[3]=2,3: 0 declare -a s=([3]="2")
s[3]=2,0: 0 gone
s[3]=2,0: 0 gone
ran
$(echo ran >&2; echo 1): 0 declare -- s="7"
ran
$(echo ran >&2; echo 1): 0 declare -- s
ran
$(echo ran >&2; echo 0): 0 gone
ran
$(echo ran >&2; echo 0): 0 gone
## END

#### mapfile -d '' keeps no NUL in the elements, with and without -t
mapfile -d '' a < <(printf 'x\0y z\0\0w'); declare -p a
mapfile -t -d '' a < <(printf 'x\0y z\0\0w'); declare -p a
mapfile -d '' -s 1 -n 2 a < <(printf '1\0002\0003\0004\0'); declare -p a
a=(a b c d); mapfile -d '' -O 1 a < <(printf 'x\0y\0'); declare -p a
mapfile -d '' -u 3 a 3< <(printf 'x\0y\0'); declare -p a
mapfile -d '' -c 1 -C 'printf "<%s>"' a < <(printf 'x\0y'); echo; declare -p a
## STDOUT:
declare -a a=([0]="x" [1]="y z" [2]="" [3]="w")
declare -a a=([0]="x" [1]="y z" [2]="" [3]="w")
declare -a a=([0]="2" [1]="3")
declare -a a=([0]="a" [1]="x" [2]="y" [3]="d")
declare -a a=([0]="x" [1]="y")
<0><x><1><y>
declare -a a=([0]="x" [1]="y")
## END

#### mapfile -d keeps another delimiter without -t, and a line ends at a NUL in it
mapfile -d : a <<< a:b:c; declare -p a
mapfile -t -d :x a <<< a:b:c; declare -p a
mapfile a < <(printf 'x\0y\nz\0'); declare -p a
mapfile -t -n 1 a < <(printf 'x\0y\nz\0'); declare -p a
## STDOUT:
declare -a a=([0]="a:" [1]="b:" [2]=$'c\n')
declare -a a=([0]="a" [1]="b" [2]=$'c\n')
declare -a a=([0]="x" [1]="z")
declare -a a=([0]="x")
## END

#### the words of a list for an associative array are not split, and name no files
show() { for key in "${!m[@]}"; do echo "$key=${m[$key]}"; done | sort; }
k='a b'; list=(1 '2 3'); set -- p 'q r'; cd /
declare -A m=($k 1 x $k); show
m=($k 2 * {a,b}); show
m+=($(echo c d) `echo e f`); show
m=("$@" "${list[@]}"); show; m=($@ ${list[*]}); show
f() { local -A m=($k 1); show; }; f
typeset -rA t=($k 1); declare -p t
readonly -A r=($k 1); declare -p r
declare -n ref=m; ref=($k 3); show
declare -A 'm=($k 4)'; show
## STDOUT:
a b=1
x=a b
*={a,b}
a b=2
*={a,b}
a b=2
c d=e f
p q r=1 2 3
p q r=1 2 3
a b=1
declare -Ar t=(["a b"]="1" )
declare -Ar r=(["a b"]="1" )
a b=3
a b=4
## END

#### the list of a declaration without -A is split, whatever the variable is
declare -A m; k='a b'
f() { declare -g m=($k c d); }; f; echo "${#m[@]} ${m[a]} ${m[c]}"
## STDOUT:
2 b d
## END

#### the words of a list for an associative array come in pairs
declare -A m=(a 1 b); echo "${#m[@]} ${m[a]} [${m[b]}] ${m[b]+set}"
m=(); echo "${#m[@]}"
m=(a 1 a 2); echo "${#m[@]} ${m[a]}"
m=(a "" b '' c); echo "${#m[@]} ${m[a]+set} ${m[c]+set}"
m=(old 1); m=(new "${m[old]}"); echo "${!m[@]} ${m[new]}"
## STDOUT:
2 1 [] set
0
1 2
3 set set
new 1
## END

#### a subscript or a process substitution after the first word of such a list is text
k='a b'
declare -A m=(1 [$k]=' 2'); echo "${m[1]}"
m=(<(echo hi) [c]+=$k); echo "${!m[@]} ${m[@]}"
m=(a>(cat)b 1); echo "${!m[@]}"
## STDOUT:
[a b]= 2
<(echo hi) [c]+=a b
a>(cat)b
## END

#### an empty key in such a list in front of a command ends nothing under set -e
declare -A m
f() { (set -e; m=("" 1) $1; echo "after $?") 2>&1; }
for command in true : /bin/true; do
  out=$(f $command); echo "${out##*$'\n'}"
  case $out in *'given up'*) echo "$out" ;; esac
done
## STDOUT:
after 0
after 0
after 0
## END

#### an empty key in such a list loses only its pair
declare -A m; e=
m=($e 1 a 2); echo "$? ${!m[@]}"
m+=("" 1 b 2); echo "$? ${#m[@]}"
declare -A n=("$e" 1 a 2); echo "$? ${!n[@]}"
(set -e; m=("" 1); echo not here) || echo $?
## STDOUT:
0 a
0 2
0 a
1
## END
