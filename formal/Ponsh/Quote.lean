/-!
# Quoting text for the shell to read back

`escape.rs` in `crates/ponsh-interp` writes text so that the shell reads it as one word that
says just that text: `quote_single` for `${x@Q}`, for what `abbr` and `bind` print and for
the commands that the shell puts together itself, `quote_backslash` for `printf %q`. This file
proves that the reading gives the text back, so that nothing in it can become a command, an
expansion or a second word.

Text is a list of bytes here, as numbers. What is written depends on the locale: where
characters are bytes, in the locale C, those that are not ASCII are written as octal numbers.
The reader covers what the two functions write:
text that stands for itself, backslashes, `'...'` and `$'...'`. It answers `none` for anything
else that could mean something to the shell, so that a proof that it gives the text also says
that nothing of the kind was written.

The word is meant as an argument or a value. Elsewhere a word without quotes can be more than
text, and `printf %q` leaves it without them, as bash does: a reserved word, an alias or an
assignment where a command starts, an operator within `[[ ]]`, a range within braces.
-/

namespace Ponsh.Quote

/-! ## Writing -/

/-- What the characters of the locale are, as `Charset` in `crates/ponsh-pattern`. -/
inductive Charset where
  | utf8
  | bytes

def isControl (b : Nat) : Bool := b < 0x20 || b == 0x7f

/-- The bytes that make the text be written as `$'...'`: control characters, and what is not
ASCII where characters are bytes. -/
def isHidden : Charset → Nat → Bool
  | .utf8, b => isControl b
  | .bytes, b => isControl b || (0x80 ≤ b && b < 0x100)

def isAlnum (b : Nat) : Bool :=
  (48 ≤ b && b ≤ 57) || (65 ≤ b && b ≤ 90) || (97 ≤ b && b ≤ 122)

/-- Whether a tilde that follows `prev` can stand for a home directory: at the start of a word
and after `=` and `:` (58, 61). -/
def tildeActs (prev : Option Nat) : Bool := prev == none || prev == some 58 || prev == some 61

/-- Whether `printf %q` writes `b`, which follows `prev`, without a backslash: letters, digits,
`_/.-+:@%=`, what is not ASCII, and `~` and `#` where they mean nothing. -/
def isPlain (prev : Option Nat) (b : Nat) : Bool :=
  isAlnum b || [95, 47, 46, 45, 43, 58, 64, 37, 61].contains b || 0x80 ≤ b
    || (b == 126 && !tildeActs prev) || (b == 35 && prev != none)

/-- How a byte is written between `$'` and `'`. -/
def ansiByte (c : Charset) (b : Nat) : List Nat :=
  if b = 7 then [92, 97]
  else if b = 8 then [92, 98]
  else if b = 11 then [92, 118]
  else if b = 12 then [92, 102]
  else if b = 10 then [92, 110]
  else if b = 9 then [92, 116]
  else if b = 13 then [92, 114]
  else if b = 27 then [92, 69]
  else if b = 39 ∨ b = 92 then [92, b]
  else if isHidden c b then [92, 48 + b / 64, 48 + b / 8 % 8, 48 + b % 8]
  else [b]

/-- `quote_ansi_c`, and `quote_bytes` where characters are bytes -/
def quoteAnsiC (c : Charset) (t : List Nat) : List Nat :=
  36 :: 39 :: (t.flatMap (ansiByte c) ++ [39])

/-- How a byte is written between `'` and `'`: a quote ends the string and starts another. -/
def singleByte (b : Nat) : List Nat := if b = 39 then [39, 92, 39, 39] else [b]

/-- `quote_value`, which is `quote_single` in UTF-8. A quote alone gets a backslash. -/
def quoteSingle (c : Charset) (t : List Nat) : List Nat :=
  if t.any (isHidden c) then quoteAnsiC c t
  else if t = [39] then [92, 39]
  else 39 :: (t.flatMap singleByte ++ [39])

