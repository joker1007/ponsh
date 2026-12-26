# Command substitution around a builtin.
i=0
while [ "$i" -lt 2000 ]; do
  x=$(echo a)
  i=$((i + 1))
done
