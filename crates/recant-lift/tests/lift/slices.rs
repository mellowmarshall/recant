//! Slice parameters (#466, #471): name-rule refusals when no capacity is
//! given (including unnamed `%0, i64 %1` slice bindings, while non-slices
//! `{*const u8, u64}`, `Option<&[u8]>` and `(&u8, usize)` keep their
//! non-slice refusals), external read-only slice capacities via
//! [`recant_lift::lift_with`] / [`recant_lift::lift_copy_with`], capacity
//! and bounded-`i64` refusals, overlapping caller `&[u8]` slices in
//! disjoint copy-in regions, and all three copies of `crc32::checksum` and
//! `crc32::checksum_table` (`workloads`, `kernels`, `arrays`) against
//! native code on the R-MIR interpreter, the backend, the emulator and
//! `core.bend`.

use crate::ir;

use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::{FUEL, Wrapped};
use recant_lift::{Contract, Error, Lifted, Slice, lift, lift_copy_with, lift_with};
use recant_lift_kernels::crc32;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::Path;

const SUITE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-suite/src/lib.rs"
);
const ARRAYS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/arrays.rs"
);
const WORKLOADS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-workloads/src/lib.rs"
);

fn arrays_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| ir::compile_crate_host(ARRAYS, "arrays", 0))
}

