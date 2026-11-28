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
use crate::kernel_harness::{self, CRATE};
pub use crate::kernel_harness::{CheckedFields, Param};
use crate::memory_map::MEMORY_BYTES;
use crate::sim::{self, SimRun};
use crate::tools::Tools;
use std::path::{Path, PathBuf};
use std::process::Command;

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

fn params_with_names(define_line: &str) -> Option<Vec<(Param, Option<String>)>> {
    let at = define_line.find('@')?;
    let rest = &define_line[at + 1..];
    let lp = rest.find('(')?;
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut end = None;
    for (i, &b) in bytes[lp..].iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    end = Some(lp + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let inner = &rest[lp + 1..end?];
    let mut params = Vec::new();
    let mut seg_start = 0usize;
    let mut paren = 0usize;
    for (i, b) in inner.bytes().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b',' if paren == 0 => {
                push_param(inner[seg_start..i].trim(), &mut params);
                seg_start = i + 1;
            }
            _ => {}
        }
    }
    push_param(inner[seg_start..].trim(), &mut params);
    Some(params)
}

fn push_param(seg: &str, out: &mut Vec<(Param, Option<String>)>) {
    if seg.is_empty() || seg.contains("sret(") {
        return;
    }
    let name = seg
        .split_whitespace()
        .last()
        .filter(|tok| tok.starts_with('%'))
        .map(str::to_string);
    if seg == "ptr" || seg.starts_with("ptr ") {
        if seg.split_whitespace().any(|tok| tok == "readonly") {
            out.push((Param::Ref, name));
        } else {
            out.push((Param::MutRef, name));
        }
    } else {
        out.push((Param::Scalar, name));
    }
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
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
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

fn params_from_ir_bound(
    ir: &str,
    sym: &str,
    rlib_sha256: Option<[u8; 32]>,
    exact_only: bool,
) -> Option<Vec<Param>> {
    let lines: Vec<&str> = ir.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        if !line.starts_with("define ") {
            continue;
        }
        let Some(at) = line.find('@') else {
            continue;
        };
        let rest = &line[at + 1..];
        let Some(lp) = rest.find('(') else {
            continue;
        };
        let fn_sym = &rest[..lp];
        let matched = fn_sym == sym
            || (!exact_only
                && (recant_lift::parse::names(fn_sym, sym) || matches_method_sym(fn_sym, sym)));
        if matched {
            let mut body_end = idx + 1;
            while body_end < lines.len() && lines[body_end].trim() != "}" {
                body_end += 1;
            }
            let body = &lines[idx + 1..body_end];
            let named = params_with_names(line)?;
            return Some(
                named
                    .into_iter()
                    .enumerate()
                    .map(|(param_idx, (p, name))| match (p, name) {
                        (Param::Ref, Some(n)) => match checked_fields_for_ptr(
                            fn_sym,
                            param_idx,
                            false,
                            rlib_sha256,
                            &n,
                            body,
                        ) {
                            Some(fs) => Param::RefChecked(fs),
                            None => Param::Ref,
                        },
                        (Param::MutRef, Some(n)) => match checked_fields_for_ptr(
                            fn_sym,
                            param_idx,
                            true,
                            rlib_sha256,
                            &n,
                            body,
                        ) {
                            Some(fs) => Param::MutRefChecked(fs),
                            None => Param::MutRef,
                        },
                        (p, _) => p,
                    })
                    .collect(),
            );
        }
    }
    None
}

fn is_llvm_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'-')
}

fn contains_val(line: &str, val: &str) -> bool {
    let bytes = line.as_bytes();
    let vlen = val.len();
    let mut start = 0;
    while let Some(pos) = line[start..].find(val) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_llvm_ident_byte(bytes[abs - 1]);
        let after = abs + vlen;
        let after_ok = after == bytes.len() || !is_llvm_ident_byte(bytes[after]);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Strip an LLVM `; ...` comment (outside quotes) and trim whitespace.
fn strip_comment(raw: &str) -> &str {
    let mut in_quotes = false;
    for (i, b) in raw.bytes().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b';' if !in_quotes => return raw[..i].trim(),
            _ => {}
        }
    }
    raw.trim()
}

/// Split an LLVM function body into `(label, instructions)` basic blocks.
fn split_blocks<'a>(body: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut blocks: Vec<(String, Vec<&'a str>)> = Vec::new();
    for &raw in body {
        let clean = strip_comment(raw);
        if clean.is_empty() {
            continue;
        }
        let is_label = !raw.starts_with([' ', '\t']) && clean.ends_with(':');
        if is_label {
            let lbl = clean.trim_end_matches(':').trim().to_string();
            blocks.push((lbl, Vec::new()));
        } else {
            if blocks.is_empty() {
                blocks.push((String::new(), Vec::new()));
            }
            blocks.last_mut().unwrap().1.push(clean);
        }
    }
    blocks
}

