# Recant core semantics, v0a (issue #7): an executable definition.
#
# The core is a Janus-style reversible language over 32-bit words. This file
# is normative: it defines what a core program means. LAWS.bend states the
# properties every core program has (the built-in laws of #56); PROOF.bend
# proves them, once, for all programs.
#
# v0a covers: skip, x += e, x -= e, x ^= e (one statement form, SUpd),
# sequencing, and if ... fi with an exit assertion. Loops (from ... until) and
# procedures follow in later steps of #7. Bit order: a Word's head is its
# least significant bit.

import Base

# [R-EXP] Expressions are read-only: evaluating one never changes the store.
# ENot, EEq and ELt give 1 for true and 0 for false; ELt is unsigned.
type Exp is Data:
  ELit{v: Word(32n)}
  EVar{x: Nat}
  EAdd{a: Exp, b: Exp}
  ESub{a: Exp, b: Exp}
  EXor{a: Exp, b: Exp}
  EAnd{a: Exp, b: Exp}
  EOr{a: Exp, b: Exp}
  ENot{a: Exp}
  EEq{a: Exp, b: Exp}
  ELt{a: Exp, b: Exp}

# The reversible update operators: x += e, x -= e, x ^= e.
type Op is Data:
  OAdd{}
  OSub{}
  OXor{}

# Statements: each one is a bijection on stores (law L1).
# SIf{c, t, f, d} is `if c then t else f fi d`: the entry condition c picks a
# branch, and the exit assertion d must be true after t and false after f;
# otherwise the statement traps (law L3). The assertion is what lets the
# inverse know which branch to undo.
type Stmt is Data:
  SSkip{}
  SUpd{op: Op, x: Nat, e: Exp}
  SSeq{a: Stmt, b: Stmt}
  SIf{c: Exp, t: Stmt, f: Stmt, d: Exp}

# The store: one 32-bit word per variable, variable i at position i. Reading
# a position past the end gives zero; updating one leaves the store unchanged.
type Store is Data:
  StNil{}
  StCon{head: Word(32n), tail: Store}

# The state a statement runs on and produces. RTrap is the defined failure
# of law L3; v0a statements never trap, conditionals and loops will.
type Outcome is Data:
  ROk{s: Store}
  RTrap{}

# A 32-bit literal as a word.
def lit(x: U32) -> Word(32n):
  match x:
    case U32{w}:
      w

# A word is true when it is not zero.
def nonzero(n: Nat, w: Word(n)) -> Bool:
  match n:
    case 0n:
      match w:
        case WNil{}:
          False{}
    case 1n+p:
      match w:
        case WCon{b, t}:
          Bool.or(b, nonzero(p, t))

def truth(w: Word(32n)) -> Bool:
  nonzero(32n, w)

# 1 for true, 0 for false.
def b2w(b: Bool) -> Word(32n):
  match b:
    case True{}:
      lit(1)
    case False{}:
      Word.zero(32n)

# Boolean equality.
def beq(a: Bool, b: Bool) -> Bool:
  Bool.not(Bool.xor(a, b))

# Strict order on variable indices.
def lt(x: Nat, n: Nat) -> Bool:
  match x n:
    case 0n 0n:
      False{}
    case 0n 1n+q:
      True{}
    case 1n+p 0n:
      False{}
    case 1n+p 1n+q:
      lt(p, q)

# Variable identity.
def same(x: Nat, y: Nat) -> Bool:
  match x y:
    case 0n 0n:
      True{}
    case 0n 1n+q:
      False{}
    case 1n+p 0n:
      False{}
    case 1n+p 1n+q:
      same(p, q)

def get(s: Store, x: Nat) -> Word(32n):
  match s:
    case StNil{}:
      Word.zero(32n)
    case StCon{h, t}:
      match x:
        case 0n:
          h
        case 1n+p:
          get(t, p)

def apply(op: Op, h: Word(32n), k: Word(32n)) -> Word(32n):
  match op:
    case OAdd{}:
      Word.add(32n, h, k)
    case OSub{}:
      Word.sub(32n, h, k)
    case OXor{}:
      Word.xor(32n, h, k)

# The operator that undoes op.
def op_inv(op: Op) -> Op:
  match op:
    case OAdd{}:
      OSub{}
    case OSub{}:
      OAdd{}
    case OXor{}:
      OXor{}

