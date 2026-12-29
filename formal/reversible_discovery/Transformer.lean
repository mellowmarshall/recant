import Std

namespace Transformer

abbrev Lane (w : Nat) := BitVec w × BitVec w
abbrev State (w : Nat) := Lane w × Lane w × BitVec w

def Inverses {α : Type} (f r : α → α) := f ∘ r = id ∧ r ∘ f = id

variable {w : Nat}

def add (x y : Lane w) : Lane w := (x.1 + y.1, x.2 + y.2)
def sub (x y : Lane w) : Lane w := (x.1 - y.1, x.2 - y.2)

theorem add_sub (x y : Lane w) : sub (add x y) y = x := by
  simp [add, sub, BitVec.add_sub_cancel]

theorem sub_add (x y : Lane w) : add (sub x y) y = x := by
  simp [add, sub, BitVec.sub_add_cancel]

def couple (f g : Lane w → Lane w) (s : Lane w × Lane w) :=
  let u := add s.1 (f s.2)
  (u, add s.2 (g u))

def uncouple (f g : Lane w → Lane w) (s : Lane w × Lane w) :=
  let y := sub s.2 (g s.1)
  (sub s.1 (f y), y)

theorem revnet (f g : Lane w → Lane w) :
    Inverses (couple f g) (uncouple f g) := by
  constructor <;> funext s <;>
    simp [couple, uncouple, add_sub, sub_add]

def turn (s : Lane w) : Lane w :=
  let x := s.1 - s.2
  let y := s.2 + x
  (x - y, y)

def unturn (s : Lane w) : Lane w :=
  let x := s.1 + s.2
  let y := s.2 - x
  (x + y, y)

theorem lifting : Inverses (turn (w := w)) unturn := by
  constructor <;> funext s <;>
    simp [turn, unturn, BitVec.add_sub_cancel, BitVec.sub_add_cancel]

def project (s : State w) : State w :=
  let (a, b) := s.2.1
  ((s.1.1 + a - s.2.2, s.1.2 + b - a), s.2)

def unproject (s : State w) : State w :=
  let (a, b) := s.2.1
  ((s.1.1 + s.2.2 - a, s.1.2 + a - b), s.2)

theorem bitlinear : Inverses (project (w := w)) unproject := by
  constructor <;> funext s <;>
    simp [project, unproject, BitVec.add_sub_cancel, BitVec.sub_add_cancel]

