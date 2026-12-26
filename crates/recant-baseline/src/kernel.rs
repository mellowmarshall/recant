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
//! whose code calls (a `jal` or `jalr` that links, other than a diverging
//! cold `core::panicking` / `core::slice::index::*_fail` call whose execution
//! traps via `ebreak` and aborts the run without writing `DONE`), jumps or
//! branches out of its code, or jumps indirectly other than its return, since
//! then the address range is not the function's whole work, or runs a system
//! instruction (`ecall`, `ebreak`, a CSR access: a trap is no count); a
//! harness that does not build (a type the harness cannot pass or return:
//! integers of 1, 8, 16, 32, or 64 bits, `usize`/`isize`, `()`, tuples of
//! them, `&T`/`&mut T` where `T: ZeroInit` (scalars and fixed-size arrays),
//! or `&T`/`&mut T` where `T: Default` with `!noundef`-verified zero fields); no code or two codes for the
//! function; a run that does not finish, never enters the code, or stores
//! other than the result words.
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
use crate::kernel_harness;
use crate::kernel_ir::{params_from_ir_bound, params_with_names, verify_compiled_ir};
use crate::kernel_rv32::straight_in;
use crate::kernel_sym::code_of;
use crate::memory_map::MEMORY_BYTES;
use crate::sim::{self, SimRun};
use crate::tools::Tools;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use crate::kernel_harness::{CheckedFields, Param};

/// The cycle limit of one run: far past any lifted kernel's run (the
/// longest lifted suite run takes a few thousand instructions at a few
/// cycles each), a guard against a run that never ends.
pub const MAX_CYCLES: u64 = 20_000_000;

/// One function to count: its crate's root (or prebuilt external rlib), its
/// Rust path (`suite::bits::pop`), its scalar input words, optional explicit
/// parameter shapes, and its number of result words.
#[derive(Clone, Debug)]
pub struct Call<'a> {
    /// The crate root (`lib.rs`) the IR was made from (ignored when
    /// `extern_rlib` is `Some`).
    pub root: &'a Path,
    /// The function's Rust path, its first segment the crate.
    pub path: &'a str,
    /// Scalar input words (one word per <=32-bit scalar, two little-endian
    /// words per 64-bit scalar).
    pub args: &'a [u32],
    /// The function's result words.
    pub results: usize,
    /// Explicit Rust parameter shapes; `None` defaults to `args.len()` scalars.
    pub params: Option<&'a [Param]>,
    /// Prebuilt RV32IM `.rlib` for the function's crate (first segment of
    /// `path`). When `Some`, the harness links `--extern <crate>=<rlib>`
    /// instead of including `root` via `#[path]`.
    pub extern_rlib: Option<&'a Path>,
}

/// Derive harness [`Param`] shapes from an LLVM IR `define ... @sym(...)` line.
///
/// Hidden `sret(...)` return-slot pointers are skipped; `ptr ... readonly ...`
/// becomes [`Param::Ref`], mutable `ptr ...` becomes [`Param::MutRef`], and
/// integer parameters become [`Param::Scalar`].
pub fn params_from_define(define_line: &str) -> Option<Vec<Param>> {
    Some(
        params_with_names(define_line)?
            .into_iter()
            .map(|(p, _)| p)
            .collect(),
    )
}

/// Co-emitted RV32IM `.rlib` and LLVM IR built in one atomic `cargo rustc`
/// invocation, binding any [`CheckedFields`] returned by [`BuiltRlib::params_for`]
/// to the `.rlib`'s exact SHA-256 digest.
#[derive(Clone, Debug)]
pub struct BuiltRlib {
    ir_path: PathBuf,
    rlib_path: PathBuf,
    ir: String,
    rlib_sha256: [u8; 32],
}

impl BuiltRlib {
    /// Compile `package` (`--lib --no-default-features`) for RV32IM in `ws`,
    /// emitting both LLVM IR (`ir_path`) and `.rlib` (`rlib_path`) in one
    /// `cargo rustc` invocation so IR analysis and linked machine code come
    /// from the same build.
    pub fn compile_package(
        ws: &Path,
        package: &str,
        ir_path: &Path,
        rlib_path: &Path,
        target_dir: &Path,
    ) -> Result<Self, String> {
        for p in [ir_path, rlib_path] {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("{}: {e}", parent.display()))?;
            }
        }
        recant_meter::charge(recant_meter::Unit::Child, 1);
        // Keep incremental CGU emission on so `pub const fn` kernels retain
        // standalone LLVM definitions when CI sets `CARGO_INCREMENTAL=0` (#925).
        let output = Command::new("cargo")
            .current_dir(ws)
            .env("CARGO_INCREMENTAL", "1")
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .args([
                "rustc",
                "--locked",
                "--quiet",
                "-p",
                package,
                "--lib",
                "--no-default-features",
                "--target",
                recant_lift::llvm::RUSTC_TARGET,
                "--target-dir",
            ])
            .arg(target_dir)
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", ir_path.display()))
            .arg(format!("--emit=link={}", rlib_path.display()))
            .args(
                recant_lift::llvm::RUSTC_FLAGS
                    .iter()
                    .copied()
                    .filter(|f| *f != "--edition" && *f != "2024"),
            )
            .args(["-C", "debuginfo=0"])
            .output()
            .map_err(|e| format!("cargo rustc: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "cargo rustc --emit=llvm-ir,link failed for {package}: {}",
                stderr.trim()
            ));
        }
        let ir =
            std::fs::read_to_string(ir_path).map_err(|e| format!("{}: {e}", ir_path.display()))?;
        let rlib_bytes =
            std::fs::read(rlib_path).map_err(|e| format!("{}: {e}", rlib_path.display()))?;
        let rlib_sha256 = recant_workloads::sha256::digest(&rlib_bytes);
        Ok(Self {
            ir_path: ir_path.to_path_buf(),
            rlib_path: rlib_path.to_path_buf(),
            ir,
            rlib_sha256,
        })
    }

    /// Path to the emitted RV32IM LLVM IR file.
    pub fn ir_path(&self) -> &Path {
        &self.ir_path
    }

    /// Path to the co-emitted RV32IM `.rlib`.
    pub fn rlib_path(&self) -> &Path {
        &self.rlib_path
    }

    /// Co-emitted RV32IM LLVM IR text.
    pub fn ir(&self) -> &str {
        &self.ir
    }

    /// Derive harness [`Param`] shapes for `sym` from this build's IR, stamping
    /// every [`CheckedFields`] with this `.rlib`'s exact SHA-256 digest.
    pub fn params_for(&self, sym: &str) -> Option<Vec<Param>> {
        params_from_ir_bound(&self.ir, sym, Some(self.rlib_sha256), false)
    }
}

