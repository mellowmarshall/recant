//! `--lift F --opt` on lifted functions with data memory (#705,
//! src/profile_opt.rs, Data memory): the wrapped program optimized under
//! its own entry contract and proved by the `lift-mem-opt` certificate, on
//! the real beachhead memory kernels `sha256::round` (`&mut [u32; 8]`) and
//! `poly1305::carry` (`&mut [u64; 5]`). Tier 1: the optimized wrapped
//! program equals native Rust forward and the start backward, on the R-MIR
//! interpreter and on PISA-T, and the CLI without Z3 runs it fewer steps,
//! labelled not certified. Tier 3: Z3 proves both and refuses near misses.

#[cfg(feature = "opt-in")]
use crate::support::{Temp, no_tools, recant_tools};
#[cfg(feature = "opt-in")]
use recant_backend::exec::Outcome;
#[cfg(feature = "opt-in")]
use recant_cli::certify::NO_Z3;
#[cfg(feature = "opt-in")]
use recant_cli::exit::Exit;
use recant_cli::profile_opt::{Proof, verdict_mem, wrapped_contract};
#[cfg(feature = "opt-in")]
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
#[cfg(feature = "opt-in")]
use recant_mir::interp::run;
#[cfg(feature = "opt-in")]
use recant_mir::ir::Dir;
use recant_mir::ir::{Expr, Instr, Module};
use recant_opt::pipeline::optimize_under;
use recant_smt::solver::Z3;
#[cfg(feature = "opt-in")]
use recant_workloads::{poly1305, sha256};
use std::sync::Arc;

#[path = "../../../recant-lift/tests/support/beachhead_12_ir.rs"]
mod beachhead_12_ir;

/// `sha256::round`, as the CLI names it.
const ROUND: &str = "workloads::sha256::round";
/// `poly1305::carry`, as the CLI names it.
const CARRY: &str = "workloads::poly1305::carry";
/// The R-MIR fuel of every run.
#[cfg(feature = "opt-in")]
const FUEL: u32 = 64;

/// The workloads' RV32IM IR (no debug info), compiled once per binary.
fn workloads_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        beachhead_12_ir::compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            0,
        )
    })
}

/// The lift of `func` and its wrapped program optimized under its contract.
fn lifted(func: &str) -> (Lifted, Module) {
    let l = recant_lift::lift(workloads_ir(), func).unwrap_or_else(|e| panic!("{func}: {e}"));
    let w = l.memory.as_ref().expect("uses memory");
    let (m, _) = optimize_under(&w.module, &wrapped_contract(&l, w));
    (l, m)
}

/// `sha256::round`'s cases: the state and `kw`, and the `--store` text.
#[cfg(feature = "opt-in")]
fn round_cases() -> Vec<([u32; 8], u32)> {
    let iv = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let odd = [
        0xffff_ffff,
        0x8000_0000,
        0x7fff_ffff,
        0x0123_4567,
        0x89ab_cdef,
        0xfedc_ba98,
        0x7654_3210,
        0xdead_beef,
    ];
    vec![
        ([0; 8], 0),
        (iv, 0x428a_2f98u32.wrapping_add(0x6162_6380)),
        (odd, 0xc671_78f2),
    ]
}

/// `poly1305::carry`'s cases.
#[cfg(feature = "opt-in")]
const CARRY_CASES: [[u64; 5]; 3] = [
    [0, 0, 0, 0, 0],
    [1 << 26, 0, 0, 0, 1 << 26],
    [(1 << 48) - 1; 5],
];

