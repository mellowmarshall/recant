//! `recant_workloads::sha256::compress` on RV32IM, whole (#722). rustc
//! keeps its two loops over the local message schedule `%w` (48 and 64
//! trips); both readers fold them (`trip_fold`, `llvm_trip_fold`, no code
//! shared) into one block, forward `%w`'s words in SSA (`local_word`,
//! `llvm_alloca_word`), read `llvm.bswap.i32`, and read the second loads of
//! `%h` as the first. Tier 1: the two folds give the same text; the lifted
//! program runs like the native function on FIPS 180-4's vectors (`"abc"`,
//! one block; the 56-byte message, two blocks chained) forward and backward
//! on R-MIR and PISA-T, with no word erased; and each near miss of a new
//! form is refused by name by both readers. Tier 3 (Z3) proves the
//! certificates and refutes the mutants.

#[allow(dead_code)]
#[path = "../../../recant-workloads/src/sha256.rs"]
pub(crate) mod native;

use crate::support::{prove, z3};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_trip_fold;
use recant_smt::{lift_mem, lift_struct, sim_lift};
use std::path::Path;
use std::process::Command;

const PATH: &str = "recant_workloads::sha256::compress";

/// FIPS 180-4's initial hash value `H(0)`.
const H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// FIPS 180-4's two-block message (448 bits).
const TWO: &[u8] = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";

/// `crates/recant-workloads/src/sha256.rs` compiled alone as the `no_std`
/// crate `recant_workloads` for RV32IM with the product flags.
pub(crate) fn rv32_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::ir::cached_build(
            "sha256-rv32-d0",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes()],
            || {
                let manifest = env!("CARGO_MANIFEST_DIR");
                let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                    .join(format!("sha256-rv32-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
                let src = Path::new(manifest)
                    .join("../recant-workloads/src/sha256.rs")
                    .canonicalize()
                    .expect("sha256.rs");
                let lib = dir.join("lib.rs");
                let root = format!(
                    "#![no_std]\nextern crate alloc;\n#[path = {src:?}]\npub mod sha256;\n"
                );
                std::fs::write(&lib, root).expect("write lib.rs");
                let out = dir.join("sha256.ll");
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
                assert!(status.success(), "rustc --emit=llvm-ir failed for sha256");
                let text = std::fs::read_to_string(&out).expect("read IR");
                let _ = std::fs::remove_dir_all(&dir);
                text
            },
        )
    })
}

pub(crate) fn sym(ir: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|s| crate::support::demangled(s) == PATH)
        .unwrap_or_else(|| panic!("no symbol for {PATH}"))
}

/// Both readers' reading of `ir`'s `compress`.
pub(crate) fn both(ir: &str) -> (Func, Lifted) {
    let s = sym(ir);
    let f = llvm_ir::read(ir, &s).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// `compress`'s `define` line and its numbered lines after it, to its `}`.
fn body(ir: &str) -> (String, Vec<(usize, String)>) {
    let s = sym(ir);
    let lines: Vec<&str> = ir.lines().collect();
    let d = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(&format!("@{s}(")))
        .expect("compress");
    let end = d + 1 + lines[d + 1..].iter().position(|l| *l == "}").expect("}");
    let rest = (d + 2..).zip(lines[d + 1..=end].iter().map(|l| l.to_string()));
    (lines[d].to_string(), rest.collect())
}

/// `compress` with each line holding `needle` (at least one) as `with` it.
pub(crate) fn edit_all(ir: &str, needle: &str, with: impl Fn(&str) -> String) -> String {
    let s = sym(ir);
    let def = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(&format!("@{s}(")))
        .expect("compress's define");
    let start = ir.find(def).expect("its line") - 1;
    let end = start + ir[start..].find("\n}\n").expect("compress's end");
    let body = &ir[start..end];
    assert!(body.contains(needle), "{needle:?} in compress");
    let edited: Vec<String> = body
        .lines()
        .map(|l| {
            if l.contains(needle) {
                with(l)
            } else {
                l.to_string()
            }
        })
        .collect();
    format!("{}{}{}", &ir[..start], edited.join("\n"), &ir[end..])
}

/// SHA-256's padding (FIPS 180-4 §5.1.1): the message, a 1 bit, zeros, and
/// its length in bits, as 64-byte blocks.
fn padded(msg: &[u8]) -> Vec<[u8; 64]> {
    let mut m = msg.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&(8 * msg.len() as u64).to_be_bytes());
    m.chunks(64)
        .map(|c| c.try_into().expect("64 bytes"))
        .collect()
}

/// The hash state's words as the digest's bytes, in hex.
fn hex(h: &[u32; 8]) -> String {
    h.iter().map(|w| format!("{w:08x}")).collect()
}

