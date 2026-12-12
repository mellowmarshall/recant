# Recant core: the built-in laws (issue #56), stated on the semantics in
# core.bend. The owner writes and locks this file; PROOF.bend proves it.
# The words the laws use (restored, olen, ...) are defined here, not in
# core.bend. The laws also use helpers that core.bend defines (eval, truth,
# vars_in, ...); the definition laws pin each helper's equations, so a change
# to core.bend that weakens what a law says fails a law.

import Base
import ./core.bend as C

# Law vocabulary
# --------------

# What running a statement and then its inverse must give: the starting
# state if the statement finished, the same stop if it stopped.
def restored(r: C.Outcome, st: C.Outcome) -> C.Outcome:
  match r:
    case C.ROk{s}:
      st
    case C.RStop{w}:
      C.RStop{w}

# The number of variables in a state's store; a stopped state gives d.
def olen(r: C.Outcome, d: Nat) -> Nat:
  match r:
    case C.ROk{s}:
      C.len(s)
    case C.RStop{w}:
      d

# Evidence that an outcome is not stopped and has n variables.
def LenOk(-n: Nat, r: C.Outcome) -> Type:
  match r:
    case C.ROk{s}:
      {C.len(s) == n : Nat}
    case C.RStop{w}:
      Empty

# Did an outcome avoid failing a run-time check? It is running with n
# variables, or it stopped for a reason that wf cannot rule out: an exit
# assertion, fuel, a horizon, a memory address, a parked variable or a
# nonzero NullZero word.
def nocheck(n: Nat, r: C.Outcome) -> Bool:
  match r:
    case C.ROk{s}:
      C.same(C.len(s), n)
    case C.RStop{w}:
      match w:
        case C.SCheck{}:
          False{}
        case C.SAssert{}:
          True{}
        case C.SFuel{}:
          True{}
        case C.SHorizon{}:
          True{}
        case C.SMem{}:
          True{}
        case C.SParked{}:
          True{}
        case C.SNull{}:
          True{}

# Did the run stop for lack of fuel?
def out_of_fuel(r: C.Outcome) -> Bool:
  match r:
    case C.ROk{s}:
      False{}
    case C.RStop{w}:
      match w:
        case C.SCheck{}:
          False{}
        case C.SAssert{}:
          False{}
        case C.SFuel{}:
          True{}
        case C.SHorizon{}:
          False{}
        case C.SMem{}:
          False{}
        case C.SParked{}:
          False{}
        case C.SNull{}:
          False{}

# Is no variable of a running state parked? (A stopped state counts as yes.)
def olive(r: C.Outcome) -> Bool:
  match r:
    case C.ROk{s}:
      C.fnone(C.pf(s))
    case C.RStop{w}:
      True{}

# Straight-line code: no conditionals, calls or loops, so no assertion can
# fail and no fuel is used up. The memory and park statements can stop on
# their run-time conditions (an address past the end, a wrong park flag)
# and the inverse of a burn always stops, so they are not straight-line; a
# burn is.
def Straight(c: C.Stmt) -> Type:
  match c:
    case C.SSkip{}:
      Unit
    case C.SUpd{op, x, e}:
      Unit
    case C.SSeq{a, b}:
      Straight(a) & Straight(b)
    case C.SIf{c, t, f, d}:
      Empty
    case C.SCall{p}:
      Empty
    case C.SUncall{p}:
      Empty
    case C.SLoop{a, b, r, c}:
      Empty
    case C.SExch{x, e}:
      Empty
    case C.SMxor{x, e}:
      Empty
    case C.SPark{z, x}:
      Empty
    case C.SWake{z, x}:
      Empty
    case C.SBurn{x}:
      Unit
    case C.SUnburn{x}:
      Empty

def wfill(n: Nat, +b: Bool) -> Word(n):
  match n:
    case 0n:
      WNil{}
    case 1n+p:
      WCon{b, wfill(p, b)}

# Main laws
# ---------

# L1 Reversibility: for EVERY horizon-free statement c, loops included (no
# well-formedness premise: the run-time checks of core.bend make every
# statement reversible), every horizon-free procedure table, every fuel,
# every iteration budget and every state, running c and then its inverse
# gives back the starting state if c finished, and the same stop if c
# stopped. A burn is a horizon: it erases, and its inverse stops
# (burn_back).
law reversible:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +st: C.Outcome
  for +hc: {C.hfree(c) == True{} : Bool}
  for +hp: {C.hfree_procs(ps) == True{} : Bool}
  {C.exec(ps, k, C.inv(c), it, True{}, C.exec(ps, k, c, it, True{}, st)) == restored(C.exec(ps, k, c, it, True{}, st), st) : C.Outcome}

# L3 No check stop: a well-formed statement on a well-formed procedure table,
# run on a store of n variables, never fails a run-time check, with any fuel;
# it can stop only on an exit assertion or on fuel, and a finished run keeps
# the n variables. So the static check wf makes the run-time checks dead code.
law no_check_stop:
  for +n: Nat
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +first: Bool
  for +st: C.Outcome
  for +w: {C.wf(n, C.plen(ps), c) == True{} : Bool}
  for +wp: {C.wf_procs(n, C.plen(ps), ps) == True{} : Bool}
  for +ok: {nocheck(n, st) == True{} : Bool}
  {nocheck(n, C.exec(ps, k, c, it, first, st)) == True{} : Bool}

# L3 Progress: well-formed straight-line code, run with fuel on a store of n
# variables none of which is parked, never stops, and the store keeps its n
# variables.
law progress:
  for +n: Nat
  for +np: Nat
  for +ps: C.Procs
  for +j: Nat
  for +c: C.Stmt
  for +it: Nat
  for +st: C.Outcome
  for +w: {C.wf(n, np, c) == True{} : Bool}
  for  sl: Straight(c)
  for  ok: LenOk(n, st)
  for +lv: {olive(st) == True{} : Bool}
  LenOk(n, C.exec(ps, 1n+j, c, it, True{}, st))

# More fuel never changes a run that did not run out of fuel: fuel bounds the
# nesting depth of calls and loops and the budget of loops inside them, and
# hardware has no such bound.
law fuel_mono:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +first: Bool
  for +st: C.Outcome
  for +nf: {out_of_fuel(C.exec(ps, k, c, it, first, st)) == False{} : Bool}
  {C.exec(ps, 1n+k, c, it, first, st) == C.exec(ps, k, c, it, first, st) : C.Outcome}

# More iteration budget never changes a run that did not run out of fuel:
# the budget bounds how often a top-level loop (not inside a call or a loop
# body) returns to its top, nothing else.
law budget_mono:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +first: Bool
  for +st: C.Outcome
  for +nf: {out_of_fuel(C.exec(ps, k, c, it, first, st)) == False{} : Bool}
  {C.exec(ps, k, c, 1n+it, first, st) == C.exec(ps, k, c, it, first, st) : C.Outcome}

# Step laws: what each construct does. They pin the semantics, so that no
# change to core.bend can satisfy the laws above by doing nothing or stopping.
# ---------------------------------------------------------------------------

# [R-TRAP] a stopped state stays stopped, with the same reason
law stop_kept:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +first: Bool
  for +w: C.Stop
  {C.exec(ps, k, c, it, first, C.RStop{w}) == C.RStop{w} : C.Outcome}

# with no fuel, a running state stops
law fuel_out:
  for +ps: C.Procs
  for +c: C.Stmt
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  {C.exec(ps, 0n, c, it, first, C.ROk{s}) == C.RStop{C.SFuel{}} : C.Outcome}

# [R-SKIP]
law skip_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +st: C.Outcome
  {C.exec(ps, 1n+j, C.SSkip{}, it, True{}, st) == st : C.Outcome}

# [R-UPD] an update whose run-time check passes, and whose variable and
# reads are not parked, updates the variable
law upd_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +op: C.Op
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SUpd{op, x, e}, it, True{}, C.ROk{s}) == C.ROk{C.upd(op, s, x, C.eval(e, s))} : C.Outcome}

# [R-CHK] an update whose run-time check fails stops with SCheck
law upd_trap:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +op: C.Op
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SUpd{op, x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-CHK] the update check, pinned on its primitive cases: an update of x
# from x itself always fails ...
law upd_ok_alias:
  for +x: Nat
  for +s: C.Store
  {C.upd_ok(x, C.EVar{x}, s) == False{} : Bool}