def backslashFrom (prev : Option Nat) : List Nat → List Nat
  | [] => []
  | b :: t => (if isPlain prev b then [b] else [92, b]) ++ backslashFrom (some b) t

/-- `quote_backslash` -/
def quoteBackslash (c : Charset) (t : List Nat) : List Nat :=
  if t = [] then [39, 39]
  else if t.any (isHidden c) then quoteAnsiC c t
  else backslashFrom none t

/-! ## Reading -/

/-- What ends a word: a blank, a line break, and the operators bar, ampersand, semicolon and
closing parenthesis. The angle brackets and the opening parenthesis are left out, as what
stands before them can belong to them: the number in `2>`, a name in `f()`. -/
def isMeta (b : Nat) : Bool := [32, 9, 10, 124, 38, 59, 41].contains b

/-- Whether `b`, which follows `prev` and is not quoted, can mean something else than itself:
the backslash, both quotes, the dollar sign and the backquote; the characters of patterns, a
star, a question mark, brackets, a caret and an exclamation mark; braces and the comma;
angle brackets and the opening parenthesis; and a tilde and a number sign where they act. -/
def isActive (prev : Option Nat) (b : Nat) : Bool :=
  [92, 39, 34, 36, 96, 42, 63, 91, 93, 94, 33, 123, 125, 44, 40, 60, 62].contains b
    || (b == 126 && tildeActs prev) || (b == 35 && prev == none)

/-- Divides text at the quote that ends `'...'`. -/
def toQuote : List Nat → Option (List Nat × List Nat)
  | [] => none
  | b :: t => if b = 39 then some ([], t) else (toQuote t).map fun r => (b :: r.1, r.2)

/-- Divides text at the quote that ends `$'...'`: one after a backslash does not. -/
def toAnsiEnd : List Nat → Option (List Nat × List Nat)
  | [] => none
  | 92 :: b :: t => (toAnsiEnd t).map fun r => (92 :: b :: r.1, r.2)
  | b :: t => if b = 39 then some ([], t) else (toAnsiEnd t).map fun r => (b :: r.1, r.2)

/-- Reads up to `max` octal digits, after those that gave `value`. -/
def octal : Nat → Nat → List Nat → Nat × List Nat
  | 0, value, t => (value, t)
  | _, value, [] => (value, [])
  | max + 1, value, b :: t =>
    if 48 ≤ b ∧ b ≤ 55 then octal max (value * 8 + (b - 48)) t else (value, b :: t)

theorem octal_length (max value : Nat) (t : List Nat) : (octal max value t).2.length ≤ t.length := by
  fun_induction octal max value t with
  | case1 | case2 | case4 => simp
  | case3 _ _ _ _ _ ih => exact Nat.le_succ_of_le ih

/-- What a backslash and a letter stand for, and the characters that stand for themselves
after one: the backslash, both quotes and the question mark. -/
def escapes : List (Nat × Nat) :=
  [(97, 7), (98, 8), (101, 27), (69, 27), (102, 12), (110, 10), (114, 13), (116, 9), (118, 11),
    (92, 92), (39, 39), (34, 34), (63, 63)]

/-- `unescape` for `$'...'`. The escapes `\c`, `\x`, `\u` and `\U` are not covered. -/
def unescape : List Nat → Option (List Nat)
  | [] => some []
  | 92 :: e :: t =>
    match escapes.lookup e with
    | some b => (unescape t).map (b :: ·)
    | none =>
      if 48 ≤ e ∧ e ≤ 55 then
        let r := octal 2 (e - 48) t
        (unescape r.2).map (r.1 % 256 :: ·)
      else if [99, 120, 117, 85].contains e then none
      else (unescape t).map (92 :: e :: ·)
  | b :: t => (unescape t).map (b :: ·)
termination_by t => t.length
decreasing_by
  all_goals simp only [List.length_cons]
  all_goals first
    | omega
    | exact Nat.lt_succ_of_le (Nat.le_succ_of_le (octal_length _ _ _))

