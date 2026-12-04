//! Production `recant_workloads::x25519::clamp_scalar` and
//! `recant_workloads::x25519::Fe::mul` (#1201) on RV32IM LLVM IR from the
//! whole `recant-workloads` library (`key_gen_ir::ir`, `opt-level=1`,
//! `debuginfo=0`) and standalone `x25519.rs` (`debuginfo=0` and `debuginfo=2`),
//! sound near misses, and semantic IR mutants. All IR lookups are structural
//! (zero hardcoded compiler-chosen SSA names) so every test behaves
//! identically under `CARGO_INCREMENTAL=0` and `1`.

use crate::key_gen_ir;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

fn compile_standalone(manifest_dir: &str, tmp_dir: &str, debuginfo: u32) -> String {
    let dir = Path::new(tmp_dir).join(format!("x25519-dbg{debuginfo}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temporary directory");
    let src = Path::new(manifest_dir)
        .join("../recant-workloads/src/x25519.rs")
        .canonicalize()
        .expect("x25519.rs");
    let lib = dir.join("lib.rs");
    let root = format!("#![no_std]\n#[path = {src:?}]\npub mod x25519;\n");
    std::fs::write(&lib, root).expect("write lib.rs");
    let out = dir.join(format!("x25519_dbg{debuginfo}.ll"));
    let inc = dir.join("inc");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let status = Command::new(rustc)
        .current_dir(Path::new(manifest_dir).join("../.."))
        .args(["--crate-type=lib", "--crate-name", "recant_workloads"])
        .args([
            "--emit=llvm-ir",
            "--target",
            recant_lift::llvm::RUSTC_TARGET,
        ])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", &format!("debuginfo={debuginfo}")])
        .args(["-C", &format!("incremental={}", inc.display())])
        .args(["-o"])
        .arg(&out)
        .arg(&lib)
        .status()
        .expect("rustc runs");
    assert!(
        status.success(),
        "rustc --emit=llvm-ir (dbg{debuginfo}) failed"
    );
    let text = std::fs::read_to_string(&out).expect("read standalone IR");
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// Standalone `crates/recant-workloads/src/x25519.rs` compiled for RV32IM at
/// `opt-level=1` with `debuginfo=0` (emits both `clamp_scalar` and `Fe::mul`
/// deterministically regardless of outer `CARGO_INCREMENTAL`).
pub fn standalone_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_standalone(manifest_dir, tmp_dir, 0))
}

/// Standalone `crates/recant-workloads/src/x25519.rs` compiled for RV32IM at
/// `opt-level=1` with `debuginfo=2`.
pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_standalone(manifest_dir, tmp_dir, 2))
}

/// `x25519::clamp_scalar`'s symbol in `ir` if emitted (omitted by `rustc` in
/// whole-crate `recant-workloads` when `CARGO_INCREMENTAL=0`).
pub fn try_clamp_scalar(ir: &str) -> Option<String> {
    let want = "16recant_workloads6x2551912clamp_scalar";
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with(want))
        .map(str::to_string)
}

/// `x25519::clamp_scalar`'s symbol in `ir`.
pub fn clamp_scalar(ir: &str) -> String {
    try_clamp_scalar(ir).expect("no symbol `recant_workloads::x25519::clamp_scalar`")
}

/// `x25519::Fe::mul`'s symbol in `ir`.
pub fn fe_mul(ir: &str) -> String {
    let want = "16recant_workloads6x25519NtB2_2Fe3mul";
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with(want))
        .expect("no symbol `recant_workloads::x25519::Fe::mul`")
        .to_string()
}

fn unique_line<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let lines: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(
        lines.len(),
        1,
        "expected one `{what}` line, found {}",
        lines.len()
    );
    lines[0]
}

fn first_line<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    body.lines()
        .find(|l| pred(l))
        .unwrap_or_else(|| panic!("expected a `{what}` line"))
}