# ... and an update from a literal passes exactly when x exists.
law upd_ok_lit:
  for +x: Nat
  for +v: Word(32n)
  for +s: C.Store
  {C.upd_ok(x, C.ELit{v}, s) == C.lt(x, C.len(s)) : Bool}

# [R-SEQ]
law seq_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +a: C.Stmt
  for +b: C.Stmt
  for +st: C.Outcome
  {C.exec(ps, 1n+j, C.SSeq{a, b}, it, True{}, st) == C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)) : C.Outcome}

# [R-IF] then-branch: the condition reads existing variables and is true, the
# branch succeeds with s1, and the exit assertion reads existing variables and
# is true on s1, so the statement succeeds with s1.
law if_step_true:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
  for +hd: {C.truth(C.eval(d, s1)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}

# [R-IF] else-branch, symmetric.
law if_step_false:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
  for +hd: {C.truth(C.eval(d, s1)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}

# [R-IF-EXIT] the exit assertion failing after the then-branch stops with SAssert
law if_assert_fail_true:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
  for +hd: {C.truth(C.eval(d, s1)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SAssert{}} : C.Outcome}

# [R-IF] a branch that stops makes the statement stop with the same reason
law if_stop_true:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +w: C.Stop
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}

# [R-IF-EXIT] ... and after the else-branch, where d must be false.
law if_assert_fail_false:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
  for +hd: {C.truth(C.eval(d, s1)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SAssert{}} : C.Outcome}

# [R-IF] ... the same for the else-branch.
law if_stop_false:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +w: C.Stop
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}

# [R-CHK] an entry condition that reads a missing variable stops with SCheck
law if_check:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +vc: {C.vars_in(C.len(s), c) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-CHK] an exit assertion that reads a missing variable stops with SCheck,
# after either branch
law if_exit_check_true:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

law if_exit_check_false:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-CALL] a call of an existing procedure runs its body with one unit of
# fuel less ...
law call_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +p: Nat
  for +s: C.Store
  for +h: {C.lt(p, C.plen(ps)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SCall{p}, it, True{}, C.ROk{s}) == C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}) : C.Outcome}

# ... a call of a missing procedure stops with SCheck ...
law call_missing:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +p: Nat
  for +s: C.Store
  for +h: {C.lt(p, C.plen(ps)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SCall{p}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-UNCALL] ... and an uncall runs the inverse of the body.
law uncall_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +p: Nat
  for +s: C.Store
  for +h: {C.lt(p, C.plen(ps)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SUncall{p}, it, True{}, C.ROk{s}) == C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}) : C.Outcome}

# ... an uncall of a missing procedure stops with SCheck.
law uncall_missing:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +p: Nat
  for +s: C.Store
  for +h: {C.lt(p, C.plen(ps)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SUncall{p}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-LOOP] Loop step laws: one for each case of a loop, with first True on
# entry and False on a return to the top. Together they fix a loop's run.

# [R-CHK] an entry assertion that reads a missing variable stops with SCheck
law loop_check_entry:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +va: {C.vars_in(C.len(s), a) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-LOOP-ENTRY] an entry assertion with the wrong value stops with SAssert
law loop_assert_entry:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == Bool.not(first) : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SAssert{}} : C.Outcome}

# a body that stops makes the loop stop with the same reason
law loop_body_stop:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +w: C.Stop
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{w} : C.Outcome}

# [R-CHK] an exit condition that reads a missing variable stops with SCheck
law loop_check_exit:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +y: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# the loop ends when the exit condition holds after the body
law loop_done:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +y: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
  for +ly: {C.flive(C.pf(y), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, y)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.ROk{y} : C.Outcome}

# a loop that must return to its top with no budget left stops with SFuel
law loop_out:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +first: Bool
  for +s: C.Store
  for +y: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
  for +ly: {C.flive(C.pf(y), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, y)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, 0n, first, C.ROk{s}) == C.RStop{C.SFuel{}} : C.Outcome}

# otherwise r runs and the loop returns to its top with one unit of budget less
law loop_again:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +first: Bool
  for +s: C.Store
  for +i: Nat
  for +y: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
  for +ly: {C.flive(C.pf(y), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, y)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, 1n+i, first, C.ROk{s}) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}

# An end-to-end check, proven by running the example in core.bend: the
# example is well-formed for 2 variables and 1 procedure, and `call 0;
# x0 <=> x1` on [5, 7] finishes with [8, 12].
law example_wf:
  {C.wf(2n, 1n, C.prog()) == True{} : Bool}

law example_runs:
  {C.exec(C.procs(), 4n, C.prog(), 0n, True{}, C.start()) == C.ROk{C.StCon{C.lit(8), C.StCon{C.lit(12), C.StNil{}}}} : C.Outcome}

# The loop example in core.bend: a loop whose body calls a procedure is
# well-formed for 3 variables and 2 procedures, sums 1..5 on [0, 0, 5] to
# [5, 15, 5], and its inverse gives back [0, 0, 5].
law example_loop_wf:
  {Bool.and(C.wf(3n, 2n, C.lprog()), C.wf_procs(3n, 2n, C.lprocs())) == True{} : Bool}

law example_loop_runs:
  {C.exec(C.lprocs(), 4n, C.lprog(), 8n, True{}, C.lstart()) == C.ROk{C.StCon{C.lit(5), C.StCon{C.lit(15), C.StCon{C.lit(5), C.StNil{}}}}} : C.Outcome}

law example_loop_back:
  {C.exec(C.lprocs(), 4n, C.inv(C.lprog()), 8n, True{}, C.ROk{C.StCon{C.lit(5), C.StCon{C.lit(15), C.StCon{C.lit(5), C.StNil{}}}}}) == C.lstart() : C.Outcome}

# Definition laws
# ---------------

# The laws above are stated through helpers that core.bend defines (truth,
# eval, vars_in, lt, lookup, ...). Each law below gives a helper's defining
# equations, one per case, so that a change to a helper in core.bend fails a
# law instead of silently changing what the laws above say. Together with the
# step laws, they fix every case of exec that a run with first = True
# reaches (exec passes first = False only to a loop).

# [R-EXP] A word is true when one of its bits is set.
law truth_def:
  for +w: Word(32n)
  for +b: Bool
  for +p: Nat
  for +t: Word(p)
  {C.truth(w) == C.nonzero(32n, w) : Bool} &
    {C.nonzero(0n, WNil{}) == False{} : Bool} &
    {C.nonzero(1n+p, WCon{b, t}) == Bool.or(b, C.nonzero(p, t)) : Bool}

# [R-EXP] A 32-bit literal is its word.
law lit_def:
  for +w: Word(32n)
  {C.lit(U32{w}) == w : Word(32n)}

# [R-SWAP] x <=> y is x ^= y; y ^= x; x ^= y.
law swap_def:
  for +x: Nat
  for +y: Nat
  {C.swap(x, y) == C.SSeq{C.SUpd{C.OXor{}, x, C.EVar{y}}, C.SSeq{C.SUpd{C.OXor{}, y, C.EVar{x}}, C.SUpd{C.OXor{}, x, C.EVar{y}}}} : C.Stmt}

# The example of example_wf and example_runs: procedure 0 is `x0 += x1; if
# x0 == 12 then x1 += 1 else x1 ^= 2 fi x0 == 12`, the program is `call 0;
# x0 <=> x1`, and the start store is [5, 7].
law example_def:
  {C.procs() == C.PCon{C.SSeq{C.SUpd{C.OAdd{}, 0n, C.EVar{1n}}, C.SIf{C.EEq{C.EVar{0n}, C.ELit{C.lit(12)}}, C.SUpd{C.OAdd{}, 1n, C.ELit{C.lit(1)}}, C.SUpd{C.OXor{}, 1n, C.ELit{C.lit(2)}}, C.EEq{C.EVar{0n}, C.ELit{C.lit(12)}}}}, C.PNil{}} : C.Procs} &
    {C.prog() == C.SSeq{C.SCall{0n}, C.swap(0n, 1n)} : C.Stmt} &
    {C.start() == C.ROk{C.StCon{C.lit(5), C.StCon{C.lit(7), C.StNil{}}}} : C.Outcome}

