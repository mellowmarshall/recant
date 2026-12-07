//! Production `recant_workloads::pid::PidQ15::new` (#1336) on RV32IM LLVM IR
//! from the whole `recant-workloads` library (`key_gen_ir::ir`, `opt-level=1`,
//! `debuginfo=0` and `debuginfo=2`) and standalone `pid.rs` (`debuginfo=0` and
//! `debuginfo=2`), real-IR near misses, and semantic IR mutants. Every lookup
//! is structural (zero hardcoded compiler-chosen SSA names) so every test
//! behaves identically under `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/pid_new.rs` and `recant-smt/tests/certs/pid_new.rs`.

#![allow(dead_code)]

use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

/// The whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// sliced to `PidQ15::new` and `PidQ15::step`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!("pid-new-dbg2-{}", std::process::id()));
        let out = dir.join("recant_workloads_dbg2.ll");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let flags = recant_lift::llvm::RUSTC_FLAGS;
        let status = Command::new(cargo)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .args(["rustc", "--locked", "--quiet", "-p", "recant-workloads"])
            .args(["--lib", "--no-default-features", "--target"])
            .arg(recant_lift::llvm::RUSTC_TARGET)
            .arg("--target-dir")
            .arg(dir.join("target"))
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", out.display()))
            .args(flags.iter().filter(|f| !["--edition", "2024"].contains(f)))
            .args(["-C", "debuginfo=2"])
            .status()
            .expect("cargo runs");
        assert!(status.success(), "cargo rustc --emit=llvm-ir (dbg2) failed");
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        let syms = [pid_new(&text), pid_step(&text)];
        let refs: Vec<&str> = syms.iter().map(String::as_str).collect();
        key_gen_ir::slice(&text, &refs)
    })
}

/// Standalone `pid.rs` compiled as `#![no_std]` crate `workloads` for RV32IM.
pub fn standalone(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &IR0,
        _ => &IR2,
    };
    slot.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!(
            "pid-new-standalone-{}-{debuginfo}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let pid = Path::new(manifest_dir)
            .join("../recant-workloads/src/pid.rs")
            .canonicalize()
            .expect("pid.rs");
        let src = dir.join("lib.rs");
        std::fs::write(
            &src,
            format!("#![no_std]\n#[path = {pid:?}]\npub mod pid;\n"),
        )
        .expect("write lib.rs");
        let out = dir.join("pid.ll");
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
    })
}

fn pid_method(ir: &str, method: &str) -> String {
    let tail = format!("6PidQ15{}{method}", method.len());
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("3pid") && s.ends_with(&tail))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected unique `pid::PidQ15::{method}`, found {matches:?}"
    );
    matches[0].to_string()
}

/// `pid::PidQ15::new`'s symbol in `ir`.
pub fn pid_new(ir: &str) -> String {
    pid_method(ir, "new")
}

/// `pid::PidQ15::step`'s symbol in `ir`.
pub fn pid_step(ir: &str) -> String {
    pid_method(ir, "step")
}

fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn lhs(line: &str) -> &str {
    line.trim()
        .split_once(" = ")
        .expect("assignment line")
        .0
        .trim()
}

fn line_number(ir: &str, sym: &str, needle: &str) -> usize {
    let mut inside = false;
    let head = format!("@{sym}(");
    for (idx, l) in ir.lines().enumerate() {
        if l.starts_with("define ") {
            inside = l.contains(&head);
        }
        if inside && l.contains(needle) {
            return idx + 1;
        }
        if l == "}" {
            inside = false;
        }
    }
    panic!("line `{needle}` not found in `{sym}`")
}

/// A real-IR near miss of `PidQ15::new` and the refusal substrings expected
/// in `recant-lift` and `recant-smt` (at top level and, when `two64_only` is
/// set, directly on `two64::read` / `llvm_two64::read`).
pub struct NearMiss {
    /// Human-readable description.
    pub what: &'static str,
    /// Mutated IR module.
    pub ir: String,
    /// Expected substring in `recant-lift`'s refusal.
    pub lifter: &'static str,
    /// Expected substring in `recant-smt`'s refusal.
    pub checker: &'static str,
    /// Whether the specific refusal comes from `two64::read` / `llvm_two64::read`
    /// (top-level `lift` / `llvm_ir::read` reports the 32-bit `i64` refusal first).
    pub two64_only: bool,
}

