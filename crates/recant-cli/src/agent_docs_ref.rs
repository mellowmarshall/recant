#![doc = "Compact Edition 2027 and 2028 syntax, reversibility, and debug-RPC reference sections for agent onboarding."]

use crate::args_flags::COMMANDS;
use crate::lint::Rule;
use recant_ast::diag::CODES;
use recant_syntax::laws::LAWS;
use std::fmt::Write;
use std::fs;
use std::path::Path;

const PROJECT_MARKER: &str = "recant-agent-onboarding-v1";

pub(crate) fn render_project_agents_md(project_name: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "<!-- {PROJECT_MARKER} -->");
    let _ = writeln!(out, "# {project_name} — Agent Instructions\n");
    out.push_str("This is an Edition 2027 Recant project. Read `SKILL.md` for syntax, CLI subcommands, diagnostic families, lint rules, and reversible debugging RPC.\n\n");
    out.push_str("## Required Verification Loop\n\n```sh\n");
    out.push_str("recant check --json\n");
    out.push_str("recant test --engine both --opt --json\n");
    out.push_str("recant fix --check --json\n");
    out.push_str("recant doctor --project . --agent --json\n");
    out.push_str("```\n\n");
    out.push_str("## Editing Rules\n\n");
    out.push_str("- Keep `edition \"2027\"` at the top of every `.rc` module.\n");
    out.push_str("- Use reversible updates (`+=`, `-=`, `^=`, `rotl=`, `rotr=`, `<=>`), `with { let ... } { ... }` for scratch values, and `#[budget(erased_bits <= 0)]` for zero-burn kernels.\n");
    out.push_str("- Run `recant fix` after edits to apply verified lint rewrites and canonical formatting in one pass.\n");
    out.push_str("- Use `recant debug <file.rc> --rpc` for deterministic JSON-RPC forward/backward stepping, diffs, watches, and reversibility audits.\n");
    out
}

pub(crate) fn render_project_skill_md(project_name: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "<!-- {PROJECT_MARKER} -->");
    let _ = writeln!(out, "# {project_name} — Recant Skill Reference\n");
    out.push_str(EDITION_2027_SYNTAX);
    out.push('\n');
    out.push_str(DEBUG_RPC_SPEC);
    out.push_str("\n## Live CLI Subcommands\n\n");
    let names: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
    let _ = writeln!(out, "`{}`", names.join("`, `"));
    write_target_arch(&mut out);
    let families = crate::agent_docs::diagnostic_families();
    let family_tags: Vec<String> = families
        .iter()
        .map(|k| format!("`R-{}`", k.tag()))
        .collect();
    let _ = writeln!(
        out,
        "\n## Live Tables Summary\n\n- Diagnostic codes: {} across {} families ({}).",
        CODES.len(),
        families.len(),
        family_tags.join(", "),
    );
    let first_lint = Rule::ALL.first().map_or("LINT-001", |r| r.fields().0);
    let last_lint = Rule::ALL.last().map_or("LINT-027", |r| r.fields().0);
    let _ = writeln!(
        out,
        "- Lint rules: {} (`{first_lint}`..`{last_lint}`).",
        Rule::ALL.len()
    );
    let _ = writeln!(out, "- Laws: `L1`..`L{}`.\n", LAWS.len());
    out
}

