# Programmable completion: compgen, complete, compopt, and BASH_SOURCE

## dialect: bash

#### completion 1
compgen -W 'apple apricot banana' -- ap
## STDOUT:
apple
apricot
## END

#### completion 2
compgen -W 'apple apricot banana' -- x; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 3
compgen -W "one 'two words' th\ ree" -- t
## STDOUT:
two words
th ree
## END

#### completion 4
x=5; compgen -W '$x "a b" c$((1+1))'
## STDOUT:
5
a b
c2
## END

#### completion 5
compgen -P '<' -S '>' -W 'a b'
## STDOUT:
<a>
<b>
## END

#### completion 6
compgen -X 'b*' -W 'apple banana berry cherry'
## STDOUT:
apple
cherry
## END

#### completion 7
compgen -X '!b*' -W 'apple banana berry cherry'
## STDOUT:
banana
berry
## END

#### completion 8
compgen -X '&*' -W 'apple apricot ap' -- ap; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 9
foo_var1=1; foo_var2=2; compgen -v foo_var
## STDOUT:
foo_var1
foo_var2
## END

#### completion 10
export foo_exp=1; foo_no=2; compgen -e foo_
## STDOUT:
foo_exp
## END

#### completion 11
arr_one=(1 2); arr_two=x; declare -A arr_three; compgen -A arrayvar arr_
## STDOUT:
arr_one
## END

#### completion 12
f_one() { :; }; f_two() { :; }; compgen -A function f_
## STDOUT:
f_one
f_two
## END

#### completion 13
alias zz_a=1 zz_b=2; compgen -a zz_
## STDOUT:
zz_a
zz_b
## END

#### completion 14
compgen -k wh
## STDOUT:
while
## END

#### completion 15
compgen -A signal SIGIN
## STDOUT:
SIGINT
## END

#### completion 16
compgen -A setopt err
## STDOUT:
errexit
errtrace
## END

#### completion 17
compgen -A shopt ext
## STDOUT:
extdebug
extglob
extquote
## END

#### completion 18
compgen -W 'a b c' -V out; declare -p out
## STDOUT:
declare -a out=([0]="a" [1]="b" [2]="c")
## END

#### completion 19
complete -W 'a b' foo; complete -p foo
## STDOUT:
complete -W 'a b' foo
## END

#### completion 20
complete -o nospace -o filenames -F _f -d foo bar; complete -p bar foo
## STDOUT:
complete -o filenames -o nospace -d -F _f bar
complete -o filenames -o nospace -d -F _f foo
## END

#### completion 21
complete -F _f -o default -P 'p re' -S s -X '!x' -G 'g*' -A function -C cmd foo; complete -p foo
## STDOUT:
complete -o default -A function -G 'g*' -P 'p re' -S 's' -X '!x' -C 'cmd' -F _f foo
## END

#### completion 22
complete -F _loader -D; complete -p | grep -e '-D'
## STDOUT:
complete -F _loader -D
## END

#### completion 23
complete -W x foo; complete -r foo; complete -p foo; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 24
complete -W x foo bar; complete -r; complete -p; echo "status=$?"
## STDOUT:
status=0
## END

#### completion 25
complete -W x foo; compopt -o nospace foo; complete -p foo; compopt +o nospace -o filenames foo; complete -p foo
## STDOUT:
complete -o nospace -W 'x' foo
complete -o filenames -W 'x' foo
## END

#### completion 26
compopt -o nospace 2>/dev/null; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 27
complete -A bogus foo 2>/dev/null; echo "status=$?"
## STDOUT:
status=2
## END

#### completion 28
complete -o bogus foo 2>/dev/null; echo "status=$?"
## STDOUT:
status=2
## END

#### completion 29
shopt -s progcomp extglob; shopt -q progcomp; echo "status=$?"; shopt hostcomplete
## STDOUT:
status=0
hostcomplete        	on
## END

#### completion 30
shopt -u progcomp; shopt progcomp; shopt -p checkwinsize
## STDOUT:
progcomp            	off
shopt -s checkwinsize
## END

#### completion 31
compgen -W '-a -b --long' -- -; compgen -W '-a -b --long' -- --
## STDOUT:
-a
-b
--long
--long
## END

#### completion 32
compgen -A function -A alias -W 'xx_w' -- xx_
## STDOUT:
xx_w
## END

#### completion 33
IFS=:; compgen -W 'a b:c'
## STDOUT:
a b
c
## END

#### completion 34
compgen -b compg
## STDOUT:
compgen
## END

#### completion 35
mkdir -p w1/sub1 w1/sub2 && cd w1 && touch file1 fine 'sp ace' && compgen -f fi | sort; compgen -d | sort; compgen -f -- 'sp'; compgen -d nothing; echo "status=$?"
## STDOUT:
file1
fine
sub1
sub2
sp ace
status=1
## END

