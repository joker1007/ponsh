/-!
# Shell patterns without groups

What it means for a text to match a pattern of literal characters, `?`, `*` and bracket
expressions, and a proof that the matcher of `ponsh-pattern` (`without_groups` in
`crates/ponsh-pattern/src/matcher.rs`) decides exactly that.

Characters are numbers here. How bytes become characters, and the groups of extended
patterns, are outside this model.
-/

namespace Ponsh.Pattern

/-- One part of a pattern. -/
inductive Node where
  /-- A character that must appear as it is. -/
  | lit (c : Nat)
  /-- `?` -/
  | any
  /-- `*` -/
  | star
  /-- `[...]`, as ranges of characters, or `[!...]` when `negated`. -/
  | set (negated : Bool) (ranges : List (Nat × Nat))
  deriving Repr, DecidableEq

/-- Whether a part that stands for one character stands for `c`. -/
def Node.accepts : Node → Nat → Bool
  | .lit l, c => l == c
  | .any, _ => true
  | .star, _ => false
  | .set negated ranges, c => (ranges.any fun r => r.1 ≤ c && c ≤ r.2) != negated

/-- The specification: the whole of a text matches a pattern. -/
inductive Matches : List Node → List Nat → Prop where
  | nil : Matches [] []
  | one {n p c t} : n.accepts c = true → Matches p t → Matches (n :: p) (c :: t)
  | skip {p t} : Matches p t → Matches (.star :: p) t
  | take {p c t} : Matches (.star :: p) t → Matches (.star :: p) (c :: t)

/-- Where to go on when the match gets stuck: the pattern after the latest `*`, and the
text that was read since that `*` was last tried. -/
abbrev Retry := Option (List Node × List Nat)

/-- The state to go on from when the match is stuck at `t`: the latest `*` takes one more
character. -/
def retryState (t : List Nat) : Retry → Option (List Node × List Nat)
  | none => none
  | some (ps, u) =>
    match u ++ t with
    | [] => none
    | _ :: rest => some (ps, rest)

/-- What bounds the number of times the latest `*` can still take a character. -/
def bound (t : List Nat) : Retry → Nat
  | none => t.length + 1
  | some (_, u) => u.length + t.length

theorem retryState_some {t : List Nat} {r : Retry} {ps : List Node} {rest : List Nat}
    (h : retryState t r = some (ps, rest)) :
    ∃ u d, r = some (ps, u) ∧ u ++ t = d :: rest := by
  cases r with
  | none => simp [retryState] at h
  | some pair =>
    obtain ⟨ps', u⟩ := pair
    simp only [retryState] at h
    split at h
    · simp at h
    · next d rest' heq =>
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      exact ⟨u, d, rfl, heq⟩

theorem bound_retry {t : List Nat} {r : Retry} {ps : List Node} {rest : List Nat}
    (h : retryState t r = some (ps, rest)) : rest.length + 1 = bound t r := by
  obtain ⟨u, d, rfl, heq⟩ := retryState_some h
  have := congrArg List.length heq
  simp only [List.length_append, List.length_cons] at this
  simp [bound]; omega

/-- The retry state after the character `c` was read. -/
def read (c : Nat) : Retry → Retry
  | none => none
  | some (ps, u) => some (ps, u ++ [c])

theorem bound_read (c : Nat) (t : List Nat) (r : Retry) : bound t (read c r) ≤ bound (c :: t) r := by
  cases r <;> simp [bound, read] <;> omega

theorem bound_fresh (t : List Nat) (ps : List Node) : bound t (some (ps, [])) = t.length := by
  simp [bound]

theorem bound_star (t : List Nat) (r : Retry) : t.length ≤ bound t r := by
  cases r <;> simp [bound] <;> omega