/-- Reads the rest of a word, after the byte `prev` of it: what it says, and the text after it. -/
def readRest (prev : Option Nat) (t : List Nat) : Option (List Nat × List Nat) :=
  match t with
  | [] => some ([], [])
  | 39 :: t =>
    match toQuote t with
    | none => none
    | some (inside, rest) =>
      if rest.length ≤ t.length then
        (readRest (some 39) rest).map fun r => (inside ++ r.1, r.2)
      else none
  | 36 :: 39 :: t =>
    match toAnsiEnd t with
    | none => none
    | some (inside, rest) =>
      match unescape inside with
      | none => none
      | some value =>
        -- The crate ends the value at a NUL.
        if value.contains 0 then none
        else if rest.length ≤ t.length then
          (readRest (some 39) rest).map fun r => (value ++ r.1, r.2)
        else none
  | 92 :: b :: t =>
    -- A line break would vanish, and a longer character is taken whole.
    if b = 10 ∨ 0x80 ≤ b then none else (readRest (some b) t).map fun r => (b :: r.1, r.2)
  | b :: t =>
    if isMeta b then some ([], b :: t)
    else if isActive prev b then none
    else (readRest (some b) t).map fun r => (b :: r.1, r.2)
termination_by t.length

/-- Reads a word: what it says, and the text after it. -/
def readWord : List Nat → Option (List Nat × List Nat)
  | [] => none
  | b :: t => if isMeta b then none else readRest none (b :: t)

/-- Reads words with blanks between them, up to the end of the text. -/
def readWords (t : List Nat) : Option (List (List Nat)) :=
  match t with
  | [] => some []
  | 32 :: t => readWords t
  | b :: t =>
    match readWord (b :: t) with
    | none => none
    | some (word, rest) =>
      if rest.length < (b :: t).length then (readWords rest).map (word :: ·) else none
termination_by t.length

/-! ## What is written is read back -/

variable {c : Charset}

/-- Text that a word ends before. -/
def Ends (rest : List Nat) : Prop := ∀ b, rest.head? = some b → isMeta b = true

theorem readRest_ends {prev : Option Nat} {rest : List Nat} (h : Ends rest) :
    readRest prev rest = some ([], rest) := by
  cases rest with
  | nil => rw [readRest]
  | cons b t =>
    have hb : isMeta b = true := h b rfl
    have h1 : b ≠ 39 := by rintro rfl; revert hb; decide
    have h2 : b ≠ 36 := by rintro rfl; revert hb; decide
    have h3 : b ≠ 92 := by rintro rfl; revert hb; decide
    rw [readRest.eq_def]
    split <;> simp_all

theorem toQuote_append {a r : List Nat} (h : 39 ∉ a) : toQuote (a ++ 39 :: r) = some (a, r) := by
  induction a with
  | nil => simp [toQuote]
  | cons b a ih =>
    simp only [List.mem_cons, not_or] at h
    simp [toQuote, ih h.2, Ne.symm h.1]

theorem flatMap_singleByte {a : List Nat} (h : 39 ∉ a) : a.flatMap singleByte = a := by
  induction a with
  | nil => rfl
  | cons b a ih =>
    simp only [List.mem_cons, not_or] at h
    simp [singleByte, ih h.2, Ne.symm h.1]

theorem readRest_quoted {prev : Option Nat} {t inside rest : List Nat}
    (h : toQuote t = some (inside, rest)) (hl : rest.length ≤ t.length) :
    readRest prev (39 :: t) = (readRest (some 39) rest).map fun r => (inside ++ r.1, r.2) := by
  rw [readRest, h]
  simp [hl]

theorem readRest_escaped {prev : Option Nat} {b : Nat} {t : List Nat} (h1 : b ≠ 10) (h2 : b < 0x80) :
    readRest prev (92 :: b :: t) = (readRest (some b) t).map fun r => (b :: r.1, r.2) := by
  rw [readRest, ite_eq_right (by omega)]

