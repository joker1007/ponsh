# Pathname expansion over a large directory.
i=0
while [ "$i" -lt 30 ]; do
  for f in /usr/bin/*; do :; done
  set -- /usr/share/man/man1/*a*
  i=$((i + 1))
done
