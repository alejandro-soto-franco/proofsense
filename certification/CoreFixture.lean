namespace CoreFixture

theorem identity (n : Nat) : n = n := rfl

theorem usedHypothesis (P : Prop) (h : P) : h = h := rfl

theorem simpleAnd (P Q : Prop) (h : P ∧ Q) : P := h.1

-- Negative controls. These declarations are deliberately not trusted proofs.
axiom unwarranted : False
theorem usesAxiom : False := unwarranted
theorem usesSorry : False := sorryAx False true

end CoreFixture