theorem readRest_singles (n : Nat) : ∀ (t : List Nat) (prev : Option Nat) (rest : List Nat),
    t.length ≤ n → Ends rest →
      readRest prev (39 :: (t.flatMap singleByte ++ 39 :: rest)) = some (t, rest) := by
  induction n with
  | zero =>
    intro t prev rest hn hr
    have : t = [] := List.eq_nil_of_length_eq_zero (by omega)
    subst this
    rw [readRest_quoted (inside := []) (rest := rest) (by simp [toQuote]) (by simp), readRest_ends hr]
    rfl
  | succ n ih =>
    intro t prev rest hn hr
    by_cases hq : 39 ∈ t
    · obtain ⟨a, u, rfl, ha⟩ := List.eq_append_cons_of_mem hq
      have : (a ++ 39 :: u).flatMap singleByte ++ 39 :: rest =
          a ++ 39 :: 92 :: 39 :: 39 :: (u.flatMap singleByte ++ 39 :: rest) := by
        rw [List.flatMap_append, flatMap_singleByte ha]
        simp [singleByte]
      rw [this, readRest_quoted (toQuote_append ha) (by simp; omega),
        readRest_escaped (by decide) (by decide), ih u _ rest (by simp at hn; omega) hr]
      rfl
    · rw [flatMap_singleByte hq, readRest_quoted (toQuote_append hq) (by simp; omega),
        readRest_ends hr]
      simp

/-- The three ways a byte is written between `$'` and `'`. -/
theorem ansiByte_cases (c : Charset) (b : Nat) :
    (ansiByte c b = [b] ∧ b ≠ 39 ∧ b ≠ 92) ∨
      (∃ e, ansiByte c b = [92, e] ∧ escapes.lookup e = some b) ∨
      (ansiByte c b = [92, 48 + b / 64, 48 + b / 8 % 8, 48 + b % 8] ∧ b < 256) := by
  by_cases h : b ∈ [7, 8, 11, 12, 10, 9, 13, 27, 39, 92]
  · simp only [List.mem_cons, List.not_mem_nil, or_false] at h
    rcases h with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl <;>
      exact .inr (.inl ⟨_, rfl, rfl⟩)
  · simp only [List.mem_cons, List.not_mem_nil, or_false, not_or] at h
    cases hc : isHidden c b with
    | true =>
      refine .inr (.inr ⟨by simp [ansiByte, h, hc], ?_⟩)
      cases c <;>
        simp only [isHidden, isControl, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_iff,
          beq_iff_eq] at hc <;> omega
    | false => exact .inl ⟨by simp [ansiByte, h, hc], by omega, by omega⟩

theorem toAnsiEnd_other {b : Nat} (h1 : b ≠ 39) (h2 : b ≠ 92) (s : List Nat) :
    toAnsiEnd (b :: s) = (toAnsiEnd s).map fun r => (b :: r.1, r.2) := by
  rw [toAnsiEnd.eq_def]
  split <;> simp_all

theorem toAnsiEnd_ansiByte (b : Nat) (s : List Nat) :
    toAnsiEnd (ansiByte c b ++ s) = (toAnsiEnd s).map fun r => (ansiByte c b ++ r.1, r.2) := by
  rcases ansiByte_cases c b with ⟨h, h1, h2⟩ | ⟨e, h, _⟩ | ⟨h, _⟩
  · rw [h]; exact toAnsiEnd_other h1 h2 s
  · rw [h]; simp [toAnsiEnd]
  · rw [h]
    simp only [List.cons_append, List.nil_append, toAnsiEnd]
    rw [toAnsiEnd_other (by omega) (by omega), toAnsiEnd_other (by omega) (by omega)]
    simp [Function.comp_def]

theorem unescape_other {b : Nat} (h : b ≠ 92) (s : List Nat) :
    unescape (b :: s) = (unescape s).map (b :: ·) := by
  rw [unescape.eq_def]
  split <;> simp_all

