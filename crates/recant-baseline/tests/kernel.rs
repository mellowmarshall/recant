//! The measured CMOS count (`src/kernel.rs` states its source and
//! limits) on real kernels of crates/recant-lift-kernels: the whole
//! ChaCha quarter round against a count checked by hand, and the near miss
//! of a function whose code calls another, refused before any run.

use recant_baseline::kernel::{Call, count};
use recant_baseline::tools::Tools;
use std::path::{Path, PathBuf};

/// The kernels crate's root.
fn kernels() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../recant-lift-kernels/src/lib.rs")
}

/// A fresh directory for one test's build and run.
fn dir(tag: &str) -> PathBuf {
    let d =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kernel-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&d).expect("a directory");
    d
}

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
    let root = kernels();
    let call = Call {
        root: &root,
        path: "kernels::qr",
        args: &[0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567],
        results: 4,
    };
    let c = count(&Tools::from_env(), &call, &dir("qr")).expect("counted");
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
fn a_function_that_calls_has_no_count() {
    let root = kernels();
    let call = Call {
        root: &root,
        path: "kernels::refused_call",
        args: &[0xffff_ffff],
        results: 1,
    };
    let e = count(&Tools::from_env(), &call, &dir("call")).expect_err("refused");
    assert!(e.contains("refused_call") && e.contains("calls `"), "{e}");
    assert!(e.contains("crc32_step_set"), "{e}");
}
