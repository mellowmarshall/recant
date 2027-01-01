# Recant

**Reversible, constant-time, formally verified kernel & spatial-actor programming language, compiler toolchain, and open adiabatic/reversible silicon research archive.**

Recant is a Rust workspace (`34` workspace crates; `unsafe_code = "forbid"` across all `32` compiler/host crates, with targeted `unsafe` confined to bare-metal RISC-V baseline firmware and optional RISC-V `xcv` SIMD intrinsics) paired with a Stage-2 fixed-point self-hosted compiler written in Recant itself (`selfhost/`). It compiles strictly reversible and bounded-erasure programs to native C99/C11, PISA-T reversible machine code, and hardware netlists (Verilog, SPICE, optical MZI), with Z3-certified lowering/optimization passes, built-in constant-time information-flow typing (`secret`), static erasure budgets (`#[budget]`), FFI binding generation for seven host languages, and a zero-dependency Language Server (`recant-lsp`).

> **Research & Scientific Status (Read First)**
>
> This repository is published openly to share **both** the working Recant language/verification toolchain **and** the complete experimental record of our multi-node reversible/adiabatic silicon research program — including rigorous negative results.
>
> - **What succeeded:** The Recant language, Stage-2 self-hosting compiler, Z3 verifier, C99/C11 native codegen + FFI bindgen, LSP v5, and `180 nm` (`GF180MCU`, `1 MHz`, `Q = 220–500`) autonomous resonant sub-macro silicon (`0`-DRC, LVS `MATCH`, 2.5D RC PEX).
> - **What was rigorously falsified:** Room-temperature resonant/adiabatic CMOS, reactive capacitive FeFET/MOM CIM, high-`Q` `BAW`/`LC` coupled resonators, `HR-SOI` cavity parametrons, and `50–200 MHz` `SOI-MEMS` `CAL` all **failed** to deliver a `>= 5×` system-level compute win against fair `6σ`-yielded `7 nm` digital `3D-CMOS` for AI inference.
>
> See **[RESEARCH_FINDINGS.md](RESEARCH_FINDINGS.md)** for the full physics, SPICE, DRC/LVS/PEX, and hostile-review record, plus the domains where resonant charge recovery and reversible compilation *do* still win physically.

---

## Language Overview

Recant is a **specialized kernel and spatial-actor DSL**, not a general-purpose replacement for Rust, C/C++, or Go. It intentionally omits dynamic heap allocation, floating-point (`f32`/`f64`), and unconstrained OS I/O in exchange for static properties that general-purpose languages do not enforce natively:

- **Native bidirectional execution (`cant` / `recant`)** — every statement has an exact inverse; `recant f(...)` runs procedure `f` backward without writing an inverse by hand (`L1`).
- **Automatic Bennett uncomputation (`with { ... } { ... }` in Edition `"2027"`, `with ... do ... end` in Edition `"2026"`)** — compiler-synthesized structural uncomputation with static disjointness checks (`L6`).
- **Static linear charge & ownership (`park` / `wake`, `&` / `&mut`)** — single-owner words and non-aliasing borrows without lifetime annotations (`'a`) or garbage collection (`L2`).
- **Constant-time information-flow security (`secret` / `declassify`)** — prevents secret values from controlling branches, indexing memory, shifting/rotating, or leaking into public state (`L8`).
- **Typed effects & static budgets (`needs` / `fails`, `#[budget(...)]`)** — declares memory, horizon, and trap effects explicitly (`L4`, `L5`).
- **Built-in formal verification (`requires` / `ensures` / `old()`, `invariant` / `decreases`, `law` / `proof`)** — checked with Z3 alongside Z3-certified optimizer and C99 lowering passes (`L3`, `L10`, `L11`).
- **Modern Edition `"2027"` ergonomics** — `fn`, `struct`, `enum`, `match`, `impl`, `<T>` generics, `const` generics, static `trait`s, `simd<T, N>`, and fixed-point `q16`/`q32` (`qmul`).
- **Spatial concurrency in Edition `"2028"`** — `region` islands connected by typed bounded `Stream<T, N>` channels (`send`/`recv`), explicit irreversibility boundaries (`commit` + `needs(Horizon)`), deadlock-checked schedules, and concurrent lock-free C11 SPSC actor codegen (`L13`).

### Example 1 — Edition `"2027"` Reversible Kernel with Contracts

```recant
edition "2027"
struct Pair { sum: u32, diff: u32 }
x: u32
y: u32
out: Pair

fn sum_diff(a: &u32, b: &u32, r: &mut Pair)
  requires r.sum == 0
  requires r.diff == 0
  ensures r.sum == a + b
  ensures r.diff == b - a
  ensures a == old(a)
  ensures b == old(b)
{
  local t: u32 = a {
    r.sum += t + b
    r.diff += b - t
  } delocal t = a
}

fn main() { cant sum_diff(&x, &y, &mut out) }
// run: [5, 7, 0, 0, 0] -> [5, 7, 12, 2, 0]
```

### Example 2 — Edition `"2028"` Spatial Regions & Linear Channels

```recant
edition "2028"

region Producer at 2lal {
    first: u32
    second: u32

    fn emit() {
        send samples, first
        send samples, second
    }
}

region Consumer at optical {
    first: u32
    second: u32

    fn take() {
        recv samples, first
        recv samples, second
    }
}

channel samples: Stream<u32, 4> from Producer to Consumer via wdm

fn main() {
    cant Producer::emit()
    cant Consumer::take()
}
```

---

## Quickstart

Requires the pinned Rust toolchain in [rust-toolchain.toml](rust-toolchain.toml) (`rustup` installs it automatically) and a C compiler (`cc`) for native C99/C11 codegen. Run `recant doctor` to verify required companion tools (`recant-fmt`, `recant-lsp`, `recant-emu`, `stdlib`, and `z3` for `--prove`) and optional tools (`bend`, `clang`, `rustc`, `ngspice`, `iverilog`).

