//! `recant_workloads::chacha20::block` on RV32IM, whole (#766). rustc keeps
//! two same-module calls (`block` → `block_words` → `rounds`); both readers
//! inline them (`recant_lift::inline`, `recant_smt::llvm_inline`, no code
//! shared) innermost first, then read `block_words`' local state `%s` and
//! `block`'s `%_10` block by block (`local`, `llvm_alloca`). Tier 1: the two
//! inliners write the same text for `block` and `block_words`; the lifted
//! program runs like the native function on RFC 8439 §2.4.2's key and
//! nonce at counters 1 and 2 forward and backward on R-MIR and PISA-T, and
//! its keystream XOR the "sunscreen" plaintext is the RFC's ciphertext.
//! Tier 3 (Z3) proves `lift-struct`, `lift-mem` and `lift-sim`.

#[allow(dead_code)]
#[path = "../../../recant-workloads/src/chacha20.rs"]
pub(crate) mod native;

use crate::support::{prove, z3};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use std::path::Path;
use std::process::Command;

pub(crate) const PATH: &str = "recant_workloads::chacha20::block";
const WORDS: &str = "recant_workloads::chacha20::block_words";

/// RFC 8439 §2.4.2: the key `00..1f` and the nonce.
const KEY: [u8; 32] = {
    let mut k = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        k[i] = i as u8;
        i += 1;
    }
    k
};
const NONCE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0];
const SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
/// RFC 8439 §2.4.2's ciphertext of [`SUNSCREEN`] from block 1.
const CIPHERTEXT: &str = concat!(
    "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b",
    "f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8",
    "07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736",
    "5af90bbf74a35be6b40b8eedf2785e42874d"
);

/// `crates/recant-workloads/src/chacha20.rs` compiled alone as the
/// `no_std` crate `recant_workloads` for RV32IM with the product flags.
pub(crate) fn rv32_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::ir::cached_build(
            "chacha20-rv32-d0",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes()],
            || {
                let manifest = env!("CARGO_MANIFEST_DIR");
                let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                    .join(format!("chacha20-rv32-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
                let src = Path::new(manifest)
                    .join("../recant-workloads/src/chacha20.rs")
                    .canonicalize()
                    .expect("chacha20.rs");
                let lib = dir.join("lib.rs");
                let root = format!(
                    "#![no_std]\nextern crate alloc;\n#[path = {src:?}]\npub mod chacha20;\n"
                );
                std::fs::write(&lib, root).expect("write lib.rs");
                let out = dir.join("chacha20.ll");
                let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
                let status = Command::new(rustc)
                    .current_dir(Path::new(manifest).join("../.."))
                    .args(["--crate-type=lib", "--crate-name", "recant_workloads"])
                    .args([
                        "--emit=llvm-ir",
                        "--target",
                        recant_lift::llvm::RUSTC_TARGET,
                    ])
                    .args(recant_lift::llvm::RUSTC_FLAGS)
                    .args(["-C", "debuginfo=0", "-o"])
                    .arg(&out)
                    .arg(&lib)
                    .status()
                    .expect("rustc runs");
                assert!(status.success(), "rustc --emit=llvm-ir failed for chacha20");
                let text = std::fs::read_to_string(&out).expect("read IR");
                let _ = std::fs::remove_dir_all(&dir);
                text
            },
        )
    })
}

