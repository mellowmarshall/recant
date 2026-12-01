//! The IEEE 519 harmonic detector (#45) against independent definitions:
//! the powers against `i64` squares, every limit comparison against exact
//! rationals in `u128`, the test waveforms' verdicts per bus-voltage class
//! as IEEE 519-2014 Table 1 gives them, and an f64 oracle: the f64 FFT of
//! the same samples, whose THD and individual ratios decide the same way
//! wherever they are not within the Q15 FFT's error bound of a limit.
//!
//! Pseudo-random spectra come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), component = top 16 bits.

use recant_workloads::fft::{self, C64, Cq15};
use recant_workloads::harmonic::{
    self, Detection, FUNDAMENTAL, IEEE519, Limits, MAX_H, Ratio, TEST_WAVEFORMS,
};

const N: usize = 64;
const H: usize = 10;

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

fn spectrum_of(name: &str) -> Vec<Cq15> {
    let (_, parts) = TEST_WAVEFORMS
        .iter()
        .find(|w| w.0 == name)
        .expect("waveform");
    let x = harmonic::waveform(parts, N);
    fft::fft_q15(&harmonic::real_input(&x))
}

/// The bits of `hs` plus bit 0 when `thd`.
fn flags(hs: &[usize], thd: bool) -> u32 {
    hs.iter().fold(u32::from(thd), |f, &h| f | 1 << h)
}

#[test]
fn powers_are_exact_squares_up_to_two_to_the_31() {
    let mut g = Lcg(45);
    let mut edges = vec![(i16::MIN, i16::MIN), (i16::MAX, i16::MIN), (0, 0), (-1, 1)];
    edges.extend((0..2000).map(|_| (g.next_i16(), g.next_i16())));
    for (re, im) in edges {
        let want = i64::from(re).pow(2) + i64::from(im).pow(2);
        assert_eq!(i64::from(harmonic::power(Cq15 { re, im })), want);
    }
    assert_eq!(
        harmonic::power(Cq15 {
            re: i16::MIN,
            im: i16::MIN
        }),
        1 << 31
    );
}

#[test]
fn the_limits_are_ieee_519_table_1_squared() {
    let pct = |r: Ratio| 100.0 * (f64::from(r.num) / f64::from(r.den)).sqrt();
    let want = [(5.0, 8.0), (3.0, 5.0), (1.5, 2.5), (1.0, 1.5)];
    for (l, (i, t)) in IEEE519.iter().zip(want) {
        assert!((pct(l.individual) - i).abs() < 1e-12, "{}", l.class);
        assert!((pct(l.thd) - t).abs() < 1e-12, "{}", l.class);
    }
}

#[test]
fn every_comparison_is_the_exact_rational_one() {
    let mut g = Lcg(519);
    for _ in 0..300 {
        let spec: Vec<Cq15> = (0..N)
            .map(|_| Cq15 {
                re: g.next_i16() >> (g.next_i16() as u16 % 12),
                im: g.next_i16() >> (g.next_i16() as u16 % 12),
            })
            .collect();
        for lim in &IEEE519 {
            let d = harmonic::detect(&spec, 1, H, lim);
            let p1 = u128::from(d.powers[0]);
            let over = |p: u128, r: Ratio| u128::from(r.den) * p > u128::from(r.num) * p1;
            let sum: u128 = d.powers[1..].iter().map(|&p| u128::from(p)).sum();
            assert_eq!(u128::from(d.harmonic_power), sum);
            assert_eq!(d.thd, over(sum, lim.thd));
            for h in 2..=H {
                let p = u128::from(d.powers[h - 1]);
                assert_eq!(d.individual >> h & 1 == 1, over(p, lim.individual));
            }
            assert_eq!(d.flags() & 2, 0);
            assert_eq!(d.individual & 3, 0);
        }
    }
}

#[test]
fn the_extremes_fit_their_words() {
    let full = vec![
        Cq15 {
            re: i16::MIN,
            im: i16::MIN
        };
        N
    ];
    let d = harmonic::detect(&full, 1, MAX_H, &IEEE519[3]);
    assert_eq!(d.harmonic_power, (MAX_H as u64 - 1) << 31);
    // Equal powers: every harmonic and the THD trip every class.
    assert_eq!(d.individual, !3, "bits 2..=31");
    assert!(d.thd);
    // No fundamental: any harmonic power trips.
    let mut x = vec![Cq15::default(); N];
    x[3] = Cq15 { re: 1, im: 0 };
    let d = harmonic::detect(&x, 1, H, &IEEE519[0]);
    assert_eq!(d.flags(), flags(&[3], true));
    let d = harmonic::detect(&vec![Cq15::default(); N], 1, H, &IEEE519[0]);
    assert_eq!(d.flags(), 0);
}

