//! #25's certificates: every rewrite `--opt` keeps on the Stdlib v0
//! kernels and the lifted kernels of `opt_corpus.rs` has its `rewrite`
//! certificate (one per changed block, the e-graph pass's and the GF(2)
//! linear pass's alike); every optimized program has its `rewrite`
//! certificates against its original and its `backend-sim`,
//! `backend-back-sim` and `invert-sim` ones; and a wrong rewrite (one
//! constant or shift amount of a kept rewrite off by its low bit), which
//! the interpreter shows changes a run, has its certificate too.
//!
//! Tier 1 makes every certificate and checks its form. Tier 3 (Z3)
//! runs `--opt` with each rewrite proved as the CLI does
//! (`recant_cli::certify::proves`), in a cold cache, and proves every
//! certificate, the wrong rewrites refuted, printing each one's time and
//! rlimit.

use crate::opt_corpus::{
    Certified, Kernel, LIFTED_KERNELS, STDLIB, certified, certs, lifted, stdlib,
};
use recant_backend::compile_mem;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Module, Proc};
use recant_mir::wf;
use recant_smt::cert::{Certificate, Claim};
use recant_smt::rmir::Target;
use recant_smt::{sim_backend, sim_invert};
use std::sync::Arc;

/// The certificates of `--opt` on one kernel.
pub struct Built {
    /// The kernel.
    pub kernel: Kernel,
    /// `--opt` on it, with each kept rewrite's certificates.
    pub opt: Certified,
    /// The optimized program against its original.
    pub whole: Vec<Certificate>,
    /// The optimized program's `backend-sim`, `backend-back-sim` and
    /// `invert-sim` (one per procedure) certificates.
    pub sims: Vec<Certificate>,
    /// A wrong rewrite's certificates, when the optimized program has a
    /// constant to put off and a run shows it.
    pub wrong: Vec<Certificate>,
}

/// Every procedure of `m`, the table's, then `main`.
fn procs(m: &Module) -> impl Iterator<Item = &Proc> {
    m.procs.iter().chain([&m.main])
}

/// `e`'s first literal, else its first shift amount, with its low bit
/// flipped (a shift amount kept below 32).
fn flip(e: &mut Expr) -> bool {
    fn lit(e: &mut Expr) -> bool {
        match e {
            Expr::Lit(k) => {
                *k ^= 1;
                true
            }
            Expr::Bin(_, a, b) => lit(a) || lit(b),
            Expr::Not(a) | Expr::Shift(_, a, _) => lit(a),
            Expr::Wide(_, args) => args.iter_mut().any(lit),
            Expr::Val(_) => false,
        }
    }
    fn shift(e: &mut Expr) -> bool {
        match e {
            Expr::Shift(_, a, n) => match shift(a) {
                true => true,
                false if *n < 32 => {
                    *n ^= 1;
                    true
                }
                false => false,
            },
            Expr::Bin(_, a, b) => shift(a) || shift(b),
            Expr::Not(a) => shift(a),
            Expr::Wide(_, args) => args.iter_mut().any(shift),
            Expr::Lit(_) | Expr::Val(_) => false,
        }
    }
    lit(e) || shift(e)
}

/// `after` (a rewrite of `before`) with one operand of its first changed
/// block put off by [`flip`], when there is one.
pub fn wrong(before: &Module, after: &Module) -> Option<Module> {
    let mut out = after.clone();
    let all: Vec<&mut Proc> = out.procs.iter_mut().chain([&mut out.main]).collect();
    for (p, q) in all.into_iter().zip(procs(before)) {
        for k in 0..p.blocks.len() {
            if p.blocks[k] == q.blocks[k] {
                continue;
            }
            let b = Arc::make_mut(&mut p.blocks[k]);
            let hit = b.body.iter_mut().any(|i| match i {
                Instr::Update { e, .. } => flip(e),
                _ => false,
            });
            return hit.then_some(out);
        }
    }
    None
}

/// Does a run of `k` end otherwise on `m` than on `k`'s own module?
fn differs(k: &Kernel, m: &Module) -> bool {
    let (a, b) = match (wf::check(&k.module), wf::check(m)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return false,
    };
    k.runs.iter().any(|r| {
        let at = |c| run(c, Dir::Forward, r.fuel, r.budget, &r.start);
        at(&a) != at(&b)
    })
}

