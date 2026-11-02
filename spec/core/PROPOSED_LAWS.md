# Proposed law changes: core v0d (#93)

This file is a proposal to the owner of `LAWS.bend`. `scripts/laws/check.sh` does not check it. Each part was proven in a copy of `spec/core` with the proposed `LAWS.bend`: `check.sh` and `--verdict` pass. The proven copies are in `/data/Dev/recant/93-v0d-proposal/A` and `/B` (`core.bend`, `LAWS.bend`, `PROOF.bend`), outside git.

| Part | Needs | Laws | Check | `--verdict` |
|---|---|---|---|---|
| A | the committed `core.bend` | 81 (65 + 16 new; 5 changed) | 0.4 s | 1.0 s |
| B | A, and the `core.bend` change below | 132 (A + 51 new; 22 changed; the law words `Straight`, `nocheck`, `out_of_fuel` changed, `olive` new) | 0.6 s | 1.5 s |

One law is proposed but **not proven**: `reversible_upto_horizon` (part B, at the end).

## Why a proposal

1. **New statements need a change to `LAWS.bend`.** `Straight` in `LAWS.bend` has a case for each `C.Stmt` constructor, and `nocheck` and `out_of_fuel` have a case for each `C.Stop` constructor. Bend 2 needs a case for every constructor. So a new statement (`x <=> m[e]`, `park x`, `burn x`, ...) or a new stop reason makes `LAWS.bend` fail. The committed `core.bend` therefore adds only expressions and update operators (shifts, MAC, rotations). Part B holds the new statements.
2. **L1 cannot hold for `burn`.** `reversible` applies to every statement. `burn x` erases `x`, so no inverse gives back the start. Part B adds the premise "horizon-free" to L1.
3. **The new helpers have no definition laws.** The existing laws cover the committed additions (L1, L3, fuel and budget monotonicity, `length_kept`, `upd_step`, `upd_effect`, `inv_inv`, `wf_inv`). But no law fixes what `EShl`, `EMul` or `ORotl` compute. A `core.bend` change to a reversible operator with the wrong value would pass. Part A adds the definition laws.

## Part A: definition laws and examples for the committed additions

Part A works with the committed `core.bend`. To adopt it, paste the text into `LAWS.bend` and copy `PROOF.bend` from `/data/Dev/recant/93-v0d-proposal/A`.

- **Changed** (new cases): `apply_def` (`ORotl`, `ORotr`), `op_inv_def` (`ORotl` ↔ `ORotr`), `eval_def`, `occurs_def`, `vars_in_def` (`EMul`, `EShl`, `EShr`; each gets a new binder `k: Nat`).
- **New:** `shift_def`, `rot_def`, `rotr1_def`, `amt_def` (the helpers), `example_mac_def`, `example_mac_wf`, `example_mac_runs`, `example_mac_back` (dot product with MAC, copied out and uncomputed), `example_qr_def`, `example_qr_wf`, `example_qr_runs`, `example_qr_back` (ChaCha20 quarter round on the RFC 8439 §2.1.1 vector), `example_shift_def`, `example_shift_wf`, `example_shift_runs`, `example_shift_back` (SLLX/SRLX against ROTL, and back).

```diff
--- spec/core/LAWS.bend
+++ spec/core/LAWS.bend
@@ -666,13 +666,17 @@
   for +k: Word(32n)
   {C.apply(C.OAdd{}, h, k) == Word.add(32n, h, k) : Word(32n)} &
     {C.apply(C.OSub{}, h, k) == Word.sub(32n, h, k) : Word(32n)} &
-    {C.apply(C.OXor{}, h, k) == Word.xor(32n, h, k) : Word(32n)}
+    {C.apply(C.OXor{}, h, k) == Word.xor(32n, h, k) : Word(32n)} &
+    {C.apply(C.ORotl{}, h, k) == C.rotlk(C.amt(k), h) : Word(32n)} &
+    {C.apply(C.ORotr{}, h, k) == C.rotrk(C.amt(k), h) : Word(32n)}
 
 # [R-INV] The inverse operators.
 law op_inv_def:
   {C.op_inv(C.OAdd{}) == C.OSub{} : C.Op} &
     {C.op_inv(C.OSub{}) == C.OAdd{} : C.Op} &
-    {C.op_inv(C.OXor{}) == C.OXor{} : C.Op}
+    {C.op_inv(C.OXor{}) == C.OXor{} : C.Op} &
+    {C.op_inv(C.ORotl{}) == C.ORotr{} : C.Op} &
+    {C.op_inv(C.ORotr{}) == C.ORotl{} : C.Op}
 
 # [R-UPD] An in-place update of variable x.
 law upd_def:
@@ -690,6 +694,7 @@
 law eval_def:
   for +v: Word(32n)
   for +x: Nat
+  for +k: Nat
   for +a: C.Exp
   for +b: C.Exp
   for +s: C.Store
@@ -702,13 +707,17 @@
     {C.eval(C.EOr{a, b}, s) == Word.or(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
     {C.eval(C.ENot{a}, s) == C.b2w(Bool.not(C.truth(C.eval(a, s)))) : Word(32n)} &
     {C.eval(C.EEq{a, b}, s) == C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, s), C.eval(b, s)))) : Word(32n)} &
-    {C.eval(C.ELt{a, b}, s) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), C.eval(b, s)))) : Word(32n)}
+    {C.eval(C.ELt{a, b}, s) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), C.eval(b, s)))) : Word(32n)} &
+    {C.eval(C.EMul{a, b}, s) == Word.mul(32n, C.eval(a, s), C.eval(b, s)) : Word(32n)} &
+    {C.eval(C.EShl{a, k}, s) == C.shlk(k, C.eval(a, s)) : Word(32n)} &
+    {C.eval(C.EShr{a, k}, s) == C.shrk(k, C.eval(a, s)) : Word(32n)}
 
 # [R-CHK] Does x occur in an expression?
 law occurs_def:
   for +x: Nat
   for +v: Word(32n)
   for +y: Nat
+  for +k: Nat
   for +a: C.Exp
   for +b: C.Exp
   {C.occurs(x, C.ELit{v}) == False{} : Bool} &
@@ -720,13 +729,17 @@
     {C.occurs(x, C.EOr{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
     {C.occurs(x, C.ENot{a}) == C.occurs(x, a) : Bool} &
     {C.occurs(x, C.EEq{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
-    {C.occurs(x, C.ELt{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool}
+    {C.occurs(x, C.ELt{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
+    {C.occurs(x, C.EMul{a, b}) == Bool.or(C.occurs(x, a), C.occurs(x, b)) : Bool} &
+    {C.occurs(x, C.EShl{a, k}) == C.occurs(x, a) : Bool} &
+    {C.occurs(x, C.EShr{a, k}) == C.occurs(x, a) : Bool}
 
 # [R-BND] Does an expression read only variables below n?
 law vars_in_def:
   for +n: Nat
   for +v: Word(32n)
   for +y: Nat
+  for +k: Nat
   for +a: C.Exp
   for +b: C.Exp
   {C.vars_in(n, C.ELit{v}) == True{} : Bool} &
@@ -738,7 +751,10 @@
     {C.vars_in(n, C.EOr{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
     {C.vars_in(n, C.ENot{a}) == C.vars_in(n, a) : Bool} &
     {C.vars_in(n, C.EEq{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
-    {C.vars_in(n, C.ELt{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool}
+    {C.vars_in(n, C.ELt{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
+    {C.vars_in(n, C.EMul{a, b}) == Bool.and(C.vars_in(n, a), C.vars_in(n, b)) : Bool} &
+    {C.vars_in(n, C.EShl{a, k}) == C.vars_in(n, a) : Bool} &
+    {C.vars_in(n, C.EShr{a, k}) == C.vars_in(n, a) : Bool}
 
 # [R-CHK] The run-time check of an update.
 law upd_ok_def:
@@ -860,3 +876,116 @@
   for +c: C.Stmt
   for +w: {C.wf(n, np, c) == True{} : Bool}
   {C.wf(n, np, C.inv(c)) == True{} : Bool}
+
+# v0d (#93): shifts, rotations and the examples that use them and MAC
+# ------------------------------------------------------------------
+
+# [R-SHIFT] Shift by k bits: k single-bit shifts of Base's Word.shl and
+# Word.shr (logical); k >= 32 gives 0.
+law shift_def:
+  for +p: Nat
+  for +w: Word(32n)
+  {C.shlk(0n, w) == w : Word(32n)} &
+    {C.shlk(1n+p, w) == C.shlk(p, Word.shl(32n, w)) : Word(32n)} &
+    {C.shrk(0n, w) == w : Word(32n)} &
+    {C.shrk(1n+p, w) == C.shrk(p, Word.shr(32n, w)) : Word(32n)}
+
+# [R-ROT] Rotation by one bit: left moves bit i to bit i + 1 and the most
+# significant bit (wlast) to bit 0; right moves bit 0 to the top (wsnoc).
+# Rotation by k bits is k one-bit rotations.
+law rot_def:
+  for +p: Nat
+  for +b: Bool
+  for +h: Bool
+  for +t: Word(p)
+  for +u: Word(1n+p)
+  for +w: Word(32n)
+  {C.wlast(0n, WCon{b, WNil{}}) == b : Bool} &
+    {C.wlast(1n+p, WCon{b, u}) == C.wlast(p, u) : Bool} &
+    {C.winit(0n, WCon{b, WNil{}}) == WNil{} : Word(0n)} &
+    {C.winit(1n+p, WCon{b, u}) == WCon{b, C.winit(p, u)} : Word(1n+p)} &
+    {C.wsnoc(0n, WNil{}, b) == WCon{b, WNil{}} : Word(1n)} &
+    {C.wsnoc(1n+p, WCon{h, t}, b) == WCon{h, C.wsnoc(p, t, b)} : Word(2n+p)} &
+    {C.rotl1(w) == WCon{C.wlast(31n, w), C.winit(31n, w)} : Word(32n)} &
+    {C.rotlk(0n, w) == w : Word(32n)} &
+    {C.rotlk(1n+p, w) == C.rotl1(C.rotlk(p, w)) : Word(32n)} &
+    {C.rotrk(0n, w) == w : Word(32n)} &
+    {C.rotrk(1n+p, w) == C.rotrk(p, C.rotr1(w)) : Word(32n)}
+
+# rotr1 is stated on a word split into its least significant bit and the rest.
+law rotr1_def:
+  for +b: Bool
+  for +t: Word(31n)
+  {C.rotr1(WCon{b, t}) == C.wsnoc(31n, t, b) : Word(32n)}
+
+# [R-ROT] A rotation amount is the low 5 bits of the word, as a number.
+law amt_def:
+  for +n: Nat
+  for +m: Nat
+  for +h: Bool
+  for +t: Word(Nat.add(n, m))
+  for +w: Word(32n)
+  for +v: Word(m)
+  {C.amt(w) == Word.to_nat(5n, C.wlo(5n, 27n, w)) : Nat} &
+    {C.wlo(0n, m, v) == WNil{} : Word(0n)} &
+    {C.wlo(1n+n, m, WCon{h, t}) == WCon{h, C.wlo(n, m, t)} : Word(1n+n)}
+
+# The MAC example in core.bend: procedure 0 is the dot product x6 += x0 *
+# x3; x6 += x1 * x4; x6 += x2 * x5, and `call 0; x7 ^= x6; uncall 0`
+# computes it into x7 and uncomputes the accumulator x6.
+law example_mac_def:
+  for +x: Nat
+  for +y: Nat
+  for +z: Nat
+  {C.mac(x, y, z) == C.SUpd{C.OAdd{}, x, C.EMul{C.EVar{y}, C.EVar{z}}} : C.Stmt} &
+    {C.dprocs() == C.PCon{C.SSeq{C.mac(6n, 0n, 3n), C.SSeq{C.mac(6n, 1n, 4n), C.mac(6n, 2n, 5n)}}, C.PNil{}} : C.Procs} &
+    {C.dprog() == C.SSeq{C.SCall{0n}, C.SSeq{C.SUpd{C.OXor{}, 7n, C.EVar{6n}}, C.SUncall{0n}}} : C.Stmt} &
+    {C.dstart() == C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(2), C.StCon{C.lit(3), C.StCon{C.lit(4), C.StCon{C.lit(5), C.StCon{C.lit(6), C.StCon{C.lit(0), C.StCon{C.lit(0), C.StNil{}}}}}}}}}} : C.Outcome}
+
+law example_mac_wf:
+  {Bool.and(C.wf(8n, 1n, C.dprog()), C.wf_procs(8n, 1n, C.dprocs())) == True{} : Bool}
+
+law example_mac_runs:
+  {C.exec(C.dprocs(), 4n, C.dprog(), 0n, True{}, C.dstart()) == C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(2), C.StCon{C.lit(3), C.StCon{C.lit(4), C.StCon{C.lit(5), C.StCon{C.lit(6), C.StCon{C.lit(0), C.StCon{C.lit(32), C.StNil{}}}}}}}}}} : C.Outcome}
+
+law example_mac_back:
+  {C.exec(C.dprocs(), 4n, C.inv(C.dprog()), 0n, True{}, C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(2), C.StCon{C.lit(3), C.StCon{C.lit(4), C.StCon{C.lit(5), C.StCon{C.lit(6), C.StCon{C.lit(0), C.StCon{C.lit(32), C.StNil{}}}}}}}}}}) == C.dstart() : C.Outcome}
+
+# The rotation example: the ChaCha20 quarter round on [x0, x1, x2, x3],
+# checked on the test vector of RFC 8439 section 2.1.1 (0x11111111 =
+# 286331153, 0x01020304 = 16909060, 0x9b8d6f43 = 2609737539, 0x01234567 =
+# 19088743; 0xea2a92f4 = 3928658676, 0xcb1cf8ce = 3407673550, 0x4581472e =
+# 1166100270, 0x5881c4bb = 1484899515).
+law example_qr_def:
+  for +a: Nat
+  for +b: Nat
+  for +d: Nat
+  for +r: U32
+  {C.qstep(a, b, d, r) == C.SSeq{C.SUpd{C.OAdd{}, a, C.EVar{b}}, C.SSeq{C.SUpd{C.OXor{}, d, C.EVar{a}}, C.SUpd{C.ORotl{}, d, C.ELit{C.lit(r)}}}} : C.Stmt} &
+    {C.qround() == C.SSeq{C.qstep(0n, 1n, 3n, 16), C.SSeq{C.qstep(2n, 3n, 1n, 12), C.SSeq{C.qstep(0n, 1n, 3n, 8), C.qstep(2n, 3n, 1n, 7)}}} : C.Stmt} &
+    {C.qstart() == C.ROk{C.StCon{C.lit(286331153), C.StCon{C.lit(16909060), C.StCon{C.lit(2609737539), C.StCon{C.lit(19088743), C.StNil{}}}}}} : C.Outcome}
+
+law example_qr_wf:
+  {C.wf(4n, 0n, C.qround()) == True{} : Bool}
+
+law example_qr_runs:
+  {C.exec(C.PNil{}, 4n, C.qround(), 0n, True{}, C.qstart()) == C.ROk{C.StCon{C.lit(3928658676), C.StCon{C.lit(3407673550), C.StCon{C.lit(1166100270), C.StCon{C.lit(1484899515), C.StNil{}}}}}} : C.Outcome}
+
+law example_qr_back:
+  {C.exec(C.PNil{}, 4n, C.inv(C.qround()), 0n, True{}, C.ROk{C.StCon{C.lit(3928658676), C.StCon{C.lit(3407673550), C.StCon{C.lit(1166100270), C.StCon{C.lit(1484899515), C.StNil{}}}}}}) == C.qstart() : C.Outcome}
+
+# The shift example: x1 ^= x0 << 7; x1 ^= x0 >> 25 and x2 ^= x0; x2 rotl= 7
+# both give rotl(x0, 7): on [0x80000001, 0, 0] the result is [0x80000001,
+# 0xc0, 0xc0].
+law example_shift_def:
+  {C.sprog() == C.SSeq{C.SUpd{C.OXor{}, 1n, C.EShl{C.EVar{0n}, 7n}}, C.SSeq{C.SUpd{C.OXor{}, 1n, C.EShr{C.EVar{0n}, 25n}}, C.SSeq{C.SUpd{C.OXor{}, 2n, C.EVar{0n}}, C.SUpd{C.ORotl{}, 2n, C.ELit{C.lit(7)}}}}} : C.Stmt} &
+    {C.sstart() == C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(0), C.StCon{C.lit(0), C.StNil{}}}}} : C.Outcome}
+
+law example_shift_wf:
+  {C.wf(3n, 0n, C.sprog()) == True{} : Bool}
+
+law example_shift_runs:
+  {C.exec(C.PNil{}, 4n, C.sprog(), 0n, True{}, C.sstart()) == C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(192), C.StCon{C.lit(192), C.StNil{}}}}} : C.Outcome}
+
+law example_shift_back:
+  {C.exec(C.PNil{}, 4n, C.inv(C.sprog()), 0n, True{}, C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(192), C.StCon{C.lit(192), C.StNil{}}}}}) == C.sstart() : C.Outcome}
```

