# Arithmetic in a tight loop.
i=0
while [ "$i" -lt 300000 ]; do
  i=$((i + 1))
done
