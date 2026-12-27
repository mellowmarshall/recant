//! The entry-zero contract (#782) on five real RV32IM workload kernels
//! (`sha256::compress`, `pid::PidQ15::step`, `q16::wrap_angle`,
//! `chacha20::block`, `aes128::sbox`): each compiled under its own
//! lifted entry contract (`Wrapped::contract`, `Lifted::contract`) passes
//! the structural check, runs forward and backward like the plain
//! program on real inputs, and takes no more PISA-T steps (fewer on
//! each spilled one); the counts are pinned (Tier 2). Tier 3: Z3 proves
//! `backend-sim` and `backend-back-sim` of `pid::PidQ15::step` and of
//! `sha256::compress` under their contracts, with no fallback (#782: on
//! an empty cache, 1.3 s and 0.1 s for `step`, 3.5 s and 1.1 s for
//! `compress`, one query each). Since #786 the contract programs also
//! take their exit-zero cancels (`backend_cancel`), which these
//! certificates prove too. #795 adds `chacha20::block`, the scorecard's
//! Section 2b entry compiled under its contract, proved the same way
//! with no fallback (on an empty cache, 0.9 s for both, 19 queries).

#[cfg(feature = "opt-in")]
use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile_mem, compile_mem_under};
#[cfg(feature = "opt-in")]
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::ir::Module;
#[cfg(feature = "opt-in")]
use recant_smt::backend_struct;
use recant_smt::cert::Outcome as Outcome3;
use recant_smt::llvm_ir;
use recant_smt::sim_backend::{self, Fallbacks};
use std::path::Path;
use std::process::Command;

/// The five kernels' paths, in the crate this file compiles.
pub(crate) const PATHS: [&str; 5] = [
    "recant_workloads::sha256::compress",
    "recant_workloads::pid::PidQ15::step",
    "recant_workloads::q16::wrap_angle",
    "recant_workloads::chacha20::block",
    "recant_workloads::aes128::sbox",
];

/// The workloads' five modules compiled as one `no_std` crate for RV32IM
/// with the product flags.
pub(crate) fn rv32_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::ir::cached_build(
            "zero-kernels-rv32-d0",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes()],
            || {
                let manifest = env!("CARGO_MANIFEST_DIR");
                let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                    .join(format!("zero-kernels-rv32-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
                let mut root = String::from("#![no_std]\nextern crate alloc;\n");
                for m in ["sha256", "pid", "q16", "chacha20", "aes128"] {
                    let src = Path::new(manifest)
                        .join(format!("../recant-workloads/src/{m}.rs"))
                        .canonicalize()
                        .expect("a workload module");
                    root += &format!("#[path = {src:?}]\npub mod {m};\n");
                }
                let lib = dir.join("lib.rs");
                std::fs::write(&lib, root).expect("write lib.rs");
                let out = dir.join("kernels.ll");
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
                assert!(status.success(), "rustc --emit=llvm-ir failed");
                let text = std::fs::read_to_string(&out).expect("read IR");
                let _ = std::fs::remove_dir_all(&dir);
                text
            },
        )
    })
}

/// A kernel ready for the backend: its module, data memory size, entry
/// contract and real start stores (each meets the contract).
pub(crate) struct Kernel {
    pub(crate) name: &'static str,
    pub(crate) module: Module,
    pub(crate) msize: u32,
    pub(crate) contract: Vec<u32>,
    #[cfg(feature = "opt-in")]
    pub(crate) starts: Vec<Vec<u32>>,
}

/// A deterministic word stream (xorshift32).
#[cfg(feature = "opt-in")]
fn words(seed: u32, n: usize) -> Vec<u32> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        })
        .collect()
}

/// The kernel at `path`, lifted from [`rv32_ir`].
pub(crate) fn kernel(path: &'static str) -> Kernel {
    let ir = rv32_ir();
    // each path segment, as v0 mangling writes it (`3pid`, `6PidQ15`, `4step`)
    let parts: Vec<String> = path
        .split("::")
        .skip(1)
        .map(|p| format!("{}{p}", p.len()))
        .collect();
    let sym = llvm_ir::defines(ir)
        .into_iter()
        .find(|s| {
            parts.iter().all(|p| s.contains(p.as_str()))
                && parts.last().is_some_and(|p| s.ends_with(p.as_str()))
        })
        .unwrap_or_else(|| panic!("no symbol for {path}"));
    let l: Lifted = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    let name = path.trim_start_matches("recant_workloads::");
    match &l.memory {
        Some(w) => {
            #[cfg(feature = "opt-in")]
            let starts = {
                let scalars = l.inputs.len() - w.memory.words.len();
                (1..=3)
                    .map(|seed| {
                        let args = words(seed * 7919, scalars);
                        let mut s = w.store(&l, &args);
                        let mut mem = words(seed * 104_729, w.msize() as usize);
                        for (base, ws) in w.memory.tables() {
                            mem[base as usize..][..ws.len()].copy_from_slice(ws);
                        }
                        s.extend(mem);
                        s
                    })
                    .collect()
            };
            Kernel {
                name,
                module: w.module.clone(),
                msize: w.msize(),
                contract: w.contract(&l),
                #[cfg(feature = "opt-in")]
                starts,
            }
        }
        None => {
            #[cfg(feature = "opt-in")]
            let starts = {
                let n = l.inputs.len();
                (1..=3)
                    .map(|seed| l.store(&words(seed * 7919, n)))
                    .collect()
            };
            Kernel {
                name,
                module: l.module.clone(),
                msize: 0,
                contract: l.contract(),
                #[cfg(feature = "opt-in")]
                starts,
            }
        }
    }
}