## Part B: data memory, park annotations, burn

To adopt part B, in one PR: apply the `core.bend` change (below), paste the part B text into `LAWS.bend`, copy `PROOF.bend` from `/data/Dev/recant/93-v0d-proposal/B`, and update the README tables.

**Semantics (`core.bend`):**

- **Store.** Two new constructors. `StPark{z, head, tail}` is a parked variable (`z = False`: parked at the peak, PISA-T flag 1; `z = True`: NullZero, flag 2); it keeps its word. `StMem{m}` ends the variables and holds the data memory (`Mem`). `StNil` is a store with an empty data memory. `len`, `get` and `upd` treat a parked cell as a variable; `pf(s)` gives the park flags.
- **Stops.** New: `SHorizon` (THorizon), `SMem` (TMem), `SParked` (TPark), `SNull` (TNull). `nocheck` counts them as "not a failed check", because wf cannot rule them out.
- **Parked access** (R-PARK). Every statement that reads or writes a parked variable stops with `SParked`: an update (`rlive(s, x, e)`), an `if` condition or exit assertion, a loop entry assertion or exit condition (`flive(pf(s), e)`), `EXCH`, `MXOR` and `burn`. The read and park checks run after the existence check, so `SCheck` keeps its priority.
- **`x <=> m[e]`** (`SExch{x, e}`, R-EXCH). The update check of `x` and `e` (else `SCheck`). Then `x` and the variables of `e` must not be parked (else `SParked`). Then the address `e` (a 32-bit word) must be inside the data memory (else `SMem`). Then `x` and `m[e]` exchange their words. Inverse: itself. wf: as an update. PISA-T: `EXCH x, [ra]`, with `ra` holding `e`.
- **`x ^= m[e]`** (`SMxor{x, e}`, R-MXOR). The same checks, then `x ^= m[e]`. Inverse: itself. PISA-T: `MXOR`.
- **Addresses** (R-MEM). An access walks the memory and steps the address word down by 1 (`dec`); no `Nat` is built for an address, so the bounds check is a word walk and costs at most the memory size.
- **`park x`, `parkz x`** (`SPark{z, x}`). `x` must exist (`SCheck`) and be unparked (`SParked`), and be 0 for `parkz` (`SNull`). Then `x` is parked with mode `z`. **`wake x`, `wakez x`** (`SWake{z, x}`): `x` must be parked in the same mode (a live `x` or a cross-mode wake stops with `SParked`), and be 0 for `wakez` (`SNull`). Then `x` is live. Each is the inverse of the other. wf: `x < n`. PISA-T: `PARK`, `PARKZ`, `WAKE`, `WAKEZ`.
- **`burn x`** (`SBurn{x}`, R-BURN). `x` must exist (`SCheck`) and be unparked (`SParked`). Then `x := 0`. Its inverse `SUnburn{x}` (R-HORIZON) stops with `SHorizon`. `inv(inv(c)) == c` and `wf_inv` hold for all statements. `hfree(c)` is false when `c` contains a burn or an unburn. PISA-T: `BURN`.
- **Region model.** The core data memory is [0, `msize`); the PISA-T stack lives above it, and PISA-T traps only past the physical end. So the core stops on any access at or past `msize`, and the compiler emits `SLTUX t, a, rm` (`rm` holds `msize`), a branch to a trap stub when `t` is 0, and `SLTUX t, a, rm` again, before each `EXCH`/`MXOR` whose address it cannot prove below `msize`.

**Changed laws** (exact text in the diff):

- `nocheck`: `SHorizon`, `SMem`, `SParked`, `SNull` give `True{}`. `out_of_fuel`: they give `False{}`. New law word `olive` (no variable of a running state is parked).
- `Straight`: `SExch`, `SMxor`, `SPark`, `SWake`, `SUnburn` give `Empty`, because they can stop at run time; `SBurn` gives `Unit`.
- `reversible` (L1): new premises `for +hc: {C.hfree(c) == True{} : Bool}` and `for +hp: {C.hfree_procs(ps) == True{} : Bool}`.
- `progress`: new premise `for +lv: {olive(st) == True{} : Bool}`.
- `upd_step`: new premise `for +hl: {C.rlive(s, x, e) == True{} : Bool}`.
- `if_step_true`, `if_step_false`, `if_assert_fail_true`, `if_assert_fail_false`: new premises `lc` (`c` reads no parked variable on `s`) and `ld` (`d` on `s1`). `if_stop_true`, `if_stop_false`, `if_exit_check_true`, `if_exit_check_false`: new premise `lc`.
- `loop_assert_entry`, `loop_body_stop`, `loop_check_exit`: new premise `la` (`a` on `s`). `loop_done`, `loop_out`, `loop_again`: `la` and `ly` (`c` on `y`).
- `get_def`, `len_def`, `upd_def` (the `StPark` and `StMem` cases), `wf_def`, `inv_def` (the six new statements).

**New laws:** step laws `upd_parked`, `if_parked`, `if_exit_parked_true`, `if_exit_parked_false`, `loop_parked_entry`, `loop_parked_exit`, `exch_step`, `exch_trap`, `exch_parked`, `exch_bounds`, `mxor_step`, `mxor_trap`, `mxor_parked`, `mxor_bounds`, `park_step`, `park_parked`, `park_null`, `park_missing`, `wake_step`, `wake_flag`, `wake_null`, `wake_missing`, `burn_step`, `burn_parked`, `burn_missing`, `burn_back`, `burn_back_missing`. Store laws `exch_effect`, `exch_frame` (variables other than `x` and the park flags are kept; a memory frame law needs word inequality and is left out). Definition laws `mem_def`, `mstore_def`, `vset_def`, `exch_def`, `flags_def`, `park_def`, `hfree_def`. Examples `example_mem_*` (reverse an array in the data memory with an EXCH loop, and back), `example_park_*` (park and wake round trip; a cross-mode wake, a `parkz` of a nonzero word and a read of a parked variable each stop), `example_burn_*` (forward result; the inverse stops at the horizon).

