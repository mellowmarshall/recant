# Recant core v0a: the built-in laws (issue #56), stated on the semantics in
# core.bend. The owner writes and locks this file; PROOF.bend proves it.

import Base
import ./core.bend as C

# L1 Reversibility: running a well-formed statement and then its syntactic
# inverse gives back the starting state if the statement succeeded, and a
# trapped state if it trapped (law L3), for every statement and every state.
law reversible:
  for -n: Nat
  for +c: C.Stmt
  for +st: C.Outcome
  for  w: C.WF(n, c)
  {C.exec(C.inv(c), C.exec(c, st)) == C.restored(C.exec(c, st), st) : C.Outcome}

# L3 Progress: straight-line code never traps on a state that is not trapped.
# Only a failed exit assertion can trap.
law progress:
  for +c: C.Stmt
  for +st: C.Outcome
  for  w: C.Straight(c)
  for  ok: C.IsOk(st)
  C.IsOk(C.exec(c, st))

# Step laws: what each construct does. They pin the semantics, so that no
# change to core.bend can satisfy L1 and L3 by doing nothing or by trapping.

# [R-SKIP]
law skip_step:
  for +st: C.Outcome
  {C.exec(C.SSkip{}, st) == st : C.Outcome}

# [R-UPD]
law upd_step:
  for +op: C.Op
  for +x: Nat
  for +e: C.Exp
  for +s: C.Store
  {C.exec(C.SUpd{op, x, e}, C.ROk{s}) == C.ROk{C.upd(op, s, x, C.eval(e, s))} : C.Outcome}

# [R-SEQ]
law seq_step:
  for +a: C.Stmt
  for +b: C.Stmt
  for +st: C.Outcome
  {C.exec(C.SSeq{a, b}, st) == C.exec(b, C.exec(a, st)) : C.Outcome}

# [R-IF] then-branch: the condition is true, the branch succeeds with s1, and
# the exit assertion is true on s1, so the statement succeeds with s1.
law if_step_true:
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for hc: {C.truth(C.eval(c, s)) == True{} : Bool}
  for ht: {C.exec(t, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for hd: {C.truth(C.eval(d, s1)) == True{} : Bool}
  {C.exec(C.SIf{c, t, f, d}, C.ROk{s}) == C.ROk{s1} : C.Outcome}

# [R-IF] else-branch: the condition is false, the branch succeeds with s1,
# and the exit assertion is false on s1, so the statement succeeds with s1.
law if_step_false:
  for +c: C.Exp
  for +t: C.Stmt
  for +f: C.Stmt
  for +d: C.Exp
  for +s: C.Store
  for +s1: C.Store
  for hc: {C.truth(C.eval(c, s)) == False{} : Bool}
  for hf: {C.exec(f, C.ROk{s}) == C.ROk{s1} : C.Outcome}
  for hd: {C.truth(C.eval(d, s1)) == False{} : Bool}
  {C.exec(C.SIf{c, t, f, d}, C.ROk{s}) == C.ROk{s1} : C.Outcome}

# An update of an existing variable x applies the operator to x ...
law upd_effect:
  for +op: C.Op
  for  s: C.Store
  for  x: Nat
  for +k: Word(32n)
  for  b: {C.lt(x, C.len(s)) == True{} : Bool}
  {C.get(C.upd(op, s, x, k), x) == C.apply(op, C.get(s, x), k) : Word(32n)}

# ... and leaves every other variable unchanged.
law upd_frame:
  for +op: C.Op
  for  s: C.Store
  for  x: Nat
  for  y: Nat
  for +k: Word(32n)
  for  ne: {C.same(x, y) == False{} : Bool}
  {C.get(C.upd(op, s, x, k), y) == C.get(s, y) : Word(32n)}

# Running a statement keeps the number of variables in the store: if the run
# succeeds, the result has as many variables as the starting state.
law length_kept:
  for +c: C.Stmt
  for +st: C.Outcome
  {C.olen(C.exec(c, st), C.olen(st, 0n)) == C.olen(st, 0n) : Nat}

# The inverse of the inverse is the statement itself ...
law inv_inv:
  for c: C.Stmt
  {C.inv(C.inv(c)) == c : C.Stmt}

# ... and the inverse of a well-formed statement is well-formed.
law wf_inv:
  for -n: Nat
  for  c: C.Stmt
  for  w: C.WF(n, c)
  C.WF(n, C.inv(c))