law example_loop_def:
  {C.lprocs() == C.PCon{C.SSkip{}, C.PCon{C.SUpd{C.OAdd{}, 1n, C.EVar{0n}}, C.PNil{}}} : C.Procs} &
    {C.lprog() == C.SLoop{C.EEq{C.EVar{0n}, C.ELit{C.lit(0)}}, C.SSeq{C.SUpd{C.OAdd{}, 0n, C.ELit{C.lit(1)}}, C.SCall{1n}}, C.SSkip{}, C.EEq{C.EVar{0n}, C.EVar{2n}}} : C.Stmt} &
    {C.lstart() == C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(0), C.StCon{C.lit(5), C.StNil{}}}}} : C.Outcome}

# [R-EXP] True is the word 1 and false is the word 0.
law b2w_def:
  {C.b2w(True{}) == C.lit(1) : Word(32n)} &
    {C.b2w(False{}) == Word.zero(32n) : Word(32n)}

# Strict order on indices.
law lt_def:
  for +p: Nat
  for +q: Nat
  {C.lt(0n, 0n) == False{} : Bool} &
    {C.lt(0n, 1n+q) == True{} : Bool} &
    {C.lt(1n+p, 0n) == False{} : Bool} &
    {C.lt(1n+p, 1n+q) == C.lt(p, q) : Bool}

# Index identity.
law same_def:
  for +p: Nat
  for +q: Nat
  {C.same(0n, 0n) == True{} : Bool} &
    {C.same(0n, 1n+q) == False{} : Bool} &
    {C.same(1n+p, 0n) == False{} : Bool} &
    {C.same(1n+p, 1n+q) == C.same(p, q) : Bool}

# A read of variable x; a missing variable reads as 0 (every statement checks first).
law get_def:
  for +h: Word(32n)
  for +t: C.Store
  for +p: Nat
  for +x: Nat
  for +z: Bool
  for +m: C.Mem
  {C.get(C.StNil{}, x) == Word.zero(32n) : Word(32n)} &
    {C.get(C.StCon{h, t}, 0n) == h : Word(32n)} &
    {C.get(C.StCon{h, t}, 1n+p) == C.get(t, p) : Word(32n)} &
    {C.get(C.StPark{z, h, t}, 0n) == h : Word(32n)} &
    {C.get(C.StPark{z, h, t}, 1n+p) == C.get(t, p) : Word(32n)} &
    {C.get(C.StMem{m}, x) == Word.zero(32n) : Word(32n)}

# The number of variables.
law len_def:
  for +h: Word(32n)
  for +t: C.Store
  for +z: Bool
  for +m: C.Mem
  {C.len(C.StNil{}) == 0n : Nat} &
    {C.len(C.StCon{h, t}) == 1n+C.len(t) : Nat} &
    {C.len(C.StPark{z, h, t}) == 1n+C.len(t) : Nat} &
    {C.len(C.StMem{m}) == 0n : Nat}

# [R-UPD] The update operators.
law apply_def:
  for +h: Word(32n)
  for +k: Word(32n)
  {C.apply(C.OAdd{}, h, k) == Word.add(32n, h, k) : Word(32n)} &
    {C.apply(C.OSub{}, h, k) == Word.sub(32n, h, k) : Word(32n)} &
    {C.apply(C.OXor{}, h, k) == Word.xor(32n, h, k) : Word(32n)} &
    {C.apply(C.ORotl{}, h, k) == C.rotlk(C.amt(k), h) : Word(32n)} &
    {C.apply(C.ORotr{}, h, k) == C.rotrk(C.amt(k), h) : Word(32n)}

# [R-INV] The inverse operators.
law op_inv_def:
  {C.op_inv(C.OAdd{}) == C.OSub{} : C.Op} &
    {C.op_inv(C.OSub{}) == C.OAdd{} : C.Op} &
    {C.op_inv(C.OXor{}) == C.OXor{} : C.Op} &
    {C.op_inv(C.ORotl{}) == C.ORotr{} : C.Op} &
    {C.op_inv(C.ORotr{}) == C.ORotl{} : C.Op}

# [R-UPD] An in-place update of variable x.
law upd_def:
  for +op: C.Op
  for +h: Word(32n)
  for +t: C.Store
  for +p: Nat
  for +x: Nat
  for +k: Word(32n)
  for +z: Bool
  for +m: C.Mem
  {C.upd(op, C.StNil{}, x, k) == C.StNil{} : C.Store} &
    {C.upd(op, C.StCon{h, t}, 0n, k) == C.StCon{C.apply(op, h, k), t} : C.Store} &
    {C.upd(op, C.StCon{h, t}, 1n+p, k) == C.StCon{h, C.upd(op, t, p, k)} : C.Store} &
    {C.upd(op, C.StPark{z, h, t}, 0n, k) == C.StPark{z, C.apply(op, h, k), t} : C.Store} &
    {C.upd(op, C.StPark{z, h, t}, 1n+p, k) == C.StPark{z, h, C.upd(op, t, p, k)} : C.Store} &
    {C.upd(op, C.StMem{m}, x, k) == C.StMem{m} : C.Store}

