# Recant core semantics (issue #7): an executable definition.
#
# The core is a Janus-style reversible language over 32-bit words. This file
# is normative: it defines what a core program means. LAWS.bend states the
# properties every core program has (the built-in laws of #56); PROOF.bend
# proves them, once, for all programs.
#
# v0c covers: skip, x += e, x -= e, x ^= e (one statement form, SUpd),
# sequencing, if ... fi with an exit assertion, procedure call / uncall, and
# loops (from ... do ... loop ... until). Bit order: a Word's head is its
# least significant bit.
#
# Two mechanisms come from Bend's rule that every definition terminates:
# - Fuel. exec takes a fuel count k and an iteration budget it. Fuel bounds
#   the nesting depth of calls and loops, and also serves as the iteration
#   budget of every loop inside a call or a loop body; it bounds how many
#   times a top-level loop (one not inside a call or loop body) returns to
#   its top. With no fuel left every statement stops (RStop{SFuel}); a call,
#   and a loop's two bodies b and r, run with one unit of fuel less and an
#   iteration budget equal to that fuel; a loop with no budget left that must
#   return to its top stops with SFuel. Loop bodies always get the same fuel
#   and budget, so a loop and its inverse run corresponding
#   iterations with the same fuel (otherwise reversibility would fail for
#   loops whose bodies call procedures). Hardware has no fuel: a program that
#   needs more simply runs longer. Fuel only makes "the run finished" a
#   statement the laws can use.
# - Run-time checks [R-CHK]. An update x op= e stops with SCheck if x occurs
#   in e, x is not a variable of the store, or e reads a variable that does
#   not exist; so does an if or a loop whose condition or assertion reads a
#   missing variable, and a call of a missing procedure. This matches the
#   PISA-T decode stage, which traps on aliasing (#3). So law L1 holds for
#   every statement, and the static check wf proves SCheck never happens
#   (law no_check_stop). A failed exit assertion is a different stop,
#   SAssert: a legitimate run-time event, not a static error. So is a loop
#   whose entry assertion has the wrong value.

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

# SIf{c, t, f, d} is `if c then t else f fi d`: the entry condition c picks a
# branch, and the exit assertion d must be true after t and false after f;
# otherwise the statement stops with SAssert (laws if_assert_fail_true and
# if_assert_fail_false). SCall{p} runs procedure p; SUncall{p} runs its
# inverse. SLoop{a, b, r, c} is `from a do b loop r until c`: the entry
# assertion a must be true on entry and false on every return to the top
# (otherwise SAssert); b runs; if c is then true the loop ends, otherwise r
# runs and the loop returns to the top.
type Stmt is Data:
  SSkip{}
  SUpd{op: Op, x: Nat, e: Exp}
  SSeq{a: Stmt, b: Stmt}
  SIf{c: Exp, t: Stmt, f: Stmt, d: Exp}
  SCall{p: Nat}
  SUncall{p: Nat}
  SLoop{a: Exp, b: Stmt, r: Stmt, c: Exp}

# The store: one 32-bit word per variable, variable i at position i.
type Store is Data:
  StNil{}
  StCon{head: Word(32n), tail: Store}

# Why a run stopped: a failed run-time check [R-CHK] (a static error that wf
# rules out), a failed if exit assertion [R-IF-EXIT] or loop entry assertion
# [R-LOOP-ENTRY], or no fuel or iteration budget left.
type Stop is Data:
  SCheck{}
  SAssert{}
  SFuel{}

# The state a statement runs on and produces. A stopped state stays stopped.
type Outcome is Data:
  ROk{s: Store}
  RStop{why: Stop}

# The procedure table: procedure i is the i-th statement.
type Procs is Data:
  PNil{}
  PCon{head: Stmt, tail: Procs}

# Words and Booleans
# ------------------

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

# The store
# ---------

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

def len(s: Store) -> Nat:
  match s:
    case StNil{}:
      0n
    case StCon{h, t}:
      1n+len(t)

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

# Checks
# ------

