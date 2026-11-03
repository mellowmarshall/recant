# recant-smt: SMT certificates, slice 1

recant-smt (issue #137, part of #12) proves with an SMT solver that two
real transformations keep the meaning of real programs: the R-MIR
inverter (`recant_mir::invert`) and the LLVM-IR lifter (`crates/recant-lift`).
This file is the crate's documentation (the crate root includes it).

| Module | Role |
|---|---|
| `smtlib` | SMT-LIB2 text: scripts and bit-vector terms (`QF_BV`) |
| `rmir`, `rmir_word` | The encoding of loop-free R-MIR, calls inlined; its words and operators |
| `llvm_ir`, `llvm_line` | A reader of rustc's scalar LLVM IR, apart from the lifter's |
| `llvm_bv`, `llvm_ops` | The meaning of that IR, poison and undefined behaviour included |
| `cert` | The certificates: build, prove, keep, recheck |
| `solver` | The pinned Z3 binary, run with time and memory limits |
| `model` | Reading the solver's answers and models |

## The solver

Z3, a release binary pinned in `scripts/smt/z3.pin` (version, glibc
build, SHA-256 of the zip and of the unpacked binary). `scripts/smt/setup.sh` downloads it to
`$RECANT_TOOLS/z3-<version>/bin/z3` (default in `config/tools-dir`),
outside the repository, checks a binary already there, and writes the
version line and the SHA-256s to `$RECANT_TOOLS/smt-versions.txt`. The
crate reads the pin file too, so the version is written once:
`solver::Z3::from_env` checks the binary's SHA-256 and `--version` line
against it before any query runs, and rejects any other binary. Each query runs under `nice -n 19` with Z3's
hard time limit `-T:` and memory limit `-memory:` (`solver::TIMEOUT_SECS`,
`solver::MEMORY_MB`). The queries are SMT-LIB2
text on Z3's standard input; there is no Z3 library binding.

## The R-MIR encoding (`rmir`)

Each store variable is a 32-bit bit-vector. The operators are read from
their definitions (core.bend `eval` and `apply`), not from the
interpreter's code, so the interpreter checks the encoding. The blocks of
a procedure are visited in control-flow order, each with a guard: the
condition under which a run reaches it. An `if` fork splits the guard on
its condition; the join merges the two arms' words with `ite`, and its
exit assertion stops the run (`SAssert`) unless it is true exactly after
the true arm. A `call` inlines the callee, an `uncall` the callee's
inverse (`recant_mir::invert::proc`), as the interpreter runs them; a
callee's stops are the caller's under the call's guard. A product with a
factor that is 0 or 1 (a compare, a logical not, or a word known to hold
one) is a choice, `ite(factor = 1, other, 0)`: the same word without a
multiplier.

**Refused, never unrolled.** A loop, or a recursive call, gives
`EncodeError::Loop` or `EncodeError::Recursion`. Fuel is not modelled: an
encoded run is a run with at least `Run::fuel` fuel (one unit per call
level, which a loop-free run needs exactly). `SCheck` cannot happen on a
checked module (core law L3), so the encoder takes `wf::Checked` modules
only.

## The LLVM encoding (`llvm_ir`, `llvm_bv`)

The lift certificate compares the lifted program with the LLVM function it
came from, so the LLVM side shares no code with the lifter: its own reader
of rustc's IR text, and its own meaning of each instruction, after the
LLVM Language Reference. A value is a bit-vector of its own width (`i1`,
`i8`, `i16`, `i32`) with a poison flag; the lifter instead holds every
value zero-extended in a 32-bit word and ignores the flags.

- **Poison.** An instruction is poison when an operand is; when `nuw` or
  `nsw` overflows (`add sub mul shl trunc`); when `exact` drops a set bit;
  when `disjoint` operands share a bit; on `nneg` of a negative word; when
  `samesign` operands differ in sign; on a shift by the width or more; and
  outside a `range` attribute. `select` is poison when its condition or
  the chosen operand is.
- **Preconditions.** A branch on poison and a false or poison
  `llvm.assume` are undefined behaviour, and a parameter outside its
  `range` breaks the caller's promise. On such inputs LLVM allows any
  behaviour, so the lifted program may do anything there. Each condition
  is a named assertion `pre_*` in the query: `pre_branch_<n>`,
  `pre_assume_<n>`, `pre_range_p<i>`. Nothing else is assumed. A poison
  result is not undefined behaviour: it waives only the `out` word (any
  word refines poison), never the end of the run, the inputs or the
  ancillas. Parameters must be
  `noundef` (rustc marks every integer parameter so); others are refused.
- **Refinement choices.** `undef` reads as 0, and `freeze` of poison gives
  the bits its operand computes with poison ignored (wrapped arithmetic,
  0 for an oversized shift). Both are values LLVM allows, so a program
  equal to this reading refines the function.
- A cycle in the control flow (a loop) is refused, as in R-MIR.

## Certificates (`cert`)

A certificate is an SMT-LIB2 query with two `(check-sat)`s: the premises
alone, which must be `sat` (else the claim would hold vacuously,
`Outcome::Vacuous`), then, after a `(reset)`, the premises with the
negated claim, whose `unsat` proves the claim. The reset makes each check
a fresh solve: Z3's incremental mode was about four times slower on the
largest query.

- **`invert`**, for each procedure (the table and `main`), with the store
  `x` free: if the forward run from `x` ends, the inverse run from its end
  ends with `x`; and if the inverse run from `x` ends, the forward run
  from its end ends with `x` (`inverse_fails` negates both). The premise
  is that both first runs can end (`both_runs_can_end`).
- **`lift`**, for each lifted function: the start store is the lifter's
  (the LLVM parameters zero-extended, `out` and every ancilla 0), the
  `pre_*` preconditions hold, and the forward run does not end with the
  inputs unchanged, every ancilla 0 and, unless the result is poison, the
  LLVM result in `out` (`lift_differs`). The parameter and result widths
  must be the lifted program's.

`cert::prove` asks the solver twice at most. Every product is `(mulW a b)`, a
function the script defines as `bvmul`; the abstract form declares these
functions uninterpreted (`QF_UFBV`), so the solver knows only that equal
operands give equal products. Every model of the exact query is a model of
the abstract one, so an abstract `unsat` proves the claim, without the
multiplier circuits (the exact `lift` query of `ops_signed` reaches the
time limit; its abstract form is proved). The abstract premises are
weaker than the exact ones, so after an abstract proof the exact premises
alone must still be `sat`. Otherwise (the abstract claim fails, or the
solver gives `unknown` or `timeout`) the exact query decides; on `sat` it
is run again with `(get-value)` on the inputs, for the counterexample.
`cert::write` keeps the query that got `sat, unsat` and ends it with the
line `; answers of z3 <version>: sat, unsat`; `cert::recheck` runs a kept
file again and requires the same answers.

**Made at test time, never committed.** The certificates come from the
examples and from the IR that the toolchain's rustc emits for
`crates/recant-lift-kernels` when the tests run (the lifter's own command,
`crates/recant-lift/tests/support/ir.rs`), so they are kept in cargo's
temporary directory for the tests (`target/tmp/certs-*`, removed when the
test passes), not in the repository.

## Tests

`tests/certs` is one test binary. The tests that run the solver are
`#[ignore]`; run them with
`cargo test -p recant-smt --test certs -- --ignored --nocapture` once
`scripts/smt/setup.sh` has fetched Z3.

- `refused` (no solver): every procedure of spec/lang/examples encodes, or
  is refused for a loop or for recursion exactly when its source syntax
  has a `from` loop or a cycle of calls; every function of the fixture
  that lifts encodes, or is refused for a loop exactly when its LLVM IR
  has a control-flow cycle. Each lift query has the same text when built
  twice (no hash order leaks into it).
- `encoder`: the R-MIR encoding against `recant_mir::interp` on every
  encodable procedure of the examples and of the lifted fixture, forward
  and backward, on the run lines' starts and deterministic words (whether
  the run ends, and the end store); the LLVM encoding against native
  execution of six fixture functions of every width.