```bash
# Build the CLI driver
cargo build --locked -p recant-cli --bin recant

# Run the tool directly via cargo (or add target/debug to PATH)
RECANT="cargo run --quiet --locked -p recant-cli --bin recant --"

# 1. Static check + run built-in test vectors forward & backward on R-MIR and PISA-T
$RECANT check spec/lang/ed2027/generics_and_traits.rc
$RECANT test  spec/lang/ed2027/generics_and_traits.rc --engine both

# 2. Emit standalone native C99 and generate host FFI bindings (c, cpp, rust, go, python, ts, js)
$RECANT cgen    spec/lang/ed2027/cipher_showcase.rc -o /tmp/cipher.c
$RECANT bindgen spec/lang/ed2027/cipher_showcase.rc --lang rust --out /tmp/cipher.rs

# 3. Check & emit concurrent C11 actors for an Edition 2028 spatial program
$RECANT spatial check spec/lang/ed2028/pipeline_2stage.rc
$RECANT spatial cgen  spec/lang/ed2028/pipeline_2stage.rc --out /tmp/pipeline.c

# 4. Interactive forward/backward time-travel REPL, fuzzer, and project scaffolding
$RECANT repl --load spec/lang/ed2027/impl_methods.rc --fuel 64 --commands ':set delta 5; :run; :state; :back; :state'
$RECANT fuzz spec/lang/ed2027/generics_and_traits.rc --opt --engine both
$RECANT init /tmp/demo-kernel --template crypto

# 5. Start the standalone zero-dependency Language Server or formatter
cargo run --locked -p recant-lsp
cargo run --locked -p recant-fmt -- --check spec/lang/ed2027/generics_and_traits.rc
```

---

## Scope & Trade-Offs vs General-Purpose Languages

Recant is designed to **embed verified reversible/constant-time kernels inside C, C++, Rust, Go, Python, or TypeScript/JavaScript applications** via `recant bindgen`, rather than replace those host languages:

- **Use Recant for:** cryptographic primitives, lossless DSP/wavelet transforms, error-correcting codecs, reversible/quantum IR kernels, constant-time routines (`secret`), and bounded deadlock-free actor pipelines.
- **Do not use Recant for:** web servers, dynamic graph/heap workloads, floating-point scientific computing, or general OS utilities — Recant has fixed static stores, modular integer / `q16` / `q32` arithmetic only, and a 64-word recursion frame limit.
- **Verification transparency:** See [spec/lang/laws.json](spec/lang/laws.json) for exact per-law enforcement status (`enforced` vs `partial`; Edition 2027 elaboration does not emit Z3 certificates yet, whereas core R-MIR, optimizer, backend, lifter, netlist, and C99 lowering passes carry Z3 certificates).

---

## Repository Map

| Area | Paths | Description |
|---|---|---|
| **Language Frontend & Tooling** | `crates/recant-syntax`, `recant-ast`, `recant-mir`, `recant-opt`, `recant-cli`, `recant-fmt`, `recant-lsp`, `editors/` | EBNF-generated parser, Edition 2026/2027/2028 checker (`73` diagnostic codes), R-MIR, e-graph optimizer, CLI, formatter, zero-dep LSP v5, VS Code, Zed, Neovim & Tree-sitter editor support |
| **Backends, Native Codegen & Emulation** | `crates/recant-cgen`, `recant-backend`, `recant-emu`, `recant-workloads`, `recant-onnx` | C99/C11 native & concurrent SPSC actor codegen, PISA-T reversible ISA backend, time-travel debugger, C99 parity benchmarks, ONNX reversible lowering |
| **Self-Hosting Compiler** | `selfhost/` (`415` `.rc` files, `~102k` LOC) | Stage-1 / Stage-2 fixed-point self-hosted Recant compiler lowering Edition 2026/2027/2028 programs to C |
| **Formal Verification & Lifting** | `crates/recant-smt`, `recant-lift`, `recant-lift-kernels`, `recant-lift-suite`, `recant-lawgen`, `formal/`, `certs.lock` | Z3 contract/lowering/backend/optimizer proof certificates, LLVM/RV32IM-to-R-MIR reversible lifter, Lean 4 reversible discovery proofs |
| **Reversible Silicon, Metering & EDA** | `crates/recant-spice`, `recant-layout`, `recant-netlist`, `recant-energy`, `recant-sim`, `recant-engine`, `recant-core-model`, `recant-baseline` (+ `firmware`), `recant-pss`, `recant-em3d`, `recant-vlab`, `recant-packings`, `recant-lab`, `recant-viz`, `recant-meter`, `recant-meter-budgets` | Adiabatic/resonant SPICE harness, GDSII/DRC/LVS/PEX layout tools, Verilog/SPICE/optical netlisters, PSS/EM/virtual-lab simulators, bare-metal RISC-V baseline firmware, deterministic work metering |
| **Specifications & Guides** | [RESEARCH_FINDINGS.md](RESEARCH_FINDINGS.md), [spec/lang/README.md](spec/lang/README.md), [spec/lang/AGENT_GUIDE.md](spec/lang/AGENT_GUIDE.md), [spec/lang/grammar.ebnf](spec/lang/grammar.ebnf), [spec/lang/DIAGNOSTICS.md](spec/lang/DIAGNOSTICS.md), [spec/lang/laws.json](spec/lang/laws.json), [llms.txt](llms.txt), [SKILL.md](SKILL.md) | Language reference, agent workflows, grammar, diagnostics, formal law status, and complete silicon/physics research record |

---

## License

MIT — see [LICENSE.md](LICENSE.md).
