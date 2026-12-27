import Ponsh.Pattern

/-!
# The shortcuts for patterns that are literal text

`ponsh-pattern` answers the questions behind `${x#p}`, `${x%p}` and `${x/p/r}` by searching
for text when the pattern is literal text, alone or with one `*` before or after it
(`Affix` in `crates/ponsh-pattern/src/parse.rs`). This file proves that the shortcuts
give what trying the matcher at every offset gives.

Offsets count characters here; in the crate they count bytes.
-/

namespace Ponsh.Pattern

/-! ## Searching the offsets -/

/-- The least `k ≤ n` that `P` holds for. -/
def least (P : Nat → Bool) : Nat → Option Nat
  | 0 => if P 0 then some 0 else none
  | n + 1 =>
    match least P n with
    | some k => some k
    | none => if P (n + 1) then some (n + 1) else none

/-- The greatest `k ≤ n` that `P` holds for. -/
def greatest (P : Nat → Bool) : Nat → Option Nat
  | 0 => if P 0 then some 0 else none
  | n + 1 => if P (n + 1) then some (n + 1) else greatest P n

theorem least_eq_none {P : Nat → Bool} {n : Nat} :
    least P n = none ↔ ∀ k, k ≤ n → P k = false := by
  induction n with
  | zero => simp [least]
  | succ n ih =>
    simp only [least]
    cases h : least P n with
    | some k =>
      have : ¬ ∀ k, k ≤ n → P k = false := fun hall => by simp [ih.mpr hall] at h
      simp only [reduceCtorEq, false_iff]
      exact fun hall => this fun k hk => hall k (by omega)
    | none =>
      have hn := ih.mp h
      constructor
      · intro hp k hk
        by_cases hk' : k ≤ n
        · exact hn k hk'
        · have : k = n + 1 := by omega
          subst this
          cases hP : P (n + 1) <;> simp [hP] at hp ⊢
      · intro hall
        simp [hall (n + 1) (Nat.le_refl _)]

