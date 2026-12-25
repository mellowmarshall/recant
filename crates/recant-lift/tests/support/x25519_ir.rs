//! Production `recant_workloads::x25519::clamp_scalar` and
//! `recant_workloads::x25519::Fe::mul` (#1201) on RV32IM LLVM IR from the
//! whole `recant-workloads` library (`key_gen_ir::ir`, `opt-level=1`,
//! `debuginfo=0`) and standalone `x25519.rs` (`debuginfo=0` and `debuginfo=2`),
//! sound near misses, and semantic IR mutants. All IR lookups are structural
//! (zero hardcoded compiler-chosen SSA names) so every test behaves
//! identically under `CARGO_INCREMENTAL=0` and `1`.

#[path = "x25519_mutants.rs"]
mod x25519_mutants;

use crate::key_gen_ir;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

#[allow(unused_imports)]
pub use x25519_mutants::{Mutant, NearMiss, mutants, near_misses};

fn compile_standalone(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-x25519-standalone-d{debuginfo}");
    crate::ir::cached_build(
        &tag,
        &[
            recant_lift::llvm::RUSTC_TARGET.as_bytes(),
            &[debuginfo],
            b"inc=1",
        ],
        || {
            let dir =
                Path::new(tmp_dir).join(format!("x25519-dbg{debuginfo}-{}", std::process::id()));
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
            let mut remap = OsString::from("--remap-path-prefix=");
            remap.push(&dir);
            remap.push("=/recant-tmp");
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
                .arg(&remap)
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
        },
    )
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
