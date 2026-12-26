//! Pointer-iterator slice loops (#477): `getelementptr`, `phi ptr`,
//! `icmp eq`/`ne ptr`, and `load` over placed read-only slices on all copies
//! of `adler32::update` and `adler32::checksum` (`workloads` and `suite`),
//! 1/2/4-byte pointer-iterator loops, named provenance/comparison/store
//! refusals, and forward + backward execution on the R-MIR interpreter, the
//! PISA-T backend emulator, and `spec/core/core.bend`.

use crate::ir;

use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Error, Lifted, Slice, lift_copy_with, lift_with};
use recant_lift_suite::adler32;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::Path;

const SUITE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-suite/src/lib.rs"
);
const WORKLOADS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-workloads/src/lib.rs"
);

fn suite_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| ir::compile_crate_host(SUITE, "suite", 0))
}

fn workloads_adler_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| workloads_adler_for(recant_lift::llvm::HOST_TARGET))
}

/// The suite's RV32IM IR (committed, `recant-lift-kernels/ir32`).
const SUITE32: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");

/// The workloads' `adler32` module compiled for RV32IM (#536).
fn workloads_adler_ir32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| workloads_adler_for("riscv32im-unknown-none-elf"))
}

/// The workloads' `adler32.rs` as a crate of its own, compiled for `target`.
fn workloads_adler_for(target: &str) -> String {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("workloads-adler32-{target}-{}", std::process::id()));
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
    let text = ir::compile_crate_for(src.to_str().expect("utf8"), "workloads", 0, target);
    std::fs::remove_dir_all(&dir).ok();
    text
}

fn construct_with(ir: &str, name: &str, slices: &[(&str, u32)]) -> String {
    match lift_with(ir, name, slices) {
        Err(Error::Unsupported { construct, .. }) => construct,
        Err(e) => panic!("{name}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{name} unexpectedly lifted"),
    }
}

/// Run `l` (with `Memory`) on scalar `inputs` and `mem`, asserting forward and
/// backward execution on both the R-MIR interpreter and the PISA-T emulator,
/// and verifying that every memory word (including `[len, capacity)` padding)
/// is preserved.
fn check_run(l: &Lifted, args: &[u32], mem: &[u32], want: u32) -> (Vec<u32>, Vec<u32>) {
    let w = l.memory.as_ref().expect("wrapped data memory");
    assert_eq!(mem.len() as u32, w.msize());
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let mut end = start.clone();
    for (word, x) in w.memory.words.iter().zip(&w.inputs) {
        if l.contract == Contract::Copy {
            end[*x] = mem[w.memory.address(word) as usize];
        }
    }
    end[l.outputs[0]] = want;
    let c = recant_mir::wf::check(&w.module).expect("checked");
    assert_eq!(recant_mir::park::check(&c), Ok(()));
    let _events = recant_mir::cost::infer(&w.module)
        .main
        .expect("finite bounded cost");
    assert_eq!(run(&c, Dir::Forward, FUEL, 64, &start), Ok(end.clone()));
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 2_000_000) {
            EmuOutcome::Done(m) => assert_eq!(&m, to, "{dir:?}"),
            o => panic!("{dir:?}: {o:?}"),
        }
    }
    (start, end)
}