- `proofs`: the `invert` certificate of every encodable procedure of the
  examples and of every lifted function, and the `lift` certificate of
  every lifted function whose IR is loop-free; each proved, kept and
  rechecked, with its time and size printed. The preconditions exclude no
  input: every `pre_*` but the ranges follows from the ranges, and the
  result is never poison under them, on every lifted function. Negative controls on the same real code: the LLVM
  `qr_a` against the lifted `qr_b`, and the quarter round as its own
  inverse, are refuted, and the interpreter and native execution confirm
  each counterexample.

**Mutation check.** A wrong rewrite in the real inverter or lifter makes
its certificate fail with a counterexample. This is shown by mutant runs
(patch the pass, run the `proofs` test, revert), recorded on the issue,
not by a fault hook in the passes: a hook in production code to make them
wrong on purpose would be test-only code in a real pass.

## Open design points

1. **LLVM rules without a real program.** The readings of `llvm.assume`,
   `freeze`, `undef` and `poison` operands, `samesign`, `exact`,
   `trunc nuw/nsw`, `range` on parameters and intrinsic arguments, and
   several `ret`s were checked against the LLVM Language Reference by
   hand; no loop-free lifted function of the fixture uses them yet.
2. **Loops and recursion** are refused. Bounded unrolling, or loop
   invariants (core.bend's loop laws), are a later slice; so the loop
   kernels (`qr_rounds_a`, `ops_loop`, `ops_loops`) and the loop examples
   have no certificate yet.
3. **Per-pass certificates** for the other passes (`lower`, the backend)
   wait for those passes to have a form the encoder reads on both sides.
4. **Product abstraction** works when both sides multiply the same words;
   a pass that rewrites products (strength reduction) would need the exact
   query, with its multiplier circuits.
