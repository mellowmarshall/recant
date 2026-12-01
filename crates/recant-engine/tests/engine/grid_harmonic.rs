//! App 1's IEEE 519 harmonic detector (#45) on the array simulator: its
//! power and decision lane runs equal `recant_workloads::harmonic::detect`
//! bit for bit on the test waveforms (through the array's own FFT), on
//! pseudo-random spectra and on the extremes (P_h = 2^31, where the signed
//! high product needs its correction; no fundamental) at every IEEE 519
//! class; each run reverses to its initial state with the forward
//! activity and leaves no temporary set; a run that does is refused; and
//! the runs' activity, so their price, is the same on every spectrum.
//!
//! Pseudo-random spectra come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), component = top 16 bits.

use recant_engine::apps_grid_harmonic::{self as det, HARMONICS, clean};
use recant_engine::apps_vib::reverses;
use recant_engine::cases;
use recant_engine::kernels::harmonic::{FLAGS, decide_lane, decide_ops};
use recant_engine::kernels::lanes::{self, Lane, TAPS};
use recant_engine::kernels::requant::OUT;
use recant_engine::op::{Op, Reg};
use recant_workloads::fft::{Cq15, fft_q15};
use recant_workloads::harmonic::{self, IEEE519, TEST_WAVEFORMS};

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

fn check(spec: &[Cq15], class: usize) -> det::Detector {
    let lim = &IEEE519[class];
    let d = det::run(spec, lim).expect("the detector");
    assert_eq!(d.detection, harmonic::detect(spec, 1, HARMONICS, lim));
    assert_eq!(d.runs.len(), 2);
    let (p, f) = (&d.runs[0], &d.runs[1]);
    assert_eq!(p.out.len(), HARMONICS);
    let powers: Vec<u32> = p.out.iter().map(|&v| v as u32).collect();
    assert_eq!(powers, d.detection.powers);
    assert_eq!(f.out, vec![d.detection.flags() as i32]);
    for t in &d.runs {
        assert!(reverses(&t.run) && clean(&t.run), "{class}");
    }
    d
}

#[test]
fn test_waveforms_match_the_golden_through_the_arrays_fft() {
    let vs = det::verdicts().expect("verdicts");
    assert_eq!(vs.len(), 2 * TEST_WAVEFORMS.len());
    let flags: Vec<u32> = vs.iter().map(|v| v.detector.detection.flags()).collect();
    // (V ≤ 1 kV, 1 kV < V ≤ 69 kV) per waveform: bit 0 THD, bit h harmonic h.
    let want = [0, 0, 1 << 5, 1 << 5 | 1, 0, 1 << 5 | 1, 1 << 5 | 1];
    assert_eq!(flags[..want.len()], want);
    assert_eq!(flags[7], 1 << 3 | 1 << 5 | 1 << 7 | 1);
    for v in &vs {
        let (_, parts) = TEST_WAVEFORMS
            .iter()
            .find(|w| w.0 == v.waveform)
            .expect("w");
        let x = harmonic::real_input(&harmonic::waveform(parts, 64));
        let spec = fft_q15(&x);
        let class = IEEE519.iter().position(|l| *l == v.limits).expect("class");
        assert_eq!(check(&spec, class).detection, v.detector.detection);
    }
}

#[test]
fn random_and_extreme_spectra_match_the_golden_at_every_class() {
    let mut g = Lcg(45);
    let mut specs: Vec<Vec<Cq15>> = (0..6)
        .map(|k| {
            (0..64)
                .map(|_| Cq15 {
                    re: g.next_i16() >> (k * 2),
                    im: g.next_i16() >> (k * 2),
                })
                .collect()
        })
        .collect();
    let min = Cq15 {
        re: i16::MIN,
        im: i16::MIN,
    };
    specs.push(vec![min; 64]);
    let mut weak = vec![Cq15::default(); 64];
    weak[1] = Cq15 { re: 1, im: 0 };
    weak[7] = min;
    specs.push(weak.clone());
    weak[1] = Cq15::default();
    specs.push(weak);
    let mut trips = 0;
    for s in &specs {
        for class in 0..IEEE519.len() {
            trips += check(s, class).detection.flags().count_ones();
        }
    }
    // The extremes: P_h = 2^31 everywhere trips every bit at every class.
    let d = check(&specs[6], 3).detection;
    assert_eq!((d.individual, d.thd), (0x7fc, true));
    assert!(trips > 40, "{trips}");
}

#[test]
fn the_priced_detector_reads_the_fft_stages_output() {
    let cs = cases::all().expect("cases");
    let d = det::priced(&cs).expect("priced");
    let spec = fft_q15(&cases::baseline_fft_input());
    assert_eq!(
        d.detection,
        harmonic::detect(&spec, 1, HARMONICS, &IEEE519[det::CLASS])
    );
    // Straight-line runs: the same activity on any spectrum.
    let other = check(&vec![Cq15 { re: -7, im: 3 }; 64], det::CLASS);
    for (a, b) in d.runs.iter().zip(&other.runs) {
        assert_eq!(a.run.engine.counters(), b.run.engine.counters());
    }
    assert_eq!(d.cycles(), other.cycles());
}

#[test]
fn a_run_that_leaves_a_temporary_set_is_not_clean() {
    let t = Reg::r(9);
    let dirty = Lane {
        taps: vec![5],
        ops: vec![Op::Xor { d: t, s: TAPS[0] }, Op::Xor { d: OUT, s: t }],
        registers: Vec::new(),
    };
    let (out, run) = lanes::run(&[dirty]).expect("run");
    assert_eq!(out, vec![5]);
    assert!(reverses(&run) && !clean(&run));
}

#[test]
fn the_decision_is_uncomputed_and_bounded() {
    let ops = decide_ops(HARMONICS);
    // Compute, copy, uncompute: the copy is the middle operation.
    assert_eq!(ops.len() % 2, 1);
    assert_eq!(ops[ops.len() / 2], Op::Xor { d: OUT, s: FLAGS });
    for (a, b) in ops.iter().zip(ops.iter().rev()) {
        assert_eq!(*b, a.inverse(), "{a:?}");
    }
    assert!(ops.iter().all(|o| o.check().is_ok()));
    let lim = &IEEE519[0];
    assert!(decide_lane(&[1], lim).is_err());
    assert!(decide_lane(&[1; 11], lim).is_err());
    assert!(decide_lane(&[1; 10], lim).is_ok());
}