fn check_adler32_copies(caps: &[u32], all_lengths: bool, seeds: &[u32]) {
    let rfc = b"Wikipedia";
    assert_eq!(adler32::checksum(b""), 1);
    assert_eq!(adler32::checksum(rfc), 0x11e6_0398);
    assert_eq!(
        adler32::update(adler32::update(1, &rfc[..4]), &rfc[4..]),
        0x11e6_0398
    );

    for (ir_text, prefix) in [(workloads_adler_ir(), "workloads"), (suite_ir(), "suite")] {
        for func in ["update", "checksum"] {
            let path = format!("{prefix}::adler32::{func}");
            let l = lift_with(ir_text, &path, &[("data.0", 9)])
                .unwrap_or_else(|e| panic!("{path}: {e}"));
            let lc = lift_copy_with(ir_text, &path, &[("data.0", 9)])
                .unwrap_or_else(|e| panic!("{path} copy: {e}"));
            assert_eq!(l.slices, lc.slices, "{path}");
            assert_eq!(
                l.slices,
                vec![Slice {
                    ptr: "data.0".into(),
                    len: "data.1".into(),
                    capacity: 9,
                }],
                "{path}"
            );
            let wm = &l.memory.as_ref().expect("mem").module;
            recant_mir::wf::check(wm).expect("wf");
            assert!(
                recant_mir::cost::infer(wm).main.is_ok(),
                "{path} finite cost"
            );
        }
    }

    // Differential runs across capacities 1, 2, 3, 8, 9 and all lengths 0..=cap
    // with non-zero padding in `data[len..cap)`.
    for &cap in caps {
        let lu = lift_with(
            workloads_adler_ir(),
            "workloads::adler32::update",
            &[("data.0", cap)],
        )
        .expect("update");
        let lc = lift_copy_with(suite_ir(), "suite::adler32::checksum", &[("data.0", cap)])
            .expect("checksum");
        let lens: Vec<usize> = if all_lengths {
            (0..=cap as usize).collect()
        } else {
            vec![0, cap as usize / 2, cap as usize]
        };
        assert_eq!(slots(&lc), cap.next_power_of_two() as usize);
        assert_eq!(slots(&lu), slots(&lc));
        for len in lens {
            let mut mem = vec![0xa5u32; slots(&lc)];
            for i in 0..len {
                mem[i] = u32::from(rfc[i]);
            }
            check_run(&lc, &[len as u32], &mem, adler32::checksum(&rfc[..len]));
            for &seed in seeds {
                check_run(
                    &lu,
                    &[seed, len as u32],
                    &mem,
                    adler32::update(seed, &rfc[..len]),
                );
            }
        }
    }
}

/// RV32IM's copies of `adler32::update` and `adler32::checksum` (#536):
/// the form's offsets are 32-bit words there (the module's `i32` indexes),
/// each copy lifts with `%data.0` placed, and the lifts run equal to the
/// Rust functions at capacities 1, 8 and 9, every length up to the
/// capacity, forward and backward on the interpreter and the emulator
/// (one backend program per lift).
#[test]
fn rv32im_copies_of_adler32_lift_and_run() {
    let rfc = b"Wikipedia";
    for (ir_text, prefix) in [(workloads_adler_ir32(), "workloads"), (SUITE32, "suite")] {
        assert!(ir_text.contains("target triple = \"riscv32\""), "{prefix}");
        for cap in [1u32, 8, 9] {
            let caps = [("data.0", cap)];
            let path = |f: &str| format!("{prefix}::adler32::{f}");
            let lu = lift_with(ir_text, &path("update"), &caps).expect("update");
            let lc = lift_copy_with(ir_text, &path("checksum"), &caps).expect("checksum");
            let (mut runs_u, mut runs_c) = (Vec::new(), Vec::new());
            assert_eq!(slots(&lc), cap.next_power_of_two() as usize);
            assert_eq!(slots(&lu), slots(&lc));
            for len in 0..=cap as usize {
                let mut mem = vec![0xa5u32; slots(&lc)];
                for (m, b) in mem.iter_mut().zip(&rfc[..len]) {
                    *m = u32::from(*b);
                }
                runs_c.push((
                    vec![len as u32],
                    mem.clone(),
                    adler32::checksum(&rfc[..len]),
                ));
                for seed in [1u32, 0xfff0_fff0, 0x11e6_0398] {
                    let want = adler32::update(seed, &rfc[..len]);
                    runs_u.push((vec![seed, len as u32], mem.clone(), want));
                }
            }
            check_runs(&lu, &runs_u);
            check_runs(&lc, &runs_c);
        }
    }
}