/// The procedures of `after` whose blocks differ from `before`'s.
pub fn changed(before: &Module, after: &Module) -> Vec<Target> {
    let targets = (0..after.procs.len())
        .map(Target::Proc)
        .chain([Target::Main]);
    targets
        .zip(procs(before).zip(procs(after)))
        .filter(|(_, (p, q))| p.blocks != q.blocks)
        .map(|(t, _)| t)
        .collect()
}

/// The `invert-sim` targets whose encoding is not made here: building
/// it takes more than 4 GB (measured; `sim_invert` inlines each nested
/// `call`/`uncall` bracket, and these kernels nest them deepest). Each
/// is a procedure `--opt` changed; its `rewrite` certificates and the
/// whole program's `backend-sim` and `backend-back-sim` still prove.
pub const INVERT_UNMADE: [(&str, Target); 1] = [("fft8_q15", Target::Main)];

/// The procedures whose `invert-sim` certificate [`sims`] makes for `m`
/// (the kernel `kernel` optimized from `before`): each `--opt` changed
/// (an unchanged one's is the original's) but those of [`INVERT_UNMADE`].
pub fn inverted(kernel: &str, before: &Module, m: &Module) -> Vec<Target> {
    let mut ts = changed(before, m);
    ts.retain(|t| !INVERT_UNMADE.contains(&(kernel, *t)));
    ts
}

