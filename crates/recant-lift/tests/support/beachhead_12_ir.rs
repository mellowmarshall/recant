//! Real RV32IM LLVM IR fixture and single-line near-misses for the 6 new
//! beachhead kernels closing out 12/12 workload coverage (#654):
//!
//! - `poly1305::carry`: `&mut [u64; 5]` with two-word `i64` `lshr` (`1..=31`),
//!   `and`, `add`, and `mul`.
//! - `wavelet::haar_step_int`, `wavelet::d4_step1_int`, `wavelet::d4_predict_int`:
//!   integer Haar & Daubechies-4 lifting steps (`{ i32, i32 }` return and
//!   two-word `i64` `mul` + `add` + `lshr` + `trunc`).
//! - `sha256::schedule_step`, `sha256::round`: FIPS 180-4 message-schedule
//!   and 8-word compression round (`&mut [u32; 8]`).
//!
//! Shared between `recant-lift/tests/beachhead_12.rs` and
//! `recant-smt/tests/certs/beachhead_12.rs`.
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// A single-line edit to real RV32IM IR for `poly1305::carry` and the expected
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

/// Compile `chacha20`, `poly1305`, `wavelet`, and `sha256` from
/// `crates/recant-workloads/src/` as a single `#![no_std]` crate `workloads`
/// for `recant_lift::llvm::RUSTC_TARGET` with `recant_lift::llvm::RUSTC_FLAGS`.
fn build_workloads(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-beachhead12-d{debuginfo}");
    crate::ir::cached_build(
        &tag,
        &[
            recant_lift::llvm::RUSTC_TARGET.as_bytes(),
            &[debuginfo],
            b"chacha20,poly1305,wavelet,sha256",
        ],
        || {
            let dir = Path::new(tmp_dir).join(format!(
                "workloads-beachhead12-{}-{debuginfo}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("temporary directory");

            let src_path = |m: &str| {
                Path::new(manifest_dir)
                    .join(format!("../recant-workloads/src/{m}.rs"))
                    .canonicalize()
                    .unwrap_or_else(|e| panic!("{m}.rs: {e}"))
            };
            let root = format!(
                "#![no_std]\nextern crate alloc;\n\
                 #[path = {:?}]\npub mod chacha20;\n\
                 #[path = {:?}]\npub mod poly1305;\n\
                 #[path = {:?}]\npub mod wavelet;\n\
                 #[path = {:?}]\npub mod sha256;\n",
                src_path("chacha20"),
                src_path("poly1305"),
                src_path("wavelet"),
                src_path("sha256"),
            );
            let src = dir.join("lib.rs");
            std::fs::write(&src, root).expect("write lib.rs");

            let out = dir.join("workloads.ll");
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
                "rustc --emit=llvm-ir failed for beachhead12 (debuginfo={debuginfo})"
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

/// Find the mangled symbol of `workloads::<module>::<func>` in `ir`.
pub fn find_symbol(ir: &str, module: &str, func: &str) -> String {
    let mod_tok = format!("{}{module}", module.len());
    let fn_tok = format!("{}{func}", func.len());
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
        if sym.contains("9workloads") && sym.contains(&mod_tok) && sym.ends_with(&fn_tok) {
            return sym.to_string();
        }
    }
    panic!("symbol `workloads::{module}::{func}` not found in RV32IM IR");
}

fn func_span(ir: &str, sym: &str) -> (usize, usize) {
    let needle = format!("@{sym}(");
    let mut offset = 0;
    let line_start = loop {
        let rel = ir[offset..]
            .find(&needle)
            .unwrap_or_else(|| panic!("function `{sym}` not found in IR"));
        let idx = offset + rel;
        let ls = ir[..idx].rfind('\n').map_or(0, |i| i + 1);
        if ir[ls..].starts_with("define ") {
            break ls;
        }
        offset = idx + needle.len();
    };
    let end = ir[line_start..].find("\n}\n").expect("closing brace") + line_start + 3;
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

/// Four single-line real-IR near-misses of `poly1305::carry`, every one refused
/// by name by both `recant-lift` and `recant-smt`.
pub fn carry_near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = find_symbol(ir, "poly1305", "carry");
    vec![
        NearMiss {
            what: "lshr i64 by 32",
            ir: edit_line_containing(ir, &sym, "= lshr i64 %0, 26", |line| {
                line.replace(", 26", ", 32")
            }),
            lifter: "64-bit `lshr`",
            checker: "outside the two-word form",
        },
        NearMiss {
            what: "lshr i64 by 0",
            ir: edit_line_containing(ir, &sym, "= lshr i64 %0, 26", |line| {
                line.replace(", 26", ", 0")
            }),
            lifter: "64-bit `lshr`",
            checker: "outside the two-word form",
        },
        NearMiss {
            what: "xor i64 instead of and i64",
            ir: edit_line_containing(ir, &sym, "= and i64 %0, 67108863", |line| {
                line.replace("and i64", "xor i64")
            }),
            lifter: "type `i64`",
            checker: "outside the two-word form",
        },
        NearMiss {
            what: "out-of-bounds i64 offset byte 40",
            ir: edit_line_containing(ir, &sym, "ptr %h, i32 32", |line| {
                line.replace("i32 32", "i32 40")
            }),
            lifter: "byte 40 of `%h` (40 bytes)",
            checker: "an `i64` access at byte 40 of `%h` (40 bytes)",
        },
    ]
}
