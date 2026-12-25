//! Real RV32IM LLVM IR fixture and single-line near-misses for
//! `recant_workloads::pid::PidQ15::step` (#637):
//!
//! - Mixed-width constant-offset `&mut PidQ15` struct fields (`i64`, `i32`, `i16`).
//! - Two-word `i64` memory (`load i64`, `store i64`), `zext i16 to i64`,
//!   `shl i64` by constant 1..=31, and non-constant `select i1, i64, i64`.
//! - `trunc nuw`, constant-value `store`, and `!range` metadata on `load`.
//!
//! Shared between `recant-lift/tests/pid_step.rs` and
//! `recant-smt/tests/certs/pid_step.rs`.
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// A single-line edit to real RV32IM IR for `PidQ15::step` and the expected
/// refusal substrings in `recant-lift` and `recant-smt`.
pub struct NearMiss {
    /// Human-readable description of the single-line mutation.
    pub what: &'static str,
    /// The mutated full LLVM IR module.
    pub ir: String,
    /// Substring expected in `recant-lift`'s refusal.
    pub lifter: &'static str,
    /// Substring expected in `recant-smt`'s refusal.
    pub checker: &'static str,
}

/// Compile `crates/recant-workloads/src/pid.rs` as a `#![no_std]` crate for
/// `recant_lift::llvm::RUSTC_TARGET` with `recant_lift::llvm::RUSTC_FLAGS` and
/// `-C debuginfo={debuginfo}`.
fn build_workloads(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-pid-standalone-d{debuginfo}");
    crate::ir::cached_build(
        &tag,
        &[recant_lift::llvm::RUSTC_TARGET.as_bytes(), &[debuginfo]],
        || {
            let dir = Path::new(tmp_dir).join(format!(
                "workloads-pid-step-{}-{debuginfo}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("temporary directory");

            let pid = Path::new(manifest_dir)
                .join("../recant-workloads/src/pid.rs")
                .canonicalize()
                .expect("pid.rs");
            let src = dir.join("lib.rs");
            let root = format!("#![no_std]\n#[path = {pid:?}]\npub mod pid;\n");
            std::fs::write(&src, root).expect("write lib.rs");

            let out = dir.join("pid.ll");
            let mut remap = OsString::from("--remap-path-prefix=");
            remap.push(&dir);
            remap.push("=/recant-tmp");
            let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
            let ws = Path::new(manifest_dir).join("../..");
            let status = Command::new(rustc)
                .current_dir(ws)
                .arg("--crate-type=lib")
                .args(["--crate-name", "workloads", "--emit=llvm-ir"])
                .args(["--target", recant_lift::llvm::RUSTC_TARGET])
                .args(recant_lift::llvm::RUSTC_FLAGS)
                .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
                .arg(&out)
                .arg(&remap)
                .arg(&src)
                .status()
                .expect("rustc runs");
            assert!(
                status.success(),
                "rustc --emit=llvm-ir failed for pid (debuginfo={debuginfo})"
            );
            let text = std::fs::read_to_string(&out).expect("read IR");
            let _ = std::fs::remove_dir_all(&dir);
            text
        },
    )
}

pub fn ir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &IR0,
        2 => &IR2,
        _ => panic!("unsupported debuginfo={debuginfo}"),
    };
    slot.get_or_init(|| build_workloads(manifest_dir, tmp_dir, debuginfo))
}

pub fn compile_workloads(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    ir(manifest_dir, tmp_dir, debuginfo).to_string()
}

/// Find the mangled symbol name of `pid::PidQ15::step` in `ir`.
pub fn step_symbol(ir: &str) -> String {
    for line in ir.lines() {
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
        let sym = &rest[..lp];
        if sym.contains("3pid") && sym.contains("6PidQ15") && sym.contains("4step") {
            return sym.to_string();
        }
    }
    panic!("PidQ15::step symbol not found in RV32IM IR");
}