fn workloads_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("workloads-crc32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = dir.join("lib.rs");
        let crc_path = Path::new(WORKLOADS)
            .parent()
            .expect("src")
            .join("crc32.rs")
            .canonicalize()
            .expect("crc32.rs");
        std::fs::write(
            &src,
            format!(
                "#![no_std]
#[path = {:?}]
pub mod crc32;
",
                crc_path
            ),
        )
        .expect("write wrapper");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

/// Real rustc-emitted IR for Rust slice/non-slice forms, element widths,
/// and two-slice functions, compiled once per test binary.
fn forms_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("slice-forms-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = dir.join("forms.rs");
        std::fs::write(
            &src,
            r#"#![no_std]
#[repr(C)]
pub struct Raw { pub p: *const u8, pub n: u64 }

#[inline(never)]
pub fn reassigned_mut(mut s: &mut [u8]) -> u32 {
    if !s.is_empty() { s = &mut s[1..]; }
    s.len() as u32
}
#[inline(never)]
pub fn raw_by_value(s: Raw) -> u32 { (s.p as usize as u32).wrapping_add(s.n as u32) }
#[inline(never)]
pub fn opt_slice(x: Option<&[u8]>) -> u32 { x.map_or(0, |s| s.len() as u32) }
#[inline(never)]
pub fn tuple_beside_slice(s: &[u8], t: (&u8, usize)) -> u32 {
    let head = if s.is_empty() { 0 } else { s[0] as u32 };
    head ^ (*t.0 as u32) ^ (t.1 as u32)
}
#[inline(never)]
pub fn mut_slice(x: &mut [u8]) -> u32 { x.len() as u32 }
#[inline(never)]
pub fn slice_u64(x: &[u64]) -> u32 { if x.is_empty() { 0 } else { x[0] as u32 } }
#[inline(never)]
pub fn head_u16(s: &[u16]) -> u32 { if s.is_empty() { 0 } else { s[0] as u32 } }
#[inline(never)]
pub fn head_u32(s: &[u32]) -> u32 { if s.is_empty() { 0 } else { s[0] } }
#[inline(never)]
pub fn xor_two_slices(a: &[u8], b: &[u8]) -> u32 {
    let va = if a.is_empty() { 0 } else { a[0] as u32 };
    let vb = if b.is_empty() { 0 } else { (b[0] as u32) << 8 };
    va ^ vb
}
"#,
        )
        .expect("write forms.rs");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "forms", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

fn xor_two_slices_native(a: &[u8], b: &[u8]) -> u32 {
    let va = a.first().map_or(0, |&x| u32::from(x));
    let vb = b.first().map_or(0, |&y| u32::from(y) << 8);
    va ^ vb
}

fn construct_with(ir: &str, name: &str, slices: &[(&str, u32)]) -> String {
    match lift_with(ir, name, slices) {
        Err(Error::Unsupported { construct, .. }) => construct,
        Err(e) => panic!("{name}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{name} lifted"),
    }
}

fn construct(ir: &str, name: &str) -> String {
    match lift(ir, name) {
        Err(Error::Unsupported { construct, .. }) => construct,
        Err(e) => panic!("{name}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{name} lifted"),
    }
}

fn slice_msg(ptr: &str, len: &str) -> String {
    format!("a slice parameter `%{ptr}` of run-time length `%{len}` (`&[T]` or `&mut [T]`)")
}

const POINTER: &str = "that is not `noalias` and `dereferenceable`";

/// Run wrapped slice program `l` forward and backward on R-MIR interpreter
/// and PISA-T emulator, checking `want` and `cost::infer` finiteness.
fn check_run(l: &Lifted, args: &[u32], mem: &[u32], want: u32) -> (Vec<u32>, Vec<u32>) {
    let w: &Wrapped = l.memory.as_ref().expect("wrapped data memory");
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

#[test]
fn real_slices_and_non_slices_keep_their_distinct_refusals() {
    for name in ["kernels::crc32::checksum", "kernels::crc32::checksum_table"] {
        let c = construct(ir::ir_host(), name);
        assert!(c.starts_with(&slice_msg("data.0", "data.1")), "{name}: {c}");
    }
    let suite = ir::compile_crate_host(SUITE, "suite", 0);
    for name in ["suite::adler32::update", "suite::adler32::checksum"] {
        let c = construct(&suite, name);
        assert!(c.starts_with(&slice_msg("data.0", "data.1")), "{name}: {c}");
    }
    // Real stdlib `quicksort` in `arrays` IR and `forms::reassigned_mut`
    // have unnamed `%0, i64 %1` slice parameters (#466 review, Goal 1).
    let qsort = arrays_ir()
        .lines()
        .find_map(|l| {
            let rest = l.strip_prefix("define ")?;
            let (_, after) = rest.split_once('@')?;
            let sym = after.split('(').next()?.trim_matches('"');
            sym.contains("9quicksort9quicksort").then_some(sym)
        })
        .expect("quicksort symbol");
    // Since #509 the gate refuses these real functions first, at a line no
    // production takes (a parameter attribute or an instruction no taken
    // function has): the line is named, and the slice rules stay behind it.
    let gated =
        |c: &str, part: &str| c.starts_with("a line of no allowed shape: `") && c.contains(part);
    let c = construct(arrays_ir(), qsort);
    assert!(gated(&c, "define void @"), "quicksort: {c}");
    let c = construct(forms_ir(), "forms::reassigned_mut");
    assert!(gated(&c, "readnone captures(none) %0"), "{c}");
    let c = construct(forms_ir(), "forms::raw_by_value");
    assert!(gated(&c, "ptrtoint ptr %s.0"), "{c}");
    let c = construct(forms_ir(), "forms::opt_slice");
    assert!(gated(&c, "captures(address_is_null) %x.0"), "{c}");

    // Real `(&u8, usize)` beside an active slice `("s.0", 4)`: `%t.0` is
    // `noalias` + `dereferenceable(1)`, so it is placed as a 1-byte fixed
    // array FIRST, and `%t.1` is refused as a non-slice `i64` parameter.
    let c = construct_with(forms_ir(), "forms::tuple_beside_slice", &[("s.0", 4)]);
    assert!(
        c.contains("i64") && !c.contains("slice"),
        "tuple_beside_slice: {c}"
    );
}

#[test]
fn hand_written_slice_name_rules_and_capacity_refusals() {
    let len = "i64 noundef range(i64 0, -9223372036854775808)";
    let ptr = "ptr noalias noundef nonnull align 1";
    let ro = "ptr noalias noundef nonnull readonly align 1";
    let hand = |params: &str, p: &str| {
        format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({params}) {{\nstart:\n  %b = load i8, ptr %{p}, align 1\n  %w = zext i8 %b to i32\n  ret i32 %w\n}}\n"
        )
    };
    for (params, p, wp, wl) in [
        (format!("{ro} %x.0, {len} %x.1"), "x.0", "x.0", "x.1"),
        (format!("{ptr} %x.0, {len} %x.1"), "x.0", "x.0", "x.1"),
        (format!("{ro} %0, {len} %1"), "0", "0", "1"),
        (format!("i32 noundef %0, {ptr} %1, {len} %2"), "1", "1", "2"),
    ] {
        assert!(construct(&hand(&params, p), "f").starts_with(&slice_msg(wp, wl)));
    }
    for (params, p) in [
        (format!("{ptr} %x.0, {len} %y.1"), "x.0"),
        (format!("{ptr} %x.0, i32 noundef %x.1"), "x.0"),
        (format!("{ptr} %x, {len} %x.1"), "x"),
        (format!("{ptr} %0, {len} %2"), "0"),
        (format!("i32 noundef %a, {ptr} %x.0"), "x.0"),
        (
            format!("ptr noalias noundef readonly align 1 %x.0, {len} %x.1"),
            "x.0",
        ),
        (
            format!("ptr noundef nonnull readonly align 1 %x.0, {len} %x.1"),
            "x.0",
        ),
        (
            format!("ptr noalias nonnull readonly align 1 %x.0, {len} %x.1"),
            "x.0",
        ),
    ] {
        let c = construct(&hand(&params, p), "f");
        assert!(c.contains(POINTER) && !c.contains("slice"), "{params}: {c}");
    }
    assert_eq!(
        construct(&hand(&format!("{len} %x.1, {ptr} %x.0"), "x.0"), "f"),
        "instruction `load`"
    );

    // Goal 2 capacity, mutability, element-size, overflow, store, and i64 refusals.
    let ok = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1) {{\nstart:\n  %e = icmp eq i64 %s.1, 0\n  br i1 %e, label %d, label %t\nt:\n  %b = load i8, ptr %s.0, align 1\n  %w = zext i8 %b to i32\n  br label %d\nd:\n  %r = phi i32 [ 0, %start ], [ %w, %t ]\n  ret i32 %r\n}}\n"
    );
    assert!(construct_with(&ok, "f", &[("s.0", 0)]).contains("capacity"));
    assert!(construct_with(&ok, "f", &[("s.0", 4), ("s.0", 4)]).contains("duplicate"));
    assert!(
        construct_with(&ok, "f", &[("s.0", 4), ("other.0", 4)]).contains("not a slice parameter")
    );
    assert!(
        construct_with(forms_ir(), "forms::xor_two_slices", &[("a.0", 4)])
            .starts_with(&slice_msg("b.0", "b.1"))
    );
    // since #509 the gate refuses these two first: `readnone` on the
    // `define` line, and a load of `i64` (the slice rules stay behind it)
    assert!(
        construct_with(forms_ir(), "forms::mut_slice", &[("x.0", 4)])
            .contains("a line of no allowed shape: `define noundef i32 @")
    );
    assert!(
        construct_with(forms_ir(), "forms::slice_u64", &[("x.0", 4)])
            .contains("element size is not 1, 2 or 4 bytes")
    );
    let no_range = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, i64 noundef %s.1) {{\nstart:\n  %b = load i8, ptr %s.0, align 1\n  %w = zext i8 %b to i32\n  ret i32 %w\n}}\n"
    );
    assert!(construct_with(&no_range, "f", &[("s.0", 4)]).contains(POINTER));
    let deref_pair = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1, {ro} dereferenceable(1) %t.0, {len} %t.1) {{\nstart:\n  %b = load i8, ptr %t.0, align 1\n  %w = zext i8 %b to i32\n  ret i32 %w\n}}\n"
    );
    let dc = construct_with(&deref_pair, "f", &[("s.0", 4)]);
    assert!(
        dc.contains("64-bit parameter `%t.1`") && !dc.contains("has no capacity"),
        "{dc}"
    );
    assert!(
        construct_with(forms_ir(), "forms::head_u32", &[("s.0", 1_073_741_824)])
            .contains("reaches 2^32")
    );
    assert!(
        construct_with(
            forms_ir(),
            "forms::xor_two_slices",
            &[("a.0", 2_147_483_648), ("b.0", 2_147_483_648)],
        )
        .contains("2^32 words")
    );
    assert!(
        construct_with(
            arrays_ir(),
            "arrays::crc32::checksum_table",
            &[("data.0", 1)]
        )
        .contains("byte 1 of `%data.0` (1 bytes)")
    );

    let st_const = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f({ro} %s.0, {len} %s.1) {{\nstart:\n  %v = load i8, ptr %s.0, align 1\n  store i8 %v, ptr %s.0, align 1\n  ret void\n}}\n"
    );
    assert!(construct_with(&st_const, "f", &[("s.0", 4)]).contains("store into slice"));
    let st_dyn = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f({ro} %s.0, {len} %s.1, i32 noundef %i) {{\nstart:\n  %z = zext i32 %i to i64\n  %p = getelementptr inbounds nuw i8, ptr %s.0, i64 %z\n  %v = load i8, ptr %s.0, align 1\n  store i8 %v, ptr %p, align 1\n  ret void\n}}\n"
    );
    assert!(construct_with(&st_dyn, "f", &[("s.0", 4)]).contains("store into slice"));

    let body = |line: &str| {
        format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1) {{\nstart:\n{line}\n  %e = icmp eq i64 %s.1, 0\n  %r = zext i1 %e to i32\n  ret i32 %r\n}}\n"
        )
    };
    for (line, sub) in [
        ("  %a = add i64 %s.1, 4294967296", "2^32"),
        ("  %a = add i64 %s.1, 4294967292", "2^32"),
        ("  %a = and i64 %s.1, %s.1", "64-bit"),
        ("  %a = and i64 4294967296, 4294967296", "2^32"),
        ("  %a = and i64 -2, -2", "2^32"),
        ("  %a = sub i64 %s.1, 1", "64-bit"),
        ("  %c = icmp ult i64 %s.1, 2", "icmp"),
        ("  %t = trunc i64 %s.1 to i8", "trunc"),
        ("  %t = trunc nuw i64 %s.1 to i1", "trunc"),
        ("  %t = trunc nsw i64 %s.1 to i1", "trunc"),
    ] {
        let c = construct_with(&body(line), "f", &[("s.0", 4)]);
        assert!(c.contains(sub), "{line}: {c}");
    }
    let mask_rhs = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({ro} %s.0, {len} %s.1) {{\nstart:\n  %m = and i64 %s.1, -2\n  %c = icmp eq i64 %m, 2\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
    );
    let mask_lhs = mask_rhs.replace("and i64 %s.1, -2", "and i64 -2, %s.1");
    let lr = lift_with(&mask_rhs, "f", &[("s.0", 4)]).expect("rhs mask");
    let ll = lift_with(&mask_lhs, "f", &[("s.0", 4)]).expect("lhs mask");
    for n in 0..=4u32 {
        check_run(&lr, &[n], &[1, 2, 3, 4], u32::from((n & !1) == 2));
        check_run(&ll, &[n], &[1, 2, 3, 4], u32::from((n & !1) == 2));
    }
}

