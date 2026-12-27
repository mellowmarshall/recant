# recant-cli: the `recant` compiler driver

The binary `recant` (issue #125) ties the stage crates together. It only
calls them; every rule, table and message is in its stage crate:

| Stage | Crate | Call |
|---|---|---|
| Parse and check, diagnostics | `crates/recant-syntax` | `parse`, `parse_checked`, `render::human_all`, `render::json_all` |
| Lower to R-MIR, its form, its text | `crates/recant-mir` | `lower::lower`, `wf::check`, `print::print` |
| The park flags (codes `R-CHG`) | `crates/recant-mir` | `lower::lower_mapped`, `park::diagnostics` (a lowered program), `park::check` (a lifted one) |
| Optimize (`--opt`): the e-graph pass over update operands, then the linear regions | `crates/recant-opt`, `crates/recant-smt` | `pipeline::optimize`, `pipeline::optimize_checked`; `rewrite_cert::rewrite`, `cert::prove` |
| Run on R-MIR | `crates/recant-mir` | `interp::run` (core.bend's `exec`: fuel, budget, stops) |
| Compile to PISA-T | `crates/recant-backend` | `compile` |
| Run on the emulator | `crates/recant-backend`, `crates/recant-emu` | `Compiled::load`, `Compiled::run` (a hard step limit) |
| Profile (`profile`) | `crates/recant-mir`, `crates/recant-backend`, `crates/recant-lift`, `crates/recant-meter` | `interp::run_seen`, `Compiled::run_seen` (each shows its own steps), `lift`, `measure` |
| Energy figure (`profile --energy`) | `crates/recant-energy` | `parse`, `priced`, `estimate`, `label`, `DEFAULT` |
| Core ledger (`profile --core`) | `crates/recant-core-model` | `lockstep::there_and_back`, `tank::trace_core`, `Prices::at`, `Ledger::of` |
| Analyze (`analyze`) | `crates/recant-mir`, `crates/recant-backend`, `crates/recant-energy` | `lower::lower_mapped` (where each piece comes from), `interp::Seen` (procedure, depth, site), `Target` labels, `estimate` |
| Worst-case cost (`cost`), `energy.lock`, budgets (codes `R-NRG`) | `crates/recant-mir`, `crates/recant-lift`, `crates/recant-energy` | `cost::infer`, `cost::statements`, `cost::over`, `lift`, `estimate`, `label` |
| Contracts (`check --prove`) | `crates/recant-syntax`, `crates/recant-smt` | `contracts::parse`, `Contracted::subject`, `spec_cert::spec`, `cert::prove_in` |
| Acceptance (`harness`) | `crates/recant-syntax`, `crates/recant-mir`, `crates/recant-backend`, `crates/recant-emu`, `crates/recant-smt` | `runs::runs`, `interp::run`, `compile_mem`, `Compiled::run`, `spec_cert::spec` |
| The laws (`laws`, `check`) | `crates/recant-syntax` | `laws::LAWS`, `laws::laws_json`, `laws::checked_by` |
| Run lines, words, stores | `crates/recant-syntax` | `runs::store`, `runs::word`, `runs::Outcome`, `runs::DEFAULT_FUEL`, `runs::DEFAULT_BUDGET` |

This file is the crate's documentation (the library root includes it;
`src/main.rs` only calls `recant_cli::main_with`). `recant --help` prints
the synopsis, the flags with their defaults and the exit codes
(`src/exit.rs` is their one table; the tests read the codes from it).

## Commands

- `recant check FILE.rc [--json]`: parse and check; a program with no
  diagnostic so far is lowered and its park flags checked
  (`recant_mir::park`: a program that could stop with `SParked` is refused
  before any run). Diagnostics go to
  stderr as `FILE:LINE:COL: ID NAME: MESSAGE`, with the codes of
  `spec/lang/DIAGNOSTICS.md`. `build`, `run`, `profile` and `analyze`
  stop at the same diagnostics; `mir`, a view of the lowering, stops at
  recant-syntax's only and prints a program the park-flag check refuses. A lifted program (`--lift`) has
  no source: a park-flag fault names its procedure and R-MIR site, with no
  line, and the command exits as for diagnostics. With `--json`, stdout gets exactly
  `recant_syntax::render::json_all` of the diagnostics (`[]` for a clean
  file; each with its fix hint and the laws its code reports) and stderr nothing.
- `recant check FILE.rc [--json] [--prove] [--budgets FILE [--params PARAMS]]`
  (#973): one gate over the static checks, the contracts and the budgets.
  `--prove` proves each procedure's `requires`/`ensures` contract by the
  `spec` certificate with the pinned Z3 (`src/check_prove.rs`); `--budgets`
  checks the entry points against the budget file (`src/energy_budget.rs`),
  each priced and labelled by the parameter set. A program with diagnostics
  is neither proved nor costed. With `--json`, stdout is one verdict object
  (`src/check_gate.rs`); the exit is 0 only when every check passes.
- `recant harness CANDIDATE.rc --vectors VECTORS.txt --budgets BUDGETS.txt
  [--params PARAMS] [--prove] [--json]` (#980, slice 3 of #34): the
  acceptance runner of an agent's task (spec/lang/AGENT_GUIDE.md). The
  candidate is accepted only when it has no diagnostic, every task vector
  (read from VECTORS.txt, never from the candidate) runs forward and
  backward on R-MIR and PISA-T to its exact stores
  (`src/harness_vectors.rs`), with `--prove` at least one contract is
  stated and every one is proved by live Z3, and at least one budget
  names it and every one is met (`src/harness.rs`). With `--json`, stdout
  is one verdict object (`src/harness_json.rs`); the exit is 0 only when
  the candidate is accepted.
- `recant doc [PATH...] [--check] [--deny-missing-docs] [--test] [--json]`
  (#1426): intra-doc links `` [`Name`] ``, `` [`Type::Item`] ``,
  `` [`alias::Item`] `` and labeled `` [label][`Target`] `` in `//!` and
  `///` comments link to the item's anchor in the Markdown and HTML pages,
  through transitive unqualified imports too (`src/doc_links.rs`). Without
  `--params`, the `[energy].params` file of the nearest `recant.toml`
  prices the energy bounds; `--params` overrides it. `--check`
  reports each link that names no item (file, line, item, target) and
  the doc coverage of modules and items; `--deny-missing-docs` implies
  `--check` and fails on each module or item with no docs
  (`src/doc_check.rs`). `--test` checks each fenced `recant` or `rc`
  block of the docs as a program beside its module and runs its
  `// run:` lines on R-MIR; `ignore` skips a block, `no_run` only checks
  it, `zero_burn` requires zero `burn`/`unburn` instructions in that
  block's R-MIR (as `--zero-burn` does for every block), `compile_fail`
  requires its check to fail and `compile_fail(CODE)` or
  `compile_fail(CODE, ...)` requires the check to report every listed
  diagnostic code. A block that is not ignored fails on an unknown
  modifier and on `compile_fail` combined with `zero_burn`
  (`src/doc_test.rs`). These flags cannot be combined
  with `--out` or `--format`; the exit is 0 only when all requested
  checks pass.
- `recant fmt FILE.rc|-` and `recant fmt --check|--write|--diff [--json]
  [--stdin-filepath PATH] [PATH...]` (#1433): print, check, write or diff
  canonical source (`recant_fmt`). Directories recurse over `.rc` files;
  with no paths the project roots of `recant.toml` (or the current
  directory) are used; `-` reads stdin, but not with `--write`. `--diff`
  prints a unified diff (`--- a/PATH`, `+++ b/PATH`, three context lines,
  `recant_fmt::unified_diff`) for each file that differs. `--check` and `--diff`
  exit 1 when a file differs; `--write` exits 0. `--stdin-filepath PATH`
  needs `-` among the paths and names stdin in diagnostics, `--check`
  lines, diff headers and JSON paths. `--json` (only with `--check`,
  `--write` or `--diff`) prints one object on stdout and nothing else:

  ```json
  {"schema":"recant.fmt.v1","mode":"check|write|diff","clean":true,
   "checked":2,"changed":1,
   "files":[{"path":"a.rc","changed":false},
            {"path":"b.rc","changed":true,"diff":"--- a/b.rc\n+++ b/b.rc\n..."}]}
  ```

  `checked` counts the files read, `changed` those whose source was not
  canonical (with `--write`, the files updated), and `clean` is
  `changed == 0`. `diff` appears only in `diff` mode on a changed file.
- `recant laws [--json]`: the built-in laws L1 to L12
  (`recant_syntax::laws`): status, passes and codes; with `--json`,
  exactly spec/lang/laws.json.
- `recant onnx FILE.onnx [--json] [--emit-rc OUT.rc] [--verify-ort
  RECORD.tsv [--row N]]` (#977, slice 4 of #47): import a QDQ-quantized
  ONNX model with `recant_onnx::import`, check the emitted program's R-MIR
  well formed, and report its input and output quantization, its stages,
  ROM and store (`src/onnx.rs`; `src/onnx_json.rs` states the `--json`
  schema). `--emit-rc` writes the checked `.rc`; `--verify-ort` checks the
  golden on every row of an ONNX Runtime record (`crates/recant-onnx/data`)
  bit for bit, and row N on R-MIR forward and back, with every hidden and
  scratch word 0 and parked NullZero (`src/onnx_verify.rs`); a miss is
  exit 1.
- `recant mir FILE.rc [--opt]`: print the R-MIR of the program (`recant_mir::print`).
- `recant build FILE.rc [-o OUT.s] [--opt]`: the PISA-T v0.1 assembly of the
  program, on stdout or in `OUT.s`; `recant-emu` assembles and runs it.
- `recant run FILE.rc [--store W,W,...] [--backward] [--engine mir|emu]
  [--fuel N] [--budget N] [--steps N] [--opt]`: run `main` and print one line, the
  RESULT of a `// run:` line (`recant_syntax::runs::Outcome`): the final
  store `[w0, w1, ...]` in decimal, or `stop REASON`. `--backward` runs the
  inverse program, so from a run's final store it gives the start store.

- `recant profile FILE [--lift FUNC] [--store W,W,...] [--fuel N]
  [--budget N] [--steps N] [--opt] [--json]` (issue #256, for #142's
  estimates): run `main` forward once on each engine and count its steps
  by class at R-MIR and PISA-T level, with u, the burn fraction, the
  spills and the ancillas. `src/profile.rs` defines each measure and
  which u #142's model uses; `src/profile_json.rs` states the `--json`
  schema. With `--lift FUNC`, FILE is LLVM IR and FUNC a function in it,
  lifted by `recant_lift::lift`; with `--opt`, optimized under the
  lifter's entry contract and proved by the `lift` certificate, its whole
  run forward with no compute/uncompute halves (`src/profile_opt.rs`
  states the pair and what u means for it; the label after the function
  says proved, refused and run as lifted, or not certified without Z3).
  The exit is the R-MIR
  run's, else the emulator's; a level that stopped has no u.
  With `--energy [--params PARAMS] [--cmos-ops N]` (issue #262), instead
  the energy figure of each level against CMOS, per η, as low–high
  ranges, every figure labelled by its parameter set (CALIBRATED
  where the simulation gate is closed at the set's pick, else UNCALIBRATED; with the [I] inputs that carry it either way) and with its tags
  (with `--lift`, `--cmos-ops` is required: a lifted forward count is not
  the CMOS count, so no figure rests on it):
  `crates/recant-energy` states the model, N_CMOS and the parameter
  format (default set `crates/recant-energy/params/stage2_10mhz.params`, generated by `recant-calibrate`);
  `src/profile_energy.rs` states the `--json` schema.
  With `--core [--params PARAMS]` (issue #1999), instead the
  cycle-accurate Recant-Core ledger of the PISA-T run: the compiled
  program runs on `recant_core_model` in lockstep with the emulator there
  and back and traced forward (`src/core_lockstep.rs`, App 2's path), and
  the ledger gives its cycles, its energy by stage and by class at each η
  with all contexts held and with idle contexts stopped (#301), the tank
  and the erased words, priced at the clock pick and corner of the
  stage-2 set `--params` gives (its name states both:
  `stage2-10MHz-SS125` is the 10 MHz pick at SS 125 °C, #2061, and
  `stage2-10MHz-FFm40` the 10 MHz pick at FF −40 °C, #2063); it states
  the set's `omitted` line and every [I] input of the set with its source,
  so a corner set says which inputs are TT 25 °C values. An erased word is a `BURN` of a register that holds a
  word other than 0 (the backend's second `BURN` of a `burn`, on a zero
  temporary, erases nothing), so the count is `profile --energy`'s R-MIR
  `burn` steps whenever each burned variable is not 0; it is
  word-granular, 32 bits a word, an upper bound when a word holds fewer
  live bits. The ledger shows both runs' outcomes and prints when the
  PISA-T run finishes; the exit is `profile`'s, so an R-MIR run that
  stops (raise `--fuel` or `--budget`) gives 3, with the ledger and a
  note on standard error. `src/profile_core.rs` states the parts;
  `src/profile_core_json.rs` states the `--json` schema.
- `recant analyze FILE [--lift FUNC [--opt]] [--store W,W,... | --set
  PATH=VALUE ...] [--fuel N] [--budget N] [--steps N] [--json] [--params
  PARAMS] [--cmos-ops N]`
  (issue #265, slice 1 of #52): `profile`'s two runs, each step given to
  the procedure it runs in; per procedure, its own and inclusive counts,
  the energy figure of its inclusive steps, its tier (A, B or depends on
  η), its closed-form breakeven η* band (`recant_energy::eta_breakeven_of`),
  its erasure sites (`burn` steps by source line) and, for B and depends,
  the source lines that carry its cost.
  `src/analyze.rs` states the attribution, tier and site rules,
  `src/analyze_sites.rs` how a step finds its line, and
  `src/analyze_json.rs` the `--json` schema. Every figure carries its
  parameter set's label; `--lift` needs `--cmos-ops`. `--opt` needs
  `--lift` (`src/profile_opt.rs`); an optimized program's sites name no
  line (`site (no line)`). `--set` sets typed start values by name, as
  `recant run --set` does (not with `--store` or `--lift`).
- `recant diff BASE TARGET [--json | --markdown] [--params PARAMS]
  [--prove] [--opt] [--store W,W,... | --set PATH=VALUE ...] [--fuel N]
  [--budget N] [--steps N]`: compare
  two files or `git` `REV:PATH` revisions on their `// run:` vectors (or
  one all-zero store). `--store` gives one explicit vector for both
  sides; `--set` resolves typed paths on each side's own layout, so a
  refactor that changes the store width or the variable order still
  compares; `--fuel`, `--budget` and `--steps` set the R-MIR and PISA-T
  limits for explicit or discovered vectors; `--opt` optimizes both sides first. The JSON schema
  (`recant.diff.v1`) adds `opt`, `start`, `set` and, when the sides'
  stores differ, `target_store` on a vector.
- `recant cost FILE [--lift FUNC] [--json] [--budgets FILE] [--params
  PARAMS]` (issue #390, slice 1 of #24): each procedure's worst-case
  event counts, inferred from the R-MIR with no run
  (`recant_mir::cost` states the classes and the inference; a procedure
  with no proven bound is unbounded, with its reason), priced in aJ only
  here, labelled by the parameter set; each statement's events as an
  R-NRG-001 note, and the budgets' refusals. `src/cost.rs` states the
  pricing and the `--json` schema, `src/energy_notes.rs` the notes.
  `recant build` refuses an entry point over its budget
  (`config/energy.budgets` at the program's repository root, or
  `--budgets FILE`; a program is named by its path from that root, however
  it is spelled; `src/energy_budget.rs`).
- `recant bindgen FILE --lang LANG [--name NAME] [--opt] [--consts]`:
  host bindings for C99, C++20, Rust, Go, Python 3, TypeScript and
  JavaScript. `--consts` (#1425) also exports the evaluated top-level
  constants in source order (`recant_syntax::const_typed`): scalars, byte
  strings, unit-only enum tags as `u32`, and any nesting of
  multidimensional arrays, tuples and structs of those, as native
  immutable host values (C `static const` arrays and anonymous structs,
  C++ `inline constexpr` `std::array` and generated structs, Rust `pub
  const` arrays, tuples and `Copy` structs, Go inline struct types,
  Python nested tuples and `NamedTuple` classes, TypeScript and
  JavaScript values frozen at every depth with exact `readonly` types).
  Generated constant struct types are distinct from kernel state record
  types, and host-keyword field names fall back to a trailing `_` or
  positional `f0`/`F0` names where needed. Payload enums, empty arrays
  and symbolic values are skipped
  (`src/bindgen_consts.rs` and its `_c`, `_native` and `_script` siblings).
- `recant-energy-lock energy.lock [--check]` writes (checks) the
  repository's `energy.lock` (`src/energy_lock.rs`, from the programs of
  `src/energy_programs.rs`); scripts/generate/all.sh runs it. `recant-energy-lock
  ratchet` is the lock's ratchet: a raise needs a `- RAISE energy PROGRAM
  PROCEDURE (why)` line under `## Energy Intent` in the PR body; the
  playbook's `tools` step `energy-ratchet` runs it.
- `recant-scorecard [--ir FILE.ll] [--params FILE] [--cmos-rv32] [--json] [--out FILE]`
  (issue #52): reproducible Beachhead Crypto & DSP profitability scorecard
  covering all 12 beachhead workloads (`src/scorecard.rs`, `src/scorecard_spec.rs`,
  `src/scorecard_types.rs`, `src/scorecard_md.rs`, `src/scorecard_entry.rs`,
  `src/scorecard_entry_md.rs`, and per entry `src/scorecard_entry_chacha.rs`,
  `src/scorecard_entry_pid.rs`, `src/scorecard_entry_poly.rs`,
  `src/scorecard_entry_aes.rs`),
  pairing measured Baseline A CMOS rows with live RV32IM lift status,
  R-MIR/PISA-T counts, erasure sites, tiers and closed-form `eta*`. A
  slice entry (`crc32::checksum`, #704) is lifted whole at the longest
  Baseline A input's length (`lifted at cap 43`) and profiled summed over
  every Baseline A input (9 + 43 bytes).

Section 2b compiles each whole entry's PISA-T under its verified entry
contract (#795, `profile_lifted::entry_contract`):

```text
every non-argument variable 0, each argument below 2^width,
each slice length below the power of two above its capacity
```

Each call's start store is checked against it (`Compiled::meets`), and
an input past its capacity is refused; the runs go forward only. The
PISA-T totals:

```text
sha256::compress   3 calls  28,485 -> 25,707  M 2.80-3.78x  Tier A
chacha20::block    2 calls   4,886 ->  4,808  M 8.63-13.02x Tier A
crc32::checksum    cap 43    3,046 ->  2,838  Tier A vs crc32_table
pid::PidQ15::step 32 calls  43,648 -> 36,640  M 0.32-0.42x  Tier B
```

`poly1305::mac` (#962) is lifted whole at Baseline A's 34-byte message
(`lifted at cap 34`, compiled under its entry contract from the first):
61,331 PISA-T steps, `M` 0.68-1.54x, depends against the same-algorithm
`poly1305` row (3,602 retired; profitable on all classes above η
0.9336..0.9969).

`aes128::encrypt_block` (#1025) is lifted whole (`expand_key` and its ten
`round`s inlined, each of its 200 S-boxes a call of one `sbox`
procedure) and called once on Baseline A's FIPS-197 Appendix C.1 block:
1,303,223 R-MIR and 11,915,548 PISA-T steps (the scorecard's PISA-T
step limit is 16,000,000), `M` 0.10-0.12x, Tier B against the
same-algorithm `aes128` row (282,683 retired). Whole-entry coverage is
6/12: all 5 Crypto entries and `pid::PidQ15::step`.

`recant profile`, `recant analyze` and the locks keep the plain compile.

With `--opt`, `mir`, `build`, `run` and `profile` first optimize the program
(`src/certify.rs`, over `recant_opt::pipeline`): the e-graph pass
rewrites update operands, then the linear-region pass rewrites the linear
regions. A rewrite is kept
only when neither the R-MIR nor the PISA-T count rises and one falls.
When the pinned Z3 is there (`recant_smt::solver::Z3::from_env`: under
`RECANT_TOOLS`, its SHA-256 and version checked), each kept rewrite must
be proved by the `rewrite` certificate; one that does not prove is
refused, with a line on stderr. Without Z3 the rewrites have only the
passes' sampled check, and stderr says that they are not certified
(`certify::NO_Z3`); the exit code is the same. When the passes leave the
whole module unchanged (a division or remainder that can assert, I/O in a
module that tracks charge, or a module that is not well formed or whose
park-flag check finds a fault), one more line on stderr names the reason
(`certify::SKIP_ASSERT`, `SKIP_IO`, `SKIP_PARK`). `--opt` is off by
default, so the default output stays the program the other certificates
are about (`crates/recant-opt/README.md`, Integration).

## The two engines

- `--engine mir` (the default) runs the R-MIR interpreter with core.bend's
  fuel and iteration budget (`--fuel`, `--budget`, default core.bend's
  `there_back` values, as a run line without `with`). It prints the store,
  or `stop SAssert`, `stop SFuel` or `stop SCheck`.
- `--engine emu` compiles the program and runs it on the emulator from
  program index 0 (forward) or from `main_halt` (backward), for at most
  `--steps` steps. PISA-T has no fuel and no budget, so `--fuel` and
  `--budget` are usage errors here, and `--steps` is one for `mir`. The
  outcome reads as `recant-backend` documents it (its README, Stops): a
  finished run prints the store; a false assertion (`TCome` on the
  condition register) prints `stop SAssert`; any other trap prints
  `trap TRAP` (`TMem`: the call stack passed the data memory); a finish
  with a register, BR or memory word not 0 prints `unclean STORE` (a
  compiler bug, with the exit code of an R-MIR that is not well formed); no stop within the limit prints `limit N`. A run that
  stops with `SFuel` on R-MIR has, on the emulator, the outcome of the
  same run with more fuel.

`--store` must give one word per variable (decimal or `0x` hex, as in run
lines); without it the store is all 0. `--fuel`, `--budget` and `--steps`
are words too. After `--` every argument is a file; `-` is a file named
`-`. `build -o` refuses to write over its input.

Diagnostics go to stderr as `FILE:LINE:COL: ID NAME: MESSAGE`, as
`recant check` writes them. Usage errors, compile errors, file errors and
trap positions go to stderr as `recant: ...`. A closed stdout is a file
error; a closed stderr loses the message, never the exit code.

## Tests

`tests/cli/` and its sibling integration suites (`tests/cli_*/`, sharing helpers
under `tests/common/`) run the real `recant` (`CARGO_BIN_EXE_recant`), with their
temporary files in `CARGO_TARGET_TMPDIR`:

- `examples.rs`: every `// run:` line of `spec/lang/examples`, read with
  `recant_syntax::runs` (the one source of the results), as written and
  with `--opt`. Both engines give
  the stated result forward; a finished line also runs backward from its
  result to its start on both, and with no fuel stops with `SFuel`;
  backward from each line's start the two engines agree. A line that stops with `SFuel` gives on the
  emulator what R-MIR gives with more fuel and budget. `build` output
  assembles in `recant-emu`, `-o` writes the same text, and `mir` prints
  `recant_mir::print` of the lowered program; with `--opt`, of the
  optimized one.
- `profile.rs`: `profile` on every run line of the examples, on lifted
  suite algorithms (their IR made by the lift tests' rustc helper) and on
  a program that calls inside inverted code: each level's classes add up
  to the engine's own step count, measured around a plain run; the
  measurements `src/profile.rs` states for `dot_product.rc` and the
  quarter round; the whole JSON of `dot_product.rc`; the table; the usage
  errors.
- `profile_core.rs`: `profile --core` on `chacha20_block.rc`'s first run
  line: its cycles and the core and restated energy of every row equal
  `recant_core_model`'s `Ledger::of` of the image `recant build` prints,
  run here on a fresh core, and the issue's command with no budget, whose
  R-MIR stop the ledger and standard error state (exit 3); the erased
  words of `burn.rc` and `spec/bench/chacha20_burn.rc` runs against
  `profile --energy`'s R-MIR `burn` count, and their energy at the set's
  `burn` class; the `--params` pick, both refusals of a set and the usage
  errors.
- `analyze.rs`: `analyze` on real programs: the ChaCha quarter round is
  Tier A; sum_loop.rc's loop lines carry its PISA-T cost, with its
  per-line counts at both levels by hand from the source and the
  listing; a callee's own steps against its calls times its code; the
  attribution adds up to `profile`'s totals on every run line of the
  examples and on lifted suite algorithms; the JSON schema.
- `diagnostics.rs`: `check --json` prints exactly the library's JSON for
  real examples with mistakes that give every code of
  `recant_syntax::diag::CODES`, and for the clean examples; the human form
  and the exit codes; `build` and `run` stop at diagnostics, `mir` at
  recant-syntax's. The park-flag codes come from edits of the memory
  examples.
- `examples.rs` also has the examples written to stop with `SParked`
  refused by `check`, `build` and `run` on both engines.
- `opt.rs`: `--opt` without Z3 (the warning, and the sampled rewrites)
  and, `#[ignore]`d, with the pinned Z3: every example's kept rewrites
  prove, and a rewrite with a wrong constant is refused (a linear one and
  an e-graph one).
- `opt_corpus.rs`, `opt_energy.rs`, `opt_energy_pins.rs`,
  `opt_energy_lifted.rs`, `opt_certs.rs` and `opt_certs_z3.rs`: #25's
  measurement. `--opt` (each rewrite kept only when its `rewrite`
  certificate is made, but the candidates the pinned Z3 leaves undecided)
  on every Stdlib v0 kernel of `scoped/` and 21 lifted kernels, each run
  unoptimized and optimized bit-exact forward and backward on R-MIR,
  PISA-T and the core model. Both are priced by `recant_energy::estimate`
  (stage2-10MHz CALIBRATED, stage2-1MHz UNCALIBRATED) and by the core
  model's ledger (clocked and gated) at η 0.90, 0.95, 0.977 and 0.99.
  Optimized is never above unoptimized, and is strictly below wherever
  the run's PISA-T steps drop; the counts and nJ are pinned. Every
  certificate is made and checked in form (Tier 1). Tier 3 proves each
  kept rewrite, each program against its original and its simulation
  certificates in a cold cache, and checks the wrong rewrites' verdicts.
- `lifted_opt.rs`: `--lift --opt` (#344): without Z3, the label and the
  dropped halves on `crc32_step` (52 PISA-T steps as lifted, 17
  optimized), a program with no rewrite run as lifted, `analyze --opt`
  with `--lift` only, and the module that runs under each verdict;
  `#[ignore]`d (needs Z3), a wrong candidate refused and run as lifted,
  and every lifted run of #52's tiers before and after, with the regions
  kept, their methods and each `lift` verdict against the solver's own
  outcome, the table printed and its summary pinned.
- `cost.rs`: the worst cases against measured runs: every example's run
  lines (Tier 1) and seeded runs of every lifted program the lock holds
  (Tier 2), each forward, backward from where it ends and backward from a
  seeded store: each activation within its procedure's worst case, the
  steps equal to the interpreter's meter, and a finished forward one-path
  run exactly at the worst case; the lifted programs that stay bounded.
- `cost_loops.rs` and `cost_recur.rs`: each loop rule's and the recursion
  rule's bound met by runs of the test's own programs (tests/cost), and a
  near miss of each condition refuted by a run; `fib` bounded forward and
  not backward, `rec_in_loop`'s `r` bounded both ways by its inductive
  preservation summary (and its near misses refuted by runs).
- `cost_pisa.rs`: the PISA-T worst case (with operand reads) against the
  core model's counts, each run against its own direction's worst case;
  the operand reads per R-MIR fanout, which no price per fanout can fix.
- `energy_lock.rs`: the ratchet on dot_product.rc edited (a raise refused
  without its line, passed with it; a raise in each class, and one beside
  a lower count; a lowering free; a new or unbounded procedure a raise;
  fenced examples and several sections), and `recant-energy-lock ratchet`
  on a git repository of its own (its base, its body, a base that is not
  a commit).
- `energy_budgets.rs`: budget refusals from `recant build` (each class of
  a line, an unbounded entry point, a path spelled two ways, the budget
  file at the program's root with a warning for a program it does not
  have), and `recant cost --json`'s notes.
- `onnx.rs`: `onnx` on the four committed digits models and their ORT
  records: strict, repeatable JSON, the emitted `.rc` clean under `check`,
  every row through the golden and row 0 on R-MIR; a tampered record's
  misses, and the read, refusal and usage exits.
- `usage.rs`: usage errors, the help text and the exit-code table.
- `tiers.rs`: the workspace's test tiers (scripts/ship/tiers.md), read
  from every crate's sources and from `ci()`: every ignored test is a
  Tier 2 test or in the declared opt-in set. It reads files only; it does
  not run `recant`.

## Open design points

The owner did not decide these. The choices below can be reversed.

1. **Exit codes** are one per kind of outcome (`src/exit.rs`), not the
   0/1/2 of `recant-syntax` and `recant-emu`.
2. **Engine-only flags are errors** for the other engine, rather than being
   ignored.
3. **A store of the wrong width** is a usage error before the run, rather
   than R-MIR's `SCheck` (the emulator would read it silently).
4. **The emulator's default step limit** is `recant_emu::step::DEFAULT_STEPS`,
   shared with the `recant-emu` command line; `--steps` is a word, so at
   most 2^32 - 1.