**Unchanged and proven for the new statements:** `no_check_stop`, `fuel_mono`, `budget_mono`, `stop_kept`, `fuel_out`, `length_kept`, `inv_inv`, `wf_inv`, `upd_effect`, `upd_frame`, `upd_trap`, `if_check`, `loop_check_entry`, and every other step and definition law.

```diff
--- spec/core/LAWS.bend
+++ spec/core/LAWS.bend
@@ -37,7 +37,9 @@
       Empty
 
 # Did an outcome avoid failing a run-time check? It is running with n
-# variables, or it stopped on an exit assertion or on fuel.
+# variables, or it stopped for a reason that wf cannot rule out: an exit
+# assertion, fuel, a horizon, a memory address, a parked variable or a
+# nonzero NullZero word.
 def nocheck(n: Nat, r: C.Outcome) -> Bool:
   match r:
     case C.ROk{s}:
@@ -50,6 +52,14 @@
           True{}
         case C.SFuel{}:
           True{}
+        case C.SHorizon{}:
+          True{}
+        case C.SMem{}:
+          True{}
+        case C.SParked{}:
+          True{}
+        case C.SNull{}:
+          True{}
 
 # Did the run stop for lack of fuel?
 def out_of_fuel(r: C.Outcome) -> Bool:
@@ -64,9 +74,28 @@
           False{}
         case C.SFuel{}:
           True{}
+        case C.SHorizon{}:
+          False{}
+        case C.SMem{}:
+          False{}
+        case C.SParked{}:
+          False{}
+        case C.SNull{}:
+          False{}
+
+# Is no variable of a running state parked? (A stopped state counts as yes.)
+def olive(r: C.Outcome) -> Bool:
+  match r:
+    case C.ROk{s}:
+      C.fnone(C.pf(s))
+    case C.RStop{w}:
+      True{}
 
 # Straight-line code: no conditionals, calls or loops, so no assertion can
-# fail and no fuel is used up.
+# fail and no fuel is used up. The memory and park statements can stop on
+# their run-time conditions (an address past the end, a wrong park flag)
+# and the inverse of a burn always stops, so they are not straight-line; a
+# burn is.
 def Straight(c: C.Stmt) -> Type:
   match c:
     case C.SSkip{}:
@@ -83,22 +112,37 @@
       Empty
     case C.SLoop{a, b, r, c}:
       Empty
+    case C.SExch{x, e}:
+      Empty
+    case C.SMxor{x, e}:
+      Empty
+    case C.SPark{z, x}:
+      Empty
+    case C.SWake{z, x}:
+      Empty
+    case C.SBurn{x}:
+      Unit
+    case C.SUnburn{x}:
+      Empty
 
 # Main laws
 # ---------
 
-# L1 Reversibility: for EVERY statement c, loops included (no well-formedness
-# premise: the run-time checks of core.bend make every statement
-# reversible), every procedure table, every fuel, every iteration budget and
-# every state, running c and then its
-# inverse gives back the starting state if c finished, and the same stop if
-# c stopped.
+# L1 Reversibility: for EVERY horizon-free statement c, loops included (no
+# well-formedness premise: the run-time checks of core.bend make every
+# statement reversible), every horizon-free procedure table, every fuel,
+# every iteration budget and every state, running c and then its inverse
+# gives back the starting state if c finished, and the same stop if c
+# stopped. A burn is a horizon: it erases, and its inverse stops
+# (burn_back).
 law reversible:
   for +ps: C.Procs
   for +k: Nat
   for +c: C.Stmt
   for +it: Nat
   for +st: C.Outcome
+  for +hc: {C.hfree(c) == True{} : Bool}
+  for +hp: {C.hfree_procs(ps) == True{} : Bool}
   {C.exec(ps, k, C.inv(c), it, True{}, C.exec(ps, k, c, it, True{}, st)) == restored(C.exec(ps, k, c, it, True{}, st), st) : C.Outcome}
 
 # L3 No check stop: a well-formed statement on a well-formed procedure table,
@@ -119,7 +163,8 @@
   {nocheck(n, C.exec(ps, k, c, it, first, st)) == True{} : Bool}
 
 # L3 Progress: well-formed straight-line code, run with fuel on a store of n
-# variables, never stops, and the store keeps its n variables.
+# variables none of which is parked, never stops, and the store keeps its n
+# variables.
 law progress:
   for +n: Nat
   for +np: Nat
@@ -131,6 +176,7 @@
   for +w: {C.wf(n, np, c) == True{} : Bool}
   for  sl: Straight(c)
   for  ok: LenOk(n, st)
+  for +lv: {olive(st) == True{} : Bool}
   LenOk(n, C.exec(ps, 1n+j, c, it, True{}, st))
 
 # More fuel never changes a run that did not run out of fuel: fuel bounds the
@@ -190,7 +236,8 @@
   for +st: C.Outcome
   {C.exec(ps, 1n+j, C.SSkip{}, it, True{}, st) == st : C.Outcome}
 
-# [R-UPD] an update whose run-time check passes updates the variable
+# [R-UPD] an update whose run-time check passes, and whose variable and
+# reads are not parked, updates the variable
 law upd_step:
   for +ps: C.Procs
   for +j: Nat
@@ -200,6 +247,7 @@
   for +e: C.Exp
   for +s: C.Store
   for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == True{} : Bool}
   {C.exec(ps, 1n+j, C.SUpd{op, x, e}, it, True{}, C.ROk{s}) == C.ROk{C.upd(op, s, x, C.eval(e, s))} : C.Outcome}
 
 # [R-CHK] an update whose run-time check fails stops with SCheck
@@ -252,9 +300,11 @@
   for +s: C.Store
   for +s1: C.Store
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
   for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
   for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
+  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
   for +hd: {C.truth(C.eval(d, s1)) == True{} : Bool}
   {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
 
@@ -270,9 +320,11 @@
   for +s: C.Store
   for +s1: C.Store
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
   for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
   for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
+  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
   for +hd: {C.truth(C.eval(d, s1)) == False{} : Bool}
   {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
 
@@ -288,9 +340,11 @@
   for +s: C.Store
   for +s1: C.Store
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
   for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
   for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
+  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
   for +hd: {C.truth(C.eval(d, s1)) == False{} : Bool}
   {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SAssert{}} : C.Outcome}
 
@@ -306,6 +360,7 @@
   for +s: C.Store
   for +w: C.Stop
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
   for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
   {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
@@ -322,9 +377,11 @@
   for +s: C.Store
   for +s1: C.Store
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
   for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
   for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
+  for +ld: {C.flive(C.pf(s1), d) == True{} : Bool}
   for +hd: {C.truth(C.eval(d, s1)) == True{} : Bool}
   {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SAssert{}} : C.Outcome}
 
@@ -340,6 +397,7 @@
   for +s: C.Store
   for +w: C.Stop
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
   for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
   {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
@@ -370,6 +428,7 @@
   for +s: C.Store
   for +s1: C.Store
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
   for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
   for +vd: {C.vars_in(C.len(s1), d) == False{} : Bool}
@@ -386,6 +445,7 @@
   for +s: C.Store
   for +s1: C.Store
   for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
   for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
   for +vd: {C.vars_in(C.len(s1), d) == False{} : Bool}
@@ -461,6 +521,7 @@
   for +first: Bool
   for +s: C.Store
   for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
   for +ha: {C.truth(C.eval(a, s)) == Bool.not(first) : Bool}
   {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SAssert{}} : C.Outcome}
 
@@ -476,6 +537,7 @@
   for +first: Bool
   for +s: C.Store
   for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
   for +ha: {C.truth(C.eval(a, s)) == first : Bool}
   for +w: C.Stop
   for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.RStop{w} : C.Outcome}
@@ -494,6 +556,7 @@
   for +s: C.Store
   for +y: C.Store
   for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
   for +ha: {C.truth(C.eval(a, s)) == first : Bool}
   for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
   for +vc: {C.vars_in(C.len(y), c) == False{} : Bool}
@@ -512,9 +575,11 @@
   for +s: C.Store
   for +y: C.Store
   for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
   for +ha: {C.truth(C.eval(a, s)) == first : Bool}
   for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
   for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
+  for +ly: {C.flive(C.pf(y), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, y)) == True{} : Bool}
   {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.ROk{y} : C.Outcome}
 
@@ -530,9 +595,11 @@
   for +s: C.Store
   for +y: C.Store
   for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
   for +ha: {C.truth(C.eval(a, s)) == first : Bool}
   for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
   for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
+  for +ly: {C.flive(C.pf(y), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, y)) == False{} : Bool}
   {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, 0n, first, C.ROk{s}) == C.RStop{C.SFuel{}} : C.Outcome}
 
@@ -549,9 +616,11 @@
   for +i: Nat
   for +y: C.Store
   for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
   for +ha: {C.truth(C.eval(a, s)) == first : Bool}
   for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
   for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
+  for +ly: {C.flive(C.pf(y), c) == True{} : Bool}
   for +hc: {C.truth(C.eval(c, y)) == False{} : Bool}
   {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, 1n+i, first, C.ROk{s}) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
 
@@ -649,16 +718,25 @@
   for +t: C.Store
   for +p: Nat
   for +x: Nat
+  for +z: Bool
+  for +m: C.Mem
   {C.get(C.StNil{}, x) == Word.zero(32n) : Word(32n)} &
     {C.get(C.StCon{h, t}, 0n) == h : Word(32n)} &
-    {C.get(C.StCon{h, t}, 1n+p) == C.get(t, p) : Word(32n)}
+    {C.get(C.StCon{h, t}, 1n+p) == C.get(t, p) : Word(32n)} &
+    {C.get(C.StPark{z, h, t}, 0n) == h : Word(32n)} &
+    {C.get(C.StPark{z, h, t}, 1n+p) == C.get(t, p) : Word(32n)} &
+    {C.get(C.StMem{m}, x) == Word.zero(32n) : Word(32n)}
 
 # The number of variables.
 law len_def:
   for +h: Word(32n)
   for +t: C.Store
+  for +z: Bool
+  for +m: C.Mem
   {C.len(C.StNil{}) == 0n : Nat} &
-    {C.len(C.StCon{h, t}) == 1n+C.len(t) : Nat}
+    {C.len(C.StCon{h, t}) == 1n+C.len(t) : Nat} &
+    {C.len(C.StPark{z, h, t}) == 1n+C.len(t) : Nat} &
+    {C.len(C.StMem{m}) == 0n : Nat}
 
 # [R-UPD] The update operators.
 law apply_def:
@@ -686,9 +764,14 @@
   for +p: Nat
   for +x: Nat
   for +k: Word(32n)
+  for +z: Bool
+  for +m: C.Mem
   {C.upd(op, C.StNil{}, x, k) == C.StNil{} : C.Store} &
     {C.upd(op, C.StCon{h, t}, 0n, k) == C.StCon{C.apply(op, h, k), t} : C.Store} &
-    {C.upd(op, C.StCon{h, t}, 1n+p, k) == C.StCon{h, C.upd(op, t, p, k)} : C.Store}
+    {C.upd(op, C.StCon{h, t}, 1n+p, k) == C.StCon{h, C.upd(op, t, p, k)} : C.Store} &
+    {C.upd(op, C.StPark{z, h, t}, 0n, k) == C.StPark{z, C.apply(op, h, k), t} : C.Store} &
+    {C.upd(op, C.StPark{z, h, t}, 1n+p, k) == C.StPark{z, h, C.upd(op, t, p, k)} : C.Store} &
+    {C.upd(op, C.StMem{m}, x, k) == C.StMem{m} : C.Store}
 
 # [R-EXP] Expression values.
 law eval_def:
@@ -792,13 +875,20 @@
   for +d: C.Exp
   for +a: C.Stmt
   for +b: C.Stmt
+  for +z: Bool
   {C.wf(n, np, C.SSkip{}) == True{} : Bool} &
     {C.wf(n, np, C.SUpd{op, x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
     {C.wf(n, np, C.SSeq{a, b}) == Bool.and(C.wf(n, np, a), C.wf(n, np, b)) : Bool} &
     {C.wf(n, np, C.SIf{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool} &
     {C.wf(n, np, C.SCall{p}) == C.lt(p, np) : Bool} &
     {C.wf(n, np, C.SUncall{p}) == C.lt(p, np) : Bool} &
-    {C.wf(n, np, C.SLoop{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool}
+    {C.wf(n, np, C.SLoop{c, a, b, d}) == Bool.and(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, a), C.wf(n, np, b))) : Bool} &
+    {C.wf(n, np, C.SExch{x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
+    {C.wf(n, np, C.SMxor{x, e}) == Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) : Bool} &
+    {C.wf(n, np, C.SPark{z, x}) == C.lt(x, n) : Bool} &
+    {C.wf(n, np, C.SWake{z, x}) == C.lt(x, n) : Bool} &
+    {C.wf(n, np, C.SBurn{x}) == C.lt(x, n) : Bool} &
+    {C.wf(n, np, C.SUnburn{x}) == C.lt(x, n) : Bool}
 
 # [R-WF] Every procedure body is wf.
 law wf_procs_def:
@@ -820,13 +910,20 @@
   for +d: C.Exp
   for +a: C.Stmt
   for +b: C.Stmt
+  for +z: Bool
   {C.inv(C.SSkip{}) == C.SSkip{} : C.Stmt} &
     {C.inv(C.SUpd{op, x, e}) == C.SUpd{C.op_inv(op), x, e} : C.Stmt} &
     {C.inv(C.SSeq{a, b}) == C.SSeq{C.inv(b), C.inv(a)} : C.Stmt} &
     {C.inv(C.SIf{c, a, b, d}) == C.SIf{d, C.inv(a), C.inv(b), c} : C.Stmt} &
     {C.inv(C.SCall{p}) == C.SUncall{p} : C.Stmt} &
     {C.inv(C.SUncall{p}) == C.SCall{p} : C.Stmt} &
-    {C.inv(C.SLoop{c, a, b, d}) == C.SLoop{d, C.inv(a), C.inv(b), c} : C.Stmt}
+    {C.inv(C.SLoop{c, a, b, d}) == C.SLoop{d, C.inv(a), C.inv(b), c} : C.Stmt} &
+    {C.inv(C.SExch{x, e}) == C.SExch{x, e} : C.Stmt} &
+    {C.inv(C.SMxor{x, e}) == C.SMxor{x, e} : C.Stmt} &
+    {C.inv(C.SPark{z, x}) == C.SWake{z, x} : C.Stmt} &
+    {C.inv(C.SWake{z, x}) == C.SPark{z, x} : C.Stmt} &
+    {C.inv(C.SBurn{x}) == C.SUnburn{x} : C.Stmt} &
+    {C.inv(C.SUnburn{x}) == C.SBurn{x} : C.Stmt}
 
 # Store laws
 # ----------
@@ -989,3 +1086,610 @@
 
 law example_shift_back:
   {C.exec(C.PNil{}, 4n, C.inv(C.sprog()), 0n, True{}, C.ROk{C.StCon{C.lit(2147483649), C.StCon{C.lit(192), C.StCon{C.lit(192), C.StNil{}}}}}) == C.sstart() : C.Outcome}
+
+
+# v0d (#93): the data memory, park annotations and burn
+# -----------------------------------------------------
+
+# [R-PARK] A statement that names a parked variable stops with SParked, as
+# a PISA-T instruction that names a parked register traps with TPark: an
+# update ...
+law upd_parked:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +op: C.Op
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SUpd{op, x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+# ... an if whose entry condition reads a parked variable ...
+law if_parked:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +c: C.Exp
+  for +t: C.Stmt
+  for +f: C.Stmt
+  for +d: C.Exp
+  for +s: C.Store
+  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+# ... or whose exit assertion does, after either branch ...
+law if_exit_parked_true:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +c: C.Exp
+  for +t: C.Stmt
+  for +f: C.Stmt
+  for +d: C.Exp
+  for +s: C.Store
+  for +s1: C.Store
+  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
+  for +hc: {C.truth(C.eval(c, s)) == True{} : Bool}
+  for +ht: {C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
+  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
+  for +ld: {C.flive(C.pf(s1), d) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+law if_exit_parked_false:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +c: C.Exp
+  for +t: C.Stmt
+  for +f: C.Stmt
+  for +d: C.Exp
+  for +s: C.Store
+  for +s1: C.Store
+  for +vc: {C.vars_in(C.len(s), c) == True{} : Bool}
+  for +lc: {C.flive(C.pf(s), c) == True{} : Bool}
+  for +hc: {C.truth(C.eval(c, s)) == False{} : Bool}
+  for +hf: {C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}) == C.ROk{s1} : C.Outcome}
+  for +vd: {C.vars_in(C.len(s1), d) == True{} : Bool}
+  for +ld: {C.flive(C.pf(s1), d) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SIf{c, t, f, d}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+# ... a loop whose entry assertion reads a parked variable ...
+law loop_parked_entry:
+  for +ps: C.Procs
+  for +j: Nat
+  for +a: C.Exp
+  for +b: C.Stmt
+  for +r: C.Stmt
+  for +c: C.Exp
+  for +it: Nat
+  for +first: Bool
+  for +s: C.Store
+  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+# ... or whose exit condition does.
+law loop_parked_exit:
+  for +ps: C.Procs
+  for +j: Nat
+  for +a: C.Exp
+  for +b: C.Stmt
+  for +r: C.Stmt
+  for +c: C.Exp
+  for +it: Nat
+  for +first: Bool
+  for +s: C.Store
+  for +y: C.Store
+  for +va: {C.vars_in(C.len(s), a) == True{} : Bool}
+  for +la: {C.flive(C.pf(s), a) == True{} : Bool}
+  for +ha: {C.truth(C.eval(a, s)) == first : Bool}
+  for +hb: {C.exec(ps, j, b, j, True{}, C.ROk{s}) == C.ROk{y} : C.Outcome}
+  for +vc: {C.vars_in(C.len(y), c) == True{} : Bool}
+  for +ly: {C.flive(C.pf(y), c) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, first, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+# [R-EXCH] x <=> m[e] whose checks pass (x does not occur in e, x exists, e
+# reads existing variables; x and e's variables are not parked; the address
+# is inside the data memory) exchanges x and the memory word ...
+law exch_step:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == True{} : Bool}
+  for +hb: {C.inmem(s, C.eval(e, s)) == True{} : Bool}
+  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.ROk{C.xch(s, x, C.eval(e, s))} : C.Outcome}
+
+# ... [R-CHK] one whose update check fails stops with SCheck ...
+law exch_trap:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}
+
+# ... one that names a parked variable stops with SParked ...
+law exch_parked:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+# ... and one whose address is past the end of the data memory stops with
+# SMem (PISA-T TMem).
+law exch_bounds:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == True{} : Bool}
+  for +hb: {C.inmem(s, C.eval(e, s)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SMem{}} : C.Outcome}
+
+# [R-MXOR] x ^= m[e], with the same checks.
+law mxor_step:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == True{} : Bool}
+  for +hb: {C.inmem(s, C.eval(e, s)) == True{} : Bool}
+  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))} : C.Outcome}
+
+law mxor_trap:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}
+
+law mxor_parked:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+law mxor_bounds:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  for +h: {C.upd_ok(x, e, s) == True{} : Bool}
+  for +hl: {C.rlive(s, x, e) == True{} : Bool}
+  for +hb: {C.inmem(s, C.eval(e, s)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.ROk{s}) == C.RStop{C.SMem{}} : C.Outcome}
+
+# [R-PARK] park x (z: parkz x) on an existing, unparked x (zero for parkz)
+# parks it; an x already parked stops with SParked (TPark), a nonzero x
+# for parkz with SNull (TNull), a missing x with SCheck.
+law park_step:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}
+  for +hz: {C.zok(z, C.get(s, x)) == True{} : Bool}
+  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.ROk{C.park(z, s, x)} : C.Outcome}
+
+law park_parked:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+law park_null:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}
+  for +hz: {C.zok(z, C.get(s, x)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SNull{}} : C.Outcome}
+
+law park_missing:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}
+
+# [R-PARK] wake x (z: wakez x) on an x parked in the same mode (zero for
+# wakez) wakes it; a live x or a cross-mode wake stops with SParked, a
+# nonzero x for wakez with SNull, a missing x with SCheck.
+law wake_step:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hw: {C.wflag(z, s, x) == True{} : Bool}
+  for +hz: {C.zok(z, C.get(s, x)) == True{} : Bool}
+  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.ROk{C.wake(z, s, x)} : C.Outcome}
+
+law wake_flag:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hw: {C.wflag(z, s, x) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+law wake_null:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hw: {C.wflag(z, s, x) == True{} : Bool}
+  for +hz: {C.zok(z, C.get(s, x)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SNull{}} : C.Outcome}
+
+law wake_missing:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +z: Bool
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}
+
+# [R-BURN] burn x sets an existing, unparked x to 0; a parked x stops with
+# SParked, a missing x with SCheck.
+law burn_step:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}
+  {C.exec(ps, 1n+j, C.SBurn{x}, it, True{}, C.ROk{s}) == C.ROk{C.vset(s, x, Word.zero(32n))} : C.Outcome}
+
+law burn_parked:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +hl: {Bool.not(C.fparked(C.pf(s), x)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SBurn{x}, it, True{}, C.ROk{s}) == C.RStop{C.SParked{}} : C.Outcome}
+
+law burn_missing:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.SBurn{x}, it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}
+
+# [R-HORIZON] the inverse of a burn stops at the horizon ...
+law burn_back:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  {C.exec(ps, 1n+j, C.inv(C.SBurn{x}), it, True{}, C.ROk{s}) == C.RStop{C.SHorizon{}} : C.Outcome}
+
+# ... and with a missing x it stops with SCheck.
+law burn_back_missing:
+  for +ps: C.Procs
+  for +j: Nat
+  for +it: Nat
+  for +x: Nat
+  for +s: C.Store
+  for +hx: {C.lt(x, C.len(s)) == False{} : Bool}
+  {C.exec(ps, 1n+j, C.inv(C.SBurn{x}), it, True{}, C.ROk{s}) == C.RStop{C.SCheck{}} : C.Outcome}
+
+# [R-EXCH] An exchange of an existing x with a memory word inside the data
+# memory swaps the two words ...
+law exch_effect:
+  for  s: C.Store
+  for  x: Nat
+  for  a: Word(32n)
+  for +hx: {C.lt(x, C.len(s)) == True{} : Bool}
+  for +ha: {C.inmem(s, a) == True{} : Bool}
+  {C.get(C.xch(s, x, a), x) == C.mget(s, a) : Word(32n)} &
+    {C.mget(C.xch(s, x, a), a) == C.get(s, x) : Word(32n)}
+
+# ... leaves every other variable unchanged, and keeps the park flags.
+law exch_frame:
+  for  s: C.Store
+  for  x: Nat
+  for  a: Word(32n)
+  for  y: Nat
+  for +ny: {C.same(x, y) == False{} : Bool}
+  {C.get(C.xch(s, x, a), y) == C.get(s, y) : Word(32n)} &
+    {C.pf(C.xch(s, x, a)) == C.pf(s) : C.Flags}
+
+# [R-MEM] The data memory, addressed by a word: an access walks the memory
+# and steps the address down by 1 (dec) until it is 0 (nz is truth of the
+# address); past the end a read gives 0, a write changes nothing and the
+# bounds check fails.
+law mem_def:
+  for +h: Word(32n)
+  for +t: C.Mem
+  for +w: Word(32n)
+  for +v: Word(32n)
+  for +nz: Bool
+  {C.dec(w) == Word.sub(32n, w, C.lit(1)) : Word(32n)} &
+    {C.mfits(C.MNil{}, w, nz) == False{} : Bool} &
+    {C.mfits(C.MCon{h, t}, w, False{}) == True{} : Bool} &
+    {C.mfits(C.MCon{h, t}, w, True{}) == C.mfits(t, C.dec(w), C.truth(C.dec(w))) : Bool} &
+    {C.mread(C.MNil{}, w, nz) == Word.zero(32n) : Word(32n)} &
+    {C.mread(C.MCon{h, t}, w, False{}) == h : Word(32n)} &
+    {C.mread(C.MCon{h, t}, w, True{}) == C.mread(t, C.dec(w), C.truth(C.dec(w))) : Word(32n)} &
+    {C.mwrite(C.MNil{}, w, nz, v) == C.MNil{} : C.Mem} &
+    {C.mwrite(C.MCon{h, t}, w, False{}, v) == C.MCon{v, t} : C.Mem} &
+    {C.mwrite(C.MCon{h, t}, w, True{}, v) == C.MCon{h, C.mwrite(t, C.dec(w), C.truth(C.dec(w)), v)} : C.Mem}
+
+# [R-MEM] A store's data memory follows its variables.
+law mstore_def:
+  for +z: Bool
+  for +h: Word(32n)
+  for +t: C.Store
+  for +m: C.Mem
+  for +w: Word(32n)
+  for +v: Word(32n)
+  {C.inmem(C.StNil{}, w) == False{} : Bool} &
+    {C.inmem(C.StCon{h, t}, w) == C.inmem(t, w) : Bool} &
+    {C.inmem(C.StPark{z, h, t}, w) == C.inmem(t, w) : Bool} &
+    {C.inmem(C.StMem{m}, w) == C.mfits(m, w, C.truth(w)) : Bool} &
+    {C.mget(C.StNil{}, w) == Word.zero(32n) : Word(32n)} &
+    {C.mget(C.StCon{h, t}, w) == C.mget(t, w) : Word(32n)} &
+    {C.mget(C.StPark{z, h, t}, w) == C.mget(t, w) : Word(32n)} &
+    {C.mget(C.StMem{m}, w) == C.mread(m, w, C.truth(w)) : Word(32n)} &
+    {C.mset(C.StNil{}, w, v) == C.StNil{} : C.Store} &
+    {C.mset(C.StCon{h, t}, w, v) == C.StCon{h, C.mset(t, w, v)} : C.Store} &
+    {C.mset(C.StPark{z, h, t}, w, v) == C.StPark{z, h, C.mset(t, w, v)} : C.Store} &
+    {C.mset(C.StMem{m}, w, v) == C.StMem{C.mwrite(m, w, C.truth(w), v)} : C.Store}
+
+# A write of variable x (no change if x is missing).
+law vset_def:
+  for +z: Bool
+  for +h: Word(32n)
+  for +t: C.Store
+  for +m: C.Mem
+  for +p: Nat
+  for +x: Nat
+  for +w: Word(32n)
+  {C.vset(C.StNil{}, x, w) == C.StNil{} : C.Store} &
+    {C.vset(C.StCon{h, t}, 0n, w) == C.StCon{w, t} : C.Store} &
+    {C.vset(C.StCon{h, t}, 1n+p, w) == C.StCon{h, C.vset(t, p, w)} : C.Store} &
+    {C.vset(C.StPark{z, h, t}, 0n, w) == C.StPark{z, w, t} : C.Store} &
+    {C.vset(C.StPark{z, h, t}, 1n+p, w) == C.StPark{z, h, C.vset(t, p, w)} : C.Store} &
+    {C.vset(C.StMem{m}, x, w) == C.StMem{m} : C.Store}
+
+# [R-EXCH] The exchange.
+law exch_def:
+  for +s: C.Store
+  for +x: Nat
+  for +a: Word(32n)
+  {C.xch(s, x, a) == C.mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x)) : C.Store}
+
+# [R-PARK] The park flags of a store, and what they allow: a parked
+# variable has flag True, a missing one counts as not parked.
+law flags_def:
+  for +z: Bool
+  for +h: Word(32n)
+  for +t: C.Store
+  for +m: C.Mem
+  for +p: Bool
+  for +f: C.Flags
+  for +q: Nat
+  for +y: Nat
+  for +x: Nat
+  for +v: Word(32n)
+  for +a: C.Exp
+  for +b: C.Exp
+  for +k: Nat
+  for +e: C.Exp
+  for +s: C.Store
+  {C.pf(C.StNil{}) == C.FNil{} : C.Flags} &
+    {C.pf(C.StCon{h, t}) == C.FCon{False{}, C.pf(t)} : C.Flags} &
+    {C.pf(C.StPark{z, h, t}) == C.FCon{True{}, C.pf(t)} : C.Flags} &
+    {C.pf(C.StMem{m}) == C.FNil{} : C.Flags} &
+    {C.fparked(C.FNil{}, y) == False{} : Bool} &
+    {C.fparked(C.FCon{p, f}, 0n) == p : Bool} &
+    {C.fparked(C.FCon{p, f}, 1n+q) == C.fparked(f, q) : Bool} &
+    {C.fnone(C.FNil{}) == True{} : Bool} &
+    {C.fnone(C.FCon{p, f}) == Bool.and(Bool.not(p), C.fnone(f)) : Bool} &
+    {C.rlive(s, x, e) == Bool.and(Bool.not(C.fparked(C.pf(s), x)), C.flive(C.pf(s), e)) : Bool} &
+    {C.flive(f, C.ELit{v}) == True{} : Bool} &
+    {C.flive(f, C.EVar{y}) == Bool.not(C.fparked(f, y)) : Bool} &
+    {C.flive(f, C.EAdd{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.ESub{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.EXor{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.EAnd{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.EOr{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.ENot{a}) == C.flive(f, a) : Bool} &
+    {C.flive(f, C.EEq{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.ELt{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.EMul{a, b}) == Bool.and(C.flive(f, a), C.flive(f, b)) : Bool} &
+    {C.flive(f, C.EShl{a, k}) == C.flive(f, a) : Bool} &
+    {C.flive(f, C.EShr{a, k}) == C.flive(f, a) : Bool}
+
+# [R-PARK] The park effects and the wake mode check: park makes a live
+# variable parked with mode z, wake makes a parked one live, and both keep
+# its word; wake needs the same mode.
+law park_def:
+  for +z: Bool
+  for +y: Bool
+  for +h: Word(32n)
+  for +t: C.Store
+  for +m: C.Mem
+  for +p: Nat
+  for +x: Nat
+  {C.beq(y, z) == Bool.not(Bool.xor(y, z)) : Bool} &
+    {C.zok(True{}, h) == Bool.not(C.truth(h)) : Bool} &
+    {C.zok(False{}, h) == True{} : Bool} &
+    {C.park(z, C.StNil{}, x) == C.StNil{} : C.Store} &
+    {C.park(z, C.StCon{h, t}, 0n) == C.StPark{z, h, t} : C.Store} &
+    {C.park(z, C.StCon{h, t}, 1n+p) == C.StCon{h, C.park(z, t, p)} : C.Store} &
+    {C.park(z, C.StPark{y, h, t}, 0n) == C.StPark{y, h, t} : C.Store} &
+    {C.park(z, C.StPark{y, h, t}, 1n+p) == C.StPark{y, h, C.park(z, t, p)} : C.Store} &
+    {C.park(z, C.StMem{m}, x) == C.StMem{m} : C.Store} &
+    {C.wflag(z, C.StNil{}, x) == False{} : Bool} &
+    {C.wflag(z, C.StCon{h, t}, 0n) == False{} : Bool} &
+    {C.wflag(z, C.StCon{h, t}, 1n+p) == C.wflag(z, t, p) : Bool} &
+    {C.wflag(z, C.StPark{y, h, t}, 0n) == C.beq(y, z) : Bool} &
+    {C.wflag(z, C.StPark{y, h, t}, 1n+p) == C.wflag(z, t, p) : Bool} &
+    {C.wflag(z, C.StMem{m}, x) == False{} : Bool} &
+    {C.wake(z, C.StNil{}, x) == C.StNil{} : C.Store} &
+    {C.wake(z, C.StCon{h, t}, 0n) == C.StCon{h, t} : C.Store} &
+    {C.wake(z, C.StCon{h, t}, 1n+p) == C.StCon{h, C.wake(z, t, p)} : C.Store} &
+    {C.wake(z, C.StPark{y, h, t}, 0n) == C.StCon{h, t} : C.Store} &
+    {C.wake(z, C.StPark{y, h, t}, 1n+p) == C.StPark{y, h, C.wake(z, t, p)} : C.Store} &
+    {C.wake(z, C.StMem{m}, x) == C.StMem{m} : C.Store}
+
+# [R-HORIZON] Horizon-free code: no burn and no inverse of a burn, also
+# inside branches and loop bodies; a horizon-free table has horizon-free
+# bodies. (A call is horizon-free; L1 asks for a horizon-free table.)
+law hfree_def:
+  for +op: C.Op
+  for +x: Nat
+  for +p: Nat
+  for +e: C.Exp
+  for +c: C.Exp
+  for +d: C.Exp
+  for +a: C.Stmt
+  for +b: C.Stmt
+  for +z: Bool
+  for +t: C.Procs
+  {C.hfree(C.SSkip{}) == True{} : Bool} &
+    {C.hfree(C.SUpd{op, x, e}) == True{} : Bool} &
+    {C.hfree(C.SSeq{a, b}) == Bool.and(C.hfree(a), C.hfree(b)) : Bool} &
+    {C.hfree(C.SIf{c, a, b, d}) == Bool.and(C.hfree(a), C.hfree(b)) : Bool} &
+    {C.hfree(C.SCall{p}) == True{} : Bool} &
+    {C.hfree(C.SUncall{p}) == True{} : Bool} &
+    {C.hfree(C.SLoop{c, a, b, d}) == Bool.and(C.hfree(a), C.hfree(b)) : Bool} &
+    {C.hfree(C.SExch{x, e}) == True{} : Bool} &
+    {C.hfree(C.SMxor{x, e}) == True{} : Bool} &
+    {C.hfree(C.SPark{z, x}) == True{} : Bool} &
+    {C.hfree(C.SWake{z, x}) == True{} : Bool} &
+    {C.hfree(C.SBurn{x}) == False{} : Bool} &
+    {C.hfree(C.SUnburn{x}) == False{} : Bool} &
+    {C.hfree_procs(C.PNil{}) == True{} : Bool} &
+    {C.hfree_procs(C.PCon{a, t}) == Bool.and(C.hfree(a), C.hfree_procs(t)) : Bool}
+
+# The memory example in core.bend: `from i == 0 do t <=> m[i]; t <=> m[j];
+# t <=> m[i]; i += 1; j -= 1 loop skip until i == h` reverses the array in
+# the data memory, and its inverse gives it back. (mswap(t, i, j) swaps
+# m[i] and m[j] only when i and j differ; here i < j in every iteration.)
+law example_mem_def:
+  for +t: Nat
+  for +i: Nat
+  for +j: Nat
+  {C.mswap(t, i, j) == C.SSeq{C.SExch{t, C.EVar{i}}, C.SSeq{C.SExch{t, C.EVar{j}}, C.SExch{t, C.EVar{i}}}} : C.Stmt} &
+    {C.aprog() == C.SLoop{C.EEq{C.EVar{0n}, C.ELit{C.lit(0)}}, C.SSeq{C.mswap(2n, 0n, 1n), C.SSeq{C.SUpd{C.OAdd{}, 0n, C.ELit{C.lit(1)}}, C.SUpd{C.OSub{}, 1n, C.ELit{C.lit(1)}}}}, C.SSkip{}, C.EEq{C.EVar{0n}, C.EVar{3n}}} : C.Stmt} &
+    {C.astart() == C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(3), C.StCon{C.lit(0), C.StCon{C.lit(2), C.StMem{C.MCon{C.lit(10), C.MCon{C.lit(20), C.MCon{C.lit(30), C.MCon{C.lit(40), C.MNil{}}}}}}}}}}} : C.Outcome}
+
+law example_mem_wf:
+  {Bool.and(C.wf(4n, 0n, C.aprog()), C.hfree(C.aprog())) == True{} : Bool}
+
+law example_mem_runs:
+  {C.exec(C.PNil{}, 4n, C.aprog(), 8n, True{}, C.astart()) == C.ROk{C.StCon{C.lit(2), C.StCon{C.lit(1), C.StCon{C.lit(0), C.StCon{C.lit(2), C.StMem{C.MCon{C.lit(40), C.MCon{C.lit(30), C.MCon{C.lit(20), C.MCon{C.lit(10), C.MNil{}}}}}}}}}}} : C.Outcome}
+
+law example_mem_back:
+  {C.exec(C.PNil{}, 4n, C.inv(C.aprog()), 8n, True{}, C.ROk{C.StCon{C.lit(2), C.StCon{C.lit(1), C.StCon{C.lit(0), C.StCon{C.lit(2), C.StMem{C.MCon{C.lit(40), C.MCon{C.lit(30), C.MCon{C.lit(20), C.MCon{C.lit(10), C.MNil{}}}}}}}}}}}) == C.astart() : C.Outcome}
+
+# The park example: `parkz x2; park x1; x0 += 5; wake x1; wakez x2` on [1,
+# 7, 0] gives [6, 7, 0] and back; the cross-mode wake `parkz x2; wake x2`
+# stops with SParked, `parkz x1` (x1 = 7) with SNull, and `park x1; x0 +=
+# x1`, which reads the parked x1, with SParked.
+law example_park_def:
+  {C.pprog() == C.SSeq{C.SPark{True{}, 2n}, C.SSeq{C.SPark{False{}, 1n}, C.SSeq{C.SUpd{C.OAdd{}, 0n, C.ELit{C.lit(5)}}, C.SSeq{C.SWake{False{}, 1n}, C.SWake{True{}, 2n}}}}} : C.Stmt} &
+    {C.pbad() == C.SSeq{C.SPark{True{}, 2n}, C.SWake{False{}, 2n}} : C.Stmt} &
+    {C.pnull() == C.SPark{True{}, 1n} : C.Stmt} &
+    {C.pread() == C.SSeq{C.SPark{False{}, 1n}, C.SUpd{C.OAdd{}, 0n, C.EVar{1n}}} : C.Stmt} &
+    {C.pstart() == C.ROk{C.StCon{C.lit(1), C.StCon{C.lit(7), C.StCon{C.lit(0), C.StNil{}}}}} : C.Outcome}
+
+law example_park_wf:
+  {Bool.and(C.wf(3n, 0n, C.pprog()), C.hfree(C.pprog())) == True{} : Bool}
+
+law example_park_runs:
+  {C.exec(C.PNil{}, 4n, C.pprog(), 0n, True{}, C.pstart()) == C.ROk{C.StCon{C.lit(6), C.StCon{C.lit(7), C.StCon{C.lit(0), C.StNil{}}}}} : C.Outcome}
+
+law example_park_back:
+  {C.exec(C.PNil{}, 4n, C.inv(C.pprog()), 0n, True{}, C.ROk{C.StCon{C.lit(6), C.StCon{C.lit(7), C.StCon{C.lit(0), C.StNil{}}}}}) == C.pstart() : C.Outcome}
+
+law example_park_cross:
+  {C.exec(C.PNil{}, 4n, C.pbad(), 0n, True{}, C.pstart()) == C.RStop{C.SParked{}} : C.Outcome}
+
+law example_park_null:
+  {C.exec(C.PNil{}, 4n, C.pnull(), 0n, True{}, C.pstart()) == C.RStop{C.SNull{}} : C.Outcome}
+
+law example_park_read:
+  {C.exec(C.PNil{}, 4n, C.pread(), 0n, True{}, C.pstart()) == C.RStop{C.SParked{}} : C.Outcome}
+
+# The burn example: `x1 += x0; burn x0` on [3, 0] gives [0, 3]; it is not
+# horizon-free, and its inverse stops at the horizon.
+law example_burn_def:
+  {C.bprog() == C.SSeq{C.SUpd{C.OAdd{}, 1n, C.EVar{0n}}, C.SBurn{0n}} : C.Stmt} &
+    {C.bstart() == C.ROk{C.StCon{C.lit(3), C.StCon{C.lit(0), C.StNil{}}}} : C.Outcome}
+
+law example_burn_wf:
+  {Bool.and(C.wf(2n, 0n, C.bprog()), Bool.not(C.hfree(C.bprog()))) == True{} : Bool}
+
+law example_burn_runs:
+  {C.exec(C.PNil{}, 4n, C.bprog(), 0n, True{}, C.bstart()) == C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(3), C.StNil{}}}} : C.Outcome}
+
+law example_burn_back:
+  {C.exec(C.PNil{}, 4n, C.inv(C.bprog()), 0n, True{}, C.ROk{C.StCon{C.lit(0), C.StCon{C.lit(3), C.StNil{}}}}) == C.RStop{C.SHorizon{}} : C.Outcome}
+
```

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

<details><summary>The core.bend change of part B (against the committed core.bend)</summary>

```diff
--- spec/core/core.bend
+++ spec/core/core.bend
@@ -5,14 +5,14 @@
 # properties every core program has (the built-in laws of #56); PROOF.bend
 # proves them, once, for all programs.
 #