def sign (x : BitVec w) := (x &&& 0xffff#w) >>> 15
def relu (x : BitVec w) := (x &&& 0x7fff#w) &&& (sign x - 1#w)
def clamp (x : BitVec w) :=
  let sat := 127#w ^^^ (0#w - sign x)
  let inside := if ((x + 128#w) &&& 0xffff#w) < 256#w then 1#w else 0#w
  sat ^^^ ((x ^^^ sat) &&& 127#w &&& (0#w - inside))

theorem select_low (x s : BitVec w) :
    s ^^^ ((x ^^^ s) &&& 127#w) = (s &&& ~~~127#w) + (x &&& 127#w) := by
  have h : (s &&& ~~~127#w) &&& (x &&& 127#w) = 0#w := by
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    simp [hi]
    grind
  rw [BitVec.add_eq_or_of_and_eq_zero _ _ h]
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp [hi]
  grind

theorem low_bits (n : Nat) (h : n ≤ w) (x : BitVec w) :
    (x &&& BitVec.ofNat w (2^n - 1)).toNat = x.toNat % 2^n := by
  have lt : 2^n - 1 < 2^w :=
    Nat.lt_of_lt_of_le (Nat.sub_lt (Nat.pow_pos (by decide)) (by decide))
      (Nat.pow_le_pow_right (by decide) h)
  rw [BitVec.toNat_and, BitVec.toNat_ofNat, Nat.mod_eq_of_lt lt,
    Nat.and_two_pow_sub_one_eq_mod]

theorem signed_spec (x : BitVec 16) :
    relu x = (if x.msb then 0#16 else x) ∧
    clamp x = (if x.slt (-128#16) then -128#16 else if (127#16).slt x then 127#16 else x) := by
  have bound := x.isLt
  have sg : sign x = if x.toNat < 32768 then 0#16 else 1#16 := by
    apply BitVec.eq_of_toNat_eq
    rw [sign, BitVec.toNat_ushiftRight, low_bits 16 (by decide), Nat.shiftRight_eq_div_pow]
    split <;> simp <;> omega
  unfold relu clamp
  simp only [sg, BitVec.lt_def, low_bits (w := 16) 16 (by decide), BitVec.toNat_add,
    BitVec.msb_eq_decide, decide_eq_true_eq, BitVec.slt_iff_toInt_lt, BitVec.toInt_eq_toNat_cond,
    BitVec.toNat_neg, BitVec.toNat_ofNat]
  have full (z : BitVec 16) : z &&& 65535#16 = z := BitVec.and_allOnes
  constructor
  all_goals repeat' first | omega | split
  all_goals simp [full, select_low]
  all_goals apply BitVec.eq_of_toNat_eq
  all_goals simp only [BitVec.toNat_add, low_bits (w := 16) 7 (by decide),
    low_bits (w := 16) 15 (by decide), BitVec.toNat_ofNat]
  all_goals omega

theorem word_spec (x : BitVec 32) :
    relu x = (relu (x.setWidth 16)).setWidth 32 ∧
    clamp x = (clamp (x.setWidth 16)).signExtend 32 := by
  rw [(signed_spec _).1, (signed_spec _).2]
  have bound := x.isLt
  have sg : sign x = if x.toNat % 65536 < 32768 then 0#32 else 1#32 := by
    apply BitVec.eq_of_toNat_eq
    rw [sign, BitVec.toNat_ushiftRight, low_bits 16 (by decide), Nat.shiftRight_eq_div_pow]
    split <;> simp <;> omega
  unfold relu clamp
  simp only [sg, BitVec.lt_def, low_bits (w := 32) 16 (by decide), BitVec.toNat_add,
    BitVec.msb_eq_decide, decide_eq_true_eq, BitVec.slt_iff_toInt_lt, BitVec.toInt_eq_toNat_cond,
    BitVec.toNat_setWidth, BitVec.toNat_neg, BitVec.toNat_ofNat]
  have full (z : BitVec 32) : z &&& 4294967295#32 = z := BitVec.and_allOnes
  constructor
  all_goals repeat' first | omega | split
  all_goals simp [full, select_low]
  all_goals apply BitVec.eq_of_toNat_eq
  all_goals simp only [BitVec.toNat_add, low_bits (w := 32) 7 (by decide),
    low_bits (w := 32) 15 (by decide), BitVec.toNat_signExtend, BitVec.msb_eq_decide,
    decide_eq_true_eq, BitVec.toNat_setWidth, BitVec.toNat_ofNat]
  all_goals first | omega | split <;> omega

def activate (s : BitVec w × Lane w) := (s.1, add s.2 (relu s.1, clamp s.1))
def deactivate (s : BitVec w × Lane w) := (s.1, sub s.2 (relu s.1, clamp s.1))

theorem relu_clamp : Inverses (activate (w := w)) deactivate := by
  constructor <;> funext s <;> simp [activate, deactivate, add_sub, sub_add]

def nonlinear (x : Lane w) := (clamp x.1, relu x.2)

def residual (s : State w) : State w :=
  let p := project s
  (p.1, add p.2.1 (nonlinear p.1), p.2.2)

def unresidual (s : State w) : State w :=
  unproject (s.1, sub s.2.1 (nonlinear s.1), s.2.2)

theorem coupling_block : Inverses (residual (w := w)) unresidual := by
  constructor <;> funext s <;>
    simp [residual, unresidual, project, unproject, add_sub, sub_add,
      BitVec.add_sub_cancel, BitVec.sub_add_cancel]

def block (s : State w) := residual (s.1, turn s.2.1, s.2.2)

def unblock (s : State w) : State w :=
  let p := unresidual s
  (p.1, unturn p.2.1, p.2.2)

theorem microblock : Inverses (block (w := w)) unblock := by
  have lr := congrFun (lifting (w := w)).1
  have rl := congrFun (lifting (w := w)).2
  have fg := congrFun (coupling_block (w := w)).1
  have gf := congrFun (coupling_block (w := w)).2
  simp only [Function.comp_apply, id_eq] at lr rl fg gf
  constructor <;> funext s <;> simp [block, unblock, lr, rl, fg, gf]

#print axioms revnet
#print axioms lifting
#print axioms bitlinear
#print axioms signed_spec
#print axioms word_spec
#print axioms relu_clamp
#print axioms coupling_block
#print axioms microblock

end Transformer