/// Run the lifted `compress` on state `h` and block `block` forward and
/// backward on R-MIR and PISA-T: the state it ends with, after checking
/// the rest of the data memory is as it was and both engines agree.
fn run_block(l: &Lifted, h: &[u32; 8], block: &[u8; 64]) -> [u32; 8] {
    let w = l.memory.as_ref().expect("wrapped data memory");
    let arrays = &w.memory.arrays;
    assert_eq!(
        arrays
            .iter()
            .map(|a| (a.param.as_str(), a.bytes))
            .collect::<Vec<_>>()[..2],
        [("h", 32), ("block", 64)]
    );
    let mut mem = vec![0u32; w.msize() as usize];
    mem[..8].copy_from_slice(h);
    for (k, word) in block.chunks(4).enumerate() {
        let b = arrays[1].base as usize;
        mem[b + k] = u32::from_le_bytes(word.try_into().expect("4 bytes"));
    }
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs forward");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    assert_eq!(end[vars + 8..], start[vars + 8..], "only `h` changes");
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
    end[vars..vars + 8].try_into().expect("8 words")
}

/// The lifted program on each padded block of `msg` from `H(0)`: the
/// digest, checked against native Rust's `compress` block by block.
pub(crate) fn digest(l: &Lifted, msg: &[u8]) -> String {
    let (mut h, mut want) = (H0, H0);
    for block in padded(msg) {
        native::compress(&mut want, &block);
        h = run_block(l, &h, &block);
        assert_eq!(h, want, "{msg:?}");
    }
    hex(&h)
}

#[test]
fn sha256_compress_rv32im_folds_alike_and_runs_like_native() {
    let ir = rv32_ir();
    // the two folds: one block, the same text
    let (head, lines) = body(ir);
    let lifter =
        recant_lift::trip_fold::fold(&head, &lines).map_err(|(n, why)| format!("line {n}: {why}"));
    let checker = llvm_trip_fold::fold(&head, &lines, false);
    assert_eq!(lifter, checker);
    let folded = checker.expect("folds").expect("two loops");
    assert_eq!(folded.iter().filter(|(_, l)| l.ends_with(':')).count(), 1);
    assert!(!folded.iter().any(|(_, l)| l.contains(" = phi ")));
    let stores = |p: &str| folded.iter().filter(|(_, l)| l.contains(p)).count();
    assert_eq!(stores("store i32"), 16 + 48 + 8);
    assert_eq!(stores("@llvm.bswap.i32"), 16);
    // both readers read it; the lifted program erases no word
    let (f, l) = both(ir);
    assert_eq!(f.blocks.len(), 1);
    let w = l.memory.as_ref().expect("wrapped data memory");
    for m in [&l.module, &w.module] {
        assert!(!format!("{m:?}").contains("Burn"), "no word erased");
    }
    // FIPS 180-4, Appendix B.1 and B.2, and the checker's own SHA-256
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let two = "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
    assert_eq!(digest(&l, b"abc"), abc);
    assert_eq!(digest(&l, TWO), two);
    assert_eq!(recant_smt::sha256::hex(b"abc"), abc);
    assert_eq!(recant_smt::sha256::hex(TWO), two);
    for msg in [&b""[..], &[0xffu8; 64][..], &[0x5au8; 119][..]] {
        assert_eq!(digest(&l, msg), recant_smt::sha256::hex(msg), "{msg:?}");
    }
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

/// `lift-struct` (its 20 lemmas, `lift-rule bswap` one of them),
/// `lift-mem`, the whole-run `lift` (one query, within the attempt limit:
/// rlimit 5,057,764 cold) and `lift-sim` prove with Z3.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn sha256_compress_rv32im_is_certified() {
    let z3 = z3();
    let (f, l) = both(rv32_ir());
    let st = lift_struct::certificate(&f, &l, PATH).expect("lift-struct");
    let names: Vec<&str> = st.lemmas.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names.len(), 20, "{names:?}");
    assert_eq!(names.iter().filter(|n| **n == "lift-rule bswap").count(), 1);
    let checked = l.checked().expect("checked");
    let certs = vec![
        ("lift-struct", st),
        (
            "lift-mem",
            lift_mem::wrapper(&f, &l, PATH).expect("lift-mem"),
        ),
        (
            "lift",
            cert_lift::lift(&f, &checked, &Io::of(&l), PATH).expect("lift"),
        ),
        ("lift-sim", sim_lift::lift(&f, &l, PATH).expect("lift-sim")),
    ];
    let verdicts = recant_smt::cert_par::each(&certs, |(label, c)| {
        let v = prove(&z3, c).expect("z3");
        let k = kind(&v.outcome);
        println!(
            "sha256 rv32im: {label}: {k} rlimit {} in {:.2}s",
            v.rlimit, v.secs
        );
        (*label, v.outcome)
    });
    for (label, outcome) in verdicts {
        assert_eq!(outcome, Outcome::Proved, "{label}");
    }
}