/// Sixteen real-IR near misses of `PidQ15::new`, every one refused by name
/// by both `recant-lift` and `recant-smt`.
#[allow(dead_code)]
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = pid_new(ir);
    let sliced = key_gen_ir::slice(ir, &[&sym]);
    let body = key_gen_ir::body(&sliced, &sym);
    let def = unique(body, "define", |l| l.starts_with("define "));
    let gep8 = unique(body, "gep 8", |l| {
        l.contains("getelementptr") && l.ends_with(", i32 8")
    });
    let gep8_ptr = lhs(gep8);
    let memcpy = unique(body, "memcpy", |l| l.contains("@llvm.memcpy.p0.p0.i32("));
    let memcpy_line = line_number(&sliced, &sym, "@llvm.memcpy.p0.p0.i32(");
    let br_line = unique(body, "br i1", |l| l.trim_start().starts_with("br i1 "));

    // Extract the destination (`%0`) and source (`%gains`) tokens from memcpy.
    let dst_side = format!("dereferenceable(12) {gep8_ptr}");
    assert!(
        memcpy.contains(&dst_side),
        "dst side `{dst_side}` in `{memcpy}`"
    );
    let params_str = def
        .split_once(&format!("@{sym}("))
        .expect("define params")
        .1
        .rsplit_once(')')
        .expect("end params")
        .0;
    let src_param = params_str
        .split(',')
        .find(|p| p.contains("dereferenceable(12)"))
        .expect("gains parameter")
        .split_whitespace()
        .last()
        .expect("gains name");
    let src_side = format!("dereferenceable(12) {src_param}");
    assert!(
        memcpy.contains(&src_side),
        "src side `{src_side}` in `{memcpy}`"
    );
    let slot_param = params_str
        .split(',')
        .next()
        .expect("slot param")
        .split_whitespace()
        .last()
        .expect("slot name");
    assert!(slot_param.starts_with('%'), "slot param `{slot_param}`");

    // 6. Generated `memcpy.<line>.0` name already defined in the function.
    // Adding one line before memcpy shifts memcpy down by 1 line.
    let clash_name = format!("%memcpy.{}.0", memcpy_line + 1);
    let clash_ir = key_gen_ir::edit(&sliced, &sym, gep8, |l| {
        format!("{l}\n  {clash_name} = add i16 %out_min, 0")
    });

    // 9. Move gep8 + memcpy into `start` (before `br i1`), outside returning block.
    let moved_ir = {
        let with_start =
            key_gen_ir::edit_whole(&sliced, &sym, br_line, |l| format!("{gep8}\n{memcpy}\n{l}"));
        let bb1_tag = "bb1:";
        let at = with_start.find(bb1_tag).expect("bb1");
        let after = &with_start[at..];
        let trimmed =
            after
                .replacen(&format!("\n{gep8}"), "", 1)
                .replacen(&format!("\n{memcpy}"), "", 1);
        let merged = format!("{}{trimmed}", &with_start[..at]);
        key_gen_ir::slice(&merged, &[&sym])
    };

    // 13. Chained return-slot GEP overflow (`2147483647 + 2147483647 + 2` wraps `u32`).
    let overflow_ir = key_gen_ir::edit(&sliced, &sym, gep8, |_| {
        format!(
            "  %ov0 = getelementptr inbounds nuw i8, ptr {slot_param}, i32 2147483647\n  %ov1 = getelementptr inbounds nuw i8, ptr %ov0, i32 2147483647\n  {gep8_ptr} = getelementptr inbounds nuw i8, ptr %ov1, i32 2"
        )
    });

    vec![
        NearMiss {
            what: "non-word-multiple memcpy (10 bytes)",
            ir: edit(
                &sliced,
                &sym,
                memcpy,
                ("i32 12, i1 false", "i32 10, i1 false"),
            ),
            lifter: "a copy of 10 bytes, not whole 32-bit words",
            checker: "a copy of 10 bytes, not whole 32-bit words",
            two64_only: false,
        },
        NearMiss {
            what: "volatile memcpy (i1 true)",
            ir: edit(
                &sliced,
                &sym,
                memcpy,
                ("i32 12, i1 false", "i32 12, i1 true"),
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
            two64_only: false,
        },
        NearMiss {
            what: "short destination dereferenceable on memcpy (8 < 12)",
            ir: edit(
                &sliced,
                &sym,
                memcpy,
                (&dst_side, &format!("dereferenceable(8) {gep8_ptr}")),
            ),
            lifter: "a copy of 12 bytes past its sides' `dereferenceable` bytes",
            checker: "a copy of 12 bytes past its sides' `dereferenceable` bytes",
            two64_only: false,
        },
        NearMiss {
            what: "short source dereferenceable on memcpy (8 < 12)",
            ir: edit(
                &sliced,
                &sym,
                memcpy,
                (&src_side, &format!("dereferenceable(8) {src_param}")),
            ),
            lifter: "a copy of 12 bytes past its sides' `dereferenceable` bytes",
            checker: "a copy of 12 bytes past its sides' `dereferenceable` bytes",
            two64_only: false,
        },
        NearMiss {
            what: "identical source and destination pointers on non-local memcpy",
            ir: edit(
                &sliced,
                &sym,
                memcpy,
                (&dst_side, &format!("dereferenceable(12) {src_param}")),
            ),
            lifter: "a copy between identical pointers",
            checker: "a copy between identical pointers",
            two64_only: false,
        },
        NearMiss {
            what: "generated memcpy.<line>.0 name clashes with function local",
            ir: clash_ir,
            lifter: "a copy of no constant length, volatile, or with a name the function defines",
            checker: "a copy of no constant length, volatile, or with a name the function defines",
            two64_only: false,
        },
        NearMiss {
            what: "memcpy exceeding MAX_COPY (65540 bytes)",
            ir: key_gen_ir::edit(&sliced, &sym, memcpy, |l| {
                l.replace("dereferenceable(12)", "dereferenceable(65540)")
                    .replace("i32 12, i1 false", "i32 65540, i1 false")
            }),
            lifter: "a copy of 65540 bytes past its sides' `dereferenceable` bytes or 65536",
            checker: "a copy of 65540 bytes past its sides' `dereferenceable` bytes or 65536",
            two64_only: false,
        },
        NearMiss {
            what: "trailing instruction after memcpy on same line",
            ir: key_gen_ir::edit(&sliced, &sym, memcpy, |l| {
                format!("{l} store i16 0, ptr {slot_param}, align 2")
            }),
            lifter: "a module line of no allowed kind",
            checker: "a module line of no allowed kind",
            two64_only: false,
        },
        NearMiss {
            what: "memcpy into return slot moved outside returning block",
            ir: moved_ir,
            lifter: "a result written outside the block that returns",
            checker: "a store into the return slot in a block that branches, not the block that returns",
            two64_only: false,
        },
        NearMiss {
            what: "source parameter dereferenceable(8) smaller than 12-byte memcpy",
            ir: edit(
                &sliced,
                &sym,
                def,
                ("dereferenceable(12)", "dereferenceable(8)"),
            ),
            lifter: "byte 8 of `%gains` (8 bytes)",
            checker: "an `i32` access at byte 8 of `%gains` (8 bytes)",
            two64_only: false,
        },
        NearMiss {
            what: "misaligned memcpy destination in return slot (byte 6)",
            ir: edit(&sliced, &sym, gep8, (", i32 8", ", i32 6")),
            lifter: "at byte 6",
            checker: "the return slot's words overlap at byte 6",
            two64_only: true,
        },
        NearMiss {
            what: "zero-length memcpy leaving uncovered bytes 8..20 in return slot",
            ir: edit(
                &sliced,
                &sym,
                memcpy,
                ("i32 12, i1 false", "i32 0, i1 false"),
            ),
            lifter: "a return slot word at byte 20",
            checker: "the return slot has a gap at bytes 8..20",
            two64_only: true,
        },
        NearMiss {
            what: "chained return-slot GEP u32 offset overflow",
            ir: overflow_ir,
            lifter: "offset `2`",
            checker: "gap at bytes 8..20",
            two64_only: true,
        },
        NearMiss {
            what: "dead_on_return out of LLVM attribute order",
            ir: edit(
                &sliced,
                &sym,
                def,
                (
                    "captures(none) dead_on_return",
                    "dead_on_return captures(none)",
                ),
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
            two64_only: false,
        },
        NearMiss {
            what: "duplicate dead_on_return pointer attribute",
            ir: edit(
                &sliced,
                &sym,
                def,
                ("dead_on_return", "dead_on_return dead_on_return"),
            ),
            lifter: "a line of no allowed shape",
            checker: "a line of no allowed shape",
            two64_only: false,
        },
        NearMiss {
            what: "uncovered 40-byte sret slot (26 written, tail pad reaches 32 != 40)",
            ir: edit(&sliced, &sym, def, ("sret([32 x i8])", "sret([40 x i8])")),
            lifter: "a return slot of 40 bytes with 26 written",
            checker: "the return slot is not covered: 40 bytes, 26 written",
            two64_only: true,
        },
    ]
}

/// A valid-IR semantic mutant of `PidQ15::new` that lifts cleanly, disagrees
/// with production `PidQ15::new`, is refused by `lift-struct`, and is refuted
/// live by Z3 on both `lift` and `lift-sim`.
pub struct Mutant {
    /// Human-readable description.
    pub what: &'static str,
    /// Mutated IR module.
    pub ir: String,
    /// Witness `(gains, out_min, out_max)` where the mutant disagrees with native.
    pub witness: ([i32; 3], i16, i16),
}

/// Four semantic real-IR mutants of `PidQ15::new` covering `integ.lo`,
/// `integ.hi`, `prev_meas` discriminant, and `out_min`/`out_max`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let sym = pid_new(ir);
    let sliced = key_gen_ir::slice(ir, &[&sym]);
    let body = key_gen_ir::body(&sliced, &sym);
    let store64 = unique(body, "store i64 0", |l| l.contains("store i64 0,"));
    let store_tag = unique(body, "store i16 0", |l| l.contains("store i16 0,"));
    let store_min = unique(body, "store out_min", |l| l.contains("store i16 %out_min,"));
    let store_max = unique(body, "store out_max", |l| l.contains("store i16 %out_max,"));

    let swapped_bounds = {
        let m1 = key_gen_ir::edit_whole(&sliced, &sym, store_min, |l| {
            l.replacen("store i16 %out_min,", "store i16 %out_max,", 1)
        });
        let m2 = key_gen_ir::edit_whole(&m1, &sym, store_max, |l| {
            l.replacen("store i16 %out_max,", "store i16 %out_min,", 1)
        });
        key_gen_ir::slice(&m2, &[&sym])
    };

    vec![
        Mutant {
            what: "initial integrator low word 1 instead of 0",
            ir: edit(&sliced, &sym, store64, ("store i64 0,", "store i64 1,")),
            witness: ([98_304, 32_768, 16_384], -16_000, 16_000),
        },
        Mutant {
            what: "initial integrator high word 1 (1 << 32) instead of 0",
            ir: edit(
                &sliced,
                &sym,
                store64,
                ("store i64 0,", "store i64 4294967296,"),
            ),
            witness: ([98_304, 32_768, 16_384], -16_000, 16_000),
        },
        Mutant {
            what: "initial prev_meas discriminant Some (1) instead of None (0)",
            ir: edit(&sliced, &sym, store_tag, ("store i16 0,", "store i16 1,")),
            witness: ([98_304, 32_768, 16_384], -16_000, 16_000),
        },
        Mutant {
            what: "swapped out_min and out_max fields",
            ir: swapped_bounds,
            witness: ([98_304, 32_768, 16_384], -1_000, 2_000),
        },
    ]
}
