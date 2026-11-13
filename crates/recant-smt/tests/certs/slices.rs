//! Read-only slice parameters at an external capacity (#471,
//! `recant_smt::llvm_slice`): `llvm_ir::read_with`, `all_stated`, the
//! 64-bit `pre_slice_*` precondition asserted first, bounded `i64` values,
//! and the `lift`, `lift-mem`, `lift-sim` and `lift-struct` certificates
//! on `crc32::checksum`, `crc32::checksum_table` and loop-free slice
//! functions, with Z3 refutations of each near miss.

use crate::support::{arrays_ir, demangled, prove, z3};
use recant_lift::{Lifted, Slice, lift_with};
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_lift};

fn sym_of(ir: &str, path: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|s| s == path || demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

pub(super) fn both_with(ir: &str, path: &str, slices: &[(&str, u32)]) -> (Func, Lifted) {
    let sym = sym_of(ir, path);
    let f = llvm_ir::read_with(ir, &sym, slices).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = lift_with(ir, &sym, slices).unwrap_or_else(|e| panic!("{path}: {e}"));
    (f, l)
}

/// Guarded `s.first().copied().unwrap_or(0) as u32` for `elem_ty` (`i8`,
/// `i16`, `i32`) with rustc's exact `range(i64 0, HI)`.
pub(super) fn head_ir(elem_ty: &str, align: u32, hi: i64) -> String {
    let load_val = if elem_ty == "i32" {
        "  %w = load i32, ptr %s.0, align 4\n".to_string()
    } else {
        format!("  %b = load {elem_ty}, ptr %s.0, align {align}\n  %w = zext {elem_ty} %b to i32\n")
    };
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f(ptr noalias noundef nonnull readonly align {align} %s.0, i64 noundef range(i64 0, {hi}) %s.1) {{\nstart:\n  %empty = icmp eq i64 %s.1, 0\n  br i1 %empty, label %done, label %take\ntake:\n{load_val}  br label %done\ndone:\n  %r = phi i32 [ 0, %start ], [ %w, %take ]\n  ret i32 %r\n}}\n"
    )
}

/// Guarded two-slice XOR `a.get(0) ^ b.get(0)` (disjoint copy-in regions).
pub(super) fn two_slices_ir() -> String {
    let len = "i64 noundef range(i64 0, -9223372036854775808)";
    let ptr = "ptr noalias noundef nonnull readonly align 1";
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ptr} %a.0, {len} %a.1, {ptr} %b.0, {len} %b.1) {{\nstart:\n  %ea = icmp eq i64 %a.1, 0\n  br i1 %ea, label %ma, label %la\nla:\n  %ba = load i8, ptr %a.0, align 1\n  %wa = zext i8 %ba to i32\n  br label %ma\nma:\n  %va = phi i32 [ 0, %start ], [ %wa, %la ]\n  %eb = icmp eq i64 %b.1, 0\n  br i1 %eb, label %done, label %lb\nlb:\n  %bb = load i8, ptr %b.0, align 1\n  %wb = zext i8 %bb to i32\n  br label %done\ndone:\n  %vb = phi i32 [ 0, %ma ], [ %wb, %lb ]\n  %r = xor i32 %va, %vb\n  ret i32 %r\n}}\n"
    )
}

