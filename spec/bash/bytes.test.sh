# Scripts are bytes: what is not UTF-8 in them is kept as it is.

## dialect: bash

#### eval keeps bytes that are not text
eval "$(printf 'x=\351; echo "$x" \377')" | od -An -tx1
## STDOUT:
 e9 20 ff 0a
## END

#### a sourced file keeps bytes that are not text
f=$(mktemp); printf 'y="a\377b"; echo "$y" \351\n' > "$f"; . "$f" | od -An -tx1; rm -f "$f"
## STDOUT:
 61 ff 62 20 e9 0a
## END

#### a here-document and its delimiter may hold any bytes
eval "$(printf 'cat <<E\351\nbody \377 $((1+1))\nE\351\n')" | od -An -tx1
## STDOUT:
 62 6f 64 79 20 ff 20 32 0a
## END

#### command substitutions keep the bytes of their commands
eval "$(printf 'x=$(echo \351); y=`echo \377`; echo "$x$y"')" | od -An -tx1
## STDOUT:
 e9 ff 0a
## END

#### a pattern written with a byte that is not text matches that byte
eval "$(printf 'case \351 in \351) echo same;; *) echo other;; esac; [[ a\377 == a? ]] && echo one')"
## STDOUT:
same
one
## END

#### a function may have a name that is not text
eval "$(printf 'f\351() { echo in \377; }; f\351; declare -F f\351; declare -f f\351 | head -1')" | od -An -tx1
## STDOUT:
 69 6e 20 ff 0a 66 e9 0a 66 e9 20 28 29 20 0a
## END

#### an alias stands for the bytes it was given
shopt -s expand_aliases; eval "$(printf 'alias z="echo \377"')"
z | od -An -tx1
## STDOUT:
 ff 0a
## END

#### a trap runs the bytes it was given
(eval "$(printf "trap 'echo \351' EXIT")") | od -An -tx1
## STDOUT:
 e9 0a
## END

#### an exported function keeps its bytes
eval "$(printf 'g() { echo \377; }')"; export -f g; bash -c g | od -An -tx1
## STDOUT:
 ff 0a
## END

#### a comment may hold any bytes
eval "$(printf 'echo a # \351\377\necho $LINENO')"
## STDOUT:
a
2
## END

#### an alias may have a name that is not text
shopt -s expand_aliases; eval "$(printf 'alias \377=echo')"
eval "$(printf '\377 hi')"
## STDOUT:
hi
## END

#### a word that is not text is no alias without a name
shopt -s expand_aliases; alias =echo 2>/dev/null; eval "$(printf '\377 hi')" 2>/dev/null; echo "st=$?"
## STDOUT:
st=127
## END

#### a quoted key that is not text is taken without its quotes
declare -A a; eval "$(printf "a['\377']=1; echo \"${a['\377']}\"")"
## STDOUT:

## END