# Update variable x in place with op and the word k.
def upd(+op: Op, s: Store, x: Nat, +k: Word(32n)) -> Store:
  match s:
    case StNil{}:
      StNil{}
    case StCon{h, t}:
      match x:
        case 0n:
          StCon{apply(op, h, k), t}
        case 1n+p:
          StCon{h, upd(op, t, p, k)}

def eval(e: Exp, +s: Store) -> Word(32n):
  match e:
    case ELit{v}:
      v
    case EVar{x}:
      get(s, x)
    case EAdd{a, b}:
      Word.add(32n, eval(a, s), eval(b, s))
    case ESub{a, b}:
      Word.sub(32n, eval(a, s), eval(b, s))
    case EXor{a, b}:
      Word.xor(32n, eval(a, s), eval(b, s))
    case EAnd{a, b}:
      Word.and(32n, eval(a, s), eval(b, s))
    case EOr{a, b}:
      Word.or(32n, eval(a, s), eval(b, s))
    case ENot{a}:
      b2w(Bool.not(truth(eval(a, s))))
    case EEq{a, b}:
      b2w(Cmp.is_eq(Word.cmp(32n, eval(a, s), eval(b, s))))
    case ELt{a, b}:
      b2w(Cmp.is_lt(Word.cmp(32n, eval(a, s), eval(b, s))))

# [R-UPD-WF] NotIn(x, e) is evidence that x does not occur in e: x += x
# would destroy information. Well-formedness is a type, not a check: a value
# of the type is the evidence.
def NotIn(-x: Nat, e: Exp) -> Type:
  match e:
    case ELit{v}:
      Unit
    case EVar{y}:
      {same(x, y) == False{} : Bool}
    case EAdd{a, b}:
      NotIn(x, a) & NotIn(x, b)
    case ESub{a, b}:
      NotIn(x, a) & NotIn(x, b)
    case EXor{a, b}:
      NotIn(x, a) & NotIn(x, b)
    case EAnd{a, b}:
      NotIn(x, a) & NotIn(x, b)
    case EOr{a, b}:
      NotIn(x, a) & NotIn(x, b)
    case ENot{a}:
      NotIn(x, a)
    case EEq{a, b}:
      NotIn(x, a) & NotIn(x, b)
    case ELt{a, b}:
      NotIn(x, a) & NotIn(x, b)

# [R-BND] Every variable an expression reads is below n, the store size.
def VarsIn(-n: Nat, e: Exp) -> Type:
  match e:
    case ELit{v}:
      Unit
    case EVar{y}:
      {lt(y, n) == True{} : Bool}
    case EAdd{a, b}:
      VarsIn(n, a) & VarsIn(n, b)
    case ESub{a, b}:
      VarsIn(n, a) & VarsIn(n, b)
    case EXor{a, b}:
      VarsIn(n, a) & VarsIn(n, b)
    case EAnd{a, b}:
      VarsIn(n, a) & VarsIn(n, b)
    case EOr{a, b}:
      VarsIn(n, a) & VarsIn(n, b)
    case ENot{a}:
      VarsIn(n, a)
    case EEq{a, b}:
      VarsIn(n, a) & VarsIn(n, b)
    case ELt{a, b}:
      VarsIn(n, a) & VarsIn(n, b)

# [R-WF] Well-formedness for a store of n variables: in every update
# x op= e, x does not occur in e [R-UPD-WF], and x and every variable read
# is below n [R-BND]. So no well-formed program reads or writes a variable
# that does not exist: an out-of-range access is rejected, not silently
# dropped.
def WF(-n: Nat, c: Stmt) -> Type:
  match c:
    case SSkip{}:
      Unit
    case SUpd{op, x, e}:
      NotIn(x, e) & {lt(x, n) == True{} : Bool} & VarsIn(n, e)
    case SSeq{a, b}:
      WF(n, a) & WF(n, b)
    case SIf{c, t, f, d}:
      VarsIn(n, c) & VarsIn(n, d) & WF(n, t) & WF(n, f)

# The number of variables in a store.
def len(s: Store) -> Nat:
  match s:
    case StNil{}:
      0n
    case StCon{h, t}:
      1n+len(t)

# The number of variables in a state's store; a trapped state gives d.
def olen(r: Outcome, d: Nat) -> Nat:
  match r:
    case ROk{s}:
      len(s)
    case RTrap{}:
      d

