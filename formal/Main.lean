import Ponsh.Pattern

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
must be closed, and a `]` or `!` is not among their characters. -/
partial def parse : List Char → List Node
  | [] => []
  | '*' :: rest => .star :: parse rest
  | '?' :: rest => .any :: parse rest
  | '\\' :: c :: rest => .lit c.toNat :: parse rest
  | '[' :: '!' :: rest => let (found, rest) := ranges rest []; .set true found :: parse rest
  | '[' :: rest => let (found, rest) := ranges rest []; .set false found :: parse rest
  | c :: rest => .lit c.toNat :: parse rest

/-- Answers each line `pattern<TAB>text` of the input with `1` or `0`. -/
partial def main : IO Unit := do
  let input ← IO.getStdin
  let output ← IO.getStdout
  let rec loop : IO Unit := do
    let line ← input.getLine
    if line.isEmpty then return
    let chars := line.toList.filter (· != '\n')
    let pattern := chars.takeWhile (· != '\t')
    let text := (chars.dropWhile (· != '\t')).drop 1
    let answer := matchesFast (parse pattern) (text.map Char.toNat)
    output.putStrLn (if answer then "1" else "0")
    loop
  loop
  output.flush
