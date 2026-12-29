# Command substitutions of a program alone, one process each.
i=0
while [ "$i" -lt 2000 ]; do
  x=$(/bin/true)
  i=$((i + 1))
done