/// The data-memory slots of `l`'s one slice (#773): its capacity rounded
/// up to a power of two.
fn slots(l: &Lifted) -> usize {
    let w = l.memory.as_ref().expect("wrapped data memory");
    w.memory.arrays[0].slot_len().expect("slots") as usize
}

/// [`check_run`]'s checks of `l` on each `(args, mem, want)` of `runs`,
/// with one backend program for all of them.
fn check_runs(l: &Lifted, runs: &[(Vec<u32>, Vec<u32>, u32)]) {
    let w = l.memory.as_ref().expect("wrapped data memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (args, mem, want) in runs {
        let mut start = w.store(l, args);
        start.extend_from_slice(mem);
        let mut end = start.clone();
        for (word, x) in w.memory.words.iter().zip(&w.inputs) {
            if l.contract == Contract::Copy {
                end[*x] = mem[w.memory.address(word) as usize];
            }
        }
        end[l.outputs[0]] = *want;
        assert_eq!(run(&c, Dir::Forward, FUEL, 64, &start), Ok(end.clone()));
        assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 2_000_000) {
                EmuOutcome::Done(m) => assert_eq!(&m, to, "{dir:?}"),
                o => panic!("{dir:?}: {o:?}"),
            }
        }
    }
}

#[test]
fn all_copies_of_adler32_update_and_checksum_lift_and_run_sample() {
    check_adler32_copies(&[2, 9], false, &[1]);
}

#[test]
#[ignore = "tier2"]
fn tier2_all_copies_of_adler32_update_and_checksum_lift_and_run() {
    let _budget = recant_meter_budgets::budget!();
    check_adler32_copies(&[1, 2, 3, 8, 9], true, &[1, 0xfff0_fff0, 0x11e6_0398]);
}