/// Find the LLVM IR `define` block for `sym` (exact symbol or Rust path) and
/// derive its harness [`Param`] shapes, upgrading pointer parameters whose
/// loads are constant-offset `!noundef` fields (with any non-`!noundef` load
/// strictly dead under a zero-checked `!noundef` discriminant, as in
/// `Option<i16>::None`) to [`Param::RefChecked`] / [`Param::MutRefChecked`].
/// Pointer parameters without verified `!noundef` field lists stay
/// [`Param::Ref`] / [`Param::MutRef`] (100% safe `ZeroInit` for scalars and
/// fixed-size arrays, refusing unverified structs at compile time).
///
/// [`CheckedFields`] returned here are unbound to any external `.rlib` and are
/// re-verified against the freshly compiled harness LLVM IR by [`count`]. For
/// external `.rlib` measurements, use [`BuiltRlib::params_for`].
pub fn params_from_ir(ir: &str, sym: &str) -> Option<Vec<Param>> {
    params_from_ir_bound(ir, sym, None, false)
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
    let default_params;
    let params = match call.params {
        Some(p) => p,
        None => {
            default_params = vec![Param::Scalar; call.args.len()];
            &default_params
        }
    };
    let has_checked = params
        .iter()
        .any(|p| matches!(p, Param::RefChecked(_) | Param::MutRefChecked(_)));
    let krate = call.path.split("::").next().unwrap_or(call.path);
    let src = dir.join("harness.rs");
    let elf_path = dir.join("harness.elf");
    let ir_path = dir.join("harness.ll");
    let is_extern = call.extern_rlib.is_some();
    if let Some(rlib) = call.extern_rlib {
        let rlib = rlib
            .canonicalize()
            .map_err(|e| format!("{}: {e}", rlib.display()))?;
        let harness_src = kernel_harness::source_for(None, call.path, call.args, params)?;
        // Copy rlib into `dir` before hashing and linking so the verified
        // bytes are identical to the bytes passed to `rustc --extern`.
        let rlib_bytes = std::fs::read(&rlib).map_err(|e| format!("{}: {e}", rlib.display()))?;
        if has_checked {
            let actual_sha = recant_workloads::sha256::digest(&rlib_bytes);
            for p in params {
                if let Param::RefChecked(cf) | Param::MutRefChecked(cf) = p
                    && cf.rlib_sha256() != Some(&actual_sha)
                {
                    return Err(format!(
                        "checked fields for `{}` do not match the linked rlib `{}`",
                        cf.symbol(),
                        rlib.display()
                    ));
                }
            }
        }
        let copied_rlib = dir.join(format!("lib{krate}.rlib"));
        std::fs::write(&copied_rlib, &rlib_bytes)
            .map_err(|e| format!("{}: {e}", copied_rlib.display()))?;
        write(&src, &harness_src)?;
        kernel_harness::build_with_extern(&src, &elf_path, Some((krate, &copied_rlib)))?;
    } else {
        // the harness's `#[path]` is read from its own directory
        let root = call
            .root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", call.root.display()))?;
        let harness_src = kernel_harness::source_for(Some(&root), call.path, call.args, params)?;
        write(&src, &harness_src)?;
        let emit_ir = has_checked.then_some(ir_path.as_path());
        kernel_harness::build_with_extern_and_ir(&src, &elf_path, None, emit_ir)?;
    }
    let bytes = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::memory_image(&bytes, MEMORY_BYTES).map_err(|e| e.to_string())?;
    let funcs = elf::functions(&bytes).map_err(|e| e.to_string())?;
    let code = code_of(&funcs, call.path, is_extern, kernel_harness::CRATE)?;
    if has_checked {
        if is_extern {
            for p in params {
                if let Param::RefChecked(cf) | Param::MutRefChecked(cf) = p
                    && cf.symbol() != code.name
                {
                    return Err(format!(
                        "checked fields symbol `{}` does not match compiled ELF symbol `{}`",
                        cf.symbol(),
                        code.name
                    ));
                }
            }
        } else {
            verify_compiled_ir(&ir_path, &code.name, params)?;
        }
    }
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
    let span_hi = code
        .addr
        .checked_add(code.size)
        .ok_or("the function's code overflows the address space")?;
    let span = [
        format!("SPAN_LO=32'h{:08x}", code.addr),
        format!("SPAN_HI=32'h{span_hi:08x}"),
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

#[cfg(test)]
#[path = "kernel_tests.rs"]
mod tests;