# [R-EXP] Expression values.
law eval_def:
  for +v: Word(32n)
  for +x: Nat
  for +k: Nat
  for +a: C.Exp
  for +b: C.Exp
  for +s: C.Store
  {C.eval(C.ELit{v}, s) == v : Word(32n)} &
    {C.eval(C.EVar{x}, s) == C.get(s, x) : Word(32n)} &
    {C.eval(C.EAdd{a, b}, s) == Word.add(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
    {C.eval(C.ESub{a, b}, s) == Word.sub(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
    {C.eval(C.EXor{a, b}, s) == Word.xor(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
    {C.eval(C.EAnd{a, b}, s) == Word.and(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
    {C.eval(C.EOr{a, b}, s) == Word.or(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
    {C.eval(C.ENot{a}, s) == C.b2w(Bool.not(C.truth(C.eval(a, s)))) : Word(32n)} &
    {C.eval(C.EEq{a, b}, s) == C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, s), C.eval(b, s)))) : Word(32n)} &
    {C.eval(C.ELt{a, b}, s) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), C.eval(b, s)))) : Word(32n)} &
    {C.eval(C.EMul{a, b}, s) == Word.mul(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
    {C.eval(C.EShlw{a, b}, s) == C.shlk(C.shamt(C.eval(b, s)), C.eval(a, s)) : Word(32n)} &
    {C.eval(C.EShrw{a, b}, s) == C.shrk(C.shamt(C.eval(b, s)), C.eval(a, s)) : Word(32n)} &
    {C.eval(C.ESarw{a, b}, s) == C.sark(C.shamt(C.eval(b, s)), C.eval(a, s)) : Word(32n)} &
    {C.eval(C.EShl{a, k}, s) == C.shlk(k, C.eval(a, s)) : Word(32n)} &
    {C.eval(C.EShr{a, k}, s) == C.shrk(k, C.eval(a, s)) : Word(32n)}

# [R-CHK] Does x occur in an expression?
law occurs_def:
  for +x: Nat
  for +v: Word(32n)
  for +y: Nat
  for +k: Nat
  for +a: C.Exp
  for +b: C.Exp
  {C.occurs(x, C.ELit{v}) == False{} : Bool} &
    {C.occurs(x, C.EVar{y}) == C.same(x, y) : Bool} &
    {C.occurs(x, C.EAdd{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.ESub{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EXor{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EAnd{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EOr{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.ENot{a}) == C.occurs(x, a) : Bool} &
    {C.occurs(x, C.EEq{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.ELt{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EMul{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EShlw{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EShrw{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.ESarw{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
    {C.occurs(x, C.EShl{a, k}) == C.occurs(x, a) : Bool} &
    {C.occurs(x, C.EShr{a, k}) == C.occurs(x, a) : Bool}

# [R-BND] Does an expression read only variables below n?
law vars_in_def:
  for +n: Nat
  for +v: Word(32n)
  for +y: Nat
  for +k: Nat
  for +a: C.Exp
  for +b: C.Exp
  {C.vars_in(n, C.ELit{v}) == True{} : Bool} &
    {C.vars_in(n, C.EVar{y}) == C.lt(y, n) : Bool} &
    {C.vars_in(n, C.EAdd{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.ESub{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EXor{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EAnd{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EOr{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.ENot{a}) == C.vars_in(n, a) : Bool} &
    {C.vars_in(n, C.EEq{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.ELt{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EMul{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EShlw{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EShrw{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.ESarw{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
    {C.vars_in(n, C.EShl{a, k}) == C.vars_in(n, a) : Bool} &
    {C.vars_in(n, C.EShr{a, k}) == C.vars_in(n, a) : Bool}

# [R-CHK] The run-time check of an update.
law upd_ok_def:
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  {C.upd_ok(x, e, s) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, C.len(s)), C.vars_in(C.len(s), e))) : Bool}

# The number of procedures.
law plen_def:
  for +h: C.Stmt
  for +t: C.Procs
  {C.plen(C.PNil{}) == 0n : Nat} &
    {C.plen(C.PCon{h, t}) == 1n+C.plen(t) : Nat}

# Procedure p's body.
law lookup_def:
  for +h: C.Stmt
  for +t: C.Procs
  for +p: Nat
  for +q: Nat
  {C.lookup(C.PNil{}, p) == C.SSkip{} : C.Stmt} &
    {C.lookup(C.PCon{h, t}, 0n) == h : C.Stmt} &
    {C.lookup(C.PCon{h, t}, 1n+q) == C.lookup(t, q) : C.Stmt}

# [R-WF] Static well-formedness.
law wf_def:
  for +n: Nat
  for +np: Nat
  for +op: C.Op
  for +x: Nat
  for +p: Nat
  for +e: C.Exp
  for +c: C.Exp
  for +d: C.Exp
  for +a: C.Stmt
  for +b: C.Stmt
  for +z: Bool
  {C.wf(n, np, C.SSkip{}) == True{} : Bool} &
    {C.wf(n, np, C.SUpd{op, x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
    {C.wf(n, np, C.SSeq{a, b}) == Bool.and(C.wf(n, np, a), C.wf(n, np, b)) : Bool} &
    {C.wf(n, np, C.SIf{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool} &
    {C.wf(n, np, C.SCall{p}) == C.lt(p, np) : Bool} &
    {C.wf(n, np, C.SUncall{p}) == C.lt(p, np) : Bool} &
    {C.wf(n, np, C.SLoop{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool} &
    {C.wf(n, np, C.SExch{x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
    {C.wf(n, np, C.SMxor{x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
    {C.wf(n, np, C.SPark{z, x}) == C.lt(x, n) : Bool} &
    {C.wf(n, np, C.SWake{z, x}) == C.lt(x, n) : Bool} &
    {C.wf(n, np, C.SBurn{x}) == C.lt(x, n) : Bool} &
    {C.wf(n, np, C.SUnburn{x}) == C.lt(x, n) : Bool}

# [R-WF] Every procedure body is wf.
law wf_procs_def:
  for +n: Nat
  for +np: Nat
  for +h: C.Stmt
  for +t: C.Procs
  {C.wf_procs(n, np, C.PNil{}) == True{} : Bool} &
    {C.wf_procs(n, np, C.PCon{h, t}) == Bool.and(C.wf(n, np, h), C.wf_procs(n, np, t)) : Bool}

# [R-INV] The syntactic inverse; a loop's inverse swaps its entry assertion
# and exit condition.
law inv_def:
  for +op: C.Op
  for +x: Nat
  for +p: Nat
  for +e: C.Exp
  for +c: C.Exp
  for +d: C.Exp
  for +a: C.Stmt
  for +b: C.Stmt
  for +z: Bool
  {C.inv(C.SSkip{}) == C.SSkip{} : C.Stmt} &
    {C.inv(C.SUpd{op, x, e}) == C.SUpd{C.op_inv(op), x, e} : C.Stmt} &
    {C.inv(C.SSeq{a, b}) == C.SSeq{C.inv(b), C.inv(a)} : C.Stmt} &
    {C.inv(C.SIf{c, a, b, d}) == C.SIf{d, C.inv(a), C.inv(b), c} : C.Stmt} &
    {C.inv(C.SCall{p}) == C.SUncall{p} : C.Stmt} &
    {C.inv(C.SUncall{p}) == C.SCall{p} : C.Stmt} &
    {C.inv(C.SLoop{c, a, b, d}) == C.SLoop{d, C.inv(a), C.inv(b), c} : C.Stmt} &
    {C.inv(C.SExch{x, e}) == C.SExch{x, e} : C.Stmt} &
    {C.inv(C.SMxor{x, e}) == C.SMxor{x, e} : C.Stmt} &
    {C.inv(C.SPark{z, x}) == C.SWake{z, x} : C.Stmt} &
    {C.inv(C.SWake{z, x}) == C.SPark{z, x} : C.Stmt} &
    {C.inv(C.SBurn{x}) == C.SUnburn{x} : C.Stmt} &
    {C.inv(C.SUnburn{x}) == C.SBurn{x} : C.Stmt}

# Store laws
# ----------

# An update of an existing variable x applies the operator to x ...
law upd_effect:
  for +op: C.Op
  for  s: C.Store
  for  x: Nat
  for +k: Word(32n)
  for +b: {C.lt(x, C.len(s)) == True{} : Bool}
  {C.get(C.upd(op, s, x, k), x) == C.apply(op, C.get(s, x), k) : Word(32n)}

# ... and leaves every other variable unchanged.
law upd_frame:
  for +op: C.Op
  for  s: C.Store
  for  x: Nat
  for  y: Nat
  for +k: Word(32n)
  for +ne: {C.same(x, y) == False{} : Bool}
  {C.get(C.upd(op, s, x, k), y) == C.get(s, y) : Word(32n)}

# Running a statement keeps the number of variables in the store: if the run
# finishes, the result has as many variables as the starting state.
law length_kept:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +first: Bool
  for +st: C.Outcome
  {olen(C.exec(ps, k, c, it, first, st), olen(st, 0n)) == olen(st, 0n) : Nat}

# Inverse laws
# ------------

# The inverse of the inverse is the statement itself ...
law inv_inv:
  for +c: C.Stmt
  {C.inv(C.inv(c)) == c : C.Stmt}

# ... and the inverse of a well-formed statement is well-formed.
law wf_inv:
  for +n: Nat
  for +np: Nat
  for +c: C.Stmt
  for +w: {C.wf(n, np, c) == True{} : Bool}
  {C.wf(n, np, C.inv(c)) == True{} : Bool}

# v0d (#93): shifts, rotations and the examples that use them and MAC
# ------------------------------------------------------------------

# [R-SHIFT] Shift by k bits: k single-bit shifts of Base's Word.shl and
# Word.shr (logical); k >= 32 gives 0.
law shift_def:
  for +p: Nat
  for +w: Word(32n)
  {C.shlk(0n, w) == w : Word(32n)} &
    {C.shlk(1n+p, w) == C.shlk(p, Word.shl(32n, w)) : Word(32n)} &
    {C.shrk(0n, w) == w : Word(32n)} &
    {C.shrk(1n+p, w) == C.shrk(p, Word.shr(32n, w)) : Word(32n)} &
    {C.sark(0n, w) == w : Word(32n)} &
    {C.sark(1n+p, w) == C.sark(p, C.sar1(w)) : Word(32n)}

law sar1_def:
  for +b: Bool
  for +t: Word(31n)
  {C.sar1(WCon{b, t}) == C.wsnoc(31n, t, C.wlast(30n, t)) : Word(32n)}

# [R-ROT] Rotation by one bit: left moves bit i to bit i + 1 and the most
# significant bit (wlast) to bit 0; right moves bit 0 to the top (wsnoc).
# Rotation by k bits is k one-bit rotations.
law rot_def:
  for +p: Nat
  for +b: Bool
  for +h: Bool
  for +t: Word(p)
  for +u: Word(1n+p)
  for +w: Word(32n)
  {C.wlast(0n, WCon{b, WNil{}}) == b : Bool} &
    {C.wlast(1n+p, WCon{b, u}) == C.wlast(p, u) : Bool} &
    {C.winit(0n, WCon{b, WNil{}}) == WNil{} : Word(0n)} &
    {C.winit(1n+p, WCon{b, u}) == WCon{b, C.winit(p, u)} : Word(1n+p)} &
    {C.wsnoc(0n, WNil{}, b) == WCon{b, WNil{}} : Word(1n)} &
    {C.wsnoc(1n+p, WCon{h, t}, b) == WCon{h, C.wsnoc(p, t, b)} : Word(2n+p)} &
    {C.rotl1(w) == WCon{C.wlast(31n, w), C.winit(31n, w)} : Word(32n)} &
    {C.rotlk(0n, w) == w : Word(32n)} &
    {C.rotlk(1n+p, w) == C.rotl1(C.rotlk(p, w)) : Word(32n)} &
    {C.rotrk(0n, w) == w : Word(32n)} &
    {C.rotrk(1n+p, w) == C.rotrk(p, C.rotr1(w)) : Word(32n)}

# rotr1 is stated on a word split into its least significant bit and the rest.
law rotr1_def:
  for +b: Bool
  for +t: Word(31n)
  {C.rotr1(WCon{b, t}) == C.wsnoc(31n, t, b) : Word(32n)}

# [R-ROT] A rotation amount is the low 5 bits of the word, as a number.
law amt_def:
  for +n: Nat
  for +m: Nat
  for +h: Bool
  for +t: Word(Nat.add(n, m))
  for +w: Word(32n)
  for +v: Word(m)
  {C.amt(w) == Word.to_nat(5n, C.wlo(5n, 27n, w)) : Nat} &
    {C.wlo(0n, m, v) == WNil{} : Word(0n)} &
    {C.wlo(1n+n, m, WCon{h, t}) == WCon{h, C.wlo(n, m, t)} : Word(1n+n)}

law shamt_def:
  for +n: Nat
  for +m: Nat
  for +h: Bool
  for +t: Word(Nat.add(n, m))
  for +w: Word(32n)
  for +v: Word(m)
  {C.whi(0n, m, v) == v : Word(m)} &
    {C.whi(1n+n, m, WCon{h, t}) == C.whi(n, m, t) : Word(m)} &
    {C.shsel(True{}, w) == 32n : Nat} &
    {C.shsel(False{}, w) == C.amt(w) : Nat} &
    {C.shamt(w) == C.shsel(C.nonzero(27n, C.whi(5n, 27n, w)), w) : Nat}

law shamt_high:
  for +w: Word(32n)
  for +h: {C.nonzero(27n, C.whi(5n, 27n, w)) == True{} : Bool}
  {C.shamt(w) == 32n : Nat}

law shamt_low:
  for +w: Word(32n)
  for +h: {C.nonzero(27n, C.whi(5n, 27n, w)) == False{} : Bool}
  {C.shamt(w) == C.amt(w) : Nat}

law wshift_sat:
  for +a: Word(32n)
  for +k: Word(32n)
  for +h: {C.nonzero(27n, C.whi(5n, 27n, k)) == True{} : Bool}
  {C.shlk(C.shamt(k), a) == Word.zero(32n) : Word(32n)} &
    {C.shrk(C.shamt(k), a) == Word.zero(32n) : Word(32n)} &
    {C.sark(C.shamt(k), a) == wfill(32n, C.wlast(31n, a)) : Word(32n)} &
    {C.sark(31n, a) == wfill(32n, C.wlast(31n, a)) : Word(32n)}

law wshift_runs:
  {C.eval(C.EShlw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(0)}}, C.StNil{}) == C.lit(2147483649) : Word(32n)} &
    {C.eval(C.EShlw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(1)}}, C.StNil{}) == C.lit(2) : Word(32n)} &
    {C.eval(C.EShlw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(31)}}, C.StNil{}) == C.lit(2147483648) : Word(32n)} &
    {C.eval(C.EShlw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(32)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.EShlw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(33)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.EShlw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(4294967295)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.EShrw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(0)}}, C.StNil{}) == C.lit(2147483649) : Word(32n)} &
    {C.eval(C.EShrw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(1)}}, C.StNil{}) == C.lit(1073741824) : Word(32n)} &
    {C.eval(C.EShrw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(31)}}, C.StNil{}) == C.lit(1) : Word(32n)} &
    {C.eval(C.EShrw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(32)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.EShrw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(33)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.EShrw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(4294967295)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(0)}}, C.StNil{}) == C.lit(2147483649) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(1)}}, C.StNil{}) == C.lit(3221225472) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(4239033680)}, C.ELit{C.lit(15)}}, C.StNil{}) == C.lit(4294965589) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(31)}}, C.StNil{}) == C.lit(4294967295) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(32)}}, C.StNil{}) == C.lit(4294967295) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(33)}}, C.StNil{}) == C.lit(4294967295) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483649)}, C.ELit{C.lit(4294967295)}}, C.StNil{}) == C.lit(4294967295) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483647)}, C.ELit{C.lit(32)}}, C.StNil{}) == C.lit(0) : Word(32n)} &
    {C.eval(C.ESarw{C.ELit{C.lit(2147483647)}, C.ELit{C.lit(4294967295)}}, C.StNil{}) == C.lit(0) : Word(32n)}

# The MAC example in core.bend: procedure 0 is the dot product x6 += x0 *
# x3; x6 += x1 * x4; x6 += x2 * x5, and `call 0; x7 ^= x6; uncall 0`
# computes it into x7 and uncomputes the accumulator x6.
law example_mac_def:
  for +x: Nat
  for +y: Nat
  for +z: Nat
  {C.mac(x, y, z) == C.SUpd{C.OAdd{}, x, C.EMul{C.EVar{y}, C.EVar{z}}} : C.Stmt} &
    {C.dprocs() == C.PCon{C.SSeq{C.mac(6n, 0n, 3n), C.SSeq{C.mac(6n, 1n, 4n), C.mac(6n, 2n, 5n)}}, C.PNil{}} : C.Procs} &
    {C.dprog() == C.SSeq{C.SCall{0n}, C.SSeq{C.SUpd{C.OXor{}, 7n, C.EVar{6n}}, C.SUncall{0n}}} : C.Stmt} &
    {C.dstart() == C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(2), C.StCon{C.lit(3), C.StCon{C.lit(4), C.StCon{C.lit(5), C.StCon{C.lit(6), C.StCon{C.lit(0), C.StCon{C.lit(0), C.StNil{}}}}}}}}}} : C.Outcome}

