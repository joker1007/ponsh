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
