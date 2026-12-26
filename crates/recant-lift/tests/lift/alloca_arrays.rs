//! End-to-end tests for local `alloca` arrays, bounded dynamic indexing,
//! typed `alloca [N x i32]`, call-with-arrays, and fail-closed bounds,
//! aliasing, mutability, and escaping refusals (#507, #462).

use crate::arrays_recur_src as native;
use crate::edit::edited;
use crate::support;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::Path;

pub fn ir_rv32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_src(false))
}

fn ir_host() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_src(true))
}

fn compile_src(host: bool) -> String {
    let src_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/support/arrays_recur_src.rs")
        .canonicalize()
        .expect("arrays_recur_src.rs");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "arrays-recur-{}-{}",
        if host { "host" } else { "rv32" },
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("tmpdir");
    let root = dir.join("lib.rs");
    std::fs::write(
        &root,
        format!("#![no_std]\n#[path = {src_path:?}]\npub mod k;\n"),
    )
    .expect("write root");
    let p = root.to_str().expect("utf8");
    let text = if host {
        support::ir::compile_crate_host(p, "arrays_recur", 0)
    } else {
        support::ir::compile_crate_default(p, "arrays_recur", 0)
    };
    std::fs::remove_dir_all(&dir).ok();
    text
}

fn check_scalar(l: &Lifted, cases: &[Vec<u32>], want: impl Fn(&[u32]) -> u32) {
    let c = l.checked().expect("wf::check");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "park::check");
    let pisa = recant_backend::compile(&c).expect("pisa compile");
    let fuel = l.fuel();
    for args in cases {
        let start = l.store(args);
        let end = run(&c, Dir::Forward, fuel, 64, &start)
            .unwrap_or_else(|e| panic!("forward {args:?}: {e:?}"));
        assert_eq!(end[l.out()], want(args), "value mismatch on {args:?}");
        let n = l.inputs.len();
        assert_eq!(end[..n], start[..n], "inputs mutated on {args:?}");
        assert!(
            end[n + 1..].iter().all(|&v| v == 0),
            "ancillas dirty on {args:?}"
        );
        assert_eq!(
            run(&c, Dir::Backward, fuel, 64, &end),
            Ok(start.clone()),
            "backward parity on {args:?}"
        );
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 200_000) {
                Outcome::Done(got) => assert_eq!(&got[..], to, "pisa {dir:?} on {args:?}"),
                other => panic!("pisa {dir:?} on {args:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn local_alloca_dynamic_u32_and_u16_parity_rv32_and_host() {
    for (label, ir) in [("rv32", ir_rv32()), ("host", ir_host())] {
        assert!(
            ir.contains("alloca [16 x i8]"),
            "{label}: expected real alloca"
        );
        let l32 = recant_lift::lift(ir, "arrays_recur::k::local_dyn_u32")
            .unwrap_or_else(|e| panic!("{label} local_dyn_u32: {e}"));
        let cases32: Vec<Vec<u32>> = vec![
            vec![0, 0, 0, 0],
            vec![10, 20, 0, 0],
            vec![10, 20, 1, 1],
            vec![10, 20, 2, 3],
            vec![0xdead_beef, 0x1234_5678, 7, 11],
            vec![u32::MAX, 1, 3, 2],
        ];
        check_scalar(&l32, &cases32, |a| {
            native::local_dyn_u32(a[0], a[1], a[2], a[3])
        });

        let l16 = recant_lift::lift(ir, "arrays_recur::k::local_dyn_u16")
            .unwrap_or_else(|e| panic!("{label} local_dyn_u16: {e}"));
        let cases16: Vec<Vec<u32>> = vec![
            vec![0, 0, 0, 0],
            vec![100, 250, 2, 2],
            vec![0xffff, 0x00ff, 5, 6],
            vec![0x1357, 0x2468, 3, 0],
        ];
        check_scalar(&l16, &cases16, |a| {
            u32::from(native::local_dyn_u16(a[0] as u16, a[1] as u16, a[2], a[3]))
        });

        let l8 = recant_lift::lift(ir, "arrays_recur::k::local_dyn_u8")
            .unwrap_or_else(|e| panic!("{label} local_dyn_u8: {e}"));
        let cases8: Vec<Vec<u32>> = vec![
            vec![0, 0, 0, 0],
            vec![0x12, 0x34, 3, 3],
            vec![0xff, 0x01, 5, 6],
            vec![0xab, 0xcd, 7, 2],
        ];
        check_scalar(&l8, &cases8, |a| {
            u32::from(native::local_dyn_u8(a[0] as u8, a[1] as u8, a[2], a[3]))
        });
    }
}

#[test]
fn typed_alloca_i32_two_index_gep_lifts_and_matches_native() {
    let ir = ir_rv32();
    let typed = edited(
        ir,
        "13local_dyn_u32",
        "%buf = alloca [16 x i8], align 4",
        "%buf = alloca [4 x i32], align 4",
    );
    let typed = edited(
        &typed,
        "13local_dyn_u32",
        "%3 = getelementptr inbounds nuw [4 x i8], ptr %buf, i32 %_9",
        "%3 = getelementptr inbounds nuw [4 x i32], ptr %buf, i32 0, i32 %_9",
    );
    let typed = edited(
        &typed,
        "13local_dyn_u32",
        "%4 = getelementptr inbounds nuw [4 x i8], ptr %buf, i32 %_14",
        "%4 = getelementptr inbounds nuw [4 x i32], ptr %buf, i32 0, i32 %_14",
    );
    let l = recant_lift::lift(&typed, "arrays_recur::k::local_dyn_u32")
        .unwrap_or_else(|e| panic!("typed [4 x i32]: {e}"));
    let cases = vec![
        vec![1, 2, 0, 0],
        vec![7, 9, 1, 2],
        vec![0x1111_2222, 0x3333_4444, 3, 3],
        vec![0xffff_0000, 0x0000_ffff, 6, 5],
    ];
    check_scalar(&l, &cases, |a| {
        native::local_dyn_u32(a[0], a[1], a[2], a[3])
    });
}

#[test]
fn local_alloca_indexed_in_input_bounded_loop_parity() {
    let ir = ir_rv32();
    let l = recant_lift::lift(ir, "arrays_recur::k::local_loop_u32")
        .unwrap_or_else(|e| panic!("local_loop_u32: {e}"));
    let cases = vec![
        vec![5, 0, 0],
        vec![5, 1, 0],
        vec![5, 4, 3],
        vec![5, 4, 7],
        vec![0xabcd, 8, 5],
        vec![0x1234, 99, 7],
    ];
    check_scalar(&l, &cases, |a| native::local_loop_u32(a[0], a[1], a[2]));
}

#[test]
fn call_with_local_and_param_arrays_parity() {
    let ir = ir_rv32();
    let l_one = recant_lift::lift(ir, "arrays_recur::k::local_call_arr")
        .unwrap_or_else(|e| panic!("local_call_arr: {e}"));
    let cases = vec![
        vec![0, 0, 0],
        vec![1, 2, 3],
        vec![0x1234_5678, 0x9abc_def0, 0x55aa_55aa],
        vec![u32::MAX, 42, 7],
    ];
    check_scalar(&l_one, &cases, |a| native::local_call_arr(a[0], a[1], a[2]));

    let l_two = recant_lift::lift(ir, "arrays_recur::k::local_call_two")
        .unwrap_or_else(|e| panic!("local_call_two: {e}"));
    check_scalar(&l_two, &cases, |a| native::local_call_two(a[0], a[1], a[2]));

    let l_param = recant_lift::lift(ir, "arrays_recur::k::param_call_arr")
        .unwrap_or_else(|e| panic!("param_call_arr: {e}"));
    let w = l_param.memory.as_ref().expect("param array memory");
    let c = recant_mir::wf::check(&w.module).expect("wrapped wf::check");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "wrapped park::check");
    let pisa = recant_backend::compile_mem(&c, w.msize()).expect("wrapped pisa");
    for (init_buf, k) in [
        ([0, 0, 0, 0], 0u32),
        ([1, 2, 3, 4], 5),
        ([0xdead_beef, 11, 22, 33], 0x7777),
    ] {
        let mut expected_buf = init_buf;
        let expected_ret = native::param_call_arr(&mut expected_buf, k);
        let mut start = w.store(&l_param, &[k]);
        start.extend_from_slice(&init_buf);
        let end = run(&c, Dir::Forward, recant_lift::wrap::FUEL, 64, &start).expect("fwd");
        assert_eq!(end[l_param.outputs[0]], expected_ret);
        let mem_off = start.len() - 4;
        assert_eq!(&end[mem_off..], &expected_buf[..]);
        assert_eq!(
            run(&c, Dir::Backward, recant_lift::wrap::FUEL, 64, &end),
            Ok(start.clone())
        );
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 200_000) {
                Outcome::Done(got) => assert_eq!(&got[..], to, "param pisa {dir:?}"),
                other => panic!("param pisa {dir:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn out_of_bounds_unbounded_uninit_aliasing_and_escaping_are_refused() {
    let ir = ir_rv32();

    let oob_dyn = edited(
        ir,
        "13local_dyn_u32",
        "%_9 = and i32 %wi, 3",
        "%_9 = and i32 %wi, 4",
    );
    let e = recant_lift::lift(&oob_dyn, "arrays_recur::k::local_dyn_u32")
        .expect_err("OOB dynamic index must fail")
        .to_string();
    assert!(e.contains("out of bounds"), "{e}");

    let unb_dyn = edited(
        ir,
        "13local_dyn_u32",
        "%3 = getelementptr inbounds nuw [4 x i8], ptr %buf, i32 %_9",
        "%3 = getelementptr inbounds nuw [4 x i8], ptr %buf, i32 %wi",
    );
    let e = recant_lift::lift(&unb_dyn, "arrays_recur::k::local_dyn_u32")
        .expect_err("unbounded dynamic index must fail")
        .to_string();
    assert!(e.contains("no static upper bound"), "{e}");

    let uninit = edited(
        ir,
        "13local_dyn_u32",
        "  store i32 %_0.i3, ptr %2, align 4",
        "",
    );
    let e = recant_lift::lift(&uninit, "arrays_recur::k::local_dyn_u32")
        .expect_err("uninitialized element must fail")
        .to_string();
    assert!(e.contains("before a store or a fill sets it"), "{e}");

    let oob_const = edited(
        ir,
        "13local_dyn_u32",
        "%2 = getelementptr inbounds nuw i8, ptr %buf, i32 12",
        "%2 = getelementptr inbounds nuw i8, ptr %buf, i32 16",
    );
    let e = recant_lift::lift(&oob_const, "arrays_recur::k::local_dyn_u32")
        .expect_err("OOB constant store must fail")
        .to_string();
    assert!(e.contains("at byte 16 of 16"), "{e}");

    let alias_same = edited(
        ir,
        "14local_call_two",
        "dereferenceable(16) %src,",
        "dereferenceable(16) %dst,",
    );
    let e = recant_lift::lift(&alias_same, "arrays_recur::k::local_call_two")
        .expect_err("aliasing call-with-array must fail")
        .to_string();
    assert!(e.contains("aliasing pointer arguments"), "{e}");

    let alias_overlap = edited(
        ir,
        "14local_call_two",
        "  %dst = alloca [16 x i8], align 4",
        "  %dst = alloca [20 x i8], align 4\n  %dst.sub = getelementptr inbounds nuw i8, ptr %dst, i32 4",
    );
    let alias_overlap = edited(
        &alias_overlap,
        "14local_call_two",
        "dereferenceable(16) %src,",
        "dereferenceable(16) %dst.sub,",
    );
    let e = recant_lift::lift(&alias_overlap, "arrays_recur::k::local_call_two")
        .expect_err("overlapping sub-slice aliasing must fail")
        .to_string();
    assert!(e.contains("aliasing pointer arguments"), "{e}");

    let oob_call = edited(
        ir,
        "14local_call_arr",
        "%buf = alloca [16 x i8], align 4",
        "%buf = alloca [12 x i8], align 4",
    );
    let e = recant_lift::lift(&oob_call, "arrays_recur::k::local_call_arr")
        .expect_err("OOB call-with-array must fail")
        .to_string();
    assert!(e.contains("out of bounds"), "{e}");

    let ro_to_mut = edited(
        ir,
        "14param_call_arr",
        "noundef align 4 captures(none) dereferenceable(16) %buf",
        "noundef readonly align 4 captures(none) dereferenceable(16) %buf",
    );
    let e = recant_lift::lift(&ro_to_mut, "arrays_recur::k::param_call_arr")
        .expect_err("readonly passed to mutable must fail")
        .to_string();
    assert!(e.contains("readonly"), "{e}");

    let escape = edited(
        ir,
        "13local_dyn_u32",
        "store i32 %_0.i3, ptr %2, align 4",
        "store ptr %buf, ptr %2, align 4",
    );
    assert!(
        recant_lift::lift(&escape, "arrays_recur::k::local_dyn_u32").is_err(),
        "escaping local alloca pointer must fail"
    );
}