fn func_span(ir: &str, sym: &str) -> (usize, usize) {
    let needle = format!("@{sym}(");
    let idx = ir
        .find(&needle)
        .unwrap_or_else(|| panic!("function `{sym}` not found in IR"));
    let line_start = ir[..idx].rfind('\n').map_or(0, |i| i + 1);
    assert!(ir[line_start..].starts_with("define "));
    let end = ir[idx..].find("\n}\n").expect("closing brace") + idx + 3;
    (line_start, end)
}

fn edit_line_containing(
    ir: &str,
    sym: &str,
    needle: &str,
    replace_with: impl FnOnce(&str) -> String,
) -> String {
    let (s, e) = func_span(ir, sym);
    let body = &ir[s..e];
    let matches: Vec<&str> = body.lines().filter(|l| l.contains(needle)).collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly 1 line containing `{needle}` in `{sym}`:\n{body}"
    );
    let line = matches[0];
    let replacement = replace_with(line);
    let mut out = String::with_capacity(ir.len() + replacement.len());
    out.push_str(&ir[..s]);
    out.push_str(&body.replacen(line, &replacement, 1));
    out.push_str(&ir[e..]);
    out
}

fn range_tag(ir: &str, sym: &str) -> String {
    let (s, e) = func_span(ir, sym);
    let body = &ir[s..e];
    let at = body
        .find("!range !")
        .expect("!range attachment in PidQ15::step");
    let rest = &body[at..];
    let end = rest.find(',').unwrap_or(rest.len());
    rest[..end].trim().to_string()
}

/// Eight single-line real-IR near-misses of `PidQ15::step`, every one refused
/// by name by both `recant-lift` and `recant-smt`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = step_symbol(ir);
    let rtag = range_tag(ir, &sym);
    vec![
        // 1. Conflicting width at the same byte offset (i32 load at byte 20 where i16 is loaded).
        NearMiss {
            what: "conflicting width at byte 20",
            ir: edit_line_containing(ir, &sym, "= load i16, ptr %1, align 2", |line| {
                format!("  %bad = load i32, ptr %0, align 4\n{line}")
            }),
            lifter: "overlapping accesses at byte 20 (`i32`) and byte 20 (`i16`) of `%self`",
            checker: "overlapping accesses at byte 20 (`i32`) and byte 20 (`i16`) of `%self`",
        },
        // 2. Overlapping byte ranges across distinct offsets (i32 at byte 4 overlaps i64 at byte 0).
        NearMiss {
            what: "i32 at byte 4 overlapping i64 at byte 0",
            ir: edit_line_containing(ir, &sym, "= load i64, ptr %self, align 8", |line| {
                format!(
                    "{line}\n  %ovp = getelementptr inbounds nuw i8, ptr %self, i32 4\n  %ov = load i32, ptr %ovp, align 4"
                )
            }),
            lifter: "overlapping accesses at byte 4 (`i32`) and byte 0 (`i64`) of `%self`",
            checker: "overlapping accesses at byte 4 (`i32`) and byte 0 (`i64`) of `%self`",
        },
        // 3. Unaligned i64 load (byte 4 is not a multiple of 8).
        NearMiss {
            what: "unaligned i64 load at byte 4",
            ir: edit_line_containing(ir, &sym, "= load i64, ptr %self, align 8", |line| {
                format!(
                    "  %uap = getelementptr inbounds nuw i8, ptr %self, i32 4\n{}",
                    line.replace("ptr %self, align 8", "ptr %uap, align 4")
                )
            }),
            lifter: "byte 4 of `%self` (32 bytes)",
            checker: "an `i64` access at byte 4 of `%self` (32 bytes)",
        },
        // 4. Out-of-bounds field offset (byte 32 of 32-byte struct).
        NearMiss {
            what: "out-of-bounds offset byte 32",
            ir: edit_line_containing(ir, &sym, "ptr %self, i32 26", |line| {
                line.replace("i32 26", "i32 32")
            }),
            lifter: "byte 32 of `%self` (32 bytes)",
            checker: "an `i16` access at byte 32 of `%self` (32 bytes)",
        },
        // 5. `shl i64` by unsupported shift amount 32.
        NearMiss {
            what: "shl i64 by 32",
            ir: edit_line_containing(ir, &sym, "%lo = shl nsw i64", |line| {
                line.replace(", 16", ", 32")
            }),
            lifter: "64-bit `shl` `%lo` outside the two-word form",
            checker: "64-bit instruction `%lo` outside the two-word form",
        },
        // 6. `zext i8 to i64` (unsupported narrow width; only `zext i16` is in the form).
        NearMiss {
            what: "zext i8 to i64",
            ir: edit_line_containing(ir, &sym, "zext nneg i16", |line| {
                let lhs = line.split("=").next().unwrap().trim();
                let rhs_var = line
                    .split("zext nneg i16 ")
                    .nth(1)
                    .unwrap()
                    .split(" to i64")
                    .next()
                    .unwrap();
                format!("  %z8 = trunc i16 {rhs_var} to i8\n  {lhs} = zext nneg i8 %z8 to i64")
            }),
            lifter: "outside the two-word form",
            checker: "outside the two-word form",
        },
        // 7. `!range` metadata attached to `store` (gate allows `!range` only on `load`).
        NearMiss {
            what: "!range metadata on store",
            ir: edit_line_containing(ir, &sym, "store i16 1, ptr %3, align 8", |line| {
                format!("{line}, {rtag}")
            }),
            lifter: "on `store`",
            checker: "on `store`",
        },
        // 8. Width-mismatched constant store at byte 24 (i32 store over i16 load).
        NearMiss {
            what: "i32 constant store over i16 field at byte 24",
            ir: edit_line_containing(ir, &sym, "store i16 1, ptr %3, align 8", |line| {
                line.replace("store i16 1", "store i32 1")
            }),
            lifter: "overlapping accesses at byte 24 (`i32`) and byte 24 (`i16`) of `%self`",
            checker: "overlapping accesses at byte 24 (`i32`) and byte 24 (`i16`) of `%self`",
        },
    ]
}

