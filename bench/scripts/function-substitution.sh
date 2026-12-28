# Command substitution around a function that writes and keeps its variables to itself.
join() { local a=$1 b=$2; if [ -n "$b" ]; then echo "$a/$b"; else echo "$a"; fi; }
i=0
while [ "$i" -lt 2000 ]; do
  x=$(join a "$i")
  i=$((i + 1))
done
