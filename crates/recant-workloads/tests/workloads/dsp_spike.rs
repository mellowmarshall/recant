//! Spike sorter checks: the crossing and the alignment point against a
//! search written from the definition, the edges of the alignment range,
//! the threshold itself, the tie rules, the distance bound reached with each
//! sign, the classes of noisy templates, the seizure band energy against a
//! sum over `d4_forward_int_inplace` written out level by level, and the
//! refused shapes.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use recant_workloads::spike::{self, Shape, Spike};
use recant_workloads::wavelet;

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

const SHAPE: Shape = Shape {
    w: 8,
    pre: 2,
    span: 4,
};

fn templates() -> Vec<Vec<i16>> {
    vec![
        vec![-1500, -7000, -20000, -9000, 4000, 7000, 4000, 1000],
        vec![-500, -3500, -11000, -8000, -3000, 1500, 2500, 1000],
        vec![-3000, -9000, -14000, -12000, -6000, 5000, 10000, 6000],
    ]
}

/// The spike of one window from the definition: every index is tried.
fn reference(x: &[i16], thr: i32, t: &[Vec<i16>], s: Shape) -> Option<Spike> {
    let hi = x.len() - s.w + s.pre;
    let cross = (0..x.len()).find(|&i| i >= s.pre && i <= hi && i32::from(x[i]) < thr)?;
    let span: Vec<usize> = (0..x.len())
        .filter(|&i| i >= cross && i < cross + s.span && i <= hi)
        .collect();
    let low = span.iter().map(|&i| x[i]).min()?;
    let align = *span.iter().find(|&&i| x[i] == low)?;
    let d: Vec<i128> = t
        .iter()
        .map(|tk| {
            (0..s.w)
                .map(|k| {
                    let v = i128::from(x[align - s.pre + k]) - i128::from(tk[k]);
                    v * v
                })
                .sum()
        })
        .collect();
    let best = *d.iter().min()?;
    let class = d.iter().position(|&v| v == best)?;
    Some(Spike {
        align,
        class,
        dist: u64::try_from(best).expect("fits"),
    })
}

fn place(n: usize, snippet: &[i16], align: usize) -> Vec<i16> {
    let mut x = vec![0i16; n];
    x[align - SHAPE.pre..align - SHAPE.pre + SHAPE.w].copy_from_slice(snippet);
    x
}

#[test]
fn spikes_match_the_definition() {
    let mut g = Lcg(2180);
    let t = templates();
    for k in 0..2000 {
        let x: Vec<i16> = (0..32).map(|_| g.next_i16() >> (k % 4)).collect();
        let thr = -8000 * (k % 3);
        assert_eq!(
            spike::sort(&x, thr, &t, SHAPE),
            reference(&x, thr, &t, SHAPE),
            "{x:?}"
        );
    }
}

#[test]
fn each_template_is_its_own_class() {
    let t = templates();
    for (k, tk) in t.iter().enumerate() {
        let x = place(32, tk, 12);
        let got = spike::sort(&x, -8000, &t, SHAPE).expect("a spike");
        assert_eq!(
            got,
            Spike {
                align: 12,
                class: k,
                dist: 0
            }
        );
    }
}

#[test]
fn the_alignment_range_ends_where_a_snippet_still_fits() {
    let t = templates();
    for align in [2, 26] {
        let x = place(32, &t[0], align);
        assert_eq!(
            spike::sort(&x, -8000, &t, SHAPE).map(|s| s.align),
            Some(align)
        );
    }
    let mut x = vec![0i16; 32];
    x[1] = -20000;
    x[27] = -20000;
    assert_eq!(spike::crossing(&x, -8000, SHAPE), None);
    x[0] = -30000;
    x[31] = -30000;
    assert_eq!(spike::sort(&x, -8000, &t, SHAPE), None);
    x[26] = -9000;
    let got = spike::sort(&x, -8000, &t, SHAPE).expect("a spike");
    assert_eq!(got.align, 26, "the span is cut at N - W + P");
}

#[test]
fn the_threshold_itself_is_not_a_crossing() {
    let mut x = vec![0i16; 32];
    x[10] = -8000;
    assert_eq!(spike::crossing(&x, -8000, SHAPE), None);
    x[10] = -8001;
    assert_eq!(spike::crossing(&x, -8000, SHAPE), Some(10));
}

#[test]
fn ties_give_the_first_index_and_the_smallest_class() {
    let mut x = vec![0i16; 32];
    x[9] = -9000;
    x[10] = -12000;
    x[11] = -12000;
    assert_eq!(spike::crossing(&x, -8000, SHAPE), Some(9));
    assert_eq!(spike::align(&x, 9, SHAPE), 10);
    let t = templates();
    let mid: Vec<i16> = t[0].iter().zip(&t[1]).map(|(&a, &b)| (a + b) / 2).collect();
    let d = spike::distances(&mid, &t);
    assert_eq!(d[0], d[1]);
    assert!(d[2] > d[0]);
    assert_eq!(spike::nearest(&d), 0);
    assert_eq!(spike::nearest(&[7, 3, 3]), 1);
}

#[test]
fn the_distance_bound_is_reached_with_each_sign() {
    let bound = 8 * 65535u64 * 65535;
    let lo = vec![i16::MIN; 8];
    let hi = vec![i16::MAX; 8];
    assert_eq!(spike::distances(&lo, &[hi.clone(), lo.clone()]), [bound, 0]);
    assert_eq!(spike::distances(&hi, &[lo.clone(), hi.clone()]), [bound, 0]);
}

/// The detail energy written out: level `l` of the lifting on `y[k 2^l]`.
fn energy(x: &[i16], levels: usize, first: usize) -> u64 {
    let mut y: Vec<i32> = x.iter().map(|&v| i32::from(v)).collect();
    let mut e = 0u64;
    for l in 0..levels {
        let stride = 1usize << l;
        let mut a: Vec<i32> = (0..y.len() / stride).map(|k| y[k * stride]).collect();
        wavelet::d4_forward_int_inplace(&mut a);
        for (k, v) in a.iter().enumerate() {
            y[k * stride] = *v;
            if k % 2 == 1 && l >= first {
                e += (i64::from(*v) * i64::from(*v)) as u64;
            }
        }
    }
    e
}

#[test]
fn detail_energy_matches_the_lifting_level_by_level() {
    let mut g = Lcg(2181);
    for k in 0..200 {
        let x: Vec<i16> = (0..32).map(|_| g.next_i16() >> (k % 3)).collect();
        for (levels, first) in [(3, 1), (3, 0), (2, 1), (1, 0)] {
            assert_eq!(
                spike::detail_energy(&x, levels, first),
                energy(&x, levels, first)
            );
        }
    }
    for fill in [i16::MIN, i16::MAX] {
        let x: Vec<i16> = (0..32).map(|n| if n % 2 == 0 { fill } else { 0 }).collect();
        assert_eq!(spike::detail_energy(&x, 3, 1), energy(&x, 3, 1));
        let y = spike::d4_levels(&x, 3);
        assert!(y.iter().all(|v| v.unsigned_abs() < 1 << 24));
    }
}

#[test]
#[should_panic(expected = "P < W")]
fn a_snippet_longer_than_the_window_is_refused() {
    spike::crossing(
        &[0; 4],
        -1,
        Shape {
            w: 5,
            pre: 0,
            span: 1,
        },
    );
}

#[test]
#[should_panic(expected = "N a multiple of 2^L")]
fn four_levels_are_refused() {
    spike::detail_energy(&[0; 32], 4, 1);
}