/-- Three octal digits are read as one byte, whatever follows them. -/
theorem octal_three {b : Nat} (hb : b < 256) (s : List Nat) :
    octal 2 (48 + b / 64 - 48) ((48 + b / 8 % 8) :: (48 + b % 8) :: s) = (b, s) := by
  rw [octal, ite_eq_left (by omega), octal, ite_eq_left (by omega), octal]
  simp only [Prod.mk.injEq, and_true]
  omega

theorem unescape_ansiByte (b : Nat) (s : List Nat) :
    unescape (ansiByte c b ++ s) = (unescape s).map (b :: ·) := by
  rcases ansiByte_cases c b with ⟨h, _, h2⟩ | ⟨e, h, he⟩ | ⟨h, hb⟩
  · rw [h]; exact unescape_other h2 s
  · rw [h]
    simp only [List.cons_append, List.nil_append]
    rw [unescape, he]
  · rw [h]
    have hn : escapes.lookup (48 + b / 64) = none := by
      have : b / 64 = 0 ∨ b / 64 = 1 ∨ b / 64 = 2 ∨ b / 64 = 3 := by omega
      rcases this with h | h | h | h <;> rw [h] <;> rfl
    simp only [List.cons_append, List.nil_append]
    rw [unescape, hn]
    simp only
    rw [ite_eq_left (by omega), octal_three hb, Nat.mod_eq_of_lt (show b < 256 by omega)]

theorem toAnsiEnd_text (t rest : List Nat) :
    toAnsiEnd (t.flatMap (ansiByte c) ++ 39 :: rest) = some (t.flatMap (ansiByte c), rest) := by
  induction t with
  | nil => simp [toAnsiEnd]
  | cons b t ih => simp [toAnsiEnd_ansiByte, ih]

theorem unescape_text (t : List Nat) : unescape (t.flatMap (ansiByte c)) = some t := by
  induction t with
  | nil => simp [unescape]
  | cons b t ih => simp [unescape_ansiByte, ih]

theorem readRest_ansiC {prev : Option Nat} {t rest : List Nat} (h0 : 0 ∉ t) (hr : Ends rest) :
    readRest prev (quoteAnsiC c t ++ rest) = some (t, rest) := by
  have : quoteAnsiC c t ++ rest = 36 :: 39 :: (t.flatMap (ansiByte c) ++ 39 :: rest) := by
    simp [quoteAnsiC]
  rw [this, readRest, toAnsiEnd_text]
  simp only [unescape_text]
  rw [ite_eq_right (by simpa using h0), ite_eq_left (by simp; omega), readRest_ends hr]
  simp

theorem readRest_quoteSingle {prev : Option Nat} {t rest : List Nat} (h0 : 0 ∉ t) (hr : Ends rest) :
    readRest prev (quoteSingle c t ++ rest) = some (t, rest) := by
  unfold quoteSingle
  split
  · exact readRest_ansiC h0 hr
  · split
    · next h =>
      subst h
      simp [readRest_escaped (b := 39) (t := rest) (by decide) (by decide), readRest_ends hr]
    · simpa using readRest_singles t.length t prev rest (Nat.le_refl _) hr

theorem readRest_plain {prev : Option Nat} {b : Nat} {t : List Nat} (hm : isMeta b = false)
    (ha : isActive prev b = false) :
    readRest prev (b :: t) = (readRest (some b) t).map fun r => (b :: r.1, r.2) := by
  have h1 : b ≠ 39 := by rintro rfl; simp [isActive] at ha
  have h2 : b ≠ 36 := by rintro rfl; simp [isActive] at ha
  have h3 : b ≠ 92 := by rintro rfl; simp [isActive] at ha
  rw [readRest.eq_def]
  split <;> simp_all

