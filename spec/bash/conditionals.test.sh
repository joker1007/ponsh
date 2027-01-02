## dialect: bash

# The [[ ]] and (( )) commands.

#### double brackets do not split or glob
x='a b'
[[ $x == 'a b' ]] && echo same
## stdout: same

#### pattern match on the right side
[[ foobar == foo* ]] && echo glob
[[ foobar == 'foo*' ]] || echo literal
## STDOUT:
glob
literal
## END

#### regex match fills BASH_REMATCH
[[ 'key=value' =~ ^([a-z]+)=(.*)$ ]] && echo "${BASH_REMATCH[1]} ${BASH_REMATCH[2]}"
## stdout: key value

#### logical operators and grouping
[[ -n a && ( -z b || 1 -eq 1 ) ]] && echo yes
## stdout: yes

#### string ordering
[[ apple < banana ]] && echo less
## stdout: less

#### arithmetic command status
(( 1 + 1 == 2 )); echo $?
(( 0 )); echo $?
## STDOUT:
0
1
## END

#### C-style for loop
for (( i = 0; i < 3; i++ )); do printf '%s ' "$i"; done; echo
## STDOUT:
0 1 2 
## END

#### increment and compound assignment
x=5
(( x++, x *= 2 ))
echo "$x"
## stdout: 12

#### -v with an index that is still to be expanded
a=(1 2 3) i=1 u=; n='a[$i]'
[[ -v 'a[$i]' ]]; echo $?; test -v 'a[$i]'; echo $?; [ -v 'a[$i + 1]' ]; echo $?; [[ -v 'a[$i+2]' ]]; echo $?
[[ -v $n ]]; echo $?; test -v 'a["$i"]'; echo $?; test -v 'a[$((i+1))]'; echo $?; test -v 'a[-$i]'; echo $?; test -v 'a[$u]'; echo $?
declare -n r=a; test -v 'r[$i]'; echo $?; s=text; test -v 's[$i]'; echo $?; test -v 's[$i-1]'; echo $?
f() { test -v 'FUNCNAME[$1]'; echo $?; }; f 0; f 9; test -v 'a[]'; echo $?; [[ -v a[$u] ]]; echo $?; test -v 'a[1]]'; echo $?; test -v 'none[$i]'; echo $?
## STDOUT:
0
0
0
1
0
0
0
0
0
0
1
0
0
1
1
1
1
1
## END

#### -v expands and evaluates an index once
a=(1 2 3); count() { echo x >> ran; echo "$1"; }; ran() { wc -l < ran; : > ran; }; : > ran
test -v 'a[$(count 1)]'; echo $?; ran; [[ -v 'a[$(count 1)]' ]]; echo $?; ran; [[ -v a[$(count 1)] ]]; echo $?; ran
test -v 'none[$(count 1)]'; echo $?; ran
i=0; test -v 'a[i++]'; echo $i; [[ -v 'a[$((i++))]' ]]; echo $i; [[ -v a[i++] ]]; echo $i; [[ -v a[$((i++))] ]]; echo $i
x='$(count 1)'; (test -v 'a[$x]') 2>/dev/null; ran
## STDOUT:
0
1
0
1
0
1
1
1
1
2
3
4
0
## END

#### an index for -v with an error ends the line
a=(1 2 3) x='$(echo 1)' i=1
(test -v 'a[1 +]'; echo "not here") 2>/dev/null; echo $?
([[ -v a[$x] ]]; echo "not here") 2>/dev/null; echo $?
(shopt -s assoc_expand_once; test -v 'a[$i]'; echo "not here") 2>/dev/null; echo $?
(test -v 'a[-9]'; echo "$? but here") 2>/dev/null; echo $?
## STDOUT:
1
1
1
1 but here
0
## END