#[test]
fn the_checker_reads_slices_and_states_their_64_bit_precondition_first() {
    let ir = head_ir("i8", 1, i64::MIN);
    let (f, l) = both_with(&ir, "f", &[("s.0", 4)]);
    assert_eq!(f.slices.len(), 1);
    assert_eq!(
        (&f.slices[0].ptr, &f.slices[0].len, f.slices[0].capacity),
        (&"s.0".to_string(), &"s.1".to_string(), 4)
    );
    assert_eq!(f.params[0].width, 64);
    let checked = l.checked().expect("checked");
    let c_lift = cert_lift::lift(&f, &checked, &Io::of(&l), "head").expect("lift");
    let c_mem = lift_mem::wrapper(&f, &l, "head").expect("lift-mem");
    let c_sim = sim_lift::lift(&f, &l, "head").expect("lift-sim");
    let st = lift_struct::check(&f, &l).expect("lift-struct");
    assert_eq!(
        st.lemmas
            .iter()
            .filter(|c| c.name == "lift-rule slice load bound")
            .count(),
        1
    );

    // `pre_slice_*` MUST be asserted on full Bv(64) BEFORE `pre_range_*`
    // and BEFORE any memory or counter assumption in `lift`, `lift-mem`
    // and `lift-sim`.
    for (what, p_var, q) in [
        ("lift", "p0", &c_lift.query),
        ("lift-mem", "p0", &c_mem.query),
        ("lift-sim", "e_p0", &c_sim.query),
    ] {
        assert!(
            q.contains(&format!("(declare-const {p_var} (_ BitVec 64))")),
            "{what}"
        );
        let i_slice = q
            .find(&format!("(bvule {p_var} (_ bv4 64))"))
            .unwrap_or_else(|| panic!("{what}: missing 64-bit pre_slice"));
        if let Some(i_range) = q
            .find(":named pre_range_")
            .or_else(|| q.find(":named pre_e_range_"))
        {
            assert!(
                i_slice < i_range,
                "{what}: pre_slice must precede pre_range"
            );
        } else {
            assert_eq!(what, "lift-mem", "{what}: missing pre_range");
        }
        let i_narrow = q
            .find(":named pre_narrow_")
            .unwrap_or_else(|| panic!("{what}: missing pre_narrow"));
        assert!(
            i_slice < i_narrow,
            "{what}: pre_slice must precede pre_narrow"
        );
    }

    // Real CRC-32 slice functions (`checksum` and `checksum_table`) read,
    // pass `lift-struct`, and build deterministic `lift-mem` and `lift-sim`
    // queries.
    for (path, cap, want_msize, want_slice_loads) in [
        ("arrays::crc32::checksum", 8, 8, 1),
        ("arrays::crc32::checksum_table", 9, 9 + 256, 1),
    ] {
        let (f, l) = both_with(arrays_ir(), path, &[("data.0", cap)]);
        assert_eq!(f.memory.as_ref().expect("mem").msize, want_msize);
        let m1 = lift_mem::wrapper(&f, &l, path).expect("lift-mem");
        let m2 = lift_mem::wrapper(&f, &l, path).expect("lift-mem");
        assert_eq!(m1.query, m2.query);
        let s1 = sim_lift::lift(&f, &l, path).expect("lift-sim");
        let s2 = sim_lift::lift(&f, &l, path).expect("lift-sim");
        assert_eq!(s1.query, s2.query);
        let st = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(
            st.lemmas
                .iter()
                .filter(|c| c.name == "lift-rule slice load bound")
                .count(),
            want_slice_loads,
            "{path}"
        );
        assert!(
            st.lemmas.iter().any(|c| c.name.starts_with("lift-bound ")),
            "{path}: counted loop bound lemma"
        );
    }
}