#[test]
fn harmonics_follow_the_fundamental_bin() {
    let x = harmonic::waveform(TEST_WAVEFORMS[1].1, N / 2);
    // Two cycles in a 64-sample window: the fundamental in bin 2.
    let two: Vec<i16> = x.iter().chain(&x).copied().collect();
    let s = fft::fft_q15(&harmonic::real_input(&two));
    let d = harmonic::detect(&s, 2, 7, &IEEE519[0]);
    assert_eq!(d.flags(), flags(&[5], false));
}

/// The verdicts of IEEE 519-2014 Table 1 on the test waveforms: (name,
/// flags at V ≤ 1 kV, flags at 1 kV < V ≤ 69 kV).
#[test]
fn test_waveforms_trip_the_classes_they_exceed() {
    let want = [
        ("clean", flags(&[], false), flags(&[], false)),
        ("5th 6 %", flags(&[5], false), flags(&[5], true)),
        (
            "3rd 2.5 %, 5th 4 %, 7th 2.5 %",
            flags(&[], false),
            flags(&[5], true),
        ),
        (
            "3rd 4 %, 5th 6 %, 7th 4 %, 9th 0.5 %",
            flags(&[5], true),
            flags(&[3, 5, 7], true),
        ),
    ];
    assert_eq!(want.len(), TEST_WAVEFORMS.len());
    for (name, lv, mv) in want {
        let s = spectrum_of(name);
        let d: Vec<Detection> = IEEE519[..2]
            .iter()
            .map(|l| harmonic::detect(&s, 1, H, l))
            .collect();
        assert_eq!((d[0].flags(), d[1].flags()), (lv, mv), "{name}");
        // The fundamental's bin holds half its amplitude (a real cosine).
        let a1 = f64::from(d[0].powers[0]).sqrt();
        assert!(
            (a1 - f64::from(FUNDAMENTAL) / 2.0).abs() < 4.0,
            "{name} {a1}"
        );
    }
}

/// The f64 oracle: the f64 FFT of the same samples. Each ratio's integer
/// decision equals the f64 one unless the f64 magnitude is within the Q15
/// FFT's error bound (in magnitude) of the limit.
#[test]
fn the_f64_oracle_decides_the_same_away_from_each_limit() {
    let bound = fft::q15_error_bound(N, 32767.0) + 1.0;
    let mut decided = 0;
    for (name, parts) in TEST_WAVEFORMS {
        let x = harmonic::waveform(parts, N);
        let s = fft::fft_q15(&harmonic::real_input(&x));
        let xf: Vec<C64> = x.iter().map(|&v| C64::new(f64::from(v), 0.0)).collect();
        // Scaled by 1/N, as the Q15 FFT is.
        let mag: Vec<f64> = fft::fft_f64(&xf)
            .iter()
            .map(|c| c.scale(1.0 / N as f64).abs())
            .collect();
        for lim in &IEEE519 {
            let d = harmonic::detect(&s, 1, H, lim);
            let r = |q: Ratio| (f64::from(q.num) / f64::from(q.den)).sqrt();
            // The error of m less the limit's: m's bound plus r × m_1's
            // (a root sum of squares of H − 1 bounded terms for the THD).
            let check = |m: f64, limit: f64, terms: f64, got: bool, what: &str| -> usize {
                if (m - limit).abs() > bound * (terms + r_max(lim)) {
                    assert_eq!(got, m > limit, "{name} {} {what}", lim.class);
                    1
                } else {
                    0
                }
            };
            for h in 2..=H {
                let got = d.individual >> h & 1 == 1;
                let lim_m = r(lim.individual) * mag[1];
                decided += check(mag[h], lim_m, 1.0, got, &format!("h{h}"));
            }
            let thd = mag[2..=H].iter().map(|m| m * m).sum::<f64>().sqrt();
            let terms = ((H - 1) as f64).sqrt();
            decided += check(thd, r(lim.thd) * mag[1], terms, d.thd, "THD");
            // Every power is the f64 one within the bound.
            for (h, &p) in d.powers.iter().enumerate() {
                let m = f64::from(p).sqrt();
                assert!((m - mag[h + 1]).abs() <= bound, "{name} h{} {m}", h + 1);
            }
        }
    }
    let all = TEST_WAVEFORMS.len() * IEEE519.len() * H;
    println!("f64 oracle: {decided} of {all} decisions away from their limits");
    assert_eq!(decided, all);
}

fn r_max(l: &Limits) -> f64 {
    let r = |q: Ratio| (f64::from(q.num) / f64::from(q.den)).sqrt();
    r(l.individual).max(r(l.thd))
}
