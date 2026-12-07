//! Shared RV32IM IR compiler and real-IR near-misses for `xcorr::fft_len`
//! (#640): compiles the workloads crate's own `xcorr.rs` (with `fft.rs` and
//! the production `build.rs`-generated `fft_table.rs`) for
//! `recant_lift::llvm::RUSTC_TARGET` (`debuginfo=0` and `debuginfo=2`), and
//! produces single-line near-misses on the real rustc IR.
#![allow(dead_code)]

/// Path of `xcorr::fft_len` inside the standalone `workloads` crate.
pub const XCORR_FFT_LEN_PATH: &str = "workloads::xcorr::fft_len";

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
    /// Substring expected in `recant_smt::llvm_ir::read`'s refusal.
    pub checker: &'static str,
}

/// Generate `fft_table.rs` via `crates/recant-workloads/build.rs` and compile
/// `xcorr.rs` + `fft.rs` as crate `workloads` for RV32IM.
pub fn compile_workloads(manifest: &str, tmp: &str, debuginfo: u8) -> String {
    crate::pid_fft_ir::compile_modules(manifest, tmp, debuginfo, &["fft", "xcorr"])
}

/// Extract `(start_byte, end_byte)` of the function whose `define` line
/// contains `needle` (e.g. `5xcorr7fft_len`).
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

/// Six single-line real-IR near-misses on `xcorr::fft_len`, refused by name
/// in both `recant-lift` and `recant-smt`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    vec![
        // 1. `llvm.usub.sat.i64` (unsupported width; only i32 is accepted)
        NearMiss {
            what: "llvm.usub.sat.i64",
            path: XCORR_FFT_LEN_PATH,
            ir: edit_func(
                ir,
                "5xcorr7fft_len",
                "i32 @llvm.usub.sat.i32(i32 %_3, i32 1)",
                "i64 @llvm.usub.sat.i64(i64 %_3, i64 1)",
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
        },
        // 2. `llvm.ctlz.i16` (unsupported width; only i32 is accepted)
        NearMiss {
            what: "llvm.ctlz.i16",
            path: XCORR_FFT_LEN_PATH,
            ir: edit_func(
                ir,
                "5xcorr7fft_len",
                "range(i32 1, 33) i32 @llvm.ctlz.i32(i32 %m1.i, i1 false)",
                "range(i16 1, 17) i16 @llvm.ctlz.i16(i16 %m1.i, i1 false)",
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
        },
        // 3. `llvm.ctlz.i32(..., i1 true)` (`is_zero_poison = true` refused)
        NearMiss {
            what: "llvm.ctlz.i32 with i1 true",
            path: XCORR_FFT_LEN_PATH,
            ir: edit_func(
                ir,
                "5xcorr7fft_len",
                "@llvm.ctlz.i32(i32 %m1.i, i1 false)",
                "@llvm.ctlz.i32(i32 %m1.i, i1 true)",
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
        },
        // 4. Wrong operand width on `llvm.usub.sat.i32`
        NearMiss {
            what: "wrong arg width on llvm.usub.sat.i32",
            path: XCORR_FFT_LEN_PATH,
            ir: edit_func(
                ir,
                "5xcorr7fft_len",
                "@llvm.usub.sat.i32(i32 %_3, i32 1)",
                "@llvm.usub.sat.i32(i32 %_3, i16 1)",
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
        },
        // 5. Unsupported `llvm.uadd.sat.i32`
        NearMiss {
            what: "unsupported llvm.uadd.sat.i32",
            path: XCORR_FFT_LEN_PATH,
            ir: edit_func(
                ir,
                "5xcorr7fft_len",
                "@llvm.usub.sat.i32(i32 %_3, i32 1)",
                "@llvm.uadd.sat.i32(i32 %_3, i32 1)",
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
        },
        // 6. Unsupported `llvm.cttz.i32`
        NearMiss {
            what: "unsupported llvm.cttz.i32",
            path: XCORR_FFT_LEN_PATH,
            ir: edit_func(
                ir,
                "5xcorr7fft_len",
                "@llvm.ctlz.i32(i32 %m1.i, i1 false)",
                "@llvm.cttz.i32(i32 %m1.i, i1 false)",
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
        },
    ]
}
