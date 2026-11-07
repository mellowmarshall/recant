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
