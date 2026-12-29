# Aliases are replaced by what they stand for

## dialect: bash

#### alias 1
shopt -s expand_aliases
alias hi='echo hello'
hi there
## STDOUT:
hello there
## END

#### alias 2
shopt -s expand_aliases
alias a='b x'
alias b='echo B'
a y
## STDOUT:
B x y
## END

#### alias 3
shopt -s expand_aliases
alias echo='echo wrapped'
echo z
## STDOUT:
wrapped z
## END

#### alias 4
shopt -s expand_aliases
alias a='b'
alias b='a'
a 2>/dev/null; echo "status=$?"
## STDOUT:
status=127
## END

#### alias 5
shopt -s expand_aliases
alias run='command '
alias e='echo trailing'
run e ok
## STDOUT:
trailing ok
## END

#### alias 6
shopt -s expand_aliases
alias both='echo one; echo'
both two
## STDOUT:
one
two
## END

#### alias 7
shopt -s expand_aliases
alias up='tr a-z A-Z'
echo pipe | up
## STDOUT:
PIPE
## END

#### alias 8
shopt -s expand_aliases
alias show='echo "v=$V"'
V=1 show; V=2
show
## STDOUT:
v=
v=2
## END

#### alias 9
shopt -s expand_aliases
alias hi='echo hello'
\hi 2>/dev/null; echo "status=$?"
'hi' 2>/dev/null; echo "status=$?"
"hi" 2>/dev/null; echo "status=$?"
## STDOUT:
status=127
status=127
status=127
## END

#### alias 10
shopt -s expand_aliases
alias hi='echo hello'
unalias hi
hi 2>/dev/null; echo "status=$?"
## STDOUT:
status=127
## END

#### alias 11
alias hi='echo hello'
hi 2>/dev/null; echo "status=$?"
## STDOUT:
status=127
## END

#### alias 12
shopt -s expand_aliases
alias hi='echo hello'
f() { hi "$@"; }
f from-function
## STDOUT:
hello from-function
## END

#### alias 13
shopt -s expand_aliases
alias out='echo redirected >'
out alias_target
cat alias_target
## STDOUT:
redirected
## END

#### alias 14
shopt -s expand_aliases
alias l='echo'
l a | l b; if l c; then l d; fi; for i in 1; do l $i; done; (l sub); x=$(l subst); echo $x
## STDOUT:
b
c
d
1
sub
subst
## END

#### alias 15
shopt -s expand_aliases
alias say='echo'
say "quoted arg" 'single' $((1+2)) $(say nested)
## STDOUT:
quoted arg single 3 nested
## END

#### alias 16
shopt -s expand_aliases
alias e='echo '
alias w='WORD'
e w w
## STDOUT:
WORD w
## END

#### alias 17
shopt -s expand_aliases
alias g='echo G'
g; type g
## STDOUT:
G
g is aliased to `echo G'
## END

#### alias 18
shopt -s expand_aliases
alias t='true'
t && echo yes
alias f='false'
f || echo no
! f; echo $?
## STDOUT:
yes
no
0
## END

#### alias 19
shopt -s expand_aliases
alias ls='echo ls-alias'
alias ll='ls -l'
ll x
## STDOUT:
ls-alias -l x
## END

#### alias 20
shopt -s expand_aliases
alias e='echo'
e one; e two
e $(e three; e four)
## STDOUT:
one
two
three four
## END

#### alias 21
shopt -s expand_aliases
alias c=cat
c <<EOF
body $((1+1))
EOF
c <<-'E2'
	raw $x
	E2
echo after
## STDOUT:
body 2
raw $x
after
## END

#### alias 22
shopt -s expand_aliases
alias e='echo $LINENO'
:
e
e
## STDOUT:
4
5
## END

#### eval and dot of an alias that stands for nothing succeed
shopt -s expand_aliases
alias nothing='' comment='# nothing' no='false'
echo nothing > file
(exit 3); eval nothing; echo "$?"
(exit 3); eval comment; echo "$?"
(exit 3); . ./file; echo "$?"
(exit 3); eval $'nothing\necho "$?"'
(exit 3); eval no; echo "$?"
## STDOUT:
0
0
0
3
1
## END
