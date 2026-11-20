//! The measured CMOS count (`src/kernel.rs` states its source and
//! limits) on real Rust: the whole ChaCha quarter round of
//! crates/recant-lift-kernels against a count checked by hand; and the
//! near misses, each refused with its reason and no count: a function
//! that calls, a jump table and a tail call (`tests/fixture/near_misses.rs`)
//! before any run, and a run that stores other than the result words.
//! A branch out of a function's code is refused too, but rustc writes
//! none, so no real program here shows it.

use recant_baseline::kernel::{Call, count};
use recant_baseline::tools::Tools;
use std::path::{Component, Path, PathBuf};

/// The kernels crate's root.
fn kernels() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../recant-lift-kernels/src/lib.rs")
}

/// The near misses' crate root (crate `near_misses`).
fn near() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/near_misses.rs")
}

/// `to` relative to the working directory (`..` up to the common
/// ancestor), as a user may give it.
fn relative(to: &Path) -> PathBuf {
    let here = std::env::current_dir().expect("a working directory");
    let (here, to) = (
        here.canonicalize().expect("cwd"),
        to.canonicalize().expect("path"),
    );
    let (h, t): (Vec<Component>, Vec<Component>) =
        (here.components().collect(), to.components().collect());
    let common = h.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let mut out: PathBuf = std::iter::repeat_n(Component::ParentDir, h.len() - common).collect();
    out.extend(&t[common..]);
    assert!(out.is_relative(), "{}", out.display());
    out
}

/// A directory for one test's build and run, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("kernel-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("a directory");
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Count `path` of the crate `root` on `args`, which has `results` words,
/// in a scratch directory named for the test (`tag`).
fn run(
    tag: &str,
    root: &Path,
    path: &str,
    args: &[u32],
    results: usize,
) -> Result<recant_baseline::kernel::Count, String> {
    let call = Call {
        root,
        path,
        args,
        results,
        params: None,
        extern_rlib: None,
    };
    count(&Tools::from_env(), &call, &Scratch::new(tag).0)
}

/// RFC 8439 §2.1.1's quarter-round input.
const QR_IN: [u32; 4] = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];

/// `kernels::qr` on RFC 8439 §2.1.1's test vector retires 25
/// instructions in its code, and stores the vector's four output words.
///
/// The 25, by hand: the quarter round is four steps `a += b; d ^= a;
/// d <<<= k`, each an `add`, an `xor` and a rotate, which RV32IM (no
/// bit-manipulation extension) writes as `srli`, `slli` and `or`: 4 × 5 =
/// 20 instructions; the four result words go through the return slot
/// whose address the caller passes in `a0` (rustc returns a 16-byte tuple
/// by reference on RV32): 4 `sw`; and the `ret`: 25. The code is straight
/// line (no branch), so each instruction retires once, and its symbol's
/// size is 25 instructions (100 bytes), which the RV32 build's
/// disassembly (`llvm-objdump -d`, the toolchain's) shows in that order.
#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn quarter_round_count_is_checked_by_hand() {
    let c = run("qr", &kernels(), "kernels::qr", &QR_IN, 4).expect("counted");
    assert_eq!(c.code.size, 4 * 25, "{:?}", c.code);
    assert_eq!(c.retired, 25);
    assert_eq!(
        c.results,
        [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb]
    );
}

/// `kernels::refused_call` calls `crc32_step_set` (twice): its code
/// links (`jal ra`), so its address range is not its whole work; it is
/// refused, named, with no count. The refusal comes from the RV32 build's
/// code, before any simulation, so no simulator is needed.
#[test]
#[ignore = "needs the RV32IM Rust target (Baseline A's, scripts/baseline/setup.sh)"]
fn a_function_that_calls_has_no_count() {
    let e = run(
        "call",
        &kernels(),
        "kernels::refused_call",
        &[0xffff_ffff],
        1,
    )
    .expect_err("refused");
    assert!(e.contains("refused_call") && e.contains("calls `"), "{e}");
    assert!(e.contains("crc32_step_set"), "{e}");
}

/// `near_misses::dispatch`, a dense `match`, is a jump table: an
/// indirect jump (`jr a0`) inside its code, so the range may not be its
/// work alone; refused. Its crate root is given as a relative path, as a
/// user may (the harness's `#[path]` is resolved from its own directory,
/// so the count makes the root canonical first).
#[test]
#[ignore = "needs the RV32IM Rust target (Baseline A's, scripts/baseline/setup.sh)"]
fn a_jump_table_has_no_count() {
    let e = run(
        "jump",
        &relative(&near()),
        "near_misses::dispatch",
        &[3, 9],
        1,
    )
    .expect_err("refused");
    assert!(e.contains("dispatch` jumps indirectly"), "{e}");
}