theorem least_eq_some {P : Nat → Bool} {n k : Nat} :
    least P n = some k ↔ k ≤ n ∧ P k = true ∧ ∀ j, j < k → P j = false := by
  induction n generalizing k with
  | zero =>
    simp only [least]
    constructor
    · intro h
      cases hP : P 0 <;> simp [hP] at h
      subst h
      exact ⟨Nat.le_refl _, hP, fun j hj => absurd hj (Nat.not_lt_zero _)⟩
    · rintro ⟨hk, hP, _⟩
      have : k = 0 := by omega
      subst this
      simp [hP]
  | succ n ih =>
    simp only [least]
    cases h : least P n with
    | some k' =>
      obtain ⟨hk', hP', hlt'⟩ := (ih (k := k')).mp h
      simp only [Option.some.injEq]
      constructor
      · rintro rfl
        exact ⟨by omega, hP', hlt'⟩
      · rintro ⟨_, hP, hlt⟩
        apply Nat.le_antisymm
        · apply Nat.le_of_not_lt
          intro hlt2
          simp [hlt' k hlt2] at hP
        · apply Nat.le_of_not_lt
          intro hlt2
          simp [hlt k' hlt2] at hP'
    | none =>
      have hn := least_eq_none.mp h
      constructor
      · intro hs
        cases hP : P (n + 1) <;> simp [hP] at hs
        subst hs
        exact ⟨Nat.le_refl _, hP, fun j hj => hn j (by omega)⟩
      · rintro ⟨hk, hP, _⟩
        by_cases hk' : k ≤ n
        · simp [hn k hk'] at hP
        · have : k = n + 1 := by omega
          subst this
          simp [hP]

theorem greatest_eq_none {P : Nat → Bool} {n : Nat} :
    greatest P n = none ↔ ∀ k, k ≤ n → P k = false := by
  induction n with
  | zero => simp [greatest]
  | succ n ih =>
    simp only [greatest]
    cases hP : P (n + 1)
    · simp only [Bool.false_eq_true, ↓reduceIte, ih]
      constructor
      · intro hn k hk
        by_cases hk' : k ≤ n
        · exact hn k hk'
        · have : k = n + 1 := by omega
          subst this
          exact hP
      · exact fun hall k hk => hall k (by omega)
    · simp only [↓reduceIte, reduceCtorEq, false_iff]
      intro hall
      simp [hall (n + 1) (Nat.le_refl _)] at hP

theorem greatest_eq_some {P : Nat → Bool} {n k : Nat} :
    greatest P n = some k ↔ k ≤ n ∧ P k = true ∧ ∀ j, k < j → j ≤ n → P j = false := by
  induction n generalizing k with
  | zero =>
    simp only [greatest]
    constructor
    · intro h
      cases hP : P 0 <;> simp [hP] at h
      subst h
      exact ⟨Nat.le_refl _, hP, fun j hj hj' => by omega⟩
    · rintro ⟨hk, hP, _⟩
      have : k = 0 := by omega
      subst this
      simp [hP]
  | succ n ih =>
    simp only [greatest]
    cases hP : P (n + 1)
    · simp only [Bool.false_eq_true, ↓reduceIte, ih]
      constructor
      · rintro ⟨hk, hPk, hgt⟩
        refine ⟨by omega, hPk, fun j hj hj' => ?_⟩
        by_cases hj'' : j ≤ n
        · exact hgt j hj hj''
        · have : j = n + 1 := by omega
          subst this
          exact hP
      · rintro ⟨hk, hPk, hgt⟩
        have : k ≠ n + 1 := fun e => by subst e; simp [hP] at hPk
        exact ⟨by omega, hPk, fun j hj hj' => hgt j hj (by omega)⟩
    · simp only [↓reduceIte, Option.some.injEq]
      constructor
      · rintro rfl
        exact ⟨Nat.le_refl _, hP, fun j hj hj' => by omega⟩
      · rintro ⟨hk, _, hgt⟩
        apply Nat.le_antisymm _ hk
        apply Nat.le_of_not_lt
        intro hlt
        simp [hgt (n + 1) hlt (Nat.le_refl _)] at hP


theorem least_congr {P Q : Nat → Bool} {n : Nat} (h : ∀ k, k ≤ n → P k = Q k) :
    least P n = least Q n := by
  induction n with
  | zero => simp [least, h 0 (Nat.le_refl _)]
  | succ n ih => simp [least, ih (fun k hk => h k (by omega)), h (n + 1) (Nat.le_refl _)]

theorem greatest_congr {P Q : Nat → Bool} {n : Nat} (h : ∀ k, k ≤ n → P k = Q k) :
    greatest P n = greatest Q n := by
  induction n with
  | zero => simp [greatest, h 0 (Nat.le_refl _)]
  | succ n ih => simp [greatest, ih (fun k hk => h k (by omega)), h (n + 1) (Nat.le_refl _)]

/-- The least offset, when the offsets that `P` holds for are all of `lo..=hi` or none. -/
theorem least_interval {P : Nat → Bool} {n lo hi : Nat} {B : Prop} [Decidable B]
    (h : ∀ k, k ≤ n → (P k = true ↔ lo ≤ k ∧ k ≤ hi ∧ B)) (hb : B → lo ≤ hi ∧ hi ≤ n) :
    least P n = if B then some lo else none := by
  split
  · next hB =>
    obtain ⟨h1, h2⟩ := hb hB
    refine least_eq_some.mpr ⟨by omega, (h lo (by omega)).mpr ⟨Nat.le_refl _, h1, hB⟩, ?_⟩
    intro j hj
    cases hPj : P j with
    | false => rfl
    | true => exact absurd ((h j (by omega)).mp hPj).1 (by omega)
  · next hB =>
    refine least_eq_none.mpr fun k hk => ?_
    cases hPk : P k with
    | false => rfl
    | true => exact absurd ((h k hk).mp hPk).2.2 hB

/-- The greatest offset, when the offsets that `P` holds for are all of `lo..=hi` or none. -/
theorem greatest_interval {P : Nat → Bool} {n lo hi : Nat} {B : Prop} [Decidable B]
    (h : ∀ k, k ≤ n → (P k = true ↔ lo ≤ k ∧ k ≤ hi ∧ B)) (hb : B → lo ≤ hi ∧ hi ≤ n) :
    greatest P n = if B then some hi else none := by
  split
  · next hB =>
    obtain ⟨h1, h2⟩ := hb hB
    refine greatest_eq_some.mpr ⟨h2, (h hi h2).mpr ⟨h1, Nat.le_refl _, hB⟩, ?_⟩
    intro j hj hjn
    cases hPj : P j with
    | false => rfl
    | true => exact absurd ((h j hjn).mp hPj).2.1 (by omega)
  · next hB =>
    refine greatest_eq_none.mpr fun k hk => ?_
    cases hPk : P k with
    | false => rfl
    | true => exact absurd ((h k hk).mp hPk).2.2 hB

/-- The least offset, when `P` holds `d` after each offset that `Q` holds for. -/
theorem least_shift {P Q : Nat → Bool} {n d : Nat}
    (h : ∀ k, k ≤ n → (P k = true ↔ d ≤ k ∧ Q (k - d) = true))
    (hq : ∀ i, i ≤ n → Q i = true → i + d ≤ n) :
    least P n = (least Q n).map (· + d) := by
  cases hQ : least Q n with
  | none =>
    refine least_eq_none.mpr fun k hk => ?_
    cases hPk : P k with
    | false => rfl
    | true =>
      have h1 := (h k hk).mp hPk
      have h2 := least_eq_none.mp hQ (k - d) (by omega)
      simp [h2] at h1
  | some i =>
    obtain ⟨hi, hQi, hlt⟩ := least_eq_some.mp hQ
    have hid := hq i hi hQi
    show least P n = some (i + d)
    refine least_eq_some.mpr ⟨hid, (h (i + d) hid).mpr ⟨by omega, by simpa using hQi⟩, ?_⟩
    intro j hj
    cases hPj : P j with
    | false => rfl
    | true =>
      obtain ⟨h1, h2⟩ := (h j (by omega)).mp hPj
      have h3 := hlt (j - d) (by omega)
      simp [h3] at h2

/-- The greatest offset, when `P` holds `d` after each offset that `Q` holds for. -/
theorem greatest_shift {P Q : Nat → Bool} {n d : Nat}
    (h : ∀ k, k ≤ n → (P k = true ↔ d ≤ k ∧ Q (k - d) = true))
    (hq : ∀ i, i ≤ n → Q i = true → i + d ≤ n) :
    greatest P n = (greatest Q n).map (· + d) := by
  cases hQ : greatest Q n with
  | none =>
    refine greatest_eq_none.mpr fun k hk => ?_
    cases hPk : P k with
    | false => rfl
    | true =>
      have h1 := (h k hk).mp hPk
      have h2 := greatest_eq_none.mp hQ (k - d) (by omega)
      simp [h2] at h1
  | some i =>
    obtain ⟨hi, hQi, hgt⟩ := greatest_eq_some.mp hQ
    have hid := hq i hi hQi
    show greatest P n = some (i + d)
    refine greatest_eq_some.mpr ⟨hid, (h (i + d) hid).mpr ⟨by omega, by simpa using hQi⟩, ?_⟩
    intro j hj hjn
    cases hPj : P j with
    | false => rfl
    | true =>
      obtain ⟨h1, h2⟩ := (h j hjn).mp hPj
      have h3 := hgt (j - d) (by omega) (by omega)
      simp [h3] at h2


/-! ## Patterns that are literal text -/

/-- The pattern that is the characters of `l`, each standing for itself. -/
def lits (l : List Nat) : List Node := l.map .lit

theorem matches_lits {l t : List Nat} : Matches (lits l) t ↔ t = l := by
  induction l generalizing t with
  | nil =>
    constructor
    · intro h; cases h; rfl
    · rintro rfl; exact .nil
  | cons c l ih =>
    constructor
    · intro h
      cases h with
      | one ha h =>
        simp only [Node.accepts, beq_iff_eq] at ha
        rw [ih.mp h, ha]
    · rintro rfl
      exact .one (by simp [Node.accepts]) (ih.mpr rfl)

theorem matches_star_lits {l t : List Nat} : Matches (.star :: lits l) t ↔ l <:+ t := by
  constructor
  · intro h
    obtain ⟨k, hk⟩ := h.star_inv
    rw [← matches_lits.mp hk]
    exact List.drop_suffix k t
  · rintro ⟨a, rfl⟩
    exact .of_drop a.length (by simpa using matches_lits.mpr rfl)

theorem matches_lits_star {l t : List Nat} : Matches (lits l ++ [.star]) t ↔ l <+: t := by
  induction l generalizing t with
  | nil =>
    simp only [lits, List.map_nil, List.nil_append, List.nil_prefix, iff_true]
    exact .of_drop t.length (by simpa using .nil)
  | cons c l ih =>
    constructor
    · intro h
      cases h with
      | one ha h =>
        simp only [Node.accepts, beq_iff_eq] at ha
        subst ha
        exact List.cons_prefix_cons.mpr ⟨rfl, ih.mp h⟩
    · rintro ⟨b, rfl⟩
      exact .one (by simp [Node.accepts]) (ih.mpr ⟨b, rfl⟩)

/-! ## The questions, answered by trying the matcher at every offset -/

namespace General

variable (M : List Nat → Bool)

/-- The length of the shortest prefix of `t` that matches. -/
def shortestPrefix (t : List Nat) : Option Nat := least (fun k => M (t.take k)) t.length

/-- The length of the longest prefix of `t` that matches. -/
def longestPrefix (t : List Nat) : Option Nat := greatest (fun k => M (t.take k)) t.length

/-- Where the shortest suffix of `t` that matches starts. -/
def shortestSuffix (t : List Nat) : Option Nat := greatest (fun s => M (t.drop s)) t.length

/-- Where the longest suffix of `t` that matches starts. -/
def longestSuffix (t : List Nat) : Option Nat := least (fun s => M (t.drop s)) t.length

/-- Where the first part of `t` that matches starts and ends: the leftmost, and of those
the longest. -/
def find (t : List Nat) : Option (Nat × Nat) :=
  match least (fun s => (longestPrefix M (t.drop s)).isSome) t.length with
  | some s => (longestPrefix M (t.drop s)).map fun length => (s, s + length)
  | none => none

end General

/-! ## The shortcuts -/

/-- Where `needle` first starts in `t`. -/
def firstAt (t needle : List Nat) : Option Nat :=
  least (fun i => needle.isPrefixOf (t.drop i)) t.length

/-- Where `needle` last starts in `t`. -/
def lastAt (t needle : List Nat) : Option Nat :=
  greatest (fun i => needle.isPrefixOf (t.drop i)) t.length

/-- A pattern that is literal text, alone or with one `*` before or after it. -/
inductive Affix where
  /-- `*text` -/
  | ends (l : List Nat)
  /-- `text*` -/
  | starts (l : List Nat)
  /-- `text` -/
  | exact (l : List Nat)
  deriving Repr, DecidableEq

namespace Affix

/-- The pattern that the shortcut stands for. -/
def pattern : Affix → List Node
  | ends l => .star :: lits l
  | starts l => lits l ++ [.star]
  | exact l => lits l

def shortestPrefix : Affix → List Nat → Option Nat
  | ends l, t => (firstAt t l).map (· + l.length)
  | starts l, t | exact l, t => if l.isPrefixOf t then some l.length else none

def longestPrefix : Affix → List Nat → Option Nat
  | ends l, t => (lastAt t l).map (· + l.length)
  | starts l, t => if l.isPrefixOf t then some t.length else none
  | exact l, t => if l.isPrefixOf t then some l.length else none

def shortestSuffix : Affix → List Nat → Option Nat
  | ends l, t | exact l, t => if l.isSuffixOf t then some (t.length - l.length) else none
  | starts l, t => lastAt t l

def longestSuffix : Affix → List Nat → Option Nat
  | ends l, t => if l.isSuffixOf t then some 0 else none
  | starts l, t => firstAt t l
  | exact l, t => if l.isSuffixOf t then some (t.length - l.length) else none

def find : Affix → List Nat → Option (Nat × Nat)
  | exact l, t => (firstAt t l).map fun start => (start, start + l.length)
  | ends l, t => (lastAt t l).map fun start => (0, start + l.length)
  | starts l, t => (firstAt t l).map fun start => (start, t.length)

end Affix

/-! ## What the matcher says for these patterns -/

theorem matchesFast_ends (l t : List Nat) :
    matchesFast (Affix.ends l).pattern t = l.isSuffixOf t := by
  rw [Bool.eq_iff_iff, matchesFast_iff, Affix.pattern, matches_star_lits, List.isSuffixOf_iff_suffix]

theorem matchesFast_starts (l t : List Nat) :
    matchesFast (Affix.starts l).pattern t = l.isPrefixOf t := by
  rw [Bool.eq_iff_iff, matchesFast_iff, Affix.pattern, matches_lits_star, List.isPrefixOf_iff_prefix]

theorem matchesFast_exact (l t : List Nat) :
    matchesFast (Affix.exact l).pattern t = decide (t = l) := by
  rw [Bool.eq_iff_iff, matchesFast_iff, Affix.pattern, matches_lits, decide_eq_true_iff]


/-! ## Where text starts and ends in a text -/

theorem suffix_take_iff {l t : List Nat} {k : Nat} (hk : k ≤ t.length) :
    l <:+ t.take k ↔ l.length ≤ k ∧ l <+: t.drop (k - l.length) := by
  constructor
  · rintro ⟨a, ha⟩
    have hlen : a.length + l.length = k := by
      have := congrArg List.length ha
      simpa [Nat.min_eq_left hk] using this
    refine ⟨by omega, t.drop k, ?_⟩
    have ht : t = a ++ l ++ t.drop k := by rw [ha, List.take_append_drop]
    have h2 := congrArg (List.drop a.length) ht
    have hk' : k - l.length = a.length := by omega
    rw [hk']
    simpa using h2.symm
  · rintro ⟨hd, b, hb⟩
    refine ⟨t.take (k - l.length), ?_⟩
    have hk' : k = (k - l.length) + l.length := by omega
    conv => rhs; rw [hk', List.take_add, ← hb]
    simp

theorem prefix_drop_bound {l t : List Nat} {i : Nat} (hi : i ≤ t.length) (h : l <+: t.drop i) :
    i + l.length ≤ t.length := by
  have := h.length_le
  simp only [List.length_drop] at this
  omega

theorem suffix_drop_iff {l t : List Nat} {s : Nat} (hs : s ≤ t.length) :
    l <:+ t.drop s ↔ 0 ≤ s ∧ s ≤ t.length - l.length ∧ l <:+ t := by
  constructor
  · intro h
    have := h.length_le
    simp only [List.length_drop] at this
    exact ⟨Nat.zero_le _, by omega, h.trans (List.drop_suffix s t)⟩
  · rintro ⟨_, hle, h⟩
    have hl := h.length_le
    exact List.suffix_of_suffix_length_le h (List.drop_suffix s t) (by simp; omega)

theorem take_eq_iff {l t : List Nat} {k : Nat} (hk : k ≤ t.length) :
    t.take k = l ↔ l.length ≤ k ∧ k ≤ l.length ∧ l <+: t := by
  constructor
  · rintro rfl
    simp only [List.length_take, Nat.min_eq_left hk]
    exact ⟨Nat.le_refl _, Nat.le_refl _, List.take_prefix k t⟩
  · rintro ⟨h1, h2, h⟩
    have : k = l.length := by omega
    rw [this]
    exact (List.prefix_iff_eq_take.mp h).symm

theorem drop_eq_iff {l t : List Nat} {s : Nat} (hs : s ≤ t.length) :
    t.drop s = l ↔ t.length - l.length ≤ s ∧ s ≤ t.length - l.length ∧ l <:+ t := by
  constructor
  · rintro rfl
    simp only [List.length_drop]
    exact ⟨by omega, by omega, List.drop_suffix s t⟩
  · rintro ⟨h1, h2, a, rfl⟩
    have : s = a.length := by simp at h1 h2; omega
    simp [this]

/-! ## The shortcuts give what the matcher gives -/

namespace Affix

theorem shortestPrefix_eq (a : Affix) (t : List Nat) :
    a.shortestPrefix t = General.shortestPrefix (matchesFast a.pattern) t := by
  cases a with
  | ends l =>
    simp only [shortestPrefix, General.shortestPrefix, matchesFast_ends, firstAt]
    refine (least_shift (fun k hk => ?_) (fun i hi h => ?_)).symm
    · simpa using suffix_take_iff hk
    · exact prefix_drop_bound hi (by simpa using h)
  | starts l =>
    simp only [shortestPrefix, General.shortestPrefix, matchesFast_starts]
    refine (least_interval (B := l.isPrefixOf t = true) (lo := l.length) (hi := t.length)
      (fun k hk => ?_) (fun h => ?_)).symm
    · simp only [List.isPrefixOf_iff_prefix, List.prefix_take_iff]
      exact ⟨fun ⟨h, hl⟩ => ⟨hl, hk, h⟩, fun ⟨hl, _, h⟩ => ⟨h, hl⟩⟩
    · exact ⟨(List.isPrefixOf_iff_prefix.mp h).length_le, Nat.le_refl _⟩
  | exact l =>
    simp only [shortestPrefix, General.shortestPrefix, matchesFast_exact]
    refine (least_interval (B := l.isPrefixOf t = true) (lo := l.length) (hi := l.length)
      (fun k hk => ?_) (fun h => ?_)).symm
    · simpa using take_eq_iff hk
    · exact ⟨Nat.le_refl _, (List.isPrefixOf_iff_prefix.mp h).length_le⟩

theorem longestPrefix_eq (a : Affix) (t : List Nat) :
    a.longestPrefix t = General.longestPrefix (matchesFast a.pattern) t := by
  cases a with
  | ends l =>
    simp only [longestPrefix, General.longestPrefix, matchesFast_ends, lastAt]
    refine (greatest_shift (fun k hk => ?_) (fun i hi h => ?_)).symm
    · simpa using suffix_take_iff hk
    · exact prefix_drop_bound hi (by simpa using h)
  | starts l =>
    simp only [longestPrefix, General.longestPrefix, matchesFast_starts]
    refine (greatest_interval (B := l.isPrefixOf t = true) (lo := l.length) (hi := t.length)
      (fun k hk => ?_) (fun h => ?_)).symm
    · simp only [List.isPrefixOf_iff_prefix, List.prefix_take_iff]
      exact ⟨fun ⟨h, hl⟩ => ⟨hl, hk, h⟩, fun ⟨hl, _, h⟩ => ⟨h, hl⟩⟩
    · exact ⟨(List.isPrefixOf_iff_prefix.mp h).length_le, Nat.le_refl _⟩
  | exact l =>
    simp only [longestPrefix, General.longestPrefix, matchesFast_exact]
    refine (greatest_interval (B := l.isPrefixOf t = true) (lo := l.length) (hi := l.length)
      (fun k hk => ?_) (fun h => ?_)).symm
    · simpa using take_eq_iff hk
    · exact ⟨Nat.le_refl _, (List.isPrefixOf_iff_prefix.mp h).length_le⟩

theorem shortestSuffix_eq (a : Affix) (t : List Nat) :
    a.shortestSuffix t = General.shortestSuffix (matchesFast a.pattern) t := by
  cases a with
  | ends l =>
    simp only [shortestSuffix, General.shortestSuffix, matchesFast_ends]
    refine (greatest_interval (B := l.isSuffixOf t = true) (lo := 0)
      (hi := t.length - l.length) (fun s hs => ?_) (fun _ => ⟨Nat.zero_le _, by omega⟩)).symm
    simpa using suffix_drop_iff hs
  | starts l => simp only [shortestSuffix, General.shortestSuffix, matchesFast_starts, lastAt]
  | exact l =>
    simp only [shortestSuffix, General.shortestSuffix, matchesFast_exact]
    refine (greatest_interval (B := l.isSuffixOf t = true) (lo := t.length - l.length)
      (hi := t.length - l.length) (fun s hs => ?_) (fun _ => ⟨Nat.le_refl _, by omega⟩)).symm
    simpa using drop_eq_iff hs

theorem longestSuffix_eq (a : Affix) (t : List Nat) :
    a.longestSuffix t = General.longestSuffix (matchesFast a.pattern) t := by
  cases a with
  | ends l =>
    simp only [longestSuffix, General.longestSuffix, matchesFast_ends]
    refine (least_interval (B := l.isSuffixOf t = true) (lo := 0)
      (hi := t.length - l.length) (fun s hs => ?_) (fun _ => ⟨Nat.zero_le _, by omega⟩)).symm
    simpa using suffix_drop_iff hs
  | starts l => simp only [longestSuffix, General.longestSuffix, matchesFast_starts, firstAt]
  | exact l =>
    simp only [longestSuffix, General.longestSuffix, matchesFast_exact]
    refine (least_interval (B := l.isSuffixOf t = true) (lo := t.length - l.length)
      (hi := t.length - l.length) (fun s hs => ?_) (fun _ => ⟨Nat.le_refl _, by omega⟩)).symm
    simpa using drop_eq_iff hs

end Affix


namespace Affix

theorem find_eq (a : Affix) (t : List Nat) :
    a.find t = General.find (matchesFast a.pattern) t := by
  simp only [General.find, ← longestPrefix_eq]
  cases a with
  | exact l =>
    have hP : ∀ s, ((exact l).longestPrefix (t.drop s)).isSome = l.isPrefixOf (t.drop s) := by
      intro s; simp only [longestPrefix]; cases l.isPrefixOf (t.drop s) <;> simp
    simp only [hP, find]
    show (firstAt t l).map _ = match firstAt t l with | some s => _ | none => none
    cases h : firstAt t l with
    | none => rfl
    | some s =>
      have hs := (least_eq_some.mp h).2.1
      simp [longestPrefix, hs]
  | starts l =>
    have hP : ∀ s, ((starts l).longestPrefix (t.drop s)).isSome = l.isPrefixOf (t.drop s) := by
      intro s; simp only [longestPrefix]; cases l.isPrefixOf (t.drop s) <;> simp
    simp only [hP, find]
    show (firstAt t l).map _ = match firstAt t l with | some s => _ | none => none
    cases h : firstAt t l with
    | none => rfl
    | some s =>
      obtain ⟨hle, hs, _⟩ := least_eq_some.mp h
      simp only [longestPrefix, hs, ↓reduceIte, Option.map_some, List.length_drop]
      congr 2
      omega
  | ends l =>
    simp only [find, longestPrefix, Option.isSome_map]
    cases h : lastAt t l with
    | none =>
      have hnone : ∀ s, s ≤ t.length → lastAt (t.drop s) l = none := by
        intro s hs
        refine greatest_eq_none.mpr fun i hi => ?_
        simp only [List.length_drop] at hi
        have := greatest_eq_none.mp h (s + i) (by omega)
        simpa [List.drop_drop] using this
      have : least (fun s => (lastAt (t.drop s) l).isSome) t.length = none :=
        least_eq_none.mpr fun s hs => by simp [hnone s hs]
      simp [this]
    | some start =>
      have : least (fun s => (lastAt (t.drop s) l).isSome) t.length = some 0 :=
        least_eq_some.mpr ⟨Nat.zero_le _, by simp [h], fun j hj => absurd hj (Nat.not_lt_zero _)⟩
      simp [this, h]

end Affix

/-! ## Telling which patterns have a shortcut -/

/-- The text a pattern is, if every part of it is a character that stands for itself. -/
def literal : List Node → Option (List Nat)
  | [] => some []
  | .lit c :: p => (literal p).map (c :: ·)
  | _ => none

theorem literal_eq_some {p : List Node} {l : List Nat} (h : literal p = some l) : p = lits l := by
  induction p generalizing l with
  | nil => simp only [literal, Option.some.injEq] at h; subst h; rfl
  | cons n p ih =>
    cases n with
    | lit c =>
      simp only [literal, Option.map_eq_some_iff] at h
      obtain ⟨l', hl', rfl⟩ := h
      simp [lits, ih hl'] 
    | any => simp [literal] at h
    | star => simp [literal] at h
    | set negated ranges => simp [literal] at h

/-- The shortcut for a pattern, if it has one. -/
def Affix.of (p : List Node) : Option Affix :=
  match p with
  | .star :: rest => (literal rest).map .ends
  | _ =>
    if p.getLast? = some .star then (literal p.dropLast).map .starts
    else (literal p).map .exact

theorem Affix.pattern_of {p : List Node} {a : Affix} (h : Affix.of p = some a) : a.pattern = p := by
  unfold Affix.of at h
  split at h
  · simp only [Option.map_eq_some_iff] at h
    obtain ⟨l, hl, rfl⟩ := h
    simp [Affix.pattern, literal_eq_some hl]
  · split at h
    · next hlast =>
      simp only [Option.map_eq_some_iff] at h
      obtain ⟨l, hl, rfl⟩ := h
      obtain ⟨ys, rfl⟩ := List.getLast?_eq_some_iff.mp hlast
      rw [List.dropLast_concat] at hl
      rw [Affix.pattern, ← literal_eq_some hl]
    · simp only [Option.map_eq_some_iff] at h
      obtain ⟨l, hl, rfl⟩ := h
      simp [Affix.pattern, literal_eq_some hl]

/-! ## The questions as the crate answers them -/

/-- The length of the shortest prefix of `t` that matches `p`. -/
def shortestPrefix (p : List Node) (t : List Nat) : Option Nat :=
  match Affix.of p with
  | some a => a.shortestPrefix t
  | none => General.shortestPrefix (matchesFast p) t

/-- The length of the longest prefix of `t` that matches `p`. -/
def longestPrefix (p : List Node) (t : List Nat) : Option Nat :=
  match Affix.of p with
  | some a => a.longestPrefix t
  | none => General.longestPrefix (matchesFast p) t

/-- Where the shortest suffix of `t` that matches `p` starts. -/
def shortestSuffix (p : List Node) (t : List Nat) : Option Nat :=
  match Affix.of p with
  | some a => a.shortestSuffix t
  | none => General.shortestSuffix (matchesFast p) t

/-- Where the longest suffix of `t` that matches `p` starts. -/
def longestSuffix (p : List Node) (t : List Nat) : Option Nat :=
  match Affix.of p with
  | some a => a.longestSuffix t
  | none => General.longestSuffix (matchesFast p) t

/-- Where the first part of `t` that matches `p` starts and ends. -/
def find (p : List Node) (t : List Nat) : Option (Nat × Nat) :=
  match Affix.of p with
  | some a => a.find t
  | none => General.find (matchesFast p) t

theorem shortestPrefix_eq (p : List Node) (t : List Nat) :
    shortestPrefix p t = General.shortestPrefix (matchesFast p) t := by
  unfold shortestPrefix
  cases h : Affix.of p with
  | none => rfl
  | some a => rw [← Affix.pattern_of h]; exact a.shortestPrefix_eq t

theorem longestPrefix_eq (p : List Node) (t : List Nat) :
    longestPrefix p t = General.longestPrefix (matchesFast p) t := by
  unfold longestPrefix
  cases h : Affix.of p with
  | none => rfl
  | some a => rw [← Affix.pattern_of h]; exact a.longestPrefix_eq t

theorem shortestSuffix_eq (p : List Node) (t : List Nat) :
    shortestSuffix p t = General.shortestSuffix (matchesFast p) t := by
  unfold shortestSuffix
  cases h : Affix.of p with
  | none => rfl
  | some a => rw [← Affix.pattern_of h]; exact a.shortestSuffix_eq t

theorem longestSuffix_eq (p : List Node) (t : List Nat) :
    longestSuffix p t = General.longestSuffix (matchesFast p) t := by
  unfold longestSuffix
  cases h : Affix.of p with
  | none => rfl
  | some a => rw [← Affix.pattern_of h]; exact a.longestSuffix_eq t

theorem find_eq (p : List Node) (t : List Nat) :
    find p t = General.find (matchesFast p) t := by
  unfold find
  cases h : Affix.of p with
  | none => rfl
  | some a => rw [← Affix.pattern_of h]; exact a.find_eq t

end Ponsh.Pattern