/// Run the optimized wrapped program `m` of `l` from integer `args` and
/// data memory `mem` forward and back, on R-MIR and PISA-T: the data
/// memory it ends with, after checking both engines agree, the lifted
/// wrapped program ends the same, and the backward runs give the start.
#[cfg(feature = "opt-in")]
fn both_ways(l: &Lifted, m: &Module, args: &[u32], mem: &[u32], what: &str) -> Vec<u32> {
    let w = l.memory.as_ref().expect("uses memory");
    let mut start = w.store(l, args);
    start.resize(w.module.vars.len() + w.msize() as usize, 0);
    start[w.module.vars.len()..][..mem.len()].copy_from_slice(mem);
    let c = recant_mir::wf::check(m).expect("well formed");
    let got = run(&c, Dir::Forward, FUEL, 64, &start).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let lc = recant_mir::wf::check(&w.module).expect("well formed");
    let want = run(&lc, Dir::Forward, FUEL, 64, &start).expect("the lifted program runs");
    assert_eq!(got, want, "{what}: the lifted wrapped program's end");
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{what}: back"
    );
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &got, EmuDir::Forward),
        (&got, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(e) => assert_eq!(&e, to, "{what}: PISA-T {dir:?}"),
            o => panic!("{what}: PISA-T {dir:?}: {o:?}"),
        }
    }
    got[w.module.vars.len()..].to_vec()
}

/// The optimized wrapped programs of both kernels are not the lifted ones,
/// and compute native Rust's `sha256::round` and `poly1305::carry` forward
/// and give back the start backward, on R-MIR and PISA-T.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: lifted workloads rustc LLVM IR compilation"]
fn optimized_memory_wrappers_match_native_both_ways() {
    let (l, m) = lifted(ROUND);
    assert_ne!(
        Some(&m),
        l.memory.as_ref().map(|w| &w.module),
        "a rewrite kept"
    );
    for (k, (init, kw)) in round_cases().into_iter().enumerate() {
        let mut want = init;
        sha256::round(&mut want, kw);
        let mem = both_ways(&l, &m, &[kw], &init, &format!("round #{k}"));
        assert_eq!(mem[..8], want, "round #{k}");
    }
    let (l, m) = lifted(CARRY);
    assert_ne!(
        Some(&m),
        l.memory.as_ref().map(|w| &w.module),
        "a rewrite kept"
    );
    for (k, limbs) in CARRY_CASES.iter().enumerate() {
        let mut want = *limbs;
        poly1305::carry(&mut want);
        let words: Vec<u32> = limbs
            .iter()
            .flat_map(|v| [*v as u32, (v >> 32) as u32])
            .collect();
        let mem = both_ways(&l, &m, &[], &words, &format!("carry #{k}"));
        let got: Vec<u64> = (0..5)
            .map(|i| u64::from(mem[2 * i]) | u64::from(mem[2 * i + 1]) << 32)
            .collect();
        assert_eq!(got, want, "carry #{k}");
    }
}

/// The steps of `level` (`R-MIR` or `PISA-T`) in a text profile.
#[cfg(feature = "opt-in")]
fn steps(out: &str, level: &str) -> u64 {
    let line = out
        .lines()
        .find(|l| l.split_whitespace().next() == Some(level))
        .unwrap_or_else(|| panic!("no {level} row: {out}"));
    line.split_whitespace()
        .nth(1)
        .expect("steps")
        .parse()
        .expect("a count")
}

