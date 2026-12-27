//! Native and reversible runs of the counted kernels on optimized LLVM IR.

#[path = "../../../recant-lift-kernels/src/counted.rs"]
mod native;

use recant_lift::{Lifted, lift_with};
use recant_mir::interp::run;
use recant_mir::ir::Dir;

fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile(&["-Cllvm-args=-unroll-count=1"]))
}

fn compile(extra: &[&str]) -> String {
    let mut key_parts: Vec<&[u8]> = vec![recant_lift::llvm::HOST_TARGET.as_bytes()];
    key_parts.extend(extra.iter().map(|s| s.as_bytes()));
    crate::ir::cached_build("counted", &key_parts, || {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(format!("counted-{}-{}.ll", std::process::id(), extra.len()));
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let out = std::process::Command::new(rustc)
            .args(recant_lift::llvm::RUSTC_FLAGS)
            .args([
                "--crate-type=lib",
                "--target",
                recant_lift::llvm::HOST_TARGET,
                "--emit=llvm-ir",
                "-o",
            ])
            .arg(&path)
            .args(extra)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../recant-lift-kernels/src/counted.rs"
            ))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        text
    })
}

fn lift(name: &str, caps: &[(&str, u32)], times: usize) -> Lifted {
    lift_ir(ir(), name, caps, times)
}

fn lift_ir(text: &str, name: &str, caps: &[(&str, u32)], times: usize) -> Lifted {
    let l = lift_with(text, &format!("counted::{name}"), caps)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(l.unrolled.len(), 1);
    assert_eq!(l.unrolled[0].times, times);
    assert!(!crate::support::has_burn(&l.module));
    l
}

fn memory(l: &Lifted, args: &[u32], data: &[u32], want: &[u32]) {
    let w = l.memory.as_ref().unwrap();
    let c = recant_mir::wf::check(&w.module).unwrap();
    assert!(!crate::support::has_burn(&w.module));
    assert_eq!(recant_mir::park::check(&c), Ok(()));
    let mut start = w.store(l, args);
    let vars = start.len();
    start.extend((0..w.msize()).map(|i| 0x5a5a0000 | i));
    start[vars..vars + data.len()].copy_from_slice(data);
    let mut end = start.clone();
    end[vars..vars + want.len()].copy_from_slice(want);
    for (word, &slot) in w.memory.words.iter().zip(&w.inputs) {
        end[slot] = start[vars + w.memory.address(word) as usize];
    }
    assert_eq!(
        run(&c, Dir::Forward, l.fuel(), 128, &start),
        Ok(end.clone()),
        "{args:?}"
    );
    assert_eq!(run(&c, Dir::Backward, l.fuel(), 128, &end), Ok(start));
}

#[test]
fn add_round_key() {
    let l = lift("add_round_key", &[], 16);
    let mut state = std::array::from_fn(|i| (i * 17) as u8);
    let key = std::array::from_fn(|i| (238 - i * 9) as u8);
    let data: Vec<_> = state.into_iter().chain(key).map(u32::from).collect();
    native::add_round_key(&mut state, &key);
    memory(&l, &[], &data, &state.map(u32::from));
}

#[test]
fn scratch_table() {
    let l = lift("scratch_table", &[], 7);
    for count in 0..=8 {
        for slot in 0..8 {
            let seed = u32::MAX - slot;
            crate::support::check(
                &l,
                "scratch_table",
                &[count, seed, slot],
                native::scratch_table(count as u8, seed, slot),
                128,
            );
        }
    }
}

#[test]
fn rewritten_scratch_gep_needs_no_flag() {
    let text = crate::edit::edited(
        ir(),
        "scratch_table",
        "%1 = getelementptr inbounds nuw [4 x i8], ptr %table",
        "%1 = getelementptr [4 x i8], ptr %table",
    );
    let l = lift_ir(&text, "scratch_table", &[], 7);
    crate::support::check(
        &l,
        "scratch_table",
        &[7, 13, 5],
        native::scratch_table(7, 13, 5),
        128,
    );
}

#[test]
fn fold_pairs() {
    let l = lift("fold_pairs", &[], 8);
    for n in 0..=16 {
        crate::support::check(
            &l,
            "fold_pairs",
            &[n, u32::MAX],
            native::fold_pairs(n as u8, u32::MAX),
            128,
        );
    }
}

#[test]
fn odd_bytes() {
    let l = lift("odd_bytes", &[], 8);
    let mut dst = [0x45; 16];
    native::odd_bytes(&mut dst, 254);
    memory(&l, &[254], &[0x45; 16], &dst.map(u32::from));
}

