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
use std::path::Path;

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

/// Find the LLVM IR `define` block for `sym` (exact symbol or Rust path) and
/// derive its harness [`Param`] shapes, upgrading pointer parameters whose
/// loads are constant-offset `!noundef` fields (with any non-`!noundef` load
/// strictly dead under a zero-checked `!noundef` discriminant, as in
/// `Option<i16>::None`) to [`Param::RefChecked`] / [`Param::MutRefChecked`].
/// Pointer parameters without verified `!noundef` field lists stay
/// [`Param::Ref`] / [`Param::MutRef`] (100% safe `ZeroInit` for scalars and
/// fixed-size arrays, refusing unverified structs at compile time).
pub fn params_from_ir(ir: &str, sym: &str) -> Option<Vec<Param>> {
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
        if fn_sym == sym
            || recant_lift::parse::names(fn_sym, sym)
            || matches_method_sym(fn_sym, sym)
        {
            let mut body_end = idx + 1;
            while body_end < lines.len() && lines[body_end].trim() != "}" {
                body_end += 1;
            }
            let body = &lines[idx + 1..body_end];
            let named = params_with_names(line)?;
            return Some(
                named
                    .into_iter()
                    .map(|(p, name)| match (p, name) {
                        (Param::Ref, Some(n)) => match checked_fields_for_ptr(fn_sym, &n, body) {
                            Some(fs) => Param::RefChecked(fs),
                            None => Param::Ref,
                        },
                        (Param::MutRef, Some(n)) => {
                            match checked_fields_for_ptr(fn_sym, &n, body) {
                                Some(fs) => Param::MutRefChecked(fs),
                                None => Param::MutRef,
                            }
                        }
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
fn checked_fields_for_ptr(fn_sym: &str, param: &str, body: &[&str]) -> Option<CheckedFields> {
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

    Some(CheckedFields::new(fn_sym.to_string(), fields))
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
    for p in params {
        if let Param::RefChecked(cf) | Param::MutRefChecked(cf) = p {
            let sym = cf.symbol();
            let harness_path = format!("{CRATE}::{}", call.path);
            let matches_call = sym == call.path
                || recant_lift::parse::names(sym, call.path)
                || matches_method_sym(sym, call.path)
                || (call.extern_rlib.is_none()
                    && (recant_lift::parse::names(sym, &harness_path)
                        || matches_method_sym(sym, &harness_path)));
            if !matches_call {
                return Err(format!(
                    "checked fields for `{sym}` do not match call target `{}`",
                    call.path
                ));
            }
        }
    }
    let krate = call.path.split("::").next().unwrap_or(call.path);
    let src = dir.join("harness.rs");
    let elf_path = dir.join("harness.elf");
    let is_extern = call.extern_rlib.is_some();
    if let Some(rlib) = call.extern_rlib {
        let rlib = rlib
            .canonicalize()
            .map_err(|e| format!("{}: {e}", rlib.display()))?;
        write(
            &src,
            &kernel_harness::source_for(None, call.path, call.args, params),
        )?;
        kernel_harness::build_with_extern(&src, &elf_path, Some((krate, &rlib)))?;
    } else {
        // the harness's `#[path]` is read from its own directory
        let root = call
            .root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", call.root.display()))?;
        write(
            &src,
            &kernel_harness::source_for(Some(&root), call.path, call.args, params),
        )?;
        kernel_harness::build(&src, &elf_path)?;
    }
    let bytes = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::memory_image(&bytes, MEMORY_BYTES).map_err(|e| e.to_string())?;
    let funcs = elf::functions(&bytes).map_err(|e| e.to_string())?;
    let code = code_of(&funcs, call.path, is_extern)?;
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

/// Match a mangled Rust inherent method symbol (`_RNvMs...` / `_ZN...`) whose
/// path segments match `name` in order (e.g. `recant_workloads::pid::PidQ15::step`).
fn matches_method_sym(sym: &str, name: &str) -> bool {
    if !(sym.starts_with("_RNvMs") || sym.starts_with("_ZN")) {
        return false;
    }
    let segs: Vec<&str> = name.split("::").collect();
    if segs.len() < 3 {
        return false;
    }
    let mut rest = sym;
    for seg in &segs {
        let tok = format!("{}{seg}", seg.len());
        let Some(pos) = rest.find(&tok) else {
            return false;
        };
        rest = &rest[pos + tok.len()..];
    }
    if sym.starts_with("_RNvMs") {
        rest.is_empty()
    } else {
        rest.strip_prefix("17h")
            .and_then(|r| r.strip_suffix('E'))
            .is_some_and(|h| h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit()))
    }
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
    fn matches_method_sym_accepts_inherent_methods_and_rejects_prefix_only() {
        assert!(matches_method_sym(
            "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step",
            "recant_workloads::pid::PidQ15::step"
        ));
        assert!(!matches_method_sym(
            "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step2",
            "recant_workloads::pid::PidQ15::step"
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
}
