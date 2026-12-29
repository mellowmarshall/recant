import Std

namespace Reversible

variable {n : Nat}

inductive Gate where
  | X (target : Nat)
  | CX (a : Nat) (neg : Bool) (target : Nat)
  | CCX (a : Nat) (neg : Bool) (b : Nat) (inv : Bool) (target : Nat)
  | F (a : Nat) (neg : Bool) (b c : Nat)

def toggle (s : BitVec n) (t : Nat) (enabled : Bool) :=
  s ^^^ (if enabled then (1#n <<< t) else 0#n)

def cx (s : BitVec n) (a : Nat) (p : Bool) (t : Nat) :=
  toggle s t (decide (a ≠ t) && (s.getLsbD a ^^ p))

def ccx (s : BitVec n) (a : Nat) (p : Bool) (b : Nat) (q : Bool) (t : Nat) :=
  toggle s t (decide (a ≠ t) && decide (b ≠ t) &&
              (s.getLsbD a ^^ p) && (s.getLsbD b ^^ q))

def evalGate (g : Gate) (s : BitVec n) : BitVec n :=
  match g with
  | .X t => toggle s t true
  | .CX a p t => cx s a p t
  | .CCX a p b q t => ccx s a p b q t
  | .F a p b c => cx (ccx (cx s b false c) a p c false b) b false c

def evalCircuit : List Gate → BitVec n → BitVec n
  | [], s => s
  | g :: gs, s => evalCircuit gs (evalGate g s)

def reverseCircuit (c : List Gate) := c.reverse

theorem twice (s : BitVec n) (t : Nat) (p : Bool) :
    toggle (toggle s t p) t p = s := by
  simp [toggle, BitVec.xor_assoc]

theorem other (s : BitVec n) (t a : Nat) (p : Bool) (h : a ≠ t) :
    (toggle s t p).getLsbD a = s.getLsbD a := by
  by_cases e : a < t
  · cases p <;> simp [toggle, BitVec.getLsbD_shiftLeft, e]
  · have z : a - t ≠ 0 := by omega
    cases p <;> simp [toggle, BitVec.getLsbD_shiftLeft, BitVec.getLsbD_one, z]

theorem twiceCX (s : BitVec n) (a : Nat) (p : Bool) (t : Nat) :
    cx (cx s a p t) a p t = s := by
  by_cases h : a = t
  · simp [cx, h, toggle]
  · unfold cx
    rw [other _ _ _ _ h, twice]

theorem twiceCCX (s : BitVec n) (a : Nat) (p : Bool) (b : Nat) (q : Bool) (t : Nat) :
    ccx (ccx s a p b q t) a p b q t = s := by
  by_cases h : a = t
  · simp [ccx, h, toggle]
  by_cases k : b = t
  · simp [ccx, k, toggle]
  unfold ccx
  rw [other _ _ _ _ h, other _ _ _ _ k, twice]

theorem involution (g : Gate) (s : BitVec n) : evalGate g (evalGate g s) = s := by
  cases g <;> simp only [evalGate, twice, twiceCX, twiceCCX]

theorem append (a b : List Gate) (s : BitVec n) :
    evalCircuit (a ++ b) s = evalCircuit b (evalCircuit a s) := by
  induction a generalizing s with
  | nil => rfl
  | cons g gs ih => simp only [List.cons_append, evalCircuit, ih]

theorem uncompute_compute (c : List Gate) (s : BitVec n) :
    evalCircuit (reverseCircuit c) (evalCircuit c s) = s := by
  unfold reverseCircuit
  induction c generalizing s with
  | nil => rfl
  | cons g gs ih =>
    simp only [List.reverse_cons, append, evalCircuit, ih, involution]

theorem compute_uncompute (c : List Gate) (s : BitVec n) :
    evalCircuit c (evalCircuit (reverseCircuit c) s) = s := by
  simpa [reverseCircuit] using uncompute_compute (reverseCircuit c) s

def Clean (c : List Gate) (input output : BitVec n) : Prop :=
  evalCircuit c input = output ∧ evalCircuit (reverseCircuit c) output = input

theorem clean_of_eval (c : List Gate) (input output : BitVec n)
    (h : evalCircuit c input = output) : Clean c input output :=
  ⟨h, h ▸ uncompute_compute c input⟩

#print axioms uncompute_compute
#print axioms compute_uncompute
#print axioms clean_of_eval

theorem getToggle (s : BitVec w) (i t : Nat) (p : Bool) :
    (toggle s t p).getLsbD i = (s.getLsbD i ^^ (decide (i < w) && decide (i = t) && p)) := by
  cases p
  · simp [toggle]
  · by_cases h : i = t
    · subst t; by_cases k : i < w
      · simp [toggle, k]
      · simp [toggle, BitVec.getLsbD_shiftLeft, k]
    · by_cases k : i < t
      · simp [toggle, BitVec.getLsbD_shiftLeft, k, h]
      · have z : i-t ≠ 0 := by omega
        simp [toggle, BitVec.getLsbD_shiftLeft, BitVec.getLsbD_one, z, h]

theorem select (s t : BitVec w) (i : Nat) (p : Bool) :
    (if p then s else t).getLsbD i = (if p then s.getLsbD i else t.getLsbD i) := by
  cases p <;> rfl

theorem cancel (a b : Bool) : ((a ^^ b) ^^ b) = a := by cases a <;> cases b <;> decide

theorem complement : ∀ x y : Bool, (x ^^ (x && (y ^^ true))) = (x && y) := by decide

theorem choose (p q : Bool) : (if p then q else false) = (q && p) := by cases p <;> decide +revert

theorem maj : ∀ a x c : Bool, (x ^^ ((a ^^ x) && (c ^^ x))) = Bool.atLeastTwo a x c := by decide
theorem maj' : ∀ a x c : Bool, (x ^^ ((c ^^ x) && (a ^^ x))) = Bool.atLeastTwo a x c := by decide
theorem start : ∀ a x : Bool, (x ^^ (x && (a ^^ x))) = Bool.atLeastTwo a x false := by decide
theorem start' : ∀ a x : Bool, (x ^^ ((a ^^ x) && x)) = Bool.atLeastTwo a x false := by decide

theorem selectedProduct (x : BitVec n) (p : Bool) (i : Nat) :
    x * (if p then BitVec.twoPow n i else 0#n) = (if p then x <<< i else 0#n) := by
  cases p <;> simp only [Bool.false_eq_true, ite_false, ite_true,
    BitVec.mul_zero, BitVec.mul_twoPow_eq_shiftLeft]

def relu (x : BitVec n) := if x.msb then 0#n else x

def clamp (x : BitVec n) :=
  min (relu x) (BitVec.ofNat n (2^(n-2)-1))

macro "circuit_bits" : tactic => `(tactic|
  (apply BitVec.eq_of_getLsbD_eq
   simp only [Nat.forall_lt_succ_right, Nat.not_lt_zero, false_implies, implies_true]
   simp (config := {decide := true}) (disch := decide) only [
     decide_true, decide_false, Nat.reduceSub, ite_true, ite_false, Bool.xor_false,
     Bool.false_xor, Bool.true_and, Bool.false_and, Bool.and_false, Bool.and_true,
     BitVec.getLsbD_zero, BitVec.carry_zero, getToggle, BitVec.getLsbD_append,
     BitVec.getLsbD_add, BitVec.carry_succ, select, BitVec.getLsbD_shiftLeft,
     BitVec.getLsbD_xor, Bool.not_false, Bool.not_true, Bool.xor_self, complement,
     eq_self, true_and, and_true]
   all_goals try simp only [Nat.reduceAdd, Nat.reduceSub, Bool.and_comm, cancel,
     Bool.xor_self, Bool.xor_false, Bool.false_xor, eq_self, true_and, and_true]
   all_goals try simp (config := {decide := true}) only [
     BitVec.carry_succ, BitVec.carry_zero, select, BitVec.getLsbD_shiftLeft,
     BitVec.getLsbD_zero, Nat.reduceSub, decide_true, decide_false, Bool.not_true,
     Bool.not_false, Bool.false_and, Bool.and_false, Bool.true_and, choose,
     maj, maj', start, start', Bool.xor_false, Bool.false_xor]
   all_goals try simp only [Bool.xor_assoc, Bool.and_comm, eq_self, true_and, and_true]
   repeat' apply And.intro
   all_goals first | rfl | grind only))

end Reversible