# Does variable x occur in expression e?
def occurs(+x: Nat, e: Exp) -> Bool:
  match e:
    case ELit{v}:
      False{}
    case EVar{y}:
      same(x, y)
    case EAdd{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))
    case ESub{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))
    case EXor{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))
    case EAnd{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))
    case EOr{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))
    case ENot{a}:
      occurs(x, a)
    case EEq{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))
    case ELt{a, b}:
      Bool.or(occurs(x, a), occurs(x, b))

# [R-BND] Does every variable e reads lie below n?
def vars_in(+n: Nat, e: Exp) -> Bool:
  match e:
    case ELit{v}:
      True{}
    case EVar{y}:
      lt(y, n)
    case EAdd{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))
    case ESub{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))
    case EXor{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))
    case EAnd{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))
    case EOr{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))
    case ENot{a}:
      vars_in(n, a)
    case EEq{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))
    case ELt{a, b}:
      Bool.and(vars_in(n, a), vars_in(n, b))

# [R-CHK] The run-time check of an update x op= e on store s: x does not
# occur in e (x += x would destroy information), x is a variable of s, and
# every variable e reads is a variable of s.
def upd_ok(+x: Nat, +e: Exp, +s: Store) -> Bool:
  Bool.and(Bool.not(occurs(x, e)), Bool.and(lt(x, len(s)), vars_in(len(s), e)))

# The number of procedures in a table.
def plen(ps: Procs) -> Nat:
  match ps:
    case PNil{}:
      0n
    case PCon{h, t}:
      1n+plen(t)

# [R-WF] Static well-formedness for a store of n variables and a table of np
# procedures: every update passes its run-time check for every store of n
# variables, every expression reads only variables below n, and every call
# names an existing procedure.
def wf(+n: Nat, +np: Nat, +c: Stmt) -> Bool:
  match c:
    case SSkip{}:
      True{}
    case SUpd{op, x, e}:
      Bool.and(Bool.not(occurs(x, e)), Bool.and(lt(x, n), vars_in(n, e)))
    case SSeq{a, b}:
      Bool.and(wf(n, np, a), wf(n, np, b))
    case SIf{c, t, f, d}:
      Bool.and(Bool.and(vars_in(n, c), vars_in(n, d)), Bool.and(wf(n, np, t), wf(n, np, f)))
    case SCall{p}:
      lt(p, np)
    case SUncall{p}:
      lt(p, np)
    case SLoop{a, b, r, c}:
      Bool.and(Bool.and(vars_in(n, a), vars_in(n, c)), Bool.and(wf(n, np, b), wf(n, np, r)))

# [R-WF] Static well-formedness of a procedure table: every body is wf.
def wf_procs(+n: Nat, +np: Nat, ps: Procs) -> Bool:
  match ps:
    case PNil{}:
      True{}
    case PCon{h, t}:
      Bool.and(wf(n, np, h), wf_procs(n, np, t))

# Execution
# ---------

# Procedure p's body; a missing procedure is never run (the call stops first).
def lookup(ps: Procs, p: Nat) -> Stmt:
  match ps:
    case PNil{}:
      SSkip{}
    case PCon{h, t}:
      match p:
        case 0n:
          h
        case 1n+q:
          lookup(t, q)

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
    case SCall{p}:
      SUncall{p}
    case SUncall{p}:
      SCall{p}
    case SLoop{a, b, r, c}:
      SLoop{c, inv(b), inv(r), a}

# no fuel left: an ok state stops
def halt(st: Outcome) -> Outcome:
  match st:
    case ROk{s}:
      RStop{SFuel{}}
    case RStop{w}:
      RStop{w}

# [R-UPD] the update if its check passed, a trap otherwise
def upsel(ok: Bool, +op: Op, +s: Store, +x: Nat, +e: Exp) -> Outcome:
  match ok:
    case True{}:
      ROk{upd(op, s, x, eval(e, s))}
    case False{}:
      RStop{SCheck{}}

