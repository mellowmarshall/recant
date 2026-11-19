//! Shared RV32IM IR compiler and real-IR near-misses for `pid::round_sat` and
//! `fft::quarter_cos_q15` (#631): compiles the workloads crate's own `pid.rs`
//! and `fft.rs` for `recant_lift::llvm::RUSTC_TARGET` (`debuginfo=0` and
//! `debuginfo=2`), and produces single-line near-misses on the real rustc IR.
#![allow(dead_code)]

use std::fmt::Write;
use std::path::Path;
use std::process::Command;

/// Path of `pid::round_sat` inside the standalone `workloads` crate.
pub const PID_PATH: &str = "workloads::pid::round_sat";

/// Path of `fft::quarter_cos_q15` inside the standalone `workloads` crate.
pub const FFT_PATH: &str = "workloads::fft::quarter_cos_q15";

/// One real-IR near-miss constructed by a single-line edit.
pub struct NearMiss {
    /// Short name of the near-miss.
    pub what: &'static str,
    /// Target function path in the edited IR.
    pub path: &'static str,
    /// The edited LLVM IR.
    pub ir: String,
    /// Substring expected in `recant_lift`'s refusal.
    pub lifter: &'static str,
    /// Substring expected in `recant_smt::llvm_ir::read`'s refusal (when
    /// reader-refused; `None` when the checker reads the IR and Z3 refutes it).
    pub checker: Option<&'static str>,
}

/// Generate `fft_table.rs` (identical to `crates/recant-workloads/build.rs`)
/// and compile `pid.rs` + `fft.rs` as crate `workloads` for RV32IM.
pub fn compile_workloads(manifest: &str, tmp: &str, debuginfo: u8) -> String {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = Path::new(tmp).join(format!(
        "workloads-pid-fft-{}-{debuginfo}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temporary directory");

    // Generate `fft_table.rs` for `include!(concat!(env!("OUT_DIR"), "/fft_table.rs"))`.
    let len = 1usize << 12;
    let mut table = format!(
        "pub const MAX_LOG2: u32 = 12;\nconst QUARTER_COS_Q15: [i16; {}] = [\n",
        len / 4 + 1
    );
    for k in 0..=len / 4 {
        let theta = 2.0 * std::f64::consts::PI * k as f64 / len as f64;
        let c = (32767.0 * theta.cos()).round() as i16;
        writeln!(table, "    {c},").expect("write table");
    }
    table.push_str("];\n");
    std::fs::write(dir.join("fft_table.rs"), table).expect("write fft_table.rs");

    let base = Path::new(manifest).join("../recant-workloads/src");
    let pid = base.join("pid.rs").canonicalize().expect("pid.rs");
    let fft = base.join("fft.rs").canonicalize().expect("fft.rs");
    let src = dir.join("lib.rs");
    let root = format!(
        "#![no_std]\nextern crate alloc;\n#[path = {pid:?}]\npub mod pid;\n#[path = {fft:?}]\npub mod fft;\n"
    );
    std::fs::write(&src, root).expect("write lib.rs");

    let out = dir.join("workloads.ll");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let ws = Path::new(manifest).join("../..");
    let status = Command::new(rustc)
        .current_dir(ws)
        .env("OUT_DIR", &dir)
        .arg("--crate-type=lib")
        .args(["--crate-name", "workloads", "--emit=llvm-ir"])
        .args(["--target", recant_lift::llvm::RUSTC_TARGET])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
        .arg(&out)
        .arg(&src)
        .status()
        .expect("rustc runs");
    assert!(
        status.success(),
        "rustc --emit=llvm-ir failed for pid+fft (debuginfo={debuginfo})"
    );
    let text = std::fs::read_to_string(&out).expect("read IR");
    std::fs::remove_dir_all(&dir).ok();
    text
}

/// Extract `(start_byte, end_byte)` of the function whose `define` line
/// contains `needle` (e.g., `3pid9round_sat`).
fn func_span(ir: &str, needle: &str) -> (usize, usize) {
    let mut pos = 0;
    while let Some(rel) = ir[pos..].find(needle) {
        let idx = pos + rel;
        let line_start = ir[..idx].rfind('\n').map_or(0, |i| i + 1);
        if ir[line_start..].starts_with("define ") {
            let end = ir[idx..].find("\n}\n").expect("closing brace") + idx + 3;
            return (line_start, end);
        }
        pos = idx + needle.len();
    }
    panic!("function `{needle}` not found in IR");
}

/// Replace the single occurrence of `from` with `to` inside the function
/// identified by `needle`.
fn edit_func(ir: &str, needle: &str, from: &str, to: &str) -> String {
    let (s, e) = func_span(ir, needle);
    let body = &ir[s..e];
    assert_eq!(
        body.matches(from).count(),
        1,
        "expected exactly 1 occurrence of `{from}` in `{needle}`:\n{body}"
    );
    let mut out = String::with_capacity(ir.len() + to.len());
    out.push_str(&ir[..s]);
    out.push_str(&body.replacen(from, to, 1));
    out.push_str(&ir[e..]);
    out
}

/// Find the first `@alloc_...` global referenced in the function `needle`.
fn first_alloc_global(ir: &str, needle: &str) -> String {
    let (s, e) = func_span(ir, needle);
    let body = &ir[s..e];
    let at = body.find("@alloc_").expect("panic_fmt @alloc_ global");
    let rest = &body[at..];
    let len = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '@'))
        .unwrap_or(rest.len());
    rest[..len].to_string()
}