/// The `declare` of `@llvm.lifetime.start.p0` and its attribute group in
/// `ir`, each one module line changed (#991): `PidQ15::step`'s panic block
/// (`core::cmp::Ord::clamp`'s, inlined) holds the lifetime markers the
/// panic pass drops before the gate, and `llvm-as` rejects each line.
/// (what, the module, the text both refusals hold).
pub fn lifetime_near_misses(ir: &str) -> Vec<(&'static str, String, &'static str)> {
    let decl = ir
        .lines()
        .find(|l| l.starts_with("declare void @llvm.lifetime.start.p0("))
        .expect("the lifetime declaration");
    let group = decl.rsplit(' ').next().expect("its group");
    let attrs = ir
        .lines()
        .find(|l| l.starts_with(&format!("attributes {group} = {{ ")))
        .expect("its attribute group");
    let with = |from: &str, to: &str| ir.replacen(from, to, 1);
    vec![
        (
            "the lifetime declaration with no parameter",
            with(
                decl,
                &format!("declare void @llvm.lifetime.start.p0() {group}"),
            ),
            "the declaration of `@llvm.lifetime.start.p0`: a line of no allowed shape",
        ),
        (
            "the lifetime declaration with an `i32` parameter",
            with(decl, &decl.replacen("(ptr ", "(i32 ", 1)),
            "the declaration of `@llvm.lifetime.start.p0`: a line of no allowed shape",
        ),
        (
            "the lifetime declaration's group `returns_twice`",
            with(attrs, &attrs.replacen(" }", " returns_twice }", 1)),
            "of `@llvm.lifetime.start.p0`: a line of no allowed shape: `attributes",
        ),
    ]
}