-# v0d covers: skip, x += e, x -= e, x ^= e and the rotations x rotl= e and
-# x rotr= e (one statement form, SUpd), sequencing, if ... fi with an exit
-# assertion, procedure call / uncall, and loops (from ... do ... loop ...
-# until). The expressions include the product (for PISA-T MAC) and constant
-# shifts (SLLX, SRLX). The PISA-T targets are in README.md. The data memory,
-# park and burn statements are a proposal (PROPOSED_LAWS.md), because they
-# need changes to LAWS.bend. Bit order: a Word's head is its least
-# significant bit.
+# v0d covers: skip, x += e, x -= e, x ^= e and the rotations x rotl= e, x
+# rotr= e (one statement form, SUpd), sequencing, if ... fi with an exit
+# assertion, procedure call / uncall, loops (from ... do ... loop ...
+# until), the data memory (x <=> m[e], x ^= m[e]), the park annotations
+# (park, parkz, wake, wakez) and the priced erasure burn, a horizon. The
+# expressions include the MAC product and constant shifts. The PISA-T v0.1
+# target of each primitive is in README.md. Bit order: a Word's head is its
+# least significant bit.
 #
 # Two mechanisms come from Bend's rule that every definition terminates:
 # - Fuel. exec takes a fuel count k and an iteration budget it. Fuel bounds
