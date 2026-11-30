//! Pointer-iterator slice certificates (#477): independent `llvm_ir::read_with`
//! and `recant_lift::lift_with` on `phi ptr`, `icmp eq|ne ptr`, and `gep`
//! chains across `adler32::update`, `adler32::checksum`, `&[u8]`, and `&[u16]`,
//! plus named refusals of unsupported pointer-iterator shapes.

use crate::slices::{both_with, head_ir, two_slices_ir};
use crate::support::{arrays_ir, ir, prove, suite, z3};
use recant_lift::Unrolled;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{cert_split, lift_mem, lift_struct, llvm_slice, llvm_unroll, sim_lift};
use std::path::Path;

const WORKLOADS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-workloads/src/lib.rs"
);

pub(crate) fn workloads_adler_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("smt-workloads-adler32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = dir.join("lib.rs");
        let adler_path = Path::new(WORKLOADS)
            .parent()
            .expect("src")
            .join("adler32.rs")
            .canonicalize()
            .expect("adler32.rs");
        std::fs::write(
            &src,
            format!("#![no_std]\n#[path = {:?}]\npub mod adler32;\n", adler_path),
        )
        .expect("write wrapper");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads_adler", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

pub(crate) fn unrolled_func(f: &Func, u: &[Unrolled]) -> Func {
    u.iter().fold(f.clone(), |acc, x| {
        llvm_unroll::unroll(&acc, &x.block, x.times).expect("unroll")
    })
}

pub(crate) fn ptr_diamond_ir(pred: &str) -> String {
    let br_targets = if pred == "eq" {
        "label %exit, label %nonempty"
    } else {
        "label %nonempty, label %exit"
    };
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {{
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %cmp = icmp {pred} ptr %s.0, %end
  br i1 %cmp, {br_targets}
nonempty:
  %p1 = getelementptr inbounds nuw i8, ptr %s.0, i64 1
  %has2 = icmp ne ptr %p1, %end
  br i1 %has2, label %pick1, label %pick0
pick1:
  br label %join
pick0:
  br label %join
join:
  %p = phi ptr [ %p1, %pick1 ], [ %s.0, %pick0 ]
  %b = load i8, ptr %p, align 1
  %w = zext i8 %b to i32
  br label %exit
exit:
  %r = phi i32 [ 0, %start ], [ %w, %join ]
  ret i32 %r
}}
"
    )
}

pub(crate) fn ptr_xor_ir(pred: &str) -> String {
    let br_targets = if pred == "eq" {
        "label %exit, label %loop"
    } else {
        "label %loop, label %exit"
    };
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {{
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %loop
loop:
  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %b = load i8, ptr %p, align 1
  %w = zext i8 %b to i32
  %nacc = xor i32 %acc, %w
  %np = getelementptr inbounds nuw i8, ptr %p, i64 1
  %cmp = icmp {pred} ptr %np, %end
  br i1 %cmp, {br_targets}
exit:
  %r = phi i32 [ 0, %start ], [ %nacc, %loop ]
  ret i32 %r
}}
"
    )
}

/// Odd-length prologue `phi ptr [%s.0, %pre], [%p1, %prol]` entering a 2-byte
/// stepped pointer-iterator loop (the exact CFG shape of `adler32::update`,
/// without `urem`).
pub(crate) fn ptr_prol_step2_ir() -> &'static str {
    "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %pre
pre:
  %odd = and i64 %s.1, 1
  %even = icmp eq i64 %odd, 0
  br i1 %even, label %join, label %prol
prol:
  %p1 = getelementptr inbounds nuw i8, ptr %s.0, i64 1
  %b0 = load i8, ptr %s.0, align 1
  %w0 = zext i8 %b0 to i32
  br label %join
join:
  %acc0 = phi i32 [ 0, %pre ], [ %w0, %prol ]
  %p0 = phi ptr [ %s.0, %pre ], [ %p1, %prol ]
  %one = icmp eq i64 %s.1, 1
  br i1 %one, label %exit, label %loop
loop:
  %p = phi ptr [ %np2, %loop ], [ %p0, %join ]
  %acc = phi i32 [ %acc2, %loop ], [ %acc0, %join ]
  %np1 = getelementptr inbounds nuw i8, ptr %p, i64 1
  %ba = load i8, ptr %p, align 1
  %wa = zext i8 %ba to i32
  %acc1 = add i32 %acc, %wa
  %np2 = getelementptr inbounds nuw i8, ptr %p, i64 2
  %bb = load i8, ptr %np1, align 1
  %wb = zext i8 %bb to i32
  %acc2 = xor i32 %acc1, %wb
  %done = icmp eq ptr %np2, %end
  br i1 %done, label %exit, label %loop