#[test]
fn element_widths_and_overlapping_caller_slices_lift_and_run() {
    // 2-byte (`&[u16]`) and 4-byte (`&[u32]`) slice elements.
    let l16 = lift_with(forms_ir(), "forms::head_u16", &[("s.0", 4)]).expect("head_u16");
    check_run(&l16, &[0], &[0xbeef, 2, 3, 4], 0);
    check_run(&l16, &[3], &[0xbeef, 2, 3, 4], 0xbeef);
    let l32 = lift_copy_with(forms_ir(), "forms::head_u32", &[("s.0", 4)]).expect("head_u32");
    check_run(&l32, &[0], &[0xdead_beef, 2, 3, 4], 0);
    check_run(&l32, &[2], &[0xdead_beef, 2, 3, 4], 0xdead_beef);

    // Two-slice function called with overlapping caller `&[u8]` slices
    // `&buf[..4]` and `&buf[2..6]`: each is copied into its own disjoint
    // copy-in region (`mem[0..4]` and `mem[4..8]`).
    let l2 = lift_with(
        forms_ir(),
        "forms::xor_two_slices",
        &[("a.0", 4), ("b.0", 4)],
    )
    .expect("xor_two_slices");
    assert_eq!(
        l2.slices,
        vec![
            Slice {
                ptr: "a.0".into(),
                len: "a.1".into(),
                capacity: 4
            },
            Slice {
                ptr: "b.0".into(),
                len: "b.1".into(),
                capacity: 4
            },
        ]
    );
    let buf = [0x12u8, 0x34, 0x56, 0x78, 0x9a, 0xbc];
    let (a, b) = (&buf[..4], &buf[2..6]);
    let mut mem = vec![0xeeu32; 8];
    for (i, &x) in a.iter().enumerate() {
        mem[i] = u32::from(x);
    }
    for (i, &y) in b.iter().enumerate() {
        mem[4 + i] = u32::from(y);
    }
    check_run(
        &l2,
        &[a.len() as u32, b.len() as u32],
        &mem,
        xor_two_slices_native(a, b),
    );
    // Shorter lengths leave trailing bytes in `[len, capacity)` unread.
    check_run(&l2, &[2, 3], &mem, xor_two_slices_native(&a[..2], &b[..3]));
    check_run(&l2, &[1, 1], &mem, xor_two_slices_native(&a[..1], &b[..1]));
    check_run(&l2, &[0, 0], &mem, 0);
}