@@ -37,6 +37,13 @@
 #   (law no_check_stop). A failed exit assertion is a different stop,
 #   SAssert: a legitimate run-time event, not a static error. So is a loop
 #   whose entry assertion has the wrong value.
+# - [R-PARK] [R-MEM] Run-time conditions that wf cannot rule out have their
+#   own stops, as the PISA-T traps: a statement that reads or writes a
+#   parked variable, or a park or wake with the wrong flag, stops with
+#   SParked (TPark); a parkz or wakez of a nonzero word with SNull (TNull);
+#   a memory address at or past the end of the data memory with SMem
+#   (TMem); the inverse of a burn with SHorizon (THorizon). (SParked, not
+#   SPark: SPark is the park statement.)
 
 import Base
 
@@ -86,19 +93,42 @@
   SCall{p: Nat}
   SUncall{p: Nat}
   SLoop{a: Exp, b: Stmt, r: Stmt, c: Exp}
-
-# The store: one 32-bit word per variable, variable i at position i.
+  SExch{x: Nat, e: Exp}
+  SMxor{x: Nat, e: Exp}
+  SPark{z: Bool, x: Nat}
+  SWake{z: Bool, x: Nat}
+  SBurn{x: Nat}
+  SUnburn{x: Nat}
+
+# [R-MEM] The data memory: word i at position i (PISA-T's data memory).
+type Mem is Data:
+  MNil{}
+  MCon{head: Word(32n), tail: Mem}
+
+# The store: one 32-bit word per variable, variable i at position i, and
+# then the data memory. A variable cell is live (StCon) or [R-PARK] parked
+# (StPark): z = False is parked at the peak (PISA-T park flag 1), z = True
+# is NullZero (flag 2). A parked variable keeps its word. StNil ends a store
+# with an empty data memory, StMem{m} one with data memory m.
 type Store is Data:
   StNil{}
   StCon{head: Word(32n), tail: Store}
