# Command substitution around the builtins that tell where things are.
i=0
while [ "$i" -lt 700 ]; do
  x=$(pwd)
  y=$(command -v ls)
  z=$(type cd)
  i=$((i + 1))
done
