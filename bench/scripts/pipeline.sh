# Two-stage pipelines.
i=0
while [ "$i" -lt 500 ]; do
  echo data | cat >/dev/null
  i=$((i + 1))
done