pub(crate) fn check_project_docs(project_dir: &Path) -> Result<String, (bool, String)> {
    let agents_path = project_dir.join("AGENTS.md");
    let skill_path = project_dir.join("SKILL.md");
    let mut missing = Vec::new();
    for (name, path) in [("AGENTS.md", &agents_path), ("SKILL.md", &skill_path)] {
        if !path.is_file() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        return Err((true, format!("missing {}", missing.join(", "))));
    }
    let agents = fs::read_to_string(&agents_path)
        .map_err(|e| (false, format!("{}: {e}", agents_path.display())))?;
    let skill = fs::read_to_string(&skill_path)
        .map_err(|e| (false, format!("{}: {e}", skill_path.display())))?;
    if agents.trim().is_empty() || skill.trim().is_empty() {
        return Err((false, "AGENTS.md or SKILL.md is empty".into()));
    }
    for required in ["recant check", "recant test", "recant fix", "recant debug"] {
        if !agents.contains(required) && !skill.contains(required) {
            return Err((false, format!("project agent docs omit `{required}`")));
        }
    }
    if !skill.contains("edition \"2027\"") || !skill.contains("--rpc") {
        return Err((
            false,
            "project SKILL.md is missing Edition 2027 or --rpc reference".into(),
        ));
    }
    Ok(format!(
        "AGENTS.md + SKILL.md ({} cmds, {} lints)",
        COMMANDS.len(),
        Rule::ALL.len()
    ))
}

pub(crate) const CAPABILITIES: &str = "\
## Edition 2027 and workspace capabilities

- Rotate and swap reversible `simd<T, N>` lanes. Use `qmul` for rounded `q16` or `q32` products, and `law` and `proof` blocks for reversible checks. The self-hosted compiler lowers these constructs to C.
- Export with `pub`, declare effects with `needs` and `fails`, and specialize `<T>` generics and static `trait`/`impl` methods at compile time.

### Rust workspace libraries and examples

- `recant-engine` runs heterogeneous GALS systems with 2LAL and photonic islands connected by WDM links.
- `recant-sim` uses closed-ring RTWO losses, leakage and optical tuning to estimate junction temperature in 3D electro-thermal co-simulation (`[I] UNCALIBRATED`).
- `recant-energy` sweeps energy across process, voltage and temperature corners. It reports PVT yield and Sobol sensitivity estimates (`[I] UNCALIBRATED`).
- `recant-layout` places multiple islands and routes WDM buses. Use `check_co_drc` to check full-die clock and WDM clearances and `FullDie::spice` to export distributed clock RC networks.
- `recant-netlist` compares original and phase-balanced schedules at signoff and emits Verilog and SPICE simulation inputs.
- `recant-viz` renders SVG charts for the multi-architecture dashboard. Use `render_sobol_tornado_svg` to plot PVT sensitivity.
- `recant-onnx` lowers parked-weight TCN stream classifiers and RevTransformer stacks.
- The `recant-emu` Rust library renders call-stack flamegraphs with `StackProfile::to_flamegraph_svg`.
- The `native_bench` example in `recant-workloads` uses handwritten C as the `1.0x` baseline for C99 benchmarks.

### Recant CLI

- Use `recant targets [--json]` to find valid `--target-arch` values for `recant cost` and `recant netlist`. For `recant run`, `recant build` and `recant cgen`, use `--target-arch` with `--opt`.
- Use `recant bench FILE.rc --engine native --against REF.c` to compare a native build with a C99 reference.

";

pub(crate) const EDITION_2028_SPATIAL: &str = r#"## Edition 2028 spatial programs

Start a spatial module with `edition "2028"`. See `spec/lang/ed2028/pipeline_2stage.rc`.

- Use `region <Name> [at <arch>] { ... }` for local state and procedures. The default is `pisa`. Other targets are `2lal`, `s2lal`, `rtwo`, `optical`, and `native`.
- Declare `channel <name>: Stream<T, N> from <Src> to <Dst> [via <link>]`. Use a positive capacity and one producer and consumer. Links are `wire` (default), `hybrid_bond`, `serdes`, and `wdm`.
- `send samples, x` moves a public word and clears `x`. `recv samples, y` moves the oldest word into a zero destination. Schedule calls such as `cant Producer::emit()` in `fn main()`. Keep each FIFO within capacity and drain it.
- `commit output` exports the oldest word. Declare `needs(Horizon)` on the committing procedure and its callers. Execution cannot reverse across a commit.
- Law L13 diagnostics `R-SPT-001`..`R-SPT-008` cover edition, region names, channel specifications, endpoint aliasing, cross-region access, transfer ownership, schedule balance, and commit permission, in that order.