/-- What is written without a backslash means nothing but itself, wherever the word is put. -/
theorem plain_inert {written before : Option Nat} {b : Nat} (hw : written = none ∨ before = written)
    (h : isPlain written b = true) : isMeta b = false ∧ isActive before b = false := by
  have h' : ((48 ≤ b ∧ b ≤ 57) ∨ (65 ≤ b ∧ b ≤ 90) ∨ (97 ≤ b ∧ b ≤ 122) ∨ 128 ≤ b ∨
      b ∈ [95, 47, 46, 45, 43, 58, 64, 37, 61]) ∨ (b = 126 ∧ tildeActs written = false) ∨
      (b = 35 ∧ written ≠ none) := by
    simp only [isPlain, isAlnum, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_iff,
      beq_iff_eq, List.contains_iff_mem, Bool.not_eq_true', bne_iff_ne] at h
    rcases h with (((((h | h) | h) | h) | h) | h) | h <;> simp [h]
  rcases h' with h' | ⟨rfl, h'⟩ | ⟨rfl, h'⟩
  · have : b ∉ [32, 9, 10, 124, 38, 59, 41] ∧
        b ∉ [92, 39, 34, 36, 96, 42, 63, 91, 93, 94, 33, 123, 125, 44, 40, 60, 62] ∧ b ≠ 126 ∧ b ≠ 35 := by
      simp only [List.mem_cons, List.not_mem_nil, or_false] at h' ⊢
      omega
    simp [isMeta, isActive, this]
  · rcases hw with rfl | rfl
    · cases h'
    · simp [isMeta, isActive, h']
  · rcases hw with rfl | rfl
    · exact absurd rfl h'
    · cases before <;> simp_all [isMeta, isActive]

theorem readRest_backslashFrom {t rest : List Nat} (hr : Ends rest) :
    ∀ {written before : Option Nat}, (written = none ∨ before = written) →
      t.any (isHidden c) = false →
      readRest before (backslashFrom written t ++ rest) = some (t, rest) := by
  induction t with
  | nil => intro _ _ _ _; exact readRest_ends hr
  | cons b t ih =>
    intro written before hw hc
    simp only [List.any_cons, Bool.or_eq_false_iff] at hc
    have ih := ih (written := some b) (before := some b) (.inr rfl) hc.2
    rw [backslashFrom]
    split
    · next h =>
      obtain ⟨hm, ha⟩ := plain_inert hw h
      simp [readRest_plain hm ha, ih]
    · next h =>
      have h10 : b ≠ 10 := by rintro rfl; exact absurd hc.1 (by cases c <;> decide)
      have h80 : b < 0x80 := by
        apply Classical.byContradiction
        intro hn
        exact h (by simp [isPlain, show 128 ≤ b by omega])
      simp [readRest_escaped h10 h80, ih]

/-- Text that `printf %q` wrote is read back also within a word, after text that was read as
it stands and whose last byte is `prev`, such as `name=`. -/
theorem readRest_quoteBackslash {prev : Option Nat} {t rest : List Nat} (h0 : 0 ∉ t)
    (hr : Ends rest) : readRest prev (quoteBackslash c t ++ rest) = some (t, rest) := by
  unfold quoteBackslash
  split
  · next h => subst h; exact readRest_singles 0 [] prev rest (by simp) hr
  · split
    · exact readRest_ansiC h0 hr
    · next h => exact readRest_backslashFrom hr (.inl rfl) (by simpa using h)

/-- How a word starts: with something that is part of it. -/
def Starts (written : List Nat) : Prop := ∃ b u, written = b :: u ∧ isMeta b = false

theorem quoteSingle_starts (t : List Nat) : Starts (quoteSingle c t) := by
  unfold quoteSingle
  split
  · exact ⟨36, _, rfl, by decide⟩
  · split
    · exact ⟨92, _, rfl, by decide⟩
    · exact ⟨39, _, rfl, by decide⟩

theorem quoteBackslash_starts (t : List Nat) : Starts (quoteBackslash c t) := by
  unfold quoteBackslash
  split
  · exact ⟨39, _, rfl, by decide⟩
  · split
    · exact ⟨36, _, rfl, by decide⟩
    · cases t with
      | nil => contradiction
      | cons b t =>
        rw [backslashFrom]
        split
        · next h => exact ⟨b, _, rfl, (plain_inert (before := none) (.inl rfl) h).1⟩
        · exact ⟨92, _, rfl, by decide⟩

theorem readWord_eq {written rest : List Nat} (h : Starts written) :
    readWord (written ++ rest) = readRest none (written ++ rest) := by
  obtain ⟨b, u, rfl, hb⟩ := h
  simp [readWord, hb]

/-- The word that `quote_single` writes says the text it was given, and ends where it ends. -/
theorem readWord_quoteSingle {t rest : List Nat} (h0 : 0 ∉ t) (hr : Ends rest) :
    readWord (quoteSingle c t ++ rest) = some (t, rest) := by
  rw [readWord_eq (quoteSingle_starts t), readRest_quoteSingle h0 hr]

/-- The word that `quote_backslash` writes says the text it was given, and ends where it
ends. -/
theorem readWord_quoteBackslash {t rest : List Nat} (h0 : 0 ∉ t) (hr : Ends rest) :
    readWord (quoteBackslash c t ++ rest) = some (t, rest) := by
  rw [readWord_eq (quoteBackslash_starts t), readRest_quoteBackslash h0 hr]

/-- Words with a blank between them, each written by `quote`. -/
def joined (quote : List Nat → List Nat) : List (List Nat) → List Nat
  | [] => []
  | [t] => quote t
  | t :: u :: ts => quote t ++ 32 :: joined quote (u :: ts)

theorem readWords_word {t written rest : List Nat} (hs : Starts written)
    (hw : readWord (written ++ rest) = some (t, rest)) :
    readWords (written ++ rest) = (readWords rest).map (t :: ·) := by
  obtain ⟨b, u, rfl, hb⟩ := hs
  have h32 : b ≠ 32 := by rintro rfl; revert hb; decide
  rw [List.cons_append] at hw ⊢
  rw [readWords.eq_def]
  split
  · contradiction
  · next h => simp only [List.cons.injEq] at h; exact absurd h.1 h32
  · next h =>
    rw [← h, hw]
    simp
    omega

theorem readWords_joined {quote : List Nat → List Nat} (hs : ∀ t, Starts (quote t))
    (hq : ∀ {t rest}, 0 ∉ t → Ends rest → readWord (quote t ++ rest) = some (t, rest)) :
    ∀ {ts : List (List Nat)}, (∀ t ∈ ts, 0 ∉ t) → readWords (joined quote ts) = some ts := by
  intro ts
  induction ts with
  | nil => intro _; rw [joined, readWords]
  | cons t ts ih =>
    intro h0
    have ht := h0 t (by simp)
    have ih := ih fun u hu => h0 u (by simp [hu])
    cases ts with
    | nil =>
      have := readWords_word (rest := []) (hs t) (hq ht (by simp [Ends]))
      simpa [joined, readWords] using this
    | cons u ts =>
      rw [joined, readWords_word (hs t) (hq ht (by simp [Ends, isMeta])), readWords, ih]
      rfl

/-- However many words are written, the shell reads just these: nothing in one of them ends
it, starts another or is more than text. -/
theorem readWords_quoteSingle {ts : List (List Nat)} (h : ∀ t ∈ ts, 0 ∉ t) :
    readWords (joined (quoteSingle c) ts) = some ts :=
  readWords_joined quoteSingle_starts readWord_quoteSingle h

theorem readWords_quoteBackslash {ts : List (List Nat)} (h : ∀ t ∈ ts, 0 ∉ t) :
    readWords (joined (quoteBackslash c) ts) = some ts :=
  readWords_joined quoteBackslash_starts readWord_quoteBackslash h

end Ponsh.Quote