law example_mac_wf:
  {Bool.and(C.wf(8n, 1n, C.dprog()), C.wf_procs(8n, 1n, C.dprocs())) == True{} : Bool}

law example_mac_runs:
  {C.exec(C.dprocs(), 4n, C.dprog(), 0n, True{}, C.dstart()) == C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(2), C.StCon{C.lit(3), C.StCon{C.lit(4), C.StCon{C.lit(5), C.StCon{C.lit(6), C.StCon{C.lit(0), C.StCon{C.lit(32), C.StNil{}}}}}}}}}} : C.Outcome}

law example_mac_back:
  {C.exec(C.dprocs(), 4n, C.inv(C.dprog()), 0n, True{}, C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(2), C.StCon{C.lit(3), C.StCon{C.lit(4), C.StCon{C.lit(5), C.StCon{C.lit(6), C.StCon{C.lit(0), C.StCon{C.lit(32), C.StNil{}}}}}}}}}}) == C.dstart() : C.Outcome}

# The rotation example: the ChaCha20 quarter round on [x0, x1, x2, x3],
# checked on the test vector of RFC 8439 section 2.1.1 (0x11111111 =
# 286331153, 0x01020304 = 16909060, 0x9b8d6f43 = 2609737539, 0x01234567 =
# 19088743; 0xea2a92f4 = 3928658676, 0xcb1cf8ce = 3407673550, 0x4581472e =
# 1166100270, 0x5881c4bb = 1484899515).
law example_qr_def:
  for +a: Nat
  for +b: Nat
  for +d: Nat
  for +r: U32
  {C.qstep(a, b, d, r) == C.SSeq{C.SUpd{C.OAdd{}, a, C.EVar{b}}, C.SSeq{C.SUpd{C.OXor{}, d, C.EVar{a}}, C.SUpd{C.ORotl{}, d, C.ELit{C.lit(r)}}}} : C.Stmt} &
    {C.qround() == C.SSeq{C.qstep(0n, 1n, 3n, 16), C.SSeq{C.qstep(2n, 3n, 1n, 12), C.SSeq{C.qstep(0n, 1n, 3n, 8), C.qstep(2n, 3n, 1n, 7)}}} : C.Stmt} &
    {C.qstart() == C.ROk{C.StCon{C.lit(286331153), C.StCon{C.lit(16909060), C.StCon{C.lit(2609737539), C.StCon{C.lit(19088743), C.StNil{}}}}}} : C.Outcome}

