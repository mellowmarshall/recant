use super::*;
use crate::kernel_sym::{is_panic_callee, matches_method_sym};

#[test]
fn params_from_define_classifies_scalar_ref_mutref_and_skips_sret() {
    assert_eq!(
        params_from_define(
            "define void @f(ptr noalias noundef writable sret([16 x i8]) align 4 %_0, i32 noundef %a, ptr noalias readonly %b, ptr noalias %c) unnamed_addr {"
        ),
        Some(vec![Param::Scalar, Param::Ref, Param::MutRef])
    );
    assert_eq!(
        params_from_define(
            "define i16 @g(i64 noundef %acc, i16 noundef signext range(i16 -10, 10) %lo, i16 noundef %hi) {"
        ),
        Some(vec![Param::Scalar, Param::Scalar, Param::Scalar])
    );
    assert_eq!(
        params_from_define(
            "define void @h(ptr noalias noundef captures(address, read_provenance) %p) {"
        ),
        Some(vec![Param::MutRef])
    );
    assert_eq!(params_from_define("define i32 @empty() {"), Some(vec![]));
}

#[test]
fn panic_callee_filter_matches_only_core_panics() {
    assert!(is_panic_callee("_RNvNtCs1234_4core9panicking9panic_fmt"));
    assert!(is_panic_callee(
        "_RNvNtNtCs1234_4core5slice5index24slice_index_fail"
    ));
    assert!(is_panic_callee(
        "_ZN4core9panicking9panic_fmt17h0123456789abcdefE"
    ));
    assert!(!is_panic_callee("__divdi3"));
    assert!(!is_panic_callee(
        "_RNvNtNtCs1234_7harness4core9panicking6sneaky"
    ));
    assert!(!is_panic_callee("_RNvNtCs1234_4core3fmt5write"));
}

#[test]
fn matches_method_sym_accepts_exact_paths_and_rejects_skipped_segments() {
    assert!(matches_method_sym(
        "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step",
        "recant_workloads::pid::PidQ15::step"
    ));
    assert!(matches_method_sym(
        "_RNvMNtNtCs2briYYf8Xfp_5mylib1a1bNtB2_1S4step",
        "mylib::a::b::S::step"
    ));
    assert!(matches_method_sym(
        "_ZN16recant_workloads3pid6PidQ154step17h0123456789abcdefE",
        "recant_workloads::pid::PidQ15::step"
    ));
    assert!(!matches_method_sym(
        "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step2",
        "recant_workloads::pid::PidQ15::step"
    ));
    assert!(!matches_method_sym(
        "_RNvMNtNtCs2briYYf8Xfp_5mylib1a1bNtB2_1S4step",
        "mylib::a::S::step"
    ));
    assert!(!matches_method_sym(
        "_RNvMs2_NtCs1234_16recant_workloads3pidNtB5_6PidQ154step",
        "recant_workloads::PidQ15::step"
    ));
    assert!(!matches_method_sym(
        "_ZN5mylib1a1b1S4step17h0123456789abcdefE",
        "mylib::a::S::step"
    ));
}

#[test]
fn params_from_ir_checks_only_noundef_fields_and_skips_inactive_option_payload() {
    let ir = r#"
define i16 @pid_step(ptr noalias noundef align 8 %self, i16 noundef %sp, i16 noundef %meas) {
start:
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 20
  %_26 = load i16, ptr %0, align 4, !noundef !1
  %1 = getelementptr inbounds nuw i8, ptr %self, i32 22
  %_27 = load i16, ptr %1, align 2, !noundef !1
  %gt = icmp sgt i16 %_26, %_27
  br i1 %gt, label %panic_blk, label %exit, !prof !2
panic_blk:
  call void @core_panic()
  unreachable
exit:
  %3 = getelementptr inbounds nuw i8, ptr %self, i32 24
  %_8.0 = load i16, ptr %3, align 8, !noundef !1
  %4 = trunc nuw i16 %_8.0 to i1
  %5 = getelementptr inbounds nuw i8, ptr %self, i32 26
  %_8.1 = load i16, ptr %5, align 2
  %.def = select i1 %4, i16 %_8.1, i16 %meas
  %_20 = load i64, ptr %self, align 8, !noundef !1
  %m = tail call noundef range(i16 -32768, 1) i16 @llvm.smin.i16(i16 %_26, i16 0)
  store i64 %_20, ptr %self, align 8
  ret i16 %.def
}
define i32 @unguarded_other(ptr noalias readonly %p) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %b = load i32, ptr %g, align 4
  %s = add i32 %a, %b
  ret i32 %s
}
define i16 @branch_option_payload(ptr noalias readonly %p) {
start:
  %tag = load i16, ptr %p, align 2, !noundef !1
  %is_some = icmp ne i16 %tag, 0
  br i1 %is_some, label %some_blk, label %none_blk
some_blk:
  %g = getelementptr inbounds nuw i8, ptr %p, i32 2
  %pay = load i16, ptr %g, align 2, !noundef !1
  ret i16 %pay
none_blk:
  ret i16 0
}
define i32 @scalar_branch_load(ptr noalias readonly %p, i32 noundef %x) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %c = icmp ne i32 %x, 0
  br i1 %c, label %t, label %f
