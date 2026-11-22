//! `recant_workloads::crc32::checksum` on RV32IM at the scorecard's slice
//! capacity (#704): cap 43, the longest Baseline A `crc32` input
//! (`b"The quick brown fox jumps over the lazy dog"`; the other is the 9-byte
//! `b"123456789"`). Tier 1 runs the lifted program forward and backward on
//! R-MIR and on PISA-T against the native function, and refuses the near
//! misses (a loop bound read past the capacity, an off-by-one stated
//! capacity); Tier 3 proves `lift-mem` and every `lift-struct` lemma (the
//! counted-bound `lift-bound` and the slice load bound) at cap 43 and
//! `lift-sim` at cap 9 (its query passes `MAX_QUERY_BYTES` at 43) with Z3,
//! refutes the loop bound past the capacity, and refuses (cap 43,
//! `lift-struct`) and refutes (cap 9, `lift-sim`) a wrong final xor.

#[allow(dead_code)]
#[path = "../../../recant-workloads/src/crc32.rs"]
mod native;

use crate::support::{prove, z3};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Lifted, Slice, lift_with};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use std::path::Path;
use std::process::Command;

/// The scorecard's stated capacity: the longest Baseline A `crc32` input.
const CAP: u32 = 43;
/// Baseline A's `crc32` inputs (`recant-baseline` firmware `suite::checksum::CRC32`).
const BASELINE_A: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];
/// The capacity `lift-sim` is proved at: Baseline A's shorter `crc32` input.
const SIM_CAP: u32 = 9;
const PATH: &str = "recant_workloads::crc32::checksum";

/// `crates/recant-workloads/src/crc32.rs` compiled alone as the `no_std`
/// crate `recant_workloads` for RV32IM with the product flags.
fn rv32_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let manifest = env!("CARGO_MANIFEST_DIR");
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("crc32-rv32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let src = Path::new(manifest)
            .join("../recant-workloads/src/crc32.rs")
            .canonicalize()
            .expect("crc32.rs");
        let lib = dir.join("lib.rs");
        std::fs::write(
            &lib,
            format!("#![no_std]\n#[path = {src:?}]\npub mod crc32;\n"),
        )
        .expect("write lib.rs");
        let out = dir.join("crc32.ll");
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
        assert!(status.success(), "rustc --emit=llvm-ir failed for crc32");
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}

fn sym(ir: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|s| crate::support::demangled(s) == PATH)
        .unwrap_or_else(|| panic!("no symbol for {PATH}"))
}

fn both(ir: &str, cap: u32) -> (Func, Lifted) {
    let s = sym(ir);
    let f = llvm_ir::read_with(ir, &s, &[("data.0", cap)]).unwrap_or_else(|e| panic!("{e}"));
    let l = lift_with(ir, &s, &[("data.0", cap)]).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// Replace the one line of `checksum`'s body containing `needle` by `with(line)`.
fn edit(ir: &str, needle: &str, with: impl FnOnce(&str) -> String) -> String {
    let start = ir
        .find(&format!("@{}(", sym(ir)))
        .and_then(|i| ir[..i].rfind("\ndefine "))
        .expect("checksum's define");
    let end = start + ir[start..].find("\n}\n").expect("checksum's end");
    let body = &ir[start..end];
    let hits: Vec<&str> = body.lines().filter(|l| l.contains(needle)).collect();
    assert_eq!(hits.len(), 1, "one line with {needle:?} in checksum");
    let edited = body.replacen(hits[0], &with(hits[0]), 1);
    format!("{}{edited}{}", &ir[..start], &ir[end..])
}

/// The outcome's kind, without a counterexample's (large) values.
fn kind(o: &Outcome) -> &'static str {
    match o {
        Outcome::Proved => "Proved",
        Outcome::Refuted(_) => "Refuted",
        Outcome::Vacuous => "Vacuous",
        Outcome::Unknown(_) => "Unknown",
    }
}

/// `checksum` with its loop exit compared against 44 (one past [`CAP`])
/// instead of the slice length `%data.1`.
fn past_capacity_ir(ir: &str) -> String {
    edit(ir, "icmp eq i32 %_24.i, %data.1", |line| {
        line.replace("%data.1", "44")
    })
}

/// Run each input (unused tail words `0xa5`) forward and backward on R-MIR
/// and PISA-T, each against the native checksum.
fn check_runs(l: &Lifted, inputs: &[&[u8]]) {
    let w = l.memory.as_ref().expect("wrapped data memory");
    assert_eq!(w.msize(), CAP);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for input in inputs {
        let mut mem = vec![0xa5u32; CAP as usize];
        for (m, &byte) in mem.iter_mut().zip(*input) {
            *m = u32::from(byte);
        }
        let mut start = w.store(l, &[input.len() as u32]);
        start.extend_from_slice(&mem);
        let mut end = start.clone();
        if l.contract == Contract::Copy {
            for (word, x) in w.memory.words.iter().zip(&w.inputs) {
                end[*x] = mem[w.memory.address(word) as usize];
            }
        }
        end[l.outputs[0]] = native::checksum(input);
        let n = input.len();
        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "{n} bytes"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "{n} bytes"
        );
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 2_000_000) {
                EmuOutcome::Done(m) => assert_eq!(&m, to, "{n} bytes {dir:?}"),
                o => panic!("{n} bytes {dir:?}: {o:?}"),
            }
        }
    }
}