law example_qr_wf:
  {C.wf(4n, 0n, C.qround()) == True{} : Bool}

law example_qr_runs:
  {C.exec(C.PNil{}, 4n, C.qround(), 0n, True{}, C.qstart()) == C.ROk{C.StCon{C.lit(3928658676), C.StCon{C.lit(3407673550), C.StCon{C.lit(1166100270), C.StCon{C.lit(1484899515), C.StNil{}}}}}} : C.Outcome}

law example_qr_back:
  {C.exec(C.PNil{}, 4n, C.inv(C.qround()), 0n, True{}, C.ROk{C.StCon{C.lit(3928658676), C.StCon{C.lit(3407673550), C.StCon{C.lit(1166100270), C.StCon{C.lit(1484899515), C.StNil{}}}}}}) == C.qstart() : C.Outcome}

# The shift example: x1 ^= x0 << 7; x1 ^= x0 >> 25 and x2 ^= x0; x2 rotl= 7
# both give rotl(x0, 7): on [0x80000001, 0, 0] the result is [0x80000001,
# 0xc0, 0xc0].
law example_shift_def:
  {C.sprog() == C.SSeq{C.SUpd{C.OXor{}, 1n, C.EShl{C.EVar{0n}, 7n}}, C.SSeq{C.SUpd{C.OXor{}, 1n, C.EShr{C.EVar{0n}, 25n}}, C.SSeq{C.SUpd{C.OXor{}, 2n, C.EVar{0n}}, C.SUpd{C.ORotl{}, 2n, C.ELit{C.lit(7)}}}}} : C.Stmt} &
    {C.sstart() == C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(0), C.StCon{C.lit(0), C.StNil{}}}}} : C.Outcome}

law example_shift_wf:
  {C.wf(3n, 0n, C.sprog()) == True{} : Bool}

law example_shift_runs:
  {C.exec(C.PNil{}, 4n, C.sprog(), 0n, True{}, C.sstart()) == C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(192), C.StCon{C.lit(192), C.StNil{}}}}} : C.Outcome}

law example_shift_back:
  {C.exec(C.PNil{}, 4n, C.inv(C.sprog()), 0n, True{}, C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(192), C.StCon{C.lit(192), C.StNil{}}}}}) == C.sstart() : C.Outcome}


# v0d (#93): the data memory, park annotations and burn
# -----------------------------------------------------

# [R-PARK] A statement that names a parked variable stops with SParked, as
# a PISA-T instruction that names a parked register traps with TPark: an
# update ...
law upd_parked:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +op: C.Op
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SUpd{op, x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

# ... an if whose entry condition reads a parked variable ...
law if_parked:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

# ... or whose exit assertion does, after either branch ...
law if_exit_parked_true:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
  for +ld: {C.flive(C.pf(s1), d) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

law if_exit_parked_false:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
  for +ld: {C.flive(C.pf(s1), d) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

# ... a loop whose entry assertion reads a parked variable ...
law loop_parked_entry:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

# ... or whose exit condition does.
law loop_parked_exit:
  for +ps: C.Procs
  for +j: Nat
  for +a: C.Exp
  for +b: C.Stmt
  for +r: C.Stmt
  for +c: C.Exp
  for +it: Nat
  for +first: Bool
  for +s: C.Store
  for +y: C.Store
  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
  for +ly: {C.flive(C.pf(y), c) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

# [R-EXCH] x <=> m[e] whose checks pass (x does not occur in e, x exists, e
# reads existing variables; x and e's variables are not parked; the address
# is inside the data memory) exchanges x and the memory word ...
law exch_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == True{} : Bool}
  for +hb: {C.inmem(s, C.eval(e, s)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.ROk{C.xch(s, x, C.eval(e, s))} : C.Outcome}

# ... [R-CHK] one whose update check fails stops with SCheck ...
law exch_trap:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# ... one that names a parked variable stops with SParked ...
law exch_parked:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

# ... and one whose address is past the end of the data memory stops with
# SMem (PISA-T TMem).
law exch_bounds:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == True{} : Bool}
  for +hb: {C.inmem(s, C.eval(e, s)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SMem{}} : C.Outcome}

# [R-MXOR] x ^= m[e], with the same checks.
law mxor_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == True{} : Bool}
  for +hb: {C.inmem(s, C.eval(e, s)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))} : C.Outcome}

law mxor_trap:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

law mxor_parked:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

law mxor_bounds:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
  for +hl: {C.rlive(s, x, e) == True{} : Bool}
  for +hb: {C.inmem(s, C.eval(e, s)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SMem{}} : C.Outcome}

# [R-PARK] park x (z: parkz x) on an existing, unparked x (zero for parkz)
# parks it; an x already parked stops with SParked (TPark), a nonzero x
# for parkz with SNull (TNull), a missing x with SCheck.
law park_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}
  for +hz: {C.zok(z, C.get(s, x)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.ROk{C.park(z, s, x)} : C.Outcome}

law park_parked:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

law park_null:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}
  for +hz: {C.zok(z, C.get(s, x)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SNull{}} : C.Outcome}

law park_missing:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-PARK] wake x (z: wakez x) on an x parked in the same mode (zero for
# wakez) wakes it; a live x or a cross-mode wake stops with SParked, a
# nonzero x for wakez with SNull, a missing x with SCheck.
law wake_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hw: {C.wflag(z, s, x) == True{} : Bool}
  for +hz: {C.zok(z, C.get(s, x)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.ROk{C.wake(z, s, x)} : C.Outcome}

law wake_flag:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hw: {C.wflag(z, s, x) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

law wake_null:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hw: {C.wflag(z, s, x) == True{} : Bool}
  for +hz: {C.zok(z, C.get(s, x)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SNull{}} : C.Outcome}

law wake_missing:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +z: Bool
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-BURN] burn x sets an existing, unparked x to 0; a parked x stops with
# SParked, a missing x with SCheck.
law burn_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.SBurn{x}, it, True{}, C.ROk{s}) == C.ROk{C.vset(s, x, Word.zero(32n))} : C.Outcome}

law burn_parked:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SBurn{x}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}

law burn_missing:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.SBurn{x}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-HORIZON] the inverse of a burn stops at the horizon ...
law burn_back:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  {C.exec(ps, 1n+j, C.inv(C.SBurn{x}), it, True{}, C.ROk{s}) == C.RStop{C.SHorizon{}} : C.Outcome}

