#### a function is shown as bash lays its commands out
f() {
  if true; then sleep 0.05; elif false; then :; else echo no; fi
  while false; do :; done
  until true; do :; done
  for i in 1 2; do echo $i; done
  for ((i=0;i<2;i++)); do echo $i; done
  case x in x|y) sleep 0.05;; z) echo z;& w) echo w;;& *) ;; esac
  [[ -n x && 1 -lt 2 || ! -e /x ]]
  (( 1 + 2 ))
  (exit 3) | sleep 0.1
  { sleep 0.1; echo hi >/dev/null; }
  x=1 sleep 0.05 2>&1 >/dev/null <<<"a b"
  sleep 0.05 && echo "a  b" 'c' $HOME || true
  a | b |& c; ! d
  sleep 1 &
  g() { echo in; }
  select s in a b; do break; done
  time sleep 0
  coproc cat
  cat <<EOF
hello $x
EOF
  echo $(echo hi) `echo x` <(echo y)
}
declare -f f
## STDOUT:
f () 
{ 
    if true; then
        sleep 0.05;
    else
        if false; then
            :;
        else
            echo no;
        fi;
    fi;
    while false; do
        :;
    done;
    until true; do
        :;
    done;
    for i in 1 2;
    do
        echo $i;
    done;
    for ((i=0; i<2; i++))
    do
        echo $i;
    done;
    case x in 
        x | y)
            sleep 0.05
        ;;
        z)
            echo z
        ;&
        w)
            echo w
        ;;&
        *)

        ;;
    esac;
    [[ -n x && 1 -lt 2 || ! -e /x ]];
    (( 1 + 2 ));
    ( exit 3 ) | sleep 0.1;
    { 
        sleep 0.1;
        echo hi > /dev/null
    };
    x=1 sleep 0.05 2>&1 > /dev/null <<< "a b";
    sleep 0.05 && echo "a  b" 'c' $HOME || true;
    a | b 2>&1 | c;
    ! d;
    sleep 1 & function g () 
    { 
        echo in
    };
    select s in a b;
    do
        break;
    done;
    time sleep 0;
    coproc cat;
    cat <<EOF
hello $x
EOF

    echo $(echo hi) `echo x` <(echo y)
}
## END

#### redirections and here-documents of a function that is shown
f() {
  echo a >&2 2>&- <&3 3<&0 >&f &>g &>>h >|i <>j 2>k {v}>l {v}>&- 4<<<x >>m 2>&1 1>&2
  cat <<'EOF' <<-"E2" 3<<E3 | tr a b; echo after
body $x
EOF
	tabbed
E2
three
E3
  for ((;;)); do break; done
  for (( i = 0 ; i < 2 ; i++ )); do :; done
  for i; do :; done
  for i in; do :; done
  select s; do break; done
  ((1+2))
  { a; b; } >x 2>&1
  (a; b) >y
  (a & b)
  if a; then b; fi >z
  while a; b; do c & done
  a && b || c | d
  time -p a | b
  ! time a
  coproc NAME { a; }
  coproc a b
  [[ a == b* && ( -f x || ! c =~ d ) ]]
  [[ x ]]
  case $x in (a) ;; esac
  function h { :; } >r
  a &
  b &
}
declare -f f
g() { :; }; declare -f g
h() ( : ); declare -f h
i() if a; then b; fi; declare -f i
j() { :; } >x 2>&1; declare -f j
function k-k { :; }; declare -f k-k
l() { cat <<EOF
x
EOF
}; declare -f l
m() { a; }; n() { cat <<EOF && echo b
x
EOF
echo c; }; declare -f n
## STDOUT:
f () 
{ 
    echo a 1>&2 2>&- 0<&3 3<&0 >&f &> g &>> h >| i <> j 2> k {v}> l {v}>&- 4<<< x >> m 2>&1 1>&2;
    cat <<'EOF' <<-'E2' 3<<E3 |
body $x
EOF
tabbed
E2
three
E3
  tr a b
    echo after;
    for ((1; 1; 1))
    do
        break;
    done;
    for ((i = 0 ; i < 2 ; i++ ))
    do
        :;
    done;
    for i in "$@";
    do
        :;
    done;
    for i in ;
    do
        :;
    done;
    select s in "$@";
    do
        break;
    done;
    ((1+2));
    { 
        a;
        b
    } > x 2>&1;
    ( a;
    b ) > y;
    ( a & b );
    if a; then
        b;
    fi > z;
    while a;
    b; do
        c &
    done;
    a && b || c | d;
    time -p a | b;
    time ! a;
    coproc NAME { 
        a
    };
    coproc a b;
    [[ a == b* && ( -f x || ! c =~ d ) ]];
    [[ -n x ]];
    case $x in 
        a)

        ;;
    esac;
    function h () 
    { 
        :
    } > r;
    a & b &
}
g () 
{ 
    :
}
h () 
{ 
    ( : )
}
i () 
{ 
    if a; then
        b;
    fi
}
j () 
{ 
    :
} > x 2>&1
k-k () 
{ 
    :
}
l () 
{ 
    cat <<EOF
x
EOF

}
n () 
{ 
    cat <<EOF && 
x
EOF
 echo b
    echo c
}
## END

