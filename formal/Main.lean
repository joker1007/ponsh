import Ponsh.Reading

open Ponsh.Pattern

/-- Reads the ranges of a bracket expression up to its `]`. -/
partial def ranges : List Char → List (Nat × Nat) → List (Nat × Nat) × List Char
  | ']' :: rest, found => (found.reverse, rest)
  | low :: '-' :: high :: rest, found =>
    if high == ']' then ((('-'.toNat, '-'.toNat) :: (low.toNat, low.toNat) :: found).reverse, rest)
    else ranges rest ((low.toNat, high.toNat) :: found)
  | one :: rest, found => ranges rest ((one.toNat, one.toNat) :: found)
  | [], found => (found.reverse, [])

/-- Reads a pattern in the part of the shell's syntax that the model covers. The brackets
must be closed, and a `]` or `!` is not among their characters. Unlike the crate, it keeps
each of several `*` in a row. -/
partial def parse : List Char → List Node
  | [] => []
  | '*' :: rest => .star :: parse rest
  | '?' :: rest => .any :: parse rest
  | '\\' :: c :: rest => .lit c.toNat :: parse rest
  | '[' :: '!' :: rest => let (found, rest) := ranges rest []; .set true found :: parse rest
  | '[' :: rest => let (found, rest) := ranges rest []; .set false found :: parse rest
  | c :: rest => .lit c.toNat :: parse rest

/-- An offset, or `-` for none. -/
def offset : Option Nat → String
  | some k => toString k
  | none => "-"

/-- Answers each line `pattern<TAB>text` of the input with a line of what the crate is asked
for the same: whether the text matches as `1` or `0`, the shortest and the longest prefix,
the shortest and the longest suffix, and the first part that matches as `start,end`.
Offsets count characters. -/
partial def main : IO Unit := do
  let input ← IO.getStdin
  let output ← IO.getStdout
  let rec loop : IO Unit := do
    let line ← input.getLine
    if line.isEmpty then return
    let chars := line.toList.filter (· != '\n')
    let pattern := chars.takeWhile (· != '\t')
    let text := (chars.dropWhile (· != '\t')).drop 1
    let p := parse pattern
    let t := text.map Char.toNat
    let found := match find p t with
      | some (start, stop) => s!"{start},{stop}"
      | none => "-"
    output.putStrLn (" ".intercalate [
      if matchesFast p t then "1" else "0",
      offset (shortestPrefix p t), offset (longestPrefix p t),
      offset (shortestSuffix p t), offset (longestSuffix p t), found])
    loop
  loop
  output.flush
