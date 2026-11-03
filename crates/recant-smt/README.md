# recant-smt: SMT certificates, slices 1 to 3

recant-smt (issues #137, #139 and #144, part of #12) proves with an SMT solver
that three real transformations keep the meaning of real programs: the
R-MIR inverter (`recant_mir::invert`), the LLVM-IR lifter
(`crates/recant-lift`) and the backend (`crates/recant-backend`, R-MIR to
PISA-T). This file is the crate's documentation (the crate root includes
it).

| Module | Role |
|---|---|
| `smtlib` | SMT-LIB2 text: scripts and bit-vector terms (`QF_BV`) |
| `rmir`, `rmir_word` | The encoding of loop-free R-MIR, calls inlined; its words and operators |
| `rmir_block` | One R-MIR block, its calls given by a strategy (the simulation certificates) |
| `llvm_ir`, `llvm_line` | A reader of rustc's scalar LLVM IR, apart from the lifter's |
| `llvm_bv`, `llvm_ops` | The meaning of that IR, poison and undefined behaviour included |
| `pisa`, `pisa_step`, `pisa_word` | The encoding of PISA-T v0.1 runs: paths, one instruction, words |
| `pisa_decode` | The PISA-T encoding, read from `spec/isa/isa.bend` |
| `pisa_hook`, `pisa_merge` | Hooks into a path run (cut points, call summaries); the merged machine of stopped paths |
| `cert` | The certificates: build, prove, keep, recheck |
| `backend_cert` | The backend certificates |
| `sim_invert` | The `invert` certificate by simulation, loops and recursion included |
| `sim_backend`, `sim_relation`, `sim_call` | The backend certificate by simulation: the segments, the relation the backend states, the call sites |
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
multiplier. An update that undoes the one that defined its source word
(`+=` and `-=`, `^=` twice, `rotl=` and `rotr=`, with the same operand
term) gives back the word before it. The table of these pairs is the
encoder's own (`rmir_word`), not the inverter's, so a wrong inverter
cannot make its certificate fold. They are identities of 32-bit words
(the `folds` test proves each with Z3), so the terms keep their meaning, and an inverse block folds back
to the words it started from. Without this, the mirrored loop body of
`qr_rounds_a` (two quarter rounds) reached the time limit.

**Refused, never unrolled.** A loop, or a recursive call, gives
`EncodeError::Loop` or `EncodeError::Recursion`. Fuel is not modelled: an
encoded run is a run with at least `Run::fuel` fuel (one unit per call
level, which a loop-free run needs exactly). `SCheck` cannot happen on a
checked module (core law L3), so the encoder takes `wf::Checked` modules
only. Loops and recursion have the simulation certificates below.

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

## The PISA-T encoding (`pisa`)

The backend certificates compare a compiled program with its R-MIR source,
so the PISA-T side shares no code with `recant-emu` or `recant-backend`.

- **Decoding.** The program is the backend's assembled words. They are
  decoded with the encoding read from the spec at run time
  (`pisa_decode`): `spec/isa/isa.bend`'s `encode` gives each
  constructor's opcode number and field helper, and the helpers' `wcat`
  bodies give the bit positions. The opcode table is written once, in the
  spec. A word that is not the canonical encoding of its constructor is
  `IIllegal`, as the spec's `decode` has it.
- **Meaning.** Each instruction's forward and backward step is read from
  `isa.bend` (`guard`, `apply`, `unapply`, `fwd`, `bwd`, `br_from`,
  `come_from`), with the checks in the spec's order (`TCome`, `TZero`,
  `TAlias`, `TMem`) and a stop leaving the machine as before the step.
- **Paths.** A run is a set of paths: each a machine under a guard. PC
  and BR are known numbers; registers and data words are constants or
  terms. A branch on a term splits a path; a come-from's check is a
  condition. Paths at the same PC with the same BR and the same calls in
  progress are joined, their words merged with `ite`, so an `if` costs two
  paths up to its join. The earliest path runs first (the call sites in
  progress, then the PC; backward, the highest PC first), so the arms of a
  branch meet. The order only decides which paths meet; the encoding is
  exact either way.