fn samples(name: &str, kernel: fn(&mut [i16], i16)) {
    let l = lift(name, &[("dst.0", 7)], 7);
    for n in 0..=7 {
        let mut dst = [i16::MAX, -1, i16::MIN, 10, 39, 88, -44];
        let input = dst.map(|x| u32::from(x as u16));
        kernel(&mut dst[..n], -3);
        memory(
            &l,
            &[n as u32, 0xfffd],
            &input,
            &dst.map(|x| u32::from(x as u16)),
        );
    }
}

#[test]
fn fill_samples() {
    samples("fill_samples", native::fill_samples);
}

#[test]
fn bias_samples() {
    samples("bias_samples", native::bias_samples);
}

#[test]
fn alternate() {
    check_alternate(&lift("alternate", &[("dst.0", 7)], 4));
}

#[test]
fn header_and_back_edge() {
    let text = compile(&[
        "-Cllvm-args=-unroll-count=1",
        "-Cllvm-args=-rotation-max-header-size=0",
    ]);
    check_alternate(&lift_ir(&text, "alternate", &[("dst.0", 7)], 5));
}

fn check_alternate(l: &Lifted) {
    for n in 0..=7 {
        let mut dst = [0xabcd; 7];
        native::alternate(&mut dst[..n]);
        memory(l, &[n as u32], &[0xabcd; 7], &dst.map(u32::from));
    }
}

#[test]
fn mix_samples() {
    let l = lift("mix_samples", &[("dst.0", 7), ("src.0", 5)], 5);
    for n in 0..=7 {
        for m in 0..=5 {
            let mut dst = [i16::MAX, -1, i16::MIN, 10, 39, 88, -44];
            let src = [1, i16::MIN, -1, 300, 8];
            let data: Vec<_> = dst
                .into_iter()
                .chain([0])
                .chain(src)
                .map(|x| u32::from(x as u16))
                .collect();
            native::mix_samples(&mut dst[..n], &src[..m]);
            memory(
                &l,
                &[n as u32, m as u32],
                &data,
                &dst.map(|x| u32::from(x as u16)),
            );
        }
    }
}

#[test]
fn signed_fold() {
    let l = lift("signed_fold", &[], 8);
    let text = crate::edit::edited(ir(), "signed_fold", "add nuw nsw i64", "add nsw i64");
    let signed = lift_ir(&text, "signed_fold", &[], 8);
    for n in i8::MIN..=i8::MAX {
        for lifted in [&l, &signed] {
            crate::support::check(
                lifted,
                "signed_fold",
                &[n as u8 as u32, 17],
                native::signed_fold(n, 17),
                128,
            );
        }
    }
}

#[test]
fn prefix_updates_with_early_exit() {
    let text = compile(&[]);
    let words = lift_ir(&text, "prefix_xor", &[("dst.0", 6)], 6);
    let bytes = lift_ir(&text, "prefix_set", &[("dst.0", 6)], 6);
    for n in 0..=6 {
        for stop in 0..=6 {
            let data =
                std::array::from_fn::<_, 6, _>(|i| if i == stop { 0 } else { i as u32 + 19 });
            let mut dst = data;
            native::prefix_xor(&mut dst[..n], u32::MAX);
            memory(&words, &[n as u32, u32::MAX], &data, &dst);
            let mut dst = data.map(|x| x as u8);
            native::prefix_set(&mut dst[..n], 0x8a);
            memory(&bytes, &[n as u32, 0x8a], &data, &dst.map(u32::from));
        }
    }
}

fn refuse(name: &str, old: &str, new: &str, why: &str) {
    refuse_ir(&crate::edit::edited(ir(), name, old, new), name, why);
}

fn refuse_ir(text: &str, name: &str, why: &str) {
    let caps: &[(&str, u32)] = match name {
        "alternate" | "bias_samples" | "fill_samples" => &[("dst.0", 7)],
        "mix_samples" => &[("dst.0", 7), ("src.0", 5)],
        _ => &[],
    };
    let Err(err) = lift_with(text, &format!("counted::{name}"), caps) else {
        panic!("accepted {name}, expected {why}");
    };
    let msg = err.to_string();
    assert!(msg.contains(name) && msg.contains(why), "{msg}");
}

#[test]
fn missing_nuw() {
    refuse("alternate", "add nuw nsw i64", "add nsw i64", "lacks nuw");
}