# ... and with a missing x it stops with SCheck.
law burn_back_missing:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +x: Nat
  for +s: C.Store
  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
  {C.exec(ps, 1n+j, C.inv(C.SBurn{x}), it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}

# [R-EXCH] An exchange of an existing x with a memory word inside the data
# memory swaps the two words ...
law exch_effect:
  for  s: C.Store
  for  x: Nat
  for  a: Word(32n)
  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
  for +ha: {C.inmem(s, a) == True{} : Bool}
  {C.get(C.xch(s, x, a), x) == C.mget(s, a) : Word(32n)} &
    {C.mget(C.xch(s, x, a), a) == C.get(s, x) : Word(32n)}

# ... leaves every other variable unchanged, and keeps the park flags.
law exch_frame:
  for  s: C.Store
  for  x: Nat
  for  a: Word(32n)
  for  y: Nat
  for +ny: {C.same(x, y) == False{} : Bool}
  {C.get(C.xch(s, x, a), y) == C.get(s, y) : Word(32n)} &
    {C.pf(C.xch(s, x, a)) == C.pf(s) : C.Flags}

# [R-MEM] The data memory, addressed by a word: an access walks the memory
# and steps the address down by 1 (dec) until it is 0 (nz is truth of the
# address); past the end a read gives 0, a write changes nothing and the
# bounds check fails.
law mem_def:
  for +h: Word(32n)
  for +t: C.Mem
  for +w: Word(32n)
  for +v: Word(32n)
  for +nz: Bool
  {C.dec(w) == Word.sub(32n, w, C.lit(1)) : Word(32n)} &
    {C.mfits(C.MNil{}, w, nz) == False{} : Bool} &
    {C.mfits(C.MCon{h, t}, w, False{}) == True{} : Bool} &
    {C.mfits(C.MCon{h, t}, w, True{}) == C.mfits(t, C.dec(w), C.truth(C.dec(w))) : Bool} &
    {C.mread(C.MNil{}, w, nz) == Word.zero(32n) : Word(32n)} &
    {C.mread(C.MCon{h, t}, w, False{}) == h : Word(32n)} &
    {C.mread(C.MCon{h, t}, w, True{}) == C.mread(t, C.dec(w), C.truth(C.dec(w))) : Word(32n)} &
    {C.mwrite(C.MNil{}, w, nz, v) == C.MNil{} : C.Mem} &
    {C.mwrite(C.MCon{h, t}, w, False{}, v) == C.MCon{v, t} : C.Mem} &
    {C.mwrite(C.MCon{h, t}, w, True{}, v) == C.MCon{h, C.mwrite(t, C.dec(w), C.truth(C.dec(w)), v)} : C.Mem}

# [R-MEM] A store's data memory follows its variables.
law mstore_def:
  for +z: Bool
  for +h: Word(32n)
  for +t: C.Store
  for +m: C.Mem
  for +w: Word(32n)
  for +v: Word(32n)
  {C.inmem(C.StNil{}, w) == False{} : Bool} &
    {C.inmem(C.StCon{h, t}, w) == C.inmem(t, w) : Bool} &
    {C.inmem(C.StPark{z, h, t}, w) == C.inmem(t, w) : Bool} &
    {C.inmem(C.StMem{m}, w) == C.mfits(m, w, C.truth(w)) : Bool} &
    {C.mget(C.StNil{}, w) == Word.zero(32n) : Word(32n)} &
    {C.mget(C.StCon{h, t}, w) == C.mget(t, w) : Word(32n)} &
    {C.mget(C.StPark{z, h, t}, w) == C.mget(t, w) : Word(32n)} &
    {C.mget(C.StMem{m}, w) == C.mread(m, w, C.truth(w)) : Word(32n)} &
    {C.mset(C.StNil{}, w, v) == C.StNil{} : C.Store} &
    {C.mset(C.StCon{h, t}, w, v) == C.StCon{h, C.mset(t, w, v)} : C.Store} &
    {C.mset(C.StPark{z, h, t}, w, v) == C.StPark{z, h, C.mset(t, w, v)} : C.Store} &
    {C.mset(C.StMem{m}, w, v) == C.StMem{C.mwrite(m, w, C.truth(w), v)} : C.Store}

# A write of variable x (no change if x is missing).
law vset_def:
  for +z: Bool
  for +h: Word(32n)
  for +t: C.Store
  for +m: C.Mem
  for +p: Nat
  for +x: Nat
  for +w: Word(32n)
  {C.vset(C.StNil{}, x, w) == C.StNil{} : C.Store} &
    {C.vset(C.StCon{h, t}, 0n, w) == C.StCon{w, t} : C.Store} &
    {C.vset(C.StCon{h, t}, 1n+p, w) == C.StCon{h, C.vset(t, p, w)} : C.Store} &
    {C.vset(C.StPark{z, h, t}, 0n, w) == C.StPark{z, w, t} : C.Store} &
    {C.vset(C.StPark{z, h, t}, 1n+p, w) == C.StPark{z, h, C.vset(t, p, w)} : C.Store} &
    {C.vset(C.StMem{m}, x, w) == C.StMem{m} : C.Store}

# [R-EXCH] The exchange.
law exch_def:
  for +s: C.Store
  for +x: Nat
  for +a: Word(32n)
  {C.xch(s, x, a) == C.mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x)) : C.Store}

