//! The measured CMOS count of a lifted function (#266): the one statement
//! of its source and limits. `recant analyze --lift` and
//! `recant profile --energy --lift` take it as N_CMOS with `--cmos-rv32`.
//!
//! **Source.** The same Rust function is built for RV32IM
//! (`riscv32im-unknown-none-elf`, the lifted IR's default target,
//! `recant_lift::llvm::RUSTC_TARGET`, #543) by the toolchain that made the
//! lifted IR (the workspace's `rust-toolchain.toml`), with the IR's flags
//! (`recant_lift::llvm::RUSTC_FLAGS`); `--cmos-rv32` refuses IR of
//! another target: its crate is a module of a
//! bare-metal harness ([`crate::kernel_harness`]) that calls it once,
//! through a black-boxed function pointer (so it is never inlined), on
//! the profile's inputs. The program runs on Baseline A's core, PicoRV32
//! with Baseline A's parameters ([`crate::design::CORE_PARAMS`]), in
//! Icarus Verilog at RTL, in the testbench of [`crate::sim`]. **The count
//! is the instructions the core retires (`rvfi_valid`) whose address is
//! in the function's code** (its ELF symbol's bytes): its prologue and
//! epilogue, every data operation, load, store (spills and a returned
//! aggregate's words), branch and jump, and its return. The caller's
//! argument set-up and the call itself are not counted. The run must
//! store as many words as the function has results (the harness stores
//! each result word, zero-extended as the lifted program holds it).
//!
//! **Refused, with the reason, never with a guessed count:** a function
//! whose code calls (a `jal` or `jalr` that links), jumps or branches out
//! of its code, or jumps indirectly other than its return, since then the
//! address range is not the function's whole work, or runs a system
//! instruction (`ecall`, `ebreak`, a CSR access: a trap is no count); a
//! harness that does not
//! build (a type the harness cannot pass or return: integers of 1, 8, 16
//! or 32 bits and tuples of them); no code or two codes for the
//! function; a run that does not finish, never enters the code, or
//! stores other than the result words.
//!
//! **Limits.** One core and one compiler: PicoRV32 RV32IM (no
//! compressed instructions, no bit-manipulation extension, so a rotate
//! is three instructions; a `mul`, `div` or `rem` is one instruction,
//! which PicoRV32's sequential multiplier and divider run over many
//! cycles: the count does not weight them, so a lifted restoring division
//! of 32 steps meets one CMOS instruction), rustc's RV32 code at the IR's
//! opt level. The
//! function is compiled in the harness crate, not its own, from the same
//! source: rustc's choices may differ slightly from the IR's. The count is
//! an instruction count, not energy: the energy per instruction class
//! is Baseline A's model (#135), not used here. It is the
//! one count for N_CMOS, not a bound.

use crate::elf::{self, FuncSym};
use crate::flow::{run, write};
use crate::kernel_harness::{self, CRATE};
use crate::memory_map::MEMORY_BYTES;
use crate::sim::{self, SimRun};
use crate::tools::Tools;
use std::path::Path;

/// The cycle limit of one run: far past any lifted kernel's run (the
/// longest lifted suite run takes a few thousand instructions at a few
/// cycles each), a guard against a run that never ends.
pub const MAX_CYCLES: u64 = 20_000_000;

/// One function to count: its crate's root, its Rust path (`suite::bits::pop`),
/// its inputs (one word per parameter) and its number of result words.
#[derive(Clone, Debug)]
pub struct Call<'a> {
    /// The crate root (`lib.rs`) the IR was made from.
    pub root: &'a Path,
    /// The function's Rust path, its first segment the crate.
    pub path: &'a str,
    /// One word per parameter.
    pub args: &'a [u32],
    /// The function's result words.
    pub results: usize,
}

/// A measured count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    /// The instructions retired in the function's code.
    pub retired: u64,
    /// The result words the run stored.
    pub results: Vec<u32>,
    /// The function's code: symbol, address and size.
    pub code: FuncSym,
}

/// Count `call` (module doc), with the build and run files in `dir`.
pub fn count(tools: &Tools, call: &Call, dir: &Path) -> Result<Count, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // the harness's `#[path]` is read from its own directory
    let root = call
        .root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", call.root.display()))?;
    let src = dir.join("harness.rs");
    write(&src, &kernel_harness::source(&root, call.path, call.args))?;
    let elf_path = dir.join("harness.elf");
    kernel_harness::build(&src, &elf_path)?;
    let bytes = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::memory_image(&bytes, MEMORY_BYTES).map_err(|e| e.to_string())?;
    let funcs = elf::functions(&bytes).map_err(|e| e.to_string())?;
    let code = code_of(&funcs, call.path)?;
    straight_in(&image, &code, &funcs)?;
    let hex = dir.join("image.hex");
    write(&hex, &elf::readmemh(&image))?;
    write(&dir.join("tb.v"), &sim::testbench())?;
    let iverilog = tools.iverilog();
    if !Path::new(iverilog.get_args().last().unwrap_or_default()).exists() {
        return Err("no Icarus Verilog (Baseline A's tools: scripts/baseline/setup.sh)".into());
    }
    let mut c = iverilog;
    c.args(["-g2012", "-o", "k.vvp"]);
    let span = [
        format!("SPAN_LO=32'h{:08x}", code.addr),
        format!("SPAN_HI=32'h{:08x}", code.addr + code.size),
    ];
    let defines = sim::base_defines(&hex, MAX_CYCLES)
        .into_iter()
        .chain([sim::rtl_params(), "RISCV_FORMAL".to_string()])
        .chain(span);
    for d in defines {
        c.arg(format!("-D{d}"));
    }
    c.arg("tb.v").arg(tools.picorv32()).current_dir(dir);
    run(c, &dir.join("iverilog.log"))?;
    let mut v = tools.vvp();
    v.args(["-n", "k.vvp", "+workload=0"]).current_dir(dir);
    let log = dir.join("run.log");
    run(v, &log)?;
    let text = std::fs::read_to_string(&log).map_err(|e| e.to_string())?;
    let r = SimRun::parse(&text).map_err(|e| format!("the RV32 run: {e}"))?;
    measured(r, code, call.results)
}