- **Constants fold.** The words the control flow reads (BR, the link
  register r31, the stack pointer r30, the immediates) stay constants, so
  the `SWAPBR` calling convention (R-CALL) runs with known offsets. A
  `SWAPBR` of a term is refused.
- **The stack** is the data memory: a map from constant addresses to
  words, the rest 0. This is exact, not a bound: the backend's r30 starts at
  0 and changes only by `ADDI` immediates, so every address is a constant,
  checked against the memory size (`TMem`). A data address that depends on
  the start store is refused (SMT arrays would be needed there; the
  backend never makes one).
- **Not modelled**, refused when a run reaches one: the park instructions
  and the horizons (the backend emits neither). The park flags are 0 and
  stay 0, and the 32 registers exist, so `TReg` and `TPark` cannot
  happen. A run of more than `pisa::MAX_STEPS` steps or `pisa::MAX_PATHS`
  paths at once is refused.
- **Products.** `MAC` is `(mul32 a b)`, so the product abstraction below
  applies. A `MAC` by a word known to be 0 or 1 (`SLTUX` into a zero
  register) is the choice `ite(flag, other, 0)`, as the R-MIR encoding
  writes a product by a compare.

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

- **`backend`** and **`backend-back`**, for each program the backend
  compiles from a procedure that the R-MIR encoder takes. Their claims are
  stated once, in the documentation of `backend_cert::backend` and
  `backend_cert::backend_back` (the same text heads each query): the
  forward run equals the R-MIR run (the end store at `main`'s `HALT`,
  everything else 0; a false assertion is a `TCome` on a `CBNZ` on the
  condition register), and the backward run from every forward stop gives
  back the start machine. The end and the assertion are read as
  `recant_backend::exec` reads them: `main`'s `HALT` is the index
  `Compiled::load` starts a backward run at, and the condition register is
  `regs::Layout::cond`.

The interface of the backend claims, the home of each variable (a register,
or a data word of the frame when the backend spills), comes from
`recant_backend::regs::Layout::home`, through `Compiled::layout`, so it is
written once. The start machine holds the store in the homes; the end must
hold the end store there, and every other register and data word (the
temporary slots included) must be 0.

The PISA-T word encoding folds steps that undo earlier ones
(`pisa_word`): the same term is defined once, and (x + y) − y, (x ^ y) ^ y,
−(−x), a rotation back and the `NEG; MAC; NEG` inverse of `MAC` give back
the earlier word. These are identities mod 2^32, so the terms keep their
meaning. A register that code uncomputes is then the constant 0 again, so
a compare computed into it later keeps its 0-or-1 flag, and a product by
it stays a choice (`ite`), as on the R-MIR side. `v <ᵤ 1` is written
`v = 0`, or `a = k` when `v` is `a ^ k`: the source's `==`, as the R-MIR
encoding writes it. Without these, the spilled programs' leftover terms
turned the products of `ops_funnel` into real multiplications, and its
query timed out.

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

## Simulation certificates (slice 3)

The certificates for loops and recursion are translation validation with
a simulation relation. Each code has cut points; a relation links the
source state and the image state at each one; the solver proves that
every segment between two cut points keeps the relation. The cut points
and the relation come from the pass's own data, never from heuristics.
A bounded unroll is not used. The composition (a run is a chain of
segments, and calls nest) is the argument below, not a solver result.