exit:
  %r = phi i32 [ 0, %start ], [ %acc0, %join ], [ %acc2, %loop ]
  ret i32 %r
}
"
}

fn check_adler_slices(sources: &[(&str, &str)], caps: &[u32]) {
    for (ir_text, prefix) in sources {
        for func in ["update", "checksum"] {
            let path = format!("{prefix}::adler32::{func}");
            for &cap in caps {
                let (f, l) = both_with(ir_text, &path, &[("data.0", cap)]);
                llvm_slice::all_stated(&f, &l.slices).expect("all_stated");
                // #773: the slice pads to a power of two (3 -> 4, 9 -> 16)
                let msize = f.memory.as_ref().expect("mem").msize;
                assert_eq!(msize, cap.next_power_of_two());
                lift_mem::wrapper(&f, &l, &path).expect("lift-mem");
                sim_lift::lift(&f, &l, &path).expect("lift-sim");
                let st = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{path}@{cap}: {e}"));
                assert!(
                    st.lemmas
                        .iter()
                        .any(|c| c.name == "lift-rule slice load bound"),
                    "{path}@{cap}"
                );
                assert!(
                    st.lemmas.iter().any(|c| c.name.starts_with("lift-bound ")),
                    "{path}@{cap}"
                );
            }
        }
    }
}