fn parse_gep_stride(ty: &str) -> Option<usize> {
    let ty = ty.trim();
    match ty {
        "i8" => Some(1),
        "i16" => Some(2),
        "i32" => Some(4),
        "i64" => Some(8),
        _ => {
            let inner = ty.strip_prefix('[')?.strip_suffix(']')?;
            let (n, elem) = inner.split_once(" x ")?;
            n.trim()
                .parse::<usize>()
                .ok()?
                .checked_mul(parse_gep_stride(elem)?)
        }
    }
}

/// Pure, total LLVM value intrinsics that cannot trap, diverge, or access
/// memory through a parameter pointer.
fn is_pure_intrinsic_call(rhs: &str) -> bool {
    let rest = rhs.strip_prefix("tail ").unwrap_or(rhs);
    let Some(rest) = rest.strip_prefix("call ") else {
        return false;
    };
    let Some(at) = rest.find('@') else {
        return false;
    };
    let after_at = &rest[at + 1..];
    let Some(lp) = after_at.find('(') else {
        return false;
    };
    // Refuse if a second global symbol appears in the callee position.
    if rest[..at].contains('@') {
        return false;
    }
    let callee = &after_at[..lp];
    let Some(intr) = callee.strip_prefix("llvm.") else {
        return false;
    };
    const PURE: &[&str] = &[
        "smin.",
        "smax.",
        "umin.",
        "umax.",
        "abs.",
        "fshl.",
        "fshr.",
        "ctpop.",
        "ctlz.",
        "cttz.",
        "bswap.",
        "bitreverse.",
    ];
    PURE.iter().any(|p| intr.starts_with(p))
}

/// Non-memory, non-trapping, non-diverging SSA operations permitted along the
/// zero-input execution spine before checked loads.
fn is_total_non_mem_op(rhs: &str) -> bool {
    matches!(
        rhs.split_whitespace().next(),
        Some(
            "alloca"
                | "sext"
                | "zext"
                | "trunc"
                | "add"
                | "sub"
                | "mul"
                | "and"
                | "or"
                | "xor"
                | "shl"
                | "lshr"
                | "ashr"
                | "icmp"
                | "select"
                | "freeze"
        )
    ) || is_pure_intrinsic_call(rhs)
}

/// Parse an LLVM conditional branch `br i1 %c, label %t, label %f[, !prof ...]`.
fn parse_cond_br(line: &str) -> Option<(&str, &str, &str)> {
    let rest = line.strip_prefix("br i1 ")?;
    let mut parts = rest.split(',').map(str::trim);
    let cond = parts.next()?.split_whitespace().next()?;
    let t_lbl = parts
        .next()?
        .strip_prefix("label ")?
        .trim()
        .strip_prefix('%')?;
    let f_lbl = parts
        .next()?
        .strip_prefix("label ")?
        .trim()
        .strip_prefix('%')?;
    Some((cond, t_lbl, f_lbl))
}

