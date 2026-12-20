# recant-smt: SMT certificates, slices 1 to 5, and the rewrite and rule certificates

recant-smt (issues #137, #139, #144, #146 and #148, part of #12) proves with an SMT
solver that four real transformations keep the meaning of real programs:
the R-MIR inverter (`recant_mir::invert`), the LLVM-IR lifter
(`crates/recant-lift`), the backend (`crates/recant-backend`, R-MIR to
PISA-T) and the lowering (`recant_mir::lower`, checked against the core.bend
terms of the same program, the semantics of record). The `rewrite`
certificate (issue #150) proves the rewrites of `crates/recant-opt`'s
passes (the linear regions, and the e-graph over update operands of
issue #152), and the `rule` certificate proves each rewrite rule of the
e-graph. This file is the crate's documentation (the crate root includes
it).

| Module | Role |
|---|---|
| `smtlib` | SMT-LIB2 text: scripts and bit-vector terms (`QF_BV`) |
| `mul_lemmas` | Ground 32-bit product lemmas (`0` and powers of two `2^k` as `bvshl`, #596) proved in `QF_BV` in the same solver run when plain `abstract_products` leaves a `mul32` claim undecided |
| `rmir`, `rmir_word`, `rmir_call` | The encoding of loop-free R-MIR, calls inlined (`rmir_call`); its words and operators; each run's branch guards on every path (`Run::branches`, #500) |
| `rmir_segment` | A segment of a procedure up to cut labels, for `lift-sim` |
| `rmir_state` | R-MIR's park flags and data memory: each memory and flag instruction (#323) |
| `machine` | The names of both sides' claims: stop codes, park flags, memory, `msize` |
| `rmir_block` | One R-MIR block, its calls given by a strategy (the simulation certificates) |
| `llvm_ir`, `llvm_line`, `llvm_panic` | A reader of rustc's scalar LLVM IR, apart from the lifter's (guarded panics: `llvm_panic`) |
| `llvm_bv`, `llvm_ops` | The meaning of that IR's values, poison and undefined behaviour included |
| `llvm_walk` | Its control flow: the whole function, or a segment between cut points |
| `llvm_unroll` | The checker's own unrolling of the loops the lifter states it unrolled |
| `pisa`, `pisa_step`, `pisa_word`, `pisa_stack` | The encoding of PISA-T v0.1 runs: paths, one instruction, words, the stack above a free base |
| `pisa_decode` | The PISA-T encoding, read from `spec/isa/isa.bend` |
| `pisa_state` | PISA-T's park flags and the program's data memory (an SMT array): the operand check, the park instructions and `BURN`, a term address (#332) |
| `pisa_hook`, `pisa_merge` | Hooks into a path run (cut points, call summaries); the merged machine of stopped paths |
| `cert` | The certificates: build, prove (each query once, with one short limit) |
| `cert_cache`, `cert_cache_entry`, `cert_cache_audit`, `sha256` | The certificate cache: the whole output of every solver run (answers and models) kept under the tools directory, by the SHA-256 of the query, the pin, the limit and the checker version; the entry's text form; its audit run |
| `cert_par` | Proving at once (#194): many certificates, or one certificate's lemmas, on helper threads bounded per process; one solver run per query at a time |
| `cert_split` | A near miss one check each (#196): a query that checks each claim alone split into one query per claim, decided at once, exact form first, read in order; and a certificate of two checks, lemmas included, by its claim's parts (#456), each part also by cases of Boolean terms (#500) |
| `backend_cert` | The backend certificates |
| `backend_machine` | Their claims on the memory, the park flags and the stop codes, for a program that uses them (#332) |
| `backend_rules`, `backend_struct`, `backend_terms`, `backend_terms_bits`, `backend_flow`, `backend_rename`, `backend_consts`, `backend_place`, `pisa_operands` | The structural backend check (#170, #176): the lowering-rule and flow lemmas, the per-program check against the backend's recorded rule and flow instances, its normal-form terms and their possible-bit masks (#751); each instance renamed to its rule's canonical lemma (#214), with the spec's register fields, and a general rule's immediate free (#237); each placed pair moved to its canonical placement (#216), and a placed instance's words and path ends (`backend_place::words`, `reach`, #235) |
| `sim_invert`, `sim_invert_calls` | The `invert` certificate by simulation, loops and recursion included; its call summaries, with flags and memory (#332) |
| `sim_backend`, `sim_relation`, `sim_call` | The backend certificates by simulation: the segments, the relation the backend states, the call sites |
| `sim_forward`, `sim_back`, `sim_jumps` | A backend segment's forward claim, and its backward claim; the branch pairs' paths, stops included, run by their flow lemmas both ways |
| `lift_rules`, `lift_struct`, `lift_struct_path`, `lift_struct_match`, `lift_struct_region`, `lift_cfg` | The structural lift check (#178): the lifter-rule lemmas, the check of a loop-free lifted program against this crate's LLVM reading (its parts: `lift_struct`'s module doc), its own post-dominators and `inv` |
| `lift_struct_widths` | The structural check's first pass (#572): each use at its definition's width, each phi's entries its block's edges |
| `lift_shift` | A shift by a value's step form (#367): the rule table's steps, the word of the value after them for its lift-rule lemma, and its structural match |
| `lift_div` | The division chain (#158, #366): the checker's own composition of the step templates, and its step, floor and end lemmas on the Euclid reading; a division by a constant's one lemma |
| `sim_lift`, `lift_split` | The `lift` certificate by simulation; a lifted `main` cut into its compute and uncompute halves |
| `sim_lift_mem` | The data memory of `lift-sim`: one memory with run-time loads, the memory at each cut with run-time stores |
| `lift_store`, `lift_rmw` | Run-time stores in the structural lift check: the fill, the store template with its store, history and bound lemmas, the copies (#403); the read-modify-write form with no history word and its lemma (#432) |
| `llvm_mem`, `lift_mem`, `lift_mem_shape` | The checker's reading of arrays passed by reference; the `lift-mem` certificate of the moves through the data memory and its inline/store-through shape check (#360, #679, #685) |
| `lift_mem_opt` | The `lift-mem-opt` certificate: a candidate (optimized) wrapped module against the scalar reading on the wrapped layout (#705) |
| `llvm_lex` | LLVM's lexer of one line, each token printed and as a shape; names `[-$._A-Za-z0-9]` only; total over any text (#503, #509) |
| `llvm_gate`, `llvm_gate_define`, `llvm_gate_int`, `llvm_gate_mem`, `llvm_gate_flow` | The allow list of every function the checker reads: each line one production of the line shapes rustc writes in the real functions, whole, and LLVM's printing of its tokens; written apart from the lifter's `gate` (#503, #509) |
| `llvm_gate_text` | The module's text before any reading: its bytes, its strings, its line kinds, one rustc data layout of one target and at most one triple, that target's (#509, #511), one definition per name (#509) |
| `llvm_gate_module` | The module lines a function depends on: each table's and panic-argument's global definition (#509, #584); written apart from the lifter's `gate_module` |
| `llvm_gate_decl` | Each `@llvm.*` intrinsic, `@rust_eh_personality`, and panic `declare` a function depends on, and each `attributes #N` group and owner rule (#509, #577, #583); written apart from the lifter's `gate_decl` |
| `llvm_gate_meta`, `llvm_gate_meta_di`, `llvm_gate_meta_nodes` | Metadata attachments on `define`, globals, and body lines, `[distinct ]!{...}` tuples, all 17 `!DI*` node schemas, and transitive `!N` definitions (#582, #594); written apart from the lifter's `gate_meta`, `gate_meta_di`, and `gate_meta_nodes` |
| `llvm_gate_names` | The type of each local name (#566) and the monotonic slot order of numbered values and labels (#578): defined once in its function, used only at the type of its definition (a label where a block goes); written apart from the lifter's `gate_names` |
| `llvm_gate_phi` | Each `phi`'s incoming entries against its block's predecessors (#578): one entry per branch edge into the block, none in the entry block, and matching values on duplicate edges from one block; written apart from the lifter's `gate_phi` |
| `llvm_target` | The checker's targets (#511), apart from the lifter's: x86-64 and RV32IM, a module's target from its one layout line (a triple, when there is one, the same target's), and from it the `usize` type of a slice length, a panic's index, a `getelementptr` index and a copy's length and intrinsic; both little-endian |
| `llvm_gate_call`, `llvm_inline` | A `call void` of a function of the module (#766): its one production, and the inliner that replaces it with the callee's lines before any reading, apart from the lifter's `gate_call` and `inline` |
| `llvm_gate_scall`, `llvm_scall`, `lift_call`, `rmir_scall` | A pure scalar call of a function of the module (#1026), apart from the lifter's `gate_scall` and `scall`: its production, its reading (each call against its callee's `define`, every callee read once, a recursive call refused by name, `Func::callees`), `lift-struct`'s check of the store, of each procedure (the callee's compute half) and each site with each callee's own lift checked, and the whole-run `lift`'s site run as its effect, the callee's function uninterpreted on both sides |
| `llvm_fixed`, `llvm_fixed_walk`, `llvm_fixed_step`, `llvm_fixed_ins`, `llvm_fixed_mem` | Fixed arrays walked on their constants (#1031), apart from the lifter's `fixed`: the same rules (which functions, the walk on known values, branches on data walked to their join, bytes forwarded, final stores), its own parse of each line before the walk, its own post-dominators and byte map; the two texts equal byte for byte (`llvm_fixed::walked`, `tests/certs/aes_round_expand.rs`; #1025 whole `aes128::encrypt_block`: `i1` call arguments, a `select` arm `undef`, pointers into one array compared, a copy of caller bytes not read yet, `tests/certs/aes_encrypt.rs`). `lift-mem`'s shape takes a wrapped program whose procedures but `main` are the scalar program's (the callees, which touch no array) |
| `llvm_gate_touched` | #503's narrower shapes, for a function `llvm_alloca` rewrites |
| `llvm_tail` | A line's tail as LLVM's grammar reads it: the comment cut outside quoted strings, attachments alone after the instruction, else the line refused (#503) |
| `llvm_names` | The names a function defines in LLVM's one local namespace (parameters, labels, values; `\XX` escapes decoded): no name twice (#503) |
| `llvm_alloca` | Local arrays (`alloca`) at constant offsets, their words read only in the block that set them, and `llvm.memcpy` of whole 32-bit words: the function's lines rewritten before they are read, apart from the lifter's `local` (#503) |
| `llvm_div_bound` | Dividend bounds in definition order (#797) |
| `llvm_slice` | Read-only slice parameters (`&[T]`) at an external capacity: the 64-bit length precondition first, the bounded `i64` check, and the slice load bound lemma (#471) |
| `llvm_low64`, `lift_rules64` | Low-word `i64` values (#488): the form on this crate's own reading (`zext` to `i64`, `shl i64`, `trunc` from `i64`; no loop, no array), each 64-bit value's fact (below a bound, or its low word), and the lift-rule lemma of an instruction with a 64-bit value |
| `llvm_two64`, `llvm_two64_groups`, `llvm_two64_div`, `lift_two64`, `lift_two64_mul`, `lift_two64_div` | Two-word `i64` values (#496; the division by a constant, #498): the form on this crate's own reading (each `i64` value as its low and high words, each 64-bit instruction as a group of 32-bit instructions), the lemma of each group against the 64-bit reading, and the proof plan of the 64-bit product |
| `core_terms`, `core_terms_read`, `core_terms_wf` | The core.bend terms `recant_syntax::lower` writes: their forms, the reader of their text, their `wf` check |
| `core_word` | The core terms' words in QF_BV, from core.bend |
| `core_exec`, `core_seg` | core.bend's `exec` in QF_BV (fuel, budget and stops); a term cut at its `if`s and loops, one segment |
| `core_state` | core.bend's park flags and data memory: the straight-line statements (#323) |
| `lower_cert`, `sim_lower`, `sim_lower_calls` | The `lower` certificates: loop-free procedures whole, every procedure by simulation; its call sites |
| `lower_pairing` | The labels the lowering states for each `if` and loop, and the check the fuel argument needs |
| `rewrite_cert` | The `rewrite` certificate: a rewritten block against the block it replaces |
| `rewrite_cert_park` | The `rewrite` certificate of a module that parks: flags and memory, forward and backward (#1049) |
| `rule_cert` | The `rule` certificate: a rewrite rule of the e-graph is an identity of words under its conditions |
| `solver` | The pinned Z3 binary, run with time and memory limits |
| `model` | Reading the solver's answers and models (bit-vector values up to 128 bits, #500) |

## The solver

Z3, a release binary pinned in `scripts/smt/z3.pin` (version, glibc
build, SHA-256 of the zip and of the unpacked binary). `scripts/smt/setup.sh` downloads it to
`$RECANT_TOOLS/z3-<version>/bin/z3` (default in `config/tools-dir`),
outside the repository, checks a binary already there, and writes the
version line and the SHA-256s to `$RECANT_TOOLS/smt-versions.txt`. The
crate reads the pin file too, so the version is written once:
`solver::Z3::from_env` checks the binary's SHA-256 and `--version` line
against it before any query runs, and rejects any other binary. The
queries are SMT-LIB2 text on Z3's standard input; there is no Z3 library
binding.

**Deterministic limits (#170).** Each query runs under `nice -n 19` with
Z3's resource limit `rlimit=` (a count of the solver's own work, not of
time) and its memory limit `-memory:` (`solver::MEMORY_MB`). A query that
spends its rlimit answers `unknown`, so a claim proves or stays undecided
the same way on every host and at every load. A certificate's one attempt
in each form has `solver::ATTEMPT_RLIMIT` (100,000,000); the claims a test
declares long (`LONG` in `tests/certs/support.rs`), the audit run's reruns
(each with its entry's own rlimit) and the counterexamples have
`solver::LONG_RLIMIT` (2,000,000,000). Z3's wall-clock limit `-T:` is only
a hang guard (`solver::HANG_SECS`, 1800 s): its expiry is an error, never
an undecided answer. The solver reports what each check spent
(`(get-info :rlimit)` after each `(check-sat)`, `solver::Answer::rlimit`,
`cert::Verdict::rlimit`).

How the budgets were chosen: a cold run of the whole solver suite at
8 cores with 300,000,000 and 1,000,000,000, each spent rlimit logged (a
one-off logging line in `cert_cache::solve`, not kept; the tests print
`Verdict::rlimit`). The queries that decided within the old 10 s
attempt spent at most 56,247,336 (8.4 s on this host); `ATTEMPT_RLIMIT`
is about 1.8 times that. The long claims spent at most 969,701,676
(`isqrt`'s `backend-back`, 130 s); `LONG_RLIMIT` is about 2 times that.
Z3 does not check the rlimit in every phase: one query of the suite's
`modexp16` claims ran past 12 minutes at rlimits of 300,000,000 and
100,000,000. It was its `lift-sim`, which only the audit's cross-check
builds; its lift claim is the structural check, and its `urem i32`
lemmas are the division chain's (#158, below). Since #548 (the chain run
as its effect) that `lift-sim` proves at rlimit 2,962,231, and the audit
runs it again (#551). The `UNDECIDED` lists are empty now; with an undecided
claim left out, the solver suite still finishes. So the solver
suite runs no claim of an `UNDECIDED` list: it checks only that each
listed claim is built. The claims themselves, and their "stays undecided,
never refuted" check, run in the opt-in tests
`opt_in_suite_undecided_claims_stay_undecided` and
`opt_in_gaps_undecided_claims_stay_undecided` (ignored as `audit:`, skipped by
`scripts/ship/tier3-solver.sh`), under the hang guard.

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

**64-bit lanes** (#2087). A lane node of an update's operand is the
lane of `bvudiv`, `bvurem`, `bvsdiv` or `bvsrem` on the joined 64-bit
words (`concat hi lo`), or of the high half of the 128-bit `bvmul` of
their zero or sign extensions (`rmir_word::Words::operand`). The update
gets an `SAssert` stop event after its `SParked` one: a zero divisor, or
the signed minimum divided by -1, of any division lane in the operand
(`Words::stops`), the interpreter's order. Elsewhere (a condition, an
address) a division lane is refused as the 32-bit `/` is
(`EncodeError::Unencoded`, "arithmetic assertion"); a high product lane,
which cannot stop, is encoded everywhere.

**Segments** (`rmir_segment::segment`, for `lift-sim`): the blocks from a given
block, entered with given words, up to a set of cut labels (never
followed) or the procedure's `end`, in control-flow order as above. A
start block with a conditional entry takes a free `Bool` for the label it
is entered by, and its assertion is checked as a join's. A join that the
segment reaches by one arm only checks its assertion against that arm.
The cut labels must break every cycle, else the segment is refused.

## The LLVM encoding (`llvm_ir`, `llvm_bv`, `llvm_walk`)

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
  outside a `range` attribute; `llvm.abs` of INT_MIN when its
  `is_int_min_poison` flag is true; `udiv exact` with a remainder.
  `select` is poison when its condition or the chosen operand is.
  `llvm.abs` is `ite(a <s 0, -a, a)` and `llvm.bitreverse` the concat of
  the bits in reverse order (#156); `llvm.scmp` is `ite(a <s b, -1, ite(a
  = b, 0, 1))` and `llvm.ctpop` the sum of the bits, each widened (#212).
- **Preconditions.** A branch on poison, a false or poison
  `llvm.assume`, and a `udiv` or `urem` by 0 or by poison (in a block the
  run reaches) are undefined behaviour, and a parameter outside its
  `range` breaks the caller's promise. On such inputs LLVM allows any
  behaviour, so the lifted program may do anything there. Each condition
  is a named assertion `pre_*` in the query: `pre_branch_<n>`,
  `pre_assume_<n>`, `pre_divide_<n>`, `pre_panic_<n>`, `pre_range_p<i>`. Nothing else is assumed.
  `pre_panic_<n>` is no undefined behaviour: it excludes the runs that
  take a guarded panic (`llvm_panic`, #212), which native code ends with
  a panic and the lifted program does not have. The lift claims state
  also that no run panics, so a query that loses the precondition is
  refuted on any input that panics. A poison
  result is not undefined behaviour: it waives only the `out` word (any
  word refines poison), never the end of the run, the inputs or the
  ancillas. Parameters must be
  `noundef` (rustc marks every integer parameter so); others are refused.
- **Refinement choices.** `undef` reads as 0, and `freeze` of poison gives
  the bits its operand computes with poison ignored (wrapped arithmetic,
  0 for an oversized shift). Both are values LLVM allows, so a program
  equal to this reading refines the function.
- A cycle in the control flow (a loop) is refused, as in R-MIR, by the
  whole-function encoding (`llvm_walk::encode`).
- **Unrolled loops** (`llvm_unroll`, #156). The lifter unrolls a loop it
  cannot lift in place by a bound it states (`Lifted::unrolled`: the
  header and `n`). The checker unrolls the LLVM function by that
  statement, on its own reading: iteration `j` is a copy of the loop's
  blocks (`<label>~<j>`, values `<name>~<j>`: the names the lifter's
  relation uses for an unrolled iteration's values), the last copy's back edges
  go to a block whose terminator is `Beyond` (the checker's mark, no LLVM
  instruction), exit phis take one entry per copy, and a loop value read
  after the loop gets a phi in the one exit block (refused when that
  block has a predecessor outside the loop, or the loop has more exit
  blocks). An edge into it but into the header is refused. A loop inside
  the loop (#198) is copied with each iteration, its back edges inside
  copy `j`, so copy `j` is a loop of the unrolled function with header
  `<label>~<j>`; the lifter states its unrolling after the outer one's,
  and the checker unrolls in the statements' order (copy `i` of copy `j`
  is `<label>~<j>~<i>`). The structural check then reads one acyclic
  function, and each iteration's mark, inner or outer, is one stated
  header with a fresh counter (`gaps::nested`: 5 outer and 25 inner
  iterations). A run that reaches `Beyond` neither returns nor
  arrives: `lift` claims `not beyond`. `lift-sim` claims it once, on the
  whole unrolled function from its entry, when every loop is unrolled (a
  segment from an iteration's top knows nothing of the iterations before
  it, so it could not show the bound); each segment then claims that the
  R-MIR run stops only where the LLVM run goes past the unrolling, and its
  other claims are of the runs that do not stop. With a loop left in
  place, each segment claims `not beyond` itself. The lifter marks each iteration's start with a one-iteration
  loop and states the relation there (`Header::iteration`), so `lift-sim`
  cuts the unrolled loop iteration by iteration. A statement one
  iteration short, or removed, leaves an iteration top with no LLVM copy
  (refused), two iterations' tops swapped name values they do not have
  (refused), a branch fact flipped is refuted, and a wrong bound guess
  (`wrong_bound`) is refuted by the whole-function bound claim
  (`tests/certs/gaps.rs`). The checker never counts iterations itself.
- **Arrays passed by reference** (`llvm_mem`, #360). A pointer
  parameter must be `noalias` with `dereferenceable(N)`: bytes that no
  other pointer reaches while the function runs. Loads and stores of a
  word at a constant byte offset (the parameter, or `getelementptr i8` /
  `[S x i8]` chains with constant indices), one width per array, aligned
  and inside it; each word loaded at most once, no load of a word after
  its store, every store in a block that returns (each storing the same
  words). Then each load reads the caller's word and the stores are seen
  only by the caller, so the function is read as a scalar one: after the
  integer parameters one `noundef` parameter per touched word (array and
  element order; a load is no instruction, its value is that
  parameter), after the returned words one result word per stored word.
  **Run-time loads (#361, #368):** a `load iN` through `getelementptr T,
  ptr %q, i64 (zext iK %x)`, `%q` at a constant byte offset into an array
  the function never stores (a read-only parameter, or a constant global
  table with a definitive initializer), `T` a step of `N / 8` bytes
  (`i8`, `[2 x i8]`, `[4 x i8]`), aligned and of the array's one width,
  is the instruction `Kind::Load`: the word at data address `base +
  zext(%x)` of the data memory `data` (its low `N` bits), `base` the
  element the pointer steps from. Its bound is not assumed: the
  certificates prove it (below). The premises of a reading with one:
  each table's words at its base (`pre_table_*`), and each word of a
  narrow parameter array read at a run-time index below `2^N`
  (`pre_narrow_*`, the caller's precondition: the layout puts each
  element zero-extended in its word). A store at a run-time index is
  read too (#387, `llvm_store`): the function's own memory, an SMT array
  threaded through the blocks, with stores as SMT `store`; the array's
  words are parameters and results; its index bound is the `oob` claim's.
  **Poison word by word (#443):** in the whole-run reading
  (`llvm_walk::encode_poison`, the `lift` certificate's) the memory has
  a second SMT array, the poison of each word (`Sort::Flags`, a `Bool`
  per address): no word poison at the entry, a store sets its word's
  poison to its value's (and so clears it), a load is poison with its
  index or its word, and a result word is poison with its word, which
  the claim then waives. So `lift` waives exactly the words LLVM leaves
  poison, not every word after the first poison store (#412's review).
  The kernel's `lift` goes from rlimit 39,493,017 to 39,647,773
  (+0.4 %; #412 measured 125,348,239 as one check). `lift-sim`'s memory
  at each cut has the same poison array since #459 (below, Run-time
  stores). The read-modify-write lemma and the bound of the unrolled
  loops carry none: there a word stored from a poison value reads as its
  bits, so the claim asks more than LLVM, never less. Each
  certificate takes the stores: `lift` and `lift-mem` (#387; since #423
  `lift` checks each goal alone for a function with a run-time store, so
  the kernel `huffman::count_lengths` proves at rlimit 39,493,017 in place
  of 87,200,751), the structural check (#403, `lift_store`: the fill, the
  store template `h ^= v; h <=> m[base + x]` with its store, history and
  bound lemmas, the copies out of the shadow, the memory relation word by
  word) and `lift-sim` (#423, `sim_lift_mem`: the memory at each cut,
  below). **The read-modify-write form** (#432, #482, `lift_rmw`): a run-time
  load of a written array of 8-, 16- or 32-bit words, an `add` of the
  loaded value and an operand `c`, and a store of the sum through the
  same pointer, three instructions in a row with no other use of the load
  or the add, is lifted with no history word: `h <=> m[base + x]; h += c;
  h <=> m[base + x]` at 32 bits, and `h <=> m[base + x]; h rotl= 32 - w;
  h += c << (32 - w); h rotr= 32 - w; h <=> m[base + x]` at 8 and 16 bits,
  `h` a carrier that is 0 before and after. The structural check matches
  it to the lifter's table (`recant_lift::rules::rmw`) and proves its
  lemma (including `h = 0` restoration); for narrow multi-store kernels
  (`huffman::count_lengths`), `lift_store_steps` proves per-store `fill`,
  `store` and `unstore` lemmas with `Refine::Steps` whole-run fallback
  (below). A store in a loop is refused by name by both readers, a
  read-modify-write too.
  Refused: a run-time index into an array stored at a constant index, a
  written array reached at a constant index, a store into
  a table, a step that is not the load's width, a misaligned offset, a
  `sext` index, a global that is not `constant` or whose initializer is
  not definitive. Everything else (another run-time index, an access past
  an array, another pointer parameter) is refused. A slice parameter
  (`&[T]`, `&mut [T]`: rustc's `ptr %s.0` with no `dereferenceable`, then
  its length `i64 %s.1`) is refused by name with both parameters since
  #466: the data memory's size and each array's base are fixed when the
  program is lifted, and the IR bounds the length only by its `range`,
  so no layout places the slice. #466's scan finds no real function that
  a slice form alone, or with one other form, would lift. The reading also gives
  the layout: the
  arrays in parameter order, one data word per word of the access width
  (not per Rust element: callers and functions sharing an array must
  agree on the width), no gap. `llvm_mem` is written apart from the
  lifter's `memory` (no shared code), but it follows the same algorithm
  and rules, so an error in that design would be in both.
- **Segments** (`llvm_walk::walk`, for `lift-sim`): from a block with given
  values (a loop header, its phis and the values read from before it
  free) to the cut blocks (the loop headers, its own back edge included)
  or a `ret`. An edge into a cut block is an arrival, with its guard and
  the values there (the cut block's phis given their incoming values for
  that edge). A cycle that no cut point breaks is refused. The
  preconditions are the same, per segment (`pre_<segment>branch_<n>`,
  ...).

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
- **Park flags and the program's memory** (`pisa_state`, #332). Every
  step first checks its operands' park flags (the spec's `opchk`,
  `bopchk`: `TPark`), then runs; `PARK`, `PARKZ`, `WAKE`, `WAKEZ` and
  `BURN` are read from `fwd` and `bwd` (`TPark`, `TNull`, a backward
  `BURN` is `THorizon`). A flag is a 2-bit word (`machine`'s names); the
  spec's 32-bit flags of values 0 to 3 behave alike. A machine whose flags
  are all live makes no terms, so a program without park instructions
  encodes as before. A program with a data memory (`msize` words) holds its
  words 0 .. `msize` in an SMT array (`QF_ABV`), so an address may be a
  term (the bounds guard's access); the frame and the stack stay the
  constant map past it. An access at a term address is the array's word
  below `msize`, `TMem` past the physical memory, and the stop
  `Why::Unmodelled` (not the spec's) between the two. The `backend`
  claims (both directions) allow no such stop; `backend-back` runs back
  from every forward stop, an `Unmodelled` one too, and so proves the
  guard `a ≤ msize` that `backend` refutes: it relies on `backend` to
  exclude that stop. The new reasons' codes (`Why::code`) follow the seven
  older ones, whose codes are unchanged.
- **Not modelled**, refused when a run reaches one: `IN_EXCH` and
  `OUT_COMMIT` (the backend emits neither). The 32 registers exist, so
  `TReg` cannot happen. A run of more than `pisa::MAX_STEPS` steps or
  `pisa::MAX_PATHS` paths at once is refused.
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

A `lift-sim` query instead checks each of its claims alone
(`cert::each_check`): after the `(reset)`, the script, then for each claim
`(push)`, its negation, `(check-sat)` and `(pop)`; each must be `unsat`.
Its claims are many small ones (one per arrival of a segment, one per
block of the mirror): Z3 decides each at once when it stands alone, since
its preprocessing then fixes the path, but not all of them negated
together (the `ops_loops` query reached the time limit; checked one by
one, it takes 0.13 s).

**One check each (`cert_split`, #196).** The near-miss tests of
`lift-sim` prove such a query split: one query per claim (the premises,
`(check-sat)`, `(reset)`, the script, that claim negated, `(check-sat)`),
all at once (`cert_par`), each with its exact form first
(`cert::First::Exact`), then read in the claims' order as the merged
query's answers are: vacuous when the premises are `unsat`, refuted by
the first claim in order that is refuted, proved when every claim is,
else undecided (why exact first: `cert::First::Exact`). On `ops_loops`,
the abstract form left five claims at the limit (165 s for the merged
query) that the exact form decides in 0.5 s. The near-miss tests check
each split verdict against the merged query's, exact first: the same
first refuted claim and the same counterexample inputs (the values are
the solver's own model of each query).

The premises are held once (#552): `cert_split::split` borrows them and
the claims from the certificate's query, and a part's query is formed
only while its check runs (`Split::part`), so a run holds one part's text
per check at once, not one per claim. Each part's text, and so its cache
key, is byte for byte what it was before. Of the parts' verdicts, only the
one the claim's verdict is read from keeps its query text. Before, the
`lift-sim` of `suite::arith::gcd` (22,083,268 bytes, 1,082 claims) and of
`gcd_euclid` (20,026,748 bytes, 894 claims) passed a 10 GB cap in
`split` (about 18 GB and 14 GB of copies).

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

- **`lift-mem`** (`lift_mem::wrapper`, #360), for each lifted function
  that touches arrays. The lifter gives the scalar program on the
  touched words (`Lifted::module`, certified by `lift`, `lift-sim` and
  the structural check against the scalar reading above; without a
  run-time load they encode words alone and so prove it has no memory
  instruction; with one (#361, #368) the scalar program reads the memory
  by MXOR only and each of them shows it ends with the memory it found:
  `lift` by its claim (the end memory is `data`, and no run reaches a
  load at a poison or out-of-bounds index, `oob`), `lift-sim` by its
  segments on R-MIR's machine state with `data` (no stop at all, so no
  address reaches `msize`; `oob` claimed per segment; with no run-time
  store, any `EXCH` refused by name; with one, the memory relation at
  each cut, #423), the structural check by the rule `load` (`v ^= m[base + x]`,
  no rule's statement an `EXCH`) and its two lemmas per load: the value
  lemma (the MXOR word is the reading's load unless the index is poison;
  a load at a poison index is a precondition of that reading) and the
  bound lemma (the index, unless poison, is below the words left, proved
  on the index's defining instruction); and the wrapped
  program inline in `main` (`Lifted::memory`, #679, #685), in either classic
  form (`<load moves>; <the scalar main>; <store moves>`) or store-through
  form (`<load moves>; C; copy_rets; <stream>; inv(C)` under `Contract::Copy`
  with no `#387` shadows and `>= 2` stored words, trimming `l.outputs[rets + 1..]`
  from `w.program.vars`). Checked without the solver (`lift_mem_shape::rules`):
  the lifter's layout and words are the checker's, the wrapped program has
  `main` alone with either shape (in store-through, `C`, `copy_rets`, and
  `inv(C)` match the scalar `main` verbatim with no `Mem`/`Call`/`Uncall` in
  `C` or `inv(C)`, no `EXCH`/`Call`/`Uncall` in `copy_rets`, no mention of
  `l.outputs[rets..]` in `C`, `copy_rets`, or `inv(C)`, and straight-line
  `Update`/`Mem` statements in `copy_stored` and `<stream>`), and both
  modules are the lowering of their syntax trees. The
  query, on R-MIR's encoding with the data memory (`encode_machine`, `msize`
  the layout's, encoding the lowered move slices modularly): from the
  integer inputs and any memory `M` (touched words below `2^w`,
  `pre_word_<k>`; and, for a narrow array read at a run-time index, every
  word of it below `2^w`, `pre_narrow_<array>`, the precondition `lift`
  and `lift-sim` assume), the load moves end with each word's input
  variable (the checker's) at `M[a_k]` and each stored word's data word
  0, nothing else changed; in classic form, from the end the scalar contract
  gives (results `r_j` free), the store moves end with each stored `r_j` at
  its data word and its output variable 0, nothing else changed; in
  store-through form, from any symbolic intermediate store with stored
  outputs 0 and the cleared memory, whenever the checker's reference
  `<copy_stored>; <store moves>` does not stop (checked satisfiable in
  `premises` and scoped solely as an implication antecedent on the stream
  sub-goal), `<stream>` ends without stopping with every kept variable and
  the full data memory equal to the reference and every stored output
  (including the shared scratch variable) ending at 0. Near misses (a store lifted as MXOR, an index one past an array or into
  a table, a duplicate store-through address, a wrong stream copy, and a load
  from the wrong array) are refuted (`tests/certs/arrays.rs`). The wrapped
  module, which the backend compiles, is certified against its own syntax
  tree by `lower-sim` (`main`, the data memory included). The reading's
  refusals are tested on hand-written IR (`tests/certs/mem_reader.rs`): a load
  after its store, a word loaded twice, a store in a block that branches
  or panics (a panic block's store is never carried into a return), two
  returns storing different words, a pointer without `noalias`, an
  offset past 2^32 bytes, an access past an array.
- **`lift-mem-opt`** (`lift_mem_opt::candidate`, #705), for a candidate
  wrapped module of a lifted function with data memory (the wrapped
  program optimized by `recant ... --lift F --opt`): one whole-program
  query on the candidate's R-MIR encoding with data memory against the
  scalar reading, from the integer arguments, every other variable 0 and
  any data memory whose touched words are the reading's word parameters
  zero-extended (`pre_word_*`) and whose tables hold their words
  (`pre_table_*`). Claimed: no unrolling passed, no guarded panic, no
  out-of-bounds or poison run-time index, the run ends, each returned and
  stored word (unless poison) in its variable or data word, every other
  data word unchanged, and every variable as the lifter's contract states.
  A run-time store (#387 shadows) is refused. Tested on `sha256::round` and
  `poly1305::carry` (`tests/certs/lift_mem_opt.rs`: wrapped programs
  proved, swapped stores and an exchange as an xor refuted).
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

`cert::prove` asks the solver at most three times: the abstract form and
the exact premises, or the abstract form, the exact form and a
counterexample; each query once. Every product is `(mulW a b)`, a
function the script defines as `bvmul`; the abstract form declares these
functions uninterpreted (`QF_UFBV`), so the solver knows only that equal
operands give equal products. Every model of the exact query is a model of
the abstract one, so an abstract `unsat` proves the claim, without the
multiplier circuits (the exact `lift` query of `ops_signed` reaches the
time limit; its abstract form is proved). The abstract premises are
weaker than the exact ones, so after an abstract proof the exact premises
alone must still be `sat`. Otherwise (the abstract claim fails, or the
solver gives `unknown` or `timeout`) the exact query decides; on `sat` it
is run again, up to the claim that failed, with `(get-value)` on the
inputs, for the counterexample (that run's output is kept in the cache
too). A solver that stops at its time limit
stops reading the query: the claims after it have no answer, which
`prove` reports as undecided (the abstract per-claim `ops_loops` query
reaches the limit, and its exact form is proved in 0.2 s; the
exact `ops_sext` one reaches the limit, and its abstract form is proved in
0.1 s).

**Fail-fast (#160).** Each query runs once, with the short limit (see The
solver above): the abstract form, then the exact form. When
neither decides, the claim is undecided at once; there is no longer
retry. An undecided claim fails every test that needs its proof, as
before. The claims that prove only past the attempt's rlimit keep the long
one, `solver::LONG_RLIMIT`, each listed with why in `LONG` of
`tests/certs/support.rs`, so that no claim gets weaker. The claims whose
exact form is far cheaper than their abstract one are tried exact first
(`cert::First::Exact`), each listed with why in `EXACT_FIRST` there
(#196). The suite's claims whose whole-run form is undecided and whose
simulation form proves are tried in the simulation form first, each
listed with why in `SIM_FIRST` there (#220); an algorithm's claims are
proved at once, read in their order.

**The cache (`cert_cache`).** The whole output of each solver run made
through it is kept outside the repository: the answers `prove` gets,
and the values printed by `(get-value)` for counterexamples and the
tests' model queries (`solved` in `tests/certs/support.rs`; #223). A
model is the output of a deterministic run of that text on that binary
at that rlimit, as much as an answer is: the argument, and what keeps it
true, is in the module doc of `cert_cache`. Every solver run has an
rlimit (`solver::Z3::run_for` is the only entry). The entries are in
`cert-cache/` under the tools directory (`$RECANT_TOOLS`, default in
`config/tools-dir`). The key is the SHA-256
of the entry's header (the checker version
`cert_cache::CHECKER_VERSION`, the solver pin: its version and binary
SHA-256 from `scripts/smt/z3.pin`, and the limit) and the exact query
text. An entry is used only when its header and its query are exactly
the ones asked for. The cache is bounded by `cert_cache::MAX_BYTES`
(8 GiB, #170, #218, #557): the first `Cache::store` of a process removes the least
recently used entries (a use touches an entry) down to 3/4 of it when it
is past it; a removed entry costs a solver run, never an answer. The
bound counts entries only, not the temporary files a writer leaves for an
instant before its rename. An undecided answer (`unknown`) is kept
too, so a slow query is not paid for again: it stays undecided until its
text, the pin, the limit or the checker version changes. A kept undecided
answer is still no proof. A run that fails (an error, the hang guard's
`timeout`, a non-zero exit) is never kept. Each entry is written to a temporary file and
renamed, so tests that run at once are safe; it ends with the SHA-256 of
the rest, and a corrupt entry is ignored and solved again. The normal
run does not recheck. The audit run,
`cargo test -p recant-smt --test audit -- --ignored --nocapture` (its own
test binary, a declared opt-in, scripts/ship/tiers.md), runs every
decided entry of this checker and pin again from its kept query, with no
cache and the entry's own rlimit (from its header), and requires the same
whole output, every value of a model too: the limit is deterministic, so
any host gets it. The key holds the rlimit, not seconds; `CHECKER_VERSION`
2 kept the entries keyed by seconds from being used, and 3 (the whole
output, #223) keeps the entries of answers alone from being read: an
entry of the older form is not used, and the audit counts it as of
another checker.

**At once (`cert_par`, #194).** `prove` decides a certificate's lemmas
at once, and the tests' `prove_all` its certificates at once, on helper
threads: a process holds at most its available parallelism of them (the
cgroup's CPU quota included), or the count in the environment variable
`RECANT_CERT_HELPERS` when it is set (#511: a host whose thread budget is
below its CPU count; a cold run then holds at most that many solver
processes and one for the caller; a value that is not a positive count
stops the process), and a caller that gets none runs the loop
itself. A running call takes more as they are given back (#218): each
worker tries for one before each item, so a test that started while
every helper was held does not stay one by one to its end. Each lemma
and certificate is still decided, every one; the verdicts are read in
their order, as one by one, so the first lemma that
is not proved is the one reported. Within a process, one thread at a time
runs the solver for a query (by its cache directory and key); a thread
that waited reads the answers the other one kept, from the cache, as from
any earlier run. No answer is kept in memory: the cache is the only
store, so a lemma that two tests share is solved once in a cold run, and
is a cache hit after.

**Built once per test binary (#194, #222).** The suite's accepted
algorithms (`accepted()`), and each backend claim of the two `LARGE`
ones (`algorithms.rs`): the suite test reads them, and each Tier 2 test of a
`LARGE` claim compares that build with one of its own (two builds, as
before). An algorithm's three claims are built at once, the `LARGE`
ones first. The warm solver suite is bound by its CPU work, not by one
test: about 325 CPU-s at 8 cores after #222, 255 after #223, which keeps
model runs in the cache too (2,543 solver processes in a warm run
before, 11 after: the cache tests' own runs, each on an empty cache of
its own). What is left is mostly work no kept output saves: the
optimizer, and building and hashing the queries.

**Made at test time, never committed.** The certificates come from the
examples and from the IR that the toolchain's rustc emits for
`crates/recant-lift-kernels` when the tests run (the lifter's own command,
`crates/recant-lift/tests/support/ir.rs`); their queries are kept only in
the cache, not in the repository.

## Simulation certificates (slices 3 and 4)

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
  swapped. `sim_invert::mirror` takes any label map; `invert-sim` uses
  the inverter's, `lift-sim` the one of the cut (below).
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

**The free stack base** (`pisa_stack::Stack`). The PISA-T encoding keeps every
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

## Slice 4: backward runs and lifted loops

- **`backend-back-sim`** (`sim_backend::backend_back`), for every compiled
  program: the claim of `backend-back` (slice 2), cut at the cut points
  of `backend-sim`. For every block, from the machine at its start that
  `backend-sim` relates to free words, the forward segment runs as in
  `backend-sim`; then the PISA-T run backward from each of its ends (a
  cut point reached, a stop, a call whose callee stopped) must reach the
  block's start again, as its first cut point, with exactly that machine
  (`sim_back`). A stop at the segment's first step is already there. A
  backward path that reaches a callee's return `SWAPBR` must hold the
  machine the forward call summary put there; it then goes on from the
  machine at the callee's entry, which the callee's own certificate gives
  back (by induction over depth). A summary is the callee's `backend-sim`
  claim, so this is partial correctness, as `backend-sim` is.
  Chained, the segments give the slice 2 claim: the backward run from
  wherever a forward run stops gives back its start.

  **What it can catch.** Each PISA-T step is undone exactly by its
  backward form (the spec's laws, `spec/isa/LAWS.bend`), so the backward
  run from where a forward run stops gives back the start for every
  program. The certificate checks this on the encoding of the backend's
  real code, path by path, calls by summary; no change to the emitted
  code can make it fail. A wrong loop path is caught by `backend-sim`:
  the mutant run in #146 (a loop's top that keeps its entry condition in
  the condition register after the come-from) leaves `backend-back-sim`
  proved and is refuted by `backend-sim`, and recant-emu confirms it
  (`called_loop.rc` from (0, 3) ends `Unclean`, the R-MIR run with
  (3, 3)).
- **`lift-sim`** (`sim_lift::lift`), for every lifted function, its loops
  included. The lifter emits `C; out ^= r; inv(C)`, one R-MIR procedure
  (an erased program, #762, `C; out ^= r; E`: one half, run to the end,
  where each output is the result, each input its start word and every
  ancilla 0, with the loop counter's closed form stated at the top and
  claimed at every arrival, `sim_lift_erase`).
  `lift_split` cuts it at the copy (the one instruction that changes
  `out`) into the compute half `C` (with the copy as its last
  instruction, and without it) and the uncompute half `inv(C)`, and checks
  that no other instruction, expression or condition reads or writes the
  word of `out`, and that every tail passes each variable's word in its
  own place. It first requires the module to pass R-MIR's checks (`wf`),
  which do not ask for the places: a tail that passes the words in
  another order moves a word between variables with no instruction.
  - **The relation is the lifter's** (`recant_lift::relation`,
    `Lifted::headers`): at the top of each loop it emits, what each store
    variable holds, as the LLVM function's values: an LLVM value (a
    parameter, a phi of the header, a value computed before), 0 (not yet
    computed), the loop's counter (0 on entry, not 0 on return), or any
    word (one that depends on a branch arm the path passed, or a finished
    loop's counter, which the loop does not read); and the branches the
    path took (an LLVM `i1` value and its direction). The checker reads
    it and finds the loop's top by its counter: the block whose entry
    assertion is `k == 0` for that variable (the lifter gives each loop
    it emits its own counter, so the counter names the loop, even when
    tail duplication emits one LLVM loop twice). The checker adds one
    fact of its own, proved where it is assumed: a phi even at the
    loop's top (#551, below).
  - **`C` against LLVM.** The cut points are `C`'s `begin` and the loops'
    tops; LLVM's are the entry and the loop blocks. From each, with the
    store the lifter states there (its LLVM values free, their poison
    flags free, parameters never poison and in their `range`) and the
    LLVM values free, the R-MIR segment (`rmir_segment::segment`) and the LLVM
    segment (`llvm_walk::walk`) run to the next cut point. The R-MIR run
    must not stop with `SAssert`; where it reaches a loop's top by its
    entry (back) label, LLVM reaches that loop's block by its entry
    (back) edge with the store the lifter states there; where it reaches
    `C`'s end, LLVM returns and `out` holds its result unless that is
    poison. The relation is on bits; an LLVM value at a cut point is free
    in both its bits and its poison flag, so the claim covers whatever
    flag a run has there.
  - **`inv(C)` against `C`.** Every block of `inv(C)` undoes its mirror in
    `C`, and the reverse (`sim_invert::mirrored`, the `invert-sim`
    claims). The label map comes from the cut, not from a search: `C`'s
    `end` block mirrors `inv(C)`'s `begin` block, and a block that
    mirrors another has its head's labels as the other's tail's, in
    order; following the labels pairs every label (`lift_split`). A wrong
    map could only make the certificate fail.
  - **The composition** (an argument, not a solver result). The lifted
    run from the start store runs `C`'s blocks, then `inv(C)`'s. If the
    LLVM run from `x` returns `r` without undefined behaviour, `C`'s run
    follows it from cut point to cut point (each segment keeps the
    relation), so it reaches `C`'s end with `out` = `r`. Without the copy,
    `C` ends in a state that `inv(C)` takes back to the start (the
    mirror, block by block, on the blocks `C` ran); `inv(C)` neither
    reads nor writes `out`, so from `C`'s end with the copy it ends with
    the start store and `out` = `r`: the inputs unchanged, every ancilla
    0. This is partial correctness: of an LLVM run that does not return,
    nothing is claimed. The R-MIR side is the run without fuel or budget
    limits; the lifter's `FUEL` and the budgets of its tests are outside
    the claim.
  - **Run-time stores (#423, `sim_lift_mem`).** The lifted program
    exchanges words with the memory (the fill and each store), so the
    memory is part of the relation at each cut. At `C`'s begin the R-MIR
    memory is `data` and the reading's own memory `M` is
    `llvm_store::initial` (each shadow word its parameter). At a loop's
    top both runs start from one memory: `data` with each word of each
    written array's shadow a free word, below `2^w` for an array of width
    `w` below 32 (the LLVM walk starts there from that memory,
    `llvm_walk::walk`). Where a segment reaches a loop's top, it claims
    that the R-MIR memory (`rmir_segment::Segment`'s arrivals give it) is
    `M`, and that `M` is `data` with its own shadow words, each below
    `2^w`: so every memory a run brings to a top is one the segment from
    there starts from. (The second part follows from the `oob` claim and
    the reading's zero-extended stores; it is checked anyway, and no
    program can refute it alone.) At `C`'s end the copies `out ^= m[s +
    i]` (MXOR; `lift_split` takes them as the copy) are the end's words.
    **Poison word by word (#459):** `M` has the poison of each word, as
    the whole-run reading's (#443): no word poison at `C`'s begin
    (`Data::begin`), nor at a loop's top (the R-MIR memory and `M`'s words
    stay one term). Where a run reaches a loop's top, the claim is word
    by word: the R-MIR memory is `M` outside the shadows, each shadow
    word is `M`'s unless `M`'s is poison, each narrow one below `2^w`,
    and `M` is `data` outside the shadows with no word poison there. At
    `C`'s end a result word `M` leaves poison is waived. A word poison at
    an arrival is defined at the top, equal to the R-MIR word: a defined
    word refines a poison one (LLVM allows, from a poison word, the runs
    from any one value of it), so the segment from the top proves a
    stronger obligation. A free poison flag at the top would be weaker
    for no right program and refutes one: a load of a free-poison word
    gives a poison index, which the `oob` claim refutes, though no store
    wrote poison (#459's review; `a loaded index after a loop`, proved on
    main and with the defined top). So `lift-sim` waives exactly the
    words LLVM leaves poison at the arrival or the end they reach. Before,
    a stored poison value read as its bits, which asked more than LLVM.
    The kernel's `lift-sim` (no loop) goes from rlimit 18,696,173 to
    20,821,489 (+11.4 %). Near misses (`tests/certs/stores_sim_poison.rs`):
    #443's four cases at the end (the waived word proves, main refuted
    it; three are refuted); a poison word changed before a loop proves
    (main refuted it), and the same word changed where it is defined is
    refuted by the claim at the loop's entry alone; a word outside the
    shadows changed before a loop is refuted by the claim's first part
    alone; `stores_sim.rs`'s back-edge near miss stays refuted, by the
    back edge's word claim alone. Mutants of each part are caught (the
    parts of `M` alone, which no program refutes alone, and the narrow
    bound by the unit test).
    The mirror runs each block from a free memory (`sim_invert`'s machine
    mode, `EXCH` included), with each pair of mirrored blocks cut after
    each store at a run-time address (`lift_split::pieces`: the block cut
    after instruction `p`, its mirror after `n - p`, each cut a jump that
    passes every variable in its own place, which changes no state). One
    block of the kernel's 16 read-modify-writes costs the solver 438M
    rlimit for its words alone, because its 32 exchanges at run-time
    addresses may all alias; in pieces of one store each, the kernel's
    whole `lift-sim` query proves at 18,696,173. Refused by name: a copy
    made an `EXCH`, a store under the consuming contract (nothing gives
    the memory back), an `EXCH` in a function that stores at no run-time
    index.
  - **Preconditions**, each a named assertion: the LLVM function's, per
    segment (no branch on poison, no false `llvm.assume`, parameters in
    their `range`), and `pre_<segment>count`: at a loop's top, the
    checker's own count `n` of the iterations done is at most 2^32 − 2.
    So the claim covers the runs in which each loop, each time it is
    entered, runs at most 2^32 − 1 iterations. The precondition is on
    `n`, a word the checker owns, never on the lifted program's state.
  - **The counter is checked, not assumed.** The header must state the
    loop's counter as `Count`, at the counter's place only (else the
    certificate is refused). At a loop's top the counter holds `n`;
    entered by the entry `n` is 0, by the back edge it is not (an
    assumption of the segment that the arriving segment proves). Where a
    segment reaches a loop's top by its entry, the counter must be 0;
    by its own back edge, `n + 1` (one more than at the segment's start,
    which `pre_*count` keeps from 0). So a counter that does not step by
    1 (review mutants M4, `k += 0`, and M1b, `k ^= 0xffff_ffff`) is
    refuted. The loop's entry assertion `k == 0` then follows from the
    relation; the R-MIR segment checks it as any assertion. The 32-bit
    counter is an assumption the lifter relies on, now stated: after the
    2^32-th iteration of one entry it is 0 again, and a run that goes
    back to the top then stops with `SAssert` (one that exits there does
    not; the bound leaves that run out too, which is safe). `cert::prove`
    tries the abstract form first for every query, with the shorter
    limit (The certificates, above). A flag the lifter ignores
    (`nuw`, `nsw`, ...) only makes an LLVM value poison, which the
    relation allows (`ops_loop`'s `add nuw` counter is poison only where
    its branch is, so `pre_*branch_*` excludes it).

## Slice 5: the lowering against core.bend

`recant_mir::lower` and `recant_syntax::lower` make two programs of one
checked AST: R-MIR, and the core.bend terms (`CoreTerms`), which
spec/core/core.bend's `exec` gives their meaning (the semantics of
record). The `lower` certificates check that the R-MIR means what the
terms mean.

**The core reading** shares no code with recant-mir:

- `core_terms` reads the terms from their text. A call of a core.bend
  definition that gives a `Stmt` (the lowering writes `swap(x, y)`) is read
  from that definition's body in core.bend, so the expansion is written
  once. Each `SIf` and `SLoop` gets its number in its procedure: the k-th
  in the order the term writes them, a form before the forms inside it.
  `inv` (core.bend's) keeps each number and marks the form inverted. The
  reader refuses a term that is not well formed (core.bend `wf`), so no
  run stops with `SCheck` (law `no_check_stop`).
- `core_word` writes the words from core.bend's `eval` and `apply`, apart
  from `rmir_word`: a constant shift is an `extract` and a `concat`, a
  rotation is a half of the word doubled and shifted.
- `core_exec` encodes `exec` itself, with fuel `k` and budget `it` as
  numbers. Each case follows `exec` and its helpers (`halt`, `ifsel`,
  `exit`, `entry`, `lb`): a stopped state stays stopped, with no fuel every
  statement stops with `SFuel`, a call and a loop's bodies run with one
  unit of fuel less and a budget equal to that fuel, a loop with no budget
  left that must return to its top stops with `SFuel`. A loop is run as
  `exec` runs it, one iteration per unit of budget, so the encoding is
  finite and exact (at most `core_exec::MAX_TERMS` definitions).
- `core_seg` cuts a term at its `if`s and loops and reads one segment:
  the straight-line code between two cut points, with `exec`'s checks at
  the cut points (an `if`'s exit assertion at its join, a loop's entry
  assertion at its top, its exit condition after its body). A call is cut.

**Checked against Bend and the interpreter** (test `lower`). The reading
gives the stated result of every run line of the examples (Bend 2 checks
these lines, recant-syntax's `bend` test), `SFuel` and `SAssert` stops
included, and the inverse after each finished run gives back its start.
It agrees with the R-MIR interpreter on every example procedure as
`main`, forward and backward, from small and deterministic starts, with
each fuel and budget of the test's `FUEL_BUDGET`; among the runs some end,
some stop with `SAssert` and some with `SFuel` (the test requires all
three). The segments (`core_seg`) are checked the same way, chained into
whole runs (test `segments`): a driver goes from cut point to cut point,
the solver evaluates each segment, and the driver keeps the loop frames,
the fuel and the budgets as the fuel argument below says; the chained runs
give every stated result and the interpreter's results.

- **`lower`** (`lower_cert::lower`), for every procedure with no loop and
  no recursive call: its claim is stated once, in the documentation of
  `lower_cert::lower` (the same text heads each query). The R-MIR run
  (slice 1's `rmir` encoding, calls inlined) and `exec` of the terms run
  whole from a free store, forward, and backward against `exec` of the
  terms' inverse. The core run has the fuel the R-MIR run needs (one, plus
  one per level of calls); the terms must need the same (checked in code),
  and the claim says that the core run never stops with `SFuel` then.
- **`lower-sim`** (`sim_lower::lower_sim`), for every procedure, loops
  and recursion included; its claim heads each query.
  - **The cut points are stated.** The lowering states the labels of its
    k-th form (`if`s and loops counted together, in the order the source
    writes them): `recant_mir::lower::if_labels(k)` and `loop_labels(k)`,
    which the lowering itself uses. The checker reads them as a
    `lower_pairing::Pairing` and never infers a label from the blocks. The core
    cut points come from the way the terms nest (`core_seg`). The inverse
    procedure (`recant_mir::invert::proc`) has the same labels with each
    block's head and tail swapped, and core.bend's `inv` keeps each form's
    arms and bodies; so for an inverted form the entries and exits swap:
    an arm starts at the forward arm's end label, a loop is entered by the
    forward loop's way out, and returns to its top by the forward return
    body's start.
  - **The relation** at every label is the store: the link passes word `i`
    for variable `i` (the lowering's documentation).
  - **The claim**, for every block of the procedure and of its inverse,
    from free words and a free entry: the R-MIR block (`rmir_block`) and
    the core segment from the cut point its head's labels name stop
    exactly together, for the same reason, and otherwise leave by the same
    label (or both end) with the same words. A label that names no cut
    point, a conditional entry that is not a join's or a top's, and two cut
    points with one label are refused. Two parts of the claim are kept
    though no wrong program the tests build reaches them: the label of a
    jump (R-MIR's checks, the `frames` check and the joins' assertions
    already fix where a checked program's jumps go) and the reason of a
    stop when both sides stop (a program can differ there only through a
    callee's reason, which the summaries share). With either part
    weakened, no test fails (the review ran both).
  - **Calls, by induction over depth.** An R-MIR call gives free words and
    a free outcome (ends, `SAssert`, `SFuel`); a core call of the same
    procedure in the same direction on the same words has that outcome.
    This is the callee's own certificate, for both directions, assumed at
    one unit of fuel less. A callee is a function of its words (the calls
    of one block run with the same fuel), so a second R-MIR call of it on
    the words of a first has the first one's outcome too. Without this,
    `call p; call p` was refuted (review of #148): the second core call
    took the first R-MIR call's outcome where the words were equal, and
    the second R-MIR call's outcome was free.
  - Each claim is checked alone (`cert`'s `each_check`).

**Fuel, budget and stops.** The solver proves the words, the labels and
the `SAssert` stops (an `if`'s exit assertion, a loop's entry assertion, a
callee's stop). `SCheck` cannot happen on either side: both programs are
checked (`wf`). `SFuel` and the budget are not in the solver's claims;
they follow from a check in code and the labels the solver proves:

- `lower_pairing` requires every loop form's top and exit to be R-MIR loop
  forks with its labels (`[entry, back]` as a head, `[out, ret]` as a
  tail), and every R-MIR loop fork to be one of these. The interpreter
  opens a loop frame where a run enters a loop top by its first label and
  closes it at the exit's first label. So a run that passes the same labels
  as the core run is inside the same loops at every point.
- Then both sides agree on fuel and budget, case by case as core.bend
  defines them: the fuel at a point is the activation's fuel less the loops
  open there (a loop's bodies run with one unit less); a call runs its
  callee with one unit less and a budget equal to that fuel; a loop's budget
  is `main`'s budget for a loop of `main` outside every loop, else the fuel
  there; `SFuel` stops a body that starts with no fuel (a callee, a loop's
  body) and a loop whose exit condition is false with no budget left. Each
  is at a cut point both runs pass together, so both stop with `SFuel`
  there or neither does.
- `frames` is a condition of the argument, but no test shows it does work
  that R-MIR's own check does not: the review's mutants that turn a loop's
  forks into `if` forks (with `frames` and without it) are refused by
  `wf` first (its regions check), before `frames` runs.
- **The agreement tests are load-bearing for the fuel and budget
  reading.** The certificates compare the R-MIR with segments that model
  no fuel, so a wrong fuel or budget rule in `core_exec` passes every
  certificate: the review's mutants C1 (a callee's loops get the caller's
  budget `it`, not the callee's fuel `j`) and C2 (a loop out of budget
  stops with `SAssert`, not `SFuel`) did. Only the reading's tests against
  the stated results and the interpreter catch them; the interpreter
  runs use fuels and budgets that differ (`FUEL_BUDGET`), since only
  there the two rules differ.
- The difference, stated exactly: the agreement of fuel, budget and
  `SFuel` is this argument, not a solver result. The tests above check it
  on runs: the `SFuel` results of the run lines, and the runs against the
  interpreter with small fuel and budgets. `lower` covers runs with at least the fuel the
  procedure needs; with less, this argument covers them.

**The composition** (an argument, not a solver result). Both runs start at
the procedure's start with the same store. Each segment's claim gives the
same next label with the same words, or the same stop, so by induction
over the segments and over call depth the two runs pass the same labels
and end with the same store, or stop for the same reason. A run ends,
since fuel bounds it. The same holds backward: the R-MIR backward run is
the inverse procedure, which the certificate compares with `exec` of
core.bend's `inv` of the terms.

**What it catches.** Mutants of the real `recant_mir::lower`, each a
patch, a run of the `lower` tests and a revert, are recorded on the issue.
`lower-sim` compares the two programs at every cut point, so it also
refutes a lowering whose code between two labels differs while every
whole run agrees (review mutant: a loop's return body moved before its
exit test, on `loop_stops.rc main`, whose runs all stop); such a
counterexample has no start where Bend 2 and the interpreter differ.
Near misses in the `lower` test change the program and the stated labels
together, as a wrong lowering would: an `if`'s arms swapped in the R-MIR
with the labels stated for the swap is refuted, and the interpreter shows
the program wrong; two loops' labels exchanged in the program and the
labels together is a renaming and is proved, in the program alone it is
refuted. Wrong labels for a real program fail: a loop's entry and return
exchanged is refused (its frames would not follow core.bend's), an `if`'s
arm entries exchanged is refuted. A program wrong only in the words a
call is given (the update between `call dot` and `uncall dot` of
`dot_product.rc main` dropped, and the same in a loop of the test's own
program) is refuted, and the interpreter and Bend 2 show it wrong; a call
summary that matched any call of the procedure would prove it. Negative
control: the quarter round's R-MIR against its inverse's terms is refuted
by both certificates.

### Memory, park flags and burn (#323, Core v0d)

The state of the R-MIR encodings (`rmir`, `rmir_block`) and of the core
reading (`core_exec`, `core_seg`) is the words, a park flag per variable,
the data memory and `msize` (`machine`); a stopped run's reason is a stop
code (`SAssert`, `SFuel`, `SMem`, `SParked`, `SNull`, `SHorizon`; `SCheck`
cannot happen on a checked program), which replaced the one `Bool` that
told `SAssert` from `SFuel`. Each side writes its own meaning: `rmir_state`
from the R-MIR documentation, `core_state` from core.bend. The order of
stops is core.bend's and the interpreter's: a parked operand or a wrong
flag (`SParked`), then a nonzero `parkz`/`wakez` word (`SNull`), then an
address at or past `msize` (`SMem`); a condition or assertion that reads a
parked value stops with `SParked` before its value counts; `unburn` stops
with `SHorizon` and checks no flag. A run's stop is the first of its stop
events in run order (`machine::first`).

- **Which programs.** A module with a memory or flag instruction
  (`sim_lower::uses_machine`) is certified with the whole state: free park
  flags (a free flag may be 3, a cell parked in neither mode; both sides
  read it alike), a free memory array and a free `msize`. Every other module
  keeps the claims of words alone (every value live, no memory), as before.
  The lift certificates encode R-MIR as words alone and refuse a memory or
  flag instruction (`EncodeError::Unencoded`): their other side models no
  memory. A lifted function on arrays (#360) keeps them so: its scalar
  program has no memory instruction, and `lift-mem` proves its moves
  through the data memory with the whole state. `invert-sim` and the whole-run backend certificates model the
  whole state (Slice 4 of #315, below), and so do the simulation backend
  certificates, the structural check and the memory rules' lemmas (Slice
  5, #334, below).
- **The claims.** `lower`: the two runs end together with the same words,
  park flags and memory, or stop for the same reason, never `SFuel`.
  `lower-sim`: each block and its core segment stop together for the same
  reason, or leave by the same label with the same words, flags and
  memory; a call's outcome (ends, stop code, end store) is a function of
  its whole store on both sides.
- **The premise** (a separate `sat` check, not an assumption of the claim):
  each run or block can end (`each_run_can_end`, `each_block_can_run`).
  A run or block that *must* stop is asked only to stop with a park or
  horizon stop, and the query names it (a `must stop:` comment line; the
  premise is then `..._or_stops_as_it_must`). Must stop is found without
  the solver (`machine::must_stop`): an event with a park or horizon code
  whose condition folds to `true` on every path. Folding needs two rules
  of `rmir_state`: a flag check of a literal flag is decided (a wake
  after a park in the other mode), and past a read every value it reads is
  live (a later event counts only when the read did not stop). An address
  is never certainly out of memory: an encoding that made every access
  stop with `SMem` fails the premise. On the examples, exactly these must
  stop: `park_cross.rc` both ways, `park_stops.rc` both ways (`parkz b;
  a += b`; its inverse reads b before `wakez b`), and `burn.rc`'s `unburn`
  block (test `only_the_runs_that_must_stop_have_the_weaker_premise`).
  The detection is incomplete, never unsound: it can miss a run that must
  stop, which gives a refusal (the premise fails, the certificate is
  Vacuous), never a false proof. For example, `if b == 0 then skip else
  skip fi b == 0; wake b` always stops, but the join's guard `(or g0 g1)`
  does not fold to `true` in `lower`, and in `lower-sim` the join block's
  entry assertion is read on its own side, so both come back Vacuous.
- **Calls carry the store.** `call_memory.rc` (a callee's EXCH, read by
  its caller) and `call_park.rc` (flags parked across a call, woken after
  it) check that a callee gives its memory and flags back to its caller,
  in the whole-run encoding (`lower`) and in the call summaries
  (`lower-sim`).
- **Arrays, not a word list.** The memory is an SMT array (`QF_ABV`), so a
  claim covers every `msize` below 2^32; a bounded word list would fix one
  size. A word list was not built. Measured (fresh cache, this pin):
  `lower-sim` of every memory example spends at most 6,339 rlimit
  (`array_reverse.rc`). `lower` grows with the memory reads a whole run
  makes: `memory_xor.rc` (four MXORs) spends 1,358,241, `call_memory.rc`
  `main` (an EXCH each way and an MXOR) 217,580, every other at most
  35,144. The largest is 1.4% of `solver::ATTEMPT_RLIMIT`, but a larger
  memory program may reach the attempt limit under `lower`, where
  `lower-sim`, one block per query, stays cheap.
- **Checked against the interpreter** (test `lower_memory`): the core
  reading with the whole state gives each memory example's stated result
  and agrees with `interp::run_state`, park flags and memory included,
  forward and backward, on 212 runs (each run line's start and end, and
  the start with each variable parked in each mode); ends, `SMem`,
  `SParked`, `SNull` and `SHorizon` all occur.
- **Near misses refused** (each refuted by both certificates where `lower`
  applies): a wrong stop order (`parkz b; x ^= m[a]` with the two swapped
  in the R-MIR, which differs only in the reason: `SNull` against `SMem`),
  an EXCH without its write-back (`array_reverse.rc` with MXOR), a dropped
  park flag (`park_wake.rc`'s `park b` as `b ^= 0`), and a burn whose
  inverse does not stop (`burn.rc` with `unburn` for `burn`).

## The structural backend check (`backend_rules`, `backend_struct`, issue #170)

The Bend lesson: check a proof that is given, never search for one.

**The rules, stated once.** `recant_backend::rules::RULES` is the one
table of the backend's straight-line code: its rules (`add`, `andx`,
`not`, `rotlv`, `exch`, ...), each with the roles of its operands, its
R-MIR meaning (`d op= e`, a negation, a swap or a spill move) and its
PISA-T template. The backend emits an operation as its rule's template
(`Op::text`), and records the rule instances of every statement and
condition code it emits (`Compiled::steps`): the proof term.

**Each rule proved once per constant** (`backend_rules::lemma`, claim
`BackendRule`; #214). A lemma is about one **canonical** instance: the
rule, its immediate (a spill move `exch` with the data address it uses)
and its registers renamed in order of first use to r1, r2, and so on (r0
kept, so an instance that uses one register twice keeps that). Each
instance the programs use rests on its canonical instance's lemma, through
a structural check with no solver (`backend_rename::renamed`): the
instance's words are the canonical words, word by word, with the same
instruction, every register field (the spec's own `operands`, read by
`pisa_operands`) mapped by the renaming, which must be one to one with r0
kept, and every other field (immediate, shift, offset) equal. Why that is
sound is stated once, in `backend_rename`'s doc: the spec's meaning reads
and writes registers only through those fields and gives no register but
r0 a meaning of its own, and the lemma's claim is closed under the
renaming. **One lemma per rule, not per immediate** (#237, #252,
`backend_consts`): a rule whose meaning takes its immediate as a word and
whose code puts it only in an `XORI` or `ADDI` immediate field or a shift
amount `sh` (`xori`, `xorhi`, `addi`, `sllx`, `srlx`, `rotl`, `rotr`) is
proved once, with the immediate a free word `k` in its stated range (the
field's width, zero- or sign-extended) and those fields its low bits,
read by the encoder as a term (`pisa_word::Free`; a shift or rotation by
a term below 32). A shift's meaning at a free `k` is the choice of the 32
R-MIR shifts by a number (`rules::shifted_by`), which is the shift by
`k`. Each instance is checked with no solver (`backend_consts::instance`):
its canonical words are the rule's words at `k` = 0 with only those
fields changed, and each holds bits whose extension is the instance's
`k`. `exch` is proved once too: its address is base + 1 for a free base,
its data words held as the encoder holds a stack above a free base
(#144), with the premise 1 ≤ base + 1 < 2^31 − 1, which makes that model
exact; each instance's address must be in that range. Why all of this is
sound is stated once, in `backend_consts`'s doc.
The test
`the_renaming_check_passes_real_instances_and_refuses_near_misses` (Tier 1)
checks every real instance and refuses a wrong register, a wrong constant,
a wrong rule, and a renaming of two registers onto one, onto r0, or one
that moves r0; `the_immediate_check_passes_real_instances_and_refuses_near_misses`
(Tier 1) refuses a wrong immediate or shift amount, one out of the range,
an `exch` address out of its lemma's range and a wrong rule.
Its code sits at program
index `backend_rules::BASE` (64), not 0, so `rotlv`'s relative `BNZ`/`CBNZ`
offsets are proved away from the start. From any machine (every register
and data word free, the temporaries 0), the instance's words, read with the
spec's encoding, reach their end on every path with the meaning in the
target and every other register and data word unchanged (free words at
data addresses 0, 1 and `exch`'s address; code that reaches past the
machine's memory stops with `TMem` and fails its lemma). A template names
no register but by its roles. The test `backend_rule_lemmas_are_proved`
proves the canonical lemmas the programs use. Over the
whole cold solver suite the rule and backward rule lemmas went from
16,002 distinct lemmas (one per instance) to 2,404 (one per rule,
constant and register aliasing; #214, a count from before #231); the
backward ones are gone since #231 (`sim_back`), so 1,654 rule-lemma
queries remained, and 823 since #237's general rules (`xori`, `xorhi`,
`addi`: one lemma each).
The lemmas a `backend-sim` certificate rests on travel with it
(`Certificate::lemmas`): `cert::prove_in` proves them first, and the claim
is not proved unless they all are.

**The per-program check, no solver** (`backend_struct::check`). For
every code and every block: every update and swap has exactly one step,
and so has every piece of condition code; the steps lie end to end from
the block's body label (a call is its code: three words, or a long
call's, `backend_link`); each instance cites a
rule of the table with fitting operands, its temporaries distinct and 0,
no r30 or r31; the program's words at its place are exactly the
instance's words (its lemma's); and the instances' meanings, run in order on normal-form terms
(`backend_terms`: sums and exclusive-ors as sorted combinations, the
other operators with sorted operands where they commute, constants folded
by `recant_mir::eval`), end with the statement's result in the homes and
every other register and data word as at the start (a condition code:
the condition, or its negation, in the condition register, or that
register 0 again). A spill move's address must be a constant frame word.
Two terms are equal only when their normal forms are: the check may
refuse a correct program (it refuses none of the compiled programs),
never pass a wrong one, given its rule lemmas and given `backend_terms`.
**`backend_terms` is trusted code:** its constructors are the only
identities the composition uses, so a wrong one could pass a wrong
program. The tests pin it: `checker::normal_forms_have_r_mir_words` checks
every normal form against `recant_mir::eval` on 2,000 expressions and their
updates, `checker::normal_form_laws` the laws one by one (`<` and `-` do not
commute, shifts by 32 or more are 0, rotations are mod 32, `==`), and
`checker::wrong_instances_recorded_with_their_code_are_refused` changes a
program's code and its recorded step together, so that only the
composition can refuse it. The test `every_compiled_program_passes_the_structural_check`
prints the steps, the instances and the time.
**`backend_terms_bits` is trusted code too** (#751): its
`possible_bits(t)` is a mask of the bits that can be 1 in `t` (the
term's structure, cut to `bit_mask(term_max(t))`), and `backend_terms::bin`
writes `a | b` as `a ^ b` when the two masks share no bit. A mask too
small could pass a wrong program, so `backend_disjoint_or` pins it: Z3
proves each transfer function (`<<`, `>>`, the constant rotations, `&`,
`|`, `^`, `*` by a 0/1 or 0 factor, `!` and `<`, the `term_max` cut) and
the identity `a | b = a ^ b` for disjoint masks, refutes the overlapping
`(x << 16) | (x >> 15)`, and the structural check refuses a forged split
of it. Each mask is a subset of the backend's own
(`select::patterns::possible_bits`), so every `|` the backend splits is
an `^` here.
**AND-NOT** (#760): `backend_terms::bin` writes `a & (u32::MAX ^ y)` as
`a ^ (a & y)` and `(u32::MAX ^ x) & (u32::MAX ^ y)` as
`u32::MAX ^ x ^ y ^ (x & y)`, the backend's own selection
(`select::patterns::match_andn`), when `a`, `x` and `y` are leaves (a
constant or an atom under `!` and shifts only): a rewritten result is an
exclusive or, never a leaf, so a chain `a & !y0 & ... & !yn` rewrites once
and its term stays linear. `term_range` keeps the bound
`u ^ (u & v) <=ᵤ u` of that shape, and `k ^ (k & v) <=ᵤ k` as its
instance `u = k`, so `m[5 & !y]` and its chains stay proven in bounds.
`backend_andn` pins it: every pair of an enumerated operand set passes the
structural check (register and memory modules), so do chains of 24
AND-NOTs and chained masked addresses, a forged `a ^ (a | y)` is refused,
and Z3 proves both identities and the bound `x ^ (x & y) <=ᵤ x` and
refutes the forged identity.
**Nonzero-difference conditions** (#769): a condition step may leave
`a ^ b` in the condition register for a condition `a == b` (negated) or
`!(a == b)`: `backend_struct_cond` tries it after the condition and its
negation, as `CondForm::XorDiff`, and records `Effect::Cond(a ^ b, _)`
for the simulation. `BlockFacts` keep `(register, negated, form)`, and
the flow check requires a jump's tail and every landing's head to agree
on all three. `backend_cond_xordiff` pins it: `if`s, loop entries,
memory, park and spilled modules pass; a form mismatch, swapped cases and
forged `a + b` and `a ^ (b ^ 1)` code are refused; Z3 proves their
certificates.
**Range contract** (#793): an access in `Compiled::unmasked` reads
`m[i]` where its R-MIR address is `i & (2^k - 1)`. `backend_struct_range`
checks the lists' form only (sorted, a contract, a mask with
`2^k <= msize`, facts in range) and lets the unguarded access take `i`'s
term, recording `Span::below`. The facts are an untrusted tracker's:
`sim_range` assumes the masks' bits 0 at `main`'s entry, assumes each
block's facts at its start, claims them at each edge, and claims
`i < 2^k` at each unmasked access (backward: the undone start must meet
it). With no mask and no unmasked access every query is as before.
`backend_range` pins it on `crc32::checksum` at cap 43 (2,838 PISA-T
steps, 3,046 plain) and a spilled loop; Z3 proves both forms and refutes
facts without `Le(rem, n)` or `NonZero(n)` and a widened mask.

**Composed with the simulation.** `sim_backend::backend` runs the
structural check first, and then each statement's code as its effect on
the homes (`backend_struct::Span`): the `sim_call::Segment` hook replaces
the words of a span by the R-MIR update when the machine meets the
span's start (BR 0, every register and frame word but the homes, r30 and
r31 0). It also runs each path of a branch pair as its flow lemma says
(`sim_jumps`): at the path's start with BR 0, under its case of the
condition register, the machine goes to the path's end unchanged, or, on
a conditional entry's come-from path (`cond-entry`, `far-entry`,
`far-entry-or`, #233), stops there with `TCome` as the run's own step
would (`pisa_hook::Replaced::Stop`: the kind, the machine before the
step, and the come-from's word). Z3 is left with what needs a relation,
not a template: the call summaries (the callee's entry and exit relation
on r30, r31 and the stack, at every call depth), and the claim itself at
each block start.

**Condition code as spans** (#183). The head and tail condition code is a
span too (`Effect::Cond`): a tail's code takes the condition register from
0 to the word of the fork's condition (or its negation, as the
straight-line check found), a head's from that word to 0. The hook runs a
tail's span only when the register is 0, and a head's only when the
register holds the condition's word on the homes as the same term (the
tail's, carried unchanged by the branch pair); else every word runs. The register's word is
the R-MIR encoding's (`rmir_word`), and the structural check proves the
code against `backend_terms`: the two agree because each agrees with
`recant_mir::eval` (`checker::normal_forms_have_r_mir_words`, Tier 1, on
2,000 sampled expressions; `encoder::rmir_encoding_agrees_with_the_interpreter`,
Z3, on the example programs). This is the same reliance the statement
spans had before (#170), now also for comparisons and `!`.

**`backend-back-sim` by effect** (#183). The backward run undoes each
span as its effect (`sim_back`, `sim_call::effect`): at a span's end, with
the machine as the span's start needs, an update `x op= e` becomes
`x op' e` with `op'` the encoding's own undoing operator
(`rmir_word::undoing`, which the `folds` test proves), a swap swaps again,
and condition code clears or sets the condition register the other way.
An update that reads the home it updates is not undone this way (every
word runs). The forward and backward runs share `rmir_word::Known`, so an
undo gives back the word before as the same term, and Z3 has no algebra to
do. What makes it sound needs no backward lemma (#231): the forward
rule lemmas and the spec's proved law R-STEP (`fwd_then_bwd`) give the
backward run of a span's words from its effect back to its start; the
argument is stated once, in `sim_back`'s module doc. (From #183 to #231,
each rule instance also had a backward lemma, proved with Z3: 1,176
queries and 65.7 s of solver time in a cold suite, all of it implied by
the forward lemmas.) A `backend-back-sim` certificate carries the forward
rule and flow lemmas. The word-by-word form
(`sim_backend::backend_back_words`) runs in the audit. Before this,
`qr_rounds_a` timed out when the backward run went word by word from a
span's effect: each update's word was a new defined name, so the backward
words built `(x + e) - e` and the like as nested terms over the rotations
(`rotlv` runs a branch loop), and Z3 had to search the algebra back; the
shared fold table removes that work.

**What still uses Z3, and why** (#183):
- **The lemmas** (rule, flow): each proved once per
  canonical instance (rule: canonical registers, and a free immediate
  for `xori`, `xorhi` and `addi`, #237, a free amount for the shifts and
  rotations and a free address for `exch`, #252; flow:
  canonical placement and registers, #216), cached. A long call's link
  lemmas stay at their real indices.
- **The call summaries.** A call is replaced by the callee's entry and
  exit relation: the homes hold the R-MIR call's words, r31 holds
  `(c - e) - L` for the link `L` at entry, r30 is back at a base that is
  `main`'s stack start or the caller's base plus `LINK_WORDS`, and the
  stack above it is 0, at every depth, by induction over the run. This is
  a relation between the R-MIR call's free outcomes and the machine,
  with a free link and base, not a fact about a piece of code: the `call`,
  `entry*` and `exit*` templates fix the words and operands, but no
  template can state the callee's whole relation. Z3 checks each site's
  entry obligation and the exit relation the claim assumes.
- **Not the come-froms of a conditional entry** (#233). Their template
  states each stop (the come-from's line, and the branch whose offset is
  in BR there, or BR 0), and the flow lemma proves it: the run stops with
  `TCome` at that come-from with that BR and every register and data word
  unchanged. So the forward run takes the stop as the lemma says, and the
  backward run takes each path, from a landing or a stop, from its end to
  its start, by its forward flow lemma and R-STEP (since #231 for the
  landings; `sim_jumps`'s module doc states the argument, and what
  happens to a case no path covers). A start whose cases do not cover
  every machine, and an end whose cases overlap or read two condition
  registers, still run word by word.
- **The claim at each block start** (the relation of the homes), and each
  segment's guards against the R-MIR run.

**The cross-check.** The whole-function `backend` and `backend-back` and
the word-by-word `backend-sim` (`sim_backend::backend_words`) left the
solver suite for the audit run: `cargo test -p recant-smt --test
backend_audit -- --ignored --nocapture` (its own binary, a declared
opt-in). On every compiled program, the structural check passes and so
do they.

**The cross-check covers the suite too.** `backend_audit` also builds the
whole-function `backend` of each loop-free algorithm of the differential
suite and requires it proved or undecided within its limit, never refuted.
And it holds the gaps fixture's cross-check (#196): the solver suite's
gaps test tries a whole-run backend form only where the simulation form
is not proved, so `backend_audit` proves both forms of each loop-free
gaps function's `backend` and `backend-back` claims; wherever both
decide they agree, and neither is refuted or vacuous.

**Control flow, matched and composed** (`backend_flow`, #176). The rule
table's other part, `recant_backend::rules::flows::FLOWS`, states every
piece of control-flow code once: the branch pairs (`jump`, `cond-jump`,
`cond-entry`) and their far forms (`far-jump`, `far-jump-or`,
`far-entry`, `far-entry-or`), the call site (`call`: `SWAPBR` and the
link through r31; long: `call-up`, `call-down`, #206), a procedure's entry and exit (`entry`, `entry-save`,
`exit`, `exit-save`) and `main`'s stack start and end (`main-start`,
`main-end`, `main-halt`). Each template is code in pieces over register
roles (`c`, `lk`, `sp`), label roles and `k`, with the paths it takes. The
backend emits every piece of control flow from it and records each
instance (`Compiled::flows`). The check places each instance (each piece
at its first labelled line's asm label), requires the program's words
there to be exactly the instance's, its operands the layout's (`c` the
condition register, `lk` r31, `sp` r30), and no two pieces at one index;
then for every block it follows the template paths from where the body
and tail code end, on the condition register's two cases, and requires
them to end where R-MIR goes: the landing block's head code for the label
R-MIR takes, or a `TCome` where a conditional entry asserts falsely; the
landing's head code must clear the condition the tail computed. The begin
block must start after its entry code (`entry-save` exactly when the
code calls, with `regs::LINK_WORDS`; `main-start` with
`Layout::stack_start` when `main` calls and `stack_start > 0`, else nothing
at 0, #689), each call must be a `call`, `call-up` or
`call-down` of the R-MIR callee,
and each ending tail the code's exit. No piece may be left over. Each
placed pair rests on a lemma (`backend_rules::flow_lemma`, claim
`BackendFlow`) of its canonical instance: its words, a
`HALT` at each path's end, and from any machine at a path's start (BR 0,
every register and two data words free) with the condition register as
the path says, the run reaches the path's end with every register and
data word unchanged, or stops with `TCome` at the come-from the template
states, with the BR it states, every register and data word unchanged
(#233). A long call's two link
stretches are lemmas too (`backend_link::link_lemma`, claim
`BackendFlow`), proved at its real indices with its callee's real entry
and exit: from any machine at the stretch's start, BR 0, the run reaches
its end with r31 plus `entry - site` (to the `SWAPBR`) or `exit - site`
(after it), what the near call's `ADDI` adds, and every other register
and data word unchanged. The straight-line check takes a call's end from
its recorded instance (`backend_link::call_ends`); the flow check then
matches its words. `long_calls.rs` pins it: a program over 40 K
instructions with long calls both ways, and a real program with the far
conditional jump and the other label's stub (`far-jump-or`; no lifted or
suite function needs that form, so it is the spec/lang ChaCha20 quarter
round run 3000 times in an arm), run both ways and checked; their lemmas
and the long calls' simulation certificates proved; wrong link offsets
and a long call without its chunks refuted; and chunks, templates and
each `ADDI` of the code changed, refused. `backend_flow` is trusted code
in the same way as `backend_terms`. The tests pin it:
`flows::near_misses_of_the_flows_are_refused` (Tier 1) and
`flows::tier2_near_misses_of_the_far_flows_are_refused` with wrong
templates, operands, labels and branch offsets, near and far;
`flows::wrong_facts_are_refused` with the straight-line check's facts
changed so that only the composition can refuse them (a conditional jump
whose condition and both landings are negated together: the landing
check; one landing negated: the polarity check; a conditional entry and
every jump to it negated together: the assertion check); and
`flows::wrong_flow_templates_are_refuted` the lemma (since #233 also a
stop where the run goes on, a stop with the wrong BR, and a stop at the
wrong come-from).

**Flow lemmas once per relative shape** (`backend_place`, #216). A
pair's lemma is proved once per template, relative shape and register
aliasing, not once per placement. The canonical instance has the same
template, its pieces moved so that the first starts at
`backend_rules::BASE` (the offsets between them kept), its labels named
by their roles, and its registers renamed in order of first use (r0
kept, as `backend_rename` does for the rule lemmas). The trusted check
(`backend_place::moved`, no solver): the same template; every piece
start moved by one shift; the registers by the renaming; and the
instance's words are the canonical words, word by word with the same
instruction, every register field renamed and every offset equal
(`backend_rename::renamed`). Why the moved run is the instance's run is
stated in `backend_place`'s module doc. A long call (`call-up`,
`call-down`) stays at its real indices: its words name labels outside it (the callee's entry and exit)
as absolute indices, so its shape is the callee's distance. In the cold
solver suite the flow lemma queries go from 2,630 to 520 (#216).
`flows::the_placement_check_passes_real_instances_and_refuses_near_misses`
pins the check: every real pair passes; a piece one word off, another
template of the same shape, another register, and a call moved one word
or with its callee one word off are refused.

**Left (#160).** The backward branch-pair paths as template data.

## The structural lift check (`lift_rules`, `lift_struct`, `lift_cfg`, issue #178)

recant-lift states its instruction rules once, as data
(`recant_lift::rules::RULES`: each rule's name, its form, an expression of
`recant_lift::ops` or a restoring division of `recant_lift::divide`, and
its preconditions). The lifter emits every instruction by its rule (in
an in-place loop: inlined at each read, or as an update) and records the
rule of each value (`Lifted::rules`) and each value's ancilla
(`Lifted::values`).

**Lemmas** (`lift_rules::lemma`, claim `LiftRule`). Each real instance is
proved once: the rule, the instruction as this crate's reader reads it
(opcode, flags, widths, constants, `range` attributes) with its local
operands renamed, and the rule's expression on placeholder operands;
deduplicated by query text and cached. For each local operand, bits, a
poison flag and a word below `2^w` that is the bits' zero extension unless
the operand is poison: under the rule's preconditions (each LLVM undefined
behaviour, by name: `DivisorNonzero` for `udiv` and `urem`), the rule's
R-MIR word (`rmir_word`) is below `2^w` and, unless the reading's result is
poison, the zero extension of its bits. `freeze` takes the lifted word as
the word it picks for a poison operand (LLVM allows any). The checker
matches each instruction to its rule by its own reading
(`lift_rules::matched`) and refuses a rule whose preconditions are not
LLVM's for that instruction.

**The check** (`lift_struct::check`, claim `LiftStruct` for its
certificate, which is proved exactly when its lemmas are). Loops are in
the next two paragraphs. The program must be `C;
out ^= r; inv(C)`. `C` is walked in step with the function's control flow
from the entry: each instruction's rule is the one the lifter cites, and
its statement is the rule's template on the operands' variables into the
value's own fresh ancilla (a division: its steps on distinct scratch
ancillas, the copy, the steps undone); each edge copies each phi's
incoming value (no copy for a 0); a conditional branch is `if c then T
else F fi c` with each arm the edge's copies and the blocks up to the
immediate post-dominator (`lift_cfg::ipdoms`); the return is at the top
level. On each path each ancilla is written once, from 0, so by the lemmas
each value's word is its bits unless it is poison; `C` never touches `out`
or the inputs, so `inv(C)` (`lift_cfg::inv`, core.bend's, written again
here) gives back the inputs and every ancilla 0. An erased program (#762,
`Lifted::erased`) ends with a closed-form erase `E` instead, checked by
its own rules (`lift_struct_erase`: a symbolic run of `C`, the copies and
`E` path by path, exact syntactic terms, the loop's exit from the
checker's own reading with a loop-exit lemma, `lift_erase_loop`; every
ancilla 0 at the end on every path, no input or output written). A
store-through wrapper is never taken for an erased program and must end
with `inv(C)` (`lift_mem_shape`). The module must be
`recant_mir::lower` of the program: the lowering is trusted here and
proved by the `lower` certificates.

**Widths and phi entries** (#572, `lift_struct_widths`, trusted). Before
the walk, `check_unrolled` checks the reading itself, and refuses with
the function, the value and both widths:
- each use of a local value is at the width of its one definition (its
  parameter, phi or instruction): a binary operation's and a `freeze`'s
  operands and an intrinsic's arguments at the instruction's width
  (`abs`'s flag at 1), a compare's at its operands' width, a cast's at
  `from`, a `select`'s condition, a branch's, an `assume`'s and a guarded
  panic's at 1 and its values at the instruction's width, a run-time
  load's or store's index at `from` and a store's value at the
  instruction's width, a phi's incoming values at the phi's width, each
  returned word at its width in `Func::rets` (no more words than it);
  a use with no definition is refused;
- each phi has one entry for each edge into its block and none for
  another block, and two entries for one block (a block of two edges to
  it) hold one value, as LLVM's verifier requires.

Why: each lemma takes operand `k` as a word below `2^w_k` that is its
bits' zero extension, `w_k` the width the instruction states for that
use, and the walk discharges that premise from the operand's definition;
the two widths must be one. A width alone discharges it, so before #572
the certificate rested on the readers' gates for every width:
#566 found that `lift_struct::check` passed `crc32_step` with its
`select`'s `i1` condition swapped for the `i32` `%0` (the lemma's
premise `x0 < 2` was given by nothing) with a certificate byte for byte
the original's. With the gates bypassed (an edited reading, and the
lifter's name rule off), the structural check passed 177 of the 2,180
swap mutants of the real functions on x86-64 and 181 of 2,695 on RV32IM,
each with its original's certificate text, and the pass refuses all 358.
The phi entries: a phi with an entry for a block that is no predecessor,
or a predecessor named twice (with one value or two), passed with the
original's certificate (the walk copies the entry of the block it comes
from); `llvm-as` rejects each, and both readers read each today. The
pass only refuses: no certificate text changes. The `lift-sim` and
`lift` encoders check the same widths on their own (`llvm_bv::operand`,
`llvm_walk`), with no code shared, so one fault does not weaken both.

**In-place loops** (#180, `lift_loop`). A block that jumps to itself is
`from k == 0 do k += 1; U loop skip until c`. The entry edge's copies
write the phis' ancillas (the loop's state); the counter `k` is a fresh
ancilla, the entry assertion exactly `k == 0`, the return block empty and
the body's first statement exactly `k += 1`, so `k` is the checker's own
count: 0 on entry, `n + 1` by the back edge, never 0 again under
`pre_*count` (each loop runs at most 2^32 - 1 iterations). Each body
instruction is an update `x op= e` of a state variable holding its operand
(32-bit `add`, `xor`, `sub`, `fshl`/`fshr(u, u, n)`), proved by its update
lemma (`lift_rules::update_lemma`: the update's R-MIR word, by `apply`, is
the reading's bits), or pure: no statement, its rule's template rebuilt at
each read. A read of a state variable checks that it still holds the value
read. At the body's end each phi's back-edge value is in its ancilla, and
the exit test is the branch's condition (its `not` when the loop exits on
false). The lifter's stated header (`Lifted::headers`) must be true at the
top on entry and by the back edge: `Count` at the counter and only there,
a `Value` only where the checker knows the variable holds it, `Zero` only
where the path wrote nothing, the path's own facts; every header must be
met. After a loop a branch on a loop value is on a fresh ancilla holding
the condition.

**Shift loops** (#198, `lift_loop`, `llvm_summary`). `lshr i32 u, 1` is
also an update, `x rotr= 1`, where `u` is even: in the body when `u` is a
phi even at the top (`llvm_summary::even_at_top`: every edge into the
loop is taken only when `(u | …) & 1 == 0`, by the edge's own branch),
or in the loop's return block `r` when it is the back edge's value of
`x`'s phi and the loop goes on exactly while `u & 1 == 0`
(`llvm_summary::evens`); `r` runs only by the back edge, and the exit
test reads the state before it. Its lemma (`lift_rules::guarded_lemma`)
has the premise that the operand is even. An in-place loop may sit inside
an unrolled iteration: its header is that copy's (`b~j`), checked in the
iteration's path as any other. The bound lemma reads each self-loop left
in the unrolled function by its summary (`llvm_summary::summarized`): a
shift loop leaves with `x = x.in >> n`, `n < 32` free, and any other
self-loop from any values of its phis; then `llvm.assume` that it leaves.
Every run of the function is a run of the summary, so the summary's bound
is the function's.

**Unrolled loops** (#180, `lift_marks`). The check unrolls the reading by
the statement (`llvm_unroll`, its own code). Each iteration's copy of the
header starts with the mark and each `Beyond` block is the stop: two
control templates of recant-lift's table (`rules::mark`, `rules::stop`),
matched structurally (the mark on a fresh counter, where the stated header
must hold) and proved once each on their R-MIR lowering (`lift_marks::mark`:
from `k` = 0 the mark ends with `k` = 1 and nothing else changed, never
stopping; `lift_marks::stop`: every run stops with `SAssert`). A stop ends
its arm: it constrains no join. The whole-function claim that the stated
unrolling is enough stays one lemma per function (`lift_marks::bound`,
claim `LiftBound`: on every input meeting the preconditions the unrolled
LLVM function never reaches `Beyond`), so no valid run reaches a stop.

**What stays on Z3.** The lemmas: the rule and update instances, the two
templates, and each unrolled function's bound. The bound lemma is a claim
on the whole unrolled LLVM function (it is not a template: it is about the
inputs, not the code). Its query is a fresh solve (`cert::two_checks`)
when the function has no `mul`, and the claim alone in a `(push)`
(`cert::each_check`) when it has one (#198). It is one formula in either
form, so the choice changes only what Z3 decides: in the incremental mode,
Z3 leaves `gcd`'s bound unknown at the long limit (2,000,373,391 rlimit,
418 s), and the fresh solve proves it in 12 s (56,406,536). The fresh
solve bit-blasts `ops_pow`'s products and runs out of memory. The polarity
of the claim is guarded by `every_loop_lemma_proves` (a flipped claim is
refuted on `ops_const_loop`), not by the wrong-bound tests. A function of
one parameter that divides by a run-time value has its bound checked in
pieces of that parameter (`lift_pieces`, #240): `x = 0` and each top set
bit of `x` first; a piece undecided at `lift_pieces::SPLIT_RLIMIT` is
split in two by its next bit, recursively, to at most
`lift_pieces::MAX_SPLIT_BITS` bits (the last split tried at the caller's
limit). Each piece is a fresh solve. Coverage is proved per certificate:
the bound's own query is the claim that its top pieces cover every word
of `x`'s sort, and each split has the lemma that its halves cover its
piece. The suite's `isqrt_newton` (five chained 32-bit `udiv`s) is
unknown whole at the long limit, and proves in pieces; the pieces are now
its fallback. **The bound by per-step facts** (`lift_steps`, #241): where
the lifter's rule states per-iteration levels (`recant_lift::Steps`,
untrusted), forward (Newton) or backward (Euclid, #243), the checker
proves the entry, each step and the exit (backward: the base and the
top), each a query in the integer reading of the IR (`llvm_int`: each bit-vector
function by its SMT-LIB definition, one table; `llvm_int_walk`), and
composes them (the `lift_steps` module doc). Each function and width the
facts read has its own lemmas, `bv2nat` of the bit-vector function equal
to its integer meaning, decided by Z3's integer solver for bit-vectors
(`llvm_int::lemmas`); a shift's lemma is split by its amount (`b = k` for
each `k` below the width, and `b >= w`), since Z3 decides no whole 32-bit
`bvshl` lemma, and each case decides at once. The bound rests on these
lemmas. A differential test against concrete words checks the table with
no solver as well; it is a test, not part of the proof.
`isqrt_newton`'s bound proves this way: 6 facts and their reading lemmas,
each well under a second, against 166 pieces and about 727 solver-seconds
(#240). When a fact or lemma is not proved, the bound lemma as before
decides, so a near miss is still refuted with its counterexample. The suite's
`gcd_euclid` (46 chained `urem`s, two parameters) proves backward, by its
Fibonacci levels (Lamé): 48 facts and two reading lemmas (`bvurem`, `=`
at 32 bits), in place of the whole query at the long limit (#240); the
whole query is its fallback. A division's lemmas are its chain's (#158,
next).

## Shifts by a value (`lift_shift`, issue #367)

A shift by a value has two forms, one rule each (`shl`, `lshr`, `ashr`,
`recant_lift::rules::Form::Shift`). The rule's template
(`lift_rules::matched`) is its one expression, `recant_lift::ops::shifted`:
by a value, the `|` over every amount `k < w` of `(n == k) * shift_k`. A
loop lifted in place reads it as before (`lift_loop`, `Loc::Pure`), with
the same lemma. Outside such loops the lifter emits the step form
(`recant_lift::rules::shift_steps`: `m ^= 1; m rotl= n`, then `t ^= a *
m`, or `t ^= a & (0 - m); t rotr= n` and, for `ashr`, the sign word), and
`lift_struct_match` takes it (`lift_shift::chosen`) when the statement is
not the expression's (the lifter never emits the sum there; accepting
it is defensive, each form with its own lemma, and a Tier 1 test passes
it). The match (`St::shifted`) wants exactly the steps,
`t` the value's fresh ancilla and `m` a fresh ancilla of no value, read by
no operand and written on no path before; `m` is then written, so nothing
writes it again, and the loop relation must state it as no LLVM value at
any loop top after it (a stated `Zero` is refused). The lemma is the
lift-rule lemma (`lift_rules::lemma`), its word `t` after the steps from
both words 0, each step R-MIR's update (`rmir_word::update`: a rotation by
the low five bits). Z3 decides each instance at once (882,780 rlimit at
most, the 32-bit `shl`). Tests (`tests/certs/lift_shift.rs`): near misses
of the steps refused (a turn the wrong way, the low mask for the high one,
the sign word dropped, a turn missing, a value's ancilla for `2^n`,
another shift's `2^n` word for this one's, a later write from 0 into a
used one: the lemma's premise that `m` starts at 0), the
loop fixture checked (Tier 1), and with Z3 every shift lemma proved and
each op's lemma refuting a changed template.

Funnel shifts by a value (`fshl`, `fshr`, `Form::Funnel`, #608) follow
the same split (`ops::funnel` in in-place loops, `funnel_template`
outside via `lift_shift::chosen`, `tests/certs/lift_funnel.rs`). In
`lift_struct_match` (#608), `ctpop_pair` matches single-use adjacent
`llvm.ctpop` + `icmp eq 1` / `icmp ult 2` (`ctpop.eq1`, `ctpop.ult2`),
checks both rule citations and the absorbed `ctpop`'s absent ancilla,
and proves `ctpop_lemma` against the two-instruction `llvm_bv` reading
(`tests/certs/lift_ctpop.rs`).

## The division chain (`lift_div`, issue #158)

Z3 decides no lemma that links a 32-bit run-time `bvudiv`/`bvurem` to
anything else, at the pinned version and rlimit 2,000,000,000: the
whole-division lemma, `bvurem` of a 20-bit or wider prefix against one
step (12 bits: 35,830,155), Euclid's equation `a = q*b + r` against
`bvudiv`/`bvurem` (even at 16 bits), and the same with Z3's polysat and
intblast engines, each past 60 s or more. So a division is never one
lemma. The proof is given and checked:

- **The reading** of `udiv`/`urem` in these lemmas is Euclid's
  (`llvm_bv::euclid`): fresh `q` and `r` with
  `zext(a) = zext(q)*zext(b) + zext(r)` and `r < b`, when `b != 0`. For `b != 0` the quotient and
  remainder of unsigned division are the unique such pair, so this is
  exactly LangRef's `udiv`/`urem` (and SMT-LIB's `bvudiv`/`bvurem`). It
  is not a new trusted fact, only another, equally faithful reading.
  Division by 0 or by poison is immediate undefined behaviour, already
  the named precondition `DivisorNonzero`. A Z3 test pins the two
  readings equal at 8 bits
  (`lift_div::the_euclid_reading_is_smtlib_division_at_8_bits`). Every
  other query (the whole-function and simulation forms) keeps
  `bvudiv`/`bvurem`, which Z3 decides at the widths and forms it proves
  today, so no claim gets weaker; the flags are stated once for both
  (`llvm_ops::division`).
- **The templates** are the lifter's rule table's
  (`recant_lift::rules::div_load`, `div_carry`, `div_take`, `div_end`,
  #366); `recant_lift::divide` composes them, and the checker composes
  them again itself (`lift_div::chain`): the load `R ^= a` on scratch
  `s0`, then for each bit `i` from `w - 1` down the carry `Q ^= c_i` on
  scratch `s1` and the take `R -= t_i`. The structural check refuses a
  division that is not this chain on two distinct fresh scratch
  ancillas, so each step's index and operands chain by construction. A
  constant divisor (`div_const`: a power of two at any width, or at 16
  bits or fewer a constant whose reciprocal's product `(2^w - 1) * M`
  fits in the word)
  is one expression with no step. A `udiv` and a power of two's `urem`
  have one lemma (`by a constant`): the end lemma with no chain. A `urem`
  by a reciprocal, `a - qe * k` as the template states it, has two: its
  quotient lemma (`quotient by a constant`: `qe` is the Euclid quotient of
  the dividend's word, any word below `2^w`, so poison too) and its end
  lemma with that quotient as `c0` (`by a constant from its quotient`).
  The claim of the one and the premise of the other are one term
  (`lift_div::word_quotient`). As one
  lemma, `urem i16` by 19 took 80,934,240 (81% of `ATTEMPT_RLIMIT`); split,
  the opt-in sweep (`lift_div_sweep`: every divisor up to 256 at 8 and 16
  bits and 13 larger 16-bit ones, 1,224 lemmas) has its worst at 14,750,832
  (14.8%, `urem i16` by 9's quotient), and every lemma at 8 bits is below
  210,000. The reciprocal whose product passes the word (its high word
  from 16-bit products) is not used: at 32 bits Z3 answers `unknown` on
  its lemma at `ATTEMPT_RLIMIT`.
- **Floor** at `i` for a 64-bit `P`: `P <= zext(a >> i)` and
  `zext(a >> i) - P < b`. With `P_i = (q >> i)*b`: `P_w = 0`, `P_i = 2
  P_{i+1} + q_i b`, and floor at 0 is the reading's equation.
- **Floor lemmas** (`floor i/w`, the reading only): floor at `i` with
  `2P + q_i b`, and `P <= zext(a)`, give floor at `i + 1` with `P`. So floor
  holds at every bit, bottom up.
- **Step lemmas** (`step i/w`, the carry and the take at `i`, applied as
  the template states them, `rmir_word::update`): from
  `zext(R) = zext(a) - P 2^(i+1)` (`P <= zext(a >> (i+1))`), floor at `i`
  with `2P + q_i b` and bit `i` of `Q` clear, the carry sets bit `i` of
  `Q` to `q_i` and the take leaves `zext(R') = zext(a) - P_i 2^i`. Top
  down from the load (`R = a`, `Q = 0`, `P_w = 0`), after the last step
  `R = r < b` and `Q = q`.
- **The end lemma** (the instruction): from those facts on `R` and `Q`
  (`Q` below `2^w`), the end template's word is the reading's bits unless
  poison, below `2^w`, and floor at 0 holds for the reading.

The composition is the checker's induction over `i`; the lemmas are its
instances, each proved once through the cache. With a poison operand the
chain holds for the operands' words and their own Euclid pair (it gives
the bounds). Cold (#366), the largest 32-bit step lemma is `step 2/32`,
7,931,518 rlimit and the end lemmas 986,998, far below `ATTEMPT_RLIMIT`;
the divisions by a constant are swept above. The
near misses
(`lift_div::near_misses_of_the_division_chain_are_refused`): a step
missing, a carry at the bit above its own, a take of the bit above its
own, `b > R >> i` for `R >> i >= b`, `udiv`'s end as `urem`'s, two steps
swapped. A `udiv` whose end reads the remainder, a take of the whole
quotient word (refuted by its step lemma, the only proof of the
remainder) and a magic number off by one are refuted by their lemmas.

**A chain of fewer steps** (#797). By a constant `c` with no reciprocal
the lifter may emit only the steps of bits `bits - 1` down to 0. The
structural check takes such a chain (`lift_div::chosen`) only when its
own bound `A` of the dividend (`llvm_div_bound`, one pass in definition
order, no `nuw` or `nsw` read) is at most `A' = min(2^w - 1, c 2^bits -
1)`. Its lemmas are `bits` step lemmas, `bits - 1` floor lemmas, the
end lemma, and the **top lemma** (`top bits/w by c`): a dividend word
at most `A'` has a Euclid quotient with no bit from `bits` up, so
`P_bits = 0` and the load is the state before step `bits - 1`. The
bound is trusted static analysis inside `lift-struct`. `lift-sim` takes
none on trust: the effect's guard (`rmir_div`) states `a <= A'`, and
each bound it uses at a loop top is assumed there and claimed at every
arrival (`sim_lift_div`). Tests: `tests/certs/lift_div_bound.rs`.

**`lift_struct` (with `lift_struct_path`, `lift_struct_match`, `lift_struct_region` and `lift_struct_widths`), `lift_loop`, `llvm_summary` and `lift_cfg` are trusted code.** The certificate no longer rests on the readers' gates alone for the widths of its operands, nor for a phi's entries (`lift_struct_widths`, #572: `tests/certs/struct_widths.rs`, a near miss for each kind of use and each phi rule on an edited real reading). The tests pin them:
`lift_checker::near_misses_of_the_lift_are_refused` (a wrong rule cited,
operands swapped, a literal + 1, the uncompute half short, `out` copying
0, two values with one ancilla), `copies_of_constant_phi_inputs_are_checked`,
`near_misses_of_copies_assertions_and_scratch_are_refused` (a phi copy of
another value, `fi 1` for `fi c`, division scratch aliasing another step's
or a value's ancilla),
`a_rule_with_the_wrong_precondition_is_refused`, and with Z3
`every_lift_rule_lemma_proves`, `wrong_rules_are_refuted` and
`the_division_lemmas_need_their_precondition`. The division chain
(`tests/certs/lift_div.rs`): `near_misses_of_the_division_chain_are_refused`,
and with Z3 `every_division_chain_lemma_proves` and
`the_euclid_reading_is_smtlib_division_at_8_bits`. For loops
(`tests/certs/lift_loops.rs`): `near_misses_of_in_place_loops_are_refused`
(the counter stepping by 2, or second; `k == 1`; the counter not fresh; a
back-edge update dropped; the exit test negated),
`near_misses_of_the_stated_relation_are_refused` (the counter `Any`, a
second `Count`, a wrong `Value`, `Zero` for a written variable, a fact
added, a header for no loop), `near_misses_of_unrolled_loops_are_refused`
(the statement one iteration short or long, a mark that exits on 0 or
steps by 2, a stop that does not stop, a wrong exit mapping),
`near_misses_of_reads_and_back_edges_are_refused` (a later instruction
reading the old version of an updated value, a phi's back-edge value
moved, a statement in the return block),
`near_misses_of_freshness_joins_and_stops_are_refused` (an in-place or a
mark's counter on an input with the header moved too, a branch condition
copied into a written variable, one arm's value stated as held after the
join, an input stated 0, a stop on an input, a self-update),
`near_misses_of_guarded_rotations_are_refused` (on `gcd`, #198: a
rotation turned left, run unguarded in the body or dropped; the inner
loops' counters stepping by 2; an inner loop in another iteration's
place; a stale value read across an inner loop; a guard `u & 2` in the
reading, which no rotation is under and the bound does not read as a
shift loop), and with Z3
`every_loop_lemma_proves` and `a_wrong_bound_and_a_wrong_update_are_refuted`.

**Cross-check.** The whole-function `lift` certificates of the loop-free
functions run in the audit tier
(`backend_audit::whole_function_lift_certificates_agree_with_the_structural_check`),
and so do the `lift-sim` certificates of the functions with a loop
(`backend_audit::lift_sim_certificates_agree_with_the_structural_check`:
none proved in one form and refuted in the other). The audit tier, its
rule and its last run are in `scripts/ship/tiers.md` (#551). Where an
in-place loop is inside an unrolled one (`gcd`, `gaps::shift_in_loop`),
the two certificates share one bound lemma (The loop-top relation's two
gaps, #551, below): there the cross-check is two arguments on the
values, one on the bound.

## The rewrite certificate (`rewrite_cert`, issue #150)

A pass that rewrites code inside blocks (the linear-region pass of
`crates/recant-opt`) must keep the meaning of every block it changes.
`rewrite_cert::rewrite` takes the module before and the module after. The
two must have the same store and procedures, and in each procedure the
same blocks with the same heads, the same tail labels and kind, and the
same calls (procedure and direction, in order); else the certificate is
refused. For each block that differs, one query: from free words for the
head's values (and a free entry label for a conditional entry), under the
entry assertion,

- each call of the new block gets the same words as the same call of the
  old one;
- the new block leaves by the same label (the same choice at a
  conditional jump);
- its tail passes the same words.

The calls are not inlined: call `k` of both blocks gets one free outcome.
A call's outcome is a function of its words, so the claim, which holds
for every outcome, holds for the real one, and by induction on `k` both
blocks' real outcomes agree. So blocks in loops and recursive procedures
are certified like any other. The two blocks are encoded with
`rmir_block` and `rmir_word`, the words every R-MIR certificate uses; the
pass's own linear reading is not used. The pass's tests certify every
candidate it makes, kept or not, and every optimized program against its
original (Tests, `rewrite`). The e-graph pass (issue #152) rewrites
one update's operand, or removes an update that leaves its target as it
is; the same certificate proves each of its candidates (Tests,
`egraph_certs`).

**A block that can stop with `SAssert`** (#2087): a block whose update
reads a 64-bit division lane gets the queries of a module that parks
below, whose claim holds the stops, since the words-alone query does
not compare them.

**A module that parks** (`rewrite_cert_park`, issue #1049). A block of a
module with `park`, `wake` or `burn` may be entered with a parked value
and may hold flag and memory instructions, which a run of words alone
does not encode; and it would take `a += b ^ b` for nothing although that
stops with `SParked` when `b` is parked. So when either module parks,
every block that differs has two queries, forward and backward (the
inverted blocks, `recant_mir::invert::block`: `burn` runs as `unburn`),
each read with `rmir_state`'s park flags and data memory: free words, a
free flag per head value, a free memory (array and `msize`). The
certificate is refused unless the park-flag check
(`recant_mir::park::check`) finds no fault in either module. A module
that passes it never stops with `SParked`, forward or backward, from a
store with every variable live, so the query assumes that neither block
stops with `SParked` (`park_checked`) and claims the rest: each call is
reached by both blocks or neither, and then gets the same words, flags
and memory (its outcome shared: free stop code, result flags and
memory); both stop or neither, with the same code (`SNull`, `SMem`,
`SHorizon`, a callee's); when neither stops, the same label, words, flags
and memory. A module with no flag keeps the words-alone query above, the
same text as before, so a memory instruction there is still not encoded.

## The rule certificate (`rule_cert`, issue #152)

Each rewrite rule of the e-graph (`recant_opt::rules`, written once in the
language of `recant_opt::pattern`) is one query. Every variable and every
parameter of the rule is a free 32-bit word; the premises are its
conditions (a constant condition is not 0; `disjoint(?x, ?y)` is
`x & y = 0`); the claim is that both sides have the same word. With one
condition left out (`rule(r, Some(k))`), the query must be refuted: else
the condition is not needed, and the near miss shows nothing. The
operators are `rmir_word`'s; the language adds a shift by a constant
expression (`bvshl`, `bvlshr`: an amount of 32 or more gives 0, as R-MIR's
shifts) and `ctz` (an `ite` chain over the bits). The e-graph's constant
folding is not a rule: it is `recant_mir::eval` itself.

## Tests

`tests/certs` is one test binary. Routine `cargo test` runs the tests
that need no solver. The `#[ignore]` ones are the tests that run the
solver, and the Tier 2 ones, which need no solver but are too slow for
Tier 1 (scripts/ship/tiers.md). Every `#[ignore = "needs Z3..."]` test
runs in CI Tier 3 (`scripts/ship/tier3-solver.sh`, #557) once
`scripts/smt/setup.sh` has fetched Z3 (add `--nocapture` to see each
claim's verdict). The `tier2_` ones run in Tier 2. Two `lower` tests also
run Bend 2 (`needs Bend 2 and Z3`, opt-in; `recant_syntax::corebend` says
where it looks), and so does a refuted `lower` certificate, to find a
start that confirms it.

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
  one, proved. `assert_call.rc main` can fail its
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
  procedure (`invert-sim`) and every compiled program (`backend-sim`,
  `backend-back-sim`), with the same text when built twice (no solver);
  each is proved. Among them are the procedures with a loop or recursion
  that slice 1 refuses (`support::EXAMPLE_LOOPS` and
  `support::LIFTED_LOOPS`). Near misses of the relation checkers must be
  refuted: two homes swapped (`sum_loop.rc`), a loop top's and a return
  part's starts swapped (`nested_loops.rc`), a recursive procedure's exit
  one instruction early (`fibonacci.rc`); and wrong inverses of real
  procedures, which the interpreter confirms: the loop body's `+=` not
  inverted (`sum_loop.rc`), the recursive call not inverted (so a call
  would be matched with a call, `fibonacci.rc`). A label map that swaps
  the two loops of `nested_loops.rc` is refused as not a mirror.
- `lift_sim`: the `lift-sim` certificate of every lifted function
  (`support::LIFTED_FUNCTIONS`, the `support::LIFTED_LOOPS` loop kernels
  among them), with the same text when built twice (no solver); their
  proofs are the audit run's (#180,
  `backend_audit::lift_sim_certificates_agree_with_the_structural_check`).
  Near misses of the lifter's relation must be
  refuted: two phis of `ops_loop` swapped, an ancilla of `qr_rounds_a`
  that the loop's top has not computed said to hold a value, a word of
  `ops_join_loop` that depends on the arm before the loop said to be 0, a
  branch fact of `ops_loops` flipped. A lifted program whose links move
  `out`'s word into an ancilla (review mutant M-P; the interpreter shows
  it wrong) must be refused, for each loop kernel, and so must a lifted
  module that R-MIR's checks refuse (an update that reads its own
  source): the claim excludes only `SAssert`, which core law L3 allows
  for a checked module only. A loop whose counter does not step by 1
  (review mutants M4, `k += 0`, and M1b, `k ^= 0xffff_ffff`, in both
  halves) must be refuted for each loop kernel, with the relation the
  lifter states, and the interpreter shows each wrong; with the counter
  stated as `Any` it must be refused.
- `lower`: the core reading against the examples' stated results and
  against the interpreter (Slice 5 above); the `lower` certificate of
  every procedure with no loop and no recursion and the `lower-sim`
  certificate of every procedure, the same text when built twice (no
  solver), each proved. A refuted one fails with the
  first start where the interpreter and Bend 2 differ (the
  counterexample's words at the cut points, the run lines' starts, small
  words), forward and backward. The near misses and the negative control
  of Slice 5. A program of the test's own (`WORDS`) reaches the words no
  example does (shifts by 31, 32 and 40, a rotation by 33, an unsigned
  compare of words with the high bit set): the core reading gives Bend 2's
  outcomes on it, forward and backward, and its certificates are proved.
  The test's `TWICE` (`call p; call p`) is proved by both certificates.
- `segments`: the core segments chained into whole runs by a driver that
  keeps fuel, budgets and loop frames as core.bend defines them, against
  the stated results (and the inverse after each) and the interpreter
  (every procedure as `main`, both directions, small starts, little fuel
  and budget; ends, `SAssert` and `SFuel` all occur).
- `encoder`: the R-MIR encoding against `recant_mir::interp` on every
  encodable procedure of the examples and of the lifted fixture, forward
  and backward, on the run lines' starts and deterministic words (whether
  the run ends, and the end store); the LLVM encoding against native
  execution of six fixture functions of every width.
- `proofs`: the `invert` certificate of every encodable procedure of the
  examples and of every lifted function, and the `lift` certificate of
  every lifted function whose IR is loop-free; each proved,
  with its time and size printed. The preconditions exclude no
  input: every `pre_*` but the ranges follows from the ranges, and the
  result is never poison under them, on every lifted function. Negative controls on the same real code: the LLVM
  `qr_a` against the lifted `qr_b`, and the quarter round as its own
  inverse, are refuted, and the interpreter and native execution confirm
  each counterexample.

- `optimized` (no solver): the linear-region pass on every real program
  (each example's module and each lifted function): the table of regions,
  kept rewrites, R-MIR word operations and PISA-T instructions before and
  after (printed; the totals are `support::LINEAR_REGIONS`,
  `CANDIDATES`, `KEPT`, `CHANGED_PROGRAMS`). The optimized programs run
  as the originals on the interpreter (forward from the run lines' and
  deterministic starts, stops included, and backward) and compiled on
  `recant-emu`, both ways. Every region's map agrees with the interpreter
  run of the region's instructions alone. Near misses: no region holds a
  `+=`, `-=`, call, rotation by a value or an operand that reads a value
  under `+ - * == <` or `!`, and `expressions.rc`'s `|` of operands that
  share bits ends a region.
- `rewrite`: the `rewrite` certificate of every candidate the pass makes
  (by slots, and PMH for word-aligned regions), kept or not, against the
  module it rewrites; of every optimized program against its original;
  and `backend-sim`, `backend-back-sim` and `invert-sim` of every
  optimized program. Each check of a candidate also counts, apart from
  the certificate, the blocks that differ: there must be one certificate
  for each. Near misses, each refuted: one rewritten shift amount off by
  one (`qr_a`; the interpreter confirms it on the program's own starts);
  a call given another word with the tail words equal
  (`dot_product.rc main`); a negated conditional jump, and a change that
  is wrong only when a join is entered by its false label
  (`call_swap.rc p`). Refused: a rewrite that changes a block's head, or
  a call's direction.

- `rules`: the `rule` certificate of every rule (`support::RULES`),
  proved, with its time; every rule with each condition left
  out (`support::CONDITIONS`) is refuted, and on the counterexample the
  interpreter gives the two sides different words, with the other
  conditions met and the one left out not met. The premises are no
  stronger than the conditions: they are `sat` with the inputs fixed to
  an interpreter sample that meets them. Without the solver: each
  rule's two sides give one word on the interpreter on sampled words that
  meet its conditions, and wrong rule texts are refused.
- `egraph` (no solver): the e-graph pass on every real program, alone and
  followed by the linear pass (the order of `--opt`): the table of
  operands, kept rewrites, R-MIR word operations and PISA-T instructions
  (the totals are `support::OPERANDS`, `EGRAPH_CANDIDATES`,
  `EGRAPH_KEPT`, `EGRAPH_CHANGED`, `PIPELINE_CHANGED`, `EGRAPH_COUNTS`,
  `PIPELINE_COUNTS`). Every saturated operand agrees with the
  interpreter: each node of each class gives the class's word on sampled
  words, and what the e-graph knows of each class (word, zero bits,
  guard) is true. Near misses of the pass's own checks, at every operand:
  a changed word is refused by the sampled check and a costlier operand by
  the cost rule; two wrong `ops_shift8` operands that only the small
  sampled words catch are refused; a wrong rule gives a conflict. The
  table also counts the stops of saturation, bounds the e-graphs' size,
  and checks the order of `--opt`. `optimized` runs the programs of each
  pass, and of both, as the originals on the interpreter and on
  `recant-emu`.
- `egraph_certs`: the `rewrite` certificate of every candidate of the
  e-graph pass, kept or not; of every program of both passes against its
  original; and `backend-sim`, `backend-back-sim` and `invert-sim` of
  those programs.
- `suite`: the differential suite (#154). Its table is the lifter's
  (`crates/recant-lift/tests/support/suite.rs`); the counts come from it.
  Each accepted algorithm gets the structural lift certificate (#178,
  #180, loops included) and `backend` and `backend-back` (or their `-sim`
  forms); each
  query has the same text when built twice (no solver). The claims Z3
  decides in neither form are listed in `UNDECIDED`, each with its reason (none now, #158). With `--opt`'s
  passes, the op counts before and after are printed, each changed
  program is proved against its original (`rewrite`), and the original
  and the optimized program run as native code on the vectors
  and the sweep, forward and backward, on the interpreter and the
  emulator, on every accepted algorithm: each has its row, the longest
  run first (#25, #282).

**Mutation check.** A wrong rewrite in the real inverter, lifter, backend
or the passes of `recant-opt` makes its certificate fail with a counterexample.
This is shown by mutant runs (patch the pass, run the `proofs`,
`backend`, `sim`, `lift_sim` or `rewrite` test, revert),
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
   3), `backend-back-sim` and `lift-sim` (slice 4), `lower-sim` (slice 5).
   Not covered:
   - The composition of the segments (a run is a chain of them, calls
     nest) is the argument in the sections above, not a solver result.
   - `lift-sim` covers loops of one block, the only ones the lifter emits;
     its relation is on the value bits, so an LLVM value that a run makes
     poison at a loop's top (none of the fixture's) would have to keep
     the bits the lifter computes.
3. **The lowering** has `lower` and `lower-sim` (slice 5) for every
   example procedure. The agreement of fuel, budget and `SFuel` is the
   argument of Slice 5 from a check in code, not a solver result; the
   composition of the segments is an argument too. The pairing of a core
   form with its labels reads the lowering's statement; a lowering that
   numbered its forms otherwise would be refuted, not followed.
4. **Product abstraction** works when both sides multiply the same words.
   The e-graph pass rewrites products (`x * 4` as `x << 2`), and its
   certificates that the abstract form cannot decide fall to the exact
   query, with its multiplier circuits; on the real programs each proves
   in well under a second (Tests, `egraph_certs`). A larger product
   rewrite could need more.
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
6. **The backward run as a function.** `backend-back` and
   `backend-back-sim` state that the backward run undoes the forward run,
   which every PISA-T program does (slice 4 above): no backend mutant can
   refute them. With `backend` (`backend-sim`) and the `invert`
   (`invert-sim`) certificate they give that the backward run from the
   end machine of a forward run that ends equals the R-MIR backward run.
   From any other clean machine at `main_halt`, the backward run is not
   certified: that would be a third certificate, the backward PISA-T run
   against the backward R-MIR run (the inverse) at the same cut points,
   with call summaries run backward. A backend change that alters only
   runs from machines no forward run reaches would be visible to that
   certificate alone. Since #418 that certificate exists for every
   program that uses the data memory or park flags (`backend-sim
   backward`, below); a program of words alone still has none.

## The backend and invert certificates with memory and park flags (#332)

Slice 4 of #315. For a compiled program that uses the data memory or park
flags (`Compiled::uses_memory`), `backend_cert` states the claims with the
whole state (`backend_machine`): the program's memory a free array `m0`
of `msize` words on both sides, every flag live at the start (as a run
line's start), a variable's flag its home register's.

- **`backend`**, forward and backward (`backend_cert::backend`,
  `backend_cert::backend_backward`, name suffix ` backward`): the code
  run from `PC 0` (backward: from `main`'s `HALT`, as
  `recant_backend::exec` starts it) against the R-MIR run of `main` in
  the same direction (`rmir::encode_machine`). When the R-MIR run ends,
  the PISA-T run ends with its words in the homes, its flags in their home
  registers (every other flag live; a variable in the frame live), its
  memory in the array, every other register and data word 0. When it
  stops, PISA-T stops with the trap that stands for the core stop as
  `Compiled::core_stop` maps them: `SMem` a `TMem` on a trap stub's `EXCH`
  by position (`Compiled::stubs`), `SParked` `TPark`, `SNull` `TNull`,
  `SHorizon` `THorizon`, `SAssert` a `TCome` on the condition register's
  `CBNZ` (backward, its `BNZ`). `SFuel` never. The premise is that the
  R-MIR run can end or stop.
- **`backend-back`**: the backward run from each forward stop ends at the
  start with the exact start machine (the memory `m0`, every flag live),
  or stops with `THorizon` (a backward step onto a `BURN`: the forward run
  burned, and the core's inverse stops with `SHorizon` there). The premise
  is that the forward run can halt or make a core stop. It holds from an
  `Unmodelled` forward stop too, so it relies on `backend` to exclude one.
- **`invert-sim`** (`sim_invert`, `Mirror::machine`), in a module with a
  memory, park or burn statement: each block entered with a free flag per
  value and a free memory and size; if it runs without a stop, the
  mirrored block runs without a stop and gives back the words, flags and
  memory, or stops with `SHorizon` (the inverse of `burn`, R-HORIZON). A
  call's outcome carries its flags and memory (`sim_invert_calls`): an
  undoing call must be given the first call's end flags and memory, and
  gives back its start ones.

**What they do not cover.** Programs with a loop or recursion have no
whole-run backend certificate (the R-MIR encoder refuses them); the
simulation forms cover them (Slice 5, below). The backend's own refusals
stay: an `uncall` of a procedure that burns, and a park of a frame
variable. **At a stop, the whole-run certificates compared the stop code
only, not the machine** until #345 (below): code moved across a statement
that always stops (`a += 1` moved above `wake b` in `wake b; a += 1`)
proved all three whole-run claims, though `a` at the stop differs from
the core's. The simulation forms refute it (Slice 5), the whole-run
`backend` now does too, and so does the memory emulator test. At every
stop of its runs, each variable must hold
the R-MIR state before the stopping statement
(`recant_mir::interp::run_before_stop`): a register its word and flag, a
spilled variable its frame word unless the statement reads or writes it.
Only a call that stops in its callee is let off, for the variables the
callee can write. The start flags
are live, so a parked start is not covered by the whole-run claims
(`invert-sim` and the simulation forms take free flags).

**Checked.** The 11 loop-free memory programs (the 8 loop-free examples,
the three with a memory size also at 0) prove `backend`, `backend
backward` and `backend-back` (33 certificates, the largest 362,792
rlimit), and the 11 procedures prove `invert-sim` (the largest 524,272)
(tests/certs/backend_memory.rs, invert_memory.rs). Near misses refuted
(tests/certs/backend_memory_near.rs): the guard `a ≤ msize`, the second
trap stub left out (the forward claim still proves; `backend backward`
refutes it), `MXOR` for an `EXCH` (no write-back), `PARK`/`WAKE` for
`PARKZ`/`WAKEZ` (no zero check), a spill slot below `msize`, a `TMem`
outside a trap stub (an instruction put before the guard moves the
trapping `EXCH` off its recorded position), double-fault (b) without its
`BURN w` (`burn a; wake a`: backward `TPark` where the core stops with
`SHorizon`; `backend backward` refutes it); an inverse whose exchanges
read, by `invert-sim`; and on the encoding, an access at a term address
between `msize` and the physical end stops with `Unmodelled`.

## The simulation backend certificates with memory and park flags (#334)

Slice 5 of #315. For a compiled program that uses the data memory or
park flags (`Compiled::uses_memory`), `backend-sim` and `backend-back-sim`
state their claims with the whole state (`sim_state`), loops and
recursion included, and the structural check and each memory rule's lemma
cover the memory and flag statements.

- **Every word ran by the encoding** in such a program until #358
  (below): no statement span as its effect and no branch pair by its flow
  lemma. Since #358 each statement runs as its effect, stops included;
  the branch pairs run by their flow lemmas with park flags since #386.
- **A block start** holds a free flag per variable in its home register
  (a variable in the frame live), every other flag live, and a free array
  of `msize` words, on both sides. A cut reached must hold the R-MIR run's
  flags and memory too (`backend_machine::flags`, `memory`).
- **Stops and the state at a stop.** The R-MIR block's stop events, in run
  order (each statement's, its tail condition's, the next block's entry:
  a parked read, then the assertion), each carry the state before their
  statement (`rmir_block::Snap`). Where the R-MIR run stops with code `c`,
  the PISA-T run must stop at a trap that stands for `c`
  (`Compiled::core_stop`: `SMem` a `TMem` on a trap stub's `EXCH` by
  position, `SParked` `TPark`, `SNull` `TNull`, `SAssert` a `TCome` on the
  condition register's `CBNZ`), and there hold that state: each variable's
  word and flag in its register; a variable in the frame its word, and
  where the statement reads or writes it (it swaps the word out), its frame
  word, or that word 0 and the word in a pool register (one that is no
  variable's home: the pool is assigned per statement, so the claim names
  no one register; since #676, intra-block spill caching keeps spilled
  variables in pool registers across resident statements too, so `at_stop`
  accepts any frame variable whose frame word is 0 in a pairwise-distinct
  pool register excluding `cond`); and the program's memory as before the statement (as
  the emulator test's `untouched`).
- **The premise** asks each segment to reach a cut or the code's end
  without a stop, unless it must stop (`machine::must_stop`, or an access
  with `msize` 0, which always stops with `SMem`; the query names it with a
  `must stop:` line), when it asks it to stop with a park or horizon code
  (or `SMem`). A stop path alone does not satisfy it.
- **Calls.** A call site must give the callee the R-MIR call's flags and
  memory as well as its words (an obligation), and the callee's exit puts
  its end flags and memory; a callee may stop with any core stop, which
  its own segments cover, their stop state included (`SFuel` claims
  nothing). So at a stop inside a callee, the caller's variables are as
  the callee's own claim says. Backward, a call whose callee may burn
  (its R-MIR burns, or a code it calls does) is undone or stops with
  `THorizon`, as the callee's own `backend-back-sim` claim allows;
  `backend-back-sim` allows `THorizon` only at a `burn` statement's own
  `BURN` (`backend_machine::burns`, by its step's position): a `BURN` that
  no `burn` statement emitted is refuted.
- **The structural check** (`backend_struct_mem`) takes each memory or
  flag statement's step: exactly one access or flag instance, on the
  variable's word (a park or wake on its home register), an access's
  address register holding the statement's address by position, an
  unguarded access only at an address term proven below `msize` and a guarded
  one only against `msize`; no other step has a memory or flag instance.
- **The memory rules' lemmas** (`backend_rules_mem`), one per canonical
  instance and `msize`, forward from the code's start and backward from
  its end: from free registers and flags (the temporaries 0 and live) and
  a free program memory, the run reaches the other end with the rule's
  meaning, or stops at the stated instruction with the trap of the core
  stop and every register but the temporaries, every flag and every data
  word unchanged: both paths of the bounds guard, `TPark` for a parked
  address (at the `SLTUX`) or a parked `d` (at the stub or the access),
  `TNull` for `PARKZ`/`WAKEZ` of a nonzero word, `THorizon` at `BURN w`
  backward.
- **A `SWAPBR` of a term** (a jump by a word that depends on the start)
  stops with `Unmodelled`, which no claim allows; it was refused.

**Checked.** All 13 memory programs (the 9 examples, the four with a
memory size also at 0) prove `backend-sim` and `backend-back-sim`,
`array_reverse.rc` (a loop) included: 26 certificates, the largest
307,719 rlimit (tests/certs/backend_memory_sim.rs). The 13 memory rule
lemmas prove, the largest 68,916 (backend_memory_rules.rs, which also
proves the unguarded `exch`, which no example uses); the solver suite
proves a 14th, `mxor msize 2`, a lemma of the spilled-variable near
miss's real program. Near misses
(backend_memory_sim_near.rs), each refused by the structural check and
refuted by the simulation query, the real program proved: the guard `a ≤
msize`, a `TMem` outside a trap stub, an `EXCH` without write-back, a
`PARKZ` without its zero check, a spill slot below `msize`, a guard
against another `msize` (each word its step's instance), an `EXCH` read as
`MXOR` after `burn t` (the memory alone differs); the state at a stop:
`a += 1` moved above `wake b`, above `wake a`, above `a += b` with b
parked, above a call whose callee stops, and a frame variable's update
moved above a stopping `wake` in a 30-variable layout, and `v29 += 1`
moved above `v29 += v0` (v0 parked), a stop in a statement that swaps
v29's frame word out; a `BURN` of a zero temporary that no `burn`
statement emitted (`backend-back-sim`); and the call stack moved below
`msize`, refuted by `backend-sim` and by the whole-run `backend`. The
structural check also refuses a `PARK` in an update's step and a park on
a register that holds the variable's word but is not its home. The second trap stub left out and double-fault (b) without
`BURN w` change only a backward run of the program, which the whole-run
`backend backward` refutes; the simulation forms state no backward run of
the program.

**Not covered**: neither simulation form models a backward run of the
program (stated in the #345 section below). Statements run as their
effect since #358 (below).

**A statement that stops before any effect (#347).** A statement whose
code wrote a variable's home before the instruction that traps on a
parked operand (`a += b + c` with c parked: `ADD a, b`, then `ADD a, c`
stops with `TPark`) left `a` at the stop unlike the core, and the
simulation forms refuted it. The backend now checks such an operand
first (`XORI c, 0`, crates/recant-backend README, Stop before any
effect), and both forms prove the program (test
`a_statement_that_stops_checks_its_operands_before_any_effect`).

## The state at a stop in the whole-run backend certificates (#345)

Slice 6 of #315.

- **The whole-run R-MIR encoding keeps the state at each stop**
  (`rmir::Run::sites`). Each stop event of the run (a statement's, a tail
  condition's parked read, a join's parked read and assertion) carries the
  state before its statement (`rmir_block::Snap`, the simulation forms'
  own), in the positions of the procedure it runs in. A call's event is
  replaced by its callee's events, each under the call's guard, so a stop
  inside a callee carries the callee's own state before its stopping
  statement, which is in the same homes (a call passes the store in store
  order). That is more than the variables the callee cannot write: those
  are the callee's arguments unchanged. The events keep each path's run
  order, so the run stops at the first one that holds.
- **`backend`, both directions** (`backend_cert::at_sites`): where the
  R-MIR run's first stop is event `k` (it holds, and no earlier one does),
  the PISA-T run stops at a trap that stands for its code
  (`backend_machine::matches`) with that state
  (`backend_machine::at_stop`, shared with `backend-sim`): each variable's
  word and flag in its register; a variable in the frame its word, and
  where the statement reads or writes it, its frame word, or that word 0
  and the word in a pool register (since #676, any frame variable with frame
  word 0 in a distinct pool register excluding `cond`); and the program's memory. Backward, the
  state is the one before the stopping statement of the R-MIR backward
  run (the run of `main`'s inverse), as the backend has kept it since
  #347. The stop-code claim stays beside it.
- **`backend-back`** has no R-MIR side: its claim is that the backward run
  from wherever the forward run stops gives back the start, so it compares
  no state at a forward stop (the forward `backend` states that). Its one
  stop is the backward `THorizon`, which now counts only at a `burn`
  statement's own `BURN` (`backend_machine::burns`, by its step's
  position), as `backend-back-sim` has counted it since #334: a `BURN`
  that no `burn` statement emitted is refuted. The machine at that
  `THorizon` is the forward run's machine after that `BURN`, by the law
  R-STEP (each backward step undoes a forward one up to the horizon); when
  the forward run ended, `backend backward` from its end store states the
  same stop against the R-MIR backward run.
- **Of words alone:** a program without memory or park flags kept its
  claims as before: at an `SAssert` stop they compared the stop code
  only, as `backend-sim` did for such a program. #358 compares the state
  there in `backend-sim` (below); the whole-run form still compares the
  stop code only.

**Checked** (tests/certs/backend_memory_stop.rs; the 11 loop-free memory
programs still prove all three whole-run claims, backend_memory.rs). The
real program proves all three claims, and the edited one is refuted:

- by `backend`, #334's stop-state near misses: `a += 1` moved above `wake
  b`, above `wake a`, above `a += b` with b parked, above a call whose
  callee stops (#334's edit, which exchanges two lines), a frame
  variable's update moved above a stopping `wake` (30 variables), and
  `v29 += 1` moved above `v29 += v0` with v0 parked (a stop in a
  statement that swaps v29's frame word out);
- by `backend`, `a += 1` moved above the whole call sequence of a call
  whose callee always stops (only the state inside the callee differs);
- by `backend backward`, while `backend` still proves: `a += 1` moved
  below the `PARK` of `park b; a += 1` (the backward run meets the `PARK`,
  a `WAKE` of a live b, before it undoes `a += 1`), and below the call
  sequence of `call f; a += 1` with `park b` in f (a stop inside the
  undone callee);
- by `backend-back`, a `BURN` of a zero temporary put after `park b` in
  `park b; a += 1`;
- by `backend`, a callee that stops after its first statement (`b += 1;
  if b == 2 then wake a else skip fi b == 2`) called twice, `a += 5`
  moved above the second call: the state at the stop is the callee's own;
- by `backend backward`, while `backend` proves: `a += 1; a += b; wake b`
  with the first two statements' code exchanged (the state before the
  undone `a += b`, in backward order, has `a` as at the start).

`backend_machine::at_stop` is an error, not a skipped comparison, when
one side holds the program's memory at a stop and the other none.

**Not done here** (the first item is done by #358, below):

- **A statement as its effect in a program with memory or flags.** In
  such a program no statement runs as its effect in `backend-sim` or
  `backend-back-sim`, memory and flag statements or any other: every word
  runs by the encoding (the structural check passes and its lemmas are
  carried, but the claim does not rest on them). Two things are missing.
  First, a span's effect with its stops: an effect for an access and a
  flag statement (`Effect` has updates, swaps and condition code only),
  with each stop the memory rule lemma states (`TPark`, `TMem` on its
  stub, `TNull`, `THorizon`) at its instruction with the machine
  unchanged, as `pisa_hook::Replaced::Stop`. Second, the other
  statements: in a module that parks, every statement may stop with
  `TPark` (each instance checks its operands' flags, and #347's `XORI v,
  0` checks sit in the step), but the non-memory rule lemmas
  (`backend_rules::lemma`) run with every flag live and state no stop,
  and the structural check does not take the `XORI` checks as part of a
  step. So an effect for them needs lemmas with free flags that state
  the `TPark` stop and where it is, and the structural check must take
  the checks. Running only the memory and flag statements as their
  effect, with every other word still by the encoding, would rest only
  those statements on their lemmas.
- **A backward simulation form.** Neither simulation form runs the
  program backward against the R-MIR backward run, so the second trap
  stub left out and double-fault (b) without `BURN w` are refuted only by
  the whole-run `backend backward`, which covers every loop-free program.
  Of the memory programs, only `array_reverse.rc` (a loop) has no
  backward run certified. A backward form would mirror `backend-sim`
  (cuts at block ends, the R-MIR blocks of each code's inverse, call
  summaries from a callee's exit back to its entry). Measured on the 13
  memory programs, `backend-sim`'s queries spend 270,766 rlimit in all
  (the largest 172,922, `call_memory.rc msize 3`); a backward form's would
  be about the same, against 224,152 for the 11 whole-run `backend
  backward` queries (the largest 139,813). So the solver cost is small;
  the cost is the code, a second form the size of `sim_backend`,
  `sim_call`, `sim_call_guards`, `sim_forward`, `sim_relation` and
  `sim_state` (about 1,390 code lines) run in reverse, for the backward
  run of one loop program. This is stated, not added.

**Measured** (Z3 rlimit, two empty scratch caches, main `e5724e5` and this
branch): 55 of main's cache entries are not on the branch (47 queries
and the model runs of 8 refuted near misses), all whole-run memory
queries (`backend` both directions and `backend-back`, of the memory
programs and the #332 near misses), whose text changed (the claim, and
the state claims). No simulation query and no query of a program without
memory changed. Their largest went from 124,121 to 139,793 (`backend
call_memory.rc msize 3`); `backend-back` spends the same as before. The 50
new queries (backend_memory_stop.rs) spend at most 3,708.


## Statements as their effect with memory and park flags (#358)

Slice 7 of #315. In a program that uses the data memory or park flags,
`backend-sim` runs every statement's code as its effect, its stops
included, as for a program of words alone: the claim rests on the
structural check and its lemmas, not on running each word.
`backend-back-sim` does so forward, and backward wherever the span's end
meets its start's conditions (`Place::clean`); where it does not (r4..r6
hold fresh words on some backward paths), the span's words run by the
encoding, which is sound. Counted (`sim_backend::fallbacks`): 0 forward
fallbacks over the 13 memory programs, and 36 backward span ends, in
`array_reverse.rc` (9 at msize 4, 7 at msize 0), `parked_bounds.rc` (9
and 9) and `burn.rc` (2): park spans and condition code among them.
#375 makes them effects (below). The branch pairs, the call sequences and the
entry and exit code still ran by the encoding (the flow lemmas took every
flag live); since #386 the branch pairs run by their lemmas with park
flags (below).

- **The word rules' lemmas with park flags**
  (`backend_rules::parked_lemma`, `backend_rules_park`; name suffix
  ` parked`). Each canonical word instance of such a program, from any
  machine with a free flag on every register but the temporaries (0 and
  live): with no register the code names (the spec's operands, but the
  temporaries) parked, the run reaches the code's end with the meaning of
  its words' lemma and every flag unchanged; when the first line of its
  straight-line prefix (the lines before its first branch or come-from)
  that names a parked register is line `j`, it stops with `TPark` at line
  `j`, every register but the temporaries, every flag and every data word
  as at the start. A register named only past a branch (`rotlv`'s `d`) is
  in neither case. The certificate carries these lemmas in place of the
  words' lemmas, whose claim they state too. No backward lemma: from a
  span's end with no named register parked, R-STEP undoes the forward run.
- **The stop discipline** (`backend_struct_park`), part of the structural
  check in such a program. Walking each step's instances on terms: a line
  of an instance's prefix that names a home register no earlier line
  named is an operand check, which #347's `XORI v, 0` is, as is any
  instruction that names `v` first (`Stops::park`: its index, the
  registers, and the term machine there). A home register named only past
  a prefix must have been checked before. The memory or flag instance
  comes after every check (`Stops::inst`, its lemma's lines: the guard's
  `SLTUX`, the forward stub's `EXCH`, the access), and no later line names
  a register whose flag it changed. The home registers the code names are
  exactly those of the variables the statement reads or writes (as R-MIR
  checks them): one fewer would run where the core stops, one more would
  stop where it runs.
- **The effect** (`sim_effect`). Forward, each operand check's `TPark`
  (under its registers' flags and no earlier check's), then the memory or
  flag instance's stops as its lemma states them (`TPark` at the `SLTUX`
  for a parked address register, `TPark` or `TMem` at the forward stub for
  an address at or past `msize`, `TPark` at the access for a parked `d`;
  for a flag, `TPark` for a parked `d` or a wake's wrong flag, `TNull` for
  a nonzero `PARKZ`/`WAKEZ` word), then the effect: an access `x ^= m[e]`
  or `x <=> m[e]` on the memory's array, a park or wake on `x`'s flag, a
  burn making `x` 0. A stop's machine is the span's start with the
  registers and words the check found changed there (encoded by R-MIR's
  words: `backend_terms::to_expr`), its flags and memory unchanged; so the
  state at a stop is compared on the machine the code really has, not
  assumed. It differs from the real one only in the stopping instance's
  temporaries, 0 here; where `at_stop` holds of it through such a pool
  register, the frame word and the word are 0, so it holds of the real
  machine too. Backward, at a span's end, the effect undone when the
  forward run from there runs without a stop (no named register parked
  but a flag instance's own, an undone park finding its flag, an undone
  wake finding it live, a zero `PARKZ`/`WAKEZ` word, a guarded address
  below `msize`); else a path the forward run cannot take, which no
  backward claim allows; a burn's span gives `THorizon` at its `BURN w`.
  A backward run that starts at a stop the effect made inside a span
  starts from the span's start: the words before the stop ran forward
  without one, none a horizon, so R-STEP gives that machine back. A
  burn's span is undone as its effect only when its instance ends it,
  and an access only when its address does not read its own variable
  (else its words run by the encoding).
- **Refused besides:** a line after a park or wake that names its
  register (`park a` as `PARK r1; XORI r1, 0` stops at the `XORI` where
  the core runs), and, in a module with park flags, a temporary that is
  a variable's home (the lemmas take temporaries live).
- **The state at an `SAssert` stop, words alone.** In a program without
  memory or flags, `backend-sim` now compares it as at every other stop,
  where the R-MIR run's next entry assertion is false: the words at the
  block's end, a frame variable the condition reads by `at_stop`'s
  relaxation (`at_stop` compares no flag in a run of words alone: every
  flag is live). **The whole-run `backend` of words alone** compared
  the stop code only here; #375 adds the state (below). Measured: comparing it at each assertion
  site of `rmir::Run::sites` (`backend_cert::at_sites`, as for memory
  programs) pairs every site with every `TCome` stop of the run, and the
  Tier 1 test that builds the algorithm suite's queries twice
  (`algorithms::suite_certificate_queries_are_built_and_the_same_on_every_build`)
  went from 20 s on main to over 25 minutes unfinished, so it is not
  added. A site would need its join (in `rmir_block::Site`), to be paired
  with that join's come-from alone.

**Checked** (tests/certs/backend_memory_effect.rs, and #334's tests): all
13 memory programs prove both simulation forms (as effects, but the 36
backward span ends above); every parked lemma of the memory programs
proves, and so does a two-line rule's (`XORI a, 0; XOR d, a`), whose
claim without the earlier line's flags is refuted; refuted: the parked lemma of `sub`
as `NEG d; ADD d, a; NEG d` (its words' lemma proves: the `TPark` comes
after a write), `park c; a += b + c` without `XORI c, 0` (passes the
structural check, refuted by `backend-sim` as effects: the stop's machine
is the one the check found), and the words-alone program `if a == 0 then
a += 1; b += 5 else b += 2 fi a == 1; b += 1` with the else arm's `ADDI
b, 2` moved past the join's come-from and the then arm's `ADDI b, 5` made
`ADDI b, 3`: every segment reaches its cut with the same words, and only
the state at the come-from trap differs (refuted by `backend-sim`'s
words; with the old stop-code-only claim it proves; since #375 the
whole-run `backend` refutes it too).
Refused by the structural check: `park a` as `PARK r1; XORI r1, 0` (the
words refute it), an operand check of a variable the
statement does not read, and `x ^= m[a]` with `XORI x, 5` around its
guarded `MXOR` (the access must find x's own word; the words refute it).
All of #334's simulation near misses are still refuted and its real
programs prove.

**A backward simulation form** stays stated, not added (the #345 section
above has the measured cost): its coverage is only `array_reverse.rc`'s
backward run.


## Every backward span end as its effect, and the whole-run `SAssert` state (#375)

Slice 8 of #315.

- **`backend-back-sim` undoes every span of a memory program as its
  effect.** Counted (`sim_backend::fallbacks`, test
  `every_span_of_a_memory_program_runs_as_its_effect`): 0 fallbacks
  forward and 0 backward over the 13 memory programs (main: 0 and 36).
  The 36 were two cases:
  - 12 were paths in flight: BR not 0, so the backward run undoes the
    word at PC − BR next, not the span's last word. The hook looked spans
    up by PC alone. Such a path is at no span's end now
    (`sim_back`), and its words run as before.
  - 24 had BR 0, but the condition register or a temporary held a term
    that is the word the span needs only as a value (a merged path's word,
    or a word the encoding undid, such as `p43` for the condition), so
    `Place::clean`, which compares terms, refused, and each refusal left
    more such terms for the spans before it. Backward, `Place::needs`
    now gives the `Bool`s that the end meets the span's conditions (those
    words 0, those flags live, the condition register the condition's
    word); the span is undone under them, from the machine with those
    words 0, and the path arrives nowhere (`NOWHERE`, which no backward
    claim allows) where they do not hold. Under them, R-STEP argues as
    before. Forward, a span still runs as its effect only from a machine
    that meets its start as terms.
  - No compiled program reaches that `NOWHERE` with a true guard: a
    backward path retraces a forward run, which met the span's end. So
    the guard is pinned by `sim_effect_guards` (#183's way for such
    guards): backward from a machine with a temporary `t`, the span is
    undone only under `t = 0`; from a condition register `b`, only under
    `b` = the condition (a tail) or `b = 0` (a head); with park flags,
    from a non-live flag `f` on a register that is no home, only under
    `f` live; with a frame, from a frame word `v` that is no home, only
    under `v = 0`. Forward, the span does not run from any of these.
- **The whole-run `backend` of words alone compares the state at an
  `SAssert` stop.** Each R-MIR assertion site records its join
  (`rmir_block::Join`: the code, `None` for `main` or the procedure and
  the direction the R-MIR run takes it in, and the join's labels).
  `backend_machine::come_froms` maps it to that join's own come-from:
  forward the `CBNZ` of one of its labels, backward its `BNZ`, in the
  code of the other direction for a procedure. A near label has it at its
  landing (`P_tL`) or jump (`P_sL`); a far label at its near pair (`P_hL`,
  `P_nL`), where `P_tL` and `P_sL` are the far `CBRA` and `BRA`. Each
  index is checked to hold that instruction on the condition register.
  `at_sites` pairs an assertion site only with the `TCome` stops there,
  in the whole-run `backend`, forward and backward, memory programs
  included (`backend-back` has no R-MIR side and states no state at a
  stop), so its cost no longer grows as sites × stops. The state there is
  `at_stop`'s: each variable's word in its home, and a frame variable the
  condition reads in its frame word, or that word 0 and the word in a
  pool register. The Tier 1 test that builds
  the algorithm suite's queries twice runs in 17 s (main: 20–37 s; with
  #358's pairing of every site with every stop, over 25 minutes).

**Checked** (tests/certs/backend_memory_effect.rs):

- All 13 memory programs prove both simulation forms, with every span as
  its effect.
- `if a == 0 then a += 1; b += 5 else b += 2 fi a == 1; b += 1` with the
  else arm's `ADDI b, 2` moved past the join's come-from (#358's near
  miss) is now refuted by the whole-run `backend` too; the real program
  proves it.
- Two joins whose assertions are false on the same runs with the same
  words (`if a == 0 then b += 1 else skip fi b == 1`, then `if a == 0
  then skip else skip fi b == 1`), with the first join's `b == 1`
  computed as `a == 0` (so it never stops, and the run stops at the
  second join's come-from): refuted by the whole-run `backend`. A claim
  that allowed any come-from proves it.
- `if a == 0 then b += 1 else c += 1 (34,000 times) fi b == 1` (label 2
  a far entry: its `CBNZ` at `main_h2`, and `main_t2` the far `CBRA`) and
  the same with its arms swapped (label 1 a far jump: its `BNZ` at
  `main_n1`): each proves the whole-run `backend` of words alone, and
  with `msize` 1 the whole-run `backend` forward and backward
  (backend_far_join.rs; 34,040 words each, the six queries 71,254 to
  409,603 rlimit, 13 s and 230 MB in all). With the come-from looked up
  at `P_tL`/`P_sL` alone, the far entry's real program is refuted.

Mutants, each caught alone: the backward guard dropped (the guard tests);
a backward span undone from BR not 0 (the guard tests); its flag part
dropped, which also lets a span run forward from a non-live temporary
flag, and its frame-word part dropped (the flag and frame guard test);
spans looked up for paths in flight (the fallback count, 12); the join
filter dropped (the two-join near miss proves); the words-only state
claim dropped (both near misses prove); the forward come-from at the jump
label (the real programs do not prove); the come-from at `P_tL`/`P_sL`
alone (the far entry is refuted).

**Left (#386):** a backward simulation form (the #345 section has its
measured cost; it would cover only `array_reverse.rc`'s backward run),
and the branch pairs and call code as flow lemmas with park flags (the
flow lemmas take every flag live, so in a memory program these words run
by the encoding). #386 does the branch pairs (below).


## Branch pairs with park flags (#386)

Slice 9 of #315. In a program with memory or park flags, `backend-sim`
and `backend-back-sim` now run each branch pair's path as its flow lemma
says, forward and backward, as for a program of words alone
(`sim_jumps`).

- **The flow lemma with park flags**
  (`backend_rules::parked_flow_lemma`, name suffix ` parked`). For each
  path of the placed pair's template: from any machine at the path's
  start (BR 0, every register and the two data words free) with a free
  park flag on every register, the condition register's flag live and the
  condition register as the path's case says, the run reaches the path's
  end, or stops with `TCome` at the stated come-from with the stated BR,
  with every register, every flag and every data word unchanged. The
  lemma refuses a template whose words name a register other than `c`,
  so `c`'s flag is the only one a step on the path checks. A memory
  program's simulation certificates carry it in place of the flow lemma
  that takes every flag live, whose claim it states too. A long call's
  link lemma does not change.
- **The hook** (`sim_jumps::jumped`, `sim_jumps::undone`) takes a path
  only where the condition register's flag is the live literal; otherwise
  the path's words run. In a program of words alone every flag is that
  literal, so nothing changes there. In a memory program the condition
  register is a temporary (never a home: the structural check refuses a
  temporary home in a module with park flags), and no step parks it.
- **Counted** (`sim_backend::fallbacks`, now `Fallbacks { spans, paths
  }`; test `every_span_of_a_memory_program_runs_as_its_effect`): the
  branch pairs' paths over the 13 memory programs whose words run by the
  encoding. Main: 15 path starts forward and 47 path ends backward
  (`array_reverse.rc` 3 and 10 at each `msize`, `burn.rc` 3 and 9,
  `parked_bounds.rc` 3 and 9 at each `msize`). Here: **0 and 0**, pinned.
  The other memory programs have no branch pair.
- **Call code.** The `call`, `call-up`, `call-down`, `entry`,
  `entry-save`, `exit`, `exit-save`, `main-start`, `main-end` and
  `main-halt` templates state no paths, so call sequences and entry and
  exit code run by the encoding in every program, words alone included
  (`sim_call` replaces the callee at its entry by its summary). A flow
  lemma for them is new work for every program, not a park-flag change:
  #396 makes their straight-line stretches lemmas (below).

**Checked** (tests/certs/backend_memory_flow.rs, and the #334 and #358
tests): all 13 memory programs prove both simulation forms; the 6 placed
pairs of the memory programs (`cond-entry` and `cond-jump` on r1) prove
their lemmas with park flags. The far forms in a memory program are
checked at the lemma level only: the 34,000-statement programs of
`backend_far_join.rs`, compiled with `msize` 1, have a `far-entry`, a
`far-jump`, a `cond-entry` and a `cond-jump`, and each of their lemmas
with park flags proves and is refuted without the live premise. No
memory program with a far form ran through the simulation forms (those
programs took over 5 GB before the solver; #396 finds and fixes why,
below). Near misses, each refuted:

- each of those 6 lemmas without the premise that the condition
  register is live (a branch word on a parked register stops with
  `TPark`);
- a `cond-jump` whose fall-through parks the condition register (`PARK
  c` after its `BNZ`): every register and data word is unchanged, so the
  flow lemma that takes every flag live proves it; the lemma with park
  flags refutes it.

The hook's flag check has no reachable near miss in checked code (the
condition register is never parked there), so, as #375 did for its
backward guard, `sim_jumps_guards` pins it: a path is not taken, forward
or backward, from a free flag on its condition register, and is taken
from a free flag on another register; a `jump` names no register and is
taken whatever the flags.

Mutants, each caught: the forward flag check dropped and the backward
one dropped (the guard test); the lemma's flags-unchanged claim dropped
(the `PARK c` near miss proves); the lemma's live premise dropped (every
memory program's certificate and the lemma test fail); a memory program
carrying the lemma that takes every flag live (the carried-lemma test);
the hook not taking paths in a memory program, as on main (the count,
15 forward).

**Left (on #396):**

- **A backward simulation form.** It is not built. Only
  `array_reverse.rc`'s backward run is not certified (the whole-run
  `backend backward` covers the loop-free programs). The design, from
  the code: cuts at each block's body end (the `_b{k}_t` step label, or
  `BlockFacts::end` with no tail code), not at its body start, so that a
  backward segment from block `k`'s body end, through its body, its head
  and a predecessor's tail, matches the R-MIR run of block `k` of the
  inverse (`invert::proc`, as `Target::code` gives `pI_inv`): its body,
  its tail (the head's mirror) and the next block's head (the tail's
  mirror). Every code needs a backward claim, because a backward call
  site runs the callee's own code backward from its return `SWAPBR`
  (summary: the R-MIR call of the inverse, whose direction is flipped).
  The stops are as the whole-run `backend backward` maps them (`TCome`
  on the `BNZ`, `TMem` at the second trap stub, `THorizon` at `BURN w`).
  Where the R-MIR inverse run does not stop, the claim also follows from
  `backend-sim` and R-STEP (the forward run from the related machine
  reaches the exact related machine, so the backward run, a function,
  returns); only its stops are new.
- **Flow lemmas for call code** (above), in every program.


## Call code stretches, and a long arm's cost (#396)

Slice 10 of #315.

- **The call code's stretches as lemmas, in every program**
  (`sim_links`). The call code's templates state no paths, but each has
  straight-line stretches (`LinkAdd`, now with the register's role and a
  negation, and `Mark::Line`): a call's `ADDI r31` before and after its
  `SWAPBR` (near, as the long calls already had), a procedure's exit
  `ADDI r31, exit - entry; NEG r31`, a saving entry's `ADDI r30, k` and a
  saving exit's `ADDI r30, -k` and its exit stretch, and `main`'s stack
  start `ADDI r30, k` and end `ADDI r30, -k`. Each placed instance's
  lemma (`backend_link::link_lemma`, at its real indices, as a long
  call's): from any machine at the stretch's start, BR 0, the run
  reaches its end with BR 0, the register `±(x + offset)` and every other
  register and data word unchanged; in a program with memory or park
  flags, from a free flag on every register with the stretch's register's
  live, every flag unchanged too (name suffix ` parked`). Both simulation
  certificates carry them. The hook takes a stretch forward at its start
  and backward at its end (R-STEP, as a branch pair's path) where BR is 0
  and the register's flag is the live literal; elsewhere its words run.
  The call code's `SWAPBR`s (the call's transfer, the entry, the return),
  a saving entry's and exit's `EXCH` of the link with its stack word and
  `main`'s `HALT` are no stretch: they still run by the encoding.
- **Counted** (`Fallbacks::links`; test
  `every_call_code_stretch_runs_as_its_lemma`, over every example and
  the 13 memory programs): the stretch starts reached forward and ends
  reached backward whose words ran by the encoding. Main: 76 forward and
  155 backward (no stretch had a lemma the simulation used). Here: **0
  and 0**, pinned. The spans and branch pairs stay at 0 and 0.
- **A long arm's cost.** Measured on short arms (`if a == 0 then b += 1
  else c += 1 (n times) fi b == 1`, `msize` 1), the memory simulation's
  query grew as the square of the arm: n = 100, 200, 400 gave 1.8, 7.1
  and 28.1 MB forward, and backward no query past 256 stops. Two causes,
  both in the forward claim's text, and one bound:
  - each R-MIR stop of a block was paired with every PISA-T stop of its
    kind (n `SParked` events × n `TPark` stops, each with its state);
  - each stop's guard listed the negation of every earlier one;
  - backward, one path starts at each stop, and `pisa::MAX_PATHS`
    counted the starts not yet reached, so the run was refused.

  Now a body statement's stop is a stop in its own code alone (`[start,
  end)` of its span: the stop discipline puts every stop of a statement,
  its trap stubs included, there; a statement with no span keeps every
  stop), the guard that no earlier event stopped the run is named at each
  event, and a start that has not stepped is not counted as a path (the
  paths are run in order and merge as the run reaches them). The pairing
  only makes the claim stronger. n = 400 is now 0.42 MB forward and 0.60
  MB backward; n = 1,600, 3,200 and 6,400 give 1.6, 3.3 and 6.6 MB
  forward (2.4, 4.8 and 9.6 MB backward), 26 to 82 MB RSS; at 3,200 both
  forms prove in about 0.5 s each with 85 MB peak, the solver included.
  So the query is about 1 KB (forward) and 1.5 KB (backward) a
  statement: the 34,000-statement programs would be about 35 and 51 MB
  of query, under `MAX_QUERY_BYTES` (128 MB), and about 400 MB of RSS by
  the slope. They are not run through the simulation (not measured, by
  rule); the backward build's time grows faster than its size (0.09,
  0.23 and 0.69 s at 1,600, 3,200 and 6,400: the run picks its next path
  among every start).
- **Far forms through the simulation.** `recant_backend::compile_far`
  emits a label in the far form though its near pair fits, so a far entry
  (`main_h2`) and a far jump (`main_n1`) of a 300-statement arm prove
  `backend-sim` and `backend-back-sim`, with `msize` 1 and 0, and with
  `msize` 1 the whole-run `backend` forward and backward
  (`backend_far_sim.rs`, 3 s and 97 MB in all).

**Measured** (Z3 rlimit, two empty scratch caches, `--test-threads=1`,
main `e3fc077` and this branch, rows by query name): of 2,212 rows, 20
changed, all of memory programs. The memory `backend-sim` queries total
42,400 on main and 39,819 here (`array_reverse.rc msize 4` 2,624 →
1,882; the most, `call_park.rc msize 0 back`, 3,210 → 3,263). No row of
a program of words alone changed. The 52 stretch lemmas cost 80 to 152
each (5,112 in all).

**Checked** (tests/certs/backend_call_links.rs, backend_far_sim.rs, and
every simulation test before): every placed stretch's lemma of the
examples and memory programs proves (with park flags in a memory
program); `long_calls`' programs now carry 12 flow and stretch lemmas
(5 before), each proved. Near misses, each refuted: each memory
program's stretch lemma without its register's live premise (a parked
`r31` or `r30` stops the `ADDI` with `TPark`); a procedure's exit lemma
without its negation, and `main`'s stack start subtracting its frame; a
far entry with its then arm's `ADDI r2, 1` made `ADDI r2, 2` (by the
simulation's words). The hook's flag check has no reachable near miss
(r30 and r31 are never homes), so `sim_links`' unit test pins it, as
`sim_jumps_guards` does for the branch pairs. Tier 1 pins the cost:
`a_long_arm_s_simulation_queries_grow_as_the_arm` (150 against 300
statements, both forms at most 2.5 times the bytes; light, 0.05 s).

Mutants, each caught alone: no stretch taken (the count, 76 and 155);
the flag check dropped (the unit test); the exit's negation dropped in
the hook (every simulation test of a program with a procedure); the
backward stretch adding its offset (`backend-back-sim`); the stretch
lemma's live premise dropped (the lemma test); its negation claim
dropped (the lemma test); the statement pairing dropped, the guards not
named, and every start counted as a path (each the growth test).

**Left:** a backward simulation form (only `array_reverse.rc`'s
backward run is not certified; the design is in the #386 section), and
the call code's `SWAPBR`s and link `EXCH`s, which still run by the
encoding (a lemma for them must state the transfer into the callee and
the stack word, which the call summary now gives).


## The backward simulation form, and the call code's transfers by lemma (#418)

Slice 11 of #315.

- **The backward simulation form** (`sim_backend::backend_backward`,
  `sim_inverse`; claim `BackendSim`, name suffix ` backward`), for every
  program that uses the data memory or park flags (a program of words
  alone is refused, as the whole-run `backend backward` refuses it). The
  PISA-T code of each code (`main`, `pI`, `pI_inv`) runs backward against
  the R-MIR run of that code's inverse (`invert::proc`, the run the
  interpreter takes backward), as #386 designed it:
  - **Cuts at body ends.** Block `k`'s body end is its `_b{k}_t` label, or
    with no tail code its body start plus each statement's recorded words
    (`Compiled::steps`) and each call's code end (`backend_link::call_ends`):
    the backend's own records, as the block starts are. The form takes no
    structural check (every word runs by the encoding), so any cut is
    sound: each path that reaches one stops there, and the relation is
    checked on it. The inverse lays the blocks out in reverse, so its
    block `i` is block `n - 1 - i`; a segment from block `k`'s body end
    undoes its body, its head's code and a predecessor's tail's code: the
    inverse's block body, its tail (the head's mirror) and the next
    block's head (the tail's mirror).
  - **The relation** at a body end is `backend-sim`'s at a body start
    (words, flags and memory in the homes, BR 0, r30, r31 and the stack
    as the first segment's run leaves them, every other register and data
    word 0). The inverse's `begin` block starts at the code's end: `main`'s
    `HALT`, clean, or a procedure's return `SWAPBR` with any link `X` in
    r31 and a free stack base; it ends where the code starts: `main` past
    index 0 (`TPc`, clean), a procedure after its entry `SWAPBR` with
    `(c - e) - X` in r31. The form never runs the word at the end index:
    it does not check `main`'s `HALT` or a procedure's return `SWAPBR`
    (in `nested`, `main_halt: SWAPBR r31` still proves this form, and the
    structural check refuses it for `backend-sim` and `backend-back-sim`).
    So a backward run is certified by this form together with
    `backend-sim` (until #444, which makes the form check those words
    itself: below).
  - **Calls by induction over depth.** A backward path enters a callee at
    its return `SWAPBR`; the hook (`sim_call::Segment` with
    `Dir::Backward`) checks the callee's backward start relation for the
    inverse's R-MIR call (`uncall` for `call`, the block's sites in reverse
    order) and goes on after the callee's entry `SWAPBR` with the call's
    end words, flags and memory.
  - **Stops** as the whole-run `backend backward` maps them (`SAssert` a
    `TCome` on a `BNZ`, `SMem` a `TMem` on a trap stub, `SParked`,
    `SNull`, `SHorizon`), with the state before the inverse's stopping
    statement; a statement's stop is a stop in its own code (`[start,
    end)` from the steps), so the query grows as the arm.
  - Where every path of the first segment stops before a body end (an
    access with `msize` 0 in the end block), no run reaches another block
    and no other segment is built (a comment in the query says so).
  - **Every word runs by the encoding**: the effects and the lemmas of the
    other two forms rest on R-STEP from a machine a forward run reached,
    and a backward run from a related machine is not one.
- **The call code's transfers and `HALT` by lemma**
  (`backend_transfer`, `sim_transfer`), in both simulation forms and every
  program. Each placed call's lemma, on the program's own words at their
  real indices: from any machine at the site `p` with BR 0 and `c - p` in
  r31 (with park flags: r31 live), the run reaches `c + 1` with BR 0 and
  every register, flag and data word unchanged; from the callee's exit
  `e` with `p - e` in r31, it reaches `p + 1` the same way. Each saving
  entry's and exit's link `EXCH r31, [r30]`: from any machine there with
  BR 0, `LINK_WORDS` in r30 over a free base (at least the frame, in
  memory) and a free stack word (r30 and r31 live), it reaches the next
  index with r31 and the stack word exchanged where base + `LINK_WORDS` is
  in the memory, and stops with `TMem` with the machine unchanged where it
  is not. `main`'s `HALT`: from any machine there with BR 0 the run stops
  there with `THalt` and the machine unchanged. Both certificates carry
  them. The hooks take a transfer forward at its start and backward at its
  end (R-STEP), and the `EXCH` at it (backward: past it), where BR is 0,
  r31 holds the link (r30 `LINK_WORDS`, for an `EXCH`) and the flags are
  the live literal; elsewhere the words run, counted.
- **Counted** (`Fallbacks::transfers`, `Fallbacks::exchs`; test
  `every_call_transfer_runs_as_its_lemma`, over every example and the 13
  memory programs). Main: transfers 68 forward and 110 backward (40 and
  82 of calls, and 28 `HALT`s each: `backend-back-sim` counts its forward
  segments too, as for the stretches), link `EXCH`s 8 and 16. Here: **0,
  0, 0 and 0**, pinned; the spans, paths and stretches stay at 0. So in
  the programs checked, every word of `backend-sim` and `backend-back-sim`
  runs as an effect or a lemma.

**Checked** (tests/certs/backend_backward_sim.rs,
backend_call_transfers.rs, backend_far_sim.rs, and every simulation test
before):

- All 13 memory programs prove the backward form, `array_reverse.rc`
  (whose backward run no certificate covered) included; so does a memory
  program whose procedure calls (`park b; call q; wake b`, its link saved
  on the stack), with `backend-sim` and `backend-back-sim`. The far entry
  and far jump of `backend_far_sim.rs` (`msize` 1) prove it, and its query
  grows as the arm (150 against 300 statements, at most 2.5 times the
  bytes). Every transfer, link `EXCH` and `HALT` lemma proves (with park
  flags in a memory program).
- Near misses, each refuted by the backward form, while `backend-sim` and
  `backend-back-sim` of their words prove (the structural check refuses
  the edited step too):
  - `array_reverse.rc` without the backward trap stub of its last `t <=>
    m[i]`. Without the first statement's stub the program is still right:
    backward, the last one, undone first, checks the same `i`, and the
    form proves it.
  - double fault (b) in a loop (`from i == 0 do burn a; wake a; i += 1
    loop skip until i == n`) without its `BURN w`: the real program proves
    all three simulation claims.
- Near misses of the transfers, each refuted by its lemma: each memory
  program's transfer lemma and each of the nested program's link `EXCH`
  lemmas without r31's (and r30's) live premise; and in real code, the
  callee's entry `SWAPBR r29` for `SWAPBR r31`, `main`'s `HALT` made
  `XORI r6, 0`, and a saving exit's `MXOR r31, [r30]` for its `EXCH`. The
  hooks' checks have no reachable near miss (r30 and r31 are never homes),
  so `sim_transfer`'s unit tests pin them.

Mutants, each caught alone: the backward call's callee target not flipped,
the backward stops mapped forward, `main`'s backward end looked for at
index 1, the inverse's sites not reversed, and the callee entered at its
begin backward (each the backward-form proofs); the statement pairing
dropped (the growth test); a call's transfer, `HALT` or link `EXCH` not
taken (the count test); the backward transfer not putting the site on the
calls (the `backend-back-sim` proofs); the link check, the `EXCH`'s `TMem`
outcome dropped (the unit tests); the `EXCH` not writing the stack word
(the simulation proofs); the transfer lemma's and the `EXCH` lemma's live
premises dropped (the lemma proofs).

**Measured** (Z3 rlimit, two empty scratch caches, `--test-threads=1`,
main `74c5ef0` and this branch, rows by query name): of main's 2,304
rows none is gone and 3 changed, none of them a main query: `backend-back-sim`
of `sum_loop.rc unused` and `linear_layer.rc lt` show 14 and 16 → 68, the
most of any check of the certificate, now its new `HALT` lemma's (the main
query's bytes are the same); `rule wake [Reg(1)] msize 0` 170 → 0, a cache
hit (the nested program's certificate carried it first). Each memory
`backend-sim` query spends what it spent on main and is 298 bytes longer
(its claim text); each memory `backend-back-sim` query has the same bytes:
the transfers by lemma give the terms the encoding gave. The 13 backward
forms spend 501,463 in all (`array_reverse.rc msize 4` 225,906,
`call_memory.rc msize 3` 166,358, `parked_bounds.rc msize 4` 101,328, the
others at most 2,153); the 58 transfer, link `EXCH` and `HALT` lemmas 74
to 816 each (8,095 in all). The suite: main 160 tests, 4:29 and 2.17 GB
peak; here 167, 5:15 and 2.28 GB.

**Left:** the backward form runs every word by the encoding (its own
effects and lemmas would need a backward argument from a related machine,
not R-STEP); a program of words alone has no backward form.


## The backward form's own effects and lemmas, words alone, long calls (#427)

Slice 12 of #315.

- **The argument, from a related machine** (`sim_undo`). A backward
  segment of `backend-sim backward` starts from a machine related to the
  R-MIR state at a body end, not one a forward run reached. R-STEP does
  not need such a run. At an end `E` (a span's, a branch pair path's, a
  call code stretch's, a call transfer's, a link `EXCH`'s), the hook makes
  the start `S` from `E` alone, as `backend-back-sim` does, under a guard
  `G` on `E`: BR 0, the temporaries and the other frame words 0 and the
  other flags live, no home register the code names parked (but a flag
  instance's own), an undone park's or wake's flag, a zero `PARKZ`/`WAKEZ`
  word, a guarded address below `msize` (a span); the condition register
  as the path's case (a path); the link literal and the live flag (a
  stretch, a transfer). Under `G`, `S` meets the lemma's premise and the
  lemma takes `S` to `E`, every step running and none a horizon; so by
  R-STEP (`fwd_then_bwd`), the backward run from `E` reaches `S`. The
  direction is from `S` forward to `E`, so it holds of any `E`.
- **Where `G` is false, the words run** (`Replaced::Words`, a new hook
  outcome: the step runs by the encoding under that case alone). R-STEP
  covers runs, not stops, so it does not say where the backward run from
  `E` stops. `backend-back-sim` makes that case `NOWHERE` (a forward run
  cannot reach it); a related machine can (a parked variable, an address
  past `msize`). A path end whose cases do not cover every machine has
  the rest run by the encoding too. Two one-word outcomes need no R-STEP:
  a `burn`'s `THorizon` at its `BURN w` (law `horizon_bwd`) and a link
  `EXCH`'s `TMem` (the encoding's own stop of that word).
- **The forms.** `sim_backend::backend_backward` now needs the structural
  check and carries the lemmas `backend-sim` carries; #418's form, every
  word by the encoding, is `backend_backward_words` (the audit's
  cross-check, and the form a near miss that the structural check refuses
  is refuted by). Both take a program of words alone too (every flag
  live, no memory). There, a procedure's `begin` block with no code makes
  the inverse's end block start at the code's start (`called_loop.rc`'s
  `count`): its segment is empty, and the hook cuts a fresh backward
  path there. #418 refused words alone because of it.
- **Counted** (`sim_backend::backward_fallbacks`, `Fallbacks::taken`,
  `Fallbacks::guarded`; test
  `every_end_of_the_backward_form_is_undone_as_its_effect_or_lemma`, over
  every example, the 13 memory programs and `nested`). Before, every end
  reached ran its words. Now none runs its words alone: words alone 259
  ends taken from every machine and 20 under a guard; with memory 66 and
  93 (every span of a memory program is guarded: its variables' flags are
  free at a body end). Pinned.
- **Cost.** The 13 memory backward forms (Z3 rlimit, one empty cache):
  `array_reverse.rc msize 4` 225,906 → 11,590, `call_memory.rc msize 3`
  166,358 → 65,433, `parked_bounds.rc msize 4` 101,328 → 68,916; the
  small ones move by a few hundred (`array_reverse.rc msize 0` 2,153 →
  5,505). The query bytes grow (about 1.2 times): a guarded span keeps its
  words under `not G`. The 15 examples of words alone prove (largest
  query 33 KB).
- **Long calls through the backward form.** `long_calls`' program (words
  alone, two procedures of 20,000 statements, 3 long calls) proves it:
  10 MB of query, 244,280 rlimit, 1.5 s. The same program with park flags
  (`long_calls_with_flags`: `p` parks and wakes `y`) proves the words form
  (33 MB, 1,922,900 rlimit, 3.8 s, 0.6 GB peak). Its form with effects
  makes 61 MB (each of its 40,000 spans is guarded, and its words stay
  under `not G`), and Z3 runs out of its 1 GB on it, so
  `backend_backward` refuses a query past `BACKWARD_MAX_BYTES` (40 MB) by
  name. Measured on that program at 500, 2,000 and 5,000 statements a
  procedure: the form with effects spends 69,522, 275,737 and 683,737
  rlimit (1.5, 5.9 and 14.8 MB); the words form 50,651, 195,697 and
  482,651 (0.8, 3.3 and 8.2 MB). So on a long straight line with free
  flags, the words form is the cheaper one.

**Checked** (tests/certs/backend_backward_sim.rs, backend_far_sim.rs,
long_calls.rs): every memory program, `nested` and every example of
words alone prove the form; the far entry and far jump prove both
backward forms with `msize` 0 and 1; `long_calls` proves it (opt-in, `opt_in_the_long_calls_prove_the_backward_form`). Near misses,
each refuted:

- `park b; a += b + c` with its last word, `XORI r2, 0` (b's operand
  check backward), moved to the front: forward nothing changes, so
  `backend-sim` and `backend-back-sim` prove it, and the structural check
  passes it; backward from a body end with b parked, the run undoes `ADD
  r1, r3` and stops at `ADD r1, r2` with a changed, where the inverse
  stops with a as it was. Both backward forms refute it.
- #418's two near misses (`array_reverse.rc` without its last backward
  stub; double fault (b) in a loop without `BURN w`): the structural
  check refuses them for the form with effects, and the words form
  refutes them.

Mutants, each alone (tests/certs/backend_backward_sim.rs): the words
under `not G` made a `TPark` stop with `E` (the near miss, the double
fault and the memory proofs); `NOWHERE` kept (the count, the build, every
memory proof); no words for an uncovered path end (the memory and words
alone proofs); no cut at the code's start for a fresh path (the words
alone proofs); no byte budget (the light budget test); the cover check
always false, no transfer taken, no span undone (the count test). One
survives: the words case run under the path's whole guard, not `not G`
and the guard. It runs a real run twice under `G` (the encoding and the
effect give the same machine), so the claim is the same and only the
bytes grow.

**Review fix (#427's review, CRITICAL).** The span guard checked the
named registers' flags on the end `E`, leaving out the flag instance's own
register. For a `wake`, the start `S` has that register parked, so an
operand check before the `WAKE` that names it stops the forward run from
`S`: the lemma does not take `S` to `E`, and R-STEP gives nothing. The
structural check allows such code (it forbids naming the register only
after the instance). `park b; wake b; wake b` with the third statement's
code `XORI r2, 0; WAKE r2` proved the form with effects, while its words
form refuted it. Now every named register's flag is checked on `S`
(`sim_effect::backward`), and the own register is left out only where no
operand check names it; a check of a register parked in `S` as a literal
gives no outcome but the words. Each instance's guard, against the
machine its lemma needs:

| instance | what the lemma needs of `S` | now checked on |
|---|---|---|
| every span | operand checks' registers live; temporaries and non-home frame words 0, non-home flags live | `S` (the flags are `E`'s but the own register's); `E` = `S` for the rest |
| access (`^=`, `<=>`) | address register and `d` live, a guarded address below `msize` | `S` (flags unchanged), the address on words the effect does not change |
| park, parkz | `d` live, a `PARKZ` word 0 | `d` live in `S` by construction (`E`'s flag the park's), the word on `E` (unchanged) |
| wake, wakez | `d` at the wake's flag, a `WAKEZ` word 0; no check of `d` | `d` in `S` by construction (`E`'s flag live); an operand check of `d` makes `G` false |
| burn | none (`THorizon` at `BURN w`, law `horizon_bwd`, from any machine) | |
| update, swap, condition code | flags unchanged | `S` = `E` |

The call code, branch pair and stretch hooks change no flag and check
only BR, r30, r31 and the condition register, which their lemmas leave
as they are, so their guards on `E` are the guards on `S`. The counts do
not move: no real program's code checks the register its `wake` wakes.
The near miss, and `park b; wake b` edited the same way (refuted by
`backend-sim` too), are refuted by both backward forms. Mutant M10, the
old guard, is caught by them. M6 (the words run under the path's whole
guard) still survives alone, and with M10 the wrong program proves: it is
no second line of defence, only the same claim while the guard is right.
The byte budget is now a parameter (`backend_backward_within`), and a
light Tier 1 test pins the refusal (M5 is caught there).

**Left:** the backward form's `main` `HALT` and return `SWAPBR` (not
run, #418); the backward stops by lemma (a backward stop lemma per
instance would remove the words under `not G`, so a long memory program
would cost less than its words form).

## The backward stops by lemma (#433)

Slice 13 of #315.

- **The gap.** In the backward form (`sim_undo`), where a span's guard
  `G` is false, its words ran by the encoding: R-STEP covers runs, not
  stops, so it does not say where the backward run from `E` stops. In a
  memory program every span is guarded (its variables' flags are free at
  a body end): 93 of the 159 ends kept their words under `not G`.
- **A backward stop lemma per word instance**
  (`backend_rules::parked_back_lemma`, name suffix ` parked back`). From
  the code's end, every register a free word with a free flag but the
  temporaries (0 and live), backward: when a register that the
  instance's backward check line names is parked, the run stops with
  `TPark` there, the machine as at the end but the temporaries. The
  backward check line is the last line that names a register other than
  r0 and the temporaries, with no branch or come-from at or past it
  (`backend_rules_park::back_line`), so every backward path meets it
  first. The lemma runs the code's words backward by the encoding (not
  R-STEP). The memory and flag lemmas (`backend_rules_mem`) already state
  their backward stops: an access's `TPark` at its last `SLTUX`, `TPark`
  or `TMem` at its backward trap stub, `TPark` at the access; an
  unguarded access's `TPark` at its word; an undone park's `TPark` for a
  flag that is not the park's and `TNull` for a nonzero `PARKZ` word; an
  undone wake's `TPark` for a parked `d` and `TNull` for a nonzero
  `WAKEZ` word; a burn's `THorizon` at its `BURN w` from any machine.
- **The backward stop discipline** (`backend_struct_back`, new
  `Stops::back`). The structural check walks a step's instances from the
  last, with the term machine at each one's end. A word instance's home
  registers that no later instance named are fresh; they must all be on
  its backward check line. The memory or flag instance stops as its
  lemma states. The machine at each such place must be the step's end on
  every home register, r30, r31 and home frame word, with the instance's
  temporaries 0. Past the memory or flag instance, a fresh check is
  refused, and so is a line that names a `wake`'s register (the undone
  wake parked it, #427's review). Where the code does not meet this,
  `Stops::back` is `None` and the words run where `G` is false.
- **The argument** (`sim_stops`), from the end `E` with BR 0, the
  temporaries and the other frame words 0 and the other flags live
  (`need`). The stops are in backward run order; the `k`th holds under
  its condition `c_k` and no earlier one's, each on `E`'s flags (no flag
  changes before the memory or flag instance is undone). Under `not c_1
  .. not c_{k-1}`, every register that a later instance names is live,
  so each later instance is undone by its lemma and R-STEP (a run), and
  the backward run reaches the `k`th instance's end with `E`'s homes,
  flags and data words (the discipline checked that the later instances
  change only temporaries). From there, the instance's backward stop
  lemma gives the stop. So the stop's machine is `E`, its PC at the stop.
  It differs from the real machine only in temporaries and in registers
  that are neither homes nor temporaries (the walk does not compare
  those, for example the condition register). The state at a stop reads
  neither but through a frame word that is 0 there, as forward: at `E`,
  `need` makes every such register 0 but the condition register in a
  condition-code span, and the condition code computes that register
  inside one rule instance, before the instance's backward check line
  (#433's review).
- **The case left.** `need`, no `c_k`, and not `G` is a case that no
  machine takes when the discipline and the guard agree. The hook does
  not drop it: it adds the claim `not (path guard and it)` to the
  certificate (`Made::obligations`, note `sim_stops::UNREACHED`). Where
  `need` is false, the words run.
- **Counted** (`Fallbacks::stopped`, new; test
  `every_end_of_the_backward_form_is_undone_as_its_effect_or_lemma`):
  with memory, (taken from every machine, words under a guard, stopped by
  lemma under a guard) is (66, 93, 0) before and (68, 11, 80) now. The 2
  more taken are burns: their `BURN w` takes every machine with `need`.
  The 11 left: 9 branch pair path ends whose cases do not cover every
  machine, and 2 spans of `a += b + c` in a module that never parks
  (`ADD r1, r2; ADD r1, r3`: backward, a parked b stops after a changed,
  so the stop is not at `E`'s machine). Words alone: unchanged (259, 20,
  0). Pinned.
- **The long calls with park flags fit.** `long_calls_with_flags(20000)`
  through the form with effects: 40,002 spans stopped by lemma, 0 with
  words; 37.2 MB of query (61 MB before, refused by name past 40 MB),
  2,242,948 rlimit, 4.8 s, 0.63 GB peak. Its words form: 33.2 MB,
  1,922,900 rlimit. So the form with effects now fits its budget, but it
  is still about 1.1 times the words form's bytes and 1.17 times its
  rlimit: each span carries its stop machines and its claims at each
  stop. Opt-in (`opt_in_a_memory_program_with_long_calls_proves_the_backward_form`).
- **#427's mutant M6 pinned** (`pisa_hook_words`, Tier 1, 0.01 s): a
  hook gives `[(g, Run), (not g, Words)]`, and the words' path guard
  includes `not g`. M6 (the words under the path's guard alone) fails it.

**Checked** (tests/certs/backend_backward_stops.rs,
backend_backward_sim.rs): every back lemma builds (Tier 1) and proves;
the 13 memory programs, `nested`, the 15 programs of words alone and
the near misses of #418 and #427 give the same outcomes. Near misses,
each refuted:

- `not` with its last line made `EXCH w, [w]` (it names only the
  temporary, but writes a data word): its back lemma is refuted, the
  real `not`'s proves.
- #427's `park b; a += b + c` with its backward operand check moved to
  the front: the discipline refuses the span (backward, b's check comes
  after a changed), so its words run where `G` is false, and both
  backward forms refute it. Without the discipline's machine check
  (mutant MA), the form with effects proves it.
- #427's `wake` that checks its own register: refuted as before.

Mutants, each alone: no machine check in the discipline (MA: the near
miss above and the count); the back lemma at the next line (MB: the
lemma and the memory proofs); a stop's PC at the stopping index (MC);
no `not c_j` of the earlier stops (MD); no case left (ME: the light unit
test `the_case_left_is_unreached_not_dropped`); the backward form
without the stops (MG: the count); an undone wake that never stops (MJ:
the memory proofs). Three survive, each the same claim: the backward
trap stub at the forward stub's index (MI) and a burn's `THorizon` at its
`BURN x` (MK) move a stop inside the same statement's code, and the
claim reads only the statement and the stop's kind; no wake check in the
discipline (ML): the guard's flags on `S` and the case left still refute
the wake near miss.

**Left:** the backward form's `main` `HALT` and return `SWAPBR` (not
run, #418); the stops of a branch pair path end whose cases do not cover
every machine, and of a span whose backward stop comes after a write
(a stop machine with the moved words, as forward).

## The backward form's own ends (#444)

Slice 14 of #315.

- **`main`'s `HALT`.** The inverse starts at the code's end and runs
  backward from the word before it, so its run never takes the word at
  the end index: in `nested`, `main_halt: SWAPBR r31` proved the words
  form (`backend_backward_words`), and only the forward forms refused it
  (the structural check refuses it for the form with effects). Now
  `main`'s first backward segment claims that the forward run from its
  start (the machine at `main_halt`, clean, the end words) stops there
  with `THalt` and BR 0 (`sim_segment`'s `halts`: one step, by the `HALT`
  lemma in the form with effects, by the encoding in the words form,
  then a cut). So the backward run the form certifies starts where a
  forward run ends. The words form refutes the near miss.
- **A procedure's return `SWAPBR`.** A backward path enters a callee at
  its return `SWAPBR` (`sim_call`'s summary, keyed by the callee's exit)
  only through the call's transfer undone from `p + 1`: by the transfer
  lemma (from the exit with `p - e` in r31 the run reaches `p + 1`, so the
  lemma runs that word), or in the words form by the encoding (the
  site's `SWAPBR` jumps back to the exit, and the word there runs with
  the jump in flight). So the caller's segment checks it, and the
  callee's own claim, which starts there, need not. Near miss: `q`'s
  return `SWAPBR r31` made `XORI r6, 0` in `nested` (the run stops with
  `TCome` there); the words form refutes it, and the structural check
  refuses it for the form with effects. So the backward form alone
  certifies a backward run (before, together with `backend-sim`).
- **The path ends' backward stops** (`backend_flow_back`). A pair whose
  two paths start at one `BNZ` on the condition register `c`
  (`cond-jump`, `far-jump`, `far-jump-or`) lands at two places, and each
  landing is the end of one path only: its case covers half the
  machines, and the other half ran its words. Backward, the `BNZ` checks
  BR as a come-from does: from the end with `c` in the other case, the
  run undoes the path's words to the `BNZ` and stops there with `TCome`,
  BR the `BNZ`'s offset for the taken path and 0 for the fall-through,
  every register, flag and data word unchanged. A lemma per pair states
  this for each such path, from any machine at its end (with park flags:
  `c` live, every other flag free), proved on the template's words at
  their real indices by the encoding's backward steps (R-STEP covers
  runs, not stops), once per template and relative shape as the flow
  lemma. The backward form carries it, and the hook gives the stop as the
  other case's outcome (`sim_jumps::stopped`), so the end runs no word.
  The stop is `SAssert`'s (a backward `TCome` on a `BNZ` on the condition
  register): the inverse's join assertion fails there.
- **A backward stop after a write.** `a += b + c` in a module that never
  parks is `ADD r1, r2; ADD r1, r3`: backward, a parked b stops at `ADD
  r1, r2` after `ADD r1, r3` is undone, with a changed, so #433's
  discipline refused the span (the machine there is not the end's). Now
  the discipline keeps, for a word instance's stop, the homes that differ
  from the step's end at the instance's end, with their words in the
  check's term trace (`Back::Park`'s moved homes, as forward the stop
  discipline keeps `moved`), and the hook evaluates them on the start
  `S` it made of the end (the trace's terms are over the step's start).
  The argument is #433's: each later instance is undone by its lemma and
  R-STEP from the machine at its start in the trace, so the backward run
  reaches the instance's end with that machine. r30, r31 and the
  instance's temporaries must still be the end's (0). The memory or flag
  instance's machine must still be the end's on every home (its stops'
  conditions read the end's words).
- **Counted** (`every_end_of_the_backward_form_is_undone_as_its_effect_or_lemma`,
  over every example, the 13 memory programs and `nested`): (taken from
  every machine, words under a guard, stopped by lemma) with memory (68,
  11, 80) → **(68, 0, 91)**; words alone (259, 20, 0) → **(259, 0, 20)**.
  So no end of the backward form runs a word in the programs checked.
  Pinned.
- **The long calls' margin.** `long_calls_with_flags(20000)` through the
  form with effects: 37,238,718 → 37,240,075 bytes (the `HALT` claim of
  `main`'s first segment, 637 bytes, and the longer claim text, 720),
  against the 40,000,000-byte budget: the margin shrank by 1,357 bytes,
  to 2,759,925. It proves at the same rlimit, 2,242,948 (opt-in); its
  words form is 33,177,865 bytes.

**Checked** (tests/certs/backend_backward_ends.rs, and every backward
form test before): every flow back lemma builds (Tier 1), is carried by
its program's backward form (Tier 1) and proves; one of each kind proves
by name (`a_back_lemma_of_each_kind_proves_and_its_near_misses_are_refuted`:
a memory program's `cond-jump` 176 rlimit, the far jump of
`backend_far_sim`'s long arm, `far-jump`, 88 with `msize` 0 and 176 with
`msize` 1, and `real_far`'s `far-jump-or` in the `chacha_quarter_round.rc`
rounds, 88), and each is refuted with its two stops' BRs swapped and with
each stop one word past its `BNZ`; the 13 memory programs,
`nested`, the 15 programs of words alone, the far forms and the long
calls prove the backward form. Near misses, each refuted:

- `main_halt: SWAPBR r31` in `nested`: the backward words form (it proved
  before); `backend-sim`'s words form is refused when built (the link
  jumps into a callee from no call site).
- `q`'s return `SWAPBR` made `XORI r6, 0`: the backward words form.
- a `cond-jump`'s back lemma without `c` live, with the two stops' BRs
  swapped, and with its `BNZ` made `BGTZ` (a negative `c` passes the
  branch backward and does not stop); the real one proves.
- #433's moved backward operand check (`XORI r3; XORI r2; ADD r1, r2;
  ADD r1, r3` in `park b; a += b + c`): the discipline now takes the
  span, with a moved at b's stop, and the form with effects refutes it
  (the inverse stops with a as it was).
- wrong code for the flag instances (`wrong_flag_code_is_refused_or_refuted_backward`):
  a `wake` that checks its own register; b's (and, with `park c`, c's)
  check after a's write; a check after a burn; two flag instances in one
  span; an access whose address register is `d`; a home register as a
  temporary. The form with effects refutes each or refuses it by the
  structural check, and the words form refutes each that is wrong (the
  two flag instances `WAKE; PARK; WAKE` run as one `WAKE`, so their words
  form proves).

Mutants, each alone: the `HALT` claim dropped, and the `HALT` check
taking any end with BR 0 (the `HALT` near miss); the path end stop under
the path's own case, at any start, and with BR 0 (the light unit test
`a_path_end_stops_in_the_other_case`, and the memory and words alone
proofs); the back lemmas not carried (the build test); the back lemma
taking any stop kind (its near misses); the moved homes ignored in the
hook, and none recorded by the discipline (the moved check near misses);
the path end stop counted as taken (the count). One survives: the moved
machine without its r30 and r31 check. The state at a stop reads no r30
or r31 (it compares the homes, the flags and the memory), so the claim
is the same.

**Left:** nothing of #444's checklist.

## A lifted workload kernel through the backend certificates (#449)

Slice 15 of #315. The kernel is `huffman::count_lengths` (the workload
suite's DEFLATE code-length count): it is the lifted kernel with stores
at a run-time index (16 read-modify-writes of `counts[l & 15]`), so it
uses every memory form the lifter makes, and its lift certificates
(`lift`, `lift-mem`, the structural check, `lift-sim`) prove it since
#403, #423 and #432. Its wrapped module has 112 variables (91 in the
frame) and a call each to `load_words` and `store_words`; at `msize` 48
it is 3,320 PISA-T words, 994 of them `EXCH` or `MXOR`, with 32 guarded
accesses. recant-lift `tests/arrays.rs` runs it on the R-MIR interpreter,
the emulator and core.bend, forward and backward.

Three changes make `backend-sim` and `backend-back-sim` prove it:

- **A frame variable's flag across a call** (`sim_state::returned`). A
  call's R-MIR outcome is free, so after `main`'s call a frame variable
  could come back parked. No PISA-T machine holds that flag, and every
  cut claims a frame variable live, so `backend-sim` was refuted at
  `main`'s end. The callee's own segments claim the same of the R-MIR
  run at every cut, its exit included, from a start where it holds (each
  block start has it; the call site's obligation `given` asks it). So
  the callee's exit relation states it, under the call's `ok`, as it
  states the end words in the homes. A home register's flag stays free.
- **The backward run's terms by name** (`rmir_word::Known`, on the PISA-T
  side). `backend-back-sim` undoes the forward run from each of its ends.
  An exchange undone gives back the memory and the word before it as the
  same terms: `store(store(M, a, X), a, select(M, a))` is `M`, and
  `select(store(M, a, X), a)` is `X`, for every `M`, `a` and `X`, at the
  same address term. An exclusive or with the memory undone gives back
  the word before (`(x ^ s) ^ s = x`). These two fold backward only: a forward
  run keeps its terms as the R-MIR run builds them (with them forward
  too, the kernel's `backend-sim` spent 73.9M in place of 97,427). The
  same-definition join below applies in both directions; it is an exact
  identity too.
  And an update with the same definition as an earlier word is that word
  (`Known::update_in`): the uncompute half computes each address again,
  and two names for one term made the paths that meet at a stop's start
  an `ite`, so no later undo folded. Z3 expands each `define-fun`, so
  the solver sees the same terms; only our folds and joins read names.
  Before, the 32 aliasing exchanges were undone as new stores, and the
  query was undecided at the attempt limit.
- **A pool register at a backward stop** (`backend_struct_back`). Where a
  statement swaps a frame variable's word into a pool register and then
  reads a register that is parked, the backward run from its end stops
  there with the word in the pool register and the frame word 0. #444's
  discipline kept the moved homes only, so the stop machine had the word
  nowhere, and the backward form was refuted. Now it keeps every register
  r1..r29 but the instance's temporaries that differs from the step's end
  at the instance's end, as the forward discipline does (#444's argument:
  each later instance is undone by its lemma and R-STEP from the trace's
  machine, which states every register).

**Measured** (empty cache, one thread):

| certificate | result | rlimit | query |
|---|---|---|---|
| `backend-sim` | proved (abstract) | 97,427 | 1.01 MB, 20 lemmas |
| `backend-back-sim` | proved (exact) | 53,750 | 0.43 MB (was 1.48 MB, undecided) |
| `backend-sim backward` | undecided at 100M | — | 1.73 MB, 27 lemmas |

Every end of the backward form is undone as its effect or lemma (taken 50,
under a guard 191, stopped 27; none runs its words). The backward form
is undecided at the attempt limit, and it is not refuted: each claim of
`main`'s segment proves alone (at most 6.9M), but the claim that the
run arrives at `main`'s start (112 words, the flags and the memory as one
conjunction) is undecided at 300M, though its 236 parts alone spend
56.7M in all. One `(push)` check per claim in one query was still
running after 11 minutes. Left for #456 (below).

The suite, against main `3956e05` (two empty caches, one thread, rows by
name): no row is gone, 2 rows are new (the kernel's two simulation
certificates), and 65 changed. 55 `backend-back-sim` rows spend less and
none more (`isqrt_newton` 1,805,048 → 183,877, `modexp16` 5,193,517 →
1,113,529, `crc32_byte` 10,691 → 247; 8 of them memory programs,
`array_reverse.rc msize 4` 2,898 → 2,839). Two backward form rows have
shorter queries at the same rlimit. The other 8 changed rows move
between runs: two flow back lemma rows exchange 176 and 0 (cache order),
and six `LiftStruct` rows of the unchanged `algorithms` test (the R-MIR
side keeps its terms; #433 saw the same). No forward row changed. Sum: 361,164,972 → 354,295,538. Suite: 189
tests, 309 s, 2.36 GB peak.

**Checked** (tests/certs/backend_kernel.rs): the three certificates build
twice to the same text, with the frame variables' flags in the exit
relation (91) and the backward form's ends pinned (Tier 1, about 1 s);
the two simulation forms prove; a 30-variable program whose `v29 +=
v0` stops backward with v29's word in a pool register proves the
backward form; `x <=> m[a]; y <=> m[a]` proves both backward forms. The
backward form's undecided state is `opt_in_` (about 95 s, 0.4 GB). Near
miss: `call_park.rc` with `wake b` after the call made `WAKEZ`, which is
right only when b comes back live: the words form refutes it.

Mutants, each alone, each caught: the exit relation dropped (the kernel's
proof), stated for every home too (the `WAKEZ` near miss), the exchange
fold giving the wrong word back (the kernel's `backend-back-sim`), the
fold by memory and address alone (`x <=> m[a]; y <=> m[a]`), the shared
definition dropped (the kernel's `backend-back-sim`), the discipline's
pool registers dropped (the pool register program). One is caught by a
text pin only: the exit relation without the call's `ok`; where the
callee stops, its outcome's flags are not read, so the claim is the same.

**Left (#456):** the kernel's backward form decided (the arrival at
`main`'s start: one check per part, or a lemma per word of the end
state). Done in #456 (below): it proves by its claim's parts.

## The kernel's backward form by its claim's parts (#456)

Slice 16 of #315. The backward form of `count_lengths` (#449) is
undecided as one query at the attempt limit (100M). Its claim is the
conjunction of the four segments' claims, each `(=> assumed (and c1 ..
cn))`. Taken alone, each conjunct proves. The two large ones do not prove
together: the arrival at `main`'s start (112 words, the flags and the
memory as one conjunction, undecided at 300M) and `main`'s other 367
claims (undecided at 100M without the arrival). One `(push)` check per
claim in one query did not finish in 11 minutes: Z3's incremental mode
is slow on this query (see One check each, above).

**The split (`cert_split::Parts`).** A certificate of two checks (the
premises and `(check-sat)`, `(reset)`, the script with the negated claim
and `(check-sat)`) is read from its own query text:

- the premises' check alone: the query up to its first `(check-sat)`.
  It is proved when the premises are `sat` and vacuous when they are
  `unsat`, as the merged query's first answer is;
- one check per part of the claim, each with an empty first check (so
  `sat`), `(reset)`, then the merged query's second script up to its
  claim, and that part negated. The script is the same text, so the
  declarations, the definitions and the asserted premises of the second
  check (`stack_bases`) are the same;
- the parts: `(and c1 .. cn)` gives the parts of each `ci`; `(=> a b)`
  (two arguments) gives the parts of `b`, each as `(=> a p)`; anything
  else is one part. Text that this reading does not take (a quoted
  symbol, a string, a comment) splits nothing.

**Why it is sound.** The two laws are exact: `(and (and a b) c)` is `(and
a b c)`, and `(=> a (and b c))` is `(and (=> a b) (=> a c))`. So the
parts' conjunction is the claim, and the negated claim is `unsat` on the
script exactly when each negated part is. The lemmas are decided first,
once, each with `cert::prove_in` (as `cert::prove` decides them,
`cert::lemmas`). One that is not proved leaves the claim undecided, and
no part runs. Each part alone (`Parts::part`) carries every lemma. The
reading is the merged query's: vacuous when the premises are `unsat`,
else refuted by the first refuted part, else proved when every part is,
else undecided. Every part is decided.

**Checked** (tests/certs/backend_split.rs):

- `the_parts_of_each_backward_form_are_its_claim` (Tier 1, light: 0.63
  s, no solver). For the backward forms of the 13 memory programs (8 to
  84 parts) and of the kernel (937 parts, 740 of them distinct):
  - the premises' check is the merged query's first check;
  - each part is the merged query's second script with that part negated,
    and carries every lemma;
  - the parts' conjunction is the claim. The test reads each formula with
    its own reader, as clauses: a conjunct under the set of its
    antecedents, with `and` and `=>` of any arity read through. The
    claim's clauses are the parts' clauses, as multisets.
- `the_kernel_backward_form_proves_by_its_parts` (needs Z3): proved.
- `the_parts_decide_as_the_merged_query` (needs Z3):
  - the 13 memory programs' backward forms prove by their parts;
  - two near misses of real lowered code are refuted by their parts
    (words form): `parked_bounds.rc` without its backward stub, and
    double fault (b) without its `BURN w`. Each has the merged query's
    counterexample inputs, by name;
  - the premises' check and every part's are decided.
- `the_parts_rest_on_every_lemma_and_on_the_premises` (needs Z3):
  - `array_reverse.rc`'s backward form with one more lemma that is
    refuted is undecided, and no part runs;
  - with premises made `unsat`, it is vacuous.
- `an_undecided_part_leaves_the_claim_undecided` and
  `undecided_premises_leave_the_claim_undecided` (needs Z3; #456's
  review): the kernel at rlimit 1,000,000 (its lemmas and premises are
  decided there, and 18 parts are not) is undecided by a part; the words
  form of `parked_bounds.rc` without its backward stub at rlimit 500 (its
  premises need 968) is undecided by its premises. Each runs with a cache
  of its own, removed after it, so it keeps nothing in the shared cache.

Mutants of the split, each caught by a test: a part dropped (the last
part, and part 0), a part without its antecedents or its lemmas, the
lemmas not decided, `unsat` or undecided premises read as `sat`, a
refuted or undecided part read as proved, a part not run (the last, and
part 0), and an `or` split as an `and`. The last part of each backward
form is the literal `true` (the stack's capacity claim), so a mutant that
drops it or does not run it changes no verdict. The counts catch it: the
claim test's multisets for a part dropped, and the number of checks
decided for a part not run.

**Measured** (the kernel, empty cache, 20 threads):

| | |
|---|---|
| result | proved |
| parts | 937, and the premises' check |
| rlimit in all | 81,322,782 (the premises and the parts; the 740 distinct parts, since the cache keeps one run of each) |
| largest part | 6,116,793 |
| time | 6.4 s wall, 105 s of solver time |
| peak memory | 0.91 GB (the test process 0.14 GB and its Z3s), at most 51 MB per Z3 |
| cache | 337 MB of entries (768: the 740 distinct parts, the premises, 27 lemmas) |

A proved check's verdict keeps no query text (`prove_by_parts_in`): each
kept the whole ~466 KB part query, about 437 MB for the kernel's 938, and
the test process peaked at 0.50 GB (1.13 GB with its Z3s).

In #456 the merged query stayed undecided; since #490 (bounds guards
omitted on masked shadow addresses and `Mode::Inverse` memory operations
kept unfolded in `sim_effect` to match `inv(P)`), the merged query proves
directly in `backend_kernel::the_kernel_simulation_certificates_prove` as
well as by its parts here.

**Left:** nothing of #456 or #315. The work outside #315 is on #462 (the
optimizer with park flags, a cheaper bounds guard, an `uncall` of a
procedure that burns, a park of a frame variable) and #459 (the backend
guard left out on indexes proven below `msize`).


## Read-only slices at a stated capacity (#471)

Slice of #51 (checklist item 1 of #471, with #466's slice-name rules).
`llvm_ir::read_with(ir, name, slices)` reads a function with external
`(&str, u32)` capacities for read-only `&[T]` parameters (`readonly`,
element size 1, 2 or 4 bytes read from the length's `range(i64 0, HI)`),
placing each slice in `capacity` words of [`DATA`](crate::llvm_mem::DATA)
(`capacity >= 1`, `capacity * elem_bytes <= u32::MAX`, `msize <= u32::MAX`)
and recording [`llvm_slice::Slice`](crate::llvm_slice::Slice) (`ptr`, `len`,
`capacity`) on `Func::slices`. `&mut [T]` and any store into a slice are
refused by name; unnamed slices (`ptr ... %0, i64 ... %1`) are named, while
non-slices (`{*const u8, u64}` by value, `Option<&[u8]>`, `(NonNull<u8>, u64)`,
`(&u8, usize)`) keep their non-slice refusal.

**Soundness invariants:**

- `llvm_slice::all_stated` checks in `cert_lift::lift`, `lift_mem::wrapper`,
  `sim_lift::lift` and `lift_struct::{check, check_unrolled, certificate}`
  that `Lifted::slices` states the exact `(ptr, len, capacity)` list of
  `Func::slices`.
- `pre_slice_<len>` (`(bvule p_i (_ bv<cap> 64))`) is asserted first on the
  full 64-bit parameter `p_i` in `llvm_walk` (`lift`, `lift-mem`,
  `slice_bound`) and `sim_lift` (`lift-sim`), before `pre_range_*` and any
  memory or counter assumption, right where the R-MIR store takes
  `((_ extract 31 0) p_i)` (`lift_marks::bound` asserts `tables` before
  `r.pre`, conjunction-equivalent before any `64 -> 32` extraction).
- `llvm_slice::bounds` checks that every `i64` value in the acyclic/unrolled
  function (`phi`, `add` with `M_a + M_b < 2^32`, `and` with a constant or
  two 32-bit constants, `icmp eq`, `trunc i64 to i1` without `nuw`/`nsw`,
  slice `load`, plus `zext i{8,16,32} to i64` as a `getelementptr` index) has
  a constant upper bound `< 2^32` under `len <= capacity`, so the low 32 bits
  carried by R-MIR equal the 64-bit LLVM value (`lift_rules64::lemmas_64`, and
  `((_ zero_extend 32) var)` in `sim_lift` and `lift_marks`).
- Every load from a slice is a run-time `Kind::Load` (constant-offset slice
  loads have `idx = 0`), `sim_lift::Query::bound` walks with
  `llvm_walk::encode_poison` so stored-memory poison on fixed arrays cannot
  vacuously discharge segment claims under `not seg_oob`, and `oob` in
  `lift` / `lift-sim` plus `lift-rule slice load bound` in `lift_load`
  require `idx + off < len` alongside `idx < capacity`.

**Checked** (`tests/certs/mem_reader.rs`, `tests/certs/slices.rs`,
`tests/certs/slices_near.rs`): the name rules and `(&u8, usize)` near miss,
the capacity and `i64` refusals (including constant-on-constant `and i64` and
commuted `and i64 -2, %s.1`), `all_stated`, the `Bv(64)` precondition order,
all 4 certificate families (`lift`, `lift-mem`, `lift-sim`, `lift-struct`) on
loop-free slice functions and the 3 unrolled families (`lift-mem`, `lift-sim`,
`lift-struct`) on `crc32::checksum` and `crc32::checksum_table` (on RV32IM
`crc32::checksum` lifts in place since #749: its load's bound is
`lift_load_loop`'s, below), and 7 Z3
near-miss refutations (low-32-bit length `2^32`, dropped `pre_slice`, counted
bound `times - 1`, unguarded load `s[0]` at `len = 0`, mutated slice copy-in
offset, 64-bit `add` wraparound in `lemmas_64`, and stored-memory poison
indexing a slice after an unrolled counted loop in `sim_lift`).


## Narrow read-modify-writes and stepped store lemmas (#482)

Slice of #51 (follow-up of #432 and #477). Narrow (`8`- and `16`-bit)
run-time `add` read-modify-writes now lift without a history word via the
5-statement rotate/add/rotate bracket (`h <=> m[a]; h rotl= 32 - w;
h += c << (32 - w); h rotr= 32 - w; h <=> m[a]`). On
`arrays::huffman::count_lengths` (16 `i16` read-modify-writes), ancillary
variables drop from 64 to 32 (0 `Role::History`, 16 `Role::Carrier`),
wrapped variables from 112 to 80 (frame variables from 91 to 59, 21 in
registers; `msize` unchanged at 48), `^= m[...]` memory loads from 48 to 16,
R-MIR instructions move from 208 to 240 unwrapped (272 to 304 wrapped,
trading 32 ancillas and 32 memory loads for +32 in-register rotate/shift
statements across the 16 forward and 16 uncompute brackets), and
`backend_split` backward parts drop from 937 (740 distinct, max rlimit
6,116,793) to 841 (707 distinct, max rlimit 309,265).

To avoid carrying `< 2^w` across `2 * K` chained aliasing `store` terms in
one monolithic query, `lift_store_plan` and `lift_store_steps` decompose
loop-free single-block `Contract::Copy` functions with `K >= 2` stores into
sound inductive lemmas (`fill`, `store 0..K`, and `unstore 0..K` on a free
`m_in` array for `cert_lift::lift`; `fill` and `store 0..K` plus per-word
output claims for `sim_lift::lift`), each proved in Z3 before the stepped
end query and paired with `Refine::Steps` fallback to the unstepped
whole-run certificate when any lemma is not proved (so near-miss bugs in a
middle store are still refuted with concrete counterexamples). On a cold
cache, `arrays::huffman::count_lengths` proves at max rlimit 6,145,504
(`cert_lift::lift`, removed from `LONG`) and 454,523 (`sim_lift::lift`).
Also retains `zext64` in `llvm_slice_ptr::State` (paired with
`recant_lift::slice_ptr::State`) so `zext ... to i64` into a derived slice
pointer is refused regardless of textual block order, and checks width
wrapping in `recant_lift::bound::Outside::min` on `Add`.


## Backend unsigned range bounds and power-of-two region masking (#490)

Slice of #51 and #462 (follow-up of #459 and #488). `backend_terms::term_range`
and `term_max` mirror `recant_backend::flow::mem::expr_range` on SMT-LIB
bit-vector terms (`bvadd`, `bvsub`, `bvmul` with `64`-bit overflow check,
`bvshl`, `bvlshr`, `bvand` via `bit_mask`, `bvor`, `bvxor`, and `0..=1`
boolean encodings), so `backend_struct`, `backend_struct_mem`,
`backend_struct_park` and `backend_struct_back` certify unguarded `exch` /
`mxor` instances whenever `term_max(addr) < msize` while still requiring a
guarded instance against `msize` otherwise.

On fixed-size non-slice arrays, constant tables and store shadows (with
`base` the region base plus static word offset `k` and `len` the remaining
words from `k`), `recant_lift::store::bounded_address` and
`lift_store::smt_bounded_address` emit `base` (`len == 1`) or
`base + (off & (len - 1))` (`len > 1` a power of two; equivalent for every
in-bounds `off < len`, and structurally `< base + len <= msize` after R-MIR
flattens `x` into an ancilla variable). `lift_load`, `lift_store`, `lift_rmw`
and `lift_store_plan` certify the masked load, store and read-modify-write
forms, with `bounded` safe at bit-widths `from > 32`. In `sim_effect`,
`Mode::Inverse` (`place.stops`) keeps backward `MemOp::Xor` and `MemOp::Exch`
terms unfolded (`undo = dir == Dir::Backward && !place.stops`) to match
`rmir_state`'s unfolded `inv(P)` encoding while `backend-back-sim`
(`!place.stops`) keeps folding against forward R-MIR; all three kernel
backend simulation certificates (`backend`, `backend_back`, and merged
`backend_backward`) now prove directly in `< 0.8 s`, and `backend_split`'s
max part rlimit on `huffman::count_lengths` drops from `309,265` to `15,278`
(`16,616` on premises).

## Low-word `i64` values (#488)

Slice of #51. The scan of #488 (900 real functions: the workloads, the
suite and the fixtures) finds one form that lifts real functions alone:
`i64` values whose high words no instruction reads. The real program is
`quant::rounding_divide_by_pot` (2 copies: the workloads crate and the
kernels fixture): `%notmask = shl nsw i64 -1, (zext %exponent)`, then
`trunc` to `i32`.

- **The reading** (`llvm_ir::read_with`). A function with no slice
  capacities that the 32-bit reading refuses is read again with `i64`. It
  is taken only when `llvm_low64::facts` holds at the end of that reading:
  each 64-bit value is defined by `zext iK to i64` (`K <= 32`) or `shl i64`,
  and read only as an operand of a 64-bit `shl` or of `trunc` from `i64` to
  `iK` (`K <= 32`); no 64-bit parameter, return word or phi; no loop and no
  array in the function. Else the first refusal stands, and when the second
  reading read the function, the form's reason follows it
  (`llvm_low64::REFUSED`). No other real function's reading or refusal
  changes (the scan, before and after: 898 of 900 rows byte-identical).
- **The facts** (`llvm_slice::bounds`, now `llvm_low64::Fact` per value).
  With slice capacities, each `i64` value is `Fact::Below(M)` as before
  (#471). Without, each is `Fact::Low`: its R-MIR word is its low 32 bits.
  `lift_rules64::lemmas_64` (moved from `lift_rules`) states an operand's
  word by its fact and claims, under no poison, the result's word by its
  fact, against the 64-bit reading (`llvm_bv`, poison included). It takes
  the shift template too: the table's 64-bit `shl` steps are
  `m ^= 1; m rotl= n; t ^= (a * m) * (n < 32)` (`recant_lift::rules::shift_steps`):
  the low word of a 64-bit shift by 32 to 63 is 0, not poison.
- **The whole-run certificates** read the 64-bit values as they are.
  `lift` and `lift-sim` need no change: the function has no loop, so no
  low-word value is at a loop top (`sim_lift` refuses a `Fact::Low` there).
- **Certified** (`tests/certs/low64.rs`): the kernels copy proves `lift`,
  `lift-sim` and its 13 `lift-struct` lemmas (the `zext`, `shl` and `trunc`
  lemmas are 64-bit ones). Refuted: the lifted program with the shifted
  constant `-1` changed (`lift`), and the `shl` lemma with the 32-bit steps
  (`a << (n - 32)` at 32 to 63). Refused by the structural check: the lifted
  program without the mask `(n < 32)`. Refused by the reading, by name:
  rustc's IR with one line changed (`lshr i64`, `add i64`, a 64-bit value
  read by a 32-bit `xor`, and `fix16_div`'s loop shift as its low-word
  steps in the loop).
- **Left** (#488): `i64` values whose high word is read (`round_sat_q14`,
  `round_sat_q15`: an `i64` parameter, `ashr`, `smax`/`smin`;
  `saturating_rounding_doubling_high_mul`: a 64-bit product and `sdiv` by
  `2^31`; `wrap_angle`: 64-bit `sdiv`/`srem` by a constant).

## Two-word `i64` values (#496)

Slice of #51, the next forms of #488's ranking: `i64` values whose high
word is read. The real programs: `fir::round_sat_q15` and
`iir::round_sat_q14` (an `i64` parameter, `add`, `ashr` by a constant,
`smax`, `smin`, `trunc` to `i16`), and
`quant::saturating_rounding_doubling_high_mul` (the 64-bit product of two
`sext` words, `icmp sgt`, `select`, `add`, `sdiv` by `2^31`; the kernels
fixture's copy and `kernels::refused_wide`, which inlines it).

- **The reading** (`llvm_ir::read_with`, `llvm_two64`). When the 32-bit
  reading and the low-word reading refuse a function with no slice
  capacities, it is read at 64 bits again (`llvm_ir::read_at`) and
  `llvm_two64::expand` makes it a 32-bit function: each `i64` value `%v`
  is the words `%v.lo` and `%v.hi`, an `i64 noundef` parameter is the two
  parameters `%v.lo`, `%v.hi`, and each 64-bit instruction is its group of
  32-bit instructions (`llvm_two64_groups`, stated apart from the lifter's
  `two64_groups`; the words of a constant are its low and high 32 bits; no
  flags). The groups: `add` (the carry of the low words), `ashr` by 1 to
  31, `smax`/`smin` and `icmp sgt` (the high words signed, then the low
  words unsigned), `sext i32` (high word `0 - (a >> 31)`), `select` of two
  constants (a mask per word, `b ^ ((0 - zext c) & (a ^ b))`; the mask is
  poison when an arm is, where LLVM's `select` is not, so an arm that is
  a value is refused), `sdiv` by `2^k` (`k` from
  1 to 31: the bias `2^k - 1` of a negative dividend, then the `ashr`
  steps), `mul` (below), and `trunc` to `iK` (`K <= 32`: of the low word).
  Refused, by name (`llvm_two64::REFUSED`): any other 64-bit instruction, a
  `poison` or `undef` operand, a 64-bit phi, a 64-bit parameter other than
  `i64 noundef %v`, an array, a value read but not defined (a 64-bit value
  read outside its words), and a name defined twice (a group's name
  taken). A 64-bit return word is refused too, but the 64-bit reading
  refuses it first (`type i64`), so that check is not reached from IR. The
  64-bit reading reads `sdiv i64` (`llvm_line`; no reading evaluates it,
  `llvm_ops::bin` refuses it). A refusal of this reading adds nothing to the
  function's refusal.
- **The group lemmas** (`lift_two64::lemmas`, one per distinct query, in
  the list of `lift-struct` and `lift`). Each states the 64-bit
  instruction's operands as 64-bit bits with a poison flag, and their words
  as bits 0 to 31 and 32 to 63, not poison, when the operand is not
  poison; it claims, when the 64-bit instruction is not poison (its 64-bit
  reading, `llvm_bv`; `sdiv` by `bvsdiv`, `lift_two64_mul::sdiv`), that
  the group's words are its words (`trunc`, `icmp`: its value), not poison.
  The "not poison" is part of the claim on purpose: a group that made
  poison from words that are not (a shift by 32) would widen the lift
  certificates' poison waiver. A near miss pins it: the `ashr` group at
  `k = 0` (`a.hi << 32`, poison; its bits are right) is refuted.
  `mul nsw` is stated without `nsw` (a stronger claim: `nsw` only adds
  poison, and its 128-bit product is outside the products the scripts
  define). The lemmas compose by SSA order: each 64-bit value not poison has
  its words in its two values, so the 32-bit function gives the 64-bit
  function's result wherever that is not poison.
- **The product's plan** (`lift_two64_mul`). The `mul` group's high word
  against `bvmul` in one query is undecided at the attempt limit (rlimit
  100,000,222, 16.9 s, `unknown`). So four general lemmas, each proved
  exactly: **exact** (two words below `2^16` have an exact 32-bit product),
  **halves** and **words** (a 64-bit product split at 16 and at 32 bits:
  ring identities, with scalings as `bvmul` by a literal; with `bvshl` Z3
  does not normalize them, `unknown` at the limit), and **low** (the low
  word of a product of zero-extended words). Their instances are premises
  of the `mul` group's lemma (8 instances), whose products are the
  scripts' `mul32`/`mul64`; its abstract form (every product
  uninterpreted) decides it: rlimit 32,311,209. Sound, as every abstract
  form here: each instance holds of `bvmul` by its lemma. Each instance
  names the products of the group's operand terms (`mul32 a.hi b.lo`),
  never the group's own product values: an instance on `t22` would assume
  the group right, and a group whose `t22` is `a.hi * b.hi` proved
  (#1006); it is now refuted, as each group of other words or halves is.
- **The whole-run certificates** read the 32-bit function as they read any
  other. `lift` carries the group lemmas (proved only when each one is);
  `lift-sim` proves the program against the two-word reading and carries
  none (`cert_split::split` takes no lemma: the suite proves `lift-sim`
  claim by claim). Two shapes keep their products comparable: the `sext`
  group's high word is the term the lifted program writes too (an `ashr`
  is a different circuit in each, and the sign word feeds the product's
  cross terms; with `ashr` the product's `lift-sim` claim was undecided at
  the limit, abstract and exact), and the 64-bit `select` is a mask (the
  rule table's `select` multiplies by its condition, which the abstract
  form leaves unread: with it `lift` and `lift-sim` were undecided).
  The whole-run `lift` of the product's program proves in its abstract
  form at rlimit 143,711,709 (47 s), above the attempt limit: it was in
  the tests' `LONG` list until #500, which proves it by its parts (below,
  #500). Its `lift-sim` proves too: its exact form at rlimit 930,158
  (0.14 s cold), after its abstract form spends the attempt limit
  (100,003,763, 17 s cold; since #500 its exact form is tried first,
  `EXACT_FIRST`). In the solver suite a loop-free kernel's `lift` is
  the structural check (the whole-run form is the audit run's). The
  whole-run `invert` of the product's program is undecided (`sat,
  unknown` at the attempt limit; its abstract form has no answer after
  1,200 s at the long limit); its `invert-sim` proves (rlimit 3,354), and
  the tests' `INVERT_BY_SIM` list made the `invert` test prove it in that
  form until #500, which proves it by its parts in cases (below).
- **Certified** (`tests/certs/two64.rs`, `tests/certs/two64_mul.rs`):
  both `round_sat` functions prove `lift`, `lift-sim` and every
  `lift-struct` lemma (5 group lemmas each); the product's two fixture
  copies prove `lift-sim` and every `lift-struct` lemma (7 group lemmas,
  the product's with the plan), and the `kernels::quant` copy the
  whole-run `lift`. Refuted: the lifted program with the low word of
  `2^(s-1)` changed (`lift`), and each group with one instruction changed
  (12: `add` without the carry, `ashr` with `lshr` for the high word,
  `smax` with a signed low compare, `smin` with `smax`'s compare, `trunc`
  of the high word; `mul` without `a.lo * b.hi` and without the column's
  carry, `sdiv` with a bias one bit short, `sext` with `add`, `select` with
  the low words' mask in the high word, `icmp sgt` with an unsigned high
  compare, `trunc` to 32 bits of the high word), and the `ashr` group at
  `k = 0`, whose bits are right and whose low word is poison. Refused by the
  structural check: the lifted program with a changed constant. Refused by
  the reading, by name: rustc's IR with one line changed (22 near misses,
  `tests/support/two64_ir.rs` in recant-lift, read by both test crates).
- **Left** (#496): 64-bit `sdiv`/`srem` by a constant other than `2^k`
  (`q16::wrap_angle`); `sub` and the other 64-bit instructions no real
  program needs yet; a 64-bit `select` with an arm that is a value (no
  real program has one); the product's whole-run `lift` within the
  attempt limit and its whole-run `invert`; and #496's other items.

## The 64-bit division by a constant (#498)

Slice of #51 (#496's follow-up). The real program: `q16::wrap_angle`
(`a - 2 PI floor((a + PI) / 2 PI)` by `div_euclid`: rustc's `sdiv` and
`srem` of `i64` by `2 PI = 411,774`, `ashr` by 63, `add`, `trunc`).

- **The groups** (`llvm_two64_div`, stated apart from the lifter's
  `two64_div`). `sdiv` and `srem i64 a, d`, `d` a constant from 3 to
  `2^31 - 1` that is no power of two: the magnitude `|a|` (the sign word
  `0 - (a.hi >> 31)`, a `xor` and an `add` with its carry), then a
  restoring division of `|a|`, one stage per bit from bit `63 - k0`
  (`k0 = bits(d) - 1`: the top `k0` bits are below `d`, so they are the
  first remainder): `y = fshl r, s, 1`, `g = icmp uge y, d`, `m = sext g`,
  `r' = y - (m & d)`, and for `sdiv` the quotient word `q' = fshl q, m,
  1`; then the quotient (or the remainder) negated when `a < 0`. 46
  stages for 411,774. `ashr i64 a, 63`: the sign word in both words. No
  `udiv`: the lift certificates compare the same operators on both sides.
  Refused, by name: `srem` by `2^k`, a negative divisor or one of `2^31`
  or more, a divisor that is a value, `ashr` by 32 to 62.
- **The 64-bit reading** (`lift_two64_div`). Z3 decides no claim that
  links `bvsdiv`, `bvudiv` or `bvurem` by such a constant at 64 bits to
  anything else (#498 measured each as `unknown` at the attempt limit: the
  group against `bvsdiv`; a long division by 32-bit `bvudiv` steps against
  `bvudiv`; a bit-by-bit restoring division against `bvudiv`; even
  `x = (x / d) d + x % d` for `bvudiv` at 32 bits). So the group's lemma
  reads the 64-bit instruction as Euclid's (as `llvm_bv::euclid`, #158):
  `u = |a|`, fresh `q`, `r` with `u = q d + r` (128 bits) and `r < d`,
  then `sdiv` is `q` and `srem` is `r`, negated when `a < 0`. For `d > 0`
  the pair is unique, so this is LangRef's meaning; `pin(8)` proves it
  equal to `bvsdiv` and `bvsrem` at 8 bits for every dividend and every
  divisor from 1 to 127, and its poison (`poison`, which the reading
  uses) equal to LangRef's: the operand's for `sdiv` and `srem`, and also
  a remainder that is not 0 for `sdiv exact` (rlimit 1,317,093).
- **The plan.** Five exact lemmas, then the group's lemma in its abstract
  form (the products by `d` are `(dmul x)`, which the query defines as
  `bvmul` by the literal and `smtlib::abstract_products` declares
  uninterpreted; no query of main has `dmul`):
  **stage** (general: one stage of the builder keeps `V = Q d + r, r < d`
  when `V' = 2 V + b` and `Q' = 2 Q + c`; rlimit 18,561);
  **chain** (this group: the instances of **stage** for the group's 46
  stages give `|a| = G d + R`, `R < d`; each instance applies the
  builder's stage to the group's own remainder and bits, and its
  conclusion is the next instance's premise on the group's next
  remainder, the same term only when the group's stage is the builder's;
  4,136,445);
  **signs** (this group, bit by bit, with **chain**'s claim as a premise:
  the group's magnitude is `|a|`, its words are `G` or `R` with `a`'s sign,
  and for `sdiv` the quotient words are `G`; 5,257,102 and 1,007,851);
  **ring** (general: `(x d + r) - (y d + t) = (x - y) d + (r - t)`; 64);
  **core** (general: a 65-bit signed `k` in 128 bits with `-d < k d < d`
  is 0; 890,429; stated on `zext(x) - zext(y)` it is `unknown`). The
  group's lemma (`sdiv` 21,961,277, `srem` 29,548,573) has **chain**'s and
  **signs**' claims, the reading's pair and the instances of **ring** and
  **core** as premises. The lemma builder refuses by name a group that is
  not the checker's own builder's (`is not the division group the checker
  builds`); `lemma_as_given` skips that check for the tests' near misses.
- **Certified** (`tests/certs/two64_div.rs`): each lemma and plan lemma,
  `lift-sim` claim by claim (262,010), every `lift-struct` lemma, and the
  whole-run `lift` (529,981). Near misses: 7 IR lines on both readers
  (`sdiv` by -411,774, by `2^31 + 1` and by a value, `srem` by 4, `srem`
  of poison, `srem` as `urem`, `ashr` by 62), each refused by name; 4
  division groups with one instruction changed (a stage's `uge` as `ugt`,
  the magnitude without its carry, the quotient's sign without its carry,
  the remainder's high word 0), each refused by the builder check, and
  built as given not proved, the last three with **signs** refuted.

## The product's whole-run certificates by parts and cases, the division in the fixture, wide counterexamples (#500)

Slice of #51 (#498's follow-up). Three items of #500.

- **The whole-run `lift` of the two-word product by its parts.** The
  product's program (`quant::saturating_rounding_doubling_high_mul`, the
  fixture's `kernels::quant` copy and `kernels::refused_wide`, which
  inlines it) has a claim of 57 conjuncts: the run ends, no unrolling is
  passed, no guarded panic, the result word, and each of the other 53
  variables back at its start (the ancillas 0). As one query its abstract
  form proves only at rlimit 143,711,709 and its exact form is undecided
  at 1,000,000,000 (#496). By its parts (`cert_split::prove_by_parts_in`,
  #456: the premises' check, then each conjunct under its antecedents
  alone on the same script, the 7 group lemmas decided first), every part
  proves in its exact form: the most 65,471, the premises 11. The claim is
  the same claim (the two laws of #456 are exact), so the certificate is
  not weaker: the merged query's second check is `unsat` exactly when each
  part's is.
- **The whole-run `invert` by its parts in cases (`cert_split::Parts::by_cases`,
  `cert::invert_cases`).** The `invert` claim of the product's program
  (both directions, every store from any start: 110 parts) is undecided
  as one query (also at the long limit after 1,200 s, #496), and by its
  parts alone 26 parts are undecided in their exact form and 8 of them in
  their abstract form too (4 distinct claims, each in both directions; at
  the long limit, 2 of them prove in their abstract form at 484,116,489
  and 596,277,884, and 2 reach the 1,800 s hang guard). Each run's guards
  merge both arms of the program's branch with `ite`, and a run from any
  store takes either arm. So each part is split again by cases: the guard
  of the first branch that each direction's first run reaches on every
  path (`rmir::Run::branches`, the guards with the arrival guard `true`;
  for the product `g3`, the forward run's, and `g473`, the backward
  run's). Each part `p` gives the 4 parts `(=> l1 (=> l2 p))`, `li` the
  term or its negation. In every model exactly one of the 4 assignments
  holds, so their conjunction is `p`, whatever the terms are: the choice
  of terms decides only the cost, never the claim. A term must be one term
  (an atom or one balanced list, with no text the reader does not take),
  so a case cannot add text outside its implication; else the split is
  refused (`None`). With no term the parts are #456's, byte for byte. All
  440 parts prove in their exact form: the most 18,922,040, 12.9 s of
  solver time in all. `invert_cases` builds `invert`'s query byte for
  byte (the same code; a Tier 1 test compares both on every lifted
  function).
- **Tests.** `tests/certs/two64_whole.rs`. Tier 1 (no solver): the parts of
  both whole runs of both copies are their claims, read by the tests' own
  clause reader (`tests/certs/clauses.rs`, moved from `backend_split`):
  each part runs on the merged query's own script with its lemmas, and the
  parts' clauses are the claim's, each under every one of the `2^k`
  assignments (57 and 440 parts); the case terms are pinned (`g3`,
  `g473`); `invert_cases` adds no text; a case that is not one term is
  refused (7 texts). With Z3: both whole runs of both copies prove within
  the attempt limit, and the near misses are refuted by their parts: rustc's
  IR with the saturated result `2147483647` as `2147483646` (`lift`; the
  counterexample is `a = b = i32::MIN`), the IR's rounding nudge
  `1073741824` as `1073741825` (`lift`), and the `invert` claim that `x2`
  comes back as `x3` (by cases). Opt-in: each whole run is undecided as
  one query. The tests' table `BY_PARTS` (in `tests/certs/support.rs`)
  lists the four claims proved by parts, each with why; `support::prove`
  and `support::prove_cases` read it, and the `invert` test proves the
  listed `invert` claims by their cases. The product's `lift` left
  `LONG`, and `INVERT_BY_SIM` is gone (empty). `EXACT_FIRST` gains the
  product's two `lift-sim` claims (exact 930,158, where the abstract form
  spends the attempt limit).
- **Current `two64` whole-run status (#672, #675).** Since #672 reduced the
  compact multiplication ancillas (`20 -> 17`), the counts are now **23**
  `lift` parts (108,317 rlimit across the parts excluding lemmas; largest
  check 32,311,209 on a lemma) and **168** `invert` parts (`42 × 4` cases
  under `g1` and `g187`; largest case rlimit 5,034), and `BY_PARTS` now
  lives in `tests/certs/support_lists.rs`. `BY_PARTS` (`support::prove` /
  `support::prove_cases`) is the only supported entry point at
  `ATTEMPT_RLIMIT` (100M, where monolithic `cert::prove` returns `Unknown`
  on 10/10 Z3 seeds; pinned by Tier 1 test
  `the_whole_runs_are_proved_by_parts`). The audit suite
  (`tests/backend_audit/main.rs`) remains the known single-query exception,
  proving both `lift` copies via `cert::prove_in` at `LONG_RLIMIT` (2B,
  recorded in `certs.lock` as `proved @2000000000`).
- **The division in the fixture.** `recant-lift-kernels` includes the
  workloads' `q16.rs` (`#[path]`, as `quant.rs`; its float conversions
  stay out, `#[cfg(feature = "std")]`, a feature the fixture declares and
  never enables), so `kernels::q16::wrap_angle` lifts (the only q16
  function that does) and the solver suite proves its whole-run `invert`
  (abstract form, rlimit 352,998), `invert-sim`, `backend-sim` and
  `backend-back-sim` (the rlimits are in the PR's table), and its
  structural lift check. `energy.lock` gains its row, and the pinned
  rewrite and e-graph counts and the meter budgets move (#500's PR body
  lists each).
- **A counterexample of up to 128 bits (`model`).** `Val::Bv` holds a
  `u128`, so a refuted lemma with a 128-bit input (the division plan's
  **core** and **stage**, #498) reads as `Refuted` with its
  counterexample; before, it was an error (`number too large to fit in
  target type`), which failed safe. A wider value is still an error.
  Tests: `model`'s unit test (hex, binary and `(_ bvN w)` forms of a
  128-bit value; a 132-bit value is an error); with Z3
  (`tests/certs/two64_div.rs`), the `sdiv` group's **core** without its
  range premise and **stage** without `q2 = 2 q + c` (#498's mutants Z1
  and M2, as near misses) are refuted, `k` and `q2` wider than 64 bits.
- **Left** (on #51): the audit run's whole-run forms of the new kernels
  (the solver suite skips `audit_`), and #500's other items (the other
  64-bit instructions, the slice, loop, store and `alloca` forms).

## Local arrays and copies (#503)

- **The reading (`llvm_alloca`, trusted, written apart from the lifter's
  `recant_lift::local`).** `llvm_ir::read_at` rewrites a function's lines
  before it reads them. **A copy** `call void @llvm.memcpy.p0.p0.i64(ptr
  %d, ptr %s, i64 L, i1 false)`, `L` a constant multiple of 4, is `L / 4`
  moves of a 32-bit word at byte `4 k` of both sides, in order
  (`memcpy`'s sides do not overlap; a copy within one local array is
  refused). **A local array** is `%a = alloca [N x i8], align A` whose
  every use is a `getelementptr` of `i8` at a constant index from it (or
  from such a pointer), inside its `N` bytes; `llvm.lifetime.start.p0` or
  `end.p0` of the array itself; or a side of a copy at a multiple of 4
  bytes; all in one block. It is memory of the function's own frame (LLVM
  Language Reference, `alloca`): no caller sees it. In one block the lines
  run in order, so a copy out of it moves the words that the copies into
  it set last; its lines are dropped, and it has no data word and no store
  variable. **Undef.** `alloca` memory holds `undef` until it is stored,
  and a lifetime marker makes it so again; a copy of such a word is
  refused by name, so no `undef` word enters a reading and no claim waives
  anything for the array. A copy's side that is no local array becomes
  the lines `%"memcpy.<line>.<k>.src" = getelementptr inbounds nuw i8, ptr
  %s, i64 4k` and `%"memcpy.<line>.<k>" = load i32` (or `...dst` and a
  `store i32`), which `llvm_mem` and `llvm_ret` take or refuse under their
  own rules. The lifter writes the same lines from the same rule, so a
  word an array gives a copy is the input `memcpy.<line>.<k>` in both
  readings. A function with an `alloca` this reading refuses is not
  rewritten: each `alloca` line is refused, with the reason (an `alloca`
  of no byte array, a pointer at a run-time or outside offset or in steps
  other than bytes, a second block, a copy's word misaligned or past the
  array, a copy of a word before a copy sets it, a lifetime marker inside
  the array, a copy within the array or of bytes that are not whole words, a
  copy longer than a side's stated `dereferenceable(N)` or than 65,536
  bytes, or copies of more than 65,536 bytes in all in one function
  (bounded before any line is written), an offset past `2^32` bytes
  (checked arithmetic), text after a copy's or a lifetime marker's call
  but attribute groups `#N`, a name written with an escape in a function
  this reading rewrites, and any other use of the pointer: a `load` or a `store` through it, no
  real program having one yet, a call, a store of the pointer). A copy of
  no constant length, volatile, of other than whole words with no local
  side, or whose names the function defines (its parameters on the
  `define` line included) stays a call, refused with the reason. **No
  name twice.** `llvm_ir::read_at` refuses any function that defines a
  name twice: parameters, block labels and values together, each name's
  `\XX` escapes decoded, type names (`byval(%T)`) left out
  (`llvm_names::twice`; LLVM's verifier refuses such IR too), so no line this reading writes shares a
  name with a value of the function. #503's review found that the clash
  set lacked the parameters: a parameter named `memcpy.<line>.0` was
  read as the copy's word, and the wrong lift proved; both readers now
  take the parameters' names, and that IR is a near miss.
- **A line's tail (`llvm_tail`, #503's second re-check).** Every line
  the checker reads (`llvm_ir::read_at`, `llvm_alloca`, `llvm_names`,
  `llvm_slice_ptr`) goes through `llvm_tail::text`: the comment from the
  first `;` outside quotes, the tail from the first `,` outside quotes and
  brackets that `!` follows, and the tail must be attachments alone (`,
  !kind !N`, `, !kind !{...}`); else the line is refused (`text after a
  metadata attachment`). Before, the reading cut each line at its first
  `", !"`: an attachment then a second instruction (`, !noalias !3 store
  ...`) after a copy or a lifetime marker was dropped unread, and a wrong
  lift proved on all four lift certificates. A line so refused passes
  the local arrays' rewrite as it is. Two instructions on one line with
  no attachment between them are refused by the gate (#509, below).
- **The gate (`llvm_gate`, #503's fourth re-check, #509): an allow list
  for every function.** `read_at` first checks the module's text
  (`llvm_gate_text::check` with `llvm_lex_line`, #509's review and
  re-check). What holds: on every line of a function the checker takes,
  and on each module line it depends on, the productions match the line
  token by token to its end, which stops a second instruction or entity
  there; on every other line these rules refuse a second entity or
  instruction, as a separate token or glued to the one before it (#516
  closed #509's third review's F1, `!7define` and `4store`; F2, a second
  instruction with a value, `… align 4 atomicrmw xchg …`; F3, an id
  written another way, `#03` after `#3`). Each rule refuses by
  name at its line: every byte `\n` or
  printable ASCII (a bare `\r` ends a comment for LLVM: the review's
  cr01 and e03r), no string open at a newline (e01, e03), every line
  lexed to its end into tokens of LLVM's classes, each ended where LLVM
  23.1.1's `LLLexer` ends it (`%N`, `@N`, `!N`, `#N` and an integer at
  their digits, a type `iN` at its digits, a keyword at its last letter,
  digit or `_`), no two tokens but `c"..."` glued (`two tokens with no
  space between them`), every id LLVM's printing of its number (`a
  number of a name or label not as LLVM prints it`: LLVM reads `%02` as
  `%2`, wraps `#4294967297` to `#1`), no quoted label, `$`, `+` before
  no `inf`, or word LLVM cuts after `cc` (no `/`, so no block comment,
  which rustc's LLVM 23 reads; a bare `!` only before `{`), every line of an allowed kind (the
  module-level kinds rustc writes, at column 0, `source_filename` and
  `target` lines whole, and in a body an indented line, a label, a
  comment or a blank line: the review's dl01 indented a big-endian
  layout), one entity per line (after its start no word or `name =` on
  which LLVM 23.1.1's parser starts an entity; outside brackets no
  instruction word of its `parseInstruction`, with a result or not, but a
  constant expression's opcode with its flags and `(`
  (`llvm_gate_words`); and balanced brackets:
  the re-check's dl02 joined a big-endian layout to the triple), the
  target lines before the first entity, exactly one data layout
  (rustc's), and no name (attribute groups and metadata included, each
  id canonical, so text equality is LLVM's) defined twice. Then it passes every line of the function (after the comment
  cut and the tail parser) through the gate, before any other reading:
  its tokens (LLVM's lexer, total over any text) must be ONE of the 24
  productions (`llvm_gate::PRODUCTIONS`, the line shapes rustc writes in
  the real functions both readers take: #509's scan, 154 functions and
  5,566 lines, and the kernels fixture with debug info), read as a slice
  that each production takes from the front and must leave empty. An
  operand is a type, flags and attributes from its kind's explicit set in
  LLVM's order, and ONE value token (a local, a global, an integer as LLVM
  prints it for its type, or the kind's keyword); no constant expression
  but the panic's `inttoptr (i64 N to ptr)`. A name holds only
  `[-$._A-Za-z0-9]`, and a line of a production must be byte for byte
  LLVM's printing of its tokens (`llvm_printed`), so each text split after
  the gate (`" = "`, `' '`, `'@'`, `'('`, `split_top`) cuts the line
  between the gate's tokens. Then each module line the function depends
  on must be a production of `llvm_gate_module::MODULE` (each table a
  `getelementptr` or a copy reads, each panic's `declare` and its
  attribute group; the layout line is `llvm_gate_text`'s), else the function is
  refused naming that line. A function `llvm_alloca` rewrites keeps to
  #503's nine shapes too (`llvm_gate_touched`). So no token is skipped,
  no constant expression is an operand (b01), a split at `" = "` reads a
  gate-passed line as its tokens (c02, d01), two instructions on one line
  are refused (v07), a comma in a string attribute makes no parameter
  (a07), and no string hides a definition (e01, e03). The lifter's `gate`
  is the same, written apart; the deny rules stay as a second line, each
  reached by a near miss the gate takes, but those #516 removed: the
  table's linkage, initializer form and byte order (the `global`
  production and the layout rule refuse first) and the aggregate field
  width (the `insertvalue` production). A line of no production is
  refused with its construct's name (`llvm_gate_construct`, #516), the
  same words as the lifter's, so the scan ranks the real functions by
  their first refusal again. The opt-in `tests/oracle.rs` (rustc's
  `llvm-as` and `llvm-dis`) holds 2,000 seeded mutants of the kernels IR
  and the token near misses to LLVM's meaning and structure; a lift's
  reading there holds its data memory, so a table byte changed (the
  review's r7_byte0) is read otherwise by both readers.
  What these do not check: the lines the checker never reads (another
  function's body, metadata); each name's type is the name table's
  (below). `tests/certs/grammar.rs`: the 17 near misses of
  `recant-lift/tests/support/grammar_ir.rs` and the 13 of `text_ir.rs`
  (the review's three, the forbidden bytes, the line kinds, the layout, a
  second `define`), each refused by name, and every line of the 31
  kernels functions both readers take changed by one token (14,317 line
  mutants, 606 of them two values of different types swapped), each
  refused by both gates or read alike by both readers (a flag or an
  attribute dropped).
- **The type of each name (`llvm_gate_names`, #566, trusted).** After
  every line of a function is a production, and before its module lines,
  each local name must be defined once in the function and used only at
  the type of its definition. LLVM's parser rejects every other text;
  before #566 the checker read it, and #566 found on main that the lifter
  then lifted it and the structural check passed the lift: `crc32_step`
  with its `select`'s condition swapped for the `i32` `%0` was lifted
  with the condition a whole word, and its `lift-struct` certificate was
  byte for byte the original's (the `lift-sim` and `lift` encoders
  refused to build, by width). Of the swaps of two values of different
  types in a line of a real function both readers take, the lifter
  lifted 223 of 2,180 on x86-64 (177 passed the structural check) and
  227 of 2,695 on RV32IM (181 passed); the checker read 1,334 and 1,179.
  The table, in two passes over the gated lines (a loop's `phi` uses a
  value defined later): (1) the definitions: each parameter at its first
  word (its attributes may name other types: `sret([N x i8])`, `range(iK
  …)`), each label as `label`, each `%v =` at its production's result
  type (`icmp` `i1`; `getelementptr`, `alloca` `ptr`; `insertvalue` `{
  i32, i32 }`; a cast the type after `to`; `select` its second type
  word; an intrinsic call the type before the callee; `binary`, `load`,
  `phi` the first type word); (2) the uses: each local name at the type
  word nearest before it on its line, a `phi`'s block slot (`, %b ]`) a
  `label`; an operand with no type word of its own has, by its
  production, the type of the one before it. Globals (each a `ptr`, which
  no production takes where another type goes) and constants (typed by
  the productions) need no entry. Refusals, each naming the line and the
  name: `a local name used at another type than its definition's: `%x`
  is `i1`, used as `i32``; `a local name defined twice in the function:
  `%x`` (a label and a value of one name too: one namespace); `a local
  name with no definition in the function: `%x` (used as `i32`)`. The
  reading's own rule of one name (`llvm_names`) stays behind it, for the
  names a reading makes (a two-word group's). What the rule guarantees
  to every later part of the checker: each local operand the reader
  reads has the type its definition states. Not covered (no name is used
  at another type): two names of one type swapped (another program, which
  LLVM accepts), and the `ret` type against the result type (the
  reader's signature rule refuses `ret i8` in an `i32` function).
  Evidence: no real function of the 912 x86-64 and 900 RV32IM is refused
  (with and without debug info), and each reading, the lifter's reading
  and each lifted program are byte for byte main's; the opt-in
  `tests/oracle.rs` test `opt_in_rustc_llvm_rejects_every_swap_and_both_readers_refuse_it`
  has `llvm-as` reject each of the 2,180 and 2,695 swaps, and both readers
  refuse each at the gate. Trusted lines (`scripts/lint/size.py`):
  `llvm_gate_names.rs` 0 to 110 (new), `llvm_gate.rs` 336 to 337: 111 trusted lines added.
  Tests: `tests/certs/names.rs` (the near misses of
  `recant-lift/tests/support/names_ir.rs`, the agreements, and the
  ill-typed `crc32_step` with no lift and no certificate).
- **Metadata attachments, node schemas, and transitive `!N` definitions
  (`llvm_gate_meta`, `llvm_gate_meta_di`, `llvm_gate_meta_nodes`,
  `llvm_gate_flow`, `llvm_gate_decl`, `llvm_gate_module`,
  `llvm_lex_line`, #594, trusted).** `llvm_lex_line` refuses empty
  quoted `%""` module-wide (`a `%` with no name`); `llvm_gate_decl`
  refuses trailing `, !...` on `declare` and `attributes` lines, and
  `llvm_gate_meta` cuts `, !...` tails via `llvm_tail::text` (refusing
  tails on `#dbg_*` lines). `llvm_gate_meta` indexes module `!N = ...`
  lines into `llvm_lex_line::Tok` slices and checks ordered
  non-duplicate attachments via `Duty` obligations on `define` (`!dbg`
  -> `distinct !DISubprogram`, `!guid` -> `!{i64 <sint64>}`), module
  globals (`!dbg` -> `!DIGlobalVariableExpression`, `!guid` ->
  `!{i64 <sint64>}`), and body lines (`!dbg` -> `!DILocation`, `!prof`
  -> `branch_weights` tuple with optional `!"expected"` on `select` and
  conditional `br i1`, `!llvm.loop` -> self-referential `distinct !{!N,
  ...}` on `br`, `!alias.scope` and `!noalias` -> scope lists over
  `distinct` scope/domain tuples on memory/call/intrinsic ops, and
  `!noundef` -> `!{}` on `load`, plus single-scope lists on
  `noalias.scope.decl`). `llvm_gate_meta_di` enforces slice-adjacent
  `key:` labels (`touches`) and checks `!DILocalVariable`,
  `!DIBasicType`, and `!DILocation` (`inlinedAt` chain walk); a
  wave-frontier walk over the function and its referenced globals parses
  every transitively reached `!N` via `llvm_gate_meta_nodes`
  (`[distinct ]!{...}` tuples and `LLParser`-level `HeadSpec` schemas
  for the remaining 14 `!DI*` heads; LLVM `Verifier` rules (single-node
  or cross-node) beyond attachment, `#dbg_*`, `inlinedAt`, and `var`
  target checks are out of scope). Trusted lines
  (`scripts/lint/size.py`):
  `llvm_gate_meta.rs` 405 (new), `llvm_gate_meta_di.rs` 263 (new),
  `llvm_gate_meta_nodes.rs` 459 (new), `llvm_gate_module.rs` 234 to 192
  (-42), `llvm_gate_decl.rs` 397 to 403 (+6), `llvm_gate_flow.rs` 170
  to 170 (+0), `llvm_lex_line.rs` 160 to 160 (+0), `lib.rs` 153 to 156
  (+3): 1,094 net trusted lines added. Tests: `tests/certs/grammar.rs`,
  `tests/oracle/aimed.rs`, `tests/oracle/aimed_edits.rs`,
  `tests/oracle/aimed_known.rs`, `tests/oracle/aimed_small.rs`,
  `recant-lift/tests/support/aimed_meta_ir.rs`,
  `recant-lift/tests/support/aimed_meta_body_ir.rs`,
  `recant-lift/tests/support/aimed_meta_di_ir.rs`,
  `recant-lift/tests/support/aimed_meta_nodes_ir.rs`.
- **Intrinsic and personality `declare`s and `attributes #N` groups
  (`llvm_gate_decl`, `llvm_gate_module`, `llvm_gate_text`, `llvm_lex`,
  #583, trusted).** `llvm_lex` reads `...` and glues `:` after
  `memory(...)` location words; `llvm_gate_decl` indexes module lines
  once by canonical key (`#591`) and checks exact rustc `declare`
  shapes for every `@llvm.*` intrinsic a gated function calls,
  x86-64 `@rust_eh_personality` when `define` names it, and panic
  callees, plus every `attributes #N` group named by those `declare`s,
  `define`, or panic call sites: non-empty ordered group body
  (refusing `memory(none, ...)`), effective `argmem`
  `write`/`readwrite` when `define` has a `writable` parameter, and
  only the target's narrow panic attribute set on panic callees and
  panic call sites (refusing `willreturn`, `speculatable`, and
  `memory(...)`), closing `B4` and `B5` and leaving `0` deferred Class
  B causes in `tests/oracle/aimed_known.rs`. Trusted lines
  (`scripts/lint/size.py`): `llvm_gate_decl.rs` 397 (new),
  `llvm_gate_module.rs` 328 to 234 (-94), `llvm_gate_text.rs` 285 to
  290 (+5), `llvm_lex.rs` 134 to 135 (+1), `lib.rs` 151 to 152 (+1):
  310 net trusted lines added. Tests: `tests/certs/grammar.rs`,
  `tests/oracle/aimed.rs`, `tests/oracle/aimed_known.rs`,
  `tests/oracle/aimed_small.rs`,
  `recant-lift/tests/support/aimed_decl_ir.rs`.
- **Canonical top-level entity names for `TWICE` (`llvm_gate_text`,
  `llvm_lex_line`, #591, trusted).** `llvm_lex_line` refuses empty quoted `@""`
  names and `\00` NUL escapes inside quoted `@`/`%` names; `entity`
  reads the lexed `@`/`!` token slice directly from `llvm_lex_line::Tok`
  (closing no-space `=`, pre-`(` space, and string-attribute `" @..."` bypasses
  and refusing `!"..." = ...`), and `symbol_key` decodes quoted `@"..."` (`\\`
  and `\HH` hex escapes) while keeping numbered `@N` distinct from named `@"N"`.
  Trusted lines (`scripts/lint/size.py`): `llvm_gate_text.rs` 252 to 285 (+33),
  `llvm_lex_line.rs` 141 to 160 (+19): 52 trusted lines added. Tests:
  `tests/certs/grammar.rs`, `recant-lift/tests/support/text_ir.rs`,
  `recant-lift/tests/llvm_as.rs`.
- **Debug-record metadata kinds (`llvm_gate_module`, #582, trusted).** Each
  `#dbg_*` record's variable metadata token (`arg 1`) must resolve to a module
  `!DILocalVariable(...)` node (optional `distinct`) and its location metadata
  token (`arg 3`) to a `!DILocation(...)` node (optional `distinct`), each with
  a non-empty balanced `(...)` body (its inner fields are checked by
  #594) and no trailing tokens after `)` once
  comments outside quotes are cut (`the debug record metadata `!N` is not a
  `!DILocalVariable`` / ``!DILocation``), closing `B3` (`debug:variable<->location`)
  in `tests/oracle/aimed_known.rs`. Trusted lines (`scripts/lint/size.py`):
  `llvm_gate_module.rs` 229 to 266 (+37): 37 trusted lines added. Tests:
  `tests/certs/grammar.rs`, `tests/oracle/aimed_known.rs`,
  `recant-lift/tests/support/aimed_ir.rs`.
- **Panic-argument global shapes and alignments (`llvm_gate_module`,
  `llvm_gate`, #584, trusted).** Each panic-argument global `@g` must resolve
  to a module definition matching either `global` (`[N x i8] c"...", align P`)
  or `panic_location` (`@g = private unnamed_addr constant <{ ptr, [N x i8] }>
  <{ ptr @f, [N x i8] c"..." }>, align P`, with both array lengths equal to
  `string_bytes`, `P` a power of two, `<{` / `}>` tight in `llvm_printed`, and
  `@f` defined in the module as `global`, while tables keep requiring `global`
  alone), closing `B6` (`m:global:panic-argument`) in
  `tests/oracle/aimed_known.rs`. Trusted lines (`scripts/lint/size.py`):
  `llvm_gate.rs` 339 to 340 (+1), `llvm_gate_module.rs` 266 to 328 (+62): 63
  trusted lines added. Tests: `tests/certs/grammar.rs`,
  `tests/oracle/aimed_known.rs`, `tests/oracle/aimed_small.rs`,
  `recant-lift/tests/support/aimed_ir.rs`.
- **Block terminators, `#dbg_*` placement, and implicit entry parity
  (`llvm_gate_phi`, `llvm_ir`, #581, trusted).** Each function holds at least
  one basic block (`a function has no blocks`), every block closes with a
  terminator (`a block ends without a terminator`), and every `#dbg_*` record
  precedes an instruction in its block (`a debug record has no instruction
  after it`); an unlabelled entry block opens with LLVM's numeric slot
  (`max(param_slot + 1)` over unnamed numeric parameters, `0` when none), while
  non-entry instructions after a terminator remain refused (`an instruction
  after a terminator`), closing the `certs/grammar.rs` implicit-entry
  carve-out. Trusted lines (`scripts/lint/size.py`): `llvm_gate_phi.rs` 135 to
  162 (+27), `llvm_ir.rs` 477 to 489 (+12): 39 trusted lines added. Tests:
  `tests/certs/names.rs`, `tests/certs/grammar.rs`, `tests/oracle/phi_order.rs`.
- **Phi entries and numbered value order (`llvm_gate_phi`, `llvm_gate_names`,
  #578, trusted).** Each `phi` sits at the top of its block and has one entry
  for each incoming branch edge of its block, none in the entry block, no
  branch targeting the entry block, and two entries for one predecessor hold the
  same value (`a block's phi entries are not its edges`, `a block's phi has two
  entries for one block and other values`, `a block's phi appears after another
  instruction`, `a block's entry is targeted by a branch`); unnamed numeric
  parameters, labels, implicit blocks (consuming a slot without adding a
  targetable label; debug records skipped) and local definitions stay in LLVM's
  monotonic slot order (`a local name numbered out of order`). Evidence: across
  1,208 x86-64 and 1,176 RV32IM real definitions at `debuginfo=0` and
  `debuginfo=2` (4,768 rows total), 0 rows change and every accepted reading and
  lifted program is hash-identical; `tests/oracle.rs`
  (`opt_in_rustc_llvm_rejects_phi_and_order_near_misses_and_both_readers_refuse_each`)
  verifies `llvm-as` rejects every near miss and accepts every agreement with
  both readers matching. Trusted lines (`scripts/lint/size.py`): `llvm_gate_phi.rs`
  135 (new), `llvm_gate_names.rs` 110 to 138 (+28), `llvm_gate.rs` 337 to 338
  (+1). Tests: `tests/certs/names.rs` (`phi_order_ir.rs`).
- **Names by LLVM's rule for quotes (`llvm_tail::names`, #503's third
  re-check).** A `"` opens a name only right after `%` or `@`; the name
  closes at the next `"`. In a function `llvm_alloca` rewrites, any other
  `"` on its `define` line or its lines (a string attribute, `c"..."`, a
  quoted label) refuses the rewrite: `a quoted string that is not a
  name`. Before, the name scans began a false quoted name at a `%` inside
  a string attribute (`"x"="%"`), so they missed the parameter after it
  and its escape, and a wrong lift proved (a01, a05). The clash set is
  every `%` name of the function and its labels (`function_names`), read
  this way; the rule of one name (`twice`) reads any function and skips
  such a string rather than refusing it. A `,` inside a string
  attribute split a parameter list wrongly in the splitters (a07); since
  #509 the gate refuses any string on a function line, in every function.
- **The real program.** The workload suite's `chacha20::initial_state` (3
  copies: the workloads crate compiled alone as the crate `workloads`, the
  kernels fixture, the arrays fixture). The reading has no instruction: 16
  parameters (the counter, `key`'s 8 words, `nonce`'s 3, the constant
  `expand 32-byte k`'s 4), 16 result words, `msize` 15. Certified in every
  copy (`tests/certs/locals.rs`, Z3, rlimits from an empty cache): the
  structural check (3), `lift-sim` (103), the whole-run `lift` (138),
  `lift-mem` (502), `lower-sim` of the wrapped program's `load_words`,
  `store_words` and `main` (2,975, 121, 721), and `backend-sim` and
  `backend-back-sim` of its compiled code at `msize` 15 (2,920, 5,243).
  Near misses: the lifted program with two result words swapped is refuted
  by `lift` and `lift-sim`, and a load of the key's first word moved to
  the nonce's data word by `lift-mem`; rustc's IR with one line changed
  (58 cases and 120 generated line mutants, `recant-lift/tests/support/locals_ir.rs`) is refused by name
  by this reading in every copy (Tier 1), the twin of the lifter's test.
  The last copy into a word wins (#503's review): with a second local
  array `%t` filled from the state and then from the key's words 0 to 3,
  the reading's result words 0 to 3 name the key's words, and its 9
  certificates prove (the most rlimit 14,002).
- **The audit run's forms of the 64-bit kernels** (#503's second item;
  the solver suite skips `audit_`), run once from an empty cache, one
  solver run at a time: `q16::wrap_angle` and
  `quant::rounding_divide_by_pot` prove every form (`backend-sim` and
  `backend-back-sim` of every word, the whole-function `backend`,
  `backend-back` and `lift`, the structural `lift`, `lift-sim`; the most
  29,548,573 but `lift-sim`'s abstract attempts, which spend the attempt
  limit before the exact form proves). The product's program
  (`refused_wide`, `quant::saturating_rounding_doubling_high_mul`) proves
  its three lift forms (the whole-function `lift` at 143,711,709 in its
  abstract form, under the long limit) but leaves its four backend forms
  undecided at the attempt limit, and by parts too (2 of 18, 7 of 469, 2
  of 69 and 5 of 66 parts undecided): `backend_audit`'s backend test,
  which asserts them proved, would fail on these two kernels.
- **Left** (on #51): the product's backend forms in the audit (cases on
  branch guards, #500); `alloca` arrays that a `load`, a `store` or a call
  reaches, or that two blocks touch (a region of the data memory, cleared
  back to 0; and the forwarding of a store to a load, when a real program
  needs it); the
  panic-path arrays (rustc's `panic_fmt` and `unwrap_failed` arguments: an
  `alloca` that only a panic block reads) lift no real function alone
  (#503's scan); and #503's other items.

## A second target: RV32IM (#511)

Slice of #51. The checker reads rustc's output for
`riscv32im-unknown-none-elf` (the CMOS baseline's target) as a second
allowed target, beside x86-64, by its own rules, written apart from the
lifter's (`llvm_target`, `recant_lift::target`).

- **One target per module** (`llvm_gate_text`): the one `target
  datalayout` line is one target's string (x86-64's, or RV32IM's
  `e-m:e-p:32:32-i64:64-n32-S128`); a `target triple` line, when there is
  one (at most one), is that target's (`x86_64-unknown-linux-gnu`,
  `riscv32`). Both layouts are little-endian (unit test in
  `llvm_target`): the table words are read the same way on both.
- **The widths that follow from the pointer**, from the target
  (`Target::usize_type`, `Target::memcpy`, `Target::sized`): the gate's
  `getelementptr` and `memcpy` productions and a panic's arguments
  (`llvm_gate_mem`, `llvm_gate_flow`), a `declare`'s `usize` parameter
  (`llvm_gate_module`), #503's shapes (`llvm_gate_touched`) and copies
  (`llvm_alloca`), the memory reading's constant and run-time indexes
  (`llvm_mem`), a slice's length and its range (`llvm_slice`), the return
  slot's offsets (`llvm_ret`). In the certificates' encoding one place
  compared a slice's length as a 64-bit word (`llvm_walk`, the slice load
  bound: `bvuge` of the 64-bit index and the length's bits); it now widens
  the length from its parameter's width (an x86-64 query is byte for byte
  the same: the width there is 64).
- **RV32IM's production alternatives**, each taken only in an RV32IM
  module: `define dso_local`, `zeroext`/`signext` on an `i8` or `i16`
  parameter, an `i32` index, `llvm.memcpy.p0.p0.i32`, a panic's `i32`
  argument and `inttoptr (i32 N to ptr)`, `declare dso_local void`, a
  table `dso_local local_unnamed_addr`, its attribute group's words and
  strings, and #503's `define dso_local void` with no personality. The
  construct names (`llvm_gate_construct`) skip RV32IM's own words, the
  same as the lifter's.
- **A run-time index on RV32IM** (`llvm_mem`): the index of `getelementptr
  ..., i32 %x` is the word `%x` (width 32); a `zext` to `i32` is an
  ordinary instruction. On x86-64 a `zext` to `i64` that a `getelementptr`
  reads is read as the index, as before. The bound is the certificates'
  (`lift_load`), as on the host.
- **Refused by name on a 32-bit target** until #536: #477's
  pointer-iterator form (`llvm_slice_ptr`). #536 reads its offsets at the
  target's width (the section below).

## The pointer-iterator form and `sub i64` on RV32IM (#536)

Slice of #51 (items of #525). The checker's twin of the lifter's slice,
written apart from it.

- **#477's form at the target's width** (`llvm_slice_ptr`). The offsets
  are words of `Target::bits` bits: 64 on x86-64, 32 on RV32IM. The
  pointer `phi`, the `getelementptr` sum (`add`), the pointer `icmp`'s
  `w` and the load's `from` take that width; a step's index has
  `Target::usize_type`, read by `Target::sized`; a `zext` to that type is a
  run-time index of `llvm_mem`. A slice holds fewer than `2^(bits-1)`
  bytes (`llvm_slice`), so an offset does not wrap. x86-64's reading is
  byte for byte as before.
- **Both readers take the same functions**: of the RV32IM fixture 117 of
  162 (was 115: `suite::adler32::update` and `::checksum`). In the scan of
  the 6 real crates the functions the checker reads and the lifter
  refuses are the baseline's (8 on the host, 12 on RV32IM, each refused
  by a later pass of the lifter or by its run-time index bound); none is
  new, and the lifter takes none that the checker refuses.
- **Near misses**: the lifter's 3 (`tests/support/target32_ir.rs`), each
  refused by the checker by name. **Mutants**, each killed by a Tier 1
  test: the `phi` width and the load's `from` 64 on every target
  (`target32::the_rv32im_pointer_form_reads_32_bit_offsets`, which reads
  the widths and builds the structural check against the lift); the
  `zext` rule read as `to i64`, and the index type `i64`
  (`target32::near_misses_of_the_32_bit_pointer_form_are_refused_by_the_checker`).
- **Certificates** (`target32::the_rv32im_pointer_form_is_certified`,
  with Z3): of both copies of `update` and `checksum`, `lift-mem` (the
  most: rlimit 6,535) and every `lift-struct` lemma (the most: 17,154) at
  capacities 1, 8 and 9 prove. The whole-run `lift` is not built (a loop
  no cut point breaks), as on the host. `lift-sim` at capacity 1 is built
  and not run. 39 of its 40 claims prove (the most: 40,892). Claim 13, the
  result word after the loop exits, is `sat, unknown` at the attempt limit
  (100,015,172 for `update`, 100,015,178 for `checksum`) and at the long
  limit (2,000,015,172, 1,021 s, `update`): its terms reach two `urem i32
  ..., 65521` of the loop-top words `a` and `b`, free 32-bit words there.
  Offset bounds do not decide it: with `h0_v2, h0_v8 <= 1` added by hand
  it is still `unknown` (100,015,196); with `a, b < 65521` (no fact the
  checker may assume) it is `unsat` (859,914). The host's matching claim
  cannot occur at capacity 1: its loop body, unrolled by 2, has two loads
  that cannot both be in bounds (the claim's case is `unsat`, 8,134).
- **`sub i64` in the two-word form** (`llvm_two64`,
  `llvm_two64_groups`): RV32IM's `srem i64` is `sdiv`, `mul` and `sub`.
  The `sub` group: the low words' difference, the borrow (`icmp ult a.lo,
  b.lo`, `zext`), the high words' difference less the borrow. Its lemma
  is `lift_two64`'s own (the 64-bit `sub` read by `llvm_bv`). The kernels'
  RV32IM `wrap_angle` reads as 8 groups (`sext`, `add`, `sdiv`, `mul`,
  `sub`, `ashr`, `add`, `trunc`); both readers take it (118 of the
  fixture's 162 now).
- **Near misses**: the lifter's 3 (`target32_ir::near_misses_sub32`),
  each refused by `llvm_two64::read` by name; #496's `sub` near miss is
  now `xor i64`. **Mutants**, each killed by a Tier 1 test
  (`target32::the_rv32im_two_word_sub_reads_and_its_near_misses_are_refused`,
  which builds the group lemmas, `lift`, `lift-sim` and the structural
  check against the lifter's lift): the borrow as `ugt` (the structural
  check refuses the lift), and no `sub` group.
- **Certificates** (`target32::the_rv32im_wrap_angle_is_certified`, with
  Z3), of the kernels' and the workloads' RV32IM `wrap_angle`: the `sub`
  group (rlimit 244,639), `mul` with its 4 plan lemmas (24,981,737, the
  most), the division with its 5 (the host's numbers: 21,961,277 and
  the plan's), `add` (100,593 and 21,167), `ashr`, `sext`, `trunc`;
  `lift-sim` claim by claim (6,581,701); every `lift-struct` lemma; the
  whole-run `lift` (938,094). The fixture's test proves `lift-struct`,
  `lift-sim` (100,085,341) and `lift` for the kernels' copy.
- **Left** (#525): the RV32IM `lift-sim` of `adler32` at capacity 1
  (claim 13: the `urem` equation on free loop-top words); the run-time index of a loop counter
  (`huffman::count_lengths` ×2, `deflate::length_index`); the default
  target; the other items of #525.

## The bound lemma of a `phi` of constants on RV32IM (#539)

Slice of #51 (items of #525). On RV32IM the index of a `getelementptr`
is the `i32` word itself (`llvm_mem`, #511). In the workloads'
`deflate::length_index` that word is `%.lcssa = phi i32` of the 29
constants 0 to 28, into the 29 `i16` words of `LENGTH_BASE`. The
checker read the function on main, and its certificates had this duty:
the structural check's bound lemma (`lift_load`) read a `phi` index as
free bits. With the lifter's rule switched on and the checker as on
main, that lemma is refuted at `b = 29` (rlimit 451); `lift-sim`,
`lift-mem` and the whole-run `lift` prove (they read the paths).

- **The reading** (`lift_load_phi`). A `phi` index whose every incoming
  value is a constant (`Arg::Int`) is read as free bits `b` with the
  premise that `b` is one of those constants (a disjunction, named
  `phi_of_constants`); a constant is never poison. The lemma then claims
  `b` below the array's length, which holds exactly when every constant
  is below it. A `phi` with any other incoming value keeps the free-bits
  reading. It is the lifter's statement (recant-lift `index_phi`: the
  largest constant, below the words left), with no code shared.
- **Which certificates change**: of the scan's lifts (146 on the host,
  149 on RV32IM) only RV32IM's `length_index` has a bound lemma with
  this reading; every other lemma's query is as before. Host
  `crc32::checksum_table`'s `phi` index is a slice load, which the
  whole-CFG slice lemma bounds.
- **Near misses** (`target32_ir::near_misses_phi32`, the lifter's): one
  incoming constant changed to 29 or to `-1`. The checker reads each (a
  reading bounds no index); the bound lemma of the reading is refuted
  (`b = 29`, rlimit 1,805; `b = 4294967295`, 2,711), and the structural
  check refuses the real lift against it (the `phi`'s copy from that
  edge is not the lift's).
- **Mutants**, each killed by a Tier 1 test
  (`target32_phi::the_rv32im_length_index_bound_lemma_reads_a_phi_of_constants`,
  no solver): no premise; the premise a conjunction (which no `b` meets,
  so every claim would hold); the constants not taken (the free-bits
  reading).
- **Certificates** (`target32_phi::the_rv32im_length_index_is_certified`,
  with Z3, from a cold cache): every `lift-struct` lemma (the load's
  bound: rlimit 1,778; the most, `sub`: 1,958), `lift-sim` (374,827),
  `lift-mem` (42) and the whole-run `lift` (139,381) prove.
- **Both readers take the same functions**: in the scan, 0 functions
  that the lifter takes and the checker refuses, on both targets; the
  checker-only rows are the baseline's. In the crate of `deflate`,
  `huffman`, `inflate` and `lz77` compiled for RV32IM the test checks
  the same.
- **Left** (#525): `huffman::count_lengths` ×2 on RV32IM. Its index is a
  loop counter (`phi i32 [ 0, %start ], [ %spec.select7, %bb7 ]`, the
  back edge taken while `icmp samesign ult i32 %spec.select7, 16`); past
  that index the lifter refuses its run-time store in a loop, for which
  no certificate exists yet (#51). The default target; the other items
  of #525.

## The bound lemma of an RV32IM `zext` of a mask (#540)

Slice of #51 (an item of #525). On RV32IM the index of a
`getelementptr` is the `i32` word itself (`llvm_mem`, #511). In the
workloads' `huffman::count_lengths` the index of `counts` is
`%_0.i4 = zext nneg i8 %_10 to i32`, with `%_10 = and i8 %_11, 15`. The
lifter bounds it at 15: its `memory` keeps the mask's bound through the
`zext`. The structural check's bound lemma (`lift_load`) read only the
`zext`, on a free `i8`, so it claimed the index below 16 on values up to
255: Z3 refutes it at `lb0 = 16`. On x86-64 the `zext` to `i64` is part
of the access and the definition is the `and`, so the host's lemma
proves; this was a gap of RV32IM only.

- **The reading** (`lift_load::defined_index`). A `zext` index whose
  operand is an `and` or an `lshr` by a constant is read with that
  instruction under it: the mask on free operands, then the `zext` on
  its value, each by LLVM's semantics (`llvm_bv::inst`). These are the
  two forms the lifter bounds (recant-lift `table::const_mask_bound`).
  Any other definition reads as before.
- **Which certificates change**: none of the scan's lifts. The RV32IM
  lifts with a `zext` index (`crc32::update_block`,
  `crc32::checksum_table`, `aes128::sub_bytes_table`) have a `zext` of
  an `xor` or of a load: their bound lemma queries are byte for byte the
  same before and after, and prove (each below 256).
- **Near miss**: the mask 15 changed to 16. The lemma reads `b0 & 16`,
  and Z3 refutes it (`lb2 = 16`, rlimit 281). As rustc wrote it the
  lemma proves (rlimit 140).
- **Mutants**, each killed by the Tier 1 test
  `target32_zext::the_rv32im_zext_of_a_mask_is_read_with_its_mask` (no
  solver): the `and` not taken (only `lshr`); the rule on `sext` in
  place of `zext`.
- **Removed in #545.** After #545 an RV32IM `zext` whose every use is an
  access index is part of the access, so `count_lengths`' index is the
  `and` itself and no lifted line reads a `zext` of a mask: the special
  reading is gone (the section of #545 below).

## The checker's trip fold on RV32IM (#540)

Slice of #51 (an item of #525). RV32IM keeps the 16-trip loop of
`huffman::count_lengths` that x86-64 unrolls. The lifter folds it before
its memory reading (recant-lift `trip_fold`); the checker folds it by its
own code before its own (`llvm_trip_fold` and `llvm_trip_fold_eval`,
397 code lines, trusted).

- **Why on the text.** The checker's unrolling (`llvm_unroll`) works on
  the read function, after `llvm_mem` has made the loads of `%lengths`
  run-time loads; the host's statement reads them as 16 input words, so
  the fold must come first, as `llvm_alloca`'s rewrite does.
- **The shape** (anything else is read as before): on a 32-bit target
  (RV32IM) only, as the lifter's; exactly three blocks,
  the entry holding only `br label %L`, a self-loop `L` that holds a
  `store`, the exit holding only a `ret`; the control (the closure of the
  exit condition and `L`'s phis) reads only constants. The control is
  read by the checker's own line reader (`llvm_line`) and evaluated on
  constants: `add`, `sub` (`nuw`, `nsw`), `icmp` (all predicates,
  `samesign`), `zext` (`nneg`), each result cut to its width; a flag the
  constants violate, any other instruction, more than 64 iterations, a
  phi with other edges than one from the entry and one from `L`, a loop
  value returned, a quoted name, a copy's name taken: refused by name.
- **The claim** (the module documentation): for every run of the function
  as rustc wrote it, the folded function has the same run — the same
  loads and stores in the same order and the same result. The control
  reads no input, so every run takes the same `n` iterations, and in
  iteration `j` each control value is the constant the fold computed.
  The exit is taken after exactly `n` iterations on every run, so no
  block past the last iteration is made (no `Beyond`, nothing to prove
  unreachable). The branches dropped are unconditional, each into a block
  whose one predecessor it is.
- **One block.** The fold writes one block (the host's shape). With more
  blocks — `opt`'s fully unrolled text has two — `lift-struct` and
  `lift-mem` prove but `lift` and `lift-sim` stay undecided: the stepped
  store proof (`lift_store_plan`, #482) takes one block only (tested).
- **Agreement with the lifter**: the Tier 1 test
  `target32_fold::both_readers_fold_count_lengths_alike` checks the two
  folds give the same text on both copies, the exit at 15, each near miss
  and every function of the committed RV32IM fixtures. Over the scan's
  functions on both targets, both folds change exactly the 2 RV32IM
  copies and refuse none.
- **Near misses** (the lifter's `near_misses_fold32`): the checker refuses
  the exit at 17 (`an i8 access at byte 16 of %lengths`), at 65 (`a
  constant trip count above 64`), `samesign` on `-16`, and a store into
  `%lengths` at the counter's index (`an i16 access to %lengths of
  another width`); it reads the step that reads a load as before.
- **Mutants**, each killed by `target32_fold` (no solver): the fold stops
  one iteration early; one late; the counter's constant off by one; the
  fold on a loop with no store.
- **Certificates** (`target32_fold::the_rv32im_count_lengths_is_certified`,
  with Z3, from an empty cache), for both copies: `lift-struct` (3) with
  its 4 lemmas (store bound 140, read-modify-write 195,628, `and` 914,
  `zext` 914), `lift-sim` (6,145,558), `lift-mem` (19,932) and the
  whole-run `lift` (95,023) prove, the kinds the host's lift has.
- **Which certificates change**: none of an existing lift. Over the scan,
  every host row and every lifted program of the 149 RV32IM and 146 host
  lifts of main are byte-identical; only the 2 `count_lengths` rows
  change (149 → 151 lifts on RV32IM).

## The lifter's default target, RV32IM, and the certificates (#543)

Slice of #51 (the first item of #525). `recant_lift::llvm::RUSTC_TARGET`
is now RV32IM, the CMOS baseline's target: `energy.lock`, the CLI and the
core model read RV32IM's lifts (recant-lift's README, "The default
target"). The certificates do not move:

- Every suite of this crate (`tests/certs`, `tests/backend_audit`,
  `tests/oracle.rs`) compiles its IR for x86-64 by name
  (`recant_lift::llvm::HOST_TARGET`, through recant-lift's
  `tests/support/ir.rs`, which has no default compile any more); the
  RV32IM suites (`tests/certs/target32*.rs`) compile for RV32IM by name
  or read the committed `ir32` fixtures. No file of this crate reads
  `RUSTC_TARGET`. So every query, and every key of the shared cache, is
  main's; the PR of #543 states how that was checked.
- The 3 claims that are undecided on RV32IM's changed programs stay in
  `UNDECIDED32` with their solver answers: `kernels::ops_signed` `lift`
  (rlimit 100,000,000, `sat, unknown`), `gaps::ops_divide` `lift-sim`
  (100,075,446) and `lift` (100,042,152, `sat, unknown`). The host's
  suites prove the host's programs of both. (#548 proves `ops_divide`'s
  two: its division chains run as their effect, the section below.)
- **Left** (#525): the certificate suites on RV32IM's programs, as twins
  or moved.

## The `zext` that is part of an access on RV32IM (#545)

Slice of #51 (an item of #525, found in #543). On x86-64 the memory
reading reads `%i = zext iK %b to i64` that a `getelementptr` takes as
its index as part of the access: the index is `%b` of `K` bits, and the
`zext` is no instruction of the reading. On RV32IM the same access is
`%i = zext iK %b to i32`, then `getelementptr ..., i32 %i`, and the
`zext` was an instruction (#511), matched by `lift-rule zext`.

- **The rule** (`llvm_index_zext`, trusted, called by `llvm_mem`). On a
  32-bit target a `zext ... to i32` is read as part of the access when
  every use of it is an access index: each line of the function that
  names the value, but its definition, is a `getelementptr` whose
  operands name it only as an index operand of the index type (`i32
  %i`), never in the type or the base, and at least one line does. Any
  other use (a `phi`, a call such as a panic's argument, a store, an
  `icmp`, arithmetic) keeps it an instruction. A name in quotes is never
  read so; a `sext` is read as before. Why it is sound: each access the
  `zext` feeds reads `base + zext(%b)`, LLVM's own address, and no other
  line reads `%i`. The lifter reads the same rule apart (recant-lift
  `index_zext`), with no code shared.
- **The bound lemma** (`lift_load`): the index is `%b`, read on its own
  definition, as on x86-64. The special reading of a `zext` of a mask
  (#540, `defined_index`) is removed: `count_lengths`' index is now the
  `and` itself, and the lemma reads `b0 & 15`, below the 16 words of
  `counts`. A `zext` with another use is the definition, read on a free
  operand: below `2^K`, as the lifter bounds it.
- **Trusted lines** (by `scripts/lint/size.py`): `llvm_index_zext.rs` +46
  (new), `llvm_mem.rs` +2 (500 → 502), `lift_load.rs` −22 (221 → 199):
  +26 in all.
- **Which certificates change**: those of the 10 changed RV32IM lifts
  (`crc32::update_block` and `crc32::checksum_table` in workloads,
  kernels and arrays; `aes128::sub_bytes_table` and
  `huffman::count_lengths` in workloads and arrays): 34 queries
  (`lift-struct`, `lift-sim`, `lift-mem`, `lift`). Each `lift-struct`
  has one lemma fewer (`lift-rule zext`). No x86-64 query changes, and
  the queries of the other 141 RV32IM lifts are byte-identical. The
  RV32IM queries of `update_block`, `sub_bytes_table` and
  `count_lengths` are now byte-equal to their x86-64 queries.
- **Proofs** (Z3, the shared cache; rlimit 0 is a kept answer): every
  certificate of the 10 that is built proves, with all 173 of its
  lemmas. `lift-struct` is a kept answer for all 10.
  `update_block`: `lift-sim` 61,158, `lift-mem` 5,638, `lift` 12,044.
  `checksum_table`: lemmas `lift-bound` 25,427 and `slice load bound`
  25,395, `lift-mem` 5,908 (its `lift` is not built, a loop with no cut
  point, as on main). `sub_bytes_table`: `lift-sim` 518,407, `lift-mem`
  11,254, `lift` 544,517. `count_lengths`: `lift-sim` 511,523 (in the
  suite's form with its store cases, 6,145,538), `lift-mem` 19,932,
  `lift` 94,799; the arrays copy is a kept answer in the suite.
- **Near misses** (`tests/certs/target32_zext.rs`, the lifter's
  `target32_ir`): `count_lengths`' index with a second use stays a
  `zext`, read on a free byte, and its bound lemma is refuted
  (`lb0 = 16`, rlimit 429); the mask 16 is refuted (`lb0 = 16`, rlimit
  265); as rustc wrote it the lemma proves (rlimit 124). `update_block`
  with a second use of its first `zext` (an `icmp`; a panic's argument)
  keeps that `zext`, and the structural certificate builds against the
  lifter's lift; a `sext` index is read as before, and its bound lemma
  is refuted (`lb0 = 4294967168`, rlimit 460); the host's `zext` to
  `i32` is refused as before.
- **Mutants**, each killed by a Tier 1 test (no solver): the uses check
  dropped; the 32-bit check dropped (the host's `zext` to `i32` is then
  read); the index width one too high.

## A division chain run as its effect (#548)

Slice of #51 (an item of #525). On RV32IM, `lift-sim` of `adler32` at
capacity 1 (claim 13, `sat, unknown` at rlimit 100,015,172 and at the
long limit), `lift-sim` and `lift` of `gaps::ops_divide` were undecided,
and on x86-64 `lift-sim` of `adler32` at capacity 2 and 3 (where its
claim's case can occur) too: each result word passes a restoring
division chain (`lift_div`) at 32 bits, and Z3 links no such chain to
`bvudiv`/`bvurem`. The structural check proves each chain by its
lemmas; the run encoders now use what those lemmas prove.

- **The rule** (`rmir_div`, trusted, its module documentation). The
  structural check keeps each division chain it matched with its
  instance's lemmas, both from one `Matched` value
  (`lift_rules::matched` builds the chain with `lift_div::chain`;
  `lift_rules::lemmas` / `lift_div::lemmas` build the lemmas).
  `Chains::of` lowers each chain with the lifter's lowering
  (`recant_mir::lower`) and reads it by store variable. The run encoder
  (`rmir`'s `Body`: every `lift-sim` segment, both halves of the
  whole-run `lift`) takes a run of a block's instructions as a chain
  only when it is equal to one lowered chain, instruction for
  instruction. There, the last carry's word is
  `ite(g, zext(udiv_w(a, b)), chainQ)` and the last take's
  `ite(g, zext(urem_w(a, b)), chainR)`, with
  `g = (b != 0) and (a, b < 2^w) and (R0 = Q0 = 0)`, at every occurrence
  (the uncompute half's too). Outside `g` the chain's terms stay: the
  encoding is exact. The mirror claims of `lift-sim` (`sim_invert`,
  R-MIR against R-MIR) keep the code; they proved before.
- **The trusted argument.** Under `g`: (1) the instance's step and floor
  lemmas (Z3); (2) the induction over the steps that `lift_div` makes
  for `lift-struct` (trusted reasoning); (3) for `b != 0` the Euclid
  quotient and remainder are SMT-LIB's `bvudiv` and `bvurem` (unsigned
  division is unique; trusted reasoning, pinned by
  `the_euclid_reading_is_smtlib_division_at_8_bits`). A certificate
  whose encoding defined a word as an effect carries that chain's
  lemmas (`Certificate::lemmas`): it is proved only when each is proved
  in the same run. `cert_split::prove_in` now decides the lemmas first
  (it refused a certificate with lemmas), and tries the abstract form
  first for a query with an effect.
- **The abstract form** (`smtlib::abstract_products`). Only in a query
  that holds an effect (its mark comment, `rmir_div::MARK`), each
  `bvudiv`/`bvurem` whose operands are not both literals is an
  uninterpreted function of its width. Every exact model is an abstract
  one, so an abstract `unsat` proves, as for the products. `adler32`
  needs it: its loaded byte is a memory word in R-MIR and `zext(extract)`
  in LLVM, and only congruence links the two `urem`s.
- **Trusted lines** (`scripts/lint/size.py`): `rmir_div.rs` +343 (new),
  `smtlib.rs` +117, `cert_lift.rs` +20, `lift_struct_match.rs` +14,
  `sim_lift.rs` +12, `cert_split.rs` +12, `rmir_word.rs` +5,
  `lift_struct.rs` +3, `rmir.rs`, `rmir_segment.rs`, `lift_struct_path.rs`,
  `lib.rs` +1 each: +530.
- **Which certificates change**: 60 of 1,169 (the 6 scanned crates, both
  targets, slices at 8 and `adler32` at 1, 2, 3, 8 and 9): `lift-sim` and
  `lift` of `gaps::ops_divide`, `ops_divide8`, `panic_divide` (both
  targets), RV32IM `qconv::Conv2dParams::output_size`, `lift-sim` of
  `suite::arith::gcd_euclid`, `isqrt_newton`, `modexp16` and of the 4
  `adler32` copies. No `lift-struct` or `lift-mem` query changes, and no
  certificate of a function without a chain. 56 prove; `gcd_euclid` and
  `isqrt_newton` `lift-sim` (both targets) stay undecided at claim 0, the
  LLVM-only bound (`not beyond`), as on main (the PR's table).
- **New proved claims**: RV32IM `ops_divide` `lift-sim` (rlimit 1,355,213)
  and `lift` (3,585,869); RV32IM `adler32::update` and `::checksum`
  `lift-sim` at capacity 1 (`SIM32` is gone); the host's `adler32`
  `lift-sim` at capacity 2 and 3 (new cases of
  `pointer_iterator_slices_and_adler32_are_certified`).
- **`isqrt` and `icbrt`**: no division chain; their queries do not
  change, and they stay in `UNDECIDED32`.
- **Tests** (`tests/certs/lift_div_effect.rs`): Tier 1, main's hashes of
  6 lifts with no chain on both targets; the effect once per chain
  occurrence (`ops_divide` both targets, `gcd_euclid`, `adler32`); the
  5 `lift_div` near misses on the real `panic_divide` not matched (the
  queries equal those with the matcher off); the guard's premises; the
  uninterpreted division only with an effect. With Z3: a false step
  lemma leaves the whole-run `lift` of `ops_divide` `Unknown("lemma …")`.
- **Left**: `kernels::ops_signed` `lift` on RV32IM (no division: its
  0/1 selects and its shift are products, uninterpreted in the abstract
  form; with instances of two `bvmul` lemmas, `t <= 1 -> t*x =
  ite(t = 1, x, 0)` (rlimit 59,539 alone) and `a * rotl(1, n & 31) =
  a << (n & 31)` (1,614,626), part 3 proves at 33,831,476; #525); closed in #596, the section at the end).


## The loop-top relation's two gaps in `lift-sim` (#551)

**The finding.** The audit's cross-check
(`backend_audit::lift_sim_certificates_agree_with_the_structural_check`)
failed on main: `suite::arith::gcd` and `gaps::shift_in_loop` were proved
by `lift-struct` and refuted by `lift-sim`. Both were so since they first
lifted (#202, #204); the audit tier did not run. The lift is true: on
5,048,736 inputs no run reaches either refuted state (a mirror of `gcd`'s
LLVM blocks; the R-MIR interpreter agrees on 100,976 of them). The
relation at a loop's top was too weak in two places:

- **A phi even at the top.** `gcd`'s first loop (`bb6`) shifts `u` and
  `v` right while both are even; the lifter lifts each shift as the
  rotation `x rotr= 1`, which is the shift only on an even word.
  `lift-struct` accepts it where `llvm_summary::even_at_top` reads every
  edge's branch. `lift-sim`'s relation did not say it: Z3's model of the
  refuted claims (2 of 1,149) has `u = 1` at `bb6`'s top. The fact
  `(u | v) & 1 == 0` is inductive on the LLVM loop (both edges `unsat`);
  added by hand, both claims prove (rlimit 9,688 and 9,707).
- **The bound inside an unrolled loop.** From the top of the inner loop of
  the last unrolled iteration (`gcd`'s `bb11~32`, `shift_in_loop`'s
  `bb3~4`), a free state goes past the unrolling, so the per-segment
  claim "no run goes past it" is refuted (3 claims in each function).
  `sim_lift` made the bound one whole-function claim only when every loop
  is unrolled. On every input `gcd`'s outer loop runs at most 32 times
  (33 stated); in the bounded form, by hand, the claims prove.

**The two rules** (`sim_lift_even`, `sim_lift_bound`):

1. For each loop top whose LLVM block has phis in `even_at_top`, each such
   phi the lifter states there has its low bit 0: an assumption of the
   segment from the top, and a claim at every arrival there (the entry
   edge and every back edge). The fact is assumed only where it is also
   claimed, so it adds no trust: `lift-sim` proves by its own induction the
   fact that `lift-struct` takes from `even_at_top`'s reading of the
   branches. `even_at_top` only chooses where the fact is stated. No near
   miss of a real program refutes the arrival claim alone, because the
   fact is chosen exactly where each edge's own branch shows it; the Tier 1
   test reads the query for one claim per arrival, so a checker that only
   assumed the fact fails it.
2. When an in-place loop is inside an unrolled one, the bound is one
   claim: `lift-struct`'s bound lemma (`lift_marks::bound` on
   `llvm_summary::summarized`, the steps form where stated), the same
   query text, attached as a lemma of `lift-sim`. Each segment then claims
   only that the R-MIR run stops nowhere but where the LLVM run goes past
   the unrolling. The composition: a real run follows the segments; a stop
   would need a real LLVM run past the unrolling; the lemma excludes it.
   The trusted statement is the summary's (each run of `f` is a run of its
   summary, `llvm_summary`), on which `lift-struct` already rests
   (`lift_struct::check_unrolled`). **The cost:** for such a function the
   bound is ONE lemma that both certificates use, so on the bound the
   audit's cross-check is no longer two independent arguments; on the
   values at each cut point it still is.

**Trusted lines** (`scripts/lint/size.py`): `sim_lift.rs` 494 to 466
(the relation functions moved to `sim_lift_relation.rs`, 49, unchanged);
`sim_lift_bound.rs` 44 (new; the whole-function form moved from
`sim_lift.rs`), `sim_lift_even.rs` 21 (new), `lib.rs` +3: +89 in all, 49 of
them moved.

**Which certificates change** (the 6 scanned crates, both targets, 1,169
certificates, query and lemma texts hashed): 4. `lift-sim` of `gcd` and
of `shift_in_loop`, on x86-64 and RV32IM (one text per function on both
targets). Rule 1 changes `gcd`'s only (the one even-at-top header); rule 2
both. Every other certificate is byte-identical, and so are the lifts.

| Certificate | Main | #551 |
|---|---|---|
| `gcd` `lift-sim` | refuted (rlimit 56,072,184, 11.9 s) | proved (53,227,208, 15.5 s), with the bound lemma |
| `shift_in_loop` `lift-sim` | refuted (37,555) | proved (37,764), with the bound lemma |

**Tests** (`tests/certs/lift_sim_tops.rs`). Tier 1, no solver: one
evenness claim per arrival at `gcd`'s `bb6` (2: the entry edge on the
parameters, the back edge) and the assumption in the segment from it;
none in `shift_in_loop`; each certificate's bound lemma is
`lift-struct`'s, from the summarized function. With Z3: both certificates
prove; `gcd` read with `%_723 = or i32 %0, %0` (so `v` is not shown even
on its entry edge) is refused by `lift-struct` and refuted by `lift-sim`
(at the entry arrival, and in the segment from `bb6` where only `u` is
stated even); `shift_in_loop` stated one iteration too short has its bound
lemma refuted and both certificates refused. Mutants, each killed by the
Tier 1 tests: the fact assumed but not claimed at the arrivals; the bound
set but the lemma not attached; the bound from the unrolled function
itself (a cycle: refused) or from the reading not unrolled.

**The audit's last run** is recorded in `scripts/ship/tiers.md`. `modexp16`
is back in the cross-check (it proves since #548); `fix16_div` stays out
with its measured answer (1,400 of 1,405 claims proved, 5 unknown, none
refuted, at the attempt limit).

## The certificates lock (`cert_lock`, #556)

**Why.** Before #556 no CI host ran Z3, so no CI tier checked a solver
answer: the audit tier and the solver tests ran only by hand, and
two lift certificates disagreed on main from #202 to #551 unseen. Since #557,
Tier 3 runs every `needs Z3` test on x86-64 CI hosts while `certs.lock`
remains the compact Tier 2 no-solver replay and `certs-ratchet` gate for the
audit tier.

**What it is.** `certs.lock` (generated, at the repository root) holds
every query that the recorded suites ask the solver, with the solver's
whole output, and every certificate they decide, with its verdict. The
recorded suites: the 5 tests of `tests/backend_audit` and the 3 solver
tests of `tests/certs/lift_sim_tops.rs` (`SUITES` in
`src/bin/recant-certs-lock.rs`). The format (`cert_lock`'s doc): a `Q` row
per query (the first 32 hex digits of the SHA-256 of its text, the rlimit
asked, the output) and a `C` row per certificate (keyed by suite test,
claim, target, name and ordinal; the hash of its query and its lemmas'
keys, its status, and the rows its status follows from: a `lift-struct`
certificate's query is one short text for every function, its claim is
in its lemmas). No query text is in the lock. A counterexample whose
values pass 4 KB (`cert_lock::MAX_VALUES`) is cut: its row keeps its
answers and `values sha256:HASH COUNT` (2 rows today, 9.9 MB and 4.9 MB of
memory words, would make the lock 15.3 MB; it is 459,728 bytes). Replayed,
such a row is `Outcome::Refuted`, and a read of its values
(`cert::Cex`) panics with the row and the writer's command, so no reader
takes it for a counterexample with no inputs. A follow-up suite that
reads a large counterexample needs its row kept in full (a per-row
choice in the writer, not built yet).

**The replay and the reproduction (#556, #564).** Each recorded test is
one body that takes a solver handle; the 8 are listed once, in
`cert_lock::RECORDED`. With Z3 (`support::solver`), the `needs Z3` tests
(`lift_sim_tops`, Tier 3) and `audit:` tests (`backend_audit`, opt-in) run
the bodies directly. In Tier 2, one test of each test binary
(`tier2_audit_reproduces_certs_lock` for the 5 bodies of
`backend_audit`, `tier2_lift_sim_tops_reproduces_certs_lock` for the 3 of
`lift_sim_tops`) runs that binary's bodies, each on a thread of its own
(`recant_meter::carry`), with a replay that records
(`solver::Z3::replay_recording`): it answers every query from the lock,
has no solver binary, so it cannot run one, and records every row as
`write` does, to a temporary directory of the test. A query with no row
(a certificate whose text is new or changed by one byte) is an error that
names the writer's command, never an answer. So the suites' own
assertions (proved; the named near misses refuted; `UNDECIDED_BACKEND`,
`SLOW_LIFT_SIM`) are checked on every ship, on the recorded answers; a
body that fails is named. Then the rows the bodies recorded must be the
lock's rows of those tests, byte for byte
(`cert_lock_compare::of_tests`: their certificate rows and the query
rows these name). So everything in the lock but the solver's outputs is
made again from the source: which queries are asked (their hashes and
rlimits), which certificates are decided, their keys, ordinals,
statuses, lemmas and parts. A stale row of a recorded test, a missing
row, or a changed key or status fails it. The rest of the file is held
by the no-solver rules of `--check`: the order of the rows, a query row
no certificate row names, and a row of a test that is not recorded. A
Tier 1 test of each binary holds its list of bodies to `RECORDED`. The 2
tests take 13.6 s and 1.3 s (logan-MS-7C56, 6 threads; the 8 replays
they replace took 19.0 s and 1.3 s), under their work budgets. A refusal
is at most 10 lines (the count of differing rows, the first 5, cut to 160
characters, the full log and the writer's command); the full log is
`target/tmp/certs-lock-<binary>.log`. Only test support and the lock tool
make a replay or a recording handle: a Tier 1 test
(`tests/certs/cert_lock.rs`) reads every crate's `src` for them, so the
product never takes an answer from the lock.

**The tool** (`recant-certs-lock`, in this crate). A refusal prints at
most 10 lines and names its full log, under `certs-lock/` beside the
binary (`target/debug/certs-lock/`). Each suite run of `write` and
`verify` goes through `runlog` (PLAYBOOK §1.1, #568) under a hang guard
of 7,200 s (`timeout`): its whole output is in the host's runs directory
(`<host root>/runs/recant/certs-lock-<mode>-<suite>-<time>.log`), and
`runlog` prints the log's path. With no `runlog` on PATH the tool refuses
and writes nothing.

- `write` (needs Z3): runs the recorded suites with a recording handle
  (the cache answers what it holds, the solver the rest) and writes the
  lock. It refuses to write when a recorded test fails, when the rows
  break a rule (below), or when a query's answer is an error.
- `certs.lock --check` (no solver; `scripts/generate/all.sh --check`
  runs it): first the rules, with no certificate built (about a second):
  the lock parses, is sorted and in its form, is of this checker version and
  solver pin, and keeps the rules (`cert_lock_rules`): every named row
  exists and every query row is named; each certificate's status follows
  from the outputs of the queries its decision read, and from its lemmas'
  and parts' statuses; one query at one rlimit has one status; the
  audit's rule, no function of a test with `lift-struct` proved and
  `lift-sim` refuted, or the reverse; and every certificate row's test is
  one of `RECORDED`, each with a row (#564). Then the reproduction of
  the rows (#571, PLAYBOOK §4): it runs the 2 budgeted Tier 2 tests
  above through `runlog` (`--name certs-lock-reproduce`, a hang guard of
  600 s), so the bodies run under their work budgets there too; a lock
  that is not what the bodies record now fails `--check`. On a ship the
  2 tests so run twice, in Tier 2 and in the `generations` gate (about
  15 s of test time more, with the binaries built).
- `certs.lock` (the umbrella's write form, `scripts/generate/all.sh`
  with no `--check`): with the pinned Z3 (`solver::Z3::from_env`), the
  same as `write` (21 s on a warm cache). With no Z3 it writes nothing,
  says so in one line that names the 2 Tier 2 tests, runs no test body,
  and checks the lock as `--check` does: its exit is that check's, so a
  host with no Z3 does not fail for want of a solver.
- `verify` (needs Z3): the record run again, every query asked of the
  solver anew with no cache; it fails unless the result is the committed
  lock, byte for byte.
- `ratchet` (a `tools` step of `playbook.json`, `certs-ratchet`): a
  certificate row that was proved in the base's lock and is now another
  status, or is gone, needs a line under `## Certificate Intent` in the
  PR body (`cert_lock_ratchet`'s doc).

**What CI proves, and what it does not.** CI proves that the certificate
texts it builds are the texts whose answers were recorded, that the
suites accept the recorded answers, and (Tier 2's reproduction with the
rules of `--check`, #564) that the lock is exactly what the suites record
now, given those answers. It does not prove that a recorded answer is
Z3's: the rows are written on a host with Z3, and CI does not run it. A
status edited by hand alone is refused by `--check`; an output edited by
hand is caught by a suite's own expectation in the replay when that
expectation sees it, and otherwise only by `verify`, with Z3.

**If Z3 were a required tool on every CI host** (the owner's open choice
on #1): a Tier 3 step would run the record run of `write` with the cache
and compare its lock with the committed one, so every output would be the
pinned Z3's (or its cache's, keyed by the solver's pin) on every ship;
the Tier 2 reproduction would stay as the check of a host with no Z3, or
go. The cost is the cache: on a host whose cache is warm, the run takes
21 s; a cold host asks every query, about 2,526 s for the 1,317 queries
of today (the time of `verify`, which asks every query anew with no
cache). A bounded part of `verify` (a rotating sample, or the rows
changed against the base) is not built (#562): the lock holds no row's
time or spent rlimit, so its time cannot be bounded yet.

## Ground 32-bit product lemmas and `ops_signed` certificates (#596)

Slice of #525 (closes the `kernels::ops_signed` entries of
`UNDECIDED32`, `UNDECIDED_BACKEND`, and `support_lists::LONG`).
`kernels::ops_signed` combines a general 32-bit product
(`a.wrapping_sub(b).wrapping_mul(b | 1)`) with two lowered R-MIR/PISA-T
idioms encoded as `mul32`: `0/1` branchless selects (`t * x` with
`t <= 1`) and variable left shifts (`a * rotl(1, s)`). Plain
`smtlib::abstract_products` leaves `mul32` uninterpreted without those
identities, while falling through to the exact `QF_BV` query bit-blasts
the general 32-bit multiplier.

- **The candidate (`mul_lemmas::abstract_product_lemmas`).** Tried in
  `cert::abstracted` after `abstract_tables` and plain
  `abstract_products`. One list (`mul_lemmas::mul32_laws`) builds both
  the universal `QF_BV` check (`universal_mul32_check`, rlimit
  7,522,928, ~2.6 s cold; cached across warm runs) and the 66 ground
  implications (`x = 0 -> mul32(x, y) = 0`, `y = 0 -> mul32(x, y) = 0`,
  and for `k` in `0..32`, `x = 2^k -> mul32(x, y) = bvshl(y, k)` and
  `y = 2^k -> mul32(x, y) = bvshl(x, k)`) asserted once per unique
  `(mul32 a b)` in the claim script (`1..=MAX_MUL32_PAIRS` (`32`), no
  binders, `!` annotations, quotes, inline comments, or declarations
  after `cut`, within `MAX_QUERY_BYTES`).
- **Effect on existing lock rows and cold runs.** Of the 1,027 base
  lock rows (1,004 proved, 4 refuted, 19 undecided), 887 are untouched
  (876 proved without falling past plain `abstract_products`, 4
  refuted, 7 undecided). Another 119 already-proved rows (96
  `LiftRule`, 15 `Lift`, 8 `LiftSim`) that previously fell back from
  plain `abstract_products` to exact `bvmul` now prove on the
  `abstract_product_lemmas` candidate (`[abstract; lemma; exact
  premises]`) without exact `bvmul` on the claim script. On cold runs,
  9 proved rows (2 `LiftRule`, 2 `Lift`, 5 `LiftSim`) try the lemma
  candidate before falling through to exact `bvmul`, and 8
  still-undecided `Backend`/`BackendBack`/`BackendSim`/`BackendBackSim`
  rows (`refused_wide` and `saturating_rounding_doubling_high_mul`)
  spend one extra run of up to `ATTEMPT_RLIMIT` (`sat, unsat,
  unknown`).
- **Whole-function `lift`, `lift-sim`, `Backend`, and `BackendBack` of
  `ops_signed`.** RV32IM whole-run `lift` proves at rlimit 83,166,318
  (`UNDECIDED32` 4 -> 3), x86-64 whole-run `lift` at 70,854,052, and
  x86-64 `lift-sim` at 94,871,493 (`support_lists::LONG` kept for 95%
  headroom and RV32IM's 6-claim `rlimit 116,622,166`). For x86-64
  `Backend` and `BackendBack`, `cert_split::prove_by_cases_in`
  (`BY_PARTS`) proves all 44 parts of `Backend` (most 63,596,858) and
  all 41 parts of `BackendBack` (most 99,412,507) within
  `ATTEMPT_RLIMIT`, removing both from `UNDECIDED_BACKEND` (10 -> 8) and
  adding 85 proved bare-part rows (1,112 rows total: 1,093 proved, 4
  refuted, 15 undecided).
- **Trusted size** (`scripts/lint/size.py`): +220 lines
  (`mul_lemmas.rs` 182, `cert_split.rs` 432 -> 456 (+24),
  `cert_lock_record.rs` 188 -> 198 (+10), `cert.rs` 337 -> 340 (+3),
  `lib.rs` 152 -> 153 (+1)).

- **Single-source declarations, lazy construction, and early bounds
  (#600).** `smtlib::{mul_exact, mul_decl}` is the single declaration
  source shared by `Script::new`, `abstract_products`, and
  `mul_lemmas::abstract_product_lemmas`. `cert::abstracted` evaluates
  `abstract_tables`, `abstract_products`, and
  `abstract_product_lemmas` lazily in fixed order so queries proved by
  earlier candidates do not build the lemma candidate. `mul_lemmas`
  scans each line with a zero-tree streaming `O(MAX_SEXP_DEPTH)`
  (`256`) cursor (no per-atom or per-list heap allocation), tracks
  unique pairs in a `BTreeSet` stopping immediately at pair `33`
  (`MAX_MUL32_PAIRS + 1`) even mid-line, and checks exact output bytes
  against `MAX_QUERY_BYTES` per newly discovered pair before writing
  any ground law (`certs.lock` is byte-identical).
  `scripts/lint/size.py` (incl. unit tests): `smtlib.rs` 314 -> 316
  (+2), `cert.rs` 340 -> 417 (+77), `mul_lemmas.rs` 182 -> 462 (+280):
  +359 lines.

- **Derived law-byte shape and metered limits (#602).** `mul_lemmas`
  derives `(base, per_a, per_b)` in `laws_byte_shape` from the same
  `append_laws_with` emitter used by `write_pair_laws` (removing the
  hardcoded `131` operand-occurrence literal), exposes
  `abstract_product_lemmas_within` so Tier 1 exercises exact input and
  expanded byte boundaries without `128 MiB` allocations, and charges
  `recant_meter::Unit::Query` once per call (`0` when `query` already
  exceeds `max_bytes`; `certs.lock` Tier 2 `Query` budgets `300M ->
  440M` and `43M -> 100M`, Tier 2 `Query` limit `1.9B -> 2.6B`;
  `certs.lock` is byte-identical). `scripts/lint/size.py` (incl. unit
  tests): `mul_lemmas.rs` 462 -> 497 (+35).

## Remaining `UNDECIDED32` claims and `each_check` lock rows (#607)

Slice of #525 (closes the last 3 `UNDECIDED32` claims in
`tests/certs/target32.rs`, bringing `UNDECIDED32` from `3 -> 0`: all
`300` non-`WRONG` built RV32IM certificates across the 4 fixture crates
now prove, `gaps::wrong_bound` `LiftStruct` is refuted, and `23` loop
whole-run `lift` claims are refused as expected).

- **One check per claim (`support::BY_CLAIMS`) and `suite` routing.**
  `support_lists` adds `BY_CLAIMS` (`cert_split::prove_in`) for
  `suite suite::arith::icbrt` `LiftSim` (9 claims; rlimit `90,154,656`,
  `12.1 s` cold) and `suite suite::arith::isqrt` `LiftSim` (17 claims;
  `LONG`, rlimit `247,127,867`, `61.8 s` cold), plus `LONG` on
  `suite suite::arith::isqrt` `Lift` (rlimit `248,024,969`, `63.5 s`
  cold, matching the host audit's whole-function `lift` cross-check).
  `target32::listed_name` now resolves `lifted {what}` and
  `suite {what}` across `LONG`, `EXACT_FIRST`, `BY_PARTS`, and
  `BY_CLAIMS` (else `what`).
- **Split `each_check` lock rows (`cert_split::prove_in`,
  `cert_lock_rules::derive`).** `Split::part(i)` names each child
  certificate `{cert} claim {i}` so child `LiftSim` rows stay distinct
  from parent `LiftStruct`/`LiftSim` rows in
  `cert_lock_rules::disagreements`; `cert_split::prove_in` checks
  `each_claim` before running lemmas and records parent `'r'`-part rows
  through `cert_lock_record::row_parts`; and `cert_lock_rules::derive`
  propagates `'r'`-part `Status::Vacuous` ahead of `Refuted` and
  `Undecided` when `row.asked` is empty (`certs.lock` is
  byte-identical).
- **Trusted size** (`scripts/lint/size.py`): +13 lines
  (`cert_split.rs` 456 -> 467 (+11), `cert_lock_rules.rs` 166 -> 168
  (+2)).

## The checker's reading of `sha256::compress` (#722)

Slice of #507. The checker reads RV32IM's `sha256::compress` whole, by its
own code (no code shared with the lifter): `llvm_body` runs its passes in the
order fold, then local arrays; `llvm_trip_fold` and `llvm_trip_fold_text`
fold any self-loop entered by one `br label %L` whose exit only it enters,
when it names a local array (#540's loop is the other case), with data phis
carried copy to copy and later reads renamed to the last copy;
`llvm_alloca_word` reads `llvm.memset` of byte 0, constant `getelementptr`s
(negative without flags) and `store`/`load i32` of a local array's words,
forwarding each load; `llvm_mem_reload` reads `%h`'s second loads, in a
folded function, as the first; `llvm_ops` states `llvm.bswap.i32` as the
concat of its bytes reversed. #503's narrower shapes stay on copy-only
functions.

- **Agreement**: the two folds give the same text on `compress` (one block,
  72 stores, 16 byte swaps), the Tier 1 test of `tests/certs/sha256_rv32.rs`.
- **Certificates** (Z3 5.3.3, cold): the 20 `lift-struct` lemmas (`lift-rule
  bswap` at rlimit 376) and `lift-struct`; `lift-mem` (rlimit 4,710); the
  whole-run `lift` as one query (rlimit 5,057,764, 1.40 s: no `BY_PARTS` or
  `LONG` entry); `lift-sim` (rlimit 1,239,337, 0.61 s). `lift-mem-opt` of
  `--opt`'s candidate is not proved: Z3 runs out of memory (its 1,024 MB
  limit), so the CLI refuses it and runs the lifted program.
- **Mutants** (refuted): the byte swap with only its outer bytes swapped
  (its `lift-rule` lemma, rlimit 959); `w[0]` stored without its byte swap,
  `w[0]` left as the fill's 0, `h[1]` reloaded from `h[2]`, `h[1]` and `h[2]`
  stored swapped (the whole-run `lift`, rlimit 3,198 to 417,392). These four
  run on the rounds' loop cut to 2 trips, whose own `lift` proves: refuting
  all 64 rounds exhausts Z3's memory (8 GB tried, 4 min 37 s).


## Reflected-CRC loops and slice loads in place (#749)

The lifter now lifts RV32IM's `crc32::checksum` (`recant-workloads` and
`kernels`) and `suite::checksum::crc32c_word` in place (recant-lift
`inplace/crc.rs`, `inplace/temps.rs`): each reflected-CRC bit step
`x' = (x >> 1) ^ (c ? K : 0)` as `[x ^= d;] x rotr= 1; t ^= x >> 31;
x ^= (0 - t) & k; t ^= x >> 31` on a clean temporary `t`, the polynomial's
low bits held in a clean `kp` when steps share it, and the slice's byte
read in a bracket `b ^= m[base + i] … b ^= m[base + i]`.

- **`lift_loop_crc`** matches both forms on its own reading, refuses a `K`
  with bit 31 clear, computes `k = K & 0x7fff_ffff` from its own `K`
  (never the lifter's literal), and proves each step's lemma: from `t = 0`
  (and `kp = k`) the statements leave `x` the step's word unless poison,
  and `t` 0. Every temporary must be a fresh ancilla, distinct from the
  others, the counter and the state, and stated `Zero` by the loop's
  header; `kp ^= k` is the body's second statement and its last (since
  #777, right before the loop and right after it, below).
- **`lift_load_loop`** takes a zero-offset load of a read-only slice
  whose index is the loop's counter from 0 by 1 to that same slice's
  length, entered with the length not 0; its bound lemma proves
  `i <u len <= cap` by induction (entry, step, bound). The bracket closes
  only right before an update of a variable its index reads, or last;
  closing sets the temporary's value to a name no LLVM value has, so a
  later read of the load is refused.
- **`sim_lift_slice`** assumes `i <u len` at such a loop's top and claims
  it at every arrival (entry and back edge), as `sim_lift_even` does.
- **`lift-trips`** reads `Form::SliceLen` (`trips/slice.rs`): at most
  `cap` passes; at cap 43 it proves, and 42 is refuted.

**Certificates** (Z3 5.3.3, cold, `crc32::checksum` at cap 43): `lift-sim`
rlimit 10,143,591 (2.3 to 2.9 s, 117 KB query: no longer past
`MAX_QUERY_BYTES`, so it is proved at cap 43, not 9); `lift-mem` 28,298;
`lift-trips` 126,680, its near miss at 42 refuted at 123,934; the two
reflected-CRC step lemmas (form A, `d` on either side) 2,050 each; the
slice load loop bound 10,080. `crc32c_word`: its step lemma 1,743,
`lift-sim` 7,678, `lift-trips` 32 passes at 1,666 (31 refuted at 1,615).
**Mutants** (`tests/certs/lift_loop_crc.rs`): refused by name, a `K` with
bit 31 clear, a wrong control bit (IR `icmp ne`; `t ^= x >> 30`), a `t`
not given back its 0, a `t` the header states as any word, `kp` set to
`k + 1`, `i += 1` inside the open bracket, a read of `%b.i.i` after the
bracket closes, a slice load at a non-zero offset (`data[i + 1]`), and a
load from another slice (`%e.0`) than the counter's (`%data.1`); refuted
by Z3, the step lemma with bit 31 clear, with `x >> 30`, without its last
statement, and the bound with no entry fact, a step of 2 and an `ult`
exit. The x86-64 programs do not change (an `i64` length; an unrolled
body that reads earlier bits), so `certs.lock` does not either.

## The reflected-CRC byte step (#765)

RV32IM's `crc32::checksum` (`recant-workloads` and `kernels`) runs 8
form-A steps per byte whose data bits are bits 0 to 7 of the loaded byte.
The lifter (recant-lift `inplace/crc_byte.rs`) emits them as
`rules::crc_byte`: `x ^= b` once on the load bracket's temporary, then 8
zero-data steps, 33 statements instead of 40.

- **`lift_loop_crc_byte`** reads the chain from its own block: 8 chained
  form-A steps with one `K`, step `m`'s `d` bit `m` of the same `i8` width-8
  load (`trunc`, `icmp ne (and %b, 1 << m), 0` or `icmp slt %b, 0`), and
  nothing else between step 0's last instruction and step 7's. It takes
  the chain at step 0 when the next statement is `x ^= v` of a variable;
  steps 1 to 7 and steps 0 to 6's last instructions are then walked with
  their cited rules checked but no value (a read of one is refused). At
  step 7 it refuses by name a state or byte not held (`v` must be the open
  bracket's temporary holding `%b`), a `K` with bit 31 clear, a `kp`
  holding another `k`, and any other 33 statements than `crc_byte`'s.
- **Its lemma** proves on free `u`, `%b` (with poison) and `v` (`zext %b`
  unless poison, below 2^8) that from `t = 0` (and `kp = k`) the 33
  statements leave `x` the chain's LLVM word unless poison, and `t` 0:
  Z3 5.3.3, rlimit 98,744 (0.07 s), replacing the two single-step lemmas.
- **Mutants** (`tests/certs/lift_loop_crc_byte.rs`): bits 1 and 2 swapped,
  a two-bit mask and a byte that is no load each lift as single steps
  (which pass) and refuse the byte step; refused by name, the bracket
  closed before the chain, a statement gone, `t ^= x >> 30`, the byte as a
  literal, bit 31 clear, the byte read from `kp`, another rule cited for a
  skipped value, and a read of one; refuted by Z3, bit 31 clear in the IR,
  `k ^ 1`, 7 steps, the byte injected doubled, and `t` not given back its
  0.

## The hoisted polynomial and the direct byte load (#777)

The lifter now sets `kp` once per loop, not once per pass, and loads
`crc32::checksum`'s byte straight into the CRC state: the body is
`k += 1; x ^= m[base + (i & 63)]; 8 × 4; i += 1` (35 statements, one
memory access), between `kp ^= k` and `kp ^= k` outside the loop.

- **`relation::Holds::Const(k)`**: a 32-bit word set before the loop and
  unchanged through it. `lift-sim` assumes it at the top and claims it at
  every arrival like every other word of the relation; a query whose
  headers state one carries `CONST_CLAIM` (`sim_lift_relation`), so no
  other `LiftSim` query (and no `certs.lock` row) changes.
- **`lift_loop`** takes `kp ^= k` (a literal) on a fresh ancilla right
  before the loop and marks `kp` written at once (so the counter, a
  later step and `t` cannot be it), requires `kp ^= k` right after the
  loop, and accepts `Const` only at that loop's `kp`, with that `k`
  (never at a mark, never at another variable). No body statement may
  take `kp`; `t` and `b` must still be stated `Zero`. After the loop
  `kp` is written, so a later loop's header states it `Any`.
- **`lift_load_loop` + `lift_loop_crc_byte`**: a width-8 slice load whose
  statement is `x ^= m[base + bounded(i)]` into an open state variable
  (its index not reading `x`) takes the chain at the load: a chain on
  `%b` starts after it, has no instruction before it, and owns every
  instruction from the load's next one to step 7's last; `x` holds step
  0's `u`. The load's statement stays unconsumed; every instruction of
  the chain but step 7's last is walked with its cited rule and no value
  (so `%b`, its data bits and the steps' values are never readable); at
  step 7, with no statement consumed since the load, the next 33
  statements must be `rules::crc_byte_mem`. The load's value and bound
  lemmas and the byte step's lemma are the same as the bracket's. A
  second load in the body is refused either way (`Temps::loaded`).
- **Fallback**: where `%b` is read outside the chain or another
  instruction sits between the load and the chain, the lifter keeps the
  bracket (`x ^= b`), and the checker checks it as before. (The checker's
  bracket closes at the first instruction whose next statement is its
  closing one, so a read of `%b` after the chain is refused, as before.)
- **Mutants** (`tests/certs/lift_loop_crc.rs`, `lift_loop_crc_byte.rs`):
  refused by name, `kp ^= k` missing before or after the loop or with
  another `k`, the old in-body form, `kp` the counter, a state variable
  or `t`, `Const` changed to `Zero`, `Any` or `Const(k ^ 1)`, `Const` at
  `t` or at an unrolled loop's mark, `kp` written by the erase half; a
  direct load into `kp` or into a variable its index reads, a wrong
  base, mask or index, a statement between the load and the steps, 32
  or 34 statements, a dirty `t`, a read of `%b`, of `%2` or of a step's
  value after the chain, another rule cited for a skipped value, and a
  second load. Refuted by Z3 (`lift_erase`): `lift-sim` of `checksum`
  with a wrong `Const`, without the `kp ^= k` after the loop, and with the
  direct load at another base.

## Same-module void calls inlined (#766)

The checker reads `chacha20::block` whole: its two `call void` lines of
functions of the module (`block` → `block_words` → `rounds`) are replaced
by their callees' lines before any reading, by this crate's own code
(`llvm_gate_call`, `llvm_inline`, `llvm_body`), written apart from the
lifter's `gate_call` and `inline`. Trusted code; the rules:

- **The production** (`llvm_gate_call`): `call void @f(P, ...) #N`, no
  `tail`, P `ptr noalias nofree noundef` then `readonly`, `sret([N x
  i8])`, `align A`, `captures(none)`, `captures(address)` or
  `captures(address, read_provenance)` in LLVM's order, each at most
  once, then `dereferenceable(N) %v`; or `i32 noundef %v`. `@f` is a
  `define` of the module; `#N` is `{ nounwind }` alone
  (`llvm_gate_decl`'s `GroupRule::Call`).
- **Five stages** (`llvm_body`): the gate with calls taken; each callee
  gated whole (at most 4 calls deep, no cycle, 16,384 lines in all, no
  `#dbg_`, nothing `llvm_panic_alloca` drops, no `noreturn`, `void`); the
  inlining, numbered from the body's first line, which `llvm_mem`,
  `llvm_slice_ptr` and the copies' names read; the gate again with no
  call taken; the fold, then `llvm_alloca`.
- **Soundness of the text.** The callee's lines are its own, its names
  renamed apart (`inl.<site>.<name>`, on the gate's tokens, a clash
  refused), its parameters its arguments: the meaning of a call of a
  function with one `ret void` and no unwinding (`nounwind`). Its
  attributes and metadata are dropped: each states a fact, so the inlined
  text assumes less. A callee `alloca` stays in the caller's entry block
  (its callee is called only from there, as written), so each run of the
  caller has one frame of it, as each call had.
- **Local arrays block by block** (`llvm_alloca`, `llvm_alloca_word`): the
  words of a local array are forgotten at every block label, so a load
  reads a word stored before it in its own block or is refused; the
  pointers into the array, constant offsets, hold in every block.
  #503's shapes hold when the reading stored, loaded and filled no word.
- **Certificates** (`tests/certs/chacha20_block_rv32.rs`, Z3, cold):
  `lift-struct` (most rlimit of one check 32), `lift-mem` (439) and
  `lift-sim` (20,120) prove; the attempt limit is 100,000,000.

## Padded read-only slices and their masked loads (#773)

`llvm_mem::Array::slice` marks a read-only slice placed with a
capacity; `slot_len` pads one of `1 < cap <= MAX_SLICE_PAD_SLOTS`
(4,096) words to a power of two, in lockstep with recant-lift.
`lift-mem` (`lift_mem_shape`) compares each array's `slice` flag with
the lifter's, besides its bytes, width, base, words and shadow.

- **The mask** (`lift_load::mask_len`): a slice load at offset 0 with a
  run-time index into a power-of-two `slot_len() > 1` masks by
  `slot_len - 1`; every other slice load stays unmasked.
- **The value lemma** (`lift_load::value`): a masked slice load
  assumes the exact bound `x0 < cap` (which makes `x0 & (slots - 1)`
  equal `x0`); the slice's bound lemma (`cfg_bound`) proves it apart.
  An unmasked slice load keeps its old lemma.
- **The in-place loop** (`lift_load_loop::open_load`): the load's
  length must be the counter slice's capacity.
- **Certificates** (`tests/certs/slices_pad.rs`, Z3): the padded
  `crc32::checksum` at cap 43 (64 slots, 0 guard stubs) proves
  `lift-mem`, `lift-sim`, every `lift-struct` lemma, `lift-trips` and
  both backend simulation certificates (`backend` and `backend-back`
  refuse the loop); a narrowed mask (`& 31`) is refused by
  `lift-struct` and refuted by `lift-sim`, a widened one (`& 127`) is
  refused and keeps the guards, and a cleared `slice` flag is refused
  by `lift-mem`.

## Direct branches in memory modules and their parked stops (#784)

The backend now branches directly on a resident variable's register in
memory modules too (#692 did it in words-only modules). That register
holds the variable's own park flag, so it may be parked where the pair
runs; the flow lemma with park flags (#386) takes `c` live.

- **The parked stop lemma** (`backend_flow_park`, name suffix
  ` parked stop`), for each pair whose `c` is not `Layout::cond`: from
  any machine at a path's start with BR 0 (forward), or at its end
  (backward), with a free flag on every register and `c`'s not live,
  the run stops with `TPark` at the first word that names `c`, with the
  stated BR, every register, flag and data word unchanged. Which word
  is found by running the words with `c` parked; Z3 proves it on the
  template's words at their real indices, once per canonical placement
  (`c` renamed to `r1`) that some real pair on a home register has
  (`backend_flow_park::lemmas`). A come-from stop reached by a
  `BRA` is also the forward parked stop's machine: backward it is
  undone to the path's start by that lemma and R-STEP, no new lemma.
- **The hook** (`sim_jumps::jumped`, `undone`, `stopped`) splits a
  start (or end) three ways on `c`'s flag: live and each case by the
  flow lemma (and the backward stop lemma, #444), else the parked stop.
  Pairs on `Layout::cond` see the live literal and do not change.
- **Counted:** the memory programs' path fallbacks stay **0 and 0**
  forward and backward (`PATHS_RUN`), and the backward form's
  `ran(&memory)` stays `[0; 5]`.
- **Checked** (`tests/certs/backend_flow_park.rs`, Z3): four parked
  programs (a parked `if`, a backward join after `wake x`, a loop, an
  inverted `if`) prove their whole-run (not the loop) and simulation
  certificates; near misses of the lemma are refuted: no flag premise,
  the stop one word on, and the wrong BR. A memory module whose pairs
  are all on `Layout::cond` carries no parked stop lemma.

## The countdown of an erased slice loop (#787)

The lifter emits an erased slice loop as `rem ^= len; from i == 0 do
rem -= 1; U loop R until rem == 0` (recant-lift's README, #787).

- **`lift_loop_down`** (trusted, dispatched from `lift_loop`): the block
  must be a slice loop by the checker's own reading
  (`lift_load_loop::counter`); a non-literal `x ^= e` before a loop that
  is not one is refused. `rem` is a fresh ancilla, set by exactly
  `rem ^= len` (the read of `%len`); the entry assertion is exactly
  `i == 0` for the ancilla that holds `%i` on the path; the body starts
  with exactly `rem -= 1`, and nothing else in the body or `R` writes
  `rem`; the exit test is exactly `rem == 0`. The header must state
  `Left(len)` at `rem` only, and no `Count`.
- **The lemma** (`lift_erase_loop::down_lemma`): on free words,
  `rem = len - i` is kept by a pass, and `rem - 1 == 0` holds exactly
  when `i + 1 == len`. So the loop leaves when LLVM does, `rem` 0 and
  `i` the length. It is also the erase's exit lemma
  (`lift_struct_erase`, `Seen::down`): `rem` must be `Known(len)` on
  entry; after the loop `i` is `len` and `rem` is 0.
- **`lift-sim`** (`sim_lift_relation`): `counted` takes a header with
  `Count` at its counter, or with no `Count`, a `Value` at its counter
  and one `Left` elsewhere. `Left(len)` is the word `len - i`, `i` the
  counter's word: assumed at the top, claimed at every arrival. The
  checker's own count of the passes is kept as before.
- **Tests** (`tests/certs/lift_loop_down.rs`): refused by name,
  `rem ^= len + 1`, `rem -= 2`, `until rem == 1`, `from rem == 0`,
  `rem` written again, `Left` at another variable, of another value or
  not stated, `Count` at the counter. Z3 proves the lemma and
  `lift-sim`, and refutes the lemma stepping by 2 and `lift-sim` on the
  first three mutants; the fourth has no loop top. A slice loop that
  is not erased and the words-only loops keep `k`. `certs.lock` does
  not change.

## Threaded pairs (#791)

In a memory module the backend threads an empty block between a fork
tail and a fork head (crate `recant-backend`, Control flow): one
`cond-pair` instance, `s: BNZ c, t` and `t: CBNZ d, s`, and the block
has no code (`backend_flow_pair`).

- **Which blocks** (`backend_flow_pair::threaded`): each pair names the
  block whose head label has its `s` and whose tail label has its `t`.
  That block must have jump head and tail with equal values and an
  empty body, in a module with stops, from a fork into a fork. Else the
  structural check refuses the program.
- **Structural check**: the block has no steps and no facts. From the
  fork tail, on each case of `c` that takes the block's label and each
  case of `d` (one, where `d` is `c`), the paths must land at the
  entry's head code where its assertion holds, else stop with `TCome`
  (`backend_flow_pair_check`). Both are home registers with no
  condition code.
- **The view**: the simulation certificates run the R-MIR with the
  fork's label read as the entry's and the block unreachable. It has no
  segment and no cut point (its start is past every program).
- **The lemma** (`backend_flow_pair_lemma`, name suffix ` pair`), once
  per canonical placement: every case of the pair's runs, forward from
  `s` and `t` (BR 0) and backward from each end but a stop at its own
  start, on `c`, `d` and their flags, proved on the words at their real
  indices. With `c` live and `d` parked, the `TPark` at `t` has `t - s`
  in BR. Where `c` is `d`, a case that needs the register 0 and not 0
  (or live and parked) is left out: no premise is false. A run lands by
  a cut at a landing once it has stepped, not at a `HALT` word, so a
  pair whose two words are next to each other proves too.
- **Checked of the runs**: each start's cases hold of every machine
  exactly once (each register live or parked, 0 or not:
  `backend_flow_pair::once_each`), and each real pair's runs are its
  canonical lemma's, moved and renamed (as `backend_flow_park` checks).
- **The hooks** (`Pairs::ran`, `Pairs::undone`) take a pair's cases from
  every machine, so no word of a pair runs: the memory programs keep
  `PATHS_RUN == (0, 0)` and the backward form's `ran(&memory) == [0; 5]`.
  Backward from a forward end, a path can now reach another forward end
  at a block start (the join falls in from one), so in a code with a
  threaded block each start at a cut point runs alone (`sim_back`).
- **Checked** (`tests/certs/backend_flow_pair.rs`): a loop's back edge
  (`c`, `d` apart), an empty `if` arm (`c` is `d`), three pairs with
  adjacent words and `crc32::checksum` run as the emulator says and
  prove their pair lemmas
  and their three simulation certificates with Z3. Refused or refuted:
  the registers swapped, the offset wrong, a block with code threaded,
  and a pair in a words-only module. `certs.lock` does not change.

## Closing `UNDECIDED_BACKEND` (`4 -> 0`, #507)

The last four entries in `tests/backend_audit/main.rs`'s
`UNDECIDED_BACKEND` list (`lifted kernels::refused_wide` and
`lifted kernels::quant::saturating_rounding_doubling_high_mul`,
`Claim::Backend` and `Claim::BackendBack`) now prove at
`ATTEMPT_RLIMIT` (`100,000,000`) via branch-guard case splitting in
their `First::Abstract` form:

- `pisa_hook::Ends::branches` and `pisa::run_ends` record the first
  symbolic `Effect::Run` guard from top-level splits (`guard == "true"`)
  without emitting extra SMT lines, so existing queries remain
  byte-for-byte identical.
- `backend_cert::{backend_cases, backend_back_cases}` mirror
  `cert::invert_cases`, returning deduplicated first branch guards
  (`["g1", "q100"]` for `Backend`, `["q7"]` for `BackendBack`);
  `backend` and `backend_back` delegate to them.
- `support_lists::{BY_PARTS, BY_PARTS_ABSTRACT}` route those four
  claims through `cert_split::prove_by_cases_first_in` with
  `First::Abstract` at `ATTEMPT_RLIMIT`, leaving `BY_PARTS`'s
  `&[(&str, Claim, &str)]` type and all existing entries (including
  `ops_signed`) unchanged.
- `certs.lock` replaces the four `undecided` parent rows with four
  `proved` parent rows and `420` proved bare-part rows (`144` per
  `Backend`, peak rlimit `60,828,092`; `66` per `BackendBack`, peak
  rlimit `10,614`). `UNDECIDED_BACKEND` is now empty.
