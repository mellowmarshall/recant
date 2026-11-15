//! The real program of the two-word 64-bit division (#498) and its near
//! misses: the workloads crate's `q16` module compiled alone as the crate
//! `workloads` (its IR is the workloads crate's for `q16::wrap_angle`),
//! and that IR with one line changed. recant-lift's `tests/two64_div.rs`
//! and recant-smt's `tests/certs/two64_div.rs` read them.

use std::path::Path;

/// The real program's path in the crate `workloads`.
pub const PATH: &str = "workloads::q16::wrap_angle";

/// The root of the crate `workloads`: the workloads crate's own `q16.rs`
/// by `#[path]`, `manifest` a crate directory beside `recant-workloads`.
pub fn root(manifest: &str) -> String {
    let q16 = Path::new(manifest)
        .join("../recant-workloads/src/q16.rs")
        .canonicalize()
        .expect("q16.rs");
    format!("#![no_std]\nextern crate alloc;\n#[path = {q16:?}]\npub mod q16;\n")
}

/// The IR of the crate of [`root`], compiled once by `compile` (a test
/// crate's compile for one named target: `ir::compile_crate_host`, or
/// RV32IM's), in the temporary directory `tmp`.
pub fn compiled(manifest: &str, tmp: &str, compile: fn(&str, &str, u8) -> String) -> String {
    // a directory of its own per call: the host's and RV32IM's (#536)
    // compiles may run at once in one test binary
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = Path::new(tmp).join(format!("workloads-q16-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmpdir");
    let src = dir.join("lib.rs");
    std::fs::write(&src, root(manifest)).expect("the crate root");
    let text = compile(src.to_str().expect("utf8"), "workloads", 0);
    std::fs::remove_dir_all(&dir).ok();
    text
}

/// A near miss: what it is, its IR, the lifter's two-word refusal and the
/// checker's (each a part of the refusal's text).
pub struct NearMiss {
    /// What changed.
    pub what: &'static str,
    /// The IR.
    pub ir: String,
    /// In the lifter's refusal (`recant_lift::two64::read`).
    pub lifter: &'static str,
    /// In the checker's refusal (`recant_smt::llvm_two64::read`).
    pub checker: &'static str,
}

/// The number of [`near_misses`].
pub const NEAR_MISSES: usize = 7;

/// `text` with the one line of `wrap_angle` that holds `old` changed to
/// `new`.
fn edited(text: &str, old: &str, new: &str) -> String {
    let (mut inside, mut hits, mut out) = (false, 0, String::new());
    for line in text.lines() {
        if line.starts_with("define ") {
            inside = line.contains("wrap_angle");
        }
        let hit = inside && line.contains(old);
        hits += usize::from(hit);
        out.push_str(&if hit {
            line.replace(old, new)
        } else {
            line.to_string()
        });
        out.push('\n');
    }
    assert_eq!(hits, 1, "`{old}` in wrap_angle");
    out
}

/// Every near miss of `wrap_angle` in `ir` (the crate `workloads`).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sdiv = "%q.i = sdiv i64 %_8, 411774";
    let srem = "%_9.i = srem i64 %_8, 411774";
    let ashr = "%_9.i.lobit = ashr i64 %_9.i, 63";
    let one = |what, old, new, lifter, checker| NearMiss {
        what,
        ir: edited(ir, old, new),
        lifter,
        checker,
    };
    let q = "64-bit `sdiv` `%q.i` outside the two-word form";
    let qc = "64-bit instruction `%q.i` outside the two-word form";
    let r = "64-bit `srem` `%_9.i` outside the two-word form";
    let rc = "64-bit instruction `%_9.i` outside the two-word form";
    vec![
        one(
            "sdiv by -411774",
            sdiv,
            "%q.i = sdiv i64 %_8, -411774",
            q,
            qc,
        ),
        one(
            "sdiv by 2^31 + 1",
            sdiv,
            "%q.i = sdiv i64 %_8, 2147483649",
            q,
            qc,
        ),
        one("sdiv by a value", sdiv, "%q.i = sdiv i64 %_8, %_8", q, qc),
        one("srem by 2^2", srem, "%_9.i = srem i64 %_8, 4", r, rc),
        // `poison` is no value token of `srem` (#509): the gate refuses it
        one(
            "srem of poison",
            srem,
            "%_9.i = srem i64 poison, 411774",
            "a line of no allowed shape: `%_9.i = srem i64 poison, 411774`",
            "a line of no allowed shape: `%_9.i = srem i64 poison, 411774`",
        ),
        one(
            "srem as urem",
            srem,
            "%_9.i = urem i64 %_8, 411774",
            "type `i64`",
            rc,
        ),
        one(
            "ashr by 62",
            ashr,
            "%_9.i.lobit = ashr i64 %_9.i, 62",
            "64-bit `ashr` `%_9.i.lobit` outside the two-word form",
            "64-bit instruction `%_9.i.lobit` outside the two-word form",
        ),
    ]
}
