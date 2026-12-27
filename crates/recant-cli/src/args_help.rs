//! CLI usage text (`recant --help`).

use crate::args_check::USAGE as CHECK_USAGE;
use crate::args_fix::USAGE as FIX_USAGE;
use crate::args_harness::USAGE as HARNESS_USAGE;
use crate::args_lint::USAGE as LINT_USAGE;
use crate::args_netlist::USAGE as NETLIST_USAGE;
use crate::args_test::USAGE as TEST_USAGE;
use crate::bench::args::USAGE as BENCH_USAGE;
use crate::completions::USAGE as COMPLETIONS_USAGE;
use crate::doc::USAGE as DOC_USAGE;
use crate::man::USAGE as MAN_USAGE;
use crate::repl::args::USAGE as REPL_USAGE;
use crate::spatial::args::USAGE as SPATIAL_USAGE;
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::DEFAULT_PATH;

/// The synopsis and flags (`exit::help` adds the exit codes).
pub fn usage() -> String {
    format!(
        "usage:
  recant fmt FILE.rc|- [--stdin-filepath PATH]
  recant fmt --check|--write|--diff [--json] [--stdin-filepath PATH] [PATH...]
  recant init [DIR] [--name NAME] [--edition 2026|2027] [--template minimal|crypto|dsp|ecc|lib] [--agent] [--json]
{CHECK_USAGE}{TEST_USAGE}{LINT_USAGE}{FIX_USAGE}{DOC_USAGE}  recant harness CANDIDATE.rc --vectors VECTORS.txt --budgets BUDGETS.txt [--params PARAMS]
                 [--prove] [--json] [--zero-burn] [--stdin-filepath PATH] (input: CANDIDATE.rc|-)
  recant laws [--json]
  recant editions [--json]
  recant targets [--json]
  recant doctor [--json] [--project DIR] [--strict] [--agent]
  recant mir FILE.rc [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--dot | --json] [--proc NAME] [--stats | --callgraph]
                 [--invert] [--zero-burn] [-o OUT]
                 [--stdin-filepath PATH] (input: FILE.rc|-)
  recant bindgen FILE.rc --lang c|rust|python|py|cpp|c++|go|ts|typescript|js|javascript [--target host|aarch64|x86_64|thumbv7em]
                 [--out FILE] [--name PREFIX] [--opt] [--consts] [--check [--diff]] [--json] [--zero-burn]
                 [--stdin-filepath PATH] (input: FILE.rc|-)
  recant build FILE.rc [-o OUT] [--emit asm|c] [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--msize N] [--budgets FILE]
                   [--target-arch ARCH] [--stats] [--json] [--zero-burn] [--stdin-filepath PATH] (input: FILE.rc|-)
  recant cgen FILE.rc|- [-o OUT] [--opt [--target-arch ARCH] [--opt-pebble]] [--opt-park] [--opt-sched]
                   [--budgets FILE] [--stdin-filepath PATH]
  recant run FILE.rc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--backward]
                     [--engine mir|emu|both|native] [--fuel N] [--budget N] [--steps N] [--opt [--opt-pebble]] [--opt-park] [--opt-sched]
                     [--target-arch ARCH] [--trace [--trace-limit N]] [--round-trip] [--json] [--named] [--zero-burn]
                     [--stdin-filepath PATH] (input: FILE.rc|-)
  recant debug FILE.rc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--backward]
                       [--fuel N] [--budget N] [--opt] [--max-events N]
                       [--script FILE | --commands CMDS] [--json] [--named] [--zero-burn]
                       [--rpc] [--stdin-filepath PATH] (input: FILE.rc|-)
  recant profile FILE [--lift FUNC] [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...]
                      [--fuel N] [--budget N]
                      [--steps N] [--opt [--opt-pebble]] [--opt-park] [--opt-sched] [--json]
                      [--energy [--params PARAMS] [--cmos-ops N | --cmos-rv32 CRATE.rs]]
                      [--core [--params PARAMS]]
                      [--zero-burn] [--stdin-filepath PATH] (input: FILE|-)
  recant analyze FILE [--lift FUNC [--opt]] [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...]
                      [--fuel N] [--budget N]
                      [--steps N] [--json] [--params PARAMS]
                      [--cmos-ops N | --cmos-rv32 CRATE.rs] [--deny-thermodynamic-loss]
                      [--zero-burn] [--stdin-filepath PATH] (input: FILE|-)
  recant diff BASE TARGET [--json | --markdown] [--params PARAMS] [--prove] [--opt]
                          [--store W,W,... | --set PATH=VALUE ...] [--fuel N] [--budget N] [--steps N]
                          [--fail-on-regression [--max-regression-pct PCT]] [--zero-burn]
                          [--stdin-filepath PATH] (BASE or TARGET may be -)
  recant cost FILE [--lift FUNC] [--json | --markdown] [--budgets FILE] [--params PARAMS]
                   [--opt] [--proc NAME] [--summary] [--zero-burn]
                   [--target-arch ARCH|all | --multi-arch] [--charge-audit]
                   [--stdin-filepath PATH] (input: FILE|-)
{NETLIST_USAGE}  recant onnx FILE.onnx [--json] [--emit-rc OUT.rc] [--verify-ort RECORD.tsv [--row N]]
  recant fuzz FILE.rc [--iterations N] [--seed S] [--engine mir|emu|both] [--max-steps K] [--opt]
                     [--set PATH=VALUE ... | --replay W,W,... | --replay '{{ PATH = VALUE, ... }}']
                     [--corpus DIR] [--no-shrink] [--max-attempts N] [--named] [--json] [--zero-burn]
                     [--stdin-filepath PATH] (input: FILE.rc|-)
{BENCH_USAGE}{SPATIAL_USAGE}{REPL_USAGE}{COMPLETIONS_USAGE}{MAN_USAGE}  recant --help

  After `--` every argument is a path; `fmt` reads stdin for `-`.
  debug      reversible trace session; default max-events is 100000. Type help for commands.
             --commands splits on semicolons or newlines; --script FILE reads one command
             per line (`-` is stdin); --json emits NDJSON; --rpc speaks newline-delimited
             JSON-RPC requests/responses on stdin/stdout (step, step_back/rstep, continue,
             reverse_continue, breakpoint_set, breakpoint_clear, state, diff, watch, audit,
             quit) with zero ANSI codes or prompt noise. - reads the program from stdin
             (requires --commands or --script FILE), after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics, refusals, locations and JSON
             and resolves its imports and project from PATH's directory.
  Other commands treat `-` as a file named `-`.
  lint       --rule selects rules; --exclude removes them from reports and fixes.
             Both flags accept repeated lists of names or LINT-001 through LINT-027.
  fmt        print canonical source; --check lists drift; --write updates changed files.
             Directories recurse over .rc files, excluding hidden directories and target.
             With no paths, --check and --write use project roots or the current directory.
             The path - reads stdin; --write does not accept stdin.
             --diff prints unified diffs (3 context lines); --check and --diff exit 1 on drift.
             --json prints one recant.fmt.v1 object with --check, --write or --diff.
             --stdin-filepath PATH names stdin in diagnostics, --check, diffs and JSON.
  init       write recant.toml, src/ and tests/ in DIR (default .); existing files are never replaced
             --template minimal (default) uses edition 2026 unless --edition 2027;
             crypto, dsp and ecc import std/crypto.rc, std/transform.rc or std/ecc.rc;
             lib writes src/lib.rc, src/main.rc and tests/roundtrip.rc. These four need edition 2027.
             --agent defaults to edition 2027 and writes AGENTS.md, SKILL.md, and tests/starter.rc
             (unless the template already includes tests/).
             --json prints the recant.init.v1 object with the sorted files written
  Projects use recant.toml for package imports, test roots and energy defaults.
  std/ imports use RECANT_STDLIB, scoped examples above the source, or the compiler checkout.
  Paths in recant.toml are relative to that file. Explicit options override project defaults.

  check      parse and check; diagnostics to stderr as FILE:LINE:COL: ID NAME: MESSAGE
  --json     instead, the diagnostics as recant-syntax's JSON array on stdout ([] when clean),
             each with its fix hint and laws; with --prove or --budgets, one verdict object
             (src/check_gate.rs states it); the exit is 0 only when every check passes
  --prove    check: prove each procedure's requires/ensures contract by the spec certificate with
             the pinned Z3 (RECANT_TOOLS); no Z3, or a contract refuted or undecided, fails the check
             (src/check_prove.rs states the run each claim is for)
  --explain  check: show the counterexample for a refuted contract. Requires --prove.
  --deny-thermodynamic-loss analyze: put every procedure under #[deny(thermodynamic_loss)]: a
             procedure that is Tier B at PISA-T on the run (M below 1 at every eta of the set) is
             refused with R-NRG-004, its M, eta* and erasure and costliest lines (exit 1);
             check honors the attribute on each run line (src/analyze_deny.rs states the gate)
{HARNESS_USAGE}  laws       the built-in laws L1 to L12, their status, passes and codes (--json: spec/lang/laws.json)
  editions   the supported language editions and the default edition
  targets    list target architectures, aliases, phases, commands and provenance.
             --json emits recant.targets.v1. RTWO is a physical preset only.
  mir        print the program's R-MIR; --dot emits Graphviz procedure clusters and call edges.
             --json emits vars, memory size, summary counts, main and procedure blocks.
             --proc NAME shows one procedure (--json: its summary and proc); --stats counts
             instruction kinds per procedure; --callgraph lists call and uncall edges.
             --invert shows the inverse (after --opt): main as run --backward runs it, or the
             --proc procedure as uncall runs it; --zero-burn refuses a burn or unburn in the
             selected scope before any output (exit 1); -o OUT writes the output to OUT.
             - reads the one source from stdin, after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics and refusals and resolves
             its imports from PATH's directory
  bindgen    generate C99, C++20, Go, Rust, Python, TypeScript or JavaScript host bindings
             in source order. State also holds recant_slots and recant_flags (0 live,
             1 parked, 2 NullZero). Stops leave state unchanged. Calls and loops run
             without interpreter fuel limits. File-relative, std/, and recant.toml
             imports are supported. Recursion and I/O horizons are refused. --opt
             applies the verified R-MIR optimizer first. --consts also exports
             top-level scalar, 1D array and byte string constants. --check compares
             the bindings with the --out FILE and writes nothing (exit 1 on drift).
             - reads the one source from stdin, after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics, refusals and --json
             and resolves its imports from PATH's directory
  build      print the PISA-T assembly, or write it to OUT.s with -o
             --stats: instruction, variable, register, spill and PISA-T family counts
             (stderr when the assembly goes to stdout, else stdout); --json: one
             recant.build.v1 object on stdout (src/build_stats.rs states it; asm is null
             with -o); --zero-burn: refuse a program with a BURN instruction before any
             output (exit 1); - reads the one source from stdin, after -- it is a file
             named -; --stdin-filepath PATH names stdin in diagnostics, --stats and --json
             and resolves its imports and project from PATH's directory
             --emit c: write native C99 instead (src/cgen_cmd.rs), whose main takes
             --store, --input and --backward and prints the run line recant run prints
  --budgets F build, cost, check: the entry-point budgets (default config/energy.budgets at the program's
             repository root, the nearest directory above it that holds one; programs are named
             by their path from that root; src/energy_budget.rs states the format); an entry point over
             its budget, or with a budget and no worst case, is refused (exit 1, R-NRG codes);
             check: F is required, and the verdict names each budgeted entry point
  --msize N  build: the data memory's size, words 0 .. N, below the frame and stack;
             with none, a program that uses the data memory takes the size of its declared
             arrays (a smaller N is refused), else must give it (recant-backend README, The data memory);
             run --engine emu takes it from --store
  run        run main and print the result as a run line writes it: the final store
             [w0, w1, ...], or `stop REASON`; on the emulator also `trap TRAP`,
             `unclean [w0, ...]` or `limit N`. Emitted words follow as `out [w0, ...]`.
             --round-trip runs forward, then backward from the final store with no input, and
             prints `roundtrip: ok` or `roundtrip: failed (REASON)`; --engine both runs mir and
             emu and prints `engines: match` or `engines: diverge (REASON)`. Either exits 1 on a
             failure; with --json, one recant.run.v1 object. Neither takes --trace;
             --round-trip does not take --backward. --zero-burn refuses a lowered (after --opt)
             module with a burn or unburn before it runs. - reads the one source from stdin,
             after -- it is a file named -; --stdin-filepath PATH names stdin in diagnostics
             and refusals and resolves its imports from PATH's directory.
  fuzz       test deterministic inputs (default 256, seed 0x524543414E540001, engine both).
             Keep scope slots zero; filter requires, then check ensures and reverse execution.
             --max-steps is a hard bound per engine run (default 100000); raw memory size
             comes from the first // run: line. Rejected inputs stop at 128*iterations+1024 attempts.
             --opt compares original and optimized execution on each selected engine.
             --zero-burn fails (property zero_burn) before any input runs when the lowered
             (after --opt) module has a burn or unburn.
             --replay checks exactly one store (variables then memory), without shrinking;
             invalid requires or nonzero scope slots fail. JSON includes opt and replay.
             --replay '{{ PATH = VALUE, ... }}' names the store; unnamed words are 0.
             Typed globals get typed inputs: bool 0 or 1, u8/i8/u16/i16 in range, u64/i64
             as full 64-bit pairs; shrinking keeps each value in its type.
             --set PATH=VALUE (repeatable, not with --replay) pins a value in every input.
             --named adds the decoded counterexample (named_input; JSON failure.named_input).
             --corpus DIR replays DIR/*.seed (one comma-separated store each, # comments)
             in name order first; a new failure is saved as DIR/fail-HASH.seed.
             --no-shrink keeps the raw failing input. --max-attempts N replaces the attempt cap.
             --corpus, --no-shrink and --max-attempts do not take --replay.
             - reads the one source from stdin, after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics, refusals and replay commands
             and resolves its imports and project from PATH's directory.
  bench      verify one run, then time --warmup (default 3) untimed and --iterations (default 20)
             timed runs per engine (default mir); --round-trip also runs backward to the start;
             --opt times the optimized program; --compare-opt times both and requires equal
             stores and output. A stop or mismatch exits 1. --json schema is recant.bench.v1.
             --save-baseline FILE writes that snapshot; --baseline FILE compares counts with
             one; --fail-on-regression (or --max-regression-pct PCT) exits 1 when a count
             grows. Latency is never gated. - reads the one source from stdin, after -- it is
             a file named -; --stdin-filepath PATH names stdin in diagnostics, refusals,
             reports and JSON and resolves its imports and project from PATH's directory.
             --engine native times the native build instead, in CPU time (user plus system of
             the process) and wall time; --against REF.c also builds and times a C99
             reference, run with the input words as decimal arguments, alternating with the
             native runs, whose one `out [w, ...]` line must equal the program's output, and
             reports native/C for both; --json schema is recant.bench.native.v2. A missing
             REF.c exits 7 and a REF.c cc refuses exits 6.
  repl       edition 2027 scratchpad: evaluate constant expressions, add definitions (kept
             only when the session still checks), :set typed paths in the live store,
             :state, :run and :back statements on R-MIR, :mir, :cost, :load, :save,
             :fmt, :opt, :lint, :undo. Reads --script FILE (`-` is stdin), --commands (split
             at top-level `;` or newline) or stdin; --json prints one JSON object per line.
  profile    run main forward on both engines and count each step by class at R-MIR
             and PISA-T level, with u, the burn fraction, the spills and ancillas
             (crates/recant-cli/src/profile.rs defines each; src/profile_json.rs
             states the --json schema). --zero-burn refuses a lowered (after --opt) or
             lifted program with a burn or unburn before either run (exit 1, no output).
             - reads the one source from stdin, after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics, refusals, tables and --json
             and resolves its imports and project from PATH's directory
  analyze    profile's runs, each step given to the procedure it runs in: per procedure,
             the energy figure of its steps with its callees', its tier (A: pays over the
             parameters' ranges, B: never, or depends on eta) and, for B and depends, the
             source lines that carry its cost; labelled by the parameter set (CALIBRATED where the
             gate is closed at its pick, else UNCALIBRATED; with its [I] inputs either way; src/analyze.rs states the rules,
             src/analyze_json.rs the --json schema). --zero-burn: as profile's;
             - reads the one source from stdin, after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics, refusals, tables and --json
             and resolves its imports and project from PATH's directory
  diff       compare BASE and TARGET (files or git REV:PATH) on the // run: vectors (else all 0):
             --store gives one explicit vector for both sides; --opt optimizes both
             (recant-opt, as run --opt) before measuring; JSON schema recant.diff.v1
             --fail-on-regression exits 1 when TARGET stops more runs, loses a cost bound,
             degrades a tier, loses a proof, starts erasing bits, or grows erased bits,
             steps or PISA-T words by more than --max-regression-pct PCT (default 0);
             --zero-burn refuses a TARGET whose R-MIR (after --opt) has a burn or unburn
             instruction, before measuring or proving (exit 1); BASE may burn;
             - reads BASE or TARGET (at most one) from stdin, after -- it is a file named -;
             --stdin-filepath PATH names stdin in diagnostics, refusals, reports and JSON
             and resolves its imports and project from PATH's directory
  cost       each procedure's worst-case event counts, inferred from the R-MIR with no run
             (crates/recant-mir/src/cost.rs states the classes; unbounded, with the reason, where
             no bound is proven), priced in aJ by the parameter set and labelled by it
             (CALIBRATED where the gate is closed at its pick, else UNCALIBRATED), each statement's
             events as R-NRG-001 notes
             and the budgets' refusals (src/cost.rs states the --json schema); --markdown: a
             GitHub-Flavored Markdown report; --opt: the R-MIR optimized first (recant-opt; sites
             are R-MIR places, not lines); --proc NAME: that procedure only (its budgets too);
             --summary: no R-NRG-001 notes; --zero-burn: each selected procedure must be
             bounded and erase no bit (R-NRG-002, R-NRG-003, exit 1); - reads the one
             source from stdin, after -- it is a file named -; --stdin-filepath PATH names
             stdin in the report and resolves its imports and project from PATH's directory
             --target-arch ranks analytical projections in model units. Use all or
             --multi-arch to compare four models on one module. --charge-audit lists
             park, wake and burn sites, classification and inversion. Both reports
             cover the whole module and exclude --proc. ChargeFault exits 1.
  netlist    emit a tool-free reversible hardware netlist: --target cmos (default) writes
             scheduled 2LAL structural Verilog (recant.netlist.v1); --target optical synthesizes
             a Clements rectangular MZI mesh with silicon-photonics loss metrics and unitary
             forward/reverse verification (recant.netlist.optical.v1)
             --target-arch selects 2lal (Verilog), s2lal (eight-clock SPICE) or optical.
             S2LAL uses an uncalibrated 1 V, 1 MHz verification deck, two cycles at 1 ns.
             pisa and native with --opt tune the Verilog input. Use --signoff or
             --multi-arch-report for equivalence, resources and phase loads across
             eligible targets in Markdown (default) or JSON. A failed check exits 1.
             These reports reject --target and require --opt with --target-arch.
  onnx       import a QDQ-quantized ONNX model (recant-onnx): its input and output quantization,
             its stages, ROM and store, and its R-MIR checked well formed; --json: one object
             (src/onnx_json.rs states the schema); exit 1 when a check against the record fails
  --emit-rc P onnx: write the emitted reversible .rc source to P, after it parses, checks and
             lowers to well-formed R-MIR
  --verify-ort R onnx: R is an ONNX Runtime record (crates/recant-onnx/data/*_ort.tsv): the golden
             on every row against ORT's int8 tensors and float outputs, bit for bit; and row N
             (--row N, the data row from 0, default 0) run on R-MIR forward, then backward to
             its start store, with every hidden and scratch word 0 and parked NullZero
  --lift F   profile, analyze, cost: FILE is LLVM IR and F a function in it, lifted by
             recant-lift; --store then gives F's arguments; with --opt, optimized under the
             lifter's entry contract and proved by the lift or lift-mem-opt certificate, a whole run with no
             compute/uncompute halves (u = 0; src/profile_opt.rs states it); its label says
             whether it was proved, refused (run as lifted) or, without Z3, not certified
  --json     profile: the profile as JSON
  --energy   profile: instead, the energy figure against CMOS from the counts, per eta, as
             low-high ranges, labelled by the parameter set, with the tags that carry it (crates/recant-energy
             states the model; src/profile_energy.rs the --json schema)
  --core     profile: instead, the cycle-accurate Recant-Core ledger of the PISA-T run, run on
             recant-core-model in lockstep with the emulator there and back: cycles, energy by
             stage and by class at each eta with all contexts held and with idle contexts stopped
             (#301), the tank and the erased words (word-granular: 32 bits a nonzero word burned,
             an upper bound), priced at the clock pick and corner of the --params stage-2 set, with both
             runs' outcomes (src/profile_core.rs states it; src/profile_core_json.rs the --json
             schema). It prints when the PISA-T run finishes; the exit is profile's, so an R-MIR
             stop (raise --fuel or --budget) gives 3 with the ledger and a note on stderr
  --params P --energy, --core, analyze, cost, check --budgets or #[deny(thermodynamic_loss)]: the parameter set file (default {DEFAULT_PATH}: the stage-2
             set at the 10 MHz pick, CALIBRATED with the gate closed; crates/recant-energy/params/stage2_1mhz.params
             is the 1 MHz pick, UNCALIBRATED with the gate open; stage2_10mhz_ss125.params and
             stage2_10mhz_ff_m40.params are the 10 MHz pick at SS 125 °C and at FF -40 °C, UNCALIBRATED
             with the gate open, their eta, r, memory and E_CMOS TT values [I])
  --cmos-ops N --energy, analyze: the CMOS program's operation count (default: the forward count
             of each level; analyze: main's); with --lift, this or --cmos-rv32 is required:
             a lifted forward count is not the CMOS count
  --cmos-rv32 C --energy, analyze, with --lift: N_CMOS measured, the instructions F retires
             on RV32IM (Baseline A's PicoRV32 in Icarus Verilog), F built from the crate root
             C.rs that FILE was made from (crates/recant-baseline/src/kernel.rs states the
             method and its limits); a function it cannot count is refused, with no figure
  --store    the start store, one word (decimal or 0x hex) per variable (default all 0);
             a program that uses the data memory may add its words: W,W m W,W; with
             declared arrays, left-out trailing memory words are 0
  --set PATH=VALUE  run, debug, bench, profile, analyze, diff (not with --store or --lift): set one declared
             global, struct or tuple field, or array element by name (x, p.x, t.0, grid[1][2],
             pts[1].x) to a value checked against its declared type (bool: true, false, 0 or 1;
             integers: decimal or 0x hex; u64 and i64 fill their low and high words); repeatable,
             the last value for a path wins; every other word starts at 0;
             diff resolves it on BASE and TARGET separately (one vector per side, no // run:)
  --named    run: after the run report, print each declared global as `name = value` in source
             order (`(no globals)` when there are none); with --json, a `named` object;
             debug: add the decoded globals to each status, or `named` to each JSON record
  --input    input stream words (decimal or 0x hex), in read order
  --trace    run: source-mapped steps, changes, and stop backtrace; requires --engine mir
  --trace-limit N  retain at most N events (positive integer, default 1000); requires --trace
             Execution continues after the event cap; the report gives total steps and truncation.
  --json     run: structured final store or stop, on mir or emu; trace events when --trace is set
  --backward run the inverse program (from a final store back to the start)
  --engine   mir: the R-MIR interpreter (default); emu: the compiled program on recant-emu
             (run: both compares the two engines); native (run, test, bench): the program's C99
             (build --emit c) built once with the host cc into a cache in the temp directory
  --fuel N   R-MIR only (run --engine mir, profile, analyze, diff): core.bend fuel (default {DEFAULT_FUEL})
  --budget N R-MIR only (run --engine mir, profile, analyze, diff): core.bend iteration budget (default {DEFAULT_BUDGET})
  --steps N  emulator only (run --engine emu, profile, analyze, diff): the step limit, a word (default {DEFAULT_STEPS})
  --target-arch ARCH  pisa (pisa-t), 2lal (adiabatic-2lal), s2lal (adiabatic-s2lal),
             optical (optical-mzi) or native (native-host). With --opt, select the
             extraction model and verify bounded samples in both directions. 2lal
             and s2lal share a model. run, build and cgen require --opt with this flag.
             cgen is build --emit c. The execution engine stays as selected.
  --opt      mir, build, cgen, run, cost, netlist, profile, diff (analyze: with --lift, above): first optimize the R-MIR (recant-opt: update operands by
             e-graph, then linear regions). With the default model each rewrite is kept only when neither the
             R-MIR nor the PISA-T count rises and one falls;
             with the pinned Z3 (RECANT_TOOLS) each kept rewrite must be proved by the
             rewrite certificate, else it is refused; without Z3 the rewrites are only
             checked by sampling, and a warning on stderr says they are not certified
  --opt-pebble mir, build, run, profile (needs --opt; profile: not with --lift): after the
             --opt passes, the calibrated recant/burn pebbler (recant-opt Pass 2): in main, a
             word that main's entry contract makes 0 (its scope slots and each `requires x == 0`
             on main) and that an uncall or an update chain brings back to 0 may be burned in
             place of that uncompute, priced by the --params set (profile) or recant.toml's
             [energy].params (default: the CALIBRATED set above; an UNCALIBRATED set is
             refused) and kept only when every eta and both ends of the set's range make the
             same choice, every declared budget still holds, and the pinned Z3 proves its
             pebble certificate within a bounded resource limit. Without Z3 nothing is burned,
             and a warning on stderr says why. A burned program assumes main's entry contract:
             run and profile refuse a start store that breaks it (exit 2), and a program that
             build writes is right only from starts that meet it. It trades the backward run
             for energy: a burned program's --backward and --round-trip stop with SHorizon
  --opt-park mir, build, run, profile (standalone or after --opt / --opt-pebble; profile: not with --lift):
             apply the opt-in Pass 2 break-even idle-register parking pass (recant-opt) over
             idle spans in main using ParkPrice::default() (UNCALIBRATED [I], peak > 8 steps,
             NullZero > 4 steps; pending #19 per-register switch calibration). Kept only when
             every declared budget (including parks) still holds and the pinned Z3 proves its
             pebble forward-equivalence certificate within a bounded resource limit; without Z3
             or on loops, faults or budget breaches, emits a warning on stderr and leaves the
             module unchanged. Peak park/wake keeps forward and backward runs exact; NullZero
             parkz/wakez assumes main's entry contract on forward runs (run and profile refuse
             breaking starts, exit 2) and can stop with SNull on arbitrary --backward states
  --opt-sched mir, build, run, profile (standalone or after --opt / --opt-pebble / --opt-park; profile: not with --lift):
             apply the opt-in Pass 3 reversible R-MIR DAG scheduler (recant-opt) over barrier-free
             segments (respecting I/O and burn flags, exact callee footprints, and assertion-only
             guard diamonds) for Invariant-9 dual-issue pairing and tank capacitance spreading.
             Needs no Z3 and keeps forward and backward runs exact; emits a warning on stderr and
             leaves the module unchanged when an expression can assert (division/remainder) or when
             well-formedness or park checking fails
"
    )
}