# [R-PARK] The park flags of a store, and what they allow: a parked
# variable has flag True, a missing one counts as not parked.
law flags_def:
  for +z: Bool
  for +h: Word(32n)
  for +t: C.Store
  for +m: C.Mem
  for +p: Bool
  for +f: C.Flags
  for +q: Nat
  for +y: Nat
  for +x: Nat
  for +v: Word(32n)
  for +a: C.Exp
  for +b: C.Exp
  for +k: Nat
  for +e: C.Exp
  for +s: C.Store
  {C.pf(C.StNil{}) == C.FNil{} : C.Flags} &
    {C.pf(C.StCon{h, t}) == C.FCon{False{}, C.pf(t)} : C.Flags} &
    {C.pf(C.StPark{z, h, t}) == C.FCon{True{}, C.pf(t)} : C.Flags} &
    {C.pf(C.StMem{m}) == C.FNil{} : C.Flags} &
    {C.fparked(C.FNil{}, y) == False{} : Bool} &
    {C.fparked(C.FCon{p, f}, 0n) == p : Bool} &
    {C.fparked(C.FCon{p, f}, 1n+q) == C.fparked(f, q) : Bool} &
    {C.fnone(C.FNil{}) == True{} : Bool} &
    {C.fnone(C.FCon{p, f}) == Bool.and(Bool.not(p), C.fnone(f)) : Bool} &
    {C.rlive(s, x, e) == Bool.and(Bool.not(C.fparked(C.pf(s), x)), C.flive(C.pf(s), e)) : Bool} &
    {C.flive(f, C.ELit{v}) == True{} : Bool} &
    {C.flive(f, C.EVar{y}) == Bool.not(C.fparked(f, y)) : Bool} &
    {C.flive(f, C.EAdd{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.ESub{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EXor{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EAnd{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EOr{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.ENot{a}) == C.flive(f, a) : Bool} &
    {C.flive(f, C.EEq{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.ELt{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EMul{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EShlw{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EShrw{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.ESarw{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
    {C.flive(f, C.EShl{a, k}) == C.flive(f, a) : Bool} &
    {C.flive(f, C.EShr{a, k}) == C.flive(f, a) : Bool}

# [R-PARK] The park effects and the wake mode check: park makes a live
# variable parked with mode z, wake makes a parked one live, and both keep
# its word; wake needs the same mode.
law park_def:
  for +z: Bool
  for +y: Bool
  for +h: Word(32n)
  for +t: C.Store
  for +m: C.Mem
  for +p: Nat
  for +x: Nat
  {C.beq(y, z) == Bool.not(Bool.xor(y, z)) : Bool} &
    {C.zok(True{}, h) == Bool.not(C.truth(h)) : Bool} &
    {C.zok(False{}, h) == True{} : Bool} &
    {C.park(z, C.StNil{}, x) == C.StNil{} : C.Store} &
    {C.park(z, C.StCon{h, t}, 0n) == C.StPark{z, h, t} : C.Store} &
    {C.park(z, C.StCon{h, t}, 1n+p) == C.StCon{h, C.park(z, t, p)} : C.Store} &
    {C.park(z, C.StPark{y, h, t}, 0n) == C.StPark{y, h, t} : C.Store} &
    {C.park(z, C.StPark{y, h, t}, 1n+p) == C.StPark{y, h, C.park(z, t, p)} : C.Store} &
    {C.park(z, C.StMem{m}, x) == C.StMem{m} : C.Store} &
    {C.wflag(z, C.StNil{}, x) == False{} : Bool} &
    {C.wflag(z, C.StCon{h, t}, 0n) == False{} : Bool} &
    {C.wflag(z, C.StCon{h, t}, 1n+p) == C.wflag(z, t, p) : Bool} &
    {C.wflag(z, C.StPark{y, h, t}, 0n) == C.beq(y, z) : Bool} &
    {C.wflag(z, C.StPark{y, h, t}, 1n+p) == C.wflag(z, t, p) : Bool} &
    {C.wflag(z, C.StMem{m}, x) == False{} : Bool} &
    {C.wake(z, C.StNil{}, x) == C.StNil{} : C.Store} &
    {C.wake(z, C.StCon{h, t}, 0n) == C.StCon{h, t} : C.Store} &
    {C.wake(z, C.StCon{h, t}, 1n+p) == C.StCon{h, C.wake(z, t, p)} : C.Store} &
    {C.wake(z, C.StPark{y, h, t}, 0n) == C.StCon{h, t} : C.Store} &
    {C.wake(z, C.StPark{y, h, t}, 1n+p) == C.StPark{y, h, C.wake(z, t, p)} : C.Store} &
    {C.wake(z, C.StMem{m}, x) == C.StMem{m} : C.Store}

# [R-HORIZON] Horizon-free code: no burn and no inverse of a burn, also
# inside branches and loop bodies; a horizon-free table has horizon-free
# bodies. (A call is horizon-free; L1 asks for a horizon-free table.)
law hfree_def:
  for +op: C.Op
  for +x: Nat
  for +p: Nat
  for +e: C.Exp
  for +c: C.Exp
  for +d: C.Exp
  for +a: C.Stmt
  for +b: C.Stmt
  for +z: Bool
  for +t: C.Procs
  {C.hfree(C.SSkip{}) == True{} : Bool} &
    {C.hfree(C.SUpd{op, x, e}) == True{} : Bool} &
    {C.hfree(C.SSeq{a, b}) == Bool.and(C.hfree(a), C.hfree(b)) : Bool} &
    {C.hfree(C.SIf{c, a, b, d}) == Bool.and(C.hfree(a), C.hfree(b)) : Bool} &
    {C.hfree(C.SCall{p}) == True{} : Bool} &
    {C.hfree(C.SUncall{p}) == True{} : Bool} &
    {C.hfree(C.SLoop{c, a, b, d}) == Bool.and(C.hfree(a), C.hfree(b)) : Bool} &
    {C.hfree(C.SExch{x, e}) == True{} : Bool} &
    {C.hfree(C.SMxor{x, e}) == True{} : Bool} &
    {C.hfree(C.SPark{z, x}) == True{} : Bool} &
    {C.hfree(C.SWake{z, x}) == True{} : Bool} &
    {C.hfree(C.SBurn{x}) == False{} : Bool} &
    {C.hfree(C.SUnburn{x}) == False{} : Bool} &
    {C.hfree_procs(C.PNil{}) == True{} : Bool} &
    {C.hfree_procs(C.PCon{a, t}) == Bool.and(C.hfree(a), C.hfree_procs(t)) : Bool}

# The memory example in core.bend: `from i == 0 do t <=> m[i]; t <=> m[j];
# t <=> m[i]; i += 1; j -= 1 loop skip until i == h` reverses the array in
# the data memory, and its inverse gives it back. (mswap(t, i, j) swaps
# m[i] and m[j] only when i and j differ; here i < j in every iteration.)
law example_mem_def:
  for +t: Nat
  for +i: Nat
  for +j: Nat
  {C.mswap(t, i, j) == C.SSeq{C.SExch{t, C.EVar{i}}, C.SSeq{C.SExch{t, C.EVar{j}}, C.SExch{t, C.EVar{i}}}} : C.Stmt} &
    {C.aprog() == C.SLoop{C.EEq{C.EVar{0n}, C.ELit{C.lit(0)}}, C.SSeq{C.mswap(2n, 0n, 1n), C.SSeq{C.SUpd{C.OAdd{}, 0n, C.ELit{C.lit(1)}}, C.SUpd{C.OSub{}, 1n, C.ELit{C.lit(1)}}}}, C.SSkip{}, C.EEq{C.EVar{0n}, C.EVar{3n}}} : C.Stmt} &
    {C.astart() == C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(3), C.StCon{C.lit(0), C.StCon{C.lit(2), C.StMem{C.MCon{C.lit(10), C.MCon{C.lit(20), C.MCon{C.lit(30), C.MCon{C.lit(40), C.MNil{}}}}}}}}}}} : C.Outcome}

law example_mem_wf:
  {Bool.and(C.wf(4n, 0n, C.aprog()), C.hfree(C.aprog())) == True{} : Bool}

law example_mem_runs:
  {C.exec(C.PNil{}, 4n, C.aprog(), 8n, True{}, C.astart()) == C.ROk{C.StCon{C.lit(2), C.StCon{C.lit(1), C.StCon{C.lit(0), C.StCon{C.lit(2), C.StMem{C.MCon{C.lit(40), C.MCon{C.lit(30), C.MCon{C.lit(20), C.MCon{C.lit(10), C.MNil{}}}}}}}}}}} : C.Outcome}

law example_mem_back:
  {C.exec(C.PNil{}, 4n, C.inv(C.aprog()), 8n, True{}, C.ROk{C.StCon{C.lit(2), C.StCon{C.lit(1), C.StCon{C.lit(0), C.StCon{C.lit(2), C.StMem{C.MCon{C.lit(40), C.MCon{C.lit(30), C.MCon{C.lit(20), C.MCon{C.lit(10), C.MNil{}}}}}}}}}}}) == C.astart() : C.Outcome}

# The park example: `parkz x2; park x1; x0 += 5; wake x1; wakez x2` on [1,
# 7, 0] gives [6, 7, 0] and back; the cross-mode wake `parkz x2; wake x2`
# stops with SParked, `parkz x1` (x1 = 7) with SNull, and `park x1; x0 +=
# x1`, which reads the parked x1, with SParked.
law example_park_def:
  {C.pprog() == C.SSeq{C.SPark{True{}, 2n}, C.SSeq{C.SPark{False{}, 1n}, C.SSeq{C.SUpd{C.OAdd{}, 0n, C.ELit{C.lit(5)}}, C.SSeq{C.SWake{False{}, 1n}, C.SWake{True{}, 2n}}}}} : C.Stmt} &
    {C.pbad() == C.SSeq{C.SPark{True{}, 2n}, C.SWake{False{}, 2n}} : C.Stmt} &
    {C.pnull() == C.SPark{True{}, 1n} : C.Stmt} &
    {C.pread() == C.SSeq{C.SPark{False{}, 1n}, C.SUpd{C.OAdd{}, 0n, C.EVar{1n}}} : C.Stmt} &
    {C.pstart() == C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(7), C.StCon{C.lit(0), C.StNil{}}}}} : C.Outcome}

law example_park_wf:
  {Bool.and(C.wf(3n, 0n, C.pprog()), C.hfree(C.pprog())) == True{} : Bool}

law example_park_runs:
  {C.exec(C.PNil{}, 4n, C.pprog(), 0n, True{}, C.pstart()) == C.ROk{C.StCon{C.lit(6), C.StCon{C.lit(7), C.StCon{C.lit(0), C.StNil{}}}}} : C.Outcome}

law example_park_back:
  {C.exec(C.PNil{}, 4n, C.inv(C.pprog()), 0n, True{}, C.ROk{C.StCon{C.lit(6), C.StCon{C.lit(7), C.StCon{C.lit(0), C.StNil{}}}}}) == C.pstart() : C.Outcome}

law example_park_cross:
  {C.exec(C.PNil{}, 4n, C.pbad(), 0n, True{}, C.pstart()) == C.RStop{C.SParked{}} : C.Outcome}

law example_park_null:
  {C.exec(C.PNil{}, 4n, C.pnull(), 0n, True{}, C.pstart()) == C.RStop{C.SNull{}} : C.Outcome}

law example_park_read:
  {C.exec(C.PNil{}, 4n, C.pread(), 0n, True{}, C.pstart()) == C.RStop{C.SParked{}} : C.Outcome}

# The burn example: `x1 += x0; burn x0` on [3, 0] gives [0, 3]; it is not
# horizon-free, and its inverse stops at the horizon.
law example_burn_def:
  {C.bprog() == C.SSeq{C.SUpd{C.OAdd{}, 1n, C.EVar{0n}}, C.SBurn{0n}} : C.Stmt} &
    {C.bstart() == C.ROk{C.StCon{C.lit(3), C.StCon{C.lit(0), C.StNil{}}}} : C.Outcome}

law example_burn_wf:
  {Bool.and(C.wf(2n, 0n, C.bprog()), Bool.not(C.hfree(C.bprog()))) == True{} : Bool}

law example_burn_runs:
  {C.exec(C.PNil{}, 4n, C.bprog(), 0n, True{}, C.bstart()) == C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(3), C.StNil{}}}} : C.Outcome}

law example_burn_back:
  {C.exec(C.PNil{}, 4n, C.inv(C.bprog()), 0n, True{}, C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(3), C.StNil{}}}}) == C.RStop{C.SHorizon{}} : C.Outcome}