/// Extract execution-ordered `(byte_offset, byte_width)` `!noundef` loads from
/// pointer parameter `param` along the unique zero-input execution spine of
/// `body`, or `None` if any pointer escapes, aliases a prior store, appears in
/// an unvisited block, follows a non-total/unproven branch, or has an
/// unguarded non-`!noundef` load.
fn checked_fields_for_ptr(
    fn_sym: &str,
    param_index: usize,
    is_mut: bool,
    rlib_sha256: Option<[u8; 32]>,
    param: &str,
    body: &[&str],
) -> Option<CheckedFields> {
    use std::collections::{HashMap, HashSet};
    let blocks = split_blocks(body);
    if blocks.is_empty() {
        return None;
    }
    let block_idx: HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, (lbl, _))| (lbl.as_str(), i))
        .collect();

    let mut ptr_off: HashMap<String, usize> = HashMap::new();
    ptr_off.insert(param.to_string(), 0);
    let mentions_ptr =
        |s: &str, ptrs: &HashMap<String, usize>| ptrs.keys().any(|p| contains_val(s, p));

    let mut fields: Vec<(usize, u8)> = Vec::new();
    let mut noundef_vals: HashSet<String> = HashSet::new();
    let mut other_loads: Vec<String> = Vec::new();
    let mut zero_false: HashSet<String> = HashSet::new();
    let mut zero_true: HashSet<String> = HashSet::new();
    let mut visited: HashSet<usize> = HashSet::new();
    let mut stored = false;

    let mut cur = 0usize;
    loop {
        if !visited.insert(cur) {
            // Loop on the spine: cannot prove a finite straight-line zero check.
            return None;
        }
        let mut next_block: Option<usize> = None;
        let mut returned = false;

        for &line in &blocks[cur].1 {
            if returned || next_block.is_some() {
                return None;
            }
            if let Some((lhs, rhs)) = line.split_once(" = ") {
                let lhs = lhs.trim();
                let rhs = rhs.trim();
                if let Some(gep_rest) = rhs.strip_prefix("getelementptr ") {
                    let mut rest = gep_rest.trim();
                    loop {
                        if let Some(r) = rest.strip_prefix("inbounds ") {
                            rest = r.trim_start();
                        } else if let Some(r) = rest.strip_prefix("nuw ") {
                            rest = r.trim_start();
                        } else if let Some(r) = rest.strip_prefix("nusw ") {
                            rest = r.trim_start();
                        } else {
                            break;
                        }
                    }
                    let Some((ty_part, after_ty)) = rest.split_once(", ptr ") else {
                        if mentions_ptr(rhs, &ptr_off) {
                            return None;
                        }
                        continue;
                    };
                    let parts: Vec<&str> = after_ty.split(',').map(str::trim).collect();
                    let base = parts
                        .first()
                        .and_then(|t| t.split_whitespace().next())
                        .unwrap_or("");
                    if let Some(&base_off) = ptr_off.get(base) {
                        let stride = parse_gep_stride(ty_part)?;
                        let idx_part = match parts.as_slice() {
                            [_, idx] => *idx,
                            _ => return None,
                        };
                        let idx_tok = idx_part.split_whitespace().last()?;
                        let off = idx_tok
                            .parse::<usize>()
                            .ok()?
                            .checked_mul(stride)?
                            .checked_add(base_off)?;
                        ptr_off.insert(lhs.to_string(), off);
                    } else if mentions_ptr(rhs, &ptr_off) {
                        return None;
                    }
                } else if let Some(load_rest) = rhs.strip_prefix("load ") {
                    let Some((ty_tok, after_ty)) = load_rest.split_once(", ptr ") else {
                        if mentions_ptr(rhs, &ptr_off) {
                            return None;
                        }
                        continue;
                    };
                    let ptr_tok = after_ty.split([',', ' ']).next().unwrap_or("").trim();
                    if let Some(&off) = ptr_off.get(ptr_tok) {
                        if stored {
                            return None;
                        }
                        let width: u8 = match ty_tok.trim() {
                            "i8" => 1,
                            "i16" => 2,
                            "i32" => 4,
                            "i64" => 8,
                            _ => return None,
                        };
                        if line.contains("!noundef") {
                            if !fields.contains(&(off, width)) {
                                fields.push((off, width));
                            }
                            noundef_vals.insert(lhs.to_string());
                        } else {
                            other_loads.push(lhs.to_string());
                        }
                    } else if mentions_ptr(rhs, &ptr_off) {
                        return None;
                    }
                } else {
                    if mentions_ptr(rhs, &ptr_off) || !is_total_non_mem_op(rhs) {
                        return None;
                    }
                    if let Some(trunc_rest) = rhs.strip_prefix("trunc ") {
                        if let Some((before_to, to_ty)) = trunc_rest.split_once(" to ")
                            && to_ty.trim() == "i1"
                        {
                            let src = before_to.split_whitespace().last().unwrap_or("");
                            if noundef_vals.contains(src) {
                                zero_false.insert(lhs.to_string());
                            }
                        }
                    } else if let Some(icmp_rest) = rhs.strip_prefix("icmp ") {
                        let icmp_rest = icmp_rest.strip_prefix("samesign ").unwrap_or(icmp_rest);
                        let toks: Vec<&str> = icmp_rest
                            .split([',', ' '])
                            .filter(|t| !t.is_empty())
                            .collect();
                        if toks.len() >= 4 {
                            let (pred, a_tok, b_tok) = (toks[0], toks[2], toks[3]);
                            let is_zero_val = |t: &str| t == "0" || noundef_vals.contains(t);
                            if is_zero_val(a_tok) && is_zero_val(b_tok) {
                                match pred {
                                    "ne" | "sgt" | "slt" | "ugt" | "ult" => {
                                        zero_false.insert(lhs.to_string());
                                    }
                                    "eq" | "sge" | "sle" | "uge" | "ule" => {
                                        zero_true.insert(lhs.to_string());
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            } else if let Some(store_rest) = line.strip_prefix("store ") {
                let (val_part, dst_part) = store_rest.split_once(", ptr ")?;
                // Storing a tracked pointer into memory escapes it.
                if mentions_ptr(val_part, &ptr_off) {
                    return None;
                }
                let dst_rest = dst_part.split_once(',').map_or("", |(_, tail)| tail);
                if mentions_ptr(dst_rest, &ptr_off) {
                    return None;
                }
                stored = true;
            } else if line == "ret" || line.starts_with("ret ") {
                if mentions_ptr(line, &ptr_off) {
                    return None;
                }
                returned = true;
            } else if let Some(lbl) = line.strip_prefix("br label %") {
                let target = lbl.split([',', ' ']).next().unwrap_or("");
                next_block = Some(*block_idx.get(target)?);
            } else if let Some((cond, t_lbl, f_lbl)) = parse_cond_br(line) {
                if mentions_ptr(line, &ptr_off) {
                    return None;
                }
                if zero_false.contains(cond) {
                    next_block = Some(*block_idx.get(f_lbl)?);
                } else if zero_true.contains(cond) {
                    next_block = Some(*block_idx.get(t_lbl)?);
                } else {
                    return None;
                }
            } else {
                // Any unrecognized side-effecting statement (e.g. void call,
                // switch, unreachable, fence) aborts the proof.
                return None;
            }
        }

        if returned {
            break;
        }
        cur = next_block?;
    }

    if fields.is_empty() {
        return None;
    }

    // No unvisited block may touch `param` or any GEP derived from it.
    for (i, (_, insts)) in blocks.iter().enumerate() {
        if visited.contains(&i) {
            continue;
        }
        for &line in insts {
            if mentions_ptr(line, &ptr_off) {
                return None;
            }
        }
    }

    // Any non-`!noundef` load (such as `Option<i16>::None`'s uninitialized
    // payload in `PidQ15`) is permitted only when every use in the function is
    // the dead arm of a `select i1 %c, ...` whose condition is proven false
    // (`zero_false`) or true (`zero_true`) once all `!noundef` fields are zero.
    for val in &other_loads {
        for (_, insts) in &blocks {
            for &line in insts {
                if let Some((lhs, _)) = line.split_once(" = ")
                    && lhs.trim() == val
                {
                    continue;
                }
                if !contains_val(line, val) {
                    continue;
                }
                let (_, rhs) = line.split_once(" = ")?;
                let sel = rhs.trim().strip_prefix("select i1 ")?;
                let parts: Vec<&str> = sel.split(',').map(str::trim).collect();
                if parts.len() < 3 {
                    return None;
                }
                let cond = parts[0].split_whitespace().next().unwrap_or("");
                let true_val = parts[1].split_whitespace().last().unwrap_or("");
                let false_val = parts[2].split_whitespace().last().unwrap_or("");
                let dead_true = zero_false.contains(cond) && true_val == val && false_val != val;
                let dead_false = zero_true.contains(cond) && false_val == val && true_val != val;
                if !dead_true && !dead_false {
                    return None;
                }
            }
        }
    }

    Some(CheckedFields::new(
        fn_sym.to_string(),
        param_index,
        is_mut,
        rlib_sha256,
        fields,
    ))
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
    let code = code_of(&funcs, call.path, is_extern)?;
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
            let compiled_ir = std::fs::read_to_string(&ir_path)
                .map_err(|e| format!("{}: {e}", ir_path.display()))?;
            let compiled_params = params_from_ir_bound(&compiled_ir, &code.name, None, true)
                .ok_or_else(|| {
                    format!(
                        "could not re-verify compiled IR for `{}` in `{}`",
                        code.name,
                        ir_path.display()
                    )
                })?;
            for (idx, p) in params.iter().enumerate() {
                match (p, compiled_params.get(idx)) {
                    (Param::RefChecked(cf), Some(Param::RefChecked(actual)))
                    | (Param::MutRefChecked(cf), Some(Param::MutRefChecked(actual))) => {
                        if actual.fields() != cf.fields() {
                            return Err(format!(
                                "checked fields for `{}` at parameter {idx} ({:?}) do not match compiled IR of `{}` ({:?})",
                                cf.symbol(),
                                cf.fields(),
                                code.name,
                                actual.fields()
                            ));
                        }
                    }
                    (Param::RefChecked(cf) | Param::MutRefChecked(cf), _) => {
                        return Err(format!(
                            "checked fields for `{}` at parameter {idx} are not proven by compiled IR of `{}`",
                            cf.symbol(),
                            code.name
                        ));
                    }
                    _ => {}
                }
            }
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

fn parse_v0_base62(bytes: &[u8], pos: &mut usize) -> Option<usize> {
    if bytes.get(*pos) == Some(&b'_') {
        *pos += 1;
        return Some(0);
    }
    let start = *pos;
    let mut acc = 0usize;
    while let Some(&b) = bytes.get(*pos) {
        if b == b'_' {
            if *pos == start {
                return None;
            }
            *pos += 1;
            return acc.checked_add(1);
        }
        let d = match b {
            b'0'..=b'9' => (b - b'0') as usize,
            b'a'..=b'z' => (b - b'a' + 10) as usize,
            b'A'..=b'Z' => (b - b'A' + 36) as usize,
            _ => return None,
        };
        acc = acc.checked_mul(62)?.checked_add(d)?;
        *pos += 1;
    }
    None
}

fn skip_v0_disambiguator(bytes: &[u8], pos: &mut usize) -> Option<()> {
    if bytes.get(*pos) == Some(&b's') {
        *pos += 1;
        parse_v0_base62(bytes, pos)?;
    }
    Some(())
}

fn parse_v0_ident<'a>(s: &'a str, pos: &mut usize) -> Option<&'a str> {
    let bytes = s.as_bytes();
    skip_v0_disambiguator(bytes, pos)?;
    if bytes.get(*pos) == Some(&b'u') {
        return None;
    }
    let first = *bytes.get(*pos)?;
    let len = if first == b'0' {
        *pos += 1;
        0usize
    } else if first.is_ascii_digit() {
        let mut n = 0usize;
        while let Some(&b) = bytes.get(*pos) {
            if !b.is_ascii_digit() {
                break;
            }
            n = n.checked_mul(10)?.checked_add((b - b'0') as usize)?;
            *pos += 1;
        }
        n
    } else {
        return None;
    };
    if bytes.get(*pos) == Some(&b'_') {
        *pos += 1;
    }
    let end = pos.checked_add(len)?;
    let ident = s.get(*pos..end)?;
    *pos = end;
    Some(ident)
}

fn parse_v0_path<'a>(
    s: &'a str,
    pos: &mut usize,
    depth: u8,
    saw_impl: &mut bool,
) -> Option<Vec<&'a str>> {
    if depth > 32 {
        return None;
    }
    let bytes = s.as_bytes();
    match *bytes.get(*pos)? {
        b'C' => {
            *pos += 1;
            let id = parse_v0_ident(s, pos)?;
            Some(vec![id])
        }
        b'M' => {
            *pos += 1;
            *saw_impl = true;
            skip_v0_disambiguator(bytes, pos)?;
            let mut dummy = false;
            let _impl_ns = parse_v0_path(s, pos, depth + 1, &mut dummy)?;
            parse_v0_path(s, pos, depth + 1, saw_impl)
        }
        b'N' => {
            *pos += 1;
            let ns = *bytes.get(*pos)?;
            if !matches!(ns, b't' | b'v') {
                return None;
            }
            *pos += 1;
            let mut segs = parse_v0_path(s, pos, depth + 1, saw_impl)?;
            let id = parse_v0_ident(s, pos)?;
            segs.push(id);
            Some(segs)
        }
        b'B' => {
            let ref_pos = *pos;
            *pos += 1;
            let target = parse_v0_base62(bytes, pos)?;
            if target >= ref_pos {
                return None;
            }
            let mut tpos = target;
            parse_v0_path(s, &mut tpos, depth + 1, saw_impl)
        }
        _ => None,
    }
}

fn parse_legacy_segments(sym: &str) -> Option<Vec<&str>> {
    let mut rest = sym.strip_prefix("_ZN")?;
    let mut segs = Vec::new();
    while !rest.is_empty() && !rest.starts_with('E') {
        let digit_end = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digit_end == 0 {
            return None;
        }
        let len: usize = rest[..digit_end].parse().ok()?;
        let body = rest.get(digit_end..digit_end.checked_add(len)?)?;
        segs.push(body);
        rest = &rest[digit_end + len..];
    }
    if rest != "E" {
        return None;
    }
    let hash = segs.pop()?;
    let hex = hash.strip_prefix('h')?;
    if hex.len() != 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(segs)
}

/// Strictly match a mangled Rust inherent method symbol (RFC 2603 v0 `_RNvM...`
/// or legacy `_ZN...17h<16hex>E`) whose exact full path equals `name` with no
/// skipped or extra intervening module segments.
fn matches_method_sym(sym: &str, name: &str) -> bool {
    let want: Vec<&str> = name.split("::").collect();
    if want.len() < 3 || want.iter().any(|s| s.is_empty()) {
        return false;
    }
    if let Some(body) = sym.strip_prefix("_R") {
        let mut pos = 0usize;
        let mut saw_impl = false;
        let Some(segs) = parse_v0_path(body, &mut pos, 0, &mut saw_impl) else {
            return false;
        };
        saw_impl && pos == body.len() && segs == want
    } else if sym.starts_with("_ZN") {
        parse_legacy_segments(sym).is_some_and(|segs| segs == want)
    } else {
        false
    }
}

/// Whether LLVM/ELF symbol `sym` strictly matches Rust target path `path`
/// under either external-rlib linking (`is_extern == true`) or local `#[path]`
/// inclusion (`harness::<path>`).
pub(crate) fn symbol_matches_target(sym: &str, path: &str, is_extern: bool) -> bool {
    let harness_path = format!("{CRATE}::{path}");
    sym == path
        || recant_lift::parse::names(sym, path)
        || matches_method_sym(sym, path)
        || (!is_extern
            && (recant_lift::parse::names(sym, &harness_path)
                || matches_method_sym(sym, &harness_path)))
}

/// The one function symbol of Rust path `path` in the harness (or external crate).
fn code_of(funcs: &[FuncSym], path: &str, is_extern: bool) -> Result<FuncSym, String> {
    let name = if is_extern {
        path.to_string()
    } else {
        format!("{CRATE}::{path}")
    };
    let found: Vec<&FuncSym> = funcs
        .iter()
        .filter(|f| recant_lift::parse::names(&f.name, &name) || matches_method_sym(&f.name, &name))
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

/// Diverging core panic callees whose execution traps via `#[panic_handler]`
/// (`ebreak`) without writing `DONE`. An untaken cold panic branch cannot hide
/// executed instructions outside `[lo, hi)` on a completed run.
fn is_panic_callee(sym: &str) -> bool {
    if let Some(rest) = sym.strip_prefix("_ZN4core") {
        return rest.starts_with("9panicking")
            || (rest.starts_with("5slice5index") && rest.contains("fail"));
    }
    let Some(mut rest) = sym.strip_prefix("_RNv") else {
        return false;
    };
    while let Some(r) = rest.strip_prefix("Nt") {
        rest = r;
    }
    let Some(rest) = rest.strip_prefix('C') else {
        return false;
    };
    let rest = rest
        .strip_prefix('s')
        .and_then(|r| r.split_once('_'))
        .map_or(rest, |(_, r)| r);
    let Some(rest) = rest.strip_prefix("4core") else {
        return false;
    };
    rest.starts_with("9panicking") || (rest.starts_with("5slice5index") && rest.contains("fail"))
}

/// Check that `code` (in `image`) neither calls nor leaves its bytes except
/// by its return or a diverging cold `core::panicking` call (module doc).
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
            0x6f if rd != 0 => {
                let sym = named(pc.wrapping_add(jal(w) as u32));
                (!is_panic_callee(&sym)).then(|| format!("calls `{sym}`"))
            }
            0x6f => out(jal(w)).and_then(|t| {
                let sym = named(t);
                (!is_panic_callee(&sym)).then(|| format!("jumps out of its code to {t:#x}"))
            }),
            0x67 if rd != 0 => match via {
                Some((_, v)) => {
                    let sym = named(v.wrapping_add((w as i32 >> 20) as u32));
                    (!is_panic_callee(&sym)).then(|| format!("calls `{sym}`"))
                }
                None => Some("calls through a register".to_string()),
            },
            // `auipc r; jr off(r)`: a jump to a known address (a tail
            // call when it leaves the code)
            0x67 if via.is_some() => via
                .map(|(_, v)| v.wrapping_add((w as i32 >> 20) as u32))
                .filter(|t| !(lo..hi).contains(t))
                .and_then(|t| {
                    let sym = named(t);
                    (!is_panic_callee(&sym)).then(|| format!("jumps out of its code to `{sym}`"))
                }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_from_define_classifies_scalar_ref_mutref_and_skips_sret() {
        assert_eq!(
            params_from_define(
                "define void @f(ptr noalias noundef writable sret([16 x i8]) align 4 %_0, i32 noundef %a, ptr noalias readonly %b, ptr noalias %c) unnamed_addr {"
            ),
            Some(vec![Param::Scalar, Param::Ref, Param::MutRef])
        );
        assert_eq!(
            params_from_define(
                "define i16 @g(i64 noundef %acc, i16 noundef signext range(i16 -10, 10) %lo, i16 noundef %hi) {"
            ),
            Some(vec![Param::Scalar, Param::Scalar, Param::Scalar])
        );
        assert_eq!(
            params_from_define(
                "define void @h(ptr noalias noundef captures(address, read_provenance) %p) {"
            ),
            Some(vec![Param::MutRef])
        );
        assert_eq!(params_from_define("define i32 @empty() {"), Some(vec![]));
    }

    #[test]
    fn panic_callee_filter_matches_only_core_panics() {
        assert!(is_panic_callee("_RNvNtCs1234_4core9panicking9panic_fmt"));
        assert!(is_panic_callee(
            "_RNvNtNtCs1234_4core5slice5index24slice_index_fail"
        ));
        assert!(is_panic_callee(
            "_ZN4core9panicking9panic_fmt17h0123456789abcdefE"
        ));
        assert!(!is_panic_callee("__divdi3"));
        assert!(!is_panic_callee(
            "_RNvNtNtCs1234_7harness4core9panicking6sneaky"
        ));
        assert!(!is_panic_callee("_RNvNtCs1234_4core3fmt5write"));
    }

    #[test]
    fn matches_method_sym_accepts_exact_paths_and_rejects_skipped_segments() {
        assert!(matches_method_sym(
            "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step",
            "recant_workloads::pid::PidQ15::step"
        ));
        assert!(matches_method_sym(
            "_RNvMNtNtCs2briYYf8Xfp_5mylib1a1bNtB2_1S4step",
            "mylib::a::b::S::step"
        ));
        assert!(matches_method_sym(
            "_ZN16recant_workloads3pid6PidQ154step17h0123456789abcdefE",
            "recant_workloads::pid::PidQ15::step"
        ));
        assert!(!matches_method_sym(
            "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step2",
            "recant_workloads::pid::PidQ15::step"
        ));
        // Nested module segment (`b` / `pid`) must NOT be silently skipped.
        assert!(!matches_method_sym(
            "_RNvMNtNtCs2briYYf8Xfp_5mylib1a1bNtB2_1S4step",
            "mylib::a::S::step"
        ));
        assert!(!matches_method_sym(
            "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step",
            "recant_workloads::PidQ15::step"
        ));
        assert!(!matches_method_sym(
            "_ZN5mylib1a1b1S4step17h0123456789abcdefE",
            "mylib::a::S::step"
        ));
    }

    #[test]
    fn params_from_ir_checks_only_noundef_fields_and_skips_inactive_option_payload() {
        let ir = r#"
define i16 @pid_step(ptr noalias noundef align 8 %self, i16 noundef %sp, i16 noundef %meas) {
start:
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 20
  %_26 = load i16, ptr %0, align 4, !noundef !1
  %1 = getelementptr inbounds nuw i8, ptr %self, i32 22
  %_27 = load i16, ptr %1, align 2, !noundef !1
  %gt = icmp sgt i16 %_26, %_27
  br i1 %gt, label %panic_blk, label %exit, !prof !2
panic_blk:
  call void @core_panic()
  unreachable
exit:
  %3 = getelementptr inbounds nuw i8, ptr %self, i32 24
  %_8.0 = load i16, ptr %3, align 8, !noundef !1
  %4 = trunc nuw i16 %_8.0 to i1
  %5 = getelementptr inbounds nuw i8, ptr %self, i32 26
  %_8.1 = load i16, ptr %5, align 2
  %.def = select i1 %4, i16 %_8.1, i16 %meas
  %_20 = load i64, ptr %self, align 8, !noundef !1
  %m = tail call noundef range(i16 -32768, 1) i16 @llvm.smin.i16(i16 %_26, i16 0)
  store i64 %_20, ptr %self, align 8
  ret i16 %.def
}
define i32 @unguarded_other(ptr noalias readonly %p) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %b = load i32, ptr %g, align 4
  %s = add i32 %a, %b
  ret i32 %s
}
define i16 @branch_option_payload(ptr noalias readonly %p) {
start:
  %tag = load i16, ptr %p, align 2, !noundef !1
  %is_some = icmp ne i16 %tag, 0
  br i1 %is_some, label %some_blk, label %none_blk
some_blk:
  %g = getelementptr inbounds nuw i8, ptr %p, i32 2
  %pay = load i16, ptr %g, align 2, !noundef !1
  ret i16 %pay
none_blk:
  ret i16 0
}
define i32 @scalar_branch_load(ptr noalias readonly %p, i32 noundef %x) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %c = icmp ne i32 %x, 0
  br i1 %c, label %t, label %f
t:
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %b = load i32, ptr %g, align 4, !noundef !1
  ret i32 %b
f:
  ret i32 %a
}
define i32 @select_ptr_escape(ptr noalias readonly %p, i1 %c) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %q = select i1 %c, ptr %p, ptr %g
  %b = load i32, ptr %q, align 4, !noundef !1
  %s = add i32 %a, %b
  ret i32 %s
}
define i32 @call_ptr_escape(ptr noalias readonly %p) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %b = call i32 @helper(ptr %p)
  %s = add i32 %a, %b
  ret i32 %s
}
define i32 @phi_ptr_escape(ptr noalias readonly %p) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  br label %next
next:
  %q = phi ptr [ %p, %start ]
  %b = load i32, ptr %q, align 4, !noundef !1
  %s = add i32 %a, %b
  ret i32 %s
}
define i32 @sdiv_before_load(ptr noalias readonly %p, i32 noundef %x) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %q = sdiv i32 %a, %x
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %b = load i32, ptr %g, align 4, !noundef !1
  %s = add i32 %q, %b
  ret i32 %s
}
"#;
        // Execution order is preserved: entry-block `(20, 2)` and `(22, 2)`
        // are checked before `exit`-block `(24, 2)` and `(0, 8)`.
        assert_eq!(
            params_from_ir(ir, "pid_step"),
            Some(vec![
                Param::MutRefChecked(CheckedFields::new(
                    "pid_step".into(),
                    0,
                    true,
                    None,
                    vec![(20, 2), (22, 2), (24, 2), (0, 8)],
                )),
                Param::Scalar,
                Param::Scalar,
            ])
        );
        // Every unsafe / unproven pattern falls back to safe ZeroInit (`Param::Ref`).
        for (sym, want) in [
            ("unguarded_other", vec![Param::Ref]),
            ("branch_option_payload", vec![Param::Ref]),
            ("scalar_branch_load", vec![Param::Ref, Param::Scalar]),
            ("select_ptr_escape", vec![Param::Ref, Param::Scalar]),
            ("call_ptr_escape", vec![Param::Ref]),
            ("phi_ptr_escape", vec![Param::Ref]),
            ("sdiv_before_load", vec![Param::Ref, Param::Scalar]),
        ] {
            assert_eq!(
                params_from_ir(ir, sym),
                Some(want),
                "{sym} must refuse RefChecked and fall back to safe ZeroInit"
            );
        }
    }

    #[test]
    fn source_for_enforces_param_index_symbol_mutability_and_rlib_mode() {
        let ir = r#"
define i32 @_RNvNtCs1234_5krate3sub4pair(ptr noalias readonly %a, ptr noalias %b) {
start:
  %va = load i32, ptr %a, align 4, !noundef !1
  %vb = load i32, ptr %b, align 4, !noundef !1
  %s = add i32 %va, %vb
  ret i32 %s
}
"#;
        let params = params_from_ir(ir, "krate::sub::pair").expect("params_from_ir");
        let Param::RefChecked(cf0) = &params[0] else {
            panic!("expected RefChecked at param 0, got {params:?}");
        };
        let Param::MutRefChecked(cf1) = &params[1] else {
            panic!("expected MutRefChecked at param 1, got {params:?}");
        };
        assert_eq!(cf0.param_index(), 0);
        assert!(!cf0.is_mut());
        assert_eq!(cf1.param_index(), 1);
        assert!(cf1.is_mut());

        // Exact match succeeds.
        assert!(
            kernel_harness::source_for(Some(Path::new("lib.rs")), "krate::sub::pair", &[], &params)
                .is_ok()
        );

        // Reusing parameter 0's CheckedFields at parameter 1 is refused.
        let reused_slot = [
            Param::RefChecked(cf0.clone()),
            Param::RefChecked(cf0.clone()),
        ];
        let err = kernel_harness::source_for(
            Some(Path::new("lib.rs")),
            "krate::sub::pair",
            &[],
            &reused_slot,
        )
        .expect_err("reused param index must fail");
        assert!(
            err.contains("belong to parameter 0, not parameter 1"),
            "{err}"
        );

        // Crate-internal call to source_for with a different function path is refused.
        let err = kernel_harness::source_for(
            Some(Path::new("lib.rs")),
            "krate::sub::other",
            &[],
            &params,
        )
        .expect_err("wrong target path must fail in source_for");
        assert!(err.contains("do not match call target"), "{err}");

        // Swapping RefChecked / MutRefChecked mutability is refused.
        let wrong_mut = [
            Param::MutRefChecked(cf0.clone()),
            Param::MutRefChecked(cf1.clone()),
        ];
        let err = kernel_harness::source_for(
            Some(Path::new("lib.rs")),
            "krate::sub::pair",
            &[],
            &wrong_mut,
        )
        .expect_err("mismatched mutability must fail");
        assert!(err.contains("mismatched mutability"), "{err}");

        // Unbound CheckedFields cannot be used with external rlib (`root: None`).
        let err = kernel_harness::source_for(None, "krate::sub::pair", &[], &params)
            .expect_err("unbound CheckedFields must fail with extern rlib");
        assert!(err.contains("not bound to an external rlib"), "{err}");

        // Rlib-bound CheckedFields cannot be used with a local root (`root: Some`).
        let bound_params = params_from_ir_bound(ir, "krate::sub::pair", Some([0x5au8; 32]), false)
            .expect("bound params");
        assert!(kernel_harness::source_for(None, "krate::sub::pair", &[], &bound_params).is_ok());
        let err = kernel_harness::source_for(
            Some(Path::new("lib.rs")),
            "krate::sub::pair",
            &[],
            &bound_params,
        )
        .expect_err("rlib-bound CheckedFields must fail with local root");
        assert!(err.contains("bound to an external rlib"), "{err}");
    }
}