/-- The matcher, as the loop of `without_groups`: when a `*` fails to match the rest, only
the latest `*` takes one more character. -/
def run (p : List Node) (t : List Nat) (r : Retry) : Bool :=
  match p, t with
  | [], [] => true
  | [], c :: t' =>
    match _h : retryState (c :: t') r with
    | none => false
    | some (ps, rest) => run ps rest (some (ps, []))
  | .star :: p', t => if p' = [] then true else run p' t (some (p', []))
  | _ :: _, [] =>
    match _h : retryState [] r with
    | none => false
    | some (ps, rest) => run ps rest (some (ps, []))
  | n :: p', c :: t' =>
    if n.accepts c then run p' t' (read c r)
    else
      match _h : retryState (c :: t') r with
      | none => false
      | some (ps, rest) => run ps rest (some (ps, []))
termination_by (bound t r, p.length)
decreasing_by
  all_goals first
    | exact Prod.Lex.right' _ (bound_read _ _ _) (by simp)
    | exact Prod.Lex.right' _ (bound_fresh _ _ ▸ bound_star _ _) (by simp)
    | (have hb := bound_retry ‹retryState _ _ = some _›; apply Prod.Lex.left; rw [bound_fresh]; omega)

/-- Whether the whole of `t` matches `p`, by the matcher. -/
def matchesFast (p : List Node) (t : List Nat) : Bool := run p t none

#guard matchesFast [.lit 1, .star, .any] [1, 5, 6, 7]
#guard !matchesFast [.star, .lit 1, .star, .lit 2] [1, 1, 3]
#guard matchesFast [.star, .lit 1, .lit 2] [1, 1, 2]
#guard matchesFast [.set true [(1, 3)], .star] [4]

/-! ## The matcher decides the specification -/

theorem Matches.of_drop {p : List Node} :
    ∀ {t : List Nat} (k : Nat), Matches p (t.drop k) → Matches (.star :: p) t
  | _, 0, h => .skip (by simpa using h)
  | [], _ + 1, h => .skip (by simpa using h)
  | _ :: _, k + 1, h => .take (Matches.of_drop k (by simpa using h))

theorem Matches.star_inv {p : List Node} {t : List Nat} (h : Matches (.star :: p) t) :
    ∃ k, Matches p (t.drop k) := by
  generalize hq : Node.star :: p = q at h
  induction h with
  | nil => cases hq
  | one ha _ _ => cases hq; simp [Node.accepts] at ha
  | skip h _ => cases hq; exact ⟨0, by simpa using h⟩
  | take _ ih => cases hq; obtain ⟨k, hk⟩ := ih rfl; exact ⟨k + 1, by simpa using hk⟩

/-- Parts that each stand for one character take as many characters as there are parts. -/
theorem Matches.drop_singles {pre q : List Node} (hs : ∀ n ∈ pre, n ≠ .star) :
    ∀ {s : List Nat}, Matches (pre ++ q) s → Matches q (s.drop pre.length) := by
  induction pre with
  | nil => intro s h; simpa using h
  | cons n pre ih =>
    intro s h
    have hn : n ≠ .star := hs n (by simp)
    cases h with
    | one _ h => simpa using ih (fun m hm => hs m (by simp [hm])) h
    | skip _ => exact absurd rfl hn
    | take _ => exact absurd rfl hn

theorem not_matches_nil_cons {c : Nat} {t : List Nat} : ¬ Matches [] (c :: t) := by
  intro h; cases h

theorem not_matches_cons_nil {n : Node} {p : List Node} (hn : n ≠ .star) :
    ¬ Matches (n :: p) [] := by
  intro h; cases h; exact absurd rfl hn

theorem not_matches_reject {n : Node} {p : List Node} {c : Nat} {t : List Nat}
    (hn : n ≠ .star) (ha : ¬ n.accepts c = true) : ¬ Matches (n :: p) (c :: t) := by
  intro h
  cases h with
  | one ha' _ => exact ha ha'
  | skip _ => exact absurd rfl hn
  | take _ => exact absurd rfl hn

/-- A later try of the latest `*` matches. -/
def Future (t : List Nat) : Retry → Prop
  | none => False
  | some (ps, u) => ∃ k, Matches ps ((u ++ t).drop (k + 1))

/-- The pattern after the latest `*` is what is left of the pattern, after parts that each
took one of the characters read since. -/
def Inv (p : List Node) : Retry → Prop
  | none => True
  | some (ps, u) => ∃ pre, ps = pre ++ p ∧ (∀ n ∈ pre, n ≠ .star) ∧ pre.length = u.length

theorem future_of_retry {t : List Nat} {r : Retry} {ps : List Node} {rest : List Nat}
    (h : retryState t r = some (ps, rest))
    (hm : Matches ps rest ∨ Future rest (some (ps, []))) : Future t r := by
  obtain ⟨u, d, rfl, heq⟩ := retryState_some h
  simp only [Future, heq]
  rcases hm with hm | ⟨k, hk⟩
  · exact ⟨0, by simpa using hm⟩
  · exact ⟨k + 1, by simpa using hk⟩

theorem retry_of_future {p : List Node} {t : List Nat} {r : Retry}
    (hi : Inv p r) (hn : ¬ Matches p t) (hf : Future t r) :
    ∃ ps rest, retryState t r = some (ps, rest) ∧
      (Matches ps rest ∨ Future rest (some (ps, []))) := by
  cases r with
  | none => exact absurd hf (by simp [Future])
  | some pair =>
    obtain ⟨ps, u⟩ := pair
    obtain ⟨pre, rfl, _, hl⟩ := hi
    obtain ⟨k, hk⟩ := hf
    cases hrt : u ++ t with
    | nil =>
      have hu : u = [] := (List.append_eq_nil_iff.mp hrt).1
      have ht : t = [] := (List.append_eq_nil_iff.mp hrt).2
      subst hu ht
      have : pre = [] := List.eq_nil_of_length_eq_zero (by simpa using hl)
      subst this
      exact absurd (by simpa using hk) hn
    | cons d rest =>
      refine ⟨pre ++ p, rest, by simp [retryState, hrt], ?_⟩
      rw [hrt] at hk
      cases k with
      | zero => exact .inl (by simpa using hk)
      | succ j => exact .inr ⟨j, by simpa using hk⟩

theorem future_read {c : Nat} {t : List Nat} {r : Retry} :
    Future t (read c r) ↔ Future (c :: t) r := by
  cases r with
  | none => simp [Future, read]
  | some pair => simp [Future, read]

theorem inv_read {n : Node} {p : List Node} {r : Retry} (c : Nat) (hn : n ≠ .star)
    (hi : Inv (n :: p) r) : Inv p (read c r) := by
  cases r with
  | none => trivial
  | some pair =>
    obtain ⟨ps, u⟩ := pair
    obtain ⟨pre, rfl, hs, hl⟩ := hi
    refine ⟨pre ++ [n], by simp, ?_, by simp [hl]⟩
    intro m hm
    rcases List.mem_append.mp hm with hm | hm
    · exact hs m hm
    · simpa [List.mem_singleton.mp hm] using hn

theorem inv_fresh (ps : List Node) : Inv ps (some (ps, [])) :=
  ⟨[], by simp, by simp, rfl⟩

theorem matches_cons_inv {n : Node} {p : List Node} {c : Nat} {t : List Nat}
    (hn : n ≠ .star) (h : Matches (n :: p) (c :: t)) : Matches p t := by
  cases h with
  | one _ h => exact h
  | skip _ => exact absurd rfl hn
  | take _ => exact absurd rfl hn

/-- The heart of the matter: if a later try of an earlier `*` matches, then so does a try
of the `*` that the matcher has reached, so the earlier one can be forgotten. -/
theorem future_star {p : List Node} {t : List Nat} {r : Retry}
    (hi : Inv (.star :: p) r) (h : Matches (.star :: p) t ∨ Future t r) :
    Matches p t ∨ Future t (some (p, [])) := by
  have key : ∀ s, Matches (.star :: p) (t.drop s) → Matches p t ∨ Future t (some (p, [])) := by
    intro s hs
    obtain ⟨j, hj⟩ := hs.star_inv
    rw [List.drop_drop] at hj
    cases hsj : s + j with
    | zero => exact .inl (by simpa [hsj] using hj)
    | succ m => exact .inr ⟨m, by simpa [hsj] using hj⟩
  rcases h with h | hf
  · exact key 0 (by simpa using h)
  · cases r with
    | none => exact absurd hf (by simp [Future])
    | some pair =>
      obtain ⟨ps, u⟩ := pair
      obtain ⟨pre, rfl, hs, hl⟩ := hi
      obtain ⟨k, hk⟩ := hf
      have := Matches.drop_singles hs hk
      rw [List.drop_drop, hl] at this
      have hd : List.drop (u.length + (k + 1)) u = [] := List.drop_eq_nil_of_le (by omega)
      exact key (k + 1) (by simpa [List.drop_append, Nat.add_comm, hd] using this)

theorem run_sound (p : List Node) (t : List Nat) (r : Retry) (h : run p t r = true) :
    Matches p t ∨ Future t r := by
  fun_induction run p t r with
  | case1 => exact .inl .nil
  | case2 | case6 | case9 => cases h
  | case3 _ _ _ _ _ hr ih | case7 _ _ _ _ _ _ hr ih | case10 _ _ _ _ _ _ _ _ _ hr ih =>
    exact .inr (future_of_retry hr (ih h))
  | case4 _ t => exact .inl (.of_drop t.length (by simpa using .nil))
  | case5 _ _ _ _ ih =>
    rcases ih h with hm | ⟨k, hk⟩
    · exact .inl (.skip hm)
    · exact .inl (.of_drop (k + 1) (by simpa using hk))
  | case8 _ _ _ _ _ _ ha ih =>
    rcases ih h with hm | hf
    · exact .inl (.one ha hm)
    · exact .inr (future_read.mp hf)

theorem run_complete (p : List Node) (t : List Nat) (r : Retry) (hi : Inv p r)
    (h : Matches p t ∨ Future t r) : run p t r = true := by
  have stuck : ∀ {p t r}, Inv p r → ¬ Matches p t → (Matches p t ∨ Future t r) →
      ∃ ps rest, retryState t r = some (ps, rest) ∧
        (Matches ps rest ∨ Future rest (some (ps, []))) :=
    fun hi hn h => retry_of_future hi hn (h.resolve_left hn)
  fun_induction run p t r with
  | case1 | case4 => rfl
  | case2 _ _ _ hr =>
    obtain ⟨_, _, hs, _⟩ := stuck hi not_matches_nil_cons h
    simp [hr] at hs
  | case3 _ _ _ _ _ hr ih =>
    obtain ⟨_, _, hs, hm⟩ := stuck hi not_matches_nil_cons h
    simp only [hr, Option.some.injEq, Prod.mk.injEq] at hs
    obtain ⟨rfl, rfl⟩ := hs
    exact ih (inv_fresh _) hm
  | case5 _ _ _ _ ih => exact ih (inv_fresh _) (future_star hi h)
  | case6 _ _ _ hn hr =>
    obtain ⟨_, _, hs, _⟩ := stuck hi (not_matches_cons_nil (fun e => hn e)) h
    simp [hr] at hs
  | case7 _ _ _ hn _ _ hr ih =>
    obtain ⟨_, _, hs, hm⟩ := stuck hi (not_matches_cons_nil (fun e => hn e)) h
    simp only [hr, Option.some.injEq, Prod.mk.injEq] at hs
    obtain ⟨rfl, rfl⟩ := hs
    exact ih (inv_fresh _) hm
  | case8 _ _ _ c _ hn _ ih =>
    refine ih (inv_read c (fun e => hn e) hi) ?_
    rcases h with hm | hf
    · exact .inl (matches_cons_inv (fun e => hn e) hm)
    · exact .inr (future_read.mpr hf)
  | case9 _ _ _ _ _ hn ha hr =>
    obtain ⟨_, _, hs, _⟩ := stuck hi (not_matches_reject (fun e => hn e) ha) h
    simp [hr] at hs
  | case10 _ _ _ _ _ hn ha _ _ hr ih =>
    obtain ⟨_, _, hs, hm⟩ := stuck hi (not_matches_reject (fun e => hn e) ha) h
    simp only [hr, Option.some.injEq, Prod.mk.injEq] at hs
    obtain ⟨rfl, rfl⟩ := hs
    exact ih (inv_fresh _) hm

/-- The matcher says yes exactly for the texts that match. -/
theorem matchesFast_iff (p : List Node) (t : List Nat) : matchesFast p t = true ↔ Matches p t :=
  ⟨fun h => (run_sound p t none h).resolve_right (by simp [Future]),
   fun h => run_complete p t none trivial (.inl h)⟩

/-- Whether a text matches can be computed, by the matcher. -/
instance (p : List Node) (t : List Nat) : Decidable (Matches p t) :=
  decidable_of_iff _ (matchesFast_iff p t)

end Ponsh.Pattern