#[test]
fn pointer_iterator_widths_predicates_and_provenance_refusals() {
    let len8 = "i64 noundef range(i64 0, -9223372036854775808)";
    let len16 = "i64 noundef range(i64 0, 4611686018427387904)";
    let len32 = "i64 noundef range(i64 0, 2305843009213693952)";
    let ro8 = "ptr noalias noundef nonnull readonly align 1";
    let ro16 = "ptr noalias noundef nonnull readonly align 2";
    let ro32 = "ptr noalias noundef nonnull readonly align 4";

    // `icmp ne ptr` loop exit on `&[u8]`, plus 2-byte `&[u16]` and 4-byte `&[u32]`
    // pointer-iterator loops.
    let ne_u8 = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  %e = icmp eq i64 %s.1, 0\n  br i1 %e, label %exit, label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]\n  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]\n  %b = load i8, ptr %p, align 1\n  %w = zext i8 %b to i32\n  %nacc = xor i32 %acc, %w\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 1\n  %more = icmp ne ptr %np, %end\n  br i1 %more, label %loop, label %exit\nexit:\n  %r = phi i32 [ 0, %start ], [ %nacc, %loop ]\n  ret i32 %r\n}}\n"
    );
    let l_ne = lift_with(&ne_u8, "f", &[("s.0", 4)]).expect("ne_u8");
    check_run(&l_ne, &[0], &[0x11, 0x22, 0x44, 0x88], 0);
    check_run(&l_ne, &[3], &[0x11, 0x22, 0x44, 0x88], 0x11 ^ 0x22 ^ 0x44);

    let eq_u16 = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro16} %s.0, {len16} %s.1) {{\nstart:\n  %end = getelementptr inbounds nuw [2 x i8], ptr %s.0, i64 %s.1\n  %e = icmp eq i64 %s.1, 0\n  br i1 %e, label %exit, label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]\n  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]\n  %x = load i16, ptr %p, align 2\n  %w = zext i16 %x to i32\n  %nacc = add i32 %acc, %w\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 2\n  %done = icmp eq ptr %np, %end\n  br i1 %done, label %exit, label %loop\nexit:\n  %r = phi i32 [ 0, %start ], [ %nacc, %loop ]\n  ret i32 %r\n}}\n"
    );
    let l16 = lift_with(&eq_u16, "f", &[("s.0", 3)]).expect("eq_u16");
    // cap 3 pads to 4 slots (#773): the 4th holds garbage never read
    check_run(&l16, &[2], &[0x1001, 0x2002, 0xffff, 0xa5a5], 0x3003);

    let eq_u32 = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro32} %s.0, {len32} %s.1) {{\nstart:\n  %end = getelementptr inbounds nuw [4 x i8], ptr %s.0, i64 %s.1\n  %e = icmp eq i64 %s.1, 0\n  br i1 %e, label %exit, label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]\n  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]\n  %x = load i32, ptr %p, align 4\n  %nacc = xor i32 %acc, %x\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 4\n  %done = icmp eq ptr %np, %end\n  br i1 %done, label %exit, label %loop\nexit:\n  %r = phi i32 [ 0, %start ], [ %nacc, %loop ]\n  ret i32 %r\n}}\n"
    );
    let l32 = lift_copy_with(&eq_u32, "f", &[("s.0", 3)]).expect("eq_u32");
    check_run(
        &l32,
        &[2],
        &[0xdead_0000, 0x0000_beef, 0x9999_9999, 0xa5a5_a5a5],
        0xdead_beef,
    );

    // Cross-base `icmp`, cross-base `phi` (diamond and loop back-edge), fixed
    // array mixed with slice, non-local `null`/`poison`, relational/flagged
    // `icmp`, misaligned steps, and stores into derived slice pointers.
    let two_sig = format!("{ro8} %s0.0, {len8} %s0.1, {ro8} %s1.0, {len8} %s1.1");
    let cross_cmp = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({two_sig}) {{\nstart:\n  %c = icmp eq ptr %s0.0, %s1.0\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
    );
    let msg = construct_with(&cross_cmp, "f", &[("s0.0", 4), ("s1.0", 4)]);
    assert!(msg.contains("s0.0") && msg.contains("s1.0"), "{msg}");

    let cross_phi = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({two_sig}) {{\nstart:\n  %c = icmp eq i64 %s0.1, 0\n  br i1 %c, label %a, label %b\na:\n  br label %m\nb:\n  br label %m\nm:\n  %p = phi ptr [ %s0.0, %a ], [ %s1.0, %b ]\n  %x = load i8, ptr %p, align 1\n  %r = zext i8 %x to i32\n  ret i32 %r\n}}\n"
    );
    let msg = construct_with(&cross_phi, "f", &[("s0.0", 4), ("s1.0", 4)]);
    assert!(msg.contains("s0.0") && msg.contains("s1.0"), "{msg}");

    let cross_backedge = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({two_sig}) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s1.0, i64 %s1.1\n  br label %loop\nloop:\n  %p = phi ptr [ %s0.0, %start ], [ %np, %loop ]\n  %b = load i8, ptr %p, align 1\n  %np = getelementptr inbounds nuw i8, ptr %s1.0, i64 1\n  %d = icmp eq ptr %np, %end\n  br i1 %d, label %exit, label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    let msg = construct_with(&cross_backedge, "f", &[("s0.0", 4), ("s1.0", 4)]);
    assert!(msg.contains("s0.0") && msg.contains("s1.0"), "{msg}");

    let arr_phi = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, ptr noalias noundef nonnull readonly align 1 dereferenceable(4) %arr) {{\nstart:\n  %c = icmp eq i64 %s.1, 0\n  br i1 %c, label %a, label %b\na:\n  br label %m\nb:\n  br label %m\nm:\n  %p = phi ptr [ %s.0, %a ], [ %arr, %b ]\n  %x = load i8, ptr %p, align 1\n  %r = zext i8 %x to i32\n  ret i32 %r\n}}\n"
    );
    assert!(construct_with(&arr_phi, "f", &[("s.0", 4)]).contains("not derived from slice `%s.0`"));

    let arr_backedge = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, ptr noalias noundef nonnull readonly align 1 dereferenceable(4) %arr) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  br label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %ap, %loop ]\n  %b = load i8, ptr %p, align 1\n  %ap = getelementptr inbounds nuw i8, ptr %arr, i64 1\n  %d = icmp eq ptr %p, %end\n  br i1 %d, label %exit, label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    assert!(
        construct_with(&arr_backedge, "f", &[("s.0", 4)]).contains("not derived from slice `%s.0`")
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
            "store into slice",
        ),
    ] {
        let ir = format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  %keep = icmp eq ptr %s.0, %end\n{bad_line}\n  ret i32 %r\n}}\n"
        );
        let msg = construct_with(&ir, "f", &[("s.0", 4)]);
        assert!(msg.contains(sub), "{bad_line}: {msg}");
    }

    let misalign = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro16} %s.0, {len16} %s.1) {{\nstart:\n  %p = getelementptr inbounds nuw i8, ptr %s.0, i64 1\n  %c = icmp eq ptr %p, %s.0\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
    );
    assert!(construct_with(&misalign, "f", &[("s.0", 4)]).contains("misaligned"));

    // Dominating `zext ... to i64` into a derived slice pointer is refused
    // regardless of whether the dominating block appears textually before or
    // after the loop body (#482).
    let zext_before = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, i32 noundef %k) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  %zk = zext nneg i32 %k to i64\n  br label %loop\nloop:\n  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]\n  %b = load i8, ptr %p, align 1\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 %zk\n  %d = icmp eq ptr %np, %end\n  br i1 %d, label %exit, label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    assert!(
        construct_with(&zext_before, "f", &[("s.0", 4)])
            .contains("`zext` index `%zk` into derived slice pointer `%p`")
    );

    let zext_after_loop = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro8} %s.0, {len8} %s.1, i32 noundef %k) {{\nstart:\n  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1\n  br label %dom\nloop:\n  %p = phi ptr [ %s.0, %dom ], [ %np, %loop ]\n  %b = load i8, ptr %p, align 1\n  %np = getelementptr inbounds nuw i8, ptr %p, i64 %zk\n  %d = icmp eq ptr %np, %end\n  br i1 %d, label %exit, label %loop\ndom:\n  %zk = zext nneg i32 %k to i64\n  br label %loop\nexit:\n  %r = zext i8 %b to i32\n  ret i32 %r\n}}\n"
    );
    assert!(
        construct_with(&zext_after_loop, "f", &[("s.0", 4)])
            .contains("`zext` index `%zk` into derived slice pointer `%p`")
    );
}

