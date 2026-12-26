# Starting an external command found through PATH.
i=0
while [ "$i" -lt 2000 ]; do
  basename /a/b >/dev/null
  i=$((i + 1))
done
