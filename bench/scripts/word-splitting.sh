# Field splitting of a long unquoted expansion.
words='alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon'
i=0; n=0
while [ "$i" -lt 20000 ]; do
  for w in $words; do n=$((n + 1)); done
  i=$((i + 1))
done
