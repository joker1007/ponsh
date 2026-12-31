# Reads 50000 lines from a pipe with the builtin read.
seq -f 'line %.0f of the pipe' 50000 | {
  while read -r word rest; do
    last=$rest
  done
  [ "$last" = '50000 of the pipe' ]
}
