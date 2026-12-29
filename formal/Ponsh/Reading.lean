import Ponsh.Affix

/-!
# Finding a prefix in one reading of the text

`prefix` in `crates/ponsh-pattern/src/matcher.rs` finds the shortest or the longest prefix
that matches by reading the text once, with the set of the places in the pattern that what
was read so far can have led to. This file proves that it gives what trying the matcher at
every offset gives. It also proves that the two shortcuts in the loop of `Pattern::find` do
not change its answer.

The set is the same 128 bits as in the crate, so that the shifts, the complement and the
bound on the length of the pattern are part of what is proved. One loop is told differently,
the one over the places that take a character: the crate goes from one set bit to the next,
the model through all parts of the pattern. So how the crate finds the next bit, and that it
stays within the pattern, is not proved. Patterns with groups, and matching that ignores
case, are outside this model.
-/

namespace Ponsh.Pattern

namespace Reading

/-- A set of places in a pattern. Place `i` is before part `i`; the last is the end. -/
abbrev Places := BitVec 128

/-- The most parts of a pattern whose places fit the set. -/
def mostPlaces : Nat := 127

def place (i : Nat) : Places := 1#128 <<< i

/-- The places before a `*`, for the parts `p` that start at place `i`. -/
def starsFrom : Nat → List Node → Places
  | _, [] => 0
  | i, n :: p => (if n = .star then place i else 0) ||| starsFrom (i + 1) p

def stars (p : List Node) : Places := starsFrom 0 p

theorem has_place {i j : Nat} (hi : i < 128) : (place i).getLsbD j = true ↔ j = i := by
  simp only [place, ← BitVec.twoPow_eq, BitVec.getLsbD_twoPow, Bool.and_eq_true, decide_eq_true_iff]
  omega

theorem lt_of_has {s : Places} {i : Nat} (h : s.getLsbD i = true) : i < 128 :=
  BitVec.lt_of_getLsbD h

theorem has_shift {s : Places} {i : Nat} :
    (s <<< 1).getLsbD i = true ↔ i < 128 ∧ ∃ j, i = j + 1 ∧ s.getLsbD j = true := by
  cases i with
  | zero => simp
  | succ i => simp

theorem not_zero_iff {s : Places} : s ≠ 0 ↔ ∃ i, s.getLsbD i = true := by
  constructor
  · intro h
    apply Classical.byContradiction
    intro hn
    apply h
    apply BitVec.eq_of_getLsbD_eq
    intro i _
    cases hs : s.getLsbD i with
    | false => simp
    | true => exact absurd ⟨i, hs⟩ hn
  · rintro ⟨i, hi⟩ rfl
    simp at hi

theorem meets_place {s : Places} {i : Nat} (hi : i < 128) :
    s &&& place i ≠ 0 ↔ s.getLsbD i = true := by
  rw [not_zero_iff]
  constructor
  · rintro ⟨j, hj⟩
    rw [BitVec.getLsbD_and, Bool.and_eq_true, has_place hi] at hj
    exact hj.2 ▸ hj.1
  · intro h
    exact ⟨i, by rw [BitVec.getLsbD_and, Bool.and_eq_true, has_place hi]; exact ⟨h, rfl⟩⟩

theorem has_starsFrom {p : List Node} {k i : Nat} (hk : k + p.length ≤ 128) :
    (starsFrom k p).getLsbD i = true ↔ k ≤ i ∧ p[i - k]? = some .star := by
  induction p generalizing k with
  | nil => simp [starsFrom]
  | cons n p ih =>
    simp only [List.length_cons] at hk
    have hn : (if n = .star then place k else 0 : Places).getLsbD i = true ↔ n = .star ∧ i = k := by
      split
      · next h => simp [h, has_place (show k < 128 by omega)]
      · next h => simp [h]
    rw [starsFrom, BitVec.getLsbD_or, Bool.or_eq_true, hn, ih (by omega)]
    by_cases hik : i = k
    · subst hik; simp; omega
    · by_cases hlt : k + 1 ≤ i
      · have : i - k = (i - (k + 1)) + 1 := by omega
        simp [hik, hlt, this, show k ≤ i by omega]
      · simp [hik, hlt, show ¬ k ≤ i by omega]

theorem has_stars {p : List Node} {i : Nat} (hp : p.length ≤ mostPlaces) :
    (stars p).getLsbD i = true ↔ p[i]? = some .star := by
  rw [stars, has_starsFrom (by simp [mostPlaces] at hp; omega)]; simp

/-! ## A `*` may stand for nothing -/

theorem complement_lt {places after s : Places} (h : after &&& ~~~places &&& s ≠ 0) :
    (~~~(places ||| after)).toNat < (~~~places).toNat := by
  have hle : (~~~(places ||| after)).toNat ≤ (~~~places).toNat := by
    rw [BitVec.not_or, BitVec.toNat_and]; exact Nat.and_le_left
  refine Nat.lt_of_le_of_ne hle fun he => ?_
  have he := BitVec.eq_of_toNat_eq he
  obtain ⟨i, hi⟩ := not_zero_iff.mp h
  have hlt := lt_of_has hi
  have := congrArg (·.getLsbD i) he
  simp [hlt] at hi this
  simp [hi] at this

