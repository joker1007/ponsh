# Parameter expansion and pattern matching on strings.
i=0
path=/usr/local/share/doc/package-1.2.3/README.md
while [ "$i" -lt 100000 ]; do
  base=${path##*/}
  dir=${path%/*}
  ext=${base##*.}
  case $base in
    *.md) kind=markdown ;;
    *) kind=other ;;
  esac
  joined="$dir/$ext/$kind/${#base}"
  i=$((i + 1))
done
