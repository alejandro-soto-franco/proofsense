namespace CoreFixture

theorem identity (n : Nat) : n = n := rfl

theorem usedHypothesis (P : Prop) (h : P) : h = h := rfl

theorem simpleAnd (P Q : Prop) (h : P ∧ Q) : P := h.1

-- The same hypotheses give different conclusions when R moves under the implication.
theorem outer (P Q R : Prop) (h : (P → Q) ∧ R) : (P → Q) ∧ R := h

theorem inner (P Q R : Prop) (h : (P → Q) ∧ R) : P → Q ∧ R :=
  fun p => ⟨h.1 p, h.2⟩

theorem separates : (False → True ∧ False) ∧ ¬ ((False → True) ∧ False) :=
  ⟨False.elim, fun h => h.2⟩

theorem mixed (P Q R : Prop) : (P ∨ Q) ∧ R ↔ (P ∨ Q) ∧ R := Iff.rfl

-- Negative controls. These declarations are deliberately not trusted proofs.
axiom unwarranted : False
theorem usesAxiom : False := unwarranted
theorem usesSorry : False := sorryAx False true

end CoreFixture
