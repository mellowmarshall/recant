# Recant core semantics (v0d)

This directory is the normative definition of the Recant core language (issue #7) and the machine-checked proof of its built-in laws (issue #56). The definition is executable: `core.bend` is both the specification and a reference interpreter.

| File | Role | Who writes it |
|---|---|---|
| `core.bend` | Syntax and semantics of the core: expressions, statements, the store, procedures, execution, inversion. | Language designers |
| `LAWS.bend` | The laws every core program satisfies, stated on `core.bend`. | The owner. Agents do not change it. |
| `PROOF.bend` | Proofs of every law in `LAWS.bend`, for all programs. | Agents |
| `PROPOSED_LAWS.md` | Law changes proposed to the owner for v0d (#93). Not checked. | Agents propose; the owner decides |

## The v0d core

- **Values.** 32-bit words (`Word(32n)`, a list of 32 bits, least significant bit first). Arithmetic is modular, bit-exact and the same on every machine (law L9). A word is "true" when it is not zero.
- **Store.** One word per variable; variable `i` is position `i`.
- **Expressions** (rule R-EXP; read-only, evaluation never changes the store): literals, variables, `+`, `-`, `^`, `&`, `|`, logical not, `==` and unsigned `<` (the last three give 1 or 0), the product `*` (low 32 bits, R-MUL) and the shifts `e << k` and `e >> k` (logical) by a constant `k` (R-SHIFT; `k` ≥ 32 gives 0). A read of a variable that does not exist gives 0 inside `eval`, but every statement that reads checks first (rule R-CHK) and stops if a read is out of range; the static check `wf` (rule R-BND) rejects such reads.
- **Statements:**

| Statement | Core form | Rule | Meaning | Inverse |
|---|---|---|---|---|
| `skip` | `SSkip` | R-SKIP | no change | `skip` |
| `x += e`, `x -= e`, `x ^= e`, `x rotl= e`, `x rotr= e` | `SUpd{op, x, e}` | R-UPD, R-CHK, R-ROT | if `x` does not occur in `e`, `x` exists and `e` reads only existing variables, update `x` in place with the value of `e` (read before the update); otherwise stop with `SCheck`. `rotl=` and `rotr=` rotate `x` by the low 5 bits of `e` | the same update with the inverse operator (`rotl=` and `rotr=` undo each other) |
| `a; b` | `SSeq{a, b}` | R-SEQ | run `a`, then `b` | `inv(b); inv(a)` |
| `if c then t else f fi d` | `SIf{c, t, f, d}` | R-IF, R-IF-EXIT | the entry condition `c` picks a branch; `c` and `d` must read only existing variables (otherwise `SCheck`); the exit assertion `d` must be true after `t` and false after `f`, otherwise stop with `SAssert` | `if d then inv(t) else inv(f) fi c` |
| `call p`, `uncall p` | `SCall{p}`, `SUncall{p}` | R-CALL, R-UNCALL | run procedure `p`'s body, or its inverse, with one unit of fuel less; a missing procedure stops with `SCheck` | `uncall p`, `call p` |
| `from a do b loop r until c` | `SLoop{a, b, r, c}` | R-LOOP, R-LOOP-ENTRY | the entry assertion `a` must be true on entry and false on each return to the top (otherwise `SAssert`); `b` runs; if `c` is then true the loop ends, otherwise `r` runs and the loop returns to the top; `a` and `c` must read only existing variables (otherwise `SCheck`) | `from c do inv(b) loop inv(r) until a` |
| `x <=> y` | derived: `x ^= y; y ^= x; x ^= y` | R-SWAP | exchange `x` and `y` (well-formed when `x` ≠ `y`); law `swap_def` | itself |

- **Run-time checks** (rule R-CHK): an update stops if its variable occurs in its own expression or does not exist; any read of a missing variable (in an update, an `if` condition or assertion, or a loop assertion or condition) stops; a call of a missing procedure stops. All of these stop with `SCheck`. The aliasing check matches the PISA-T decode stage, which traps on aliasing (#3). Because of these checks, **law L1 needs no well-formedness premise**.
- **Static well-formedness** (rule R-WF): `wf(n, np, c)` is a Boolean check for a store of `n` variables and `np` procedures: every update passes its run-time check, every expression reads only existing variables, and every call names an existing procedure. `wf_procs(n, np, ps)` checks every procedure body. Law L3 (`no_check_stop`) shows that `wf` code never stops with `SCheck`.
- **Fuel and budget.** `exec(ps, k, c, it, first, st)` takes a procedure table, a fuel count `k` that bounds the **nesting depth** of calls and loops (and is also the iteration budget of every loop inside a call or a loop body), and an iteration budget `it` that bounds how often a top-level loop returns to its top. With no fuel a running state stops (`RStop{SFuel}`). The parts of a sequence and of an `if` share fuel and budget; a called body and a loop's bodies `b` and `r` run with one unit of fuel less and a budget equal to that fuel; a loop with no budget left that must return to its top stops with `SFuel`. Loop bodies always get the same fuel and budget, so a loop and its inverse run corresponding iterations alike (otherwise L1 would fail for loops whose bodies call procedures). `first` is true except on a loop's return to its top; programs run with `first = True`. Bend accepts only definitions that terminate, and fuel makes "the run finished" something the laws can talk about. Laws `fuel_mono` and `budget_mono` show that more fuel or budget never changes a run that did not run out of fuel. Hardware has no fuel.
- **Stops** (rule R-TRAP): a run stops with `RStop{SCheck}` (a failed run-time check, a static error that `wf` rules out), `RStop{SAssert}` (a failed `if` exit assertion or loop entry assertion) or `RStop{SFuel}` (no fuel, or no iteration budget left for a loop that must return to its top). A stopped state stays stopped with the same reason.

**Rule IDs** (for checker diagnostics, #11 and #34): R-EXP, R-MUL, R-SHIFT, R-ROT, R-SKIP, R-UPD, R-CHK, R-BND, R-WF, R-SEQ, R-IF, R-IF-EXIT, R-CALL, R-UNCALL, R-LOOP, R-LOOP-ENTRY, R-TRAP, R-INV, R-SWAP. Each appears as a `[R-...]` tag at its definition in `core.bend`.

## PISA-T targets (v0d, #93)

Each v0d primitive has a PISA-T v0.1 target (`spec/isa/README.md`). It is one instruction, except where the table gives a sequence. Statements with other forms compile through temporaries.

| Core statement | Core form | Inverse | Run-time check (R-CHK) | PISA-T v0.1 |
|---|---|---|---|---|
| `x += y * z`, `x -= y * z` | `SUpd{OAdd/OSub, x, EMul{y, z}}` | `x -= y * z`, `x += y * z` | `x` ∉ {`y`, `z`} | `MAC x, y, z`. `x -= y * z` has no forward instruction: `NEG x; MAC x, y, z; NEG x` |
| `x ^= y << k`, `x ^= y >> k` | `SUpd{OXor, x, EShl{y, k}}`, `EShr` | itself | `x` ≠ `y` | `SLLX x, y, k`, `SRLX x, y, k` for `k` < 32; nothing for `k` ≥ 32 (the value is 0) |
| `x rotl= k`, `x rotr= k` | `SUpd{ORotl/ORotr, x, ELit{k}}` | `x rotr= k`, `x rotl= k` | `x` exists | `ROTL x, k mod 32`, `ROTR x, k mod 32`. An amount from a variable has no single instruction. For each of the 5 amount bits the compiler emits about 7 instructions: set a mask register (`XORI`), copy the bit into a zero temporary (`ANDX`), a `BNZ`/`CBNZ` pair around `ROTL x, 2^i`, then uncompute the temporary and the mask. That is about 35 instructions in all |
| `x ^= (y < z)` (unsigned) | `SUpd{OXor, x, ELt{y, z}}` | itself | `x` ∉ {`y`, `z`} | `SLTUX x, y, z` |

`x ^= (y < z)` needs no new statement form: `ELt` is already an expression, and an update with it has the check that `SLTUX` traps on (`x` ∉ {`y`, `z`}).

The data memory (`EXCH`, `MXOR`), the park annotations (`PARK`, `PARKZ`, `WAKE`, `WAKEZ`) and `BURN` need new statements. A new statement constructor makes `LAWS.bend` fail (`Straight` has a case for each statement), and `burn` makes L1 false. So these statements are in the proposal `PROPOSED_LAWS.md` (part B), with semantics, inverses, wf rules, laws and proofs. They are not in `core.bend` until the owner accepts the law changes.

**Examples** (in `core.bend`, `main` runs each one and its inverse):

- MAC dot product: `call 0; x7 ^= x6; uncall 0` with procedure 0 `x6 += x0 * x3; x6 += x1 * x4; x6 += x2 * x5`. On [1, 2, 3, 4, 5, 6, 0, 0] it gives [1, 2, 3, 4, 5, 6, 0, 32] (the accumulator is clean again). The inverse gives back the start.
- ChaCha20 quarter round (`+=`, `^=`, `rotl=`): on the test vector of RFC 8439 §2.1.1, [0x11111111, 0x01020304, 0x9b8d6f43, 0x01234567], it gives [0xea2a92f4, 0xcb1cf8ce, 0x4581472e, 0x5881c4bb]. The inverse gives back the start.
- Shifts against rotation: `x1 ^= x0 << 7; x1 ^= x0 >> 25; x2 ^= x0; x2 rotl= 7` on [0x80000001, 0, 0] gives [0x80000001, 0xc0, 0xc0].

`PROPOSED_LAWS.md` part A adds laws for these results and definition laws for the new helpers. Until the owner accepts them, the existing laws apply to the new expressions and operators (L1, L3, monotonicity, length, the update step and store laws, `inv_inv`, `wf_inv`), but no law fixes the value they compute.

## Open design points

The owner did not decide these points. Agents and the coordinator chose as follows (#93). The owner can reverse any of them.

1. **Where the new statements go.** The data memory, park and burn statements are in the proposal (`PROPOSED_LAWS.md` part B), not in `core.bend`. The reason is above.
2. **Memory model.** One flat, word-addressed data memory, as the PISA-T data memory. It is separate from the variables (Harvard), and it is the end of the store (`StMem`). Arrays are base + index into this memory, not named arrays, so `x <=> m[e]` compiles directly to `EXCH`. The address is the 32-bit value of `e`. `e` must not read `x` (R-CHK, as `EXCH rd, [ra]` with rd ≠ ra). An expression cannot read the memory, so memory is used only through `EXCH` and `MXOR`, as in PISA-T. An access walks the memory and steps the address word down by 1. So no `Nat` is built for an address, and a large address costs at most the memory size.
3. **Region model.** The core data memory is the addresses [0, `msize`). The PISA-T stack and the call links live above it, and PISA-T traps (`TMem`) only past the physical end. So the core stops (`SMem`) on any access at or past `msize`. For each `EXCH` or `MXOR` whose address the compiler cannot prove below `msize`, it emits a check: `SLTUX t, a, rm` (`t` a zero temporary, `rm` a register that holds `msize`), a branch to a trap stub when `t` is 0, and `SLTUX t, a, rm` again to clear `t`.
4. **Distinct stops.** As the PISA-T traps: `SMem` (`TMem`, an address past the end), `SParked` (`TPark`, a parked variable or a wrong park flag), `SNull` (`TNull`, a nonzero word for `parkz` or `wakez`) and `SHorizon` (`THorizon`, the inverse of a burn). wf cannot rule these out, so they are not `SCheck`, and L3 still holds. The park stop is named `SParked` because `SPark` is the park statement.
5. **Access to a parked variable.** A statement that reads or writes a parked variable stops with `SParked`: updates, `if` conditions and exit assertions, loop assertions and conditions, `EXCH`, `MXOR` and `burn`. A PISA-T instruction that names a parked register traps (`TPark`), so a core program that finishes does not trap on hardware for this reason. The step laws for `if` and loops get premises "the condition reads no parked variable", and L3 progress gets the premise "no variable is parked" (`olive`).
6. **Burn and L1.** `burn x` is a horizon. Its inverse `SUnburn{x}` stops with `SHorizon`, so `inv(inv(c)) == c` and `wf_inv` still hold for every statement. L1 gets the premises "`c` and the procedure table are horizon-free" (`hfree`). A companion law without these premises ("the inverse gives back the start, or stops at a horizon") is stated in `PROPOSED_LAWS.md` but not proven: the loop part of the L1 proof would have to carry the horizon case through every iteration. The price of burn belongs to the cost semantics (L5), which is not in the core yet.
7. **Shift and rotation amounts.** A shift amount is a constant (as the `sh` field of `SLLX`). A rotation amount is the low 5 bits of an expression, so `x rotl= y` is allowed and is reversible (`x` ∉ `y`). Only a literal amount compiles to one `ROTL`.

## Laws proven for every program (65)

The words the laws use (`restored`, `olen`, `nocheck`, `out_of_fuel`, `LenOk`, `Straight`) are defined in `LAWS.bend`, not in `core.bend`. The laws also use helpers that `core.bend` defines (`eval`, `truth`, `vars_in`, `lt`, `lookup`, ...). The definition laws pin the equations of each of these helpers, and the step laws pin every case of `exec` that a run with `first = True` reaches (`exec` passes `first = False` only to a loop), so a change to `core.bend` that changes what a law says fails a law. Exception: the v0d product, shifts and rotations have no definition laws yet (`PROPOSED_LAWS.md` part A).

| Law | Statement | Proof |
|---|---|---|
| **L1 Reversibility** (`reversible`) | For **every** statement `c` (loops included), procedure table, fuel, iteration budget and state `st`: `exec(inv(c), exec(c, st)) == restored(exec(c, st), st)`. If `c` finished, its inverse gives back `st`; if `c` stopped, the state stays stopped with the same reason. No well-formedness premise. The proof is one self-recursive definition `gen` with two modes: mode 0 is L1, mode 1 the loop lemma (if a loop from `s` ends at `y`, the inverse loop from `y` retraces every iteration back to `s`), because the loop lemma needs L1 of the loop body at every iteration and Bend lets a proof call only top-level definitions more than once. | `Laws.reversible` |
| **L3 No check stop** (`no_check_stop`) | A `wf` statement, with a `wf_procs` procedure table, on a store of `n` variables never stops with `SCheck`, at any fuel. It can still stop on an exit assertion or on fuel. | `Laws.no_check_stop` |
| **L3 Progress** (`progress`) | Straight-line `wf` code, run with fuel on a store of `n` variables, never stops, and the store keeps its `n` variables. | `Laws.progress` |
| **Fuel and budget monotonicity** (`fuel_mono`, `budget_mono`) | If a run did not run out of fuel, one more unit of fuel, or of iteration budget, gives the same result. | `Laws.fuel_mono`, `Laws.budget_mono` |
| **Step laws** (`stop_kept`, `fuel_out`, `skip_step`, `upd_step`, `upd_trap`, `upd_ok_alias`, `upd_ok_lit`, `seq_step`, `if_step_true`, `if_step_false`, `if_assert_fail_true`, `if_assert_fail_false`, `if_stop_true`, `if_stop_false`, `if_check`, `if_exit_check_true`, `if_exit_check_false`, `call_step`, `call_missing`, `uncall_step`, `uncall_missing`, `loop_check_entry`, `loop_assert_entry`, `loop_body_stop`, `loop_check_exit`, `loop_done`, `loop_out`, `loop_again`) | What each construct does, one law for each case of `exec`: a checked update updates; a failed check stops with `SCheck`; `x op= x` fails its check and `x op= literal` passes it on an existing `x`; an `if` whose condition or exit assertion reads a missing variable stops with `SCheck`; an `if` with a matching exit assertion succeeds, with a wrong one stops with `SAssert`, and with a stopped branch passes the stop on (each for both branches); a missing procedure stops with `SCheck`; a loop checks its entry assertion (reads, then value against `first`), runs its body, checks its exit condition, and either ends, stops with `SFuel` when the budget is spent, or runs `r` and returns to its top with `first = False` and one unit of budget less. | `Laws.*` |
| **Definition laws** (`lit_def`, `swap_def`, `example_def`, `example_loop_def`, `truth_def`, `b2w_def`, `lt_def`, `same_def`, `get_def`, `len_def`, `apply_def`, `op_inv_def`, `upd_def`, `eval_def`, `occurs_def`, `vars_in_def`, `upd_ok_def`, `plen_def`, `lookup_def`, `wf_def`, `wf_procs_def`, `inv_def`) | The defining equations of each helper the other laws use, one per case, plus the derived swap and the example programs. With the step laws they fix the whole of `exec`: a `core.bend` that traps too much, checks too little, picks the wrong branch or procedure, or computes a wrong operator fails a law. This is not yet true for the v0d `EMul`, `EShl`, `EShr`, `ORotl` and `ORotr`: until part A of `PROPOSED_LAWS.md` is adopted, a wrong reversible definition of these passes. | `Laws.*_def` |
| **Examples** (`example_wf`, `example_runs`, `example_loop_wf`, `example_loop_runs`, `example_loop_back`) | The call example in `core.bend` is `wf` and runs `[5, 7]` to `[8, 12]`. The loop example (`from x0 == 0 do x0 += 1; call 1 loop skip until x0 == x2`, a loop whose body calls a procedure) is `wf`, sums 1..5 on `[0, 0, 5]` to `[5, 15, 5]`, and its inverse gives back `[0, 0, 5]`. | `Laws.example_*` |
| **Update effect and frame** (`upd_effect`, `upd_frame`) | An update of an existing variable applies its operator to that variable and leaves every other variable unchanged. | `Laws.upd_effect`, `Laws.upd_frame` |
| **Length kept** (`length_kept`) | A finished run keeps the number of variables. | `Laws.length_kept` |
| **Inverse** (`inv_inv`, `wf_inv`) | `inv(inv(c)) == c`, and the inverse of a well-formed statement is well-formed. | `Laws.inv_inv`, `Laws.wf_inv` |
| **L3 No undefined behavior** | Every statement on every state gives a defined result: a new state or a stop. | By construction: `exec` is total, and Bend's checker proves it terminates. |
| **L9 Hardware fidelity** | Words are fixed-width, modular and bit-exact. | The width by construction (`Word(32n)`); the operators by `eval_def` and `apply_def`, which tie each one to Bend's `Word` arithmetic. The v0d product, shifts and rotations are not in these laws yet (`PROPOSED_LAWS.md` part A). |

Lemmas proven on the way, for words of **every** width: `(a + b) − b = a` and `(a − b) + b = a` through the carry chain, and `(a ⊕ b) ⊕ b = a`. For 32-bit words: rotating right by k undoes rotating left by k, and the reverse (the PISA-T proofs, on the core's copy of the definitions).

**Note on `if` and loops:** each statement runs once per visit (#92). Bend accepts only structural self-recursion and no `match` on a computed value inside `exec`, so `exec` passes the work that depends on a computed value to a helper as a function of the store: `ifsel` gets one function for each branch and calls only the one the condition picks, and `lb` gets the loop body's result and a continuation from the body's store, which it calls only when the loop goes on. So in Bend's lazy interpreter the cost of a run is linear in the statements it runs. A strict evaluator such as Bend's JavaScript output (`bend -o`) is also linear, with one exception: `chk` and `entry` take their result as a value, so after a failed check or entry assertion a strict evaluator still runs the loop on until its budget or its exit condition (the result is the same stop). This exception was there before #92 as well. Before #92, `exec` passed both branch results to `ifsel` and evaluated a loop body twice per iteration, which cost exponential time in the nesting depth.

## Checking

```bash
scripts/laws/check.sh            # fast check (about 0.4 s); add --bend PATH without bend on PATH
scripts/laws/check.sh --verdict  # also checks with Bend's Lean-proven kernel (about 0.7 s)
```

It needs [Bend 2](https://github.com/bendlang/bend) and bun, and Lean 4.34.0 for `--verdict`. Ship CI does not run it yet: the CI hosts have no bun (owner question on #1).

**Trust boundary.** `--verdict` checks the proofs with BendTT, whose consistency is proven in Lean. Bend's translation from source to BendTT has no proof, so a human must read each law in `LAWS.bend` and confirm it says what is intended.

## Next steps (#7)

1. The cost semantics (law L5) and the linear charge rules (law L2) on this core.
2. A Rust implementation of the same semantics (the R-MIR interpreter, #10), tested against this definition.
3. A stop carries only its reason, not the store (decided on #65: deferred to the R-MIR interpreter, #10, where a debugger needs it; no law needs it).