/// `near_misses::tail` ends in a tail call to `mix` (`auipc t1; jr
/// off(t1)`, a jump that does not link and leaves the code): refused,
/// with the target named.
#[test]
#[ignore = "needs the RV32IM Rust target (Baseline A's, scripts/baseline/setup.sh)"]
fn a_tail_call_has_no_count() {
    let e = run("tail", &near(), "near_misses::tail", &[1], 1).expect_err("refused");
    assert!(e.contains("tail` jumps out of its code to `"), "{e}");
    assert!(e.contains("mix"), "{e}");
}

/// The whole quarter round asked for as one result word: the run stores
/// four, so it is refused, with no count.
#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn a_run_that_stores_other_than_the_results_has_no_count() {
    let e = run("words", &kernels(), "kernels::qr", &QR_IN, 1).expect_err("refused");
    assert!(e.contains("stored 4 words, not the 1 result words"), "{e}");
}

/// A reference parameter whose `Default` has a non-zero field traps cleanly
/// under IR-derived `Param::RefChecked`, is refused at compile time under safe
/// `ZeroInit` (`Param::Ref`), and refuses `CheckedFields` derived from a
/// different function, so PicoRV32 never measures a non-zero `Default` path
/// against a zero-initialized lifted run.
#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn a_nonzero_default_ref_arg_has_no_count() {
    use recant_baseline::kernel::{Param, params_from_ir};
    let near_root = near();
    let near_canon = near_root.canonicalize().expect("near_misses path");
    let scratch = Scratch::new("nonzero-def");
    let wrap_path = scratch.0.join("near_wrap.rs");
    std::fs::write(
        &wrap_path,
        format!("#![no_std]\n#[path = {near_canon:?}]\npub mod near_misses;\n"),
    )
    .expect("write near_wrap.rs");
    let ir_path = scratch.0.join("near_misses.ll");
    let status = std::process::Command::new("rustc")
        .arg("--crate-name")
        .arg("harness")
        .arg("--crate-type=rlib")
        .arg("--target")
        .arg(recant_lift::llvm::RUSTC_TARGET)
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .arg("-C")
        .arg("debuginfo=0")
        .arg(format!("--emit=llvm-ir={}", ir_path.display()))
        .arg(&wrap_path)
        .status()
        .expect("rustc emits near_misses IR");
    assert!(status.success(), "near_misses LLVM IR emit failed");
    let ir_text = std::fs::read_to_string(&ir_path).expect("near_misses LLVM IR");
    let ir_params = params_from_ir(&ir_text, "harness::near_misses::nonzero_default_ref")
        .expect("params_from_ir for near_misses::nonzero_default_ref");
    assert!(
        matches!(ir_params.first(), Some(Param::RefChecked(cf)) if cf.fields() == [(0, 4)]),
        "expected RefChecked([(0, 4)]), got {ir_params:?}"
    );
    let checked = Call {
        root: &near_root,
        path: "near_misses::nonzero_default_ref",
        args: &[7],
        results: 1,
        params: Some(&ir_params),
        extern_rlib: None,
    };
    let e = count(&Tools::from_env(), &checked, &scratch.0.join("checked"))
        .expect_err("non-zero Default must trap, never return a count");
    assert!(e.contains("trap"), "{e}");

    // CheckedFields derived from another function must be refused before build.
    let mismatch = Call {
        root: &near_root,
        path: "near_misses::tail",
        args: &[7],
        results: 1,
        params: Some(&ir_params),
        extern_rlib: None,
    };
    let e_mis = count(&Tools::from_env(), &mismatch, &scratch.0.join("mismatch"))
        .expect_err("mismatched CheckedFields symbol must be refused");
    assert!(e_mis.contains("do not match call target"), "{e_mis}");

    // Stale CheckedFields from an earlier build of the same path after struct
    // layout changes must be refused against the freshly compiled harness IR.
    let stale_v1 = scratch.0.join("stale_crate.rs");
    std::fs::write(
        &stale_v1,
        "#![no_std]\n\
         #[repr(C)]\n\
         #[derive(Default)]\n\
         pub struct Pair { pub a: u32, pub b: u32 }\n\
         #[inline(never)]\n\
         pub fn read_a(p: &Pair) -> u32 { p.a }\n",
    )
    .expect("write stale v1");
    let stale_ir_path = scratch.0.join("stale_v1.ll");
    let st = std::process::Command::new("rustc")
        .args([
            "--crate-name",
            "stale_crate",
            "--crate-type=rlib",
            "--target",
        ])
        .arg(recant_lift::llvm::RUSTC_TARGET)
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", "debuginfo=0"])
        .arg(format!("--emit=llvm-ir={}", stale_ir_path.display()))
        .arg(&stale_v1)
        .status()
        .expect("rustc emits stale v1 IR");
    assert!(st.success(), "stale v1 IR emit failed");
    let stale_ir = std::fs::read_to_string(&stale_ir_path).expect("read stale v1 IR");
    let stale_params =
        params_from_ir(&stale_ir, "stale_crate::read_a").expect("params_from_ir stale v1");
    assert!(
        matches!(stale_params.first(), Some(Param::RefChecked(cf)) if cf.fields() == [(0, 4)]),
        "expected RefChecked([(0, 4)]), got {stale_params:?}"
    );
    // Reorder `Pair` in place so `p.a` moves to offset 4 while path stays identical.
    std::fs::write(
        &stale_v1,
        "#![no_std]\n\
         #[repr(C)]\n\
         #[derive(Default)]\n\
         pub struct Pair { pub pad: u32, pub a: u32 }\n\
         #[inline(never)]\n\
         pub fn read_a(p: &Pair) -> u32 { p.a }\n",
    )
    .expect("write stale v2");
    let stale_call = Call {
        root: &stale_v1,
        path: "stale_crate::read_a",
        args: &[],
        results: 1,
        params: Some(&stale_params),
        extern_rlib: None,
    };
    let e_stale = count(&Tools::from_env(), &stale_call, &scratch.0.join("stale"))
        .expect_err("stale CheckedFields after layout change must be refused");
    assert!(e_stale.contains("do not match compiled IR"), "{e_stale}");

    let unchecked = Call {
        root: &near_root,
        path: "near_misses::nonzero_default_ref",
        args: &[7],
        results: 1,
        params: Some(&[Param::Ref, Param::Scalar]),
        extern_rlib: None,
    };
    let e2 = count(&Tools::from_env(), &unchecked, &scratch.0.join("unchecked"))
        .expect_err("custom struct without checked fields must not compile under ZeroInit");
    assert!(e2.contains("rustc failed"), "{e2}");
}