#### words, loops and functions within a function that is shown
a() { cat <<EOF; echo x; }
one
EOF
b() { if cat <<EOF
c
EOF
then echo y <<E2
d
E2
fi; }
c() { while read l; do echo $l; done <<EOF
e
EOF
}
d() { { cat; } <<EOF | (tr a b; cat <<X) && echo z
f
EOF
g
X
}
e() { echo "a
b" 'c d' $(echo x; echo y) ${v:-w} $((1+2)); x=(1 2 3) y+=4 z[1]=5 cmd; }
f() { case $1 in a|b) echo ab;; c) for i in 1; do :; done;& esac; }
g() { a=1 b=2; local x=1; return 3; }
h() { coproc { cat; }; coproc N (cat); }
i() { until false; do break; done 2>/dev/null; select x in a; do :; done </dev/null; }
k() { ! true; time -p true; if a; then b; elif c; then d; elif e; then f; fi; }
l() { function inner { echo 1; }; inner2() { echo 2; } >o; }
m() { (( a = 1 )); [[ -z $x ]] || [[ $a -eq 1 ]]; echo "$@" >&"$f" <&"$g"; }
n() { a | b |& c | d; a && b & c || d & }
for f in a b c d e f g h i k l m n; do declare -f $f; done
type a | head -2
## STDOUT:
a () 
{ 
    cat <<EOF
one
EOF

    echo x
}
b () 
{ 
    if cat <<EOF
c
EOF
    then
        echo y <<E2
d
E2

    fi
}
c () 
{ 
    while read l; do
        echo $l;
    done <<EOF
e
EOF

}
d () 
{ 
    { 
        cat
    } <<EOF |
f
EOF
  ( tr a b
    cat <<X
g
X
 ) && echo z
}
e () 
{ 
    echo "a
b" 'c d' $(echo x; echo y) ${v:-w} $((1+2));
    x=(1 2 3) y+=4 z[1]=5 cmd
}
f () 
{ 
    case $1 in 
        a | b)
            echo ab
        ;;
        c)
            for i in 1;
            do
                :;
            done
        ;&
    esac
}
g () 
{ 
    a=1 b=2;
    local x=1;
    return 3
}
h () 
{ 
    coproc COPROC { 
        cat
    };
    coproc N ( cat )
}
i () 
{ 
    until false; do
        break;
    done 2> /dev/null;
    select x in a;
    do
        :;
    done < /dev/null
}
k () 
{ 
    ! true;
    time -p true;
    if a; then
        b;
    else
        if c; then
            d;
        else
            if e; then
                f;
            fi;
        fi;
    fi
}
l () 
{ 
    function inner () 
    { 
        echo 1
    };
    function inner2 () 
    { 
        echo 2
    } > o
}
m () 
{ 
    (( a = 1 ));
    [[ -z $x ]] || [[ $a -eq 1 ]];
    echo "$@" >&"$f" <&"$g"
}
n () 
{ 
    a | b 2>&1 | c | d;
    a && b & c || d &
}
a is a function
a () 
## END

#### here-documents within the commands of a function that is shown
a() { while cat <<EOF
c
EOF
do echo y; done; }
b() { if a; then b; elif cat <<EOF
c
EOF
then :; fi; until cat <<EOF; do :; done; }
x
EOF
c() { for i in a; do cat <<EOF
z
EOF
done; case x in x) cat <<EOF
w
EOF
;; esac; }
d() { (cat <<EOF
q
EOF
); { cat <<EOF
r
EOF
}; echo end; }
e() { cat <<EOF &
s
EOF
cat <<-EOF | cat
	t
	EOF
}
for f in a b c d e; do declare -f $f; done
## STDOUT:
a () 
{ 
    while cat <<EOF
c
EOF
    do
        echo y;
    done
}
b () 
{ 
    if a; then
        b;
    else
        if cat <<EOF
c
EOF
    then
            :;
        fi;
    fi;
    until cat <<EOF
x
EOF
    do
        :;
    done
}
c () 
{ 
    for i in a;
    do
        cat <<EOF
z
EOF

    done
    case x in 
        x)
            cat <<EOF
w
EOF

        ;;
    esac
}
d () 
{ 
    ( cat <<EOF
q
EOF
 );
    { 
        cat <<EOF
r
EOF

    };
    echo end
}
e () 
{ 
    cat <<EOF &
s
EOF
  cat <<-EOF |
t
EOF
  cat
}
## END