#[test]
fn near_misses_of_slice_reading_and_stated_capacities_are_refused() {
    let len = "i64 noundef range(i64 0, -9223372036854775808)";
    let ro = "ptr noalias noundef nonnull readonly align 1";
    let rw = "ptr noalias noundef nonnull align 1";
    let refused = |ir: &str, slices: &[(&str, u32)], want: &str| {
        let e = llvm_ir::read_with(ir, "f", slices).expect_err("refused");
        assert!(e.contains(want), "{want:?} not in {e:?}");
    };
    let ok_ir = head_ir("i8", 1, i64::MIN);
    refused(&ok_ir, &[("s.0", 0)], "slice capacity 0 for `%s.0`");
    refused(
        &ok_ir,
        &[("s.0", 4), ("s.0", 4)],
        "duplicate slice capacity for `%s.0`",
    );
    refused(
        &ok_ir,
        &[("s.0", 4), ("other.0", 4)],
        "is not a slice parameter",
    );
    refused(
        &two_slices_ir(),
        &[("a.0", 4)],
        "no layout places the slice",
    );

    // `&mut [u8]` refused by name even when capacity is given
    let mut_ir = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({rw} %s.0, {len} %s.1) {{\nstart:\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\n}}\n"
    );
    refused(
        &mut_ir,
        &[("s.0", 4)],
        "mutable slice parameter `%s.0` (`&mut [T]`)",
    );

    // Unsupported element sizes (`&[u64]` and `&[()]`) and byte/msize overflow
    let u64_ir = head_ir("i32", 8, 1_152_921_504_606_846_976);
    refused(
        &u64_ir,
        &[("s.0", 4)],
        "element size is not 1, 2 or 4 bytes",
    );
    let zst_ir = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, i64 noundef %s.1) {{\nstart:\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\n}}\n"
    );
    refused(
        &zst_ir,
        &[("s.0", 4)],
        "is not `noalias` with `dereferenceable`",
    );
    let u32_ir = head_ir("i32", 4, 2_305_843_009_213_693_952);
    refused(&u32_ir, &[("s.0", 1_073_741_824)], "reaches 2^32");
    refused(
        &two_slices_ir(),
        &[("a.0", 2_147_483_648), ("b.0", 2_147_483_648)],
        "data memory reaches 2^32 words",
    );

    // Static and run-time stores into a slice, and `checksum_table` at cap = 1
    let st_const = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f({ro} %s.0, {len} %s.1) {{\nstart:\n  %v = load i8, ptr %s.0, align 1\n  store i8 %v, ptr %s.0, align 1\n  ret void\n}}\n"
    );
    refused(&st_const, &[("s.0", 4)], "a store into slice `%s.0`");
    let st_dyn = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f({ro} %s.0, {len} %s.1, i32 noundef %i) {{\nstart:\n  %z = zext i32 %i to i64\n  %p = getelementptr inbounds nuw i8, ptr %s.0, i64 %z\n  %v = load i8, ptr %s.0, align 1\n  store i8 %v, ptr %p, align 1\n  ret void\n}}\n"
    );
    refused(&st_dyn, &[("s.0", 4)], "a store into slice `%s.0`");
    let ct_sym = sym_of(arrays_ir(), "arrays::crc32::checksum_table");
    let e = llvm_ir::read_with(arrays_ir(), &ct_sym, &[("data.0", 1)]).expect_err("cap 1 refused");
    assert!(e.contains("at byte 1 of `%data.0` (1 bytes)"), "{e}");

    // Bounded `i64` refusals
    let body = |line: &str| {
        format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1) {{\nstart:\n{line}\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\n}}\n"
        )
    };
    let extra_i64 = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1, i64 noundef %k) {{\nstart:\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\n}}\n"
    );
    refused(&extra_i64, &[("s.0", 4)], "i64");
    refused(
        &body("  %a = add i64 %s.1, 4294967296"),
        &[("s.0", 4)],
        "reaches 2^32",
    );
    let sum_overflow_f =
        llvm_ir::read_with(&body("  %a = add i64 %s.1, 4294967292"), "f", &[("s.0", 4)])
            .expect("reads");
    let e_sum = recant_smt::llvm_slice::bounds(&sum_overflow_f).expect_err("sum reaches 2^32");
    assert!(e_sum.contains("reaches 2^32"), "{e_sum}");
    refused(
        &body("  %a = and i64 %s.1, %s.1"),
        &[("s.0", 4)],
        "outside the subset",
    );
    refused(
        &body("  %a = and i64 4294967296, 4294967296"),
        &[("s.0", 4)],
        "reaches 2^32",
    );
    refused(
        &body("  %a = and i64 -2, -2"),
        &[("s.0", 4)],
        "reaches 2^32",
    );
    let commuted = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1) {{\nstart:\n  %m = and i64 -2, %s.1\n  %c = icmp eq i64 %m, 2\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
    );
    let (cf, cl) = both_with(&commuted, "f", &[("s.0", 4)]);
    assert!(lift_struct::check(&cf, &cl).is_ok());
    refused(
        &body("  %a = sub i64 %s.1, 1"),
        &[("s.0", 4)],
        "outside the subset",
    );
    refused(
        &body("  %c = icmp ult i64 %s.1, 2"),
        &[("s.0", 4)],
        "outside the subset",
    );
    refused(
        &body("  %t = trunc i64 %s.1 to i8"),
        &[("s.0", 4)],
        "outside the subset",
    );
    refused(
        &body("  %t = trunc nuw i64 %s.1 to i1"),
        &[("s.0", 4)],
        // `trunc` takes only `nsw` (#509): the gate refuses `nuw`
        "a line of no allowed shape: `%t = trunc nuw i64 %s.1 to i1`",
    );
    refused(
        &body("  %t = trunc nsw i64 %s.1 to i1"),
        &[("s.0", 4)],
        "outside the subset",
    );

    // `all_stated`: missing, extra, or wrong capacity/name on `Lifted::slices`
    // is refused by `lift`, `lift-mem`, `lift-sim` and `lift-struct`.
    let (f, l) = both_with(&ok_ir, "f", &[("s.0", 4)]);
    let checked = l.checked().expect("checked");
    for bad_slices in [
        vec![],
        vec![Slice {
            ptr: "s.0".into(),
            len: "s.1".into(),
            capacity: 5,
        }],
        vec![Slice {
            ptr: "s.0".into(),
            len: "other.1".into(),
            capacity: 4,
        }],
        vec![
            Slice {
                ptr: "s.0".into(),
                len: "s.1".into(),
                capacity: 4,
            },
            Slice {
                ptr: "x.0".into(),
                len: "x.1".into(),
                capacity: 4,
            },
        ],
    ] {
        let mut bad = l.clone();
        bad.slices = bad_slices;
        assert!(cert_lift::lift(&f, &checked, &Io::of(&bad), "bad").is_err());
        assert!(lift_mem::wrapper(&f, &bad, "bad").is_err());
        assert!(sim_lift::lift(&f, &bad, "bad").is_err());
        assert!(lift_struct::check(&f, &bad).is_err());
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn crc32_and_slice_forms_are_certified() {
    let z3 = z3();
    // Loop-free 1-, 2-, and 4-byte slice heads + two-slice XOR: prove
    // `lift`, `lift-mem`, `lift-sim`, and every lemma of `lift-struct`.
    for (what, ir, slices) in [
        ("head_u8", head_ir("i8", 1, i64::MIN), vec![("s.0", 4)]),
        (
            "head_u16",
            head_ir("i16", 2, 4_611_686_018_427_387_904),
            vec![("s.0", 4)],
        ),
        (
            "head_u32",
            head_ir("i32", 4, 2_305_843_009_213_693_952),
            vec![("s.0", 4)],
        ),
        ("two_slices", two_slices_ir(), vec![("a.0", 4), ("b.0", 4)]),
    ] {
        let (f, l) = both_with(&ir, "f", &slices);
        let checked = l.checked().expect("checked");
        let c_lift = cert_lift::lift(&f, &checked, &Io::of(&l), what).expect("lift");
        assert_eq!(prove(&z3, &c_lift).expect("z3").outcome, Outcome::Proved);
        let c_mem = lift_mem::wrapper(&f, &l, what).expect("lift-mem");
        assert_eq!(prove(&z3, &c_mem).expect("z3").outcome, Outcome::Proved);
        let c_sim = sim_lift::lift(&f, &l, what).expect("lift-sim");
        assert_eq!(prove(&z3, &c_sim).expect("z3").outcome, Outcome::Proved);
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

    // Real `crc32::checksum` and `crc32::checksum_table` at even (8) and
    // odd (9) capacities: prove `lift-mem`, `lift-sim`, and every lemma of
    // `lift-struct` (`lift-rule`, `lift-bound`, `lift-rule slice load bound`).
    for path in ["arrays::crc32::checksum", "arrays::crc32::checksum_table"] {
        for cap in [8u32, 9u32] {
            let tag = format!("{path}@{cap}");
            let (f, l) = both_with(arrays_ir(), path, &[("data.0", cap)]);
            let c_mem = lift_mem::wrapper(&f, &l, &tag).expect("lift-mem");
            assert_eq!(
                prove(&z3, &c_mem).expect("z3").outcome,
                Outcome::Proved,
                "{tag} lift-mem"
            );
            let c_sim = sim_lift::lift(&f, &l, &tag).expect("lift-sim");
            assert_eq!(
                prove(&z3, &c_sim).expect("z3").outcome,
                Outcome::Proved,
                "{tag} lift-sim"
            );
            let st = lift_struct::check(&f, &l).expect("lift-struct");
            for lem in &st.lemmas {
                assert_eq!(
                    prove(&z3, lem).expect("z3").outcome,
                    Outcome::Proved,
                    "{tag} {}",
                    lem.name
                );
            }
        }
    }
}
