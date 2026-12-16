//! Delay-and-sum checks: the beams and powers against an `i128` sum written
//! from the definition, the steering table of four sensors, a plane wave
//! that peaks at its own beam for each steering delay, the overflow bound
//! reached exactly, the tie rule, and the refused shapes and delays.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use recant_workloads::beamform;

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

/// The power of each beam from the definition, in `i128`.
fn reference(x: &[Vec<i16>], delays: &[Vec<usize>]) -> Vec<i128> {
    let n = x[0].len();
    delays
        .iter()
        .map(|row| {
            (0..n)
                .map(|t| {
                    let y: i128 = (0..x.len())
                        .filter(|&m| t >= row[m])
                        .map(|m| i128::from(x[m][t - row[m]]))
                        .sum();
                    y * y
                })
                .sum()
        })
        .collect()
}

/// A plane wave of broadband noise that reaches sensor `m` `m · s` samples
/// after sensor 0, with no zero samples in any window.
fn plane_wave(m: usize, n: usize, s: isize, seed: u32) -> Vec<Vec<i16>> {
    let mut g = Lcg(seed);
    let pad = (m - 1) * s.unsigned_abs();
    let src: Vec<i16> = (0..n + 2 * pad).map(|_| g.next_i16() >> 2).collect();
    (0..m as isize)
        .map(|k| {
            let start = pad as isize - k * s;
            (0..n as isize).map(|t| src[(start + t) as usize]).collect()
        })
        .collect()
}

#[test]
fn powers_match_the_definition() {
    let mut g = Lcg(2176);
    for (m, n, s) in [(4, 32, 4), (1, 1, 0), (3, 7, 2), (2, 16, 7)] {
        let x: Vec<Vec<i16>> = (0..m)
            .map(|_| (0..n).map(|_| g.next_i16()).collect())
            .collect();
        let delays = beamform::steering(m, s);
        let p = beamform::powers(&beamform::beams(&x, &delays));
        let want: Vec<u64> = reference(&x, &delays)
            .into_iter()
            .map(|v| u64::try_from(v).expect("fits"))
            .collect();
        assert_eq!(p, want, "({m}, {n}, {s})");
    }
}

#[test]
fn steering_table_of_four_sensors() {
    let t = beamform::steering(4, 4);
    assert_eq!(t.len(), 9);
    assert_eq!(t[0], [0, 4, 8, 12]);
    assert_eq!(t[3], [0, 1, 2, 3]);
    assert_eq!(t[4], [0, 0, 0, 0]);
    assert_eq!(t[5], [3, 2, 1, 0]);
    assert_eq!(t[8], [12, 8, 4, 0]);
}

#[test]
fn a_plane_wave_peaks_at_its_beam() {
    for s in -4..=4 {
        let x = plane_wave(4, 32, s, (7 + s) as u32);
        let p = beamform::powers(&beamform::beams(&x, &beamform::steering(4, 4)));
        assert_eq!(beamform::peak(&p), (s + 4) as usize, "s = {s}: {p:?}");
    }
}

#[test]
fn the_overflow_bound_is_reached_and_fits() {
    let x = vec![vec![i16::MIN; 32]; 4];
    let delays = beamform::steering(4, 4);
    let y = beamform::beams(&x, &delays);
    assert!(y[4].iter().all(|&v| v == -(1 << 17)));
    let p = beamform::powers(&y);
    assert_eq!(p[4], 1 << 39);
    assert!(p.iter().all(|&v| v <= 1 << 39));
    assert_eq!(beamform::peak(&p), 4);
}

#[test]
fn a_tie_gives_the_smallest_index() {
    assert_eq!(beamform::peak(&[5, 9, 9, 1]), 1);
    assert_eq!(beamform::peak(&[0, 0, 0]), 0);
    assert_eq!(beamform::peak(&[3, 2, 3]), 0);
    let zero = vec![vec![0i16; 32]; 4];
    let p = beamform::powers(&beamform::beams(&zero, &beamform::steering(4, 4)));
    assert_eq!((p, beamform::peak(&[0; 9])), (vec![0; 9], 0));
}

#[test]
#[should_panic(expected = "each below N")]
fn a_delay_of_n_is_refused() {
    let x = vec![vec![1i16; 4]; 2];
    beamform::beams(&x, &[vec![0, 4]]);
}

#[test]
#[should_panic(expected = "M * N < 2^15")]
fn a_window_of_2_pow_15_words_is_refused() {
    let x = vec![vec![1i16; 1 << 14]; 2];
    beamform::beams(&x, &[vec![0, 0]]);
}

#[test]
#[should_panic(expected = "one length")]
fn windows_of_two_lengths_are_refused() {
    beamform::beams(&[vec![1, 2], vec![3]], &[vec![0, 0]]);
}
