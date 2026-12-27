//! #25's measured energy reduction: `--opt` (`opt_corpus::certified`, the
//! e-graph pass, then the GF(2) linear pass) against the unoptimized R-MIR
//! of every Stdlib v0 kernel and the lifted kernels it rewrites, priced on
//! real runs at the calibrated `stage2-10MHz` set (CALIBRATED, gate
//! closed) and the `stage2-1MHz` one (UNCALIBRATED).
//!
//! Every run of each kernel runs, unoptimized and optimized, forward on
//! the R-MIR interpreter and on recant-emu to the same result (a stdlib
//! kernel's stated one), backward on both to its start, and on the core
//! model to the emulator's machine. Each is priced two ways:
//! - `recant_energy::estimate` of the PISA-T run's steps by class (the
//!   counts of `recant profile`, `recant_cli::profile_pisa`), with N_CMOS
//!   given as the unoptimized forward count so both figures are over the
//!   same reference: E_sys in units of E_CMOS, at η 0.90, 0.95, 0.977 and
//!   0.99, low and high ends;
//! - the core model's ledger (`recant_core_model::energy::Ledger::of`) of
//!   the run's events, in joules: the core figure clocked with every
//!   context held, and gated (`Gating::Ideal`, live contexts only), at
//!   each pick's prices and the same η points.
//!
//! Optimized is never above unoptimized at any point, and the kernels
//! whose dynamic PISA-T steps drop are strictly below at every point.

use crate::opt_corpus::{Certified, Kernel, certified};
use recant_ast::runs::Outcome;
use recant_backend::compile_mem;
use recant_backend::exec::Outcome as Emu;
use recant_cli::profile::{CLASS_COUNT, CLASSES};
use recant_cli::profile_pisa;
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir as EmuDir, Res};
use recant_emu::step::{DEFAULT_STEPS, run as emu_run};
use recant_energy::calibrate::TYPICAL;
use recant_energy::{Params, Reference, estimate, parse};
use recant_mir::interp::{State, run, run_seen};
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;

/// The η points of every figure.
pub const ETAS: [f64; 4] = [0.90, 0.95, 0.977, 0.99];

/// The ledger's two readings: clocked with every context held, and gated.
const READINGS: [(Gating, Hold); 2] = [(Gating::Clocked, Hold::All), (Gating::Ideal, Hold::Live)];

/// The two stage-2 sets with the η points of [`ETAS`]: 10 MHz, then 1 MHz.
pub fn sets() -> [Params; 2] {
    let read = |text: &str| {
        let mut p = parse(text).expect("parses");
        p.eta.0 = ETAS.to_vec();
        p
    };
    let ten = read(recant_energy::DEFAULT);
    let one = read(include_str!(
        "../../../recant-energy/params/stage2_1mhz.params"
    ));
    assert!(ten.calibration.calibrated && ten.calibration.gate_closed);
    assert_eq!(ten.calibration.name, "stage2-10MHz");
    assert!(!one.calibration.calibrated && !one.calibration.gate_closed);
    assert_eq!(one.calibration.name, "stage2-1MHz");
    [ten, one]
}

/// The core model's prices at both picks: 10 MHz, then 1 MHz.
pub fn prices() -> [Prices; 2] {
    let t = Tables::committed().expect("the committed tables");
    [
        Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("10 MHz"),
        Prices::at(&t, 1e6, TYPICAL, "stage2-1MHz").expect("1 MHz"),
    ]
}

/// One module's finished runs, summed.
#[derive(Clone, Debug, PartialEq)]
pub struct Sums {
    /// R-MIR interpreter steps.
    pub rmir: u64,
    /// PISA-T steps by class, in the order of [`CLASSES`].
    pub classes: [u64; CLASS_COUNT],
    /// Core-model cycles.
    pub cycles: u64,
    /// Core energy (J, low and high) by pick, η and reading, in that
    /// nesting.
    pub core: Vec<(f64, f64)>,
}

impl Sums {
    /// PISA-T steps.
    pub fn pisa(&self) -> u64 {
        self.classes.iter().sum()
    }

    /// E_sys/E_CMOS · N_CMOS under `p` (low and high, per η), N_CMOS
    /// given as `n`.
    pub fn e_sys(&self, p: &Params, n: u64) -> Vec<(f64, f64)> {
        let counts: Vec<(&str, u64)> = CLASSES
            .iter()
            .zip(self.classes)
            .map(|((_, name), k)| (*name, k))
            .collect();
        let e = estimate(p, &counts, "forward", Some((n, Reference::Given))).expect("priced");
        let at =
            e.at.iter()
                .map(|a| (a.ratio.lo * n as f64, a.ratio.hi * n as f64));
        at.collect()
    }
}

/// R-MIR steps of a forward run.
fn rmir_steps(c: &wf::Checked, fuel: u32, budget: u32, start: &[u32]) -> u64 {
    let mut n = 0u64;
    let st = State::flat(c.module().vars.len(), start).expect("width");
    let _ = run_seen(c, Dir::Forward, fuel, budget, st, |_| n += 1);
    n
}