### Spatial CLI

Each action accepts `--json`. Use `-` for standard input. MIR, execution and C11 output require finite traces and single-word transfers.

1. `recant spatial check FILE.rc` checks Law L13 and lists regions, links, streams and commit gates.
2. `recant spatial mir FILE.rc [--store WORDS]` checks four schedules and verifies restoration when reversible.
3. `recant spatial run FILE.rc [--store WORDS] [--reverse | --roundtrip] [--fabric LINK]` runs the timed GALS model. Use all flat words in register then memory order, separated by commas. The default is all zeros. MIR, run and retime accept at most 16,777,216 words. Reverse takes the end store. A link override applies to every channel. Timing and energy are `[I] UNCALIBRATED`.
4. `recant spatial cgen FILE.rc [--out FILE.c]` emits concurrent C11 actors with lock-free SPSC rings. Compile with `cc -std=c11 -pthread FILE.c`.
5. `recant spatial bench [--pipeline NAME] [--markdown]` verifies five golden pipelines. The filter selects one result. The separate thermal summary uses 64 Sobol samples per reference topology (`[I] UNCALIBRATED`). Choose Markdown or JSON.
6. `recant spatial retime FILE.rc [--budget N] [--store WORDS] [--markdown]` optimizes FIFO depths and instruction order. The total word budget defaults to the deadlock-free minimum. Exit 3 indicates a shortfall. Exit 5 indicates a search limit. The report checks four schedules and distinguishes reversal from refusal at a commit horizon. Timing is `[I] UNCALIBRATED`.
7. `recant spatial abi FILE.rc --out DIR` writes the C11 header and source, C++20 header and Python ctypes module. Build the library beside the module with `cc -shared -fPIC -O2 -std=c11 -pthread NAME.c -o libNAME.so`.
8. `recant spatial netlist FILE.rc --out DIR` writes checked 2LAL Verilog, a self-checking testbench with zero inputs and a SPICE deck. Bridges support up to 16 slots. Exit 5 indicates that cluster expansion exceeds the 500,000-wire limit. Both package commands use the source file stem as NAME (`spatial` for stdin). Use a valid identifier and a directory without symlinks or parent components. Existing files are preserved.
9. `recant spatial signoff [--fabric LINK] [--markdown]` projects all four fabrics by default. For each fabric, the thermal sweep supplies the peak temperature for device aging and the minimum clock Q for the CMOS to 2LAL crossover. The SerDes crossover uses the 2.5D interposer model. All projections are `[I] UNCALIBRATED`.

"#;

