# Reads a file of 200000 lines with the builtin read.
file=$(mktemp) || exit
trap 'rm -f "$file"' EXIT
seq -f 'line %.0f of the file' 200000 > "$file"
while read -r word rest; do
  last=$rest
done < "$file"
[ "$last" = '200000 of the file' ]
