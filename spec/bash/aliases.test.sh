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

#### a function keeps what its aliases stood for
shopt -s expand_aliases
alias e='echo first'
f() { e "$1"; }
alias e='echo second'
f a; e b
unalias e
f c
declare -f f
## STDOUT:
first a
second b
first c
f () 
{ 
    echo first "$1"
}
## END

#### a function does not see the aliases that are defined after it
shopt -s expand_aliases
f() { late 2> /dev/null; echo "$?"; }
alias late='echo late'
f; eval late
## STDOUT:
127
late
## END

#### an alias is known from the next line on
cat > script <<'END'
shopt -s expand_aliases
alias e='echo old'
alias e='echo new'; e
e
{ alias e='echo newer'
e; }
e
eval "alias e='echo eval'; e"
eval "alias e='echo eval'
e"
unalias e; e
e 2> /dev/null; echo "$?"
END
"$BASH" script
## STDOUT:
old
new
new
newer
newer
eval
eval
127
## END

#### shopt turns aliases on from the next line on
cat > script <<'END'
alias e='echo x'
shopt -s expand_aliases; e 2> /dev/null; echo "$?"
e; shopt -u expand_aliases; e
e 2> /dev/null; echo "$?"
END
"$BASH" script
## STDOUT:
127
x
x
127
## END

#### an alias can stand for any part of a command
cat > script <<'END'
shopt -s expand_aliases
alias begin='{' end='}' each='for i in 1 2; do' iff='if true; then' orelse='else echo no; fi' sub='(echo in; '
alias open='echo "a  b' arg='echo $(' cmt='echo a #' to='echo to >' cond='[[ a == a' and='true &&'
begin echo group; end
each echo $i; done
iff echo yes; orelse
sub echo out)
open  c"
arg echo nested)
cmt b
to f; cat f
cond && b == b ]] && echo cond
and echo and
END
"$BASH" script
## STDOUT:
group
1
2
yes
in
out
a  b  c
nested
a
to
cond
and
## END

#### the name of a function is looked up too
cat > script <<'END'
shopt -s expand_aliases
alias foo=bar
foo() { echo in bar; }
function foo { echo in foo; }
\foo; bar
END
"$BASH" script
## STDOUT:
in foo
in bar
## END

#### reserved words can be aliases
cat > script <<'END'
shopt -s expand_aliases
alias if='echo IF' time='echo TIME' then='echo THEN; then'
if a; time b
unalias if time then; echo end
END
"$BASH" script
## STDOUT:
IF a
TIME b
end
## END

#### reserved words are no aliases in posix mode
set -o posix
alias if='echo IF' e='echo ' x='echo X'
if x; then e if; fi
## STDOUT:
X
echo IF
## END

#### a word behind a value that ends in a blank is looked up
shopt -s expand_aliases
alias e='echo ' x=X y='Y ' none=''
e x x; e y x x; e "q" 'q' x x; e q x; e none x; v=1; e $v x; e a=1 x
e
x() { echo function; }; x
## STDOUT:
X x
Y X x
q q X x
q x
X
1 x
a=1 x

function
## END

#### what follows assignments and redirections is looked up
shopt -s expand_aliases
alias e='echo x'
a=1 e; a=1 b=2 e; a=(1 2) e; >f e; cat f; >f a=1 e; cat f; 2>f e
a=1 >f e 2> /dev/null; echo "$?"
## STDOUT:
x
x
x
x
x
x
127
## END

#### an operator can go on behind an alias, and a word does not
cat > script <<'END'
shopt -s expand_aliases
alias w='echo 2' g='echo a >' q='echo b &' v='echo $'
echo old > f; g>f; cat f
q& wait; w>f; cat f
eval 'q; wait' 2> /dev/null; echo "$?"
eval 'v(echo no)' 2> /dev/null; echo "$?"
END
"$BASH" script
## STDOUT:
old
a
b
2
2
2
## END

#### an alias that is not whole is a syntax error
shopt -s expand_aliases
alias none='' semi='echo a;' brace='{ echo'
eval 'none; echo x' 2> /dev/null; echo "$?"
eval 'semi; echo x' 2> /dev/null; echo "$?"
eval 'brace x' 2> /dev/null; echo "$?"
## STDOUT:
2
2
2
## END