#### here-documents between commands that are joined, as shown
a() { x; if cat <<EOF; then :; fi | y; z; }
h
EOF
b() { cat <<A && cat <<B || cat <<C; echo end; }
1
A
2
B
3
C
c() { cat <<A | cat <<B | cat; echo end; }
1
A
2
B
d() { f() { cat <<A; }; g() { :; } <<B; echo x; }
1
A
2
B
e() { case x in (esac) :;; if|then) cat <<A;; esac; echo y; }
1
A
g() { { { cat <<A; }; (cat <<B); }; while :; do cat <<C; done; echo z; }
1
A
2
B
3
C
for f in a b c d e g; do declare -f $f; done
## STDOUT:
a () 
{ 
    x;
    if cat <<EOF
h
EOF
    then
        :;
    fi | y;
    z
}
b () 
{ 
    cat <<A && 
1
A
 cat <<B || 
2
B
 cat <<C
3
C

    echo end
}
c () 
{ 
    cat <<A |
1
A
  cat <<B |
2
B
  cat
    echo end
}
d () 
{ 
    function f () 
    { 
        cat <<A
1
A

    };
    function g () 
    { 
        :
    } <<B
2
B

    echo x
}
e () 
{ 
    case x in 
        (esac)
            :
        ;;
        if | then)
            cat <<A
1
A

        ;;
    esac
    echo y
}
g () 
{ 
    { 
        { 
            cat <<A
1
A

        };
        ( cat <<B
2
B
 )
    };
    while :; do
        cat <<C
3
C

    done
    echo z
}
## END

#### jobs shows the commands of a job as bash lays them out
set -m
sleep 5 | cat >/dev/null &
jobs; kill %1; wait 2>/dev/null
{ sleep 5; echo hi >/dev/null; } &
jobs; kill %1; wait 2>/dev/null
if true; then sleep 5; fi &
jobs; kill %1; wait 2>/dev/null
for i in 1 2; do sleep 5; done &
jobs; kill %1; wait 2>/dev/null
x=1 sleep 5 2>&1 >/dev/null <<<"a b" &
jobs; kill %1; wait 2>/dev/null
(sleep 5) | sleep 5 &
jobs; kill %1; wait 2>/dev/null
case x in x) sleep 5;; esac &
jobs; kill %1; wait 2>/dev/null
sleep 5 && echo "a  b" || true &
jobs; kill %1; wait 2>/dev/null
while sleep 5; do :; done &
jobs; kill %1; wait 2>/dev/null
sleep 5 <<EOF >/dev/null &
x
EOF
jobs; kill %1; wait 2>/dev/null
## STDOUT:
[1]+  Running                    sleep 5 | cat > /dev/null &
[1]+  Running                    { sleep 5; echo hi > /dev/null; } &
[1]+  Running                    if true; then
    sleep 5;
fi &
[1]+  Running                    for i in 1 2;
do
    sleep 5;
done &
[1]+  Running                    x=1 sleep 5 2>&1 > /dev/null <<< "a b" &
[1]+  Running                    ( sleep 5 ) | sleep 5 &
[1]+  Running                    case x in 
    x)
        sleep 5
    ;;
esac &
[1]+  Running                    sleep 5 && echo "a  b" || true &
[1]+  Running                    while sleep 5; do
    :;
done &
[1]+  Running                    sleep 5 <<EOF > /dev/null
x
EOF
 &
## END

#### a word that ends in a quoted ampersand is followed by its semicolon
f() { if echo \&; then echo \&; fi; while echo a\&; do break; done; for i in 1; do echo \&; done; exec 3<&- <&- 4>&-; }
declare -f f
## STDOUT:
f () 
{ 
    if echo \&; then
        echo \&;
    fi;
    while echo a\&; do
        break;
    done;
    for i in 1;
    do
        echo \&;
    done;
    exec 3>&- 0>&- 4>&-
}
## END

#### jobs shows neither that a pipeline was negated nor a semicolon that is not there
set -m
! sleep 5 &
jobs; kill %1; wait 2>/dev/null
{ sleep 5; echo \&; } &
jobs; kill %1; wait 2>/dev/null
## STDOUT:
[1]+  Running                    sleep 5 &
[1]+  Running                    { sleep 5; echo \&; } &
## END

#### declare -f keeps the tabs of a line that continues another
f() { cat <<-E
	x\
	E
	a\
		b
	\\
	c
	E
}
f; eval "$(declare -f f)"; f
g() { cat <<-'E'
	x\
	y
	E
}
g; eval "$(declare -f g)"; g
## STDOUT:
x	E
a		b
\
c
x	E
a		b
\
c
x\
y
x\
y
## END
