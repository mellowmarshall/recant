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
        [656, 630, 3784, 3758, 18_922, 18_792],
    ),
    (
        "pid_struct",
        [13, 0, 0],
        [10_530, 9567, 66_554, 64_943, 332_773, 324_718],
    ),
    ("siphash_round", [2, 3, 0], [264, 252, 686, 682, 3432, 3412]),
    (
        "fft_bfly_q15",
        [0, 0, 0],
        [372, 372, 2564, 2564, 12_824, 12_824],
    ),
    (
        "fft8_q15",
        [4, 0, 0],
        [3441, 3435, 28_545, 28_497, 142_728, 142_488],
    ),
    (
        "iir_biquad_q14",
        [14, 0, 0],
        [3130, 2850, 20_460, 20_180, 102_305, 100_905],
    ),
    (
        "chacha20_block",
        [0, 0, 0],
        [2424, 2424, 4076, 4076, 20_382, 20_382],
    ),
    ("q16_sat", [4, 0, 0], [408, 408, 4638, 4586, 23_198, 22_938]),
    (
        "bitonic8",
        [0, 0, 0],
        [778, 778, 4994, 4994, 24_975, 24_975],
    ),
    (
        "ekf_1d_q16",
        [6, 0, 0],
        [5550, 5305, 36_250, 35_705, 181_255, 178_530],
    ),
    ("fir", [1, 0, 7], [108, 106, 384, 382, 1922, 1912]),
    ("fir_array", [5, 0, 0], [310, 276, 1458, 1424, 7292, 7122]),
];

/// The stdlib kernels' core energy where a rewrite fires.
const STDLIB_NJ: [Nj; 9] = [
    (
        "crc32_byte",
        [
            64.18435275343485,
            69.4449001141305,
            63.74338637261112,
            68.96779214378714,
        ],
    ),
    (
        "pid_struct",
        [
            1128.7823495834887,
            1221.29731242361,
            1101.4593942178342,
            1191.7349685688737,
        ],
    ),
    (
        "siphash_round",
        [
            11.64151245374635,
            12.595650417064574,
            11.573671472081159,
            12.522249190857904,
        ],
    ),
    (
        "fft8_q15",
        [
            484.14038155545126,
            523.8205107012799,
            483.3262897754691,
            522.9396959867997,
        ],
    ),
    (
        "iir_biquad_q14",
        [
            347.02358146285553,
            375.4656223536688,
            342.2747127462924,
            370.3275365192019,
        ],
    ),
    (
        "q16_sat",
        [
            78.68875463345213,
            85.13808227711655,
            77.8068218718047,
            84.18386633642986,
        ],
    ),
    (
        "ekf_1d_q16",
        [
            614.8258565861872,
            665.2169628044986,
            605.5825228343053,
            655.2160457338399,
        ],
    ),
    (
        "fir",
        [
            6.519518338024616,
            7.0538578384609885,
            6.485597847192022,
            7.0171572253576535,
        ],
    ),
    (
        "fir_array",
        [
            24.734821915127736,
            26.762087074951886,
            24.15817357097363,
            26.13817665219519,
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
