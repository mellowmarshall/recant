#![doc = "Short CLI flag descriptions shared by completions and generated man pages."]

pub(crate) fn summary(flag: &str) -> &'static str {
    match flag {
        "--fabric" => "Override all channel links for spatial run or select one fabric for signoff",
        "--pipeline" => "Select a spatial golden pipeline to report",
        "--roundtrip" => "Verify that spatial execution restores the complete input store",
        "--reverse" => "Run the inverse from the supplied spatial end store",
        "--max-events" => "Maximum retained debugger events (default 100000)",
        "--commands" => "Run debugger or REPL commands separated by semicolons or newlines",
        "--script" => "Read debugger or REPL commands from FILE, or - for stdin",
        "--rpc" => "Run newline-delimited JSON-RPC reversible debugging over stdin/stdout (debug)",
        "--agent" => {
            "Scaffold Edition 2027 agent onboarding files (init), or check agent-tooling and SKILL.md/llms.txt sync (doctor)"
        }
        "--load" => "Load an edition 2027 source file into the REPL session",
        "--check" => {
            "Check formatting (fmt), combined lint/format drift (fix), binding drift against --out (bindgen), or doc links and coverage (doc --check) without writing"
        }
        "--doc" => {
            "Run fenced recant or rc doc-tests in comments instead of // run: vectors (test)"
        }
        "--test" => {
            "Check and execute fenced recant or rc doc-tests in documentation comments (doc)"
        }
        "--deny-missing-docs" => {
            "Imply --check and fail when any module or item lacks doc comments (doc)"
        }
        "--save-baseline" => "Write a recant.bench.v1 benchmark baseline JSON snapshot to FILE",
        "--baseline" => {
            "Compare benchmark counts against a saved recant.bench.v1 baseline JSON file"
        }
        "--write" => "Write canonical source formatting in place",
        "--diff" => {
            "Print a unified diff to canonical source formatting (fmt), of binding drift (bindgen --check), of verified lint rewrites (lint), or of combined lint and formatting fixes (fix)"
        }
        "--stdin-filepath" => {
            "Name stdin (-) in fmt diagnostics, diffs and JSON (also lint and check, where it resolves imports), or in the cost report, where it resolves imports and the project, or in mir, where it resolves imports, or in build, where it resolves imports and the project, or in bindgen, where it resolves imports, or in run, where it resolves imports, or in profile, where it resolves imports and the project, or in analyze, where it resolves imports and the project, or in fuzz, where it resolves imports and the project, or in bench, where it resolves imports and the project, or in harness, where it resolves imports and the project, or in debug, where it resolves imports and the project, or in diff, where it names the stdin side and resolves its imports and project, or in doc, where it names the module and resolves its imports, links and project, or in test, where it names the module and resolves its imports, doc-tests and project"
        }
        "--name" => "Override project or binding name prefix",
        "--lang" => {
            "Select target binding language (c, rust, python or py, cpp or c++, go, ts or typescript, js or javascript)"
        }
        "--edition" => "Select the project edition (2026 or 2027)",
        "--template" => {
            "Select the init template (minimal, crypto, dsp, ecc or lib; all but minimal need 2027)"
        }
        "--markdown" => "Emit Markdown tables",
        "--dot" => "Emit Graphviz R-MIR control flow with procedure clusters",
        "--proc" => "Show only the named procedure (main or a procedure)",
        "--stats" => {
            "Count instructions and kinds (mir: per procedure; build: PISA-T families and registers)"
        }
        "--callgraph" => "Show procedure call and uncall edges with counts",
        "--replay" => {
            "Check one comma-separated fuzz store or named { PATH = VALUE, ... } store, without shrinking"
        }
        "--iterations" => "Number of fuzz iterations or timed bench iterations",
        "--warmup" => "Untimed bench iterations before timing (default 3)",
        "--compare-opt" => "Time the baseline and optimized program and require equal results",
        "--fail-on-regression" => "Exit 1 when bench or diff finds a regression",
        "--max-regression-pct" => {
            "Allowed count growth in percent before --fail-on-regression fails (default 0)"
        }
        "--round-trip" => "Run backward after forward and require the start store back",
        "--seed" => "Deterministic PRNG seed for fuzzing",
        "--corpus" => "Replay DIR/*.seed before fuzzing and save a new failure there",
        "--no-shrink" => "Report the raw failing fuzz input without shrinking",
        "--max-attempts" => "Cap fuzz attempts, rejected inputs included (default 128*N+1024)",
        "--max-steps" => "Maximum forward or backward execution steps",
        "--json" => "Emit machine-readable JSON output",
        "--format" => {
            "Select output format (human, json, sarif; test also junit; doc: md, html, both)"
        }
        "--list" => "List the selected test files and vector counts without running them",
        "--fail-fast" | "-x" => "Stop after the first failing file (check or test)",
        "--library" => "Check modules with no main entry point",
        "--prove" => "Prove procedure contracts with Z3",
        "--explain" => "Show counterexamples for refuted contracts",
        "--budgets" => "Check entry points against a budget file",
        "--params" => "Select energy calibration parameter file",
        "--engine" => "Select execution engine",
        "--against" => {
            "bench --engine native: the C99 reference to time against, given the input words as decimal arguments"
        }
        "--filter" => "Select paths containing a substring",
        "--rule" => "Select lint names or codes LINT-001 to LINT-027 (repeatable, comma-separated)",
        "--exclude" => {
            "Exclude lint names or codes LINT-001 to LINT-027 (repeatable, comma-separated)"
        }
        "--fix" => "Apply verified thermodynamic lint rewrites",
        "--vectors" => "Path to golden vector file",
        "--opt" => {
            "Optimize R-MIR before lowering or execution; fuzz and test compare both versions"
        }
        "--opt-pebble" => {
            "mir, build, cgen, run, profile: after --opt, burn a clean ancilla of main in place of its uncompute when the calibrated price picks it and Z3 proves it"
        }
        "--opt-park" => {
            "mir, build, cgen, run, profile: apply Pass 2 idle-register parking with UNCALIBRATED [I] defaults when budgets hold and Z3 proves it"
        }
        "--opt-sched" => {
            "mir, build, cgen, run, profile: apply the Pass 3 reversible R-MIR DAG scheduler (standalone or after --opt / --opt-pebble / --opt-park)"
        }
        "--consts" => "Export evaluated top-level scalar and 1D array constants in bindings",
        "-o" => "Write the output to a file (build: PISA-T assembly; mir: the selected R-MIR form)",
        "--invert" => {
            "Show the inverse R-MIR: main as run --backward runs it, or the --proc procedure as uncall runs it"
        }
        "--emit" => "build: the output form, PISA-T assembly (asm, the default) or native C99 (c)",
        "--msize" => "Data memory size in 32-bit words",
        "--store" => "Initial store words (comma-separated)",
        "--set" => {
            "Set one declared global, field or element by name (PATH=VALUE, repeatable; fuzz pins it)"
        }
        "--named" => {
            "Decode declared globals (run: final store; debug: every status; fuzz: counterexample)"
        }
        "--input" => "Input stream words (comma-separated)",
        "--trace" => "Emit source-mapped execution steps and stop backtraces (mir only)",
        "--trace-limit" => {
            "Maximum retained trace events (positive integer, default 1000; requires --trace)"
        }
        "--backward" => "Run the inverse program backward",
        "--fuel" => "R-MIR interpreter call fuel limit",
        "--budget" => "Limit R-MIR loop iterations or total FIFO words for spatial retiming",
        "--steps" => "PISA-T emulator step limit",
        "--lift" => "Lift named function from an LLVM IR file",
        "--energy" => "Report energy figure against CMOS",
        "--core" => {
            "profile: the cycle-accurate Recant-Core ledger of the PISA-T run, priced at the --params set's clock pick"
        }
        "--cmos-ops" => "Reference CMOS operation count",
        "--cmos-rv32" => "Measure CMOS ops on RV32IM from crate root",
        "--deny-thermodynamic-loss" => "Refuse Tier B procedures with R-NRG-004",
        "--emit-rc" => "Write emitted reversible .rc source to path",
        "--target-arch" => {
            "Select pisa (pisa-t), 2lal (adiabatic-2lal), s2lal (adiabatic-s2lal), optical (optical-mzi), or native (native-host) for cost, netlist or --opt. Only cost accepts all"
        }
        "--multi-arch" => "Rank all four analytical cost models for the same R-MIR module",
        "--charge-audit" => "Classify burns, inventory charge sites and check inversion",
        "--multi-arch-report" => {
            "Compare verified Verilog, 2LAL, S2LAL and optical resources with timing signoff"
        }
        "--signoff" => {
            "Report cross-target equivalence, critical paths and phase loads in Markdown or JSON"
        }
        "--target" => {
            "Select target (bindgen: host, aarch64, x86_64, thumbv7em; netlist: cmos, optical)"
        }
        "--width" => "Netlist word width in bits (1..=32, default 32)",
        "--zero" => "Comma-separated ancilla variables fixed to 0 at start",
        "--top" => "Override top-level Verilog module name",
        "--verify" => "Verify forward and reverse netlist outputs against // run: vectors",
        "--verify-ort" => "Verify model outputs against ONNX Runtime TSV",
        "--row" => "Select ONNX Runtime TSV row index",
        "--out" => "Write generated output to file or directory",
        "--project" => {
            "Also check a project's recant.toml, .rc sources, energy files (budgets, params, energy.lock), test.roots and [dependencies]"
        }
        "--strict" => "Fail on optional tool checks too",
        "--summary" => "Leave out per-statement R-NRG-001 notes (cost)",
        "--zero-burn" => {
            "Refuse each selected procedure that erases bits or is unbounded (cost), any BURN (build, bindgen), any R-MIR burn or unburn in the module or the selected procedure body (mir), or in the module before it runs (run, fuzz, bench), is traced (debug) or is counted (profile, analyze), or in TARGET before measuring (diff), fail each file or doc-test whose R-MIR burns or unburns (test), or each such doc-test (doc --test), or report each burn or unburn as R-NRG-003 (check), or reject a candidate that holds one (harness)"
        }
        "--no-cache" => {
            "Bypass .recant/store incremental cache reads and writes (check, lint, test)"
        }
        "--fast" => {
            "Skip slow proof and heavy optimization passes during rapid iteration (check, test)"
        }
        "--affected" => {
            "Skip test files whose transitive content digest is already recorded as PASS in .recant/store (test)"
        }
        "--trace-phases" => {
            "Emit structured JSON phase timing records (lex, parse, check, mir, total, cache_hit) to stderr (check, test)"
        }
        _ => "Command option",
    }
}