/// The count of run `r` of `code`, which must store `results` words.
fn measured(r: SimRun, code: FuncSym, results: usize) -> Result<Count, String> {
    let retired = r.span.ok_or("the run counted no span")?;
    if retired == 0 {
        return Err(format!("the run never entered `{}`", code.name));
    }
    if r.results.len() != results {
        return Err(format!(
            "the run stored {} words, not the {results} result words",
            r.results.len()
        ));
    }
    Ok(Count {
        retired,
        results: r.results,
        code,
    })
}

/// The one function symbol of Rust path `path` in the harness.
fn code_of(funcs: &[FuncSym], path: &str) -> Result<FuncSym, String> {
    let name = format!("{CRATE}::{path}");
    let found: Vec<&FuncSym> = funcs
        .iter()
        .filter(|f| recant_lift::parse::names(&f.name, &name))
        .collect();
    match found.as_slice() {
        [one] if one.size > 0 => Ok((*one).clone()),
        [] | [_] => Err(format!("no code for `{path}` in the RV32 build")),
        _ => Err(format!(
            "{} codes for `{path}` in the RV32 build",
            found.len()
        )),
    }
}

/// Check that `code` (in `image`) neither calls nor leaves its bytes but
/// by its return (module doc).
fn straight_in(image: &[u8], code: &FuncSym, funcs: &[FuncSym]) -> Result<(), String> {
    let (lo, hi) = (code.addr, code.addr + code.size);
    let bytes = image
        .get(lo as usize..hi as usize)
        .ok_or("the function's code is outside the image")?;
    let named = |t: u32| {
        funcs
            .iter()
            .find(|f| f.addr == t)
            .map_or(format!("{t:#x}"), |f| f.name.clone())
    };
    // the last `auipc`: its register and value (a call is `auipc ra;
    // jalr ra, off(ra)`)
    let mut upper: Option<(u32, u32)> = None;
    for (k, w) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let w = u32::from_le_bytes(*w);
        let pc = lo + 4 * k as u32;
        let (op, rd, rs1) = (w & 0x7f, (w >> 7) & 0x1f, (w >> 15) & 0x1f);
        let via = upper.take().filter(|(r, _)| *r == rs1);
        if op == 0x17 {
            upper = Some((rd, pc.wrapping_add(w & 0xffff_f000)));
        }
        let out = |off: i32| {
            let t = pc.wrapping_add(off as u32);
            (!(lo..hi).contains(&t)).then_some(t)
        };
        let why = match op {
            0x6f if rd != 0 => Some(format!("calls `{}`", named(pc.wrapping_add(jal(w) as u32)))),
            0x6f => out(jal(w)).map(|t| format!("jumps out of its code to {t:#x}")),
            0x67 if rd != 0 => Some(match via {
                Some((_, v)) => {
                    format!("calls `{}`", named(v.wrapping_add((w as i32 >> 20) as u32)))
                }
                None => "calls through a register".to_string(),
            }),
            // `auipc r; jr off(r)`: a jump to a known address (a tail
            // call when it leaves the code)
            0x67 if via.is_some() => via
                .map(|(_, v)| v.wrapping_add((w as i32 >> 20) as u32))
                .filter(|t| !(lo..hi).contains(t))
                .map(|t| format!("jumps out of its code to `{}`", named(t))),
            0x67 if rs1 != 1 || (w as i32 >> 20) != 0 => Some("jumps indirectly".to_string()),
            0x63 => out(branch(w)).map(|t| format!("branches out of its code to {t:#x}")),
            0x73 => Some("runs a system instruction (`ecall`, `ebreak`, a CSR access)".to_string()),
            _ => None,
        };
        if let Some(why) = why {
            return Err(format!("`{}` {why} (at {pc:#x})", code.name));
        }
    }
    Ok(())
}

/// A `jal`'s offset.
fn jal(w: u32) -> i32 {
    let imm = ((w >> 31) & 1) << 20
        | ((w >> 12) & 0xff) << 12
        | ((w >> 20) & 1) << 11
        | ((w >> 21) & 0x3ff) << 1;
    ((imm << 11) as i32) >> 11
}

/// A conditional branch's offset.
fn branch(w: u32) -> i32 {
    let imm = ((w >> 31) & 1) << 12
        | ((w >> 7) & 1) << 11
        | ((w >> 25) & 0x3f) << 5
        | ((w >> 8) & 0xf) << 1;
    ((imm << 19) as i32) >> 19
}