fn edit_fn(ir: &str, sym: &str, needle: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, needle, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn lhs_name(line: &str) -> &str {
    line.trim_start()
        .split_once(" = ")
        .unwrap_or_else(|| panic!("expected assignment in `{line}`"))
        .0
}

fn param_names(def: &str) -> Vec<String> {
    let after = def.split_once('(').expect("params").1;
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, c) in after.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => {
                if let Some(tok) = after[start..i].split_whitespace().last() {
                    out.push(tok.to_string());
                }
                break;
            }
            ')' => depth -= 1,
            ',' if depth == 0 => {
                if let Some(tok) = after[start..i].split_whitespace().last() {
                    out.push(tok.to_string());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

/// A one-line edit of the real IR, the function both readers read, and the
/// text both refusals must name.
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
}

fn bang_nums(s: &str) -> Vec<&str> {
    let (b, mut q, mut i, mut out) = (s.as_bytes(), false, 0, Vec::new());
    while i < b.len() {
        if b[i] == b'"' {
            q = !q;
        } else if !q && b[i] == b';' {
            break;
        } else if !q && b[i] == b'!' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            let n = b[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
            out.push(&s[i + 1..i + 1 + n]);
            i += n;
        }
        i += 1;
    }
    out
}

fn attr_groups(s: &str) -> Vec<&str> {
    let (b, mut q, mut i, mut out) = (s.as_bytes(), false, 0, Vec::new());
    while i < b.len() {
        if b[i] == b'"' {
            q = !q;
        } else if !q && b[i] == b';' {
            break;
        } else if !q && b[i] == b'#' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            let n = b[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
            out.push(&s[i + 1..i + 1 + n]);
            i += n;
        }
        i += 1;
    }
    out
}

/// Extract a self-contained single-function module containing `sym`, the
/// target header lines, only the `declare`s, `attributes #N`, and `!N`
/// metadata lines transitively referenced by `sym`. Used for fast near-miss
/// and semantic-mutant checks without re-gating the full 7.7 MB crate IR.
pub fn slice_module(ir: &str, sym: &str) -> String {
    let head: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("source_filename") || l.starts_with("target "))
        .collect();
    let body = key_gen_ir::body(ir, sym);
    let body_lines: Vec<&str> = body.lines().collect();

    let mut callees: BTreeSet<&str> = BTreeSet::new();
    for line in body_lines.iter().skip(1) {
        let mut rest = *line;
        while let Some((_, after)) = rest.split_once('@') {
            let end = after
                .find(|c: char| !matches!(c, 'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '.' | '$'))
                .unwrap_or(after.len());
            if end > 0 {
                callees.insert(&after[..end]);
            }
            rest = &after[end..];
        }
    }

    let decls: Vec<&str> = ir
        .lines()
        .filter(|l| {
            l.starts_with("declare ")
                && l.split_once('@')
                    .and_then(|(_, r)| r.split_once('('))
                    .is_some_and(|(name, _)| callees.contains(name))
        })
        .collect();

    let mut groups: BTreeSet<&str> = BTreeSet::new();
    for line in body_lines.iter().chain(&decls) {
        groups.extend(attr_groups(line));
    }
    let attrs: Vec<&str> = ir
        .lines()
        .filter(|l| {
            l.strip_prefix("attributes #")
                .and_then(|r| r.split_once(" ="))
                .is_some_and(|(id, _)| groups.contains(id.trim()))
        })
        .collect();

    let meta_defs: BTreeMap<&str, (usize, &str)> = ir
        .lines()
        .filter(|l| l.starts_with('!'))
        .enumerate()
        .filter_map(|(i, l)| {
            l.split_once('=')
                .and_then(|(h, _)| Some((h.trim().strip_prefix('!')?, (i, l))))
        })
        .filter(|(id, _)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .collect();

    let mut stack: Vec<&str> = body_lines
        .iter()
        .chain(&decls)
        .flat_map(|l| bang_nums(l))
        .collect();
    let (mut seen, mut keep) = (BTreeSet::new(), BTreeMap::new());
    while let Some(id) = stack.pop() {
        if seen.insert(id)
            && let Some(&(ord, ml)) = meta_defs.get(id)
        {
            keep.insert(ord, ml);
            stack.extend(bang_nums(ml));
        }
    }

    let mut out = String::new();
    for section in [head, body_lines, decls, attrs, keep.into_values().collect()] {
        if !section.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&section.join("\n"));
            out.push('\n');
        }
    }
    out
}

/// Sound near misses covering every new production and invariant added for
/// `x25519::clamp_scalar` and `x25519::Fe::mul`, each refused by name in BOTH
/// readers.
pub fn near_misses(clamp_ir: &str, mul_ir: &str) -> Vec<NearMiss> {
    let clamp_sym = clamp_scalar(clamp_ir);
    let mul_sym = fe_mul(mul_ir);
    let clamp_mod = slice_module(clamp_ir, &clamp_sym);
    let mul_mod = slice_module(mul_ir, &mul_sym);
    let clamp_ir = clamp_mod.as_str();
    let mul_ir = mul_mod.as_str();
    let clamp_body = key_gen_ir::body(clamp_ir, &clamp_sym);
    let mul_body = key_gen_ir::body(mul_ir, &mul_sym);

    let clamp_def = unique_line(clamp_body, "clamp define", |l| l.starts_with("define "));
    let clamp_gep31 = unique_line(clamp_body, "clamp gep 31", |l| {
        l.contains("getelementptr inbounds nuw i8,") && l.trim_end().ends_with(", i32 31")
    });

    let mul_def = unique_line(mul_body, "mul define", |l| l.starts_with("define "));
    let mul_params = param_names(mul_def);
    assert_eq!(mul_params.len(), 3, "Fe::mul takes (%_0, %self, %o)");
    let (ret_slot, self_param) = (&mul_params[0], &mul_params[1]);
    let alloca_line = unique_line(mul_body, "mul alloca [80 x i8]", |l| {
        l.contains(" = alloca [80 x i8],")
    });
    let t_name = lhs_name(alloca_line);
    let memset_line = unique_line(mul_body, "mul memset", |l| {
        l.contains("@llvm.memset.p0.i32(")
    });
    let neg80_line = first_line(mul_body, "mul gep -80", |l| {
        l.contains("getelementptr i8, ptr ") && l.trim_end().ends_with(", i32 -80")
    });
    let neg16_line = unique_line(mul_body, "mul gep -16", |l| {
        l.contains("getelementptr i8, ptr ") && l.trim_end().ends_with(", i32 -16")
    });
    let pos64_line = first_line(mul_body, "mul gep 64", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {t_name}, i32 64"
        ))
    });
    let gep16_bb6 = unique_line(mul_body, "mul bb6 gep 16", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {t_name}, i32 16"
        ))
    });
    let first_mul_u64 = first_line(mul_body, "first mul nuw i128", |l| {
        l.contains(" = mul nuw i128 ")
    });
    let mul_rhs_args: Vec<&str> = first_mul_u64
        .split_once(" = mul nuw i128 ")
        .expect("mul args")
        .1
        .split(',')
        .map(str::trim)
        .collect();
    assert_eq!(mul_rhs_args.len(), 2);
    let (mul_lhs, mul_rhs) = (mul_rhs_args[0], mul_rhs_args[1]);
    let first_store128 = first_line(mul_body, "first store i128", |l| {
        l.trim_start().starts_with("store i128 ")
    });
    let store128_ptr = first_store128
        .split_once(", ptr ")
        .and_then(|(_, r)| r.split_once(','))
        .expect("store128 ptr")
        .0
        .trim();

    let nm = |what, read: &String, edited: String, names: &str| NearMiss {
        what,
        ir: edited,
        read: read.clone(),
        names: names.to_string(),
    };

    vec![
        nm(
            "out-of-bounds negative byte GEP (-96 instead of -80)",
            &mul_sym,
            edit_fn(mul_ir, &mul_sym, neg80_line, (", i32 -80", ", i32 -96")),
            &format!("an access of 16 bytes at offset -16 of `{t_name}`, past its 80 bytes"),
        ),
        nm(
            "out-of-bounds negative byte GEP (-32 instead of -16)",
            &mul_sym,
            edit_fn(mul_ir, &mul_sym, neg16_line, (", i32 -16", ", i32 -32")),
            &format!("an access of 16 bytes at offset -16 of `{t_name}`, past its 80 bytes"),
        ),
        nm(
            "out-of-bounds positive byte GEP (80 on [80 x i8])",
            &mul_sym,
            edit_fn(mul_ir, &mul_sym, pos64_line, (", i32 64", ", i32 80")),
            &format!("an access of 16 bytes at offset 80 of `{t_name}`, past its 80 bytes"),
        ),
        nm(
            "misaligned i128 local load (offset 12)",
            &mul_sym,
            edit_fn(mul_ir, &mul_sym, gep16_bb6, (", i32 16", ", i32 12")),
            &format!("a misaligned `i128` access at offset 12 of `{t_name}`"),
        ),
        nm(
            "partial overlapping i128 local load (offset 8)",
            &mul_sym,
            edit_fn(mul_ir, &mul_sym, gep16_bb6, (", i32 16", ", i32 8")),
            "a partial `i128` load",
        ),
        nm(
            "unset i128 local load (deleted memset)",
            &mul_sym,
            edit_fn(mul_ir, &mul_sym, memset_line, (memset_line, "")),
            &format!("a load of a byte of `{t_name}` no store set"),
        ),
        nm(
            "store i128 into readonly parameter",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                first_store128,
                (
                    &format!(", ptr {store128_ptr},"),
                    &format!(", ptr {self_param},"),
                ),
            ),
            &format!("a store into `{self_param}`, which is `readonly`"),
        ),
        nm(
            "store i128 into non-local sret parameter",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                first_store128,
                (
                    &format!(", ptr {store128_ptr},"),
                    &format!(", ptr {ret_slot},"),
                ),
            ),
            &format!("a store of `i128` into `{ret_slot}`, no local array"),
        ),
        nm(
            "two-local udiv i128 refused (#1211: any two-local product lifts)",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                first_mul_u64,
                (
                    &format!("mul nuw i128 {mul_lhs}, {mul_rhs}"),
                    &format!("udiv i128 {mul_lhs}, {mul_rhs}"),
                ),
            ),
            "`udiv i128`",
        ),
        nm(
            "mixed sext i32 const * zext i64 mul i128 refused",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                first_mul_u64,
                (
                    first_mul_u64,
                    &format!(
                        "  %mix.s = sext i32 7 to i128\n{}",
                        first_mul_u64.replacen(
                            &format!("mul nuw i128 {mul_lhs}, {mul_rhs}"),
                            &format!("mul nuw i128 %mix.s, {mul_rhs}"),
                            1
                        )
                    ),
                ),
            ),
            "`sext i32`",
        ),
        nm(
            "mixed sext i32 local srem zext i64 i128 refused (#1211: their product lifts)",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                first_mul_u64,
                (
                    first_mul_u64,
                    &format!(
                        "  %mix.i32 = trunc i128 {mul_lhs} to i32\n  %mix.s = sext i32 %mix.i32 to i128\n{}",
                        first_mul_u64.replacen(
                            &format!("mul nuw i128 {mul_lhs}, {mul_rhs}"),
                            &format!("srem i128 %mix.s, {mul_rhs}"),
                            1
                        )
                    ),
                ),
            ),
            "`srem i128`",
        ),
        nm(
            "constant-lhs mul nuw i128 refused",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                first_mul_u64,
                (
                    &format!("mul nuw i128 {mul_lhs}, {mul_rhs}"),
                    &format!("mul nuw i128 5, {mul_rhs}"),
                ),
            ),
            "`mul i128`",
        ),
        nm(
            "unsupported calling convention (internal without fastcc)",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                mul_def,
                ("define internal fastcc void", "define internal void"),
            ),
            "a `define` line with `internal`",
        ),
        nm(
            "dead_on_return out of LLVM attribute order",
            &mul_sym,
            edit_fn(
                mul_ir,
                &mul_sym,
                mul_def,
                (
                    "captures(none) dead_on_return dereferenceable(40)",
                    "dead_on_return captures(none) dereferenceable(40)",
                ),
            ),
            "a `define` line of no production's order",
        ),
        nm(
            "clamp_scalar out-of-bounds byte GEP (32 on [32 x i8])",
            &clamp_sym,
            edit_fn(clamp_ir, &clamp_sym, clamp_gep31, (", i32 31", ", i32 32")),
            "an access of 1 bytes at offset 32",
        ),
        nm(
            "clamp_scalar initializes((0, 33)) past 32-byte sret",
            &clamp_sym,
            edit_fn(
                clamp_ir,
                &clamp_sym,
                clamp_def,
                ("initializes((0, 32))", "initializes((0, 33))"),
            ),
            "invalid `initializes((0, 33))` for 32 bytes",
        ),
    ]
}