+  StPark{z: Bool, head: Word(32n), tail: Store}
+  StMem{m: Mem}
 
 # Why a run stopped: a failed run-time check [R-CHK] (a static error that wf
 # rules out), a failed if exit assertion [R-IF-EXIT] or loop entry assertion
-# [R-LOOP-ENTRY], or no fuel or iteration budget left.
+# [R-LOOP-ENTRY], no fuel or iteration budget left, a horizon [R-HORIZON],
+# a memory address past the end [R-MEM], a parked variable [R-PARK] or a
+# nonzero NullZero word [R-PARK].
 type Stop is Data:
   SCheck{}
   SAssert{}
   SFuel{}
+  SHorizon{}
+  SMem{}
+  SParked{}
+  SNull{}
 
 # The state a statement runs on and produces. A stopped state stays stopped.
 type Outcome is Data:
@@ -271,6 +301,14 @@
           h
         case 1n+p:
           get(t, p)
+    case StPark{z, h, t}:
+      match x:
+        case 0n:
+          h
+        case 1n+p:
+          get(t, p)
+    case StMem{m}:
+      Word.zero(32n)
 
 def len(s: Store) -> Nat:
   match s:
@@ -278,6 +316,10 @@
       0n
     case StCon{h, t}:
       1n+len(t)