/// `backend-sim` and `backend-back-sim` of `m` compiled for `msize` data
/// words, and `invert-sim` of each of `targets`, named after `name`.
pub fn sims_at(m: &Module, msize: u32, name: &str, targets: &[Target]) -> Vec<Certificate> {
    let c = wf::check(m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let b = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{name}: {e}"));
    let fwd = sim_backend::backend(&c, &b, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let back = sim_backend::backend_back(&c, &b, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let inv = targets.iter().map(|t| {
        let w = format!("{name} {t:?}");
        sim_invert::invert(&c, *t, &w).unwrap_or_else(|e| panic!("{w}: {e}"))
    });
    [fwd, back].into_iter().chain(inv).collect()
}

/// The simulation certificates of `m`, the kernel `kernel` optimized from
/// `before`: the whole program's `backend-sim` and `backend-back-sim`,
/// and `invert-sim` of each procedure of [`inverted`].
pub fn sims(kernel: &str, before: &Module, m: &Module, msize: u32) -> Vec<Certificate> {
    let ts = inverted(kernel, before, m);
    sims_at(m, msize, &format!("{kernel} --opt"), &ts)
}

/// `--opt` on `k` with every certificate made (module doc).
pub fn built(k: Kernel) -> Built {
    let opt = certified(&k.name, &k.module);
    let (mut whole, mut s, mut bad) = (Vec::new(), Vec::new(), Vec::new());
    if !opt.kept.is_empty() {
        let name = format!("{} --opt", k.name);
        whole = certs(&k.module, &opt.module, &name).expect("made");
        s = sims(&k.name, &k.module, &opt.module, k.msize);
        if let Some(w) = wrong(&k.module, &opt.module).filter(|w| differs(&k, w)) {
            bad = certs(&k.module, &w, &format!("{} wrong", k.name)).expect("made");
        }
    }
    Built {
        kernel: k,
        opt,
        whole,
        sims: s,
        wrong: bad,
    }
}

/// Every kernel of the corpus, built: the stdlib's, then the lifted ones
/// (all of them, or the Tier 1 sample's when `sample`).
pub fn all_built(sample: bool) -> Vec<Built> {
    let s = STDLIB.iter().map(|f| stdlib(f));
    let l = match sample {
        true => SAMPLE
            .iter()
            .map(|f| {
                let seed = LIFTED_KERNELS.iter().position(|k| k == f).expect("listed");
                lifted(crate::analyze_lifted::kernels_ir(0), f, seed as u64)
            })
            .collect(),
        false => crate::opt_corpus::all_lifted(),
    };
    let ks: Vec<Kernel> = s.chain(l).collect();
    recant_smt::cert_par::each(&ks, |k| built(k.clone()))
}

/// The lifted kernels of Tier 1's certificate check.
const SAMPLE: [&str; 3] = ["kernels::ops_unsigned", "kernels::qr_b", "kernels::qr_d"];

/// Each kernel's certificates: rewrites kept, their certificates, the
/// whole-program ones, the simulation ones, the wrong rewrite's.
pub type Counts = (String, [usize; 5]);

/// The counts of `b`.
pub fn counts(b: &Built) -> Counts {
    let kept: usize = b.opt.kept.iter().map(|k| k.certs.len()).sum();
    (
        b.kernel.name.clone(),
        [
            b.opt.kept.len(),
            kept,
            b.whole.len(),
            b.sims.len(),
            b.wrong.len(),
        ],
    )
}

/// Every certificate of `b` with the claim it must make.
pub fn every(b: &Built) -> Vec<(&Certificate, &'static str)> {
    let kept = b.opt.kept.iter().flat_map(|k| k.certs.iter());
    let rw = kept.chain(&b.whole).map(|c| (c, "rewrite"));
    let sims = b.sims.iter().map(|c| (c, "sim"));
    rw.chain(sims)
        .chain(b.wrong.iter().map(|c| (c, "wrong")))
        .collect()
}

/// The form of every certificate of `bs`: a rewrite or wrong rewrite is
/// `Claim::Rewrite`, a simulation one `backend-sim`, `backend-back-sim`
/// or `invert-sim`; each query asks its premises and its claim.
fn check_forms(bs: &[Built]) {
    for b in bs {
        for (c, kind) in every(b) {
            let ok = match kind {
                "sim" => matches!(
                    c.claim,
                    Claim::BackendSim | Claim::BackendBackSim | Claim::InvertSim
                ),
                _ => c.claim == Claim::Rewrite,
            };
            assert!(ok, "{}: {kind} {:?}", c.name, c.claim);
            assert!(c.query.matches("(check-sat)").count() >= 2, "{}", c.name);
        }
        let (name, n) = counts(b);
        assert_eq!(n[0] > 0, n[2] > 0, "{name}: a changed program is certified");
        assert!(
            n[1] >= n[0],
            "{name}: a certificate per kept rewrite at least"
        );
    }
}

/// The certificate counts of the Tier 1 corpus (all stdlib kernels and
/// [`SAMPLE`]).
const TIER1_COUNTS: [([usize; 5], &str); 15] = [
    ([4, 4, 4, 4, 0], "crc32_byte"),
    ([13, 26, 26, 4, 0], "pid_struct"),
    ([5, 5, 5, 3, 5], "siphash_round"),
    ([0, 0, 0, 0, 0], "fft_bfly_q15"),
    ([4, 4, 1, 2, 1], "fft8_q15"),
    ([14, 14, 14, 4, 0], "iir_biquad_q14"),
    ([0, 0, 0, 0, 0], "chacha20_block"),
    ([4, 4, 4, 5, 4], "q16_sat"),
    ([0, 0, 0, 0, 0], "bitonic8"),
    ([6, 6, 6, 4, 6], "ekf_1d_q16"),
    ([4, 7, 3, 3, 0], "fir"),
    ([5, 5, 5, 3, 0], "fir_array"),
    ([1, 1, 1, 3, 1], "kernels::ops_unsigned"),
    ([1, 1, 1, 3, 1], "kernels::qr_b"),
    ([1, 1, 1, 3, 1], "kernels::qr_d"),
];

#[test]
fn every_opt_rewrite_on_stdlib_v0_and_lifted_kernels_has_its_certificates() {
    let bs = all_built(true);
    check_forms(&bs);
    let got: Vec<Counts> = bs.iter().map(counts).collect();
    println!("{got:?}");
    let want: Vec<Counts> = TIER1_COUNTS
        .iter()
        .map(|(n, k)| (k.to_string(), *n))
        .collect();
    assert_eq!(got, want);
    let wrong = bs.iter().filter(|b| !b.wrong.is_empty()).count();
    assert!(wrong >= 3, "wrong rewrites: {wrong}");
}