#[test]
fn missing_index_nuw() {
    refuse(
        "odd_bytes",
        "shl nuw nsw i64",
        "shl nsw i64",
        "lacks a non-wrapping word bound",
    );
}

fn refuse_step(name: &str, step: &str, why: &str) {
    let add = ir()
        .lines()
        .skip_while(|l| !l.starts_with("define ") || !l.contains(name))
        .take_while(|l| *l != "}")
        .find(|l| l.contains(" = add nuw nsw i64 "))
        .unwrap();
    let (lhs, _) = add.rsplit_once(", ").unwrap();
    refuse(name, add, &format!("{lhs}, {step}"), why);
}

#[test]
fn signed_overflow() {
    refuse_step("signed_fold", "9223372036854775807", "at or above 2^32");
    refuse("signed_fold", "add nuw nsw i64", "add i64", "lacks nuw");
    refuse_step("signed_fold", "4294967295", "back-edge overflow");
}

#[test]
fn negative_limit() {
    refuse(
        "signed_fold",
        "sgt i8 %n, 0",
        "slt i8 %n, 0",
        "unproven signed i64 limit range",
    );
}

#[test]
fn unreachable_back_edge() {
    refuse_step("bias_samples", "2", "unit back-edge step");
}

#[test]
fn unknown_step() {
    refuse_step("alternate", "%dst.1", "unproven i64 back-edge step");
}

#[test]
fn missing_gep_nuw() {
    refuse(
        "alternate",
        "getelementptr inbounds nuw",
        "getelementptr",
        "counted getelementptr `%0` lacks nuw",
    );
}

#[test]
fn longer_source() {
    refuse(
        "mix_samples",
        "%dst.1, i64 range",
        "%src.1, i64 range",
        "not proven below live length",
    );
}

#[test]
fn cast_index() {
    let text = crate::edit::edited(
        ir(),
        "alternate",
        "%0 = getelementptr inbounds nuw [2 x i8], ptr %dst.0, i64 %i.sroa.0.05",
        "%index = zext nneg i16 %_6 to i64\n  %0 = getelementptr inbounds nuw [2 x i8], ptr %dst.0, i64 %index",
    );
    check_alternate(&lift_ir(&text, "alternate", &[("dst.0", 7)], 4));
}

#[test]
fn out_of_bounds_store() {
    refuse(
        "odd_bytes",
        "ptr %0, i64 1",
        "ptr %0, i64 2",
        "out-of-bounds store index",
    );
}

#[test]
fn aliasing_slice_pointers() {
    refuse(
        "mix_samples",
        "ptr noalias nofree noundef nonnull readonly",
        "ptr nofree noundef nonnull readonly",
        "not `noalias`",
    );
}

#[test]
fn missing_entry_guard() {
    refuse(
        "alternate",
        "icmp eq i64 %dst.1, 0",
        "icmp eq i64 %dst.1, 1",
        "not proven below live length",
    );
}

fn fill_memory(access: &str) -> String {
    use crate::pid_quant_ret_ir::{attr_group, edit_attr};
    let def = ir()
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("fill_samples"))
        .unwrap();
    edit_attr(ir(), &attr_group(def), ("memory(argmem: write)", access))
}

#[test]
fn phi_store_requires_argmem_write() {
    refuse_ir(
        &fill_memory("memory(argmem: read)"),
        "fill_samples",
        "a store through pointer parameter `%dst.0` under `memory` without `argmem: write`",
    );
}

#[test]
fn phi_load_rejects_writeonly() {
    let text = crate::edit::edited(
        &fill_memory("memory(argmem: readwrite)"),
        "fill_samples",
        "store i16 %sample, ptr %iter.sroa.0.04.i.i",
        "%old = load i16, ptr %iter.sroa.0.04.i.i, align 2\n  store i16 %sample, ptr %iter.sroa.0.04.i.i",
    );
    let allowed = crate::edit::edited(&text, "fill_samples", "writeonly ", "");
    lift_ir(&allowed, "fill_samples", &[("dst.0", 7)], 7);
    refuse_ir(
        &text,
        "fill_samples",
        "a load through `writeonly` pointer parameter `%dst.0`",
    );
}

#[test]
fn skipped_fill_exit() {
    refuse(
        "fill_samples",
        "ptr %iter.sroa.0.04.i.i, i64 2",
        "ptr %iter.sroa.0.04.i.i, i64 4",
        "unit back-edge step",
    );
}