/// Without Z3, `profile --lift F --opt` on a memory kernel runs the
/// optimized wrapped program, labelled not certified (stderr, label and
/// JSON `unproved`), in fewer R-MIR and PISA-T steps; `analyze` takes it
/// too. The verdict without Z3 is unproved, and on the wrapped program
/// itself unchanged.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: lifted workloads rustc LLVM IR compilation"]
fn without_the_solver_memory_opt_is_unproved_and_shrinks() {
    let ir = Temp::with("workloads.ll", workloads_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let round = "0xc67178f2,1,2,3,4,5,6,7,8";
    // the lifted and optimized steps: (R-MIR, PISA-T) before and after
    for (func, store, before, after) in [
        (ROUND, round, (49, 117), (45, 113)),
        (CARRY, "1,2,3,4,5,6,7,8,9,10", (79, 348), (75, 344)),
    ] {
        let base = [
            "profile", file, "--lift", func, "--fuel", "64", "--store", store,
        ];
        let lifted = recant_tools(&base, &no_tools());
        assert_eq!(lifted.code, Exit::Ok, "{lifted:?}");
        let r = recant_tools(&[&base[..], &["--opt"]].concat(), &no_tools());
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(
            r.err.starts_with(NO_Z3) && r.err.contains("not certified"),
            "{r:?}"
        );
        assert!(r.out.contains("NOT certified (no Z3)"), "{r:?}");
        let was = (steps(&lifted.out, "R-MIR"), steps(&lifted.out, "PISA-T"));
        let now = (steps(&r.out, "R-MIR"), steps(&r.out, "PISA-T"));
        assert_eq!((was, now), (before, after), "{func}");
        let j = recant_tools(&[&base[..], &["--opt", "--json"]].concat(), &no_tools());
        assert!(j.out.contains("\"opt\":{\"proof\":\"unproved\""), "{j:?}");
    }
    let a = recant_tools(
        &[
            "analyze",
            file,
            "--lift",
            CARRY,
            "--cmos-ops",
            "100",
            "--opt",
            "--json",
        ],
        &no_tools(),
    );
    assert_eq!(a.code, Exit::Ok, "{a:?}");
    assert!(a.out.contains("\"opt\":{\"proof\":\"unproved\""), "{a:?}");
    let (l, m) = lifted(ROUND);
    let none = verdict_mem(Err("no Z3 here"), workloads_ir(), ROUND, &l, &m);
    assert_eq!(none, Proof::Unproved("no Z3 here".into()));
    let w = l.memory.as_ref().expect("uses memory");
    let same = verdict_mem(Err("no Z3 here"), workloads_ir(), ROUND, &l, &w.module);
    assert_eq!(same, Proof::Unchanged);
}

/// `m` with its first memory instruction's address moved to the next
/// data word (a wrong load or store).
fn mem_moved(m: &Module) -> Module {
    let mut x = m.clone();
    let hit = x
        .main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
        .find_map(|i| match i {
            Instr::Mem {
                addr: Expr::Lit(a), ..
            } => Some(a),
            _ => None,
        })
        .expect("a memory instruction");
    *hit ^= 1;
    x
}

/// `m` with the first constant of an update (a literal, or a shift's
/// amount) one off: a wrong word computed and stored.
fn constant_off(m: &Module) -> Module {
    fn bump(e: &mut Expr) -> bool {
        match e {
            Expr::Lit(k) => {
                *k = k.wrapping_add(1);
                true
            }
            Expr::Shift(_, _, k) => {
                *k = (*k + 1) % 32;
                true
            }
            Expr::Bin(_, a, b) => bump(a) || bump(b),
            Expr::Not(a) => bump(a),
            Expr::Wide(_, args) => args.iter_mut().any(bump),
            Expr::Val(_) => false,
        }
    }
    let mut x = m.clone();
    let hit = x
        .main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
        .any(|i| match i {
            Instr::Update { e, .. } => bump(e),
            _ => false,
        });
    assert!(hit, "a constant");
    x
}

/// With Z3, both optimized memory kernels are proved by the `lift-mem-opt`
/// certificate; the same candidates with a memory access moved, or a
/// constant one off, are refuted and refused.
#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): lift-mem-opt verdicts on optimized sha256::round and poly1305::carry and their near misses"]
fn with_the_solver_memory_wrappers_are_proved_and_near_misses_refused() {
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    let ir = workloads_ir();
    for func in [ROUND, CARRY] {
        let (l, m) = lifted(func);
        let right = verdict_mem(Ok(&z3), ir, func, &l, &m);
        println!("{func}: {right:?}");
        assert!(matches!(right, Proof::Proved { .. }), "{func}: {right:?}");
        for (what, wrong) in [
            ("memory access moved", mem_moved(&m)),
            ("constant off", constant_off(&m)),
        ] {
            let p = verdict_mem(Ok(&z3), ir, func, &l, &wrong);
            let Proof::Refused(why) = &p else {
                panic!("{func}: {what}: refused: {p:?}");
            };
            assert!(why.contains("Refuted"), "{func}: {what}: {why}");
        }
    }
}
