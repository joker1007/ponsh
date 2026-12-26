# Function calls with arguments and a return status.
add() { sum=$(($1 + $2)); return 0; }
i=0; sum=0
while [ "$i" -lt 100000 ]; do
  add "$sum" "$i"
  i=$((i + 1))
done