/-- The loop of `with_empty_stars`: the place after each `*` that is reached is reached. -/
def fill (stars places reached : Places) : Places :=
  if reached = 0 then places
  else fill stars (places ||| reached <<< 1) (reached <<< 1 &&& ~~~places &&& stars)
termination_by ((~~~places).toNat, if reached = 0 then 0 else 1)
decreasing_by
  by_cases h : reached <<< 1 &&& ~~~places &&& stars = 0
  · have hle : (~~~(places ||| reached <<< 1)).toNat ≤ (~~~places).toNat := by
      rw [BitVec.not_or, BitVec.toNat_and]; exact Nat.and_le_left
    exact Prod.Lex.right' _ hle (by rw [h, ite_eq_left rfl, ite_eq_right ‹_›]; exact Nat.one_pos)
  · exact Prod.Lex.left _ _ (complement_lt h)

def withEmptyStars (stars places : Places) : Places := fill stars places (places &&& stars)

theorem fill_keeps {stars places reached : Places} {i : Nat} (h : places.getLsbD i = true) :
    (fill stars places reached).getLsbD i = true := by
  fun_induction fill stars places reached with
  | case1 => exact h
  | case2 _ _ _ ih => exact ih (by simp [h])

theorem fill_closed {stars places reached : Places}
    (h : ∀ i, places.getLsbD i = true → stars.getLsbD i = true → i + 1 < 128 →
      reached.getLsbD i = true ∨ places.getLsbD (i + 1) = true) :
    ∀ i, (fill stars places reached).getLsbD i = true → stars.getLsbD i = true → i + 1 < 128 →
      (fill stars places reached).getLsbD (i + 1) = true := by
  fun_induction fill stars places reached with
  | case1 => intro i hi hs hl; simpa using h i hi hs hl
  | case2 places reached _ ih =>
    refine ih fun i hi hs hl => ?_
    have hl' : i < 128 := by omega
    cases hp : places.getLsbD i with
    | true =>
      refine .inr ?_
      rcases h i hp hs hl with hr | hr
      · rw [BitVec.getLsbD_or, Bool.or_eq_true]
        exact .inr (has_shift.mpr ⟨hl, i, rfl, hr⟩)
      · simp [hr]
    | false =>
      rw [BitVec.getLsbD_or, hp, Bool.false_or] at hi
      exact .inl (by rw [BitVec.getLsbD_and, BitVec.getLsbD_and, BitVec.getLsbD_not, hi, hs, hp]; simp [hl'])

theorem fill_least {S : Nat → Prop} {stars places reached : Places}
    (hS : ∀ i, S i → stars.getLsbD i = true → S (i + 1))
    (hp : ∀ i, places.getLsbD i = true → S i)
    (hr : ∀ i, reached.getLsbD i = true → stars.getLsbD i = true ∧ S i) :
    ∀ i, (fill stars places reached).getLsbD i = true → S i := by
  fun_induction fill stars places reached with
  | case1 => exact hp
  | case2 places reached _ ih =>
    have after : ∀ i, (reached <<< 1).getLsbD i = true → S i := by
      intro i hi
      obtain ⟨_, j, rfl, hj⟩ := has_shift.mp hi
      exact hS j (hr j hj).2 (hr j hj).1
    refine ih (fun i hi => ?_) (fun i hi => ?_)
    · rw [BitVec.getLsbD_or, Bool.or_eq_true] at hi
      exact hi.elim (hp i) (after i)
    · rw [BitVec.getLsbD_and, BitVec.getLsbD_and, Bool.and_eq_true, Bool.and_eq_true] at hi
      exact ⟨hi.2, after i hi.1.1⟩

/-! ## Reading a character -/

/-- The places after the parts that stand for one character and take `c`, for the parts `p`
that start at place `i`. -/
def taken (c : Nat) (places : Places) : Nat → List Node → Places
  | _, [] => 0
  | i, n :: p =>
    (if places.getLsbD i && n.accepts c then place (i + 1) else 0) ||| taken c places (i + 1) p

theorem has_taken {c : Nat} {places : Places} {p : List Node} {k j : Nat}
    (hk : k + p.length < 128) :
    (taken c places k p).getLsbD j = true ↔
      ∃ i n, p[i]? = some n ∧ places.getLsbD (k + i) = true ∧ n.accepts c = true ∧
        j = k + i + 1 := by
  induction p generalizing k with
  | nil => simp [taken]
  | cons n p ih =>
    simp only [List.length_cons] at hk
    have hn : (if places.getLsbD k && n.accepts c then place (k + 1) else 0 : Places).getLsbD j
        = true ↔ places.getLsbD k = true ∧ n.accepts c = true ∧ j = k + 1 := by
      split
      · next h => simp only [Bool.and_eq_true] at h; simp [h, has_place (show k + 1 < 128 by omega)]
      · next h =>
        simp only [Bool.and_eq_true] at h
        constructor
        · intro hj; simp at hj
        · exact fun hj => absurd ⟨hj.1, hj.2.1⟩ h
    rw [taken, BitVec.getLsbD_or, Bool.or_eq_true, hn, ih (by omega)]
    constructor
    · rintro (⟨h1, h2, h3⟩ | ⟨i, m, h1, h2, h3, h4⟩)
      · exact ⟨0, n, by simp, by simpa using h1, h2, by omega⟩
      · exact ⟨i + 1, m, by simpa using h1, by rw [← h2]; congr 1; omega, h3, by omega⟩
    · rintro ⟨i, m, h1, h2, h3, h4⟩
      cases i with
      | zero =>
        simp only [List.getElem?_cons_zero, Option.some.injEq] at h1
        subst h1
        exact .inl ⟨by simpa using h2, h3, by omega⟩
      | succ i =>
        exact .inr ⟨i, m, by simpa using h1, by rw [← h2]; congr 1; omega, h3, by omega⟩

/-- The places after `c` was read: a `*` takes it and stays, anything else moves on. -/
def step (p : List Node) (c : Nat) (places : Places) : Places :=
  withEmptyStars (stars p) (places &&& stars p ||| taken c places 0 p)

/-- What the places say after `s` was read: the rest of a text matches what follows one of
them exactly when the whole matches the pattern. -/
def Leads (p : List Node) (s : List Nat) (places : Places) : Prop :=
  ∀ u, Matches p (s ++ u) ↔ ∃ i, places.getLsbD i = true ∧ Matches (p.drop i) u

structure Reached (p : List Node) (s : List Nat) (places : Places) : Prop where
  leads : Leads p s places
  inside : ∀ i, places.getLsbD i = true → i ≤ p.length
  closed : ∀ i, places.getLsbD i = true → p[i]? = some .star → places.getLsbD (i + 1) = true

theorem drop_of_getElem? {p : List Node} {i : Nat} {n : Node} (h : p[i]? = some n) :
    p.drop i = n :: p.drop (i + 1) := by
  obtain ⟨hi, rfl⟩ := List.getElem?_eq_some_iff.mp h
  exact List.drop_eq_getElem_cons hi

theorem lt_of_getElem? {p : List Node} {i : Nat} {n : Node} (h : p[i]? = some n) :
    i < p.length := (List.getElem?_eq_some_iff.mp h).1

theorem reached_fill {p : List Node} {s : List Nat} {places : Places}
    (hp : p.length ≤ mostPlaces) (hl : Leads p s places)
    (hi : ∀ i, places.getLsbD i = true → i ≤ p.length) :
    Reached p s (withEmptyStars (stars p) places) := by
  have least : ∀ {S : Nat → Prop}, (∀ i, S i → p[i]? = some .star → S (i + 1)) →
      (∀ i, places.getLsbD i = true → S i) →
      ∀ i, (withEmptyStars (stars p) places).getLsbD i = true → S i := by
    intro S hS hb
    refine fill_least (fun i h hs => hS i h ((has_stars hp).mp hs)) hb fun i h => ?_
    rw [BitVec.getLsbD_and, Bool.and_eq_true] at h
    exact ⟨h.2, hb i h.1⟩
  refine ⟨fun u => ⟨fun h => ?_, ?_⟩, ?_, ?_⟩
  · obtain ⟨i, h1, h2⟩ := (hl u).mp h
    exact ⟨i, fill_keeps h1, h2⟩
  · rintro ⟨i, h1, h2⟩
    refine (hl u).mpr (least (S := fun i => Matches (p.drop i) u →
      ∃ i, places.getLsbD i = true ∧ Matches (p.drop i) u) ?_ ?_ i h1 h2)
    · intro i ih hs hm
      exact ih (by rw [drop_of_getElem? hs]; exact .skip hm)
    · exact fun i h hm => ⟨i, h, hm⟩
  · exact least (fun i _ hs => lt_of_getElem? hs) hi
  · intro i h hs
    have := lt_of_getElem? hs
    refine fill_closed (fun i h hs _ => .inl ?_) i h ((has_stars hp).mpr hs) ?_
    · rw [BitVec.getLsbD_and, h, hs]; rfl
    · simp [mostPlaces] at hp; omega

/-- Before anything is read. -/
def start (p : List Node) : Places := withEmptyStars (stars p) (place 0)

theorem reached_start {p : List Node} (hp : p.length ≤ mostPlaces) : Reached p [] (start p) := by
  refine reached_fill hp (fun u => ?_) fun i h => ?_
  · constructor
    · exact fun h => ⟨0, (has_place (by omega)).mpr rfl, by simpa using h⟩
    · rintro ⟨i, h1, h2⟩
      rw [has_place (by omega)] at h1
      subst h1; simpa using h2
  · rw [has_place (by omega)] at h; omega

theorem matches_cons_of_reached {p : List Node} {places : Places} {c : Nat} {u : List Nat}
    (hc : ∀ i, places.getLsbD i = true → p[i]? = some .star → places.getLsbD (i + 1) = true)
    (i : Nat) (hi : places.getLsbD i = true) (hm : Matches (p.drop i) (c :: u)) :
    (∃ i, places.getLsbD i = true ∧ p[i]? = some .star ∧ Matches (p.drop i) u) ∨
      ∃ i n, places.getLsbD i = true ∧ p[i]? = some n ∧ n.accepts c = true ∧
        Matches (p.drop (i + 1)) u := by
  cases hn : p[i]? with
  | none =>
    rw [List.drop_eq_nil_of_le (List.getElem?_eq_none_iff.mp hn)] at hm
    exact absurd hm not_matches_nil_cons
  | some n =>
    have hlt := lt_of_getElem? hn
    rw [drop_of_getElem? hn] at hm
    cases hm with
    | one ha hm => exact .inr ⟨i, n, hi, hn, ha, hm⟩
    | skip hm => exact matches_cons_of_reached hc (i + 1) (hc i hi hn) hm
    | take hm => exact .inl ⟨i, hi, hn, by rw [drop_of_getElem? hn]; exact hm⟩
termination_by p.length - i

theorem reached_step {p : List Node} {s : List Nat} {places : Places} (c : Nat)
    (hp : p.length ≤ mostPlaces) (h : Reached p s places) :
    Reached p (s ++ [c]) (step p c places) := by
  have hk : 0 + p.length < 128 := by simp [mostPlaces] at hp; omega
  have hnext : ∀ j, (places &&& stars p ||| taken c places 0 p).getLsbD j = true ↔
      (places.getLsbD j = true ∧ p[j]? = some .star) ∨
        ∃ i n, p[i]? = some n ∧ places.getLsbD i = true ∧ n.accepts c = true ∧ j = i + 1 := by
    intro j
    rw [BitVec.getLsbD_or, Bool.or_eq_true, BitVec.getLsbD_and, Bool.and_eq_true, has_stars hp,
      has_taken hk]
    simp
  refine reached_fill hp (fun u => ?_) fun j hj => ?_
  · rw [List.append_assoc, List.singleton_append, h.leads (c :: u)]
    constructor
    · rintro ⟨i, hi, hm⟩
      rcases matches_cons_of_reached h.closed i hi hm with ⟨i, h1, h2, h3⟩ | ⟨i, n, h1, h2, h3, h4⟩
      · exact ⟨i, (hnext i).mpr (.inl ⟨h1, h2⟩), h3⟩
      · exact ⟨i + 1, (hnext _).mpr (.inr ⟨i, n, h2, h1, h3, rfl⟩), h4⟩
    · rintro ⟨j, hj, hm⟩
      rcases (hnext j).mp hj with ⟨h1, h2⟩ | ⟨i, n, h1, h2, h3, rfl⟩
      · refine ⟨j, h1, ?_⟩
        rw [drop_of_getElem? h2] at hm ⊢
        exact .take hm
      · exact ⟨i, h2, by rw [drop_of_getElem? h1]; exact .one h3 hm⟩
  · rcases (hnext j).mp hj with ⟨h1, _⟩ | ⟨i, n, h1, _, _, rfl⟩
    · exact h.inside j h1
    · exact lt_of_getElem? h1

theorem end_of_matches_nil {p : List Node} {places : Places}
    (hin : ∀ i, places.getLsbD i = true → i ≤ p.length)
    (hc : ∀ i, places.getLsbD i = true → p[i]? = some .star → places.getLsbD (i + 1) = true)
    (i : Nat) (hi : places.getLsbD i = true) (hm : Matches (p.drop i) []) :
    places.getLsbD p.length = true := by
  cases hn : p[i]? with
  | none =>
    have := List.getElem?_eq_none_iff.mp hn
    have := hin i hi
    rwa [show p.length = i by omega]
  | some n =>
    have hlt := lt_of_getElem? hn
    rw [drop_of_getElem? hn] at hm
    cases hm with
    | skip hm => exact end_of_matches_nil hin hc (i + 1) (hc i hi hn) hm
termination_by p.length - i

/-- What was read matches when the end of the pattern is reached. -/
theorem Reached.matches_iff {p : List Node} {s : List Nat} {places : Places}
    (h : Reached p s places) : Matches p s ↔ places.getLsbD p.length = true := by
  have := h.leads []
  rw [List.append_nil] at this
  rw [this]
  constructor
  · rintro ⟨i, hi, hm⟩
    exact end_of_matches_nil h.inside h.closed i hi hm
  · exact fun he => ⟨p.length, he, by simpa using .nil⟩

/-! ## The loop -/

/-- Which of the prefixes that match is asked for. -/
inductive Extent where
  | shortest
  | longest
  deriving DecidableEq

/-- The loop of `prefix` when `offset` characters were read and `t` is left. -/
def go (p : List Node) (extent : Extent) (places : Places) (offset : Nat) (longest : Option Nat)
    (t : List Nat) : Option Nat :=
  if places &&& place p.length ≠ 0 ∧ extent = .shortest then some offset
  else
    let longest := if places &&& place p.length ≠ 0 then some offset else longest
    match t with
    | [] => longest
    | c :: rest =>
      if places = 0 then longest
      else if places &&& stars p &&& place p.length >>> 1 ≠ 0 then some (offset + (c :: rest).length)
      else go p extent (step p c places) (offset + 1) longest rest

/-- The length of a prefix of `t` that matches `p`, found in one reading. -/
def «prefix» (p : List Node) (extent : Extent) (t : List Nat) : Option Nat :=
  go p extent (start p) 0 none t

/-- The last part is a `*` that is reached: whatever follows matches. -/
theorem last_star {p : List Node} {s : List Nat} {places : Places} (hp : p.length ≤ mostPlaces)
    (h : Reached p s places) (hs : places &&& stars p &&& place p.length >>> 1 ≠ 0) :
    ∀ u, Matches p (s ++ u) := by
  obtain ⟨i, hi⟩ := not_zero_iff.mp hs
  have hlt : p.length < 128 := by simp [mostPlaces] at hp; omega
  rw [BitVec.getLsbD_and, BitVec.getLsbD_and, Bool.and_eq_true, Bool.and_eq_true, has_stars hp,
    BitVec.getLsbD_ushiftRight, has_place hlt] at hi
  obtain ⟨⟨h1, h2⟩, h3⟩ := hi
  intro u
  refine (h.leads u).mpr ⟨i, h1, ?_⟩
  rw [drop_of_getElem? h2, List.drop_eq_nil_of_le (by omega)]
  exact .of_drop u.length (by simpa using .nil)

/-- The greatest `k < n` that `P` holds for. -/
def below (P : Nat → Bool) : Nat → Option Nat
  | 0 => none
  | n + 1 => greatest P n

theorem greatest_eq_below (P : Nat → Bool) (n : Nat) :
    greatest P n = if P n then some n else below P n := by
  cases n <;> rfl

theorem greatest_of_top {P : Nat → Bool} {n : Nat} (h : P n = true) : greatest P n = some n := by
  rw [greatest_eq_below, ite_eq_left h]

theorem greatest_beyond {P : Nat → Bool} {n m : Nat} (h : ∀ k, n < k → k ≤ n + m → P k = false) :
    greatest P (n + m) = greatest P n := by
  induction m with
  | zero => rfl
  | succ m ih =>
    rw [show n + (m + 1) = (n + m) + 1 by omega, greatest_eq_below,
      h (n + m + 1) (by omega) (by omega)]
    exact ih fun k h1 h2 => h k h1 (by omega)

theorem go_longest {p : List Node} (hp : p.length ≤ mostPlaces) (t : List Nat) :
    ∀ (s : List Nat) (places : Places), Reached p s places →
      go p .longest places s.length (below (fun k => matchesFast p ((s ++ t).take k)) s.length) t =
        greatest (fun k => matchesFast p ((s ++ t).take k)) (s ++ t).length := by
  have hlt : p.length < 128 := by simp [mostPlaces] at hp; omega
  induction t with
  | nil =>
    intro s places h
    have hhere : matchesFast p s = true ↔ places &&& place p.length ≠ 0 := by
      rw [matchesFast_iff, h.matches_iff, meets_place hlt]
    simp only [go, List.append_nil, greatest_eq_below, List.take_length]
    simp [hhere]
  | cons c t ih =>
    intro s places h
    have hhere : matchesFast p s = true ↔ places &&& place p.length ≠ 0 := by
      rw [matchesFast_iff, h.matches_iff, meets_place hlt]
    have hnow : (if places &&& place p.length ≠ 0 then some s.length
        else below (fun k => matchesFast p ((s ++ c :: t).take k)) s.length) =
        greatest (fun k => matchesFast p ((s ++ c :: t).take k)) s.length := by
      rw [greatest_eq_below]
      simp only [List.take_left, hhere]
    have hbeyond : ∀ k, s.length < k → (s ++ c :: t).take k = s ++ (c :: t).take (k - s.length) := by
      intro k hk
      rw [List.take_append, List.take_of_length_le (by omega)]
    rw [go, ite_eq_right (by simp)]
    simp only [hnow]
    split
    · next hz =>
      rw [List.length_append]
      refine (greatest_beyond fun k h1 _ => ?_).symm
      rw [hbeyond k h1, Bool.eq_false_iff]
      intro hm
      obtain ⟨i, hi, _⟩ := (h.leads _).mp ((matchesFast_iff _ _).mp hm)
      simp [hz] at hi
    · split
      · next hs =>
        rw [← List.length_append]
        refine (greatest_of_top ?_).symm
        rw [List.take_length, matchesFast_iff]
        exact last_star hp h hs _
      · have := ih (s ++ [c]) (step p c places) (reached_step c hp h)
        simpa [below] using this

theorem go_shortest {p : List Node} (hp : p.length ≤ mostPlaces) (t : List Nat) :
    ∀ (s : List Nat) (places : Places), Reached p s places →
      (∀ k, k < s.length → matchesFast p ((s ++ t).take k) = false) →
      go p .shortest places s.length none t =
        least (fun k => matchesFast p ((s ++ t).take k)) (s ++ t).length := by
  have hlt : p.length < 128 := by simp [mostPlaces] at hp; omega
  induction t with
  | nil =>
    intro s places h hbefore
    have hhere : matchesFast p s = true ↔ places &&& place p.length ≠ 0 := by
      rw [matchesFast_iff, h.matches_iff, meets_place hlt]
    by_cases he : places &&& place p.length ≠ 0
    · rw [go, ite_eq_left ⟨he, rfl⟩]
      exact (least_eq_some.mpr ⟨by simp, by simpa using hhere.mpr he, hbefore⟩).symm
    · rw [go, ite_eq_right fun hc => he hc.1]
      simp only [he, ite_false]
      refine (least_eq_none.mpr fun k hk => ?_).symm
      by_cases hks : k < s.length
      · exact hbefore k hks
      · have : k = s.length := by simp at hk; omega
        subst this
        rw [List.take_left, Bool.eq_false_iff]
        exact fun hm => he (hhere.mp hm)
  | cons c t ih =>
    intro s places h hbefore
    have hhere : matchesFast p s = true ↔ places &&& place p.length ≠ 0 := by
      rw [matchesFast_iff, h.matches_iff, meets_place hlt]
    by_cases he : places &&& place p.length ≠ 0
    · rw [go, ite_eq_left ⟨he, rfl⟩]
      exact (least_eq_some.mpr ⟨by simp, by simpa using hhere.mpr he, hbefore⟩).symm
    · have hupto : ∀ k, k ≤ s.length → matchesFast p ((s ++ c :: t).take k) = false := by
        intro k hk
        by_cases hks : k < s.length
        · exact hbefore k hks
        · have : k = s.length := by omega
          subst this
          rw [List.take_left, Bool.eq_false_iff]
          exact fun hm => he (hhere.mp hm)
      rw [go, ite_eq_right fun hc => he hc.1]
      simp only [he, ite_false]
      split
      · next hz =>
        refine (least_eq_none.mpr fun k _ => ?_).symm
        by_cases hks : k ≤ s.length
        · exact hupto k hks
        · rw [List.take_append, List.take_of_length_le (by omega), Bool.eq_false_iff]
          intro hm
          obtain ⟨i, hi, _⟩ := (h.leads _).mp ((matchesFast_iff _ _).mp hm)
          simp [hz] at hi
      · split
        · next hs =>
          -- Not possible: the end would be reached too, and the loop would have stopped above.
          have := last_star hp h hs []
          rw [List.append_nil, h.matches_iff] at this
          exact absurd ((meets_place hlt).mpr this) he
        · have := ih (s ++ [c]) (step p c places) (reached_step c hp h)
            (fun k hk => by simpa using hupto k (by simp at hk; omega))
          simpa using this

theorem prefix_longest {p : List Node} (hp : p.length ≤ mostPlaces) (t : List Nat) :
    «prefix» p .longest t = General.longestPrefix (matchesFast p) t := by
  simpa [«prefix», General.longestPrefix, below] using go_longest hp t [] _ (reached_start hp)

theorem prefix_shortest {p : List Node} (hp : p.length ≤ mostPlaces) (t : List Nat) :
    «prefix» p .shortest t = General.shortestPrefix (matchesFast p) t := by
  simpa [«prefix», General.shortestPrefix] using go_shortest hp t [] _ (reached_start hp)

/-! ## Looking for the first part that matches -/

/-- The part before the first `*`. -/
def head (p : List Node) : List Node := p.takeWhile (· ≠ .star)

/-- Whether the crate can tell by the first character of the pattern that no match starts
where `t` does. It looks for ASCII characters only. -/
def misses : List Node → List Nat → Bool
  | .lit f :: _, t => f < 128 && t.head? != some f
  | _, _ => false

/-- Whether the pattern has a `*` and is short enough for one reading, and `t` starts with
what comes before the first `*`. -/
def headMatches (p : List Node) (t : List Nat) : Bool :=
  decide (.star ∈ p) && decide (p.length ≤ mostPlaces) && («prefix» (head p) .shortest t).isSome

/-- The loop of `Pattern::find`, when `offset` characters were passed over and `t` is left.
`longest` tells the longest prefix that matches. -/
def findFrom (p : List Node) (longest : List Nat → Option Nat) (offset : Nat) :
    List Nat → Option (Nat × Nat)
  | [] =>
    if misses p [] then none else (longest []).map fun length => (offset, offset + length)
  | c :: t =>
    if misses p (c :: t) then findFrom p longest (offset + 1) t
    else
      match longest (c :: t) with
      | some length => some (offset, offset + length)
      | none => if headMatches p (c :: t) then none else findFrom p longest (offset + 1) t

theorem longestPrefix_eq_none {M : List Nat → Bool} {t : List Nat} :
    General.longestPrefix M t = none ↔ ∀ a, a <+: t → M a = false := by
  rw [General.longestPrefix, greatest_eq_none]
  constructor
  · intro h a ha
    have := h a.length ha.length_le
    rwa [← List.prefix_iff_eq_take.mp ha] at this
  · exact fun h k _ => h _ (List.take_prefix k t)

theorem misses_sound {p : List Node} {t : List Nat} (h : misses p t = true) :
    General.longestPrefix (matchesFast p) t = none := by
  unfold misses at h
  split at h
  · next f p t =>
    simp only [Bool.and_eq_true, decide_eq_true_iff, bne_iff_ne] at h
    refine longestPrefix_eq_none.mpr fun a ha => Bool.eq_false_iff.mpr fun hm => ?_
    obtain ⟨b, rfl⟩ := ha
    cases (matchesFast_iff _ _).mp hm with
    | one hf _ =>
      simp only [Node.accepts, beq_iff_eq] at hf
      exact h.2 (by simp [hf])
  · cases h

theorem _root_.Ponsh.Pattern.Matches.append_inv {p q : List Node} {t : List Nat} (h : Matches (p ++ q) t) :
    ∃ a b, t = a ++ b ∧ Matches p a ∧ Matches q b := by
  generalize hr : p ++ q = r at h
  induction h generalizing p with
  | nil =>
    obtain ⟨rfl, rfl⟩ := List.append_eq_nil_iff.mp hr
    exact ⟨[], [], rfl, .nil, .nil⟩
  | @one n r c t ha h ih =>
    cases p with
    | nil => exact ⟨[], c :: t, rfl, .nil, by rw [List.nil_append] at hr; exact hr ▸ .one ha h⟩
    | cons m p =>
      simp only [List.cons_append, List.cons.injEq] at hr
      obtain ⟨rfl, hr⟩ := hr
      obtain ⟨a, b, rfl, h1, h2⟩ := ih hr
      exact ⟨c :: a, b, rfl, .one ha h1, h2⟩
  | @skip r t h ih =>
    cases p with
    | nil => exact ⟨[], t, rfl, .nil, by rw [List.nil_append] at hr; exact hr ▸ .skip h⟩
    | cons m p =>
      simp only [List.cons_append, List.cons.injEq] at hr
      obtain ⟨rfl, hr⟩ := hr
      obtain ⟨a, b, rfl, h1, h2⟩ := ih hr
      exact ⟨a, b, rfl, .skip h1, h2⟩
  | @take r c t h ih =>
    cases p with
    | nil => exact ⟨[], c :: t, rfl, .nil, by rw [List.nil_append] at hr; exact hr ▸ .take h⟩
    | cons m p =>
      obtain ⟨a, b, rfl, h1, h2⟩ := ih hr
      simp only [List.cons_append, List.cons.injEq] at hr
      obtain ⟨rfl, _⟩ := hr
      exact ⟨c :: a, b, rfl, .take h1, h2⟩

theorem _root_.Ponsh.Pattern.Matches.append {p q : List Node} {a b : List Nat} (hp : Matches p a) (hq : Matches q b) :
    Matches (p ++ q) (a ++ b) := by
  induction hp with
  | nil => exact hq
  | one ha _ ih => exact .one ha ih
  | skip _ ih => exact .skip ih
  | take _ ih => exact .take ih

/-- Parts that each stand for one character match as many characters. -/
theorem _root_.Ponsh.Pattern.Matches.length_eq {p : List Node} {a : List Nat} (hs : ∀ n ∈ p, n ≠ .star)
    (h : Matches p a) : a.length = p.length := by
  induction h with
  | nil => rfl
  | one _ _ ih => simp [ih fun n hn => hs n (by simp [hn])]
  | skip | take => exact absurd rfl (hs .star (by simp))

/-- If the text matches up to the `*` and nothing that follows it here matches what follows
the `*`, then no later start matches either: the `*` could have taken what lies between. -/
theorem no_later_start {h q : List Node} (hs : ∀ n ∈ h, n ≠ .star) {t t' : List Nat}
    (hh : ∃ a, a <+: t ∧ Matches h a) (hl : t' <:+ t)
    (hn : ∀ a, a <+: t → ¬ Matches (h ++ .star :: q) a) :
    ∀ a, a <+: t' → ¬ Matches (h ++ .star :: q) a := by
  rintro w ⟨z, rfl⟩ hm
  obtain ⟨x, rfl⟩ := hl
  obtain ⟨y, hy, hhy⟩ := hh
  obtain ⟨a, b, rfl, h1, h2⟩ := hm.append_inv
  obtain ⟨k, hk⟩ := h2.star_inv
  -- The text is what `h` matches at the start, what the `*` takes, and what `q` matches.
  have hy' : y <+: x ++ a ++ b.take k := by
    refine List.prefix_of_prefix_length_le hy ⟨b.drop k ++ z, ?_⟩ ?_
    · rw [List.append_assoc, ← List.append_assoc (b.take k), List.take_append_drop]; simp
    · have := h1.length_eq hs
      have := hhy.length_eq hs
      simp; omega
  obtain ⟨m, hm⟩ := hy'
  refine hn (y ++ (m ++ b.drop k)) ⟨z, ?_⟩ (hhy.append (.of_drop m.length (by simpa using hk)))
  rw [← List.append_assoc y, hm, List.append_assoc (x ++ a), List.take_append_drop]; simp

theorem head_split {p : List Node} (h : .star ∈ p) : ∃ q, p = head p ++ .star :: q := by
  induction p with
  | nil => cases h
  | cons n p ih =>
    by_cases hn : n = .star
    · exact ⟨p, by simp [head, hn]⟩
    · obtain ⟨q, hq⟩ := ih (by simpa [Ne.symm hn] using h)
      refine ⟨q, ?_⟩
      have : head (n :: p) = n :: head p := by simp [head, hn]
      rw [this, List.cons_append, ← hq]

theorem headMatches_sound {p : List Node} {t t' : List Nat} (h : headMatches p t = true)
    (hl : t' <:+ t) (hn : General.longestPrefix (matchesFast p) t = none) :
    General.longestPrefix (matchesFast p) t' = none := by
  simp only [headMatches, Bool.and_eq_true, decide_eq_true_iff] at h
  obtain ⟨⟨hstar, hp⟩, hh⟩ := h
  have hlen : (head p).length ≤ mostPlaces :=
    Nat.le_trans (List.takeWhile_prefix _).length_le hp
  rw [prefix_shortest hlen, Option.isSome_iff_exists] at hh
  obtain ⟨k, hk⟩ := hh
  have hk := (least_eq_some.mp hk).2.1
  obtain ⟨q, hq⟩ := head_split hstar
  have hs : ∀ n ∈ head p, n ≠ .star := fun n hn => by
    have : (p.takeWhile fun n => decide (n ≠ Node.star)).all (fun n => decide (n ≠ Node.star)) = true :=
      List.all_takeWhile
    simpa using List.all_eq_true.mp this n hn
  rw [longestPrefix_eq_none] at hn ⊢
  intro a ha
  rw [Bool.eq_false_iff, Ne, matchesFast_iff, hq]
  refine no_later_start hs ⟨_, List.take_prefix k t, (matchesFast_iff _ _).mp hk⟩ hl ?_ a ha
  intro a ha hm
  rw [← hq, ← matchesFast_iff, hn a ha] at hm
  cases hm

theorem least_succ (P : Nat → Bool) (n : Nat) :
    least P (n + 1) = if P 0 then some 0 else (least (fun k => P (k + 1)) n).map (· + 1) := by
  induction n with
  | zero => cases h0 : P 0 <;> cases h1 : P 1 <;> simp [least, h0, h1]
  | succ n ih =>
    rw [least, ih]
    cases h0 : P 0 with
    | true => simp
    | false =>
      simp only [Bool.false_eq_true, ite_false, least]
      cases least (fun k => P (k + 1)) n with
      | some k => simp
      | none => by_cases h : P (n + 1 + 1) = true <;> simp [h]

theorem find_cons (M : List Nat → Bool) (c : Nat) (t : List Nat) :
    General.find M (c :: t) =
      match General.longestPrefix M (c :: t) with
      | some length => some (0, length)
      | none => (General.find M t).map fun found => (found.1 + 1, found.2 + 1) := by
  rw [General.find, List.length_cons, least_succ]
  cases h : General.longestPrefix M (c :: t) with
  | some length => simp [h]
  | none =>
    simp only [List.drop_zero, h, Option.isSome_none, Bool.false_eq_true, ite_false,
      List.drop_succ_cons, General.find]
    cases least (fun k => (General.longestPrefix M (t.drop k)).isSome) t.length with
    | none => rfl
    | some s =>
      simp only [Option.map_some, List.drop_succ_cons, Option.map_map]
      congr 1
      funext length
      simp; omega

theorem find_eq_none {M : List Nat → Bool} {t : List Nat}
    (h : ∀ t', t' <:+ t → General.longestPrefix M t' = none) : General.find M t = none := by
  have : least (fun s => (General.longestPrefix M (t.drop s)).isSome) t.length = none :=
    least_eq_none.mpr fun k _ => by simp [h _ (List.drop_suffix k t)]
  rw [General.find, this]

theorem findFrom_eq {p : List Node} {longest : List Nat → Option Nat}
    (hl : ∀ t, longest t = General.longestPrefix (matchesFast p) t) (t : List Nat) :
    ∀ offset, findFrom p longest offset t =
      (General.find (matchesFast p) t).map fun found => (offset + found.1, offset + found.2) := by
  induction t with
  | nil =>
    intro offset
    have hf : General.find (matchesFast p) [] =
        (General.longestPrefix (matchesFast p) []).map fun length => (0, length) := by
      cases h : General.longestPrefix (matchesFast p) [] <;> simp [General.find, least, h]
    rw [findFrom, hl, hf]
    split
    · next h => rw [misses_sound h]; rfl
    · cases General.longestPrefix (matchesFast p) [] <;> rfl
  | cons c t ih =>
    intro offset
    have later : ((General.find (matchesFast p) t).map fun found => (found.1 + 1, found.2 + 1)).map
        (fun found => (offset + found.1, offset + found.2)) = findFrom p longest (offset + 1) t := by
      rw [ih, Option.map_map]
      congr 1
      funext found
      simp only [Function.comp_apply, Prod.mk.injEq]; omega
    rw [findFrom, find_cons, hl]
    split
    · next h => rw [misses_sound h]; exact later.symm
    · cases h : General.longestPrefix (matchesFast p) (c :: t) with
      | some length => rfl
      | none =>
        simp only
        split
        · next hh =>
          rw [find_eq_none fun t' ht => headMatches_sound hh (ht.trans (List.suffix_cons c t)) h]
          rfl
        · exact later.symm

end Reading

/-! ## The questions as the crate answers them -/

/-- The length of the shortest prefix of `t` that matches `p`. -/
def shortestPrefix (p : List Node) (t : List Nat) : Option Nat :=
  match Affix.of p with
  | some a => a.shortestPrefix t
  | none =>
    if p.length ≤ Reading.mostPlaces then Reading.«prefix» p .shortest t
    else General.shortestPrefix (matchesFast p) t

/-- The length of the longest prefix of `t` that matches `p`. -/
def longestPrefix (p : List Node) (t : List Nat) : Option Nat :=
  match Affix.of p with
  | some a => a.longestPrefix t
  | none =>
    if p.length ≤ Reading.mostPlaces then Reading.«prefix» p .longest t
    else General.longestPrefix (matchesFast p) t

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
  | none => Reading.findFrom p (longestPrefix p) 0 t

theorem shortestPrefix_eq (p : List Node) (t : List Nat) :
    shortestPrefix p t = General.shortestPrefix (matchesFast p) t := by
  unfold shortestPrefix
  cases h : Affix.of p with
  | none =>
    simp only
    split
    · next hp => exact Reading.prefix_shortest hp t
    · rfl
  | some a => rw [← Affix.pattern_of h]; exact a.shortestPrefix_eq t

theorem longestPrefix_eq (p : List Node) (t : List Nat) :
    longestPrefix p t = General.longestPrefix (matchesFast p) t := by
  unfold longestPrefix
  cases h : Affix.of p with
  | none =>
    simp only
    split
    · next hp => exact Reading.prefix_longest hp t
    · rfl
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
  | none =>
    simp only
    rw [Reading.findFrom_eq (longestPrefix_eq p) t 0]
    simp
  | some a => rw [← Affix.pattern_of h]; exact a.find_eq t

end Ponsh.Pattern