/// Real semantic IR mutants across `x25519::clamp_scalar` and `x25519::Fe::mul`
/// that lift cleanly, preserve byte-for-byte reader parity, and disagree with
/// native execution.
pub struct Mutant {
    pub what: &'static str,
    pub fn_name: &'static str,
    pub sym: String,
    pub ir: String,
}

pub fn mutants(clamp_ir: &str, mul_ir: &str) -> Vec<Mutant> {
    let clamp_sym = clamp_scalar(clamp_ir);
    let mul_sym = fe_mul(mul_ir);
    let clamp_mod = slice_module(clamp_ir, &clamp_sym);
    let mul_mod = slice_module(mul_ir, &mul_sym);
    let clamp_ir = clamp_mod.as_str();
    let mul_ir = mul_mod.as_str();
    let clamp_body = key_gen_ir::body(clamp_ir, &clamp_sym);
    let mul_body = key_gen_ir::body(mul_ir, &mul_sym);

    let clamp_low = unique_line(clamp_body, "clamp low-byte mask -8", |l| {
        l.contains(" = and i8 ") && l.trim_end().ends_with(", -8")
    });
    let clamp_hi_set = unique_line(clamp_body, "clamp high-byte or 64", |l| {
        l.contains(" = or disjoint i8 ") && l.trim_end().ends_with(", 64")
    });
    let mul_fold19 = unique_line(mul_body, "Fe::mul final fold * 19", |l| {
        l.contains(" = mul nuw nsw i128 ") && l.trim_end().ends_with(", 19")
    });
    let mul_c_shift = unique_line(mul_body, "Fe::mul top carry lshr 51", |l| {
        l.contains(" = lshr i128 ") && l.trim_end().ends_with(", 51") && l.contains("%c.")
    });
    let mul_mask51 = mul_body
        .lines()
        .rev()
        .find(|l| l.contains(" = and i128 ") && l.trim_end().ends_with(", 2251799813685247"))
        .expect("Fe::mul final MASK51");

    vec![
        Mutant {
            what: "clamp_scalar alters low-byte mask (-8 -> -16)",
            fn_name: "x25519::clamp_scalar",
            sym: clamp_sym.clone(),
            ir: edit_fn(clamp_ir, &clamp_sym, clamp_low, (", -8", ", -16")),
        },
        Mutant {
            what: "clamp_scalar sets bit 255 instead of bit 254 (64 -> -128)",
            fn_name: "x25519::clamp_scalar",
            sym: clamp_sym,
            ir: edit_fn(
                clamp_ir,
                &clamp_scalar(clamp_ir),
                clamp_hi_set,
                (", 64", ", -128"),
            ),
        },
        Mutant {
            what: "Fe::mul alters folding factor (19 -> 17)",
            fn_name: "x25519::Fe::mul",
            sym: mul_sym.clone(),
            ir: edit_fn(mul_ir, &mul_sym, mul_fold19, (", 19", ", 17")),
        },
        Mutant {
            what: "Fe::mul alters carry shift (51 -> 50)",
            fn_name: "x25519::Fe::mul",
            sym: mul_sym.clone(),
            ir: edit_fn(mul_ir, &mul_sym, mul_c_shift, (", 51", ", 50")),
        },
        Mutant {
            what: "Fe::mul alters limb mask (MASK51 -> MASK50)",
            fn_name: "x25519::Fe::mul",
            sym: mul_sym.clone(),
            ir: edit_fn(
                mul_ir,
                &mul_sym,
                mul_mask51,
                (", 2251799813685247", ", 1125899906842623"),
            ),
        },
    ]
}