#### quoted names, expansions, and arguments are no aliases
shopt -s expand_aliases
alias e='echo no' if2='echo no'
c=e; $c 2> /dev/null; echo "$?"
\e 2> /dev/null; echo "$?"; e"" 2> /dev/null; echo "$?"
echo e; case e in e) echo case;; esac; for e in 1; do echo "$e"; done; a=(e); echo "${a[@]}"
[[ e == e ]] && echo cond; cat <<e
e
e
## STDOUT:
127
127
127
e
case
1
e
cond
no
## END

#### aliases in here-documents and nested commands
shopt -s expand_aliases
alias e='echo x' doc='cat <<E' two='cat <<A; cat <<B'
cat <<E
$(e 1) `e 2` e
E
doc
body
E
two
a
A
b
B
echo "$(e 3)" "${v:-$(e 4)}" $((1 + $(e 5 | wc -w)))
cat <(e 6)
## STDOUT:
x 1 x 2 e
body
a
b
x 3 x 4 3
x 6
## END

#### a value of several lines
shopt -s expand_aliases
alias l='echo a
echo b'
l c
if l; then echo d; fi
l; echo e
## STDOUT:
a
b c
a
b
d
a
b
e
## END

#### traps and other text that is run later
shopt -s expand_aliases
alias e='echo one'
trap 'e trap' EXIT
alias e='echo two'
bash_c() { eval "$1"; }
bash_c 'e eval'
echo 'e file' > f; . ./f; . /dev/stdin <<< 'e stdin'
## STDOUT:
two eval
two file
two stdin
two trap
## END

#### BASH_COMMAND and declare -f have what an alias stands for
shopt -s expand_aliases
alias e='echo x' g='{ echo y; }'
f() { e a; g; }
declare -f f
trap 'echo "[$BASH_COMMAND]"' DEBUG
e b
g
## STDOUT:
f () 
{ 
    echo x a;
    { 
        echo y
    }
}
[echo x b]
x b
[echo y]
y
## END

#### coproc looks up its command
shopt -s expand_aliases
alias b='echo out'
coproc b; read -r line <&"${COPROC[0]}"; echo "$line"; wait
coproc M { b x; }; read -r line <&"${M[0]}"; echo "$line"; wait
## STDOUT:
out
out x
## END

#### a substitution has the aliases of the time when it runs
shopt -s expand_aliases
f() { echo $(e a) "$(e b)" `e c`; }
alias e='echo E'
f
alias e='echo F'
f
unalias e
f 2> /dev/null
declare -f f
## STDOUT:
E a E b E c
F a F b F c

f () 
{ 
    echo $(e a) "$(e b)" `e c`
}
## END

#### a substitution on the line that defines an alias knows it
cat > script <<'END'
shopt -s expand_aliases
alias e='echo E'; echo $(e a) ${v:-$(e b)}
unalias e; echo "$(e a 2> /dev/null; echo $?)"
END
"$BASH" script
## STDOUT:
E a E b
127
## END

#### a substitution is read line by line
cat > script <<'END'
shopt -s expand_aliases
echo "$(alias e='echo F'
e a
alias e='echo G'
e b; # e
! e c)"
echo "$(alias e='echo F'; e a 2> /dev/null || echo none)"
echo `alias n='echo N'
n a`
shopt -u expand_aliases
echo "$(shopt -s expand_aliases
alias n='echo N'
n a)"
END
"$BASH" script
## STDOUT:
F a
G b
G c
none
N a
N a
## END

#### an alias can stand for a part of the commands of a substitution
cat > script <<'END'
shopt -s expand_aliases
alias b='{' x='}' o='(' c='cat <<E'
echo $(b echo hi; x)
echo $(b echo "$(b echo in; x)"; x)
echo "$(c
body $(echo in)
E
echo after)"
v=$(o echo lost) 2> /dev/null; echo "$? [$v]"
eval 'echo $(o echo hi))' 2> /dev/null; echo "$?"
END
"$BASH" script
## STDOUT:
hi
in
body in
after
2 []
2
## END