/// Run `p` from `from` in `dir`: the store it ends with and its steps.
#[cfg(feature = "opt-in")]
pub(crate) fn run(p: &Compiled, from: &[u32], dir: EmuDir) -> (Vec<u32>, u64) {
    let mut steps = 0u64;
    let m = p.try_load(from, dir).expect("meets the contract");
    match p.run_seen(m, 50_000_000, |_| steps += 1) {
        Outcome::Done(s) => (s, steps),
        o => panic!("{dir:?}: {o:?}"),
    }
}

/// Both compilations of `k`: plain and under its contract.
pub(crate) fn both(k: &Kernel) -> (Compiled, Compiled) {
    let c = recant_mir::wf::check(&k.module).expect("checked");
    let plain = compile_mem(&c, k.msize).expect("compiles");
    let under = compile_mem_under(&c, k.msize, &k.contract).expect("compiles under");
    (plain, under)
}

/// The steps of the first start, plain and under the contract, after
/// checking the contract program and its parity on every start.
#[cfg(feature = "opt-in")]
pub(crate) fn measure(k: &Kernel) -> (u64, u64, bool) {
    let c = recant_mir::wf::check(&k.module).expect("checked");
    let (plain, under) = both(k);
    backend_struct::check(&c, &under).unwrap_or_else(|e| panic!("{}: {e}", k.name));
    let mut first = None;
    for s in &k.starts {
        let (end, a) = run(&plain, s, EmuDir::Forward);
        let (end2, b) = run(&under, s, EmuDir::Forward);
        assert_eq!(end, end2, "{}: forward parity", k.name);
        let (back, _) = run(&plain, &end, EmuDir::Backward);
        let (back2, _) = run(&under, &end, EmuDir::Backward);
        assert_eq!(&back, s, "{}: plain backward", k.name);
        assert_eq!(&back2, s, "{}: backward parity", k.name);
        first.get_or_insert((a, b));
    }
    let (a, b) = first.expect("a start");
    (a, b, under.layout.is_spilled())
}

/// Each kernel's PISA-T steps on its first start, plain and under its
/// contract: pinned (`chacha20::block` 2515 and 2476 before #784 branches
/// directly on its resident loop variables; before #786's cancels,
/// `compress` 8970, `step` 1246, `wrap_angle` 4225, `sbox` 30966).
#[cfg(feature = "opt-in")]
const STEPS: [(&str, u64, u64); 5] = [
    ("sha256::compress", 9495, 8569),
    ("pid::PidQ15::step", 1364, 1145),
    ("q16::wrap_angle", 4582, 3868),
    ("chacha20::block", 2443, 2404),
    ("aes128::sbox", 32852, 30962),
];

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel entry-zero contract check"]
fn opt_in_real_kernels_compile_under_their_contract_check_and_run_alike() {
    let _ = rv32_ir();
    let ks: Vec<Kernel> = recant_smt::cert_par::each(&PATHS, |p| kernel(p));
    let got = recant_smt::cert_par::each(&ks, measure);
    for ((k, (plain, under, spilled)), want) in ks.iter().zip(&got).zip(STEPS) {
        assert_eq!((k.name, *plain, *under), want, "{}: steps", k.name);
        assert!(under <= plain, "{}", k.name);
        if *spilled {
            assert!(under < plain, "{}: a spilled kernel saves", k.name);
        }
    }
}

/// The backend simulation certificates of `k` under its contract, each
/// proved, with no fallback; their query count.
pub(crate) fn certified(k: &Kernel) -> usize {
    let c = recant_mir::wf::check(&k.module).expect("checked");
    let p = compile_mem_under(&c, k.msize, &k.contract).expect("compiles under");
    assert!(!p.zero.is_empty(), "{}: a contract", k.name);
    let z3 = crate::support::z3();
    let _ = recant_smt::cert_par::each(&[0u8, 1, 2, 3], |&task| match task {
        0 => {
            let cert = sim_backend::backend(&c, &p, k.name).expect("backend-sim");
            let v =
                crate::support::prove(&z3, &cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
            assert!(
                matches!(v.outcome, Outcome3::Proved),
                "{}: {:?}",
                cert.name,
                v.outcome
            );
        }
        1 => {
            let cert = sim_backend::backend_back(&c, &p, k.name).expect("backend-back-sim");
            let v =
                crate::support::prove(&z3, &cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
            assert!(
                matches!(v.outcome, Outcome3::Proved),
                "{}: {:?}",
                cert.name,
                v.outcome
            );
        }
        2 | 3 => {
            let back = task == 3;
            let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
            assert_eq!(f, Fallbacks::default(), "{} back {back}", k.name);
        }
        _ => unreachable!(),
    });
    2
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel entry-zero contract SMT proof"]
fn opt_in_pid_step_under_its_contract_is_certified() {
    assert_eq!(certified(&kernel(PATHS[1])), 2);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel entry-zero contract SMT proof"]
fn opt_in_sha256_compress_under_its_contract_is_certified() {
    assert_eq!(certified(&kernel(PATHS[0])), 2);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel entry-zero contract SMT proof"]
fn opt_in_chacha20_block_under_its_contract_is_certified() {
    assert_eq!(certified(&kernel(PATHS[3])), 2);
}