fn check_slice_near_misses() {
    for (ir_text, sym, slices) in [
        (head_ir("i8", 1, i64::MIN), "f", vec![("s.0", 4)]),
        (two_slices_ir(), "f", vec![("a.0", 4), ("b.0", 4)]),
        (
            arrays_ir().to_string(),
            "arrays::crc32::checksum",
            vec![("data.0", 8)],
        ),
    ] {
        let (f, l) = both_with(&ir_text, sym, &slices);
        llvm_slice::all_stated(&f, &l.slices).expect("all_stated");
        let q1 = sim_lift::lift(&f, &l, sym).expect("sim").query;
        let q2 = sim_lift::lift(&f, &l, sym).expect("sim").query;
        assert_eq!(q1, q2);
    }

    let len8 = "i64 noundef range(i64 0, -9223372036854775808)";
    let len16 = "i64 noundef range(i64 0, 4611686018427387904)";
    let ro8 = "ptr noalias noundef nonnull readonly align 1";
    let ro16 = "ptr noalias noundef nonnull readonly align 2";
    let two_sig = format!("{ro8} %s0.0, {len8} %s0.1, {ro8} %s1.0, {len8} %s1.1");
    let refused = |ir: &str, slices: &[(&str, u32)], wants: &[&str]| {
        let e = llvm_ir::read_with(ir, "f", slices).expect_err("expected refusal");
        for w in wants {
            assert!(e.contains(w), "{w:?} not in {e:?}");
        }
        assert!(recant_lift::lift_with(ir, "f", slices).is_err(), "{ir}");
    };

    for pred in ["eq", "ne"] {
        let ir = format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({two_sig}) {{\nstart:\n  %c = icmp {pred} ptr %s0.0, %s1.0\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
        );
        refused(&ir, &[("s0.0", 4), ("s1.0", 4)], &["s0.0", "s1.0"]);
    }

    let cross_phi = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({two_sig}) {{\nstart:\n  %c = icmp eq i64 %s0.1, 0\n  br i1 %c, label %a, label %b\na:\n  br label %m\nb:\n  br label %m\nm:\n  %p = phi ptr [ %s0.0, %a ], [ %s1.0, %b ]\n  %x = load i8, ptr %p, align 1\n  %r = zext i8 %x to i32\n  ret i32 %r\n}}\n"
    );
    refused(&cross_phi, &[("s0.0", 4), ("s1.0", 4)], &["s0.0", "s1.0"]);

    let cross_backedge = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({two_sig}) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s1.0, i64 %s1.1\n  br label %loop\nloop:\n  %p = phi ptr [ %s0.0, %start ], [ %np, %loop ]\n  %b = load i8, ptr %p, align 1\n  %np = getelementptr inbounds nuw i8, ptr %s1.0, i64 1\n  %d = icmp eq ptr %np, %end\n  br i1 %d, label %exit, label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    refused(
        &cross_backedge,
        &[("s0.0", 4), ("s1.0", 4)],
        &["s0.0", "s1.0"],
    );

    let arr_backedge = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, ptr noalias noundef nonnull readonly align 1 dereferenceable(4) %arr) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  br label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %ap, %loop ]\n  %b = load i8, ptr %p, align 1\n  %ap = getelementptr inbounds nuw i8, ptr %arr, i64 1\n  %d = icmp eq ptr %p, %end\n  br i1 %d, label %exit, label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    refused(
        &arr_backedge,
        &[("s.0", 4)],
        &["not derived from slice `%s.0`"],
    );

    let ungrounded = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1) {{\nstart:\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\ndead:\n  %p = phi ptr [ %p, %dead ]\n  br label %dead\n}}\n"
    );
    refused(&ungrounded, &[("s.0", 4)], &["no slice base provenance"]);

    let phi_null = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1) {{\nstart:\n  br label %m\nm:\n  %p = phi ptr [ %s.0, %start ], [ null, %start ]\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\n}}\n"
    );
    // `null` is a value of `phi ptr` since #1031; the second edge from
    // `%start` is no edge of `%m`
    refused(
        &phi_null,
        &[("s.0", 4)],
        &["a block's phi entries are not its edges: `%p`"],
    );

    for (bad_line, sub) in [
        (
            "  %c = icmp ult ptr %s.0, %end\n  %r = zext i1 %c to i32",
            "icmp ult",
        ),
        (
            "  %c = icmp samesign eq ptr %s.0, %end\n  %r = zext i1 %c to i32",
            "flagged",
        ),
        // `icmp eq ptr .., null` passes the gate since #1031; the walk of
        // fixed arrays it starts refuses a slice's pointer by name
        (
            "  %c = icmp eq ptr %s.0, null\n  %r = zext i1 %c to i32",
            "a pointer parameter `%s.0` with no `dereferenceable` size",
        ),
        (
            "  %v = load i8, ptr %s.0, align 1\n  store i8 %v, ptr %end, align 1\n  %r = add i32 0, 0",
            "store into slice `%s.0`",
        ),
    ] {
        let ir = format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  %keep = icmp eq ptr %s.0, %end\n{bad_line}\n  ret i32 %r\n}}\n"
        );
        refused(&ir, &[("s.0", 4)], &[sub]);
    }

    let misalign = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro16} %s.0, {len16} %s.1) {{\nstart:\n  %p = getelementptr inbounds nuw i8, ptr %s.0, i64 1\n  %c = icmp eq ptr %p, %s.0\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
    );
    refused(&misalign, &[("s.0", 4)], &["misaligned"]);

    let bad_rt_step = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro16} %s.0, {len16} %s.1) {{\nstart:\n  %p = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  %c = icmp eq ptr %p, %s.0\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
    );
    refused(&bad_rt_step, &[("s.0", 4)], &["run-time step"]);

    let zext_before = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, i32 noundef %k) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  %zk = zext nneg i32 %k to i64\n  br label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]\n  %b = load i8, ptr %p, align 1\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 %zk\n  %d = icmp eq ptr %np, %end\n  br i1 %d, label %exit, label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    refused(
        &zext_before,
        &[("s.0", 4)],
        &["`zext` index `%zk` into derived slice pointer `%p`"],
    );

    let zext_after_loop = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, i32 noundef %k) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  br label %dom\nloop:\n  %p = phi ptr [ %s.0, %dom ], [ %np, %loop ]\n  %b = load i8, ptr %p, align 1\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 %zk\n  %d = icmp eq ptr %np, %end\n  br i1 %d, label %exit, label %loop\ndom:\n  %zk = zext nneg i32 %k to i64\n  br label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    refused(
        &zext_after_loop,
        &[("s.0", 4)],
        &["`zext` index `%zk` into derived slice pointer `%p`"],
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_pointer_iterator_slices_read_and_refuse_near_misses_by_name() {
    let _budget = recant_meter_budgets::budget!();
    check_slice_near_misses();
    check_adler_slices(
        &[
            (suite::ir(), "suite"),
            (workloads_adler_ir(), "workloads_adler"),
        ],
        &[1, 2, 8, 9],
    );
}

/// Tier 1 representative: all named near-miss refusals plus `suite::adler32` caps `[1, 2]`.
#[test]
fn pointer_iterator_slices_sample_reads_and_refuses_near_misses() {
    check_slice_near_misses();
    check_adler_slices(&[(suite::ir(), "suite")], &[1, 2]);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pointer_iterator_slices_and_adler32_are_certified() {
    let z3 = z3();

    // Loop-free pointer-diamond forms (`phi ptr`, `icmp eq|ne ptr`, `gep`,
    // `load`): prove `lift`, `lift-mem`, `lift-sim`, and `lift-struct`.
    for (what, ir_text) in [
        ("ptr_diamond_eq", ptr_diamond_ir("eq")),
        ("ptr_diamond_ne", ptr_diamond_ir("ne")),
    ] {
        let (f, l) = both_with(&ir_text, "f", &[("s.0", 4)]);
        let checked = l.checked().expect("checked");
        let c_lift = cert_lift::lift(&f, &checked, &Io::of(&l), what).expect("lift");
        assert_eq!(prove(&z3, &c_lift).expect("z3").outcome, Outcome::Proved);
        let c_mem = lift_mem::wrapper(&f, &l, what).expect("lift-mem");
        assert_eq!(prove(&z3, &c_mem).expect("z3").outcome, Outcome::Proved);
        let c_sim = sim_lift::lift(&f, &l, what).expect("lift-sim");
        assert_eq!(prove(&z3, &c_sim).expect("z3").outcome, Outcome::Proved);
        for lem in &lift_struct::check(&f, &l).expect("lift-struct").lemmas {
            assert_eq!(prove(&z3, lem).expect("z3").outcome, Outcome::Proved);
        }
    }

    // Looped pointer-iterator forms (`eq`, `ne`, 2-byte `&[u16]`, and odd
    // prologue + 2-byte step): prove `lift-mem`, `lift-sim`, and `lift-struct`.
    let u16_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 2 %s.0, i64 noundef range(i64 0, 4611686018427387904) %s.1) {
start:
  %end = getelementptr inbounds nuw [2 x i8], ptr %s.0, i64 %s.1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %loop
loop:
  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %x = load i16, ptr %p, align 2
  %w = zext i16 %x to i32
  %nacc = add i32 %acc, %w
  %np = getelementptr inbounds nuw i8, ptr %p, i64 2
  %done = icmp eq ptr %np, %end
  br i1 %done, label %exit, label %loop
exit:
  %r = phi i32 [ 0, %start ], [ %nacc, %loop ]
  ret i32 %r
}
";
    for (what, ir_text, cap) in [
        ("ptr_xor_eq", ptr_xor_ir("eq"), 4u32),
        ("ptr_xor_ne", ptr_xor_ir("ne"), 4),
        ("ptr_sum_u16", u16_ir.to_string(), 3),
        ("ptr_prol_step2_even", ptr_prol_step2_ir().to_string(), 8),
        ("ptr_prol_step2_odd", ptr_prol_step2_ir().to_string(), 9),
    ] {
        let (f, l) = both_with(&ir_text, "f", &[("s.0", cap)]);
        let c_mem = lift_mem::wrapper(&f, &l, what).expect("lift-mem");
        assert_eq!(
            prove(&z3, &c_mem).expect("z3").outcome,
            Outcome::Proved,
            "{what} lift-mem"
        );
        let c_sim = sim_lift::lift(&f, &l, what).expect("lift-sim");
        assert_eq!(
            prove(&z3, &c_sim).expect("z3").outcome,
            Outcome::Proved,
            "{what} lift-sim"
        );
        let st = lift_struct::check(&f, &l).expect("lift-struct");
        for lem in &st.lemmas {
            assert_eq!(
                prove(&z3, lem).expect("z3").outcome,
                Outcome::Proved,
                "{what}: {}",
                lem.name
            );
        }
    }

    for (ir_text, prefix) in [
        (suite::ir(), "suite"),
        (workloads_adler_ir(), "workloads_adler"),
    ] {
        for func in ["update", "checksum"] {
            let path = format!("{prefix}::adler32::{func}");
            for cap in [1u32, 8, 9] {
                let tag = format!("{path}@{cap}");
                let (f, l) = both_with(ir_text, &path, &[("data.0", cap)]);
                let c_mem = lift_mem::wrapper(&f, &l, &tag).expect("lift-mem");
                assert_eq!(
                    prove(&z3, &c_mem).expect("z3").outcome,
                    Outcome::Proved,
                    "{tag} lift-mem"
                );
                let st = lift_struct::check(&f, &l).expect("lift-struct");
                for lem in &st.lemmas {
                    assert_eq!(
                        prove(&z3, lem).expect("z3").outcome,
                        Outcome::Proved,
                        "{tag}: {}",
                        lem.name
                    );
                }
            }
        }
    }
    // at capacity 2 and 3 the claim's case can occur (#548): its two `urem`
    // chains run as their effect (`rmir_div`); main left it undecided
    for (func, cap) in ["suite::adler32::update", "suite::adler32::checksum"]
        .into_iter()
        .flat_map(|f| [1u32, 2, 3].map(|c| (f, c)))
    {
        let tag = format!("{func}@{cap}");
        let (f, l) = both_with(suite::ir(), func, &[("data.0", cap)]);
        let c_sim = sim_lift::lift(&f, &l, &tag).expect("lift-sim");
        assert_eq!(
            cert_split::prove(&z3, &c_sim).expect("z3").outcome,
            Outcome::Proved,
            "{tag} lift-sim"
        );
    }
}
