//! The corpus of #25's measurement (`opt_energy.rs`, `opt_certs.rs`):
//! every Stdlib v0 kernel of `spec/lang/examples/scoped` (#44) with its
//! `// run:` lines, and the lifted kernels `--opt` rewrites, each with
//! deterministic inputs; and `--opt` as the CLI runs it with the pinned Z3
//! (`recant_cli::certify::optimized`): `recant_opt::pipeline` keeping a
//! rewrite only when its `rewrite` certificate is made, but the ones the
//! pinned Z3 does not decide ([`UNDECIDED`]). With Z3 the CLI proves each
//! certificate; `opt_certs_z3.rs` proves every one live (Tier 3) and
//! checks that the CLI's rule gives this module.

use crate::analyze_lifted::kernels_ir;
use recant_cli::profile_trace::LIFT_BUDGET;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};
use recant_opt::pipeline::optimize_checked;
use recant_smt::cert::Certificate;
use recant_smt::rewrite_cert::rewrite;
use recant_syntax::runs::{Outcome, Run};

/// Every Stdlib v0 kernel (#44; `spec/lang/README.md`): the eleven of
/// Pass 2's calibrated test (`recant-opt`'s `pebble_fixtures::STDLIB`)
/// and the length-8 Q15 FFT (#908), each a file of `scoped/`.
pub const STDLIB: [&str; 12] = [
    "crc32_byte",
    "pid_struct",
    "siphash_round",
    "fft_bfly_q15",
    "fft8_q15",
    "iir_biquad_q14",
    "chacha20_block",
    "q16_sat",
    "bitonic8",
    "ekf_1d_q16",
    "fir",
    "fir_array",
];

/// The lifted functions of `recant-lift-kernels` (rustc's LLVM IR of the
/// default target, the product path's; scalar ones, no data memory) that
/// `--opt` rewrites, and `ops_shift8`, which #152 rewrote from the host's
/// IR and which `--opt` leaves as it is on this target's.
pub const LIFTED_KERNELS: [&str; 12] = [
    "kernels::ops_shift8",
    "kernels::ops_signed",
    "kernels::ops_inplace",
    "kernels::ops_branches",
    "kernels::ops_unsigned",
    "kernels::refused_wide",
    "kernels::qr_b",
    "kernels::qr_d",
    "kernels::ops_loops",
    "kernels::q16::wrap_angle",
    "kernels::quant::rounding_divide_by_pot",
    "kernels::quant::saturating_rounding_doubling_high_mul",
];

/// The scalar functions of `recant-lift-suite` that `--opt` rewrites.
pub const LIFTED_SUITE: [&str; 9] = [
    "suite::bits::rev",
    "suite::arith::isqrt_newton",
    "suite::arith::icbrt",
    "suite::arith::avg_floor",
    "suite::arith::fix16_div",
    "suite::compare::add_carries",
    "suite::compare::sub_overflows",
    "suite::compare::le_signed",
    "suite::checksum::crc32c_byte",
];

/// The R-MIR fuel of a lifted kernel's runs.
const LIFT_FUEL: u32 = 64;

/// One kernel: its module, its data-memory size and its runs.
#[derive(Clone)]
pub struct Kernel {
    /// The file (without `.rc`) or the lifted function.
    pub name: String,
    /// The lowered or lifted module.
    pub module: Module,
    /// Data-memory words after the store's variables.
    pub msize: u32,
    /// Its runs: a stdlib kernel's stated ones, a lifted kernel's from
    /// deterministic inputs to the lifted program's own result.
    pub runs: Vec<Run>,
}

/// A rewrite `--opt` kept, with its certificates (one per changed block).
#[derive(Clone)]
pub struct Kept {
    /// The pass that made it: `e-graph` or `linear`.
    pub pass: &'static str,
    /// Its `rewrite` certificates.
    pub certs: Vec<Certificate>,
}

/// What `--opt` gave for one module.
#[derive(Clone)]
pub struct Certified {
    /// The optimized module.
    pub module: Module,
    /// Each rewrite kept, in order.
    pub kept: Vec<Kept>,
    /// Each candidate refused because its certificate is not made, why.
    pub refused: Vec<String>,
}

/// The `rewrite` certificates of `after` against `before`, or why none.
pub fn certs(before: &Module, after: &Module, name: &str) -> Result<Vec<Certificate>, String> {
    let a = wf::check(before).map_err(|e| format!("{e:?}"))?;
    let b = wf::check(after).map_err(|e| format!("not well formed: {e:?}"))?;
    rewrite(&a, &b, name).map_err(|e| e.to_string())
}