- **`invert-sim`** (`sim_invert::invert`), for every procedure: the image
  is the inverse, `recant_mir::invert::proc`, which has the same labels
  (each block's head and tail swapped). The cut points are the labels, so
  each segment is one block. The relation at label `L` is identity: the
  run of the procedure at `L` with words `w` is related to the run of the
  inverse at `L` with `w`. For every block, from free words and a free
  entry: if the block runs (its entry assertion holds and its calls
  end), the mirrored block runs from where it leaves and leaves where it
  was entered, with the words it was entered with. The same with the two
  swapped. `sim_invert::mirror` takes any label map; slice 3 uses the
  inverter's.
- **`backend-sim`** (`sim_backend::backend`), for every compiled program:
  the image is the PISA-T code of each target (`main`, `pI`, `pI_inv`).
  The relation comes from `Compiled::layout` (the homes) and the asm
  labels (`sim_relation::Relation::of`): `recant_backend::Target::body`
  marks where each block's own code starts, after its head's come-from
  and the clearing of the condition register. These are the cut points.
  At each, the machine holds the block's entry words in the homes, BR is
  0, r30, r31 and the stack hold what the code's entry left there (read
  from the entry segment's run, then checked at every cut), and every
  other register and data word is 0. A segment is a block's body and
  tail and the head of the next block, on both sides; a false entry
  assertion must be a `TCome` on a `CBNZ` on the condition register.
  The end of `main` is its `HALT`, clean, as in slice 2.

**Calls, by induction over depth.** A call is cut at its site. A
procedure's code is proved from its entry, after the entry `SWAPBR`
(`c + 1`), with a free link `L` in r31 and a free stack base in r30 (at
least the frame, below the memory's end), to its return `SWAPBR` (`e`):
the end words in the homes, r30 back at the base, the stack above it 0,
and `(c - e) - L` in r31, as R-CALL has it. A call site checks the
callee's entry relation on the machine (an obligation of the segment) and
assumes the exit relation (`sim_call`). For `invert-sim`, a call in the
mirrored block that undoes a call of the first block (the same
procedure, the other direction, on the words that call gave) ends with
that call's words in; any other call is free. This uses that `uncall q`
runs `q` backward, which the interpreter defines as the forward run of
`recant_mir::invert::proc(q)` (`recant_mir::interp`), the code the
certificate of `q`'s inverse is about. Each certificate proves
the claim it assumes, so the claim holds at every depth: a callee is a
strict part of a finished run (and runs with one unit of fuel less).

**The free stack base** (`pisa::Stack`). The PISA-T encoding keeps every
address a constant. For a procedure proved at every depth, r30 holds an
offset from a free base, and the words at base + k are a separate map.
The stack pointer may only move by `ADDI` and address `EXCH`/`MXOR`; a
word at or below the base (the callers'), or an absolute address above
the frame (which may meet the stack), is refused. A stack word past the
memory is a `TMem` stop under the condition base + k ≥ memory size.
The claim takes it as a full stack only for k ≤ `regs::LINK_WORDS` (the
backend's one statement of an activation's stack words). Each call site
fixes the callee's base: at a call of `main`, r30 must be
`Layout::stack_start` (the backend's one statement of where the stack
starts, past the frame); at a call of a procedure, r30 must be its own
base + `LINK_WORDS`.

**Stack capacity.** So the activation of the d-th nested call of a
procedure that calls keeps its link at `stack_start` + d × `LINK_WORDS`.
A code without call sites takes no stack word: it may not stop with
`TMem` at all. The claim allows a `TMem` stop only where a calling
activation's link word is past the memory, in the activation itself or
in a callee at any depth (a callee's own certificate allows it on the
same terms). The certificate also requires that the memory ends exactly
`regs::DATA_WORDS` words after `stack_start` (else it is refuted). With
`LINK_WORDS` = 1, a run therefore stops with `TMem` only when it needs
more than `DATA_WORDS` − 1 (4095) nested active calls of procedures that
call. The certificate does not bound the depth an R-MIR run needs.

**Fuel, budget and nontermination.** Each claim is about runs that end
(or stop with `SAssert`); a run that runs out of fuel or budget, or never
ends, is outside it. This agrees with the interpreter:

- `backend-sim` is partial correctness. The R-MIR side has no fuel or
  budget: a run that ends or stops with `SAssert` with some fuel and
  budget does the same without them (fuel and budget only add `SFuel`
  stops). So: when the interpreter's run ends, the PISA-T run halts with
  the same store, or stops with `TMem` as above; when the interpreter's
  run stops with `SAssert`, the PISA-T run stops with `TCome`, or with
  that `TMem`. A segment whose callee does not end claims nothing. When
  the interpreter's run does not end with any fuel, the certificate says
  nothing about the PISA-T run: not that it stops, nor what it does. It
  never shows by itself that a PISA-T run ends.
- `invert-sim`: when the forward run ends with fuel `f` and budget `b`,
  the inverse run from its end ends with `f` and `b` too. The solver
  proves the words and labels. Fuel and budget follow from the structure,
  which `sim_invert` checks in code: the mirrored block of every link has
  the same labels and the same region. So the inverse run passes the same
  labels in reverse: it enters the same loops at the same depth, returns
  to each loop's top as often, and makes the same calls at the same fuel.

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
- `pisa` (the first test needs no solver): the decoder read from the spec
  against `recant_emu::encoding::decode`, constructor and fields, on every
  word of every compiled program and on 64 words of every opcode, as
  they are (reserved bits set) and as the emulator encodes them again; all
  34 constructors occur. The PISA-T encoding against `recant-emu` on
  every compiled program, forward from index 0 and backward from
  `main_halt`, on the run lines' starts and deterministic words. The
  solver's values of the encoded run (why and where it stops, BR, every
  register and every data word) must be the emulator's. Each start runs
  again with one register other than the variables set (in turn the
  condition register, r31, r30, a temporary): the real loop-free programs
  never fail an assertion from a clean start except `assert_call.rc`
  (written for this), and these starts reach more `TCome` stops in both
  directions.
- `constant` (no solver): the PISA-T encoding against `recant-emu` from
  constant machines, on every example procedure the backend compiles and
  every lifted function (`SPILLED_LIFTED` of them spilled, in
  `tests/certs/support.rs`), loops and recursion
  included (a run from a constant machine has one
  path, so the encoding runs it exactly). The stop, PC, BR, all registers
  and the whole data memory must be the emulator's. Each start runs as the
  backend loads it, and with r30 two words below the end of the data
  memory, with r31 set, and with BR set, so the stack (`EXCH` with data on
  it, `TMem`) and wrong jumps (`TPc`) are reached. A run the emulator does
  not stop within 20,000 steps is not compared.
- `backend`: every program slice 1's R-MIR encoder takes is compiled (the
  backend refuses none), and its queries have the same text when built
  twice (no solver); every lifted function, loops included, runs on
  `recant-emu` as on the interpreter, both ways (no solver); the `backend` and `backend-back` certificates of every compiled
  one, proved, kept and rechecked. `assert_call.rc main` can fail its
  assertion, so its `backend` certificate uses the `SAssert` half of the
  claim. A refuted one fails with what the
  emulator and the interpreter do on the counterexample. Negative control:
  the compiled ChaCha quarter round against the R-MIR of its inverse is
  refuted, and the emulator and the interpreter confirm it.
- `words`: the folding of the PISA-T word encoding against plain terms.
  Each case builds a word through `pisa_word::Words` from symbolic inputs
  and the same word as a plain term, one operation per step. Every rule
  folds (no solver), and Z3 proves every folded word equal to its plain
  term; so do the near misses (operands swapped, `a − b` against `b − a`,
  the outer `NEG` dropped, another constant or rotation amount), whether
  they fold or not.
- `folds`: the folding of the R-MIR word encoding against plain terms,
  as `words` does for PISA-T. Each case is a real program; every rule
  folds to the start word (no solver), and Z3 proves every encoded word
  equal to its plain term, the near misses included (the same operator
  twice, another operand or amount, an operand changed in between).
- `sim`: the simulation certificates. Every one is built for every
  procedure (`invert-sim`) and every compiled program (`backend-sim`),
  with the same text when built twice (no solver); each is proved, kept
  and rechecked. Among them are the procedures with a loop or recursion
  that slice 1 refuses (`support::EXAMPLE_LOOPS` and
  `support::LIFTED_LOOPS`). Near misses of the relation checkers must be
  refuted: two homes swapped (`sum_loop.rc`), a loop top's and a return
  part's starts swapped (`nested_loops.rc`), a recursive procedure's exit
  one instruction early (`fibonacci.rc`); and wrong inverses of real
  procedures, which the interpreter confirms: the loop body's `+=` not
  inverted (`sum_loop.rc`), the recursive call not inverted (so a call
  would be matched with a call, `fibonacci.rc`). A label map that swaps
  the two loops of `nested_loops.rc` is refused as not a mirror.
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

**Mutation check.** A wrong rewrite in the real inverter, lifter or backend makes
its certificate fail with a counterexample. This is shown by mutant runs
(patch the pass, run the `proofs`, `backend` or `sim` test, revert),
recorded on the issue, not by a fault hook in the passes: a hook in
production code to make them wrong on purpose would be test-only code in
a real pass.

## Open design points

1. **LLVM rules without a real program.** The readings of `llvm.assume`,
   `freeze`, `undef` and `poison` operands, `samesign`, `exact`,
   `trunc nuw/nsw`, `range` on parameters and intrinsic arguments, and
   several `ret`s were checked against the LLVM Language Reference by
   hand; no loop-free lifted function of the fixture uses them yet.
2. **Loops and recursion** have `invert-sim` and `backend-sim` (slice
   3). Not covered:
   - `lift` of the loop kernels (`qr_rounds_a`, `ops_loop`, `ops_loops`).
     The relation at a loop header links the LLVM phis to the lifted
     loop's variables. The lifter does not state it: `Lifted::roles` gives
     each ancilla's role, but not the LLVM value it holds at a header, nor
     which Bennett ancillas are already computed there. The checker would
     have to infer it, which the method forbids. The LLVM encoding also
     has no segment form (from a header with free phis, to the next
     header). The uncompute half `inv(C)` would be a mirror
     (`sim_invert::mirror`, with the label map of `C` to `inv(C)`).
   - `backend-back` of programs with loops or recursion: the backward
     PISA-T run against the inverse is not cut into segments yet.
   - The composition of the segments (a run is a chain of them, calls
     nest) is the argument in the section above, not a solver result.
3. **Per-pass certificates** for `lower` wait for it to have a form the
   encoder reads on both sides.
4. **Product abstraction** works when both sides multiply the same words;
   a pass that rewrites products (strength reduction) would need the exact
   query, with its multiplier circuits.
5. **Spilled programs.** Since #141 the backend spills, so every program
   the R-MIR encoder takes has both backend certificates. The frame is data
   memory at constant addresses, which the encoding models exactly. Only
   one certified spilled program calls: `spill_call.rc main` (main calls
   step, which saves its link on the stack above the frame). It is the one
   certificate that covers the frame against the stack: with `main`'s
   stack pointer one word short, the link shares v29's word, and the
   encoder refuses the program (a `SWAPBR` of a word that depends on the
   start store) rather than refuting its claim. The lifted functions do not
   call. The generated programs with spilled variables
   (`recant-backend/tests/emulator.rs`) check calls and recursion on the
   emulator only.
6. **The backward run as a function.** `backend-back` states that the
   backward run undoes the forward run. With `backend` and the `invert`
   certificate it gives that the backward run from the end machine of a
   forward run that ends equals the R-MIR backward run. From any other
   clean machine at `main_halt`, the backward run is not certified: that
   would be a third certificate, with the backward R-MIR run.