t:
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %b = load i32, ptr %g, align 4, !noundef !1
  ret i32 %b
f:
  ret i32 %a
}
define i32 @select_ptr_escape(ptr noalias readonly %p, i1 %c) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %q = select i1 %c, ptr %p, ptr %g
  %b = load i32, ptr %q, align 4, !noundef !1
  %s = add i32 %a, %b
  ret i32 %s
}
define i32 @call_ptr_escape(ptr noalias readonly %p) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %b = call i32 @helper(ptr %p)
  %s = add i32 %a, %b
  ret i32 %s
}
define i32 @phi_ptr_escape(ptr noalias readonly %p) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  br label %next
next:
  %q = phi ptr [ %p, %start ]
  %b = load i32, ptr %q, align 4, !noundef !1
  %s = add i32 %a, %b
  ret i32 %s
}
define i32 @sdiv_before_load(ptr noalias readonly %p, i32 noundef %x) {
start:
  %a = load i32, ptr %p, align 4, !noundef !1
  %q = sdiv i32 %a, %x
  %g = getelementptr inbounds nuw i8, ptr %p, i32 4
  %b = load i32, ptr %g, align 4, !noundef !1
  %s = add i32 %q, %b
  ret i32 %s
}
"#;
    assert_eq!(
        params_from_ir(ir, "pid_step"),
        Some(vec![
            Param::MutRefChecked(CheckedFields::new(
                "pid_step".into(),
                0,
                true,
                None,
                vec![(20, 2), (22, 2), (24, 2), (0, 8)],
            )),
            Param::Scalar,
            Param::Scalar,
        ])
    );
    for (sym, want) in [
        ("unguarded_other", vec![Param::Ref]),
        ("branch_option_payload", vec![Param::Ref]),
        ("scalar_branch_load", vec![Param::Ref, Param::Scalar]),
        ("select_ptr_escape", vec![Param::Ref, Param::Scalar]),
        ("call_ptr_escape", vec![Param::Ref]),
        ("phi_ptr_escape", vec![Param::Ref]),
        ("sdiv_before_load", vec![Param::Ref, Param::Scalar]),
    ] {
        assert_eq!(
            params_from_ir(ir, sym),
            Some(want),
            "{sym} must refuse RefChecked and fall back to safe ZeroInit"
        );
    }
}