# keep the state if ok, trap otherwise
def keep(ok: Bool, s: Store) -> Outcome:
  match ok:
    case True{}:
      ROk{s}
    case False{}:
      RTrap{}

# the exit assertion d must evaluate to `expect` after the chosen branch
def exit(expect: Bool, d: Exp, +r: Outcome) -> Outcome:
  match r:
    case ROk{s1}:
      keep(beq(truth(eval(d, s1)), expect), s1)
    case RTrap{}:
      RTrap{}

# the entry condition's value b picks the branch result
def ifsel(b: Bool, d: Exp, +rt: Outcome, +rf: Outcome) -> Outcome:
  match b:
    case True{}:
      exit(True{}, d, rt)
    case False{}:
      exit(False{}, d, rf)

# [R-TRAP] Run a statement. A trapped state stays trapped, so a sequence runs its
# second part on whatever the first part produced.
def exec(c: Stmt, +st: Outcome) -> Outcome:
  match c:
    # [R-SKIP]
    case SSkip{}:
      st
    # [R-UPD] x op= e updates x with the value of e, read before the update
    case SUpd{op, x, e}:
      match st:
        case ROk{s}:
          ROk{upd(op, s, x, eval(e, s))}
        case RTrap{}:
          RTrap{}
    # [R-SEQ]
    case SSeq{a, b}:
      exec(b, exec(a, st))
    # [R-IF] the entry condition picks the branch; [R-IF-EXIT] the exit
    # assertion must match the branch taken, else the statement traps
    case SIf{c, t, f, d}:
      match st:
        case ROk{s}:
          ifsel(truth(eval(c, s)), d, exec(t, ROk{s}), exec(f, ROk{s}))
        case RTrap{}:
          RTrap{}

# [R-INV] The syntactic inverse of a statement.
def inv(c: Stmt) -> Stmt:
  match c:
    case SSkip{}:
      SSkip{}
    case SUpd{op, x, e}:
      SUpd{op_inv(op), x, e}
    case SSeq{a, b}:
      SSeq{inv(b), inv(a)}
    case SIf{c, t, f, d}:
      SIf{d, inv(t), inv(f), c}

# Evidence that an outcome is not a trap.
def IsOk(r: Outcome) -> Type:
  match r:
    case ROk{s}:
      Unit
    case RTrap{}:
      Empty

# Straight-line code: no conditionals, so nothing can fail an assertion.
def Straight(c: Stmt) -> Type:
  match c:
    case SSkip{}:
      Unit
    case SUpd{op, x, e}:
      Unit
    case SSeq{a, b}:
      Straight(a) & Straight(b)
    case SIf{c, t, f, d}:
      Empty

# What running a statement and then its inverse must give: the starting
# state if the statement succeeded, a trapped state if it trapped.
def restored(r: Outcome, st: Outcome) -> Outcome:
  match r:
    case ROk{s}:
      st
    case RTrap{}:
      RTrap{}

# [R-SWAP] x <=> y is a derived form: x ^= y; y ^= x; x ^= y. It is
# well-formed when x and y differ, so it inherits every law of the core.
def swap(+x: Nat, +y: Nat) -> Stmt:
  SSeq{SUpd{OXor{}, x, EVar{y}}, SSeq{SUpd{OXor{}, y, EVar{x}}, SUpd{OXor{}, x, EVar{y}}}}

# Example: `x0 += x1; if x0 == 12 then x1 += 1 else x1 ^= 2 fi x0 == 12;
# x0 <=> x1` on the store [5, 7] gives [8, 12]; its inverse gives back [5, 7].
def prog() -> Stmt:
  SSeq{SUpd{OAdd{}, 0n, EVar{1n}},
    SSeq{SIf{EEq{EVar{0n}, ELit{lit(12)}}, SUpd{OAdd{}, 1n, ELit{lit(1)}}, SUpd{OXor{}, 1n, ELit{lit(2)}},
           EEq{EVar{0n}, ELit{lit(12)}}},
      swap(0n, 1n)}}

def start() -> Outcome:
  ROk{StCon{lit(5), StCon{lit(7), StNil{}}}}

def main() -> Outcome & Outcome:
  (exec(prog(), start()), exec(inv(prog()), exec(prog(), start())))