/// The symbol of `path` in `ir`.
pub(crate) fn sym(ir: &str, path: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|s| crate::support::demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

/// Both readers' reading of `ir`'s `block`.
pub(crate) fn both(ir: &str) -> (Func, Lifted) {
    let s = sym(ir, PATH);
    let f = llvm_ir::read(ir, &s).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// The lifted `block` at `counter` on R-MIR and PISA-T, forward and
/// backward: the 64 keystream bytes (its 16 result words), after checking
/// the data memory is as it was and both engines agree.
pub(crate) fn run_block(l: &Lifted, counter: u32) -> [u8; 64] {
    let w = l.memory.as_ref().expect("wrapped data memory");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32)> = arrays.iter().map(|a| (a.param.as_str(), a.bytes)).collect();
    assert_eq!(named, [("key", 32), ("nonce", 12)]);
    let mut mem = vec![0u32; w.msize() as usize];
    for (a, bytes) in [(0, &KEY[..]), (1, &NONCE[..])] {
        for (k, word) in bytes.chunks(4).enumerate() {
            mem[arrays[a].base as usize + k] = u32::from_le_bytes(word.try_into().expect("4"));
        }
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[counter]);
    start.extend_from_slice(&mem);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs forward");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    assert_eq!(end[vars..], start[vars..], "the inputs stay");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 20_000_000) {
            EmuOutcome::Done(m) => assert_eq!(&m, to, "PISA-T {dir:?}"),
            o => panic!("PISA-T {dir:?}: {o:?}"),
        }
    }
    assert_eq!(l.outputs.len(), 16, "16 result words");
    let mut ks = [0u8; 64];
    for (k, &o) in l.outputs.iter().enumerate() {
        let v = w.var(l, o).expect("a result word");
        ks[4 * k..4 * k + 4].copy_from_slice(&end[v].to_le_bytes());
    }
    ks
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn chacha20_block_rv32im_inlines_alike_and_runs_like_rfc_8439() {
    let ir = rv32_ir();
    // the two inliners: the same text, no call left
    for path in [PATH, WORDS] {
        let s = sym(ir, path);
        let lifter = recant_lift::inlined(ir, &s).map_err(|(n, e)| format!("line {n}: {e}"));
        let checker = recant_smt::llvm_inline::inlined(ir, &s);
        assert_eq!(lifter, checker, "{path}");
        let text = checker.expect("inlines");
        assert!(!text.iter().any(|l| l.contains("call void @_R")), "{path}");
        assert_eq!(
            text.iter().filter(|l| l.contains(" alloca ")).count(),
            1 + usize::from(path == PATH)
        );
    }
    let (f, l) = both(ir);
    assert_eq!(f.blocks.len(), 3, "start, the rounds' loop, its exit");
    // RFC 8439 §2.4.2: counters 1 and 2, against native Rust's `block`
    let mut ks = Vec::new();
    for counter in [1, 2] {
        let got = run_block(&l, counter);
        assert_eq!(
            got,
            native::block(&KEY, counter, &NONCE),
            "counter {counter}"
        );
        ks.extend_from_slice(&got);
    }
    let ct: Vec<u8> = SUNSCREEN.iter().zip(&ks).map(|(p, k)| p ^ k).collect();
    assert_eq!(hex(&ct), CIPHERTEXT);
}

/// The kind of a verdict, without a counterexample's values.
fn kind(o: &Outcome) -> &'static str {
    match o {
        Outcome::Proved => "Proved",
        Outcome::Refuted(_) => "Refuted",
        Outcome::Vacuous => "Vacuous",
        Outcome::Unknown(_) => "Unknown",
    }
}

/// `lift-struct`, `lift-mem` and `lift-sim` prove with Z3.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn chacha20_block_rv32im_is_certified() {
    let z3 = z3();
    let (f, l) = both(rv32_ir());
    let certs = vec![
        (
            "lift-struct",
            lift_struct::certificate(&f, &l, PATH).expect("lift-struct"),
        ),
        (
            "lift-mem",
            lift_mem::wrapper(&f, &l, PATH).expect("lift-mem"),
        ),
        ("lift-sim", sim_lift::lift(&f, &l, PATH).expect("lift-sim")),
    ];
    let verdicts = recant_smt::cert_par::each(&certs, |(label, c)| {
        let v = prove(&z3, c).expect("z3");
        let k = kind(&v.outcome);
        println!(
            "chacha20 block rv32im: {label}: {k} rlimit {} in {:.2}s",
            v.rlimit, v.secs
        );
        (*label, v.outcome)
    });
    for (label, outcome) in verdicts {
        assert_eq!(outcome, Outcome::Proved, "{label}");
    }
}