#[test]
fn crc32_checksum_rv32im_at_cap_43_runs_like_native_and_refuses_near_misses() {
    let _budget = recant_meter::budget!();
    let ir = rv32_ir();
    let (f, l) = both(ir, CAP);
    assert_eq!(f.memory.as_ref().expect("mem").msize, CAP);
    assert_eq!(
        l.slices,
        vec![Slice {
            ptr: "data.0".into(),
            len: "data.1".into(),
            capacity: CAP,
        }]
    );
    assert_eq!(native::checksum(BASELINE_A[0]), 0xcbf4_3926);
    assert_eq!(native::checksum(BASELINE_A[1]), 0x414f_a339);
    check_runs(
        &l,
        &[BASELINE_A[0], BASELINE_A[1], b"", &BASELINE_A[1][..42]],
    );

    // Near miss (the loop bound past the capacity is refuted under Z3
    // below): an off-by-one stated capacity (42 or 44) on the lifted
    // program read at 43 is refused by `lift-mem`, `lift-sim` and `lift-struct`.
    for cap in [CAP - 1, CAP + 1] {
        let mut bad = l.clone();
        bad.slices[0].capacity = cap;
        let want = format!(
            "the slice preconditions are [(\"data.0\", \"data.1\", {CAP})], the lifter states [(\"data.0\", \"data.1\", {cap})]"
        );
        let e_mem = lift_mem::wrapper(&f, &bad, "bad").expect_err("lift-mem refuses");
        let e_sim = sim_lift::lift(&f, &bad, "bad").expect_err("lift-sim refuses");
        let e_st = lift_struct::check(&f, &bad).expect_err("lift-struct refuses");
        for e in [e_mem.to_string(), e_sim.to_string(), e_st] {
            assert!(e.contains(&want), "cap {cap}: {e}");
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn crc32_checksum_rv32im_at_cap_43_is_certified_and_a_wrong_final_xor_refuted() {
    let z3 = z3();
    let ir = rv32_ir();
    let (f, l) = both(ir, CAP);
    let tag = format!("{PATH}@{CAP} rv32im");
    let mut certs = vec![(
        format!("lift-mem at cap {CAP}"),
        lift_mem::wrapper(&f, &l, &tag).expect("lift-mem"),
    )];
    // `lift-sim` states every loop-top store of the unrolled run, so its
    // query grows with the square of the capacity: at cap 43 it is ~139 MB,
    // past `MAX_QUERY_BYTES` (128 MiB). It is proved at cap 9, the length of
    // Baseline A's other `crc32` input (`b"123456789"`).
    let (f9, l9) = both(ir, SIM_CAP);
    certs.push((
        format!("lift-sim at cap {SIM_CAP}"),
        sim_lift::lift(&f9, &l9, &format!("{PATH}@{SIM_CAP} rv32im")).expect("lift-sim"),
    ));
    for lem in lift_struct::check(&f, &l).expect("lift-struct").lemmas {
        certs.push((format!("{} at cap {CAP}", lem.name), lem));
    }
    let named = |p: &str| certs.iter().filter(|(n, _)| n.starts_with(p)).count();
    assert_eq!(named("lift-rule slice load bound"), 1);
    assert!(named("lift-bound ") >= 1, "counted loop bound lemma");
    let verdicts = recant_smt::cert_par::each(&certs, |(label, c)| {
        let v = prove(&z3, c).expect("z3");
        println!(
            "crc32 rv32im: {label}: {:?} rlimit {} in {:.2}s",
            v.outcome, v.rlimit, v.secs
        );
        (label.clone(), v.outcome)
    });
    for (label, outcome) in verdicts {
        assert_eq!(outcome, Outcome::Proved, "{label}");
    }

    // Near miss: the loop exit one past the capacity reads byte 43 of a
    // 43-byte slice, and Z3 refutes the slice load bound lemma.
    let past = past_capacity_ir(ir);
    let s = sym(ir);
    let pf = llvm_ir::read_with(&past, &s, &[("data.0", CAP)]).expect("checker reads");
    let pl = lift_with(&past, &s, &[("data.0", CAP)]).expect("lifter lifts");
    let bound = lift_struct::check(&pf, &pl)
        .expect("lift-struct")
        .lemmas
        .into_iter()
        .find(|c| c.name == "lift-rule slice load bound")
        .expect("slice load bound lemma");
    let v = prove(&z3, &bound).expect("z3");
    println!(
        "crc32 rv32im cap {CAP}: loop exit at 44: {:?} rlimit {} in {:.2}s",
        v.outcome, v.rlimit, v.secs
    );
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);

    // Near miss: the checker reads a final xor of -2 (not `!crc`). At cap 43
    // `lift-struct` refuses it by name: the lifted program's in-place xor no
    // longer matches the IR, so its result ancilla is not fresh. `lift-mem`
    // relates only the wrapper to the lifted program and still proves; at
    // cap 9 `lift-sim` against the real IR's lifted program is refuted by Z3.
    let wrong = edit(ir, "xor i32 %_0.sroa.0.0.i.7.i.i.i, -1", |line| {
        line.replace(", -1", ", -2")
    });
    let w43 = llvm_ir::read_with(&wrong, &sym(&wrong), &[("data.0", CAP)]).expect("reads");
    let e = lift_struct::check(&w43, &l).expect_err("lift-struct refuses at cap 43");
    assert!(e.contains("is not a fresh ancilla"), "{e}");
    let wf = llvm_ir::read_with(&wrong, &sym(&wrong), &[("data.0", SIM_CAP)]).expect("reads");
    let c = sim_lift::lift(&wf, &l9, &format!("{PATH}@{SIM_CAP} wrong xor")).expect("lift-sim");
    let v = prove(&z3, &c).expect("z3");
    println!(
        "crc32 rv32im cap {SIM_CAP}: wrong final xor: {} rlimit {} in {:.2}s",
        kind(&v.outcome),
        v.rlimit,
        v.secs
    );
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}