#### substitutions everywhere have aliases
shopt -s expand_aliases
alias e='echo E'
cat <<X
$(e a) ${v:-$(e b)} $(( $(e 1 | wc -c) + 1 ))
X
echo $(echo $(e c)) ${v:-$(e d)} $(( $(e 1 | wc -c) + 1 ))
cat <(e p)
{ echo q > >(e r; cat); } | cat
a=($(e 1) $(e 2)); echo "${#a[@]}"
case $(e x) in "E x") echo case;; esac
[[ $(e x) == "$(e x)" ]] && echo cond
for i in $(e 1); do echo "$i"; done
echo $( (e a); { e b; } ) $((e a); e b)
## STDOUT:
E a E b 5
E c E d 5
E p
E r
q
4
case
cond
E
1
E a E b E a E b
## END

#### the substitution of a file has nothing to do with aliases
shopt -s expand_aliases
echo data > file
alias file='echo no' data='echo no'
echo $(< file) "$(<file)"
## STDOUT:
data data
## END

#### substitutions in what an alias stands for
shopt -s expand_aliases
alias e='echo E' v='echo $(e a)' w='echo $(alias e="echo W"
e a)'
v; w
alias e='echo F'
v
D=0
alias r='echo $D$(((D++ < 3)) && r)x'
r
## STDOUT:
E a
W a
F a
0123xxxx
## END

#### functions in a substitution keep what their aliases stood for
shopt -s expand_aliases
alias e='echo E'
g() { e in; }
h() { echo "$(e in)"; }
alias e='echo F'
echo $(g; e x) $(g) $(h) "$(g
h)"
## STDOUT:
E in F x E in F in E in
F in
## END

#### substitutions that run in the shell itself have aliases too
shopt -s expand_aliases
f() { echo function; }
echo $(f) $(echo a) $(printf 'b\n') $(cat <<< c) $(pwd > /dev/null; echo d)
alias f='echo F' echo='echo A' printf='echo P' cat='tr c C' pwd='echo W'
\echo $(f) $(echo a) $(printf b) $(cat <<< c) $(pwd) $(type -t cat) $(\f)
## STDOUT:
function a b c d
A F A a A P b C A W alias function
## END

#### what a substitution with an alias leaves behind
cat > script <<'END'
shopt -s expand_aliases
alias e='echo E' no='false' out='exit 3' ro='readonly q=1; q=2; echo no' n=''
x=$(no); echo "$?"; x=$(out); echo "$?"; x=$(n); echo "$?"
x=$(e a; no); echo "$? $x"; (exit 4); echo $(e $?)
x=$(ro
echo on) 2> /dev/null; echo "$? [$x] $q"
x=$(e a; return 5) 2> /dev/null; echo "$x"
set -e; x=$(no; e b); echo "$x"
x=$(e c; no) || echo or
x=$(e d; no); echo not reached
END
"$BASH" script; echo $?
## STDOUT:
1
3
0
1 E a
E 4
1 [] 
E a
E b
or
1
## END

#### the names of aliases in a substitution can go on in the next line
shopt -s expand_aliases
alias e='echo E' ho='echo HO'
echo $(h\
o a; \
e b)
## STDOUT:
HO a E b
## END

#### a brace that closes a group is no alias
cat > script <<'END'
shopt -s expand_aliases
alias '}=echo close'
{ echo x; }
f() { echo f; }; }
{ { echo a; }; } | cat; } b
alias b='{'
b echo y; }; echo $({ echo z; })
eval '{ ( }; ); }' 2> /dev/null; echo $?
END
"$BASH" script
## STDOUT:
x
close
a
close b
y
z
2
## END

#### many aliases in one long command
shopt -s expand_aliases
alias e='echo E' grep='grep --color=auto -e "a pattern that is long"'
i=0; text=
while [ $i -lt 1000 ]; do
  text="$text  e $i | grep; # another comment to make the line longer
"; i=$((i+1))
done
eval "f() {
$text e last
}"
f | tail -n 1
## STDOUT:
E last
## END