#[test]
fn outside_min_refuses_wrapping_add_on_i32_and_narrow_widths() {
    let sig = "ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1";
    let mk_ir = |ty: &str, second: &str| {
        let ret_stmt = if ty == "i32" {
            "  ret i32 %nacc".to_string()
        } else {
            format!("  %rv = zext {ty} %nacc to i32\n  ret i32 %rv")
        };
        format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({sig}, i1 noundef %cond, {ty} noundef %x) {{\nstart:\n  br i1 %cond, label %b1, label %b2\nb1:\n  br label %pre\nb2:\n  br label %pre\npre:\n  %p = phi {ty} [ 10, %b1 ], [ {second}, %b2 ]\n  %init = add {ty} %p, 5\n  br label %loop\nloop:\n  %i = phi {ty} [ %init, %pre ], [ %next, %latch ]\n  %acc = phi {ty} [ %x, %pre ], [ %nacc, %latch ]\n  %nacc = xor {ty} %acc, %i\n  br label %latch\nlatch:\n  %next = add {ty} %i, 1\n  %done = icmp eq {ty} %next, 20\n  br i1 %done, label %exit, label %loop\nexit:\n{ret_stmt}\n}}\n"
        )
    };

    for ty in ["i32", "i8"] {
        let ok = lift_with(&mk_ir(ty, "12"), "f", &[("s.0", 20)])
            .unwrap_or_else(|e| panic!("{ty}: {e}"));
        assert_eq!(ok.unrolled.len(), 1);
        assert_eq!(
            ok.unrolled[0].times, 5,
            "{ty} non-wrapping [10, 12] + 5 -> [15, 17]"
        );

        match lift_with(&mk_ir(ty, "-1"), "f", &[("s.0", 20)]) {
            Err(Error::Unstructured { msg, .. }) => {
                assert!(msg.contains("no trip-count bound"), "{ty}: {msg}");
            }
            Err(e) => panic!("{ty}: expected Unstructured refusal, got {e}"),
            Ok(l) => panic!("{ty}: unexpectedly lifted with unroll {:?}", l.unrolled),
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn adler32_slices_run_on_core_bend() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome;

    let rfc = b"Wikipedia";
    let core = include_str!("../../../../spec/core/core.bend");

    // 1. `adler32::checksum` at capacity 9 across empty, odd, even, and full RFC lengths.
    let lc = lift_with(
        workloads_adler_ir(),
        "workloads::adler32::checksum",
        &[("data.0", 9)],
    )
    .expect("checksum");
    let wc = lc.memory.as_ref().expect("mem");
    let tc = recant_ast::lower::lower(&wc.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for len in [0usize, 1, 4, 9] {
        let mut mem = vec![0x5au32; slots(&lc)];
        for i in 0..len {
            mem[i] = u32::from(rfc[i]);
        }
        let (start, end) = check_run(&lc, &[len as u32], &mem, adler32::checksum(&rfc[..len]));
        let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
            procs: tc.procs.clone(),
            prog: tc.prog.clone(),
            inverse,
            and_back,
            fuel: FUEL,
            budget: 64,
            start: s.to_vec(),
            vars: tc.vars,
        };
        execs.push(mk(false, true, &start));
        execs.push(mk(true, false, &end));
        want.push(vec![Outcome::Ok(end), Outcome::Ok(start.clone())]);
        want.push(vec![Outcome::Ok(start)]);
    }
    let got = exec_all(core, &execs, "recant-lift-adler32-checksum").expect("core.bend checksum");
    assert_eq!(got, want);

    // 2. `adler32::update` at capacity 9 with incremental state chaining.
    let lu = lift_with(suite_ir(), "suite::adler32::update", &[("data.0", 9)]).expect("update");
    let wu = lu.memory.as_ref().expect("mem");
    let tu = recant_ast::lower::lower(&wu.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    let after_wiki = adler32::update(1, &rfc[..4]);
    for (seed, chunk) in [
        (1u32, &b""[..]),
        (1, &rfc[..1]),
        (1, &rfc[..4]),
        (after_wiki, &rfc[4..]),
        (1, &rfc[..]),
    ] {
        let mut mem = vec![0xc3u32; slots(&lu)];
        for (i, &b) in chunk.iter().enumerate() {
            mem[i] = u32::from(b);
        }
        let (start, end) = check_run(
            &lu,
            &[seed, chunk.len() as u32],
            &mem,
            adler32::update(seed, chunk),
        );
        let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
            procs: tu.procs.clone(),
            prog: tu.prog.clone(),
            inverse,
            and_back,
            fuel: FUEL,
            budget: 64,
            start: s.to_vec(),
            vars: tu.vars,
        };
        execs.push(mk(false, true, &start));
        execs.push(mk(true, false, &end));
        want.push(vec![Outcome::Ok(end), Outcome::Ok(start.clone())]);
        want.push(vec![Outcome::Ok(start)]);
    }
    let got = exec_all(core, &execs, "recant-lift-adler32-update").expect("core.bend update");
    assert_eq!(got, want);
}
