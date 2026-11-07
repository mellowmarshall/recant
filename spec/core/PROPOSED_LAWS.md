# Proposed law changes: core v0d (#93)

This file is a proposal to the owner of `LAWS.bend`. `scripts/laws/check.sh` does not check it.

## Adopted

Parts A and B of the v0d proposal were approved by the owner on 2026-11-07 (#93, #1) and are now in `core.bend`, `LAWS.bend` and `PROOF.bend` (132 laws; `check.sh` and `--verdict` pass). `README.md` describes them:

- **Part A:** definition laws for the product, the shifts and the rotations (`shift_def`, `rot_def`, `rotr1_def`, `amt_def`; new cases in `apply_def`, `op_inv_def`, `eval_def`, `occurs_def`, `vars_in_def`) and the MAC, ChaCha20 quarter-round and shift examples.
- **Part B:** the data memory (`x <=> m[e]`, `x ^= m[e]`), the park annotations (`park`, `parkz`, `wake`, `wakez`) and `burn`, with the stops `SMem`, `SParked`, `SNull` and `SHorizon`; L1 with the premise "horizon-free" (`hfree`); `progress` with the premise "no variable is parked" (`olive`); the step, store, definition and example laws of the new statements.

## Open: L1 up to the last horizon (follow-up of #93)

The owner's approval of 2026-11-07 does not include this law. It is a follow-up.

**Proposed, not proven.** L1 without the horizon premises: the inverse gives back the start, or stops at a horizon. The proof would have to carry the horizon case through the loop part of the L1 proof (the inverse body can stop at a horizon in any iteration), which is a new proof of about the size of the present loop lemma.

```
# The inverse of a statement with horizons reverses up to the last horizon:
# it gives back the starting state, or stops at a horizon.
def back_or_horizon(r: C.Outcome, t: C.Outcome) -> Type:
  match r:
    case C.ROk{s}:
      {C.ROk{s} == t : C.Outcome}
    case C.RStop{w}:
      match w:
        case C.SHorizon{}:
          Unit
        case C.SCheck{}:
          {C.RStop{C.SCheck{}} == t : C.Outcome}
        case C.SAssert{}:
          {C.RStop{C.SAssert{}} == t : C.Outcome}
        case C.SFuel{}:
          {C.RStop{C.SFuel{}} == t : C.Outcome}
        case C.SMem{}:
          {C.RStop{C.SMem{}} == t : C.Outcome}
        case C.SParked{}:
          {C.RStop{C.SParked{}} == t : C.Outcome}
        case C.SNull{}:
          {C.RStop{C.SNull{}} == t : C.Outcome}

law reversible_upto_horizon:
  for +ps: C.Procs
  for +k: Nat
  for +c: C.Stmt
  for +it: Nat
  for +st: C.Outcome
  back_or_horizon(C.exec(ps, k, C.inv(c), it, True{}, C.exec(ps, k, c, it, True{}, st)), restored(C.exec(ps, k, c, it, True{}, st), st))
```