pub(crate) fn write_target_arch(out: &mut String) {
    out.push_str("
## Target architectures

- `recant editions [--json]` lists language editions and the default. `recant targets [--json]` lists architectures, aliases, phases, commands and provenance (`recant.targets.v1`, default `pisa`).
- `--target-arch` accepts ");
    let names = crate::target_arch::TARGETS
        .iter()
        .filter_map(|t| {
            t.arch
                .map(|arch| format!("`{}` (`{}`)", t.name, arch.alias()))
        })
        .collect::<Vec<_>>();
    out.push_str(&names.join(", "));
    out.push_str(". Both adiabatic selectors use the 2LAL R-MIR model.\n");
    let _ = writeln!(out, "- {}", crate::targets_cmd::PROVENANCE_LEGEND);
    out.push_str("\
- `rtwo` is an eight-tap physical preset only. Its command and alias lists are empty. A null phase count means no physical preset, while zero denotes passive optics. In `commands`, `opt` means `--opt` and `netlist` means direct synthesis.
- `recant cost FILE.rc --target-arch all --json` ranks four analytical models on one module. `--multi-arch` is equivalent. Use one target for a single projection. Costs are dimensionless (`measured_hardware_energy: false`).
- `recant cost FILE.rc --charge-audit --json` checks inversion and lists park, wake and burn sites. `ZeroBurn` and `BoundedBurn` are sound. `ChargeFault` exits 1. Both reports cover the whole module and exclude `--proc`.
- `recant run FILE.rc --opt --target-arch optical` selects an extraction model independently of `--engine`. Use `--opt` with a single target for bounded forward and backward validation on `run`, `build`, `cgen`, `cost` or `netlist`. `cgen` aliases `build --emit c`.
- `recant netlist FILE.rc --target-arch s2lal` emits an uncalibrated eight-clock SPICE verification deck (1 V, 1 MHz, two cycles at 1 ns). Use `2lal` for Verilog or `optical` for an MZI mesh. `--signoff` or `--multi-arch-report` compares eligible targets, input coverage, resources, timing and phase loads in Markdown or `--json`. Failed checks exit 1.
- For cross-target reports, omit `--target`. Use `--target-arch` only with `--opt` to optimize the input before comparison.
");
}

pub(crate) const EDITION_2027_SYNTAX: &str = "\
## Edition 2027 Syntax & Reversibility Idioms

Start a non-spatial kernel with `edition \"2027\"`. Modules without an edition header default to legacy edition `\"2026\"` (`procedure`/`call`/`uncall`).

- **Types**: `bool`, `i8`, `u8`, `i16`, `u16`, `i32`, `u32`, `i64`, `u64`, fixed-point `q16` and `q32`, `simd<u32, 4>`, fixed arrays `[T; N]`, matrices `[[T; M]; N]`, tuples `(A, B)`, `struct`, `enum`, `type` aliases, and `const` / `const fn` / `const assert`.
- **Reversible updates only** (no destructive `=` on runtime state):
  - `x += e`, `x -= e`, `x ^= e`, `x rotl= e`, `x rotr= e` (`e` must not read `x`; Law L1).
  - `x <=> y` swaps storage (works on scalars, structs, and whole fixed arrays; operands must be disjoint).
- **Procedures, generics, traits, visibility & effects**:
  - Use `law` for reversible specifications and `proof` for round-trip checks.
  - Declare `fn name(a: &u32, b: &mut u32) { ... }` or `impl Type { fn m(&mut self, ...) { ... } }` (with compile-time monomorphized `<T>` / `<const N: usize>` generics and static `trait Name` / `impl Trait for Type`).
  - Mark exported items and `impl` members `pub`; declare capability/failure effects with `needs [Memory]` and `fails [Bounds]` (`R-VIS-*`, `R-EFF-*`).
  - Invoke forward with `cant f(&a, &mut b)` or `cant p.m(...)`; invoke exact inverse with `recant f(&a, &mut b)` or `recant p.m(...)`.
- **Packages & incremental cache**:
  - `recant.toml` resolves local and content-verified remote git/URL dependencies pinned in `recant.lock`; `.recant/store` accelerates `check`/`lint`/`test` (`--fast`, `--affected`, `--trace-phases`, `--no-cache`).
- **Automatic uncomputation (Law L6, preferred)**:
  - `with { let t: u32 = x + 1; ... } { out ^= t }` computes setup, runs body, then synthesizes the exact inverse of setup and asserts ancilla zeroing. Setup must have no `burn`, `park`/`wake`, or I/O horizon; body must not mutate setup dependencies.
- **Explicit ancillas (Law L7)**:
  - `local t: u32 = init { ... } delocal t = final` checks entry/exit values without erasure.
- **Control flow**:
  - `if cond { ... } else { ... }` (auto-preserves unmodified condition; add `fi exit_cond` when branches modify the condition).
  - `for i in 0..N { ... }` (inclusive `0..=N`, `.rev()`, `.step_by(K)`).
  - `match value { Variant(v) => { ... }, _ => {} }`, `if let Variant(v) = value { ... }`, `retag state: Enum::A -> Enum::B`.
- **Charge & secrecy (Laws L2, L8)**:
  - `park x` / `wake x` (peak hold), `parkz x` / `wakez x` (zero hold). Every path must restore charge state before exit.
  - `secret` propagates through fields, arrays, and calls; secrets never control branches, index memory, set shift/rotate counts, or flow to public words without `declassify(e)`.
- **Contracts, budgets & run vectors**:
  - `requires ...`, `ensures ...` (with `old(x)`), `#[budget(erased_bits <= 0, data <= N)]`, and inline `// run: [in...] -> [out...]` vectors verified forward and backward by `recant test --engine both`.

```recant
edition \"2027\"

struct Pair { sum: u32, diff: u32 }
x: u32
y: u32
out: Pair

#[budget(erased_bits <= 0)]
fn sum_diff(a: &u32, b: &u32, r: &mut Pair)
  requires r.sum == 0
  requires r.diff == 0
  ensures r.sum == a + b
  ensures r.diff == b - a
{
  with { let t: u32 = a } {
    r.sum += t + b
    r.diff += b - t
  }
}

fn main() {
  cant sum_diff(&x, &y, &mut out)
}
// run: [5, 7, 0, 0, 0] -> [5, 7, 12, 2, 0]
```
";

pub(crate) const DEBUG_RPC_SPEC: &str = "\
## Structured JSON-RPC Reversible Debugger (`recant debug --rpc`)

Run `recant debug FILE.rc --rpc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--named]` to speak deterministic newline-delimited JSON on stdin/stdout with zero ANSI escape codes and zero interactive prompts. Each non-empty request line produces exactly one flushed JSON response line (`schema: \"recant.debug.rpc.v1\"`).

- **Request shape**: `{\"id\": 1, \"method\": \"<verb>\", \"params\": { ... }}` (top-level parameters are also accepted when `params` is omitted).
- **Verbs**:
  - `step` (`count?: u64`, default `1`): step forward.
  - `step_back` / `rstep` (`count?: u64`, default `1`): step backward, restoring exact prior registers, memory, and park flags.
  - `continue`: run forward until breakpoint, watch, stop, or completion.
  - `reverse_continue`: run backward until breakpoint, watch, or step `0`.
  - `breakpoint_set` (`line?: u64`, `proc?: string`, `target?: u64|string`, `condition?: string`): add breakpoint.
  - `breakpoint_clear` (`breakpoint_id?: u64`, `all?: bool`): remove one or all breakpoints.
  - `breakpoints`: list active breakpoints.
  - `state` (`path?: string`): inspect current state and optional typed path without moving cursor.
  - `diff` (`from?: u64|\"init\"|\"prev\"|\"now\"`, `to?: ...`): register, park-flag, and memory delta (default: since previous step).
  - `watch` (`action?: \"set\"|\"clear\"|\"list\"`, `target?: string`, `condition?: string`, `all?: bool`): manage watches.
  - `audit` (`proc?: string`): inspect `reversible`, `zero_burn`, `burns`, `burn_events`, `parks`, `park_flags`, `io`, `horizons`, `ancillas`, and `dirty_ancillas`.
  - `goto` (`step: u64|\"init\"|\"prev\"|\"now\"`), `restart`: jump without triggering breakpoints.
  - `quit`: close the session cleanly with exit code `0`.
- **Response fields (always present)**: `schema`, `ok`, `id`, `method`, `pc` (`proc`, `block`, `instr`, `line`, `col`, `depth`), `step`, `total_steps`, `direction`, `registers`, `memory`, `parks`, `diff` (`from`, `to`, `registers`, `memory`), `stopped_reason`, `error`.

## Verification & Fix Loop

```sh
recant doctor --agent --json
recant check FILE.rc --json
recant test FILE.rc --engine both --opt --json
recant fix --check --json FILE.rc
recant fix --json FILE.rc
recant debug FILE.rc --rpc
```
";
