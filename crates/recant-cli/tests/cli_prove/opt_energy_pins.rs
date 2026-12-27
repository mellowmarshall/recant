//! #25's figures pinned (`opt_energy.rs` measures them; the lifted
//! kernels' in `opt_energy_lifted.rs`): on every Stdlib v0 kernel,
//! `--opt`'s rewrites kept and
//! refused, the R-MIR and PISA-T steps and core cycles of their runs
//! before and after, and on each kernel where a rewrite fires the core
//! energy in nJ at the calibrated 10 MHz pick (η 0.977, clocked, every
//! context held). The printed tables carry every η, both picks, both
//! ledger readings and the `recant_energy::estimate` figures.

use crate::opt_corpus::{STDLIB, stdlib};
use crate::opt_energy::{Compared, ETAS, compared, line, point, prices, sets};

/// What each kernel's measurement pins: rewrites kept (e-graph, linear)
/// and refused, then R-MIR steps, PISA-T steps and core cycles before and
/// after (summed over its finished runs).
pub type Pin = (&'static str, [usize; 3], [u64; 6]);

/// Core energy at 10 MHz, η 0.977, clocked, all held (nJ): low and high
/// before, low and high after.
pub type Nj = (&'static str, [f64; 4]);

/// Every stdlib kernel, as measured.
const STDLIB_PINS: [Pin; 12] = [
    (
        "crc32_byte",
        [4, 0, 0],
        [656, 630, 3424, 3398, 17_122, 16_992],
    ),
    (
        "pid_struct",
        [13, 0, 0],
        [10_530, 9567, 49_214, 47_603, 246_073, 238_018],
    ),
    ("siphash_round", [2, 3, 0], [264, 252, 606, 602, 3032, 3012]),
    (
        "fft_bfly_q15",
        [0, 0, 0],
        [372, 372, 1764, 1764, 8824, 8824],
    ),
    (
        "fft8_q15",
        [4, 0, 0],
        [3441, 3435, 21_225, 21_177, 106_128, 105_888],
    ),
    (
        "iir_biquad_q14",
        [14, 0, 0],
        [3130, 2850, 17_160, 16_880, 85_805, 84_405],
    ),
    (
        "chacha20_block",
        [0, 0, 0],
        [2424, 2424, 4036, 4036, 20_182, 20_182],
    ),
    ("q16_sat", [4, 0, 0], [408, 408, 4158, 4106, 20_798, 20_538]),
    (
        "bitonic8",
        [0, 0, 0],
        [778, 778, 4994, 4994, 24_975, 24_975],
    ),
    (
        "ekf_1d_q16",
        [6, 0, 0],
        [5550, 5305, 30_150, 29_605, 150_755, 148_030],
    ),
    ("fir", [4, 0, 0], [108, 90, 184, 150, 922, 752]),
    ("fir_array", [5, 0, 0], [310, 276, 1098, 1064, 5492, 5322]),
];

/// The stdlib kernels' core energy where a rewrite fires.
const STDLIB_NJ: [Nj; 9] = [
    (
        "crc32_byte",
        [
            58.07866440356788,
            62.838789755530186,
            57.63769802274416,
            62.361681785186846,
        ],
    ),
    (
        "pid_struct",
        [
            834.6916940648965,
            903.1029968176955,
            807.368738699242,
            873.5406529629593,
        ],
    ),
    (
        "siphash_round",
        [
            10.284692820442578,
            11.127625892931173,
            10.216851838777389,
            11.054224666724505,
        ],
    ),
    (
        "fft8_q15",
        [
            359.9913851081563,
            389.49626674307376,
            359.177293328174,
            388.61545202859367,
        ],
    ),
    (
        "iir_biquad_q14",
        [
            291.054771589075,
            314.90961073316606,
            286.30590287251187,
            309.77152489869906,
        ],
    ),
    (
        "q16_sat",
        [
            70.54783683362955,
            76.32993513231615,
            69.66590407198208,
            75.37571919162944,
        ],
    ),
    (
        "ekf_1d_q16",
        [
            511.3683595467748,
            553.2800928393269,
            502.12502579489285,
            543.2791757686681,
        ],
    ),
    (
        "fir",
        [
            3.1274692547651908,
            3.3837965281274878,
            2.550820910611088,
            2.7598861053707924,
        ],
    ),
    (
        "fir_array",
        [
            18.629133565260766,
            20.155976716351585,
            18.052485221106664,
            19.53206629359489,
        ],
    ),
];

/// The figures of `c` as a [`Pin`].
fn pinned(c: &Compared) -> (&str, [usize; 3], [u64; 6]) {
    let eg = c.opt.kept.iter().filter(|k| k.pass == "e-graph").count();
    let (b, a) = (&c.before, &c.after);
    (
        c.kernel.name.as_str(),
        [eg, c.opt.kept.len() - eg, c.opt.refused.len()],
        [b.rmir, a.rmir, b.pisa(), a.pisa(), b.cycles, a.cycles],
    )
}

/// `c`'s core energy as an [`Nj`] (its name aside).
fn nj(c: &Compared) -> [f64; 4] {
    let (b, a) = (c.before.core[point(0, 2, 0)], c.after.core[point(0, 2, 0)]);
    [b.0 * 1e9, b.1 * 1e9, a.0 * 1e9, a.1 * 1e9]
}

/// Print every figure of `c`: the estimate's E_sys (in E_CMOS) and the
/// core energy (nJ) per pick, η and reading, before → after.
fn figures(c: &Compared) {
    let n = c.before.classes[0].max(1);
    let r = |x: (f64, f64)| format!("{:.4}–{:.4}", x.0, x.1);
    for (set, pick) in sets().iter().zip(["10 MHz", "1 MHz"]) {
        let (b, a) = (c.before.e_sys(set, n), c.after.e_sys(set, n));
        for (k, eta) in ETAS.iter().enumerate() {
            let label = &set.calibration.name;
            let cal = if set.calibration.calibrated {
                "CALIBRATED"
            } else {
                "UNCALIBRATED"
            };
            println!(
                "{} estimate {pick} ({label}, {cal}) η {eta}: E_sys/E_CMOS·N {} → {}",
                c.kernel.name,
                r(b[k]),
                r(a[k])
            );
        }
    }
    for (p, pick) in ["10 MHz", "1 MHz"].iter().enumerate() {
        for (e, eta) in ETAS.iter().enumerate() {
            for (g, how) in ["clocked", "gated"].iter().enumerate() {
                let i = point(p, e, g);
                let nj = |x: (f64, f64)| (x.0 * 1e9, x.1 * 1e9);
                println!(
                    "{} core {pick} η {eta} {how}: nJ {} → {}",
                    c.kernel.name,
                    r(nj(c.before.core[i])),
                    r(nj(c.after.core[i]))
                );
            }
        }
    }
}

/// `a` is `b` within one part in 10^9.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs()
}

/// Print and check `cs` against `pins` and `njs` (each kernel where a
/// rewrite fires, in order).
pub fn check(cs: &[Compared], pins: &[Pin], njs: &[Nj]) {
    println!(
        "| kernel | e-graph | linear | refused | R-MIR steps | PISA-T steps | cycles | core nJ, 10 MHz η 0.977 clocked (low) |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    cs.iter().for_each(|c| println!("{}", line(c)));
    cs.iter().for_each(figures);
    let got: Vec<_> = cs.iter().map(pinned).collect();
    let fired: Vec<(&str, [f64; 4])> = cs
        .iter()
        .filter(|c| !c.opt.kept.is_empty())
        .map(|c| (c.kernel.name.as_str(), nj(c)))
        .collect();
    println!("pins: {got:?}\nnJ: {fired:?}");
    assert_eq!(got, pins.to_vec());
    assert_eq!(fired.len(), njs.len());
    for ((name, x), (want, w)) in fired.iter().zip(njs) {
        assert_eq!(name, want);
        assert!(x.iter().zip(w).all(|(a, b)| near(*a, *b)), "{name}: {x:?}");
    }
    for c in cs.iter().filter(|c| !c.opt.kept.is_empty()) {
        let x = nj(c);
        match c.after.pisa() < c.before.pisa() {
            true => assert!(
                x[2] < x[0] && x[3] < x[1],
                "{}: a strict drop",
                c.kernel.name
            ),
            // a rewrite of a block its runs never reach (suite::arith::fix16_div)
            false => assert_eq!((x[2], x[3]), (x[0], x[1]), "{}", c.kernel.name),
        }
    }
}

#[test]
fn opt_never_raises_calibrated_energy_on_any_stdlib_v0_kernel() {
    let (sets, prices) = (sets(), prices());
    let cs: Vec<Compared> = STDLIB
        .iter()
        .map(|f| compared(stdlib(f), &sets, &prices))
        .collect();
    check(&cs, &STDLIB_PINS, &STDLIB_NJ);
}
