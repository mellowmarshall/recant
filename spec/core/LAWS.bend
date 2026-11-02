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
# variables, or it stopped on an exit assertion or on fuel.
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

# Straight-line code: no conditionals, calls or loops, so no assertion can
# fail and no fuel is used up.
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

# Main laws
# ---------

# L1 Reversibility: for EVERY statement c, loops included (no well-formedness
# premise: the run-time checks of core.bend make every statement
# reversible), every procedure table, every fuel, every iteration budget and
# every state, running c and then its
# inverse gives back the starting state if c finished, and the same stop if
# c stopped.
law reversible:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +st: C.Outcome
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
# variables, never stops, and the store keeps its n variables.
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

# [R-UPD] an update whose run-time check passes updates the variable
law upd_step:
  for +ps: C.Procs
  for +j: Nat
  for +it: Nat
  for +op: C.Op
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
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
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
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
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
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
  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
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
  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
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
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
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
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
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
  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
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
  {C.get(C.StNil{}, x) == Word.zero(32n) : Word(32n)} &
    {C.get(C.StCon{h, t}, 0n) == h : Word(32n)} &
    {C.get(C.StCon{h, t}, 1n+p) == C.get(t, p) : Word(32n)}

# The number of variables.
law len_def:
  for +h: Word(32n)
  for +t: C.Store
  {C.len(C.StNil{}) == 0n : Nat} &
    {C.len(C.StCon{h, t}) == 1n+C.len(t) : Nat}

# [R-UPD] The update operators.
law apply_def:
  for +h: Word(32n)
  for +k: Word(32n)
  {C.apply(C.OAdd{}, h, k) == Word.add(32n, h, k) : Word(32n)} &
    {C.apply(C.OSub{}, h, k) == Word.sub(32n, h, k) : Word(32n)} &
    {C.apply(C.OXor{}, h, k) == Word.xor(32n, h, k) : Word(32n)}

# [R-INV] The inverse operators.
law op_inv_def:
  {C.op_inv(C.OAdd{}) == C.OSub{} : C.Op} &
    {C.op_inv(C.OSub{}) == C.OAdd{} : C.Op} &
    {C.op_inv(C.OXor{}) == C.OXor{} : C.Op}

# [R-UPD] An in-place update of variable x.
law upd_def:
  for +op: C.Op
  for +h: Word(32n)
  for +t: C.Store
  for +p: Nat
  for +x: Nat
  for +k: Word(32n)
  {C.upd(op, C.StNil{}, x, k) == C.StNil{} : C.Store} &
    {C.upd(op, C.StCon{h, t}, 0n, k) == C.StCon{C.apply(op, h, k), t} : C.Store} &
    {C.upd(op, C.StCon{h, t}, 1n+p, k) == C.StCon{h, C.upd(op, t, p, k)} : C.Store}

# [R-EXP] Expression values.
law eval_def:
  for +v: Word(32n)
  for +x: Nat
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
    {C.eval(C.ELt{a, b}, s) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), C.eval(b, s)))) : Word(32n)}

# [R-CHK] Does x occur in an expression?
law occurs_def:
  for +x: Nat
  for +v: Word(32n)
  for +y: Nat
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
    {C.occurs(x, C.ELt{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool}

# [R-BND] Does an expression read only variables below n?
law vars_in_def:
  for +n: Nat
  for +v: Word(32n)
  for +y: Nat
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
    {C.vars_in(n, C.ELt{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool}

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
  {C.wf(n, np, C.SSkip{}) == True{} : Bool} &
    {C.wf(n, np, C.SUpd{op, x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
    {C.wf(n, np, C.SSeq{a, b}) == Bool.and(C.wf(n, np, a), C.wf(n, np, b)) : Bool} &
    {C.wf(n, np, C.SIf{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool} &
    {C.wf(n, np, C.SCall{p}) == C.lt(p, np) : Bool} &
    {C.wf(n, np, C.SUncall{p}) == C.lt(p, np) : Bool} &
    {C.wf(n, np, C.SLoop{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool}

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
  {C.inv(C.SSkip{}) == C.SSkip{} : C.Stmt} &
    {C.inv(C.SUpd{op, x, e}) == C.SUpd{C.op_inv(op), x, e} : C.Stmt} &
    {C.inv(C.SSeq{a, b}) == C.SSeq{C.inv(b), C.inv(a)} : C.Stmt} &
    {C.inv(C.SIf{c, a, b, d}) == C.SIf{d, C.inv(a), C.inv(b), c} : C.Stmt} &
    {C.inv(C.SCall{p}) == C.SUncall{p} : C.Stmt} &
    {C.inv(C.SUncall{p}) == C.SCall{p} : C.Stmt} &
    {C.inv(C.SLoop{c, a, b, d}) == C.SLoop{d, C.inv(a), C.inv(b), c} : C.Stmt}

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