# [R-CHK] pass the result on if the run-time check holds, stop otherwise
def chk(ok: Bool, +r: Outcome) -> Outcome:
  match ok:
    case True{}:
      r
    case False{}:
      RStop{SCheck{}}

# keep the state if the exit assertion holds, stop otherwise
def keep(ok: Bool, s: Store) -> Outcome:
  match ok:
    case True{}:
      ROk{s}
    case False{}:
      RStop{SAssert{}}

# [R-IF-EXIT] after the branch, the exit assertion d may read only existing
# variables [R-CHK] and must evaluate to `expect`
def exit(expect: Bool, +d: Exp, +r: Outcome) -> Outcome:
  match r:
    case ROk{s1}:
      chk(vars_in(len(s1), d), keep(beq(truth(eval(d, s1)), expect), s1))
    case RStop{w}:
      RStop{w}

# [R-IF] the entry condition's value b picks the branch, and only that
# branch runs: rt and rf run the then-branch and the else-branch on a store
def ifsel(b: Bool, d: Exp, +s: Store, rt: Store -> Outcome, rf: Store -> Outcome) -> Outcome:
  match b:
    case True{}:
      exit(True{}, d, rt(s))
    case False{}:
      exit(False{}, d, rf(s))

# [R-LOOP] a loop's entry assertion a may read only existing variables
# [R-CHK] and must have the value `first` (true on entry, false on each
# return to the top) [R-LOOP-ENTRY]
def pass(ok: Bool, +r: Outcome) -> Outcome:
  match ok:
    case True{}:
      r
    case False{}:
      RStop{SAssert{}}

def entry(+s: Store, +a: Exp, first: Bool, +r: Outcome) -> Outcome:
  chk(vars_in(len(s), a), pass(beq(truth(eval(a, s)), first), r))

# [R-LOOP] after the body gave r1: the exit condition c may read only
# existing variables [R-CHK]; if it holds the loop ends, otherwise the loop
# goes on from the body's store y with rc(y). lb takes the body result r1 as
# an argument, so the body runs once per iteration.
def csel(b: Bool, y: Store, rc: Store -> Outcome) -> Outcome:
  match b:
    case True{}:
      ROk{y}
    case False{}:
      rc(y)

def lb(+c: Exp, +r1: Outcome, rc: Store -> Outcome) -> Outcome:
  match r1:
    case ROk{y}:
      chk(vars_in(len(y), c), csel(truth(eval(c, y)), y, rc))
    case RStop{w}:
      RStop{w}

# [R-TRAP] Run statement c with procedures ps, fuel k and iteration budget
# it; first is True except on a loop's return to its top. A stopped state
# stays stopped. The parts of a sequence and of an if share the fuel and the
# budget; a called body and a loop's bodies b and r run with one unit of fuel
# less and a budget equal to that fuel. Each statement runs at most once per
# visit: an if runs only the branch its condition picks (ifsel), and a loop
# runs its body once per iteration (lb takes the body result and a
# continuation from the body's store).
def exec(+ps: Procs, +k: Nat, +c: Stmt, +it: Nat, first: Bool, +st: Outcome) -> Outcome:
  match k:
    case 0n:
      halt(st)
    case 1n+j:
      match c:
        # [R-SKIP]
        case SSkip{}:
          st
        case SUpd{op, x, e}:
          match st:
            case ROk{s}:
              upsel(upd_ok(x, e, s), op, s, x, e)
            case RStop{w}:
              RStop{w}
        # [R-SEQ]
        case SSeq{a, b}:
          exec(ps, 1n+j, b, it, True{}, exec(ps, 1n+j, a, it, True{}, st))
        case SIf{c, t, f, d}:
          match st:
            case ROk{s}:
              chk(vars_in(len(s), c), ifsel(truth(eval(c, s)), d, s, x => exec(ps, 1n+j, t, it, True{}, ROk{x}), x => exec(ps, 1n+j, f, it, True{}, ROk{x})))
            case RStop{w}:
              RStop{w}
        # [R-CALL] a call of a missing procedure stops [R-CHK]
        case SCall{p}:
          match st:
            case ROk{s}:
              chk(lt(p, plen(ps)), exec(ps, j, lookup(ps, p), j, True{}, ROk{s}))
            case RStop{w}:
              RStop{w}
        # [R-UNCALL]
        case SUncall{p}:
          match st:
            case ROk{s}:
              chk(lt(p, plen(ps)), exec(ps, j, inv(lookup(ps, p)), j, True{}, ROk{s}))
            case RStop{w}:
              RStop{w}
        # [R-LOOP] the body runs; at the end of the budget a loop that must
        # return to its top stops with SFuel
        case SLoop{a, b, r, c}:
          match it:
            case 0n:
              match st:
                case ROk{s}:
                  entry(s, a, first, lb(c, exec(ps, j, b, j, True{}, ROk{s}), y => RStop{SFuel{}}))
                case RStop{w}:
                  RStop{w}
            case 1n+i:
              match st:
                case ROk{s}:
                  entry(s, a, first, lb(c, exec(ps, j, b, j, True{}, ROk{s}),
                    y => exec(ps, 1n+j, SLoop{a, b, r, c}, i, False{}, exec(ps, j, r, j, True{}, ROk{y}))))
                case RStop{w}:
                  RStop{w}