/// `m`, the module of `k` or its optimized one, on every run of `k`
/// (module doc): its sums over the finished runs, and each run's end
/// (`None` for a stop).
pub fn measured(k: &Kernel, m: &Module, prices: &[Prices; 2]) -> (Sums, Vec<Option<Vec<u32>>>) {
    let name = &k.name;
    let c = wf::check(m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let b = compile_mem(&c, k.msize).unwrap_or_else(|e| panic!("{name}: {e}"));
    let t = Timing::at(10e6).expect("the 10 MHz shape");
    let points = prices.len() * ETAS.len() * READINGS.len();
    let mut s = Sums {
        rmir: 0,
        classes: [0; CLASS_COUNT],
        cycles: 0,
        core: vec![(0.0, 0.0); points],
    };
    let mut ends = Vec::new();
    for r in &k.runs {
        let at = format!("{name} from {:x?}", r.start);
        let fwd = run(&c, Dir::Forward, r.fuel, r.budget, &r.start);
        let emu = b.run(b.load(&r.start, EmuDir::Forward), DEFAULT_STEPS);
        let end = match (&r.want, fwd) {
            (Outcome::Ok(want), Ok(end)) if *want == end => end,
            (Outcome::Stop(why), Err(stop)) if stop.name() == why => {
                if why == "SAssert" {
                    assert!(matches!(emu, Emu::Assert(_)), "{at}: {emu:?}");
                }
                ends.push(None);
                continue;
            }
            (want, got) => panic!("{at}: {got:x?}, stated {want}"),
        };
        assert_eq!(emu, Emu::Done(end.clone()), "{at}: emu forward");
        let back = run(&c, Dir::Backward, r.fuel, r.budget, &end);
        assert_eq!(back.as_ref(), Ok(&r.start), "{at}: mir backward");
        let back = b.run(b.load(&end, EmuDir::Backward), DEFAULT_STEPS);
        assert_eq!(back, Emu::Done(r.start.clone()), "{at}: emu backward");
        s.rmir += rmir_steps(&c, r.fuel, r.budget, &r.start);
        let (level, _, _) = profile_pisa::run(&b, m, &r.start, DEFAULT_STEPS, None, &mut ());
        assert!(level.finished(), "{at}: {level:?}");
        s.classes
            .iter_mut()
            .zip(level.classes)
            .for_each(|(a, x)| *a += x);
        let m0 = b.load(&r.start, EmuDir::Forward);
        let mut core = Core::new(t, UnFetch::Carried, vec![m0.clone()]);
        core.run(DEFAULT_STEPS, |_, _| {})
            .expect("no invariant fails");
        let model = core.take(0);
        assert_eq!(model, emu_run(DEFAULT_STEPS, Res::Run(m0.clone())), "{at}");
        let touched = [core.threads[0].touched];
        let bits = Bits::of(&t, m0.regs.len(), &touched, m0.prog.len());
        let ev = &core.events;
        s.cycles += ev.cycles;
        let mut i = 0;
        for p in prices {
            for eta in ETAS {
                for (g, h) in READINGS {
                    let x = Ledger::of(ev, &bits, p, eta, g, h).core();
                    s.core[i] = (s.core[i].0 + x.0, s.core[i].1 + x.1);
                    i += 1;
                }
            }
        }
        ends.push(Some(end));
    }
    (s, ends)
}

/// One kernel unoptimized and optimized.
pub struct Compared {
    /// The kernel.
    pub kernel: Kernel,
    /// `--opt` on it.
    pub opt: Certified,
    /// The unoptimized module's sums.
    pub before: Sums,
    /// The optimized module's sums.
    pub after: Sums,
}

/// `k` unoptimized and optimized: both run to the same ends; the
/// optimized one is never priced above the unoptimized at any point, and
/// is strictly below at every point when its PISA-T steps drop.
pub fn compared(k: Kernel, sets: &[Params; 2], prices: &[Prices; 2]) -> Compared {
    let opt = certified(&k.name, &k.module);
    let (before, e0) = measured(&k, &k.module, prices);
    let (after, e1) = measured(&k, &opt.module, prices);
    assert_eq!(e0, e1, "{}: the same ends", k.name);
    assert_eq!(opt.kept.is_empty(), opt.module == k.module, "{}", k.name);
    let n = before.classes[0].max(1);
    let fewer = after.pisa() < before.pisa();
    assert!(after.pisa() <= before.pisa(), "{}: PISA-T steps", k.name);
    let mut pairs: Vec<((f64, f64), (f64, f64))> = Vec::new();
    for p in sets {
        pairs.extend(before.e_sys(p, n).into_iter().zip(after.e_sys(p, n)));
    }
    pairs.extend(before.core.iter().copied().zip(after.core.iter().copied()));
    for (b, a) in pairs {
        assert!(a.0 <= b.0 && a.1 <= b.1, "{}: {a:?} above {b:?}", k.name);
        if fewer {
            assert!(a.0 < b.0 && a.1 < b.1, "{}: {a:?} not below {b:?}", k.name);
        }
    }
    Compared {
        kernel: k,
        opt,
        before,
        after,
    }
}

/// Index of the core figure at pick `p` (0: 10 MHz), η index `e` and
/// reading `g` (0: clocked) in [`Sums::core`].
pub fn point(p: usize, e: usize, g: usize) -> usize {
    (p * ETAS.len() + e) * READINGS.len() + g
}

/// The table line of `c`: rewrites, refusals, steps, cycles and the core
/// figure at 10 MHz, η 0.977, clocked, low end, in nJ.
pub fn line(c: &Compared) -> String {
    let (b, a) = (&c.before, &c.after);
    let e = |s: &Sums| s.core[point(0, 2, 0)].0 * 1e9;
    let pct = |x: f64, y: f64| 100.0 * (x - y) / x;
    let eg = c.opt.kept.iter().filter(|k| k.pass == "e-graph").count();
    format!(
        "| {} | {eg} | {} | {} | {} → {} | {} → {} | {} → {} | {:.4} → {:.4} ({:.3} %) |",
        c.kernel.name,
        c.opt.kept.len() - eg,
        c.opt.refused.len(),
        b.rmir,
        a.rmir,
        b.pisa(),
        a.pisa(),
        b.cycles,
        a.cycles,
        e(b),
        e(a),
        pct(e(b), e(a)),
    )
}