/// Widened harness ABI on real `recant-workloads` co-built RV32IM `.rlib`:
/// `i64` scalars (positive & negative), `usize` with cold panic guard (valid
/// index succeeds; out-of-bounds index traps cleanly), `&mut [u32; 16]`,
/// `(u32, &[u8; 4])`, and `&mut PidQ15` inherent method.
#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn widened_abi_measures_i64_usize_arrays_struct_methods_and_rejects_taken_panic() {
    use recant_baseline::kernel::{BuiltRlib, Param, params_from_ir};
    let scratch = Scratch::new("widened");
    let ws = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rlib = scratch.0.join("librecant_workloads.rlib");
    let ir_path = scratch.0.join("recant_workloads.ll");
    let built = BuiltRlib::compile_package(
        &ws,
        "recant-workloads",
        &ir_path,
        &rlib,
        &scratch.0.join("target"),
    )
    .expect("recant-workloads rlib build");

    let tools = Tools::from_env();
    let measure = |tag: &str, path: &str, args: &[u32], params: &[Param], results: usize| {
        let call = Call {
            root: Path::new(""),
            path,
            args,
            results,
            params: Some(params),
            extern_rlib: Some(built.rlib_path()),
        };
        count(&tools, &call, &scratch.0.join(tag))
    };

    // 1. i64 scalar: positive and negative rounding match native Rust
    for acc in [0x0001_8000i64, -0x0001_8000i64] {
        let lo = acc as u32;
        let hi = ((acc as u64) >> 32) as u32;
        let c = measure(
            &format!("fir-{lo:x}"),
            "recant_workloads::fir::round_sat_q15",
            &[lo, hi],
            &[Param::Scalar],
            1,
        )
        .expect("fir::round_sat_q15 counted");
        let want = (recant_workloads::fir::round_sat_q15(acc) as u16) as u32;
        assert_eq!(c.results, [want]);
        assert!(c.retired > 0);
    }

    // 2. usize + cold panic branch: in-bounds succeeds; out-of-bounds traps cleanly
    let ok_fft = measure(
        "fft-ok",
        "recant_workloads::fft::quarter_cos_q15",
        &[0],
        &[Param::Scalar],
        1,
    )
    .expect("fft::quarter_cos_q15(0) counted");
    assert_eq!(
        ok_fft.results,
        [(recant_workloads::fft::quarter_cos_q15(0) as u16) as u32]
    );
    let oob_idx = (recant_workloads::fft::MAX_LEN / 4 + 1) as u32;
    let err_fft = measure(
        "fft-oob",
        "recant_workloads::fft::quarter_cos_q15",
        &[oob_idx],
        &[Param::Scalar],
        1,
    )
    .expect_err("out-of-bounds panic must fail, never return a count");
    assert!(err_fft.contains("trap"), "{err_fft}");

    // 3. &mut [u32; 16] returning ()
    let chacha = measure(
        "chacha-rounds",
        "recant_workloads::chacha20::rounds",
        &[],
        &[Param::MutRef],
        0,
    )
    .expect("chacha20::rounds counted");
    assert!(chacha.results.is_empty());
    assert!(chacha.retired > 1000, "unexpected count {}", chacha.retired);

    // 4. (u32, &[u8; 8]) -> u32
    let crc = measure(
        "crc-block",
        "recant_workloads::crc32::update_block",
        &[0x1234_5678],
        &[Param::Scalar, Param::Ref],
        1,
    )
    .expect("crc32::update_block counted");
    assert_eq!(
        crc.results,
        [recant_workloads::crc32::update_block(0x1234_5678, &[0; 8])]
    );

    // 5. Inherent method &mut PidQ15 (Default, verified strictly on the
    //    `!noundef` fields derived from the co-emitted BuiltRlib — never
    //    reading Option<i16>::None payload or padding)
    let pid_sym = built
        .ir()
        .lines()
        .filter_map(|l| l.strip_prefix("define "))
        .filter_map(|l| l.split('@').nth(1))
        .filter_map(|l| l.split('(').next())
        .find(|s| s.contains("3pid") && s.contains("6PidQ15") && s.ends_with("4step"))
        .expect("PidQ15::step symbol in IR");
    let pid_params = built
        .params_for(pid_sym)
        .expect("BuiltRlib::params_for for PidQ15::step");
    assert!(
        matches!(pid_params.first(), Some(Param::MutRefChecked(cf)) if !cf.fields().is_empty()),
        "expected MutRefChecked for PidQ15::step, got {pid_params:?}"
    );
    // Unbound `params_from_ir` must be refused against an external rlib.
    let unbound_pid = params_from_ir(built.ir(), pid_sym).expect("unbound params_from_ir");
    let e_unbound = measure(
        "pid-unbound",
        "recant_workloads::pid::PidQ15::step",
        &[0, 0],
        &unbound_pid,
        1,
    )
    .expect_err("unbound CheckedFields must be refused with extern_rlib");
    assert!(
        e_unbound.contains("not bound to an external rlib"),
        "{e_unbound}"
    );
    // A different / tampered rlib must be refused by SHA-256 digest mismatch.
    let tampered = scratch.0.join("tampered.rlib");
    let mut rlib_bytes = std::fs::read(built.rlib_path()).expect("read rlib");
    rlib_bytes.push(0);
    std::fs::write(&tampered, &rlib_bytes).expect("write tampered rlib");
    let e_tampered = count(
        &tools,
        &Call {
            root: Path::new(""),
            path: "recant_workloads::pid::PidQ15::step",
            args: &[0, 0],
            results: 1,
            params: Some(&pid_params),
            extern_rlib: Some(&tampered),
        },
        &scratch.0.join("pid-tampered"),
    )
    .expect_err("rlib digest mismatch must be refused");
    assert!(
        e_tampered.contains("do not match the linked rlib"),
        "{e_tampered}"
    );

    let pid = measure(
        "pid-step",
        "recant_workloads::pid::PidQ15::step",
        &[0, 0],
        &pid_params,
        1,
    )
    .expect("pid::PidQ15::step counted");
    let mut ctrl = recant_workloads::pid::PidQ15::default();
    assert_eq!(pid.results, [(ctrl.step(0, 0) as u16) as u32]);
    assert!(pid.retired > 20, "unexpected count {}", pid.retired);
}
