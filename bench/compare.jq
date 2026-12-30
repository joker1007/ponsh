# The report of bench/compare.sh. $base and $new hold one set of results each.

# What a median has to move by to be marked.
def threshold: 0.1;

def round_to($digits): (pow(10; $digits)) as $scale | . * $scale | round / $scale;
def ms: if . >= 100 then round elif . >= 1 then round_to(2) else round_to(3) end;
# Not "-0" for what rounds to nothing.
def signed: if . == 0 then "0" elif . > 0 then "+\(.)" else "\(.)" end;
def percent: if . == null then "-" else (. * 100 | round | signed) + "%" end;
def median: sort | if length == 0 then null else (.[(length - 1) / 2 | floor] + .[length / 2 | floor]) / 2 end;
# Between two samples, in proportion.
def quantile($q): sort | ((length - 1) * $q) as $at | ($at | floor) as $below |
  .[$below] + ($at - $below) * (.[$at | ceil] - .[$below]);
# How far $new is from $old, or null when there is nothing to measure it by.
def change($old; $new): if $old and $new and $old != 0 then $new / $old - 1 else null end;
def is_ponsh: startswith("ponsh");

# Every time as {what, shell, median, low, high, instructions}, in milliseconds. low and high
# are where the runs mostly lie.
def script_times:
  .scripts[] | .summary.time_wall_clock as $time | {
    what: .workload, shell,
    median: ($time.median * 1000),
    low: (($time.median - $time.stddev) * 1000),
    high: (($time.median + $time.stddev) * 1000),
    instructions: .summary.instructions.mean
  };
def interactive_times:
  .interactive[] | .label as $shell | .metrics | to_entries[] | {
    what: .key, $shell,
    median: (.value.median_us / 1000),
    low: (.value.samples_us | quantile(0.25) / 1000),
    high: (.value.samples_us | quantile(0.75) / 1000)
  };

def key: "\(.what) \(.shell)";
def by_key(times): [times | {key: key, value: .}] | from_entries;

# The rows that both sets have, with how far each moved.
def pairs(times):
  ($base[0] | by_key(times)) as $old |
  [$new[0] | times | $old[key] as $was | select($was) | {
    what, shell, old: $was, new: .,
    change: change($was.median; .median),
    instructions: change($was.instructions; .instructions)
  }];

def verdict:
  if .change == null then ""
  elif .change >= threshold and .new.low > .old.high then "SLOWER"
  elif .change <= -threshold and .new.high < .old.low then "faster"
  else "" end;

# The names of what one set has and the other does not.
def missing(names):
  [$base[0] | names] as $old | [$new[0] | names] as $now |
  ($old - $now | .[] | "only in \($base[0].label): \(.)"),
  ($now - $old | .[] | "only in \($new[0].label): \(.)");

def table($title):
  . as $pairs |
  [.[] | select(.shell | is_ponsh)] |
  if length == 0 then empty else
    "",
    ([$title, "build", "old ms", "new ms", "change", "others", "instructions", ""] | join("\t")),
    (.[] | .what as $what | [
      $what, .shell, (.old.median | ms), (.new.median | ms), (.change | percent),
      ([$pairs[] | select(.what == $what and (.shell | is_ponsh | not)) | .change] | median | percent),
      (.instructions | percent), verdict
    ] | map(tostring) | join("\t"))
  end;

def syscall_table:
  ([$base[0].syscalls[] | {key: .[0], value: (.[1] | tonumber)}] | from_entries) as $old |
  [$new[0].syscalls[] | select((.[0] | is_ponsh) and $old[.[0]])] |
  if length == 0 then empty else
    "",
    (["system calls", "old", "new", "change"] | join("\t")),
    (.[] | (.[1] | tonumber) as $now | [.[0], $old[.[0]], $now, ($now - $old[.[0]] | signed)]
      | map(tostring) | join("\t"))
  end;

pairs(script_times) as $scripts | pairs(interactive_times) as $interactive |
[$scripts[], $interactive[] | select(.shell | is_ponsh) | verdict] as $verdicts |
($base[0], $new[0] | "\(.label): commit \(.meta.commit), \(.meta.date)"),
("cpu", "threads", "kernel", "zsh", "bash", "hyperfine" | . as $part |
  [$base[0].meta[$part], $new[0].meta[$part]] | select(.[0] != .[1]) |
  "\($part) differs: \(.[0]), \(.[1])"),
missing(script_times, interactive_times | select(.shell | is_ponsh) | key),
missing(.syscalls[][0] | select(is_ponsh)),
($scripts | table("workload")),
($interactive | table("interactive")),
syscall_table,
"",
"\($verdicts | length) compared: \([$verdicts[] | select(. == "SLOWER")] | length) slower, \([$verdicts[] | select(. == "faster")] | length) faster"