/// The candidates (kernel, and the candidate's number from 1 in the
/// order `--opt` offers them) whose certificate is made but undecided by
/// the pinned Z3 within `recant_smt::solver::ATTEMPT_RLIMIT`, so the CLI
/// refuses them: `icbrt`'s 15th (100,000,000 rlimit, about 26 s, "sat,
/// unknown"). `opt_certs_z3.rs` checks that these, and only these, are
/// undecided.
pub const UNDECIDED: [(&str, usize); 1] = [("suite::arith::icbrt", 15)];

/// `m` optimized as `recant ... --opt` does, each rewrite kept only when
/// its certificates are made and not in [`UNDECIDED`] (module doc).
pub fn certified(name: &str, m: &Module) -> Certified {
    let (mut kept, mut refused) = (Vec::new(), Vec::new());
    let (module, report) = optimize_checked(m, &mut |before, after| {
        let n = kept.len() + refused.len() + 1;
        let what = format!("{name} r{n}");
        if UNDECIDED.contains(&(name, n)) {
            refused.push(format!("{what}: undecided by Z3 within the attempt rlimit"));
            return false;
        }
        match certs(before, after, &what) {
            Ok(certs) => {
                kept.push(Kept { pass: "", certs });
                true
            }
            Err(why) => {
                refused.push(why);
                false
            }
        }
    });
    let e = report.updates.iter().filter(|u| u.accepted).count();
    let l = report.regions.iter().filter(|r| r.accepted).count();
    let f = report.folds;
    assert_eq!(
        kept.len(),
        e + l + f,
        "{name}: every certified candidate kept"
    );
    for (i, k) in kept.iter_mut().enumerate() {
        k.pass = if i < e {
            "e-graph"
        } else if i < e + l {
            "linear"
        } else {
            "fold"
        };
    }
    Certified {
        module,
        kept,
        refused,
    }
}

/// The stdlib kernel `file` (without `.rc`) with its run lines.
pub fn stdlib(file: &str) -> Kernel {
    let path = format!("scoped/{file}.rc");
    let src = crate::support::example(&path);
    let prog = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{file}: {d:?}"));
    let module = lower(&prog).unwrap_or_else(|d| panic!("{file}: {d:?}"));
    let runs = recant_syntax::runs::runs(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
    let n = module.vars.len();
    let msize = (runs[0].start.len() - n) as u32;
    assert!(
        runs.iter().all(|r| r.start.len() == n + msize as usize),
        "{file}"
    );
    Kernel {
        name: file.to_string(),
        module,
        msize,
        runs,
    }
}

/// `n` deterministic words (splitmix64 from `seed`) after edge words.
fn words(n: usize, seed: u64) -> Vec<u32> {
    let mut out = vec![0, 1, 7, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0xdead_beef];
    let mut s = seed;
    while out.len() < n {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out.truncate(n);
    out
}

/// The lifted function `func` of `ir` with four runs, each from
/// deterministic inputs to the lifted program's own result; inputs whose
/// run a loop's budget stops are cut to 6 bits (as the core model's
/// lifted runs cut a loop kernel's), so a loop counted by one ends.
pub fn lifted(ir: &str, func: &str, seed: u64) -> Kernel {
    let l = recant_lift::lift(ir, func).unwrap_or_else(|e| panic!("{func}: {e}"));
    assert!(l.memory.is_none(), "{func}: scalar");
    let c = l.checked().expect("checked");
    let n = l.inputs.len();
    let runs = words(4 * n, seed)
        .chunks(n)
        .map(|args| {
            let at = |args: &[u32]| {
                let start = l.store(args);
                let end = run(&c, Dir::Forward, LIFT_FUEL, LIFT_BUDGET, &start);
                (start, end)
            };
            let (start, end) = match at(args) {
                (_, Err(Stop::Fuel)) => at(&args.iter().map(|w| w & 0x3f).collect::<Vec<_>>()),
                got => got,
            };
            let end = end.unwrap_or_else(|s| panic!("{func} from {start:x?}: {s:?}"));
            Run {
                start,
                want: Outcome::Ok(end),
                fuel: LIFT_FUEL,
                budget: LIFT_BUDGET,
                horizon: false,
            }
        })
        .collect();
    Kernel {
        name: func.to_string(),
        module: l.module,
        msize: 0,
        runs,
    }
}

/// Every lifted kernel: `recant-lift-kernels`', then the suite's.
pub fn all_lifted() -> Vec<Kernel> {
    let k = LIFTED_KERNELS.iter().map(|f| (kernels_ir(0), *f));
    let s = LIFTED_SUITE
        .iter()
        .map(|f| (crate::profile::suite_ir(), *f));
    k.chain(s)
        .zip(0u64..)
        .map(|((ir, f), seed)| lifted(ir, f, seed))
        .collect()
}