#### completion 36
mkdir -p w2/a/b w2/a/c && cd w2 && touch a/x && compgen -d a/ | sort; compgen -f a/ | sort; compgen -G 'a/*' | sort; compgen -o plusdirs -W 'word' | sort; compgen -o dirnames -W 'word' -- a/ | sort
## STDOUT:
a/b
a/c
a/b
a/c
a/x
a/b
a/c
a/x
a
word
a/b
a/c
## END

#### completion 37
mkdir -p w3 && cd w3 && touch a.txt b.log c.txt && compgen -f -X '!*.txt' | sort; shopt -s extglob; compgen -f -X '*.@(txt|log)' | sort; echo "status=$?"
## STDOUT:
a.txt
c.txt
status=0
## END

#### completion 38
mkdir -p w4 && HOME=$PWD/w4 && touch w4/tilde_file && compgen -f '~/tilde'
## STDOUT:
~/tilde_file
## END

#### completion 39
compgen -c | sort -u | grep -c '^cat$'
## STDOUT:
1
## END

#### completion 40
compgen -A command ech | sort -u | head -1
## STDOUT:
echo
## END

#### completion 41
compgen -u | grep -c '^root$'
## STDOUT:
1
## END

#### completion 42
compgen -W 'a b' x y 2>/dev/null; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 43
compgen -C 'echo one; echo two; :' -- o
## STDOUT:
one
two
## END

#### completion 44
f() { echo "[$1][$2][$3]"; }; compgen -C f -- cur
## STDOUT:
[compgen][cur][]
## END

#### completion 45
compgen -F nosuch 2>/dev/null; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 46
complete 2>/dev/null; echo "status=$?"
## STDOUT:
status=0
## END

#### completion 47
complete -W 'a' 2>/dev/null; echo "status=$?"
## STDOUT:
status=2
## END

#### completion 48
complete -p nosuch 2>/dev/null; echo "status=$?"
## STDOUT:
status=1
## END

#### completion 49
complete -r nosuch 2>/dev/null; echo "status=$?"
## STDOUT:
status=0
## END

#### completion 50
complete -W x -E; complete -W y -I; complete -p
## STDOUT:
complete -W 'y' -I
complete -W 'x' -E
## END

#### completion 51
complete -F _a /usr/bin/thing; complete -p /usr/bin/thing
## STDOUT:
complete -F _a /usr/bin/thing
## END

#### completion 52
complete -abcdefgjksuv x; complete -p x
## STDOUT:
complete -a -b -c -d -e -f -g -j -k -s -u -v x
## END

#### completion 53
complete -A arrayvar -A binding -A disabled -A enabled -A helptopic -A hostname -A running -A setopt -A shopt -A signal -A stopped x; complete -p x
## STDOUT:
complete -A arrayvar -A binding -A disabled -A enabled -A helptopic -A hostname -A running -A setopt -A shopt -A signal -A stopped x
## END

#### completion 54
complete -Wwords -Ffn x; complete -p x
## STDOUT:
complete -W 'words' -F fn x
## END

#### completion 55
mkdir -p w5; echo 'echo "src=${BASH_SOURCE[0]##*/}"; f() { echo "fn=${BASH_SOURCE[0]##*/} n=${#BASH_SOURCE[@]}"; }' > w5/lib.sh; . w5/lib.sh; f
## STDOUT:
src=lib.sh
fn=lib.sh n=1
## END

#### completion 56
mkdir -p w6; echo 'f() { echo "in=${BASH_SOURCE[0]##*/}"; }' > w6/a.sh; echo 'f; echo "top=${BASH_SOURCE[0]##*/}"' > w6/b.sh; . w6/a.sh; . w6/b.sh
## STDOUT:
in=a.sh
top=b.sh
## END

#### completion 57
shopt | grep -c .
## STDOUT:
59
## END

#### review 1
complete -W a -E; complete -W b -I; complete -W c -D; complete -W d x; complete -r; complete -p; echo "st=$?"
## STDOUT:
st=0
## END

#### review 2
complete -f -d -A function -a x; complete -p x; complete -f -f y; complete -p y; complete -A signal -v -A arrayvar -u z; complete -p z
## STDOUT:
complete -a -d -f -A function x
complete -f y
complete -u -v -A arrayvar -A signal z
## END

#### review 3
kill -l 0; kill -l EXIT; kill -l exit; kill -l 1 0
## STDOUT:
EXIT
0
0
HUP
EXIT
## END

#### review 4
compgen -A signal | grep -c RTM; kill -l RTMIN; kill -l RTMAX
## STDOUT:
31
34
64
## END