/// The seven real-IR near-misses covering Parts A, B, and C:
/// 5 refused by both readers by name, and 2 refused by `recant-lift` and
/// refuted by Z3 (`lift-rule cfg load bound` and `lift`).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let alloc_g = first_alloc_global(ir, "3pid9round_sat");
    vec![
        // 1. Panic-path alloca loaded in the normal block: `panic_alloca`
        // refuses to strip `%min1.i`, so the gate refuses the `alloca` itself.
        NearMiss {
            what: "panic alloca read in normal block",
            path: PID_PATH,
            ir: edit_func(
                ir,
                "3pid9round_sat",
                "  %_6 = add i64 %acc, 32768",
                "  %leak = load i64, ptr %min1.i, align 8\n  %_6 = add i64 %acc, 32768",
            ),
            lifter: "store i64 %_0.i.i, ptr %min1.i, align 8",
            checker: Some("store i64 %_0.i.i, ptr %min1.i, align 8"),
        },
        // 2. Panic block stores to a non-panic pointer (global).
        NearMiss {
            what: "panic block stores to global",
            path: PID_PATH,
            ir: edit_func(
                ir,
                "3pid9round_sat",
                "store i64 %_0.i.i, ptr %min1.i, align 8",
                &format!("store i64 %_0.i.i, ptr {alloc_g}, align 8"),
            ),
            lifter: "a line of no allowed shape",
            checker: Some("a line of no allowed shape"),
        },
        // 3. `sext i8 to i64` (unsupported narrow width).
        NearMiss {
            what: "sext i8 to i64",
            path: PID_PATH,
            ir: edit_func(
                ir,
                "3pid9round_sat",
                "  %_0.i.i = sext i16 %lo to i64",
                "  %lo8 = trunc i16 %lo to i8\n  %_0.i.i = sext i8 %lo8 to i64",
            ),
            lifter: "64-bit `sext` `%_0.i.i` outside the two-word form",
            checker: Some("64-bit instruction `%_0.i.i` outside the two-word form"),
        },
        // 4. `icmp sle i64` (unsupported signed predicate).
        NearMiss {
            what: "icmp sle i64",
            path: PID_PATH,
            ir: edit_func(
                ir,
                "3pid9round_sat",
                "  %_7.i = icmp slt i64 %_5, %_0.i.i",
                "  %_7.i = icmp sle i64 %_5, %_0.i.i",
            ),
            lifter: "64-bit `icmp` `%_7.i` outside the two-word form",
            checker: Some("64-bit instruction `%_7.i` outside the two-word form"),
        },
        // 5. Width-mismatched `range(i32 ...)` on `i64` `smin` operand.
        NearMiss {
            what: "range width mismatch on smin",
            path: PID_PATH,
            ir: edit_func(ir, "3pid9round_sat", "range(i64 ", "range(i32 "),
            lifter: "a line of no allowed shape",
            checker: Some("a line of no allowed shape"),
        },
        // 6. Off-by-one table bound `icmp ult i32 %0, 1026` on 1025-entry table.
        NearMiss {
            what: "table bound off-by-one (1026 on 1025-entry table)",
            path: FFT_PATH,
            ir: edit_func(
                ir,
                "3fft15quarter_cos_q15",
                "  %_2 = icmp ult i32 %0, 1025",
                "  %_2 = icmp ult i32 %0, 1026",
            ),
            lifter: "below the 1025 words from there",
            checker: None,
        },
        // 7. Inverted panic branch on table load.
        NearMiss {
            what: "table bound inverted branch",
            path: FFT_PATH,
            ir: edit_func(
                ir,
                "3fft15quarter_cos_q15",
                "  br i1 %_2, label %bb5, label %bb2",
                "  br i1 %_2, label %bb2, label %bb5",
            ),
            lifter: "below the 1025 words from there",
            checker: None,
        },
    ]
}