+    case StPark{z, h, t}:
+      1n+len(t)
+    case StMem{m}:
+      0n
 
 def apply(op: Op, h: Word(32n), k: Word(32n)) -> Word(32n):
   match op:
@@ -317,6 +359,14 @@
           StCon{apply(op, h, k), t}
         case 1n+p:
           StCon{h, upd(op, t, p, k)}
+    case StPark{z, h, t}:
+      match x:
+        case 0n:
+          StPark{z, apply(op, h, k), t}
+        case 1n+p:
+          StPark{z, h, upd(op, t, p, k)}
+    case StMem{m}:
+      StMem{m}
 
 def eval(e: Exp, +s: Store) -> Word(32n):
   match e:
@@ -347,6 +397,248 @@
     case EShr{a, k}:
       shrk(k, eval(a, s))
 
+# The data memory and the park flags
+# ----------------------------------
+
+# [R-MEM] the data memory is addressed by a 32-bit word. An access walks the
+# memory one word at a time and steps the address down by 1, so no number is
+# built for an address and an address past the end costs at most the size of
+# the memory. nz is truth(w), passed so that the walk stays structural.
+def dec(+w: Word(32n)) -> Word(32n):
+  Word.sub(32n, w, lit(1))
+
+# is address w inside memory m?
+def mfits(m: Mem, +w: Word(32n), nz: Bool) -> Bool:
+  match m:
+    case MNil{}:
+      False{}
+    case MCon{h, t}:
+      match nz:
+        case False{}:
+          True{}
+        case True{}:
+          mfits(t, dec(w), truth(dec(w)))
+
+# word w of memory m (0 past the end), and m with word w set to v (no
+# change past the end)
+def mread(m: Mem, +w: Word(32n), nz: Bool) -> Word(32n):
+  match m:
+    case MNil{}:
+      Word.zero(32n)
+    case MCon{h, t}:
+      match nz:
+        case False{}:
+          h
+        case True{}:
+          mread(t, dec(w), truth(dec(w)))
+
+def mwrite(m: Mem, +w: Word(32n), nz: Bool, +v: Word(32n)) -> Mem:
+  match m:
+    case MNil{}:
+      MNil{}
+    case MCon{h, t}:
+      match nz:
+        case False{}:
+          MCon{v, t}
+        case True{}:
+          MCon{h, mwrite(t, dec(w), truth(dec(w)), v)}
+
+# the same on a store's data memory
+def inmem(s: Store, +w: Word(32n)) -> Bool:
+  match s:
+    case StNil{}:
+      False{}
+    case StCon{h, t}:
+      inmem(t, w)
+    case StPark{z, h, t}:
+      inmem(t, w)
+    case StMem{m}:
+      mfits(m, w, truth(w))
+
+def mget(s: Store, +w: Word(32n)) -> Word(32n):
+  match s:
+    case StNil{}:
+      Word.zero(32n)
+    case StCon{h, t}:
+      mget(t, w)
+    case StPark{z, h, t}:
+      mget(t, w)
+    case StMem{m}:
+      mread(m, w, truth(w))
+
+def mset(s: Store, +w: Word(32n), +v: Word(32n)) -> Store:
+  match s:
+    case StNil{}:
+      StNil{}
+    case StCon{h, t}:
+      StCon{h, mset(t, w, v)}
+    case StPark{z, h, t}:
+      StPark{z, h, mset(t, w, v)}
+    case StMem{m}:
+      StMem{mwrite(m, w, truth(w), v)}
+
+# the store with variable x set to w (unchanged if x is missing)
+def vset(s: Store, x: Nat, +w: Word(32n)) -> Store:
+  match s:
+    case StNil{}:
+      StNil{}
+    case StCon{h, t}:
+      match x:
+        case 0n:
+          StCon{w, t}
+        case 1n+p:
+          StCon{h, vset(t, p, w)}
+    case StPark{z, h, t}:
+      match x:
+        case 0n:
+          StPark{z, w, t}
+        case 1n+p:
+          StPark{z, h, vset(t, p, w)}
+    case StMem{m}:
+      StMem{m}
+
+# [R-EXCH] x <=> m[w]: variable x and memory word w exchange their words
+def xch(+s: Store, +x: Nat, +w: Word(32n)) -> Store:
+  mset(vset(s, x, mget(s, w)), w, get(s, x))
+
+# [R-PARK] the park flags of a store: True for a parked variable
+type Flags is Data:
+  FNil{}
+  FCon{p: Bool, tail: Flags}
+
+def pf(s: Store) -> Flags:
+  match s:
+    case StNil{}:
+      FNil{}
+    case StCon{h, t}:
+      FCon{False{}, pf(t)}
+    case StPark{z, h, t}:
+      FCon{True{}, pf(t)}
+    case StMem{m}:
+      FNil{}
+
+# is variable y parked? (a missing variable is not)
+def fparked(f: Flags, y: Nat) -> Bool:
+  match f:
+    case FNil{}:
+      False{}
+    case FCon{p, t}:
+      match y:
+        case 0n:
+          p
+        case 1n+q:
+          fparked(t, q)
+
+# does e read only variables that are not parked?
+def flive(+f: Flags, e: Exp) -> Bool:
+  match e:
+    case ELit{v}:
+      True{}
+    case EVar{y}:
+      Bool.not(fparked(f, y))
+    case EAdd{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case ESub{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case EXor{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case EAnd{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case EOr{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case ENot{a}:
+      flive(f, a)
+    case EEq{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case ELt{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case EMul{a, b}:
+      Bool.and(flive(f, a), flive(f, b))
+    case EShl{a, k}:
+      flive(f, a)
+    case EShr{a, k}:
+      flive(f, a)
+
+# [R-PARK] a statement that writes x and reads e needs both unparked
+def rlive(+s: Store, +x: Nat, +e: Exp) -> Bool:
+  Bool.and(Bool.not(fparked(pf(s), x)), flive(pf(s), e))
+
+# no variable is parked
+def fnone(f: Flags) -> Bool:
+  match f:
+    case FNil{}:
+      True{}
+    case FCon{p, t}:
+      Bool.and(Bool.not(p), fnone(t))
+
+# [R-PARK] the zero check of a NullZero park: z = True needs the word 0
+def zok(z: Bool, +h: Word(32n)) -> Bool:
+  match z:
+    case True{}:
+      Bool.not(truth(h))
+    case False{}:
+      True{}
+
+# park x (z = True: parkz x): the cell becomes parked with mode z
+def park(+z: Bool, s: Store, x: Nat) -> Store:
+  match s:
+    case StNil{}:
+      StNil{}
+    case StCon{h, t}:
+      match x:
+        case 0n:
+          StPark{z, h, t}
+        case 1n+p:
+          StCon{h, park(z, t, p)}
+    case StPark{y, h, t}:
+      match x:
+        case 0n:
+          StPark{y, h, t}
+        case 1n+p:
+          StPark{y, h, park(z, t, p)}
+    case StMem{m}:
+      StMem{m}
+
+# wake x (z = True: wakez x) needs x parked with the same mode z (flag 1
+# for wake, flag 2 for wakez; a cross-mode wake fails)
+def wflag(+z: Bool, s: Store, x: Nat) -> Bool:
+  match s:
+    case StNil{}:
+      False{}
+    case StCon{h, t}:
+      match x:
+        case 0n:
+          False{}
+        case 1n+p:
+          wflag(z, t, p)
+    case StPark{y, h, t}:
+      match x:
+        case 0n:
+          beq(y, z)
+        case 1n+p:
+          wflag(z, t, p)
+    case StMem{m}:
+      False{}
+
+def wake(+z: Bool, s: Store, x: Nat) -> Store:
+  match s:
+    case StNil{}:
+      StNil{}
+    case StCon{h, t}:
+      match x:
+        case 0n:
+          StCon{h, t}
+        case 1n+p:
+          StCon{h, wake(z, t, p)}
+    case StPark{y, h, t}:
+      match x:
+        case 0n:
+          StCon{h, t}
+        case 1n+p:
+          StPark{y, h, wake(z, t, p)}
+    case StMem{m}:
+      StMem{m}
+
 # Checks
 # ------
 
@@ -444,6 +736,56 @@
       lt(p, np)
     case SLoop{a, b, r, c}:
       Bool.and(Bool.and(vars_in(n, a), vars_in(n, c)), Bool.and(wf(n, np, b), wf(n, np, r)))
+    case SExch{x, e}:
+      Bool.and(Bool.not(occurs(x, e)), Bool.and(lt(x, n), vars_in(n, e)))
+    case SMxor{x, e}:
+      Bool.and(Bool.not(occurs(x, e)), Bool.and(lt(x, n), vars_in(n, e)))
+    case SPark{z, x}:
+      lt(x, n)
+    case SWake{z, x}:
+      lt(x, n)
+    case SBurn{x}:
+      lt(x, n)
+    case SUnburn{x}:
+      lt(x, n)
+
+# [R-HORIZON] Is a statement free of horizons (burn and its inverse)? Law L1
+# holds for horizon-free code.
+def hfree(c: Stmt) -> Bool:
+  match c:
+    case SSkip{}:
+      True{}
+    case SUpd{op, x, e}:
+      True{}
+    case SSeq{a, b}:
+      Bool.and(hfree(a), hfree(b))
+    case SIf{c, t, f, d}:
+      Bool.and(hfree(t), hfree(f))
+    case SCall{p}:
+      True{}
+    case SUncall{p}:
+      True{}
+    case SLoop{a, b, r, c}:
+      Bool.and(hfree(b), hfree(r))
+    case SExch{x, e}:
+      True{}
+    case SMxor{x, e}:
+      True{}
+    case SPark{z, x}:
+      True{}
+    case SWake{z, x}:
+      True{}
+    case SBurn{x}:
+      False{}
+    case SUnburn{x}:
+      False{}
+
+def hfree_procs(ps: Procs) -> Bool:
+  match ps:
+    case PNil{}:
+      True{}
+    case PCon{h, t}:
+      Bool.and(hfree(h), hfree_procs(t))
 
 # [R-WF] Static well-formedness of a procedure table: every body is wf.
 def wf_procs(+n: Nat, +np: Nat, ps: Procs) -> Bool:
@@ -485,6 +827,18 @@
       SCall{p}
     case SLoop{a, b, r, c}:
       SLoop{c, inv(b), inv(r), a}
+    case SExch{x, e}:
+      SExch{x, e}
+    case SMxor{x, e}:
+      SMxor{x, e}
+    case SPark{z, x}:
+      SWake{z, x}
+    case SWake{z, x}:
+      SPark{z, x}
+    case SBurn{x}:
+      SUnburn{x}
+    case SUnburn{x}:
+      SBurn{x}
 
 # no fuel left: an ok state stops
 def halt(st: Outcome) -> Outcome:
@@ -494,11 +848,20 @@
     case RStop{w}:
       RStop{w}
 
+# [R-PARK] [R-MEM] pass the result on if a run-time condition holds, stop
+# with w otherwise
+def gate(ok: Bool, +w: Stop, +r: Outcome) -> Outcome:
+  match ok:
+    case True{}:
+      r
+    case False{}:
+      RStop{w}
+
 # [R-UPD] the update if its check passed, a trap otherwise
 def upsel(ok: Bool, +op: Op, +s: Store, +x: Nat, +e: Exp) -> Outcome:
   match ok:
     case True{}:
-      ROk{upd(op, s, x, eval(e, s))}
+      gate(rlive(s, x, e), SParked{}, ROk{upd(op, s, x, eval(e, s))})
     case False{}:
       RStop{SCheck{}}
 
@@ -523,7 +886,7 @@
 def exit(expect: Bool, +d: Exp, +r: Outcome) -> Outcome:
   match r:
     case ROk{s1}:
-      chk(vars_in(len(s1), d), keep(beq(truth(eval(d, s1)), expect), s1))
+      chk(vars_in(len(s1), d), gate(flive(pf(s1), d), SParked{}, keep(beq(truth(eval(d, s1)), expect), s1)))
     case RStop{w}:
       RStop{w}
 
@@ -547,7 +910,7 @@
       RStop{SAssert{}}
 
 def entry(+s: Store, +a: Exp, first: Bool, +r: Outcome) -> Outcome:
-  chk(vars_in(len(s), a), pass(beq(truth(eval(a, s)), first), r))
+  chk(vars_in(len(s), a), gate(flive(pf(s), a), SParked{}, pass(beq(truth(eval(a, s)), first), r)))
 
 # [R-LOOP] after the body gave r1: the exit condition c may read only
 # existing variables [R-CHK]; if it holds the loop ends, otherwise the loop
@@ -563,10 +926,19 @@
 def lb(+c: Exp, +r1: Outcome, rc: Store -> Outcome) -> Outcome:
   match r1:
     case ROk{y}:
-      chk(vars_in(len(y), c), csel(truth(eval(c, y)), y, rc))
+      chk(vars_in(len(y), c), gate(flive(pf(y), c), SParked{}, csel(truth(eval(c, y)), y, rc)))
     case RStop{w}:
       RStop{w}
 
+# [R-EXCH] x <=> m[w] once x's checks passed: an address past the end of
+# the data memory stops with SMem (PISA-T TMem)
+def mexch(+s: Store, +x: Nat, +w: Word(32n)) -> Outcome:
+  gate(inmem(s, w), SMem{}, ROk{xch(s, x, w)})
+
+# [R-MXOR] x ^= m[w] once x's checks passed
+def mmxor(+s: Store, +x: Nat, +w: Word(32n)) -> Outcome:
+  gate(inmem(s, w), SMem{}, ROk{upd(OXor{}, s, x, mget(s, w))})
+
 # [R-TRAP] Run statement c with procedures ps, fuel k and iteration budget
 # it; first is True except on a loop's return to its top. A stopped state
 # stays stopped. The parts of a sequence and of an if share the fuel and the
@@ -596,7 +968,7 @@
         case SIf{c, t, f, d}:
           match st:
             case ROk{s}:
-              chk(vars_in(len(s), c), ifsel(truth(eval(c, s)), d, s, x => exec(ps, 1n+j, t, it, True{}, ROk{x}), x => exec(ps, 1n+j, f, it, True{}, ROk{x})))
+              chk(vars_in(len(s), c), gate(flive(pf(s), c), SParked{}, ifsel(truth(eval(c, s)), d, s, x => exec(ps, 1n+j, t, it, True{}, ROk{x}), x => exec(ps, 1n+j, f, it, True{}, ROk{x}))))
             case RStop{w}:
               RStop{w}
         # [R-CALL] a call of a missing procedure stops [R-CHK]
@@ -630,6 +1002,49 @@
                     y => exec(ps, 1n+j, SLoop{a, b, r, c}, i, False{}, exec(ps, j, r, j, True{}, ROk{y}))))
                 case RStop{w}:
                   RStop{w}
+        # [R-EXCH] the update check of x and e [R-CHK], then the bounds check
+        case SExch{x, e}:
+          match st:
+            case ROk{s}:
+              chk(upd_ok(x, e, s), gate(rlive(s, x, e), SParked{}, mexch(s, x, eval(e, s))))
+            case RStop{w}:
+              RStop{w}
+        # [R-MXOR]
+        case SMxor{x, e}:
+          match st:
+            case ROk{s}:
+              chk(upd_ok(x, e, s), gate(rlive(s, x, e), SParked{}, mmxor(s, x, eval(e, s))))
+            case RStop{w}:
+              RStop{w}
+        # [R-PARK] x must exist [R-CHK]; a wrong park flag stops with
+        # SParked (TPark), a nonzero NullZero word with SNull (TNull)
+        case SPark{z, x}:
+          match st:
+            case ROk{s}:
+              chk(lt(x, len(s)), gate(Bool.not(fparked(pf(s), x)), SParked{}, gate(zok(z, get(s, x)), SNull{}, ROk{park(z, s, x)})))
+            case RStop{w}:
+              RStop{w}
+        case SWake{z, x}:
+          match st:
+            case ROk{s}:
+              chk(lt(x, len(s)), gate(wflag(z, s, x), SParked{}, gate(zok(z, get(s, x)), SNull{}, ROk{wake(z, s, x)})))
+            case RStop{w}:
+              RStop{w}
+        # [R-BURN] the priced erasure: x := 0
+        case SBurn{x}:
+          match st:
+            case ROk{s}:
+              chk(lt(x, len(s)), gate(Bool.not(fparked(pf(s), x)), SParked{}, ROk{vset(s, x, Word.zero(32n))}))
+            case RStop{w}:
+              RStop{w}
+        # [R-HORIZON] the inverse of a burn stops: a program reverses up to
+        # its last horizon and no further
+        case SUnburn{x}:
+          match st:
+            case ROk{s}:
+              chk(lt(x, len(s)), RStop{SHorizon{}})
+            case RStop{w}:
+              RStop{w}
 
 # [R-SWAP] x <=> y is a derived form: x ^= y; y ^= x; x ^= y (well-formed
 # when x and y differ), so it inherits every law of the core.
@@ -709,10 +1124,61 @@
 def sstart() -> Outcome:
   ROk{StCon{lit(2147483649), StCon{lit(0), StCon{lit(0), StNil{}}}}}
 
+# Memory example: reverse an array in place with PISA-T EXCH. The variables
+# are [i, j, t, h] and the data memory holds the array. The program `from i
+# == 0 do t <=> m[i]; t <=> m[j]; t <=> m[i]; i += 1; j -= 1 loop skip until
+# i == h` (a swap of m[i] and m[j] through t, which ends at 0 again) on [0,
+# 3, 0, 2] with memory [10, 20, 30, 40] gives [2, 1, 0, 2] with memory [40,
+# 30, 20, 10]; its inverse gives back the start. mswap(t, i, j) swaps m[i]
+# and m[j] only when the addresses differ (with i == j it moves m[i] into
+# t); here i < j in every iteration.
+def mswap(+t: Nat, +i: Nat, +j: Nat) -> Stmt:
+  SSeq{SExch{t, EVar{i}}, SSeq{SExch{t, EVar{j}}, SExch{t, EVar{i}}}}
+
+def aprog() -> Stmt:
+  SLoop{EEq{EVar{0n}, ELit{lit(0)}},
+    SSeq{mswap(2n, 0n, 1n), SSeq{SUpd{OAdd{}, 0n, ELit{lit(1)}}, SUpd{OSub{}, 1n, ELit{lit(1)}}}},
+    SSkip{}, EEq{EVar{0n}, EVar{3n}}}
+
+def astart() -> Outcome:
+  ROk{StCon{lit(0), StCon{lit(3), StCon{lit(0), StCon{lit(2),
+    StMem{MCon{lit(10), MCon{lit(20), MCon{lit(30), MCon{lit(40), MNil{}}}}}}}}}}}
+
+# Park example: `parkz x2; park x1; x0 += 5; wake x1; wakez x2` on [1, 7,
+# 0] gives [6, 7, 0], and its inverse gives back [1, 7, 0]. A cross-mode
+# wake, `parkz x2; wake x2`, stops with SParked; `parkz x1` on the nonzero
+# x1 stops with SNull; `park x1; x0 += x1` reads the parked x1 and stops
+# with SParked.
+def pprog() -> Stmt:
+  SSeq{SPark{True{}, 2n}, SSeq{SPark{False{}, 1n}, SSeq{SUpd{OAdd{}, 0n, ELit{lit(5)}},
+    SSeq{SWake{False{}, 1n}, SWake{True{}, 2n}}}}}
+
+def pbad() -> Stmt:
+  SSeq{SPark{True{}, 2n}, SWake{False{}, 2n}}
+
+def pnull() -> Stmt:
+  SPark{True{}, 1n}
+
+def pread() -> Stmt:
+  SSeq{SPark{False{}, 1n}, SUpd{OAdd{}, 0n, EVar{1n}}}
+
+def pstart() -> Outcome:
+  ROk{StCon{lit(1), StCon{lit(7), StCon{lit(0), StNil{}}}}}
+
+# Burn example: `x1 += x0; burn x0` on [3, 0] gives [0, 3]; its inverse
+# `unburn x0; x1 -= x0` stops at the horizon with SHorizon.
+def bprog() -> Stmt:
+  SSeq{SUpd{OAdd{}, 1n, EVar{0n}}, SBurn{0n}}
+
+def bstart() -> Outcome:
+  ROk{StCon{lit(3), StCon{lit(0), StNil{}}}}
+
 # Run a program, and its inverse after it.
 def there_back(+ps: Procs, +c: Stmt, +it: Nat, +st: Outcome) -> Outcome & Outcome:
   (exec(ps, 4n, c, it, True{}, st), exec(ps, 4n, inv(c), it, True{}, exec(ps, 4n, c, it, True{}, st)))
 
-def main() -> ((Outcome & Outcome) & (Outcome & Outcome)) & ((Outcome & Outcome) & ((Outcome & Outcome) & (Outcome & Outcome))):
+def main() -> ((Outcome & Outcome) & (Outcome & Outcome)) & (((Outcome & Outcome) & ((Outcome & Outcome) & (Outcome & Outcome))) & (((Outcome & Outcome) & (Outcome & Outcome)) & ((Outcome & Outcome) & (Outcome & Outcome)))):
   ((there_back(procs(), prog(), 0n, start()), there_back(lprocs(), lprog(), 8n, lstart())),
-   (there_back(dprocs(), dprog(), 0n, dstart()), (there_back(PNil{}, qround(), 0n, qstart()), there_back(PNil{}, sprog(), 0n, sstart()))))
+   ((there_back(dprocs(), dprog(), 0n, dstart()), (there_back(PNil{}, qround(), 0n, qstart()), there_back(PNil{}, sprog(), 0n, sstart()))),
+    ((there_back(PNil{}, aprog(), 8n, astart()), there_back(PNil{}, pprog(), 0n, pstart())),
+     (there_back(PNil{}, pbad(), 0n, pstart()), there_back(PNil{}, bprog(), 0n, bstart())))))
```

</details>