#[test]
fn source_for_enforces_param_index_symbol_mutability_and_rlib_mode() {
    let ir = r#"
define i32 @_RNvNtCs1234_5krate3sub4pair(ptr noalias readonly %a, ptr noalias %b) {
start:
  %va = load i32, ptr %a, align 4, !noundef !1
  %vb = load i32, ptr %b, align 4, !noundef !1
  %s = add i32 %va, %vb
  ret i32 %s
}
"#;
    let params = params_from_ir(ir, "krate::sub::pair").expect("params_from_ir");
    let Param::RefChecked(cf0) = &params[0] else {
        panic!("expected RefChecked at param 0, got {params:?}");
    };
    let Param::MutRefChecked(cf1) = &params[1] else {
        panic!("expected MutRefChecked at param 1, got {params:?}");
    };
    assert_eq!(cf0.param_index(), 0);
    assert!(!cf0.is_mut());
    assert_eq!(cf1.param_index(), 1);
    assert!(cf1.is_mut());

    assert!(
        kernel_harness::source_for(Some(Path::new("lib.rs")), "krate::sub::pair", &[], &params)
            .is_ok()
    );

    let reused_slot = [
        Param::RefChecked(cf0.clone()),
        Param::RefChecked(cf0.clone()),
    ];
    let err = kernel_harness::source_for(
        Some(Path::new("lib.rs")),
        "krate::sub::pair",
        &[],
        &reused_slot,
    )
    .expect_err("reused param index must fail");
    assert!(
        err.contains("belong to parameter 0, not parameter 1"),
        "{err}"
    );

    let err =
        kernel_harness::source_for(Some(Path::new("lib.rs")), "krate::sub::other", &[], &params)
            .expect_err("wrong target path must fail in source_for");
    assert!(err.contains("do not match call target"), "{err}");

    let wrong_mut = [
        Param::MutRefChecked(cf0.clone()),
        Param::MutRefChecked(cf1.clone()),
    ];
    let err = kernel_harness::source_for(
        Some(Path::new("lib.rs")),
        "krate::sub::pair",
        &[],
        &wrong_mut,
    )
    .expect_err("mismatched mutability must fail");
    assert!(err.contains("mismatched mutability"), "{err}");

    let err = kernel_harness::source_for(None, "krate::sub::pair", &[], &params)
        .expect_err("unbound CheckedFields must fail with extern rlib");
    assert!(err.contains("not bound to an external rlib"), "{err}");

    let bound_params = params_from_ir_bound(ir, "krate::sub::pair", Some([0x5au8; 32]), false)
        .expect("bound params");
    assert!(kernel_harness::source_for(None, "krate::sub::pair", &[], &bound_params).is_ok());
    let err = kernel_harness::source_for(
        Some(Path::new("lib.rs")),
        "krate::sub::pair",
        &[],
        &bound_params,
    )
    .expect_err("rlib-bound CheckedFields must fail with local root");
    assert!(err.contains("bound to an external rlib"), "{err}");
}

#[test]
fn straight_in_rejects_unaligned_and_overflowing_code() {
    let mut image = [0u8; 32];
    image[4..8].copy_from_slice(&0x0000_8067u32.to_le_bytes());
    let ok = FuncSym {
        name: "ok".to_string(),
        addr: 4,
        size: 4,
    };
    assert!(straight_in(&image, &ok, &[]).is_ok());

    let unaligned_addr = FuncSym {
        name: "bad_addr".to_string(),
        addr: 2,
        size: 4,
    };
    let err = straight_in(&image, &unaligned_addr, &[]).expect_err("unaligned addr");
    assert!(err.contains("4-byte aligned"), "{err}");

    let unaligned_size = FuncSym {
        name: "bad_size".to_string(),
        addr: 4,
        size: 6,
    };
    let err = straight_in(&image, &unaligned_size, &[]).expect_err("unaligned size");
    assert!(err.contains("4-byte aligned"), "{err}");

    let overflow = FuncSym {
        name: "overflow".to_string(),
        addr: u32::MAX - 3,
        size: 8,
    };
    let err = straight_in(&image, &overflow, &[]).expect_err("addr + size overflow");
    assert!(err.contains("overflows"), "{err}");
}

#[test]
fn straight_in_ignores_auipc_x0_upper_tracking() {
    let mut image = [0u8; 32];
    image[16..20].copy_from_slice(&0x0000_0017u32.to_le_bytes());
    image[20..24].copy_from_slice(&0x0000_0067u32.to_le_bytes());
    let jump = FuncSym {
        name: "auipc_x0_jr".to_string(),
        addr: 16,
        size: 8,
    };
    let err = straight_in(&image, &jump, &[]).expect_err("auipc x0 + jr x0 must fail");
    assert!(err.contains("jumps indirectly"), "{err}");

    image[20..24].copy_from_slice(&0x0000_00e7u32.to_le_bytes());
    let panic_sym = FuncSym {
        name: "_RNvNtCs1234_4core9panicking9panic_fmt".to_string(),
        addr: 16,
        size: 4,
    };
    let err = straight_in(&image, &jump, &[panic_sym]).expect_err("auipc x0 + jalr x0");
    assert!(err.contains("calls through a register"), "{err}");
}
