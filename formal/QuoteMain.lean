import Ponsh.Quote

open Ponsh.Quote

def digit (c : Char) : Nat := if c.isDigit then c.toNat - 48 else c.toNat - 87

/-- Reads bytes written as pairs of hexadecimal digits. -/
def bytes : List Char → List Nat
  | high :: low :: rest => (digit high * 16 + digit low) :: bytes rest
  | _ => []

/-- Writes bytes as pairs of hexadecimal digits. -/
def hex (text : List Nat) : String :=
  String.ofList (text.flatMap fun b => [Nat.digitChar (b / 16), Nat.digitChar (b % 16)])

/-- Answers each line of the input, a letter and text in hexadecimal digits, with a line: `q`
with what `quote_value` writes for the text, `b` with what `quote_backslash` writes, `Q` and `B`
with the same in the locale C, and `r` with what the text says when it is read as one word, or
`-` if the model does not cover it. -/
partial def main : IO Unit := do
  let input ← IO.getStdin
  let output ← IO.getStdout
  let rec loop : IO Unit := do
    let line ← input.getLine
    if line.isEmpty then return
    let chars := line.toList.filter (· != '\n')
    let text := bytes (chars.drop 1)
    output.putStrLn (match chars.head? with
      | some 'q' => hex (quoteSingle .utf8 text)
      | some 'b' => hex (quoteBackslash .utf8 text)
      | some 'Q' => hex (quoteSingle .bytes text)
      | some 'B' => hex (quoteBackslash .bytes text)
      | _ =>
        match readWord text with
        | some (said, []) => hex said
        | _ => "-")
    loop
  loop
  output.flush