#[test]
fn all_three_copies_of_crc32_checksum_and_checksum_table_lift_and_run() {
    // All 3 copies (`workloads`, `kernels`, `arrays`) of both `checksum`
    // and `checksum_table` lift with `lift_with` and `lift_copy_with`!
    for (ir_text, prefix) in [
        (workloads_ir(), "workloads"),
        (ir::ir_host(), "kernels"),
        (arrays_ir(), "arrays"),
    ] {
        for func in ["checksum", "checksum_table"] {
            let path = format!("{prefix}::crc32::{func}");
            let l = lift_with(ir_text, &path, &[("data.0", 9)])
                .unwrap_or_else(|e| panic!("{path}: {e}"));
            let lc = lift_copy_with(ir_text, &path, &[("data.0", 9)])
                .unwrap_or_else(|e| panic!("{path} copy: {e}"));
            assert_eq!(l.module, lc.module, "{path}");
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

    // Differential runs across `0..=capacity` at edge, even, and odd
    // capacities (including RFC "123456789" -> 0xCBF4_3926 and non-zero
    // padding bytes in `data[len..capacity)`).
    let rfc = b"123456789";
    assert_eq!(crc32::checksum(rfc), 0xcbf4_3926);
    assert_eq!(crc32::checksum_table(rfc), 0xcbf4_3926);

    type Case = (&'static str, &'static [u32], fn(&[u8]) -> u32);
    let cases: [Case; 2] = [
        ("kernels::crc32::checksum", &[1, 8, 9], crc32::checksum),
        (
            "kernels::crc32::checksum_table",
            &[2, 8, 9],
            crc32::checksum_table,
        ),
    ];
    for (func, caps, native) in cases {
        for &cap in caps {
            let l = lift_with(ir::ir_host(), func, &[("data.0", cap)]).expect(func);
            let msize = l.memory.as_ref().expect("mem").msize() as usize;
            let table_words: Vec<u32> = l
                .memory
                .as_ref()
                .expect("mem")
                .memory
                .arrays
                .iter()
                .skip(1)
                .flat_map(|a| a.init.clone().unwrap_or_default())
                .collect();
            // #773: the slice pads to its power-of-two slots (9 -> 16)
            let slots = l.memory.as_ref().expect("mem").memory.arrays[0]
                .slot_len()
                .expect("slots");
            assert_eq!(slots, cap.next_power_of_two(), "{func} at {cap}");
            for len in 0..=cap as usize {
                let mut mem = vec![0xa5u32; slots as usize];
                for i in 0..len {
                    mem[i] = u32::from(rfc[i]);
                }
                mem.extend_from_slice(&table_words);
                assert_eq!(mem.len(), msize);
                check_run(&l, &[len as u32], &mem, native(&rfc[..len]));
            }
        }
    }
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn crc32_slices_run_on_core_bend() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome;

    let rfc = b"123456789";
    for (func, tag) in [
        ("arrays::crc32::checksum", "recant-lift-crc32-slice"),
        (
            "arrays::crc32::checksum_table",
            "recant-lift-crc32-table-slice",
        ),
    ] {
        let l = lift_with(arrays_ir(), func, &[("data.0", 9)]).expect(func);
        let w = l.memory.as_ref().expect("mem");
        let table_words: Vec<u32> = w
            .memory
            .arrays
            .iter()
            .skip(1)
            .flat_map(|a| a.init.clone().unwrap_or_default())
            .collect();
        let t = recant_ast::lower::lower(&w.program).expect("core terms");
        let (mut execs, mut want) = (Vec::new(), Vec::new());
        for len in [0usize, 4, 9] {
            let mut mem = vec![0x5au32; 9];
            for i in 0..len {
                mem[i] = u32::from(rfc[i]);
            }
            mem.extend_from_slice(&table_words);
            let (start, end) = check_run(&l, &[len as u32], &mem, crc32::checksum(&rfc[..len]));
            let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                inverse,
                and_back,
                fuel: FUEL,
                budget: 64,
                start: s.to_vec(),
                vars: t.vars,
            };
            execs.push(mk(false, true, &start));
            execs.push(mk(true, false, &end));
            want.push(vec![Outcome::Ok(end), Outcome::Ok(start.clone())]);
            want.push(vec![Outcome::Ok(start)]);
        }
        let core = include_str!("../../../../spec/core/core.bend");
        let got = exec_all(core, &execs, tag).unwrap_or_else(|e| panic!("{func}: {e}"));
        assert_eq!(got, want, "{func}");
    }
}