# [R-SWAP] x <=> y is a derived form: x ^= y; y ^= x; x ^= y (well-formed
# when x and y differ), so it inherits every law of the core.
def swap(+x: Nat, +y: Nat) -> Stmt:
  SSeq{SUpd{OXor{}, x, EVar{y}}, SSeq{SUpd{OXor{}, y, EVar{x}}, SUpd{OXor{}, x, EVar{y}}}}

# Example: procedure 0 is `x0 += x1; if x0 == 12 then x1 += 1 else x1 ^= 2
# fi x0 == 12`. The program `call 0; x0 <=> x1` on [5, 7] gives [8, 12]; its
# inverse `x0 <=> x1; uncall 0` gives back [5, 7].
def procs() -> Procs:
  PCon{SSeq{SUpd{OAdd{}, 0n, EVar{1n}},
         SIf{EEq{EVar{0n}, ELit{lit(12)}}, SUpd{OAdd{}, 1n, ELit{lit(1)}}, SUpd{OXor{}, 1n, ELit{lit(2)}},
           EEq{EVar{0n}, ELit{lit(12)}}}},
    PNil{}}

def prog() -> Stmt:
  SSeq{SCall{0n}, swap(0n, 1n)}

def start() -> Outcome:
  ROk{StCon{lit(5), StCon{lit(7), StNil{}}}}

# Loop example: procedure 1 of lprocs is `x1 += x0`. The program `from x0
# == 0 do x0 += 1; call 1 loop skip until x0 == x2` on [0, 0, 5] sums 1..5:
# it gives [5, 15, 5], and its inverse gives back [0, 0, 5].
def lprocs() -> Procs:
  PCon{SSkip{}, PCon{SUpd{OAdd{}, 1n, EVar{0n}}, PNil{}}}

def lprog() -> Stmt:
  SLoop{EEq{EVar{0n}, ELit{lit(0)}}, SSeq{SUpd{OAdd{}, 0n, ELit{lit(1)}}, SCall{1n}}, SSkip{},
    EEq{EVar{0n}, EVar{2n}}}

def lstart() -> Outcome:
  ROk{StCon{lit(0), StCon{lit(0), StCon{lit(5), StNil{}}}}}

def main() -> (Outcome & Outcome) & (Outcome & Outcome):
  ((exec(procs(), 4n, prog(), 0n, True{}, start()),
    exec(procs(), 4n, inv(prog()), 0n, True{}, exec(procs(), 4n, prog(), 0n, True{}, start()))),
   (exec(lprocs(), 4n, lprog(), 8n, True{}, lstart()),
    exec(lprocs(), 4n, inv(lprog()), 8n, True{}, exec(lprocs(), 4n, lprog(), 8n, True{}, lstart()))))