#### the word after a compound command can be an alias
cat > script <<'END'
shopt -s expand_aliases
alias L='| tr a-z A-Z' A='&& echo and' P='; echo plain' T='; then' G='>f '
{ echo a; } L
[[ a ]] A
if :; then echo b; fi L
while false; do :; done A
case c in c) echo c;; esac L
for i in d; do echo $i; done L
for ((i=0;i<1;i++)); do echo e; done L
for ((i=0;i<1;i++)) { echo f; } L
(echo g) L
((1)) A
f() { echo h; } A
f
function g { echo i; } A
g
{ { echo j; } P; } P
if { :; } T echo k; fi
{ echo l; } G A
cat f
END
"$BASH" script
## STDOUT:
A
and
B
and
C
D
E
F
G
and
and
h
and
i
j
plain
plain
k
and
l
## END

#### after a redirection of a compound command no alias is looked for
cat > script <<'END'
shopt -s expand_aliases
alias A='&& echo and'
for command in '{ echo a; } >f A' '(echo a) >f A' '((1)) 2>&1 A' '[[ a ]] >f A' 'k() { echo a; } >&2 A' '{ echo a; } \A'; do
  eval "$command" 2> /dev/null; echo $?
done
END
"$BASH" script
## STDOUT:
2
2
2
2
2
2
## END

#### a brace that closes the body of an arithmetic for is no alias
cat > script <<'END'
shopt -s expand_aliases
alias '}=echo close'
for ((i=0;i<2;i++)) { echo $i; }
for ((i=0;i<1;i++)) { { echo a; }; }; } b
END
"$BASH" script
## STDOUT:
0
1
a
close b
## END

#### a line break in the value of an alias ends a line
cat > script <<'END'
shopt -s expand_aliases
alias setup='export FOO=1
alias k=echo
k hi'
setup
echo $FOO; k k
alias s='if :; then
alias kk=echo
kk in
fi
kk out'
s arg 2> /dev/null
alias o='echo out
i; echo out2' i='echo in
alias j=echo
j J'
o; j K
alias u='unalias e
e x; u' e='echo E'
u 2> /dev/null
alias q='x=1
e x ' e='echo F' w=W
q w; e e
END
"$BASH" script
## STDOUT:
hi
1
k
out arg
out
in
J
out2
K
F x W
F e
## END

#### a here-document in an alias, and what is defined behind it
cat > script <<'END'
shopt -s expand_aliases
alias h='cat <<E
body
E
alias k=echo
k k' d='cat <<E
body'
h x
d
more
E
echo end
END
"$BASH" script
## STDOUT:
body
k x
body
more
end
## END

#### a line break at the end of a value ends the command
cat > script <<'END'
shopt -s expand_aliases
alias n='echo a
'
n
echo after
END
"$BASH" script
## STDOUT:
a
after
## END

#### what follows a value with a line break at its end starts a command
cat > script <<'END'
shopt -s expand_aliases
alias n='echo a
'
for rest in '&& echo no' '| cat' '; echo no'; do
  eval "n $rest" 2> /dev/null; echo $?
done
{ n } | cat
END
"$BASH" script
## STDOUT:
a
2
a
2
a
2
a
## END

#### a line break in a value within other commands
cat > script <<'END'
shopt -s expand_aliases
alias s='echo a
echo b'
f() { s; }
f; x=$(s); echo "$x"
{ s; } | cat
eval 's
s c'
(alias s='exit 3
echo no'
s); echo $?
set -e
alias s='false
echo no'
(s) || echo or
s
echo not reached
END
"$BASH" script
## status: 1
## STDOUT:
a
b
a
b
a
b
a
b
a
b c
a
b
0
no
## END

#### a function cannot be defined with the name of an alias before it
cat > script <<'END'
shopt -s expand_aliases
alias f='echo alias'
eval 'f() { echo function; }' 2> /dev/null; echo $?
function f { echo function; }
f; \f
END
"$BASH" script
## STDOUT:
2
alias
function
## END

#### an operator at the start of a value is not joined with the one before it
cat > script <<'END'
shopt -s expand_aliases
alias r='>f echo hi' v='echo b&r'
echo a&r
wait; cat f; rm f
v
wait; cat f
alias r='& echo no'
eval 'echo a&r' 2> /dev/null; echo $?
END
"$BASH" script
## STDOUT:
a
hi
b
hi
2
## END
