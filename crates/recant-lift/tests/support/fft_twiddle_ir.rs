//! Shared RV32IM IR helpers, real-IR near-misses, and semantic IR mutants for
//! untouched production `recant_workloads::fft::twiddle_q15` (#1308).
#![allow(dead_code)]

use super::key_gen_ir;
use super::pid_fft_ir;

/// Path of `fft::twiddle_q15` inside the standalone `workloads` crate.
pub const TWIDDLE_PATH: &str = "workloads::fft::twiddle_q15";

/// One real-IR near miss constructed by a single-line edit.
pub struct NearMiss {
    /// Short name of the near miss.
    pub what: &'static str,
    /// Edited LLVM IR.
    pub ir: String,
    /// Substring expected in `recant_lift`'s refusal.
    pub lifter: &'static str,
    /// Substring expected in `recant_smt::llvm_ir::read`'s refusal (`None` when
    /// the checker reads the IR and Z3 refutes `lift-rule cfg load bound`).
    pub checker: Option<&'static str>,
}

/// One valid-IR semantic mutant (reads and lifts cleanly, but differs from
/// `fft::twiddle_q15`, so Z3 must refute equivalence).
pub struct Mutant {
    /// Short name of the semantic mutant.
    pub what: &'static str,
    /// Edited LLVM IR.
    pub ir: String,
}

/// Compile standalone `fft.rs` with production `build.rs` table for RV32IM at `debuginfo`.
pub fn standalone(manifest: &str, tmp: &str, debuginfo: u8) -> String {
    pid_fft_ir::compile_modules(manifest, tmp, debuginfo, &["fft"])
}

/// Symbol of `fft::twiddle_q15` inside `ir` (`workloads` or `recant_workloads`).
pub fn symbol(ir: &str) -> String {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with("3fft11twiddle_q15"))
        .expect("no symbol for fft::twiddle_q15")
        .to_string()
}

fn edit_twiddle(ir: &str, from: &str, to: &str) -> String {
    let sym = symbol(ir);
    key_gen_ir::edit(ir, &sym, from, |line| {
        assert!(
            line.contains(from),
            "expected `{from}` in line `{line}` of {sym}"
        );
        line.replacen(from, to, 1)
    })
}

/// Real-IR near misses on `fft::twiddle_q15`: 6 refused by both readers by name,
/// and 3 out-of-bounds guards refused by the lifter and refuted by Z3.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    vec![
        NearMiss {
            what: "negative offset with inbounds nuw on table pointer",
            ir: edit_twiddle(
                ir,
                "getelementptr i8, ptr %3, i32 -2048",
                "getelementptr inbounds nuw i8, ptr %3, i32 -2048",
            ),
            lifter: "negative offset on inbounds/nuw table pointer",
            checker: Some("negative offset on inbounds/nuw table pointer"),
        },
        NearMiss {
            what: "negative offset chained onto inbounds nuw base table pointer",
            ir: edit_twiddle(
                ir,
                "%3 = getelementptr [2 x i8],",
                "%3 = getelementptr inbounds nuw [2 x i8],",
            ),
            lifter: "negative offset on inbounds/nuw table pointer",
            checker: Some("negative offset on inbounds/nuw table pointer"),
        },
        NearMiss {
            what: "misaligned negative byte offset on i16 table pointer",
            ir: edit_twiddle(
                ir,
                "getelementptr i8, ptr %3, i32 -2048",
                "getelementptr i8, ptr %3, i32 -2047",
            ),
            lifter: "misaligned constant byte offset",
            checker: Some("misaligned constant byte offset"),
        },
        NearMiss {
            what: "phi ptr with cyclic/non-table arm joining a constant table pointer",
            ir: edit_twiddle(
                ir,
                "phi ptr [ %6, %bb5 ]",
                "phi ptr [ %_0.sroa.3.0.in, %bb5 ]",
            ),
            lifter: "has non-table or cyclic operand",
            checker: Some("has non-table or cyclic operand"),
        },
        NearMiss {
            what: "phi ptr joining distinct table strides ([2 x i8] vs i8)",
            ir: edit_twiddle(
                ir,
                "%6 = getelementptr inbounds nuw [2 x i8],",
                "%6 = getelementptr inbounds nuw i8,",
            ),
            lifter: "joins distinct tables or strides",
            checker: Some("joins distinct tables or strides"),
        },
        NearMiss {
            what: "insertvalue aggregate type mismatch ({ i32, i32 } in { i16, i16 } fn)",
            ir: edit_twiddle(
                ir,
                "insertvalue { i16, i16 } poison, i16 %_0.sroa.0.0, 0",
                "insertvalue { i32, i32 } poison, i32 %0, 0",
            ),
            lifter: "aggregate type is not the signature's",
            checker: Some("aggregate type is not the signature's"),
        },
        NearMiss {
            what: "insertvalue field operand width mismatch (i32 into { i16, i16 })",
            ir: edit_twiddle(
                ir,
                "insertvalue { i16, i16 } poison, i16 %_0.sroa.0.0, 0",
                "insertvalue { i16, i16 } poison, i32 %0, 0",
            ),
            lifter: "a line of no allowed shape",
            checker: Some("a line of no allowed shape"),
        },
        NearMiss {
            what: "off-by-one quarter-wave branch split (1026 on 1025-entry table)",
            ir: edit_twiddle(ir, "icmp ult i32 %0, 1025", "icmp ult i32 %0, 1026"),
            lifter: "below the 1025 words from there",
            checker: None,
        },
        NearMiss {
            what: "entry guard too wide (2050 leaves 2048 - k and k - 1024 out of bounds)",
            ir: edit_twiddle(ir, "icmp ult i32 %0, 2048", "icmp ult i32 %0, 2050"),
            lifter: "below the 1025 words from there",
            checker: None,
        },
        NearMiss {
            what: "inverted entry panic branch",
            ir: edit_twiddle(
                ir,
                "br i1 %_2, label %bb1, label %bb2",
                "br i1 %_2, label %bb2, label %bb1",
            ),
            lifter: "below the 1025 words from there",
            checker: None,
        },
    ]
}

/// Valid-IR semantic mutants on `fft::twiddle_q15` that lift and read cleanly
/// but compute the wrong twiddle, for Z3 equivalence refutation.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    vec![
        Mutant {
            what: "missing cosine negation on second quarter wave",
            ir: edit_twiddle(ir, "sub i16 0, %_0.i", "add i16 0, %_0.i"),
        },
        Mutant {
            what: "off-by-one sine table offset (-2046 instead of -2048)",
            ir: edit_twiddle(
                ir,
                "getelementptr i8, ptr %3, i32 -2048",
                "getelementptr i8, ptr %3, i32 -2046",
            ),
        },
    ]
}
