//! Huffman construction: canonical codes against the worked example of RFC
//! 1951 §3.2.2; length-limited code lengths against an exhaustive search for
//! the optimum (small alphabets), against the unlimited Huffman cost where
//! the limit does not bind, and the documented tie and padding rules.

use recant_workloads::huffman::{canonical_codes, limited_lengths};

/// RFC 1951 §3.2.2: lengths (3, 3, 3, 3, 3, 2, 4, 4) for A..H give the codes
/// 010, 011, 100, 101, 110, 00, 1110, 1111.
#[test]
fn rfc1951_canonical_example() {
    let codes = canonical_codes(&[3, 3, 3, 3, 3, 2, 4, 4]);
    assert_eq!(
        codes,
        [0b010, 0b011, 0b100, 0b101, 0b110, 0b00, 0b1110, 0b1111]
    );
    assert_eq!(canonical_codes(&[0, 1, 0, 1]), [0, 0, 0, 1]);
}

/// Σ f·len.
fn cost(freqs: &[u32], lengths: &[u8]) -> u64 {
    freqs
        .iter()
        .zip(lengths)
        .map(|(&f, &l)| u64::from(f) * u64::from(l))
        .sum()
}

/// Kraft sum in units of 2^−limit.
fn kraft(lengths: &[u8], limit: u8) -> u64 {
    lengths
        .iter()
        .filter(|&&l| l > 0)
        .map(|&l| 1u64 << (limit - l))
        .sum()
}

/// The cheapest prefix code with lengths ≤ `limit`, by trying every
/// non-decreasing length sequence for the frequencies sorted descending
/// (an optimal code can always be put in that form).
fn brute_force(freqs: &[u32], limit: u8) -> u64 {
    let mut f: Vec<u32> = freqs.iter().copied().filter(|&x| x > 0).collect();
    f.sort_unstable_by(|a, b| b.cmp(a));
    fn go(f: &[u32], i: usize, min_len: u8, limit: u8, kraft: u64, acc: u64, best: &mut u64) {
        if i == f.len() {
            if kraft <= 1 << limit {
                *best = (*best).min(acc);
            }
            return;
        }
        for l in min_len..=limit {
            let k = kraft + (1 << (limit - l));
            if k <= 1 << limit {
                go(
                    f,
                    i + 1,
                    l,
                    limit,
                    k,
                    acc + u64::from(f[i]) * u64::from(l),
                    best,
                );
            }
        }
    }
    let mut best = u64::MAX;
    go(&f, 0, 1, limit, 0, 0, &mut best);
    best
}

/// The unlimited Huffman cost: the sum of the weights of the merged nodes.
fn huffman_cost(freqs: &[u32]) -> u64 {
    let mut w: Vec<u64> = freqs
        .iter()
        .filter(|&&x| x > 0)
        .map(|&x| x.into())
        .collect();
    let mut total = 0;
    while w.len() > 1 {
        w.sort_unstable();
        let s = w[0] + w[1];
        total += s;
        w.splice(0..2, [s]);
    }
    total
}

/// Pseudo-random frequency sets in 0..50, so some are zero (Numerical
/// Recipes LCG, seed 82, top byte mod 50).
fn freq_sets(n: usize, sets: usize) -> Vec<Vec<u32>> {
    let mut s: u32 = 82;
    (0..sets)
        .map(|_| {
            (0..n)
                .map(|_| {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (s >> 24) % 50
                })
                .collect()
        })
        .collect()
}

/// The first n Fibonacci numbers: their unlimited Huffman code has depth
/// n − 1.
fn fibonacci(n: usize) -> Vec<u32> {
    let mut fib = vec![1u32, 1];
    while fib.len() < n {
        fib.push(fib[fib.len() - 1] + fib[fib.len() - 2]);
    }
    fib
}

/// Small alphabets with tight limits: the lengths form a complete code
/// within the limit, unused symbols get 0, and the cost equals the
/// exhaustive optimum.
#[test]
fn optimal_under_the_limit() {
    for (n, limit) in [(6, 3), (9, 4), (12, 4), (12, 5), (16, 6)] {
        let mut sets = freq_sets(n, 20);
        sets.push(fibonacci(n));
        for freqs in sets {
            let used = freqs.iter().filter(|&&f| f > 0).count();
            if used < 3 || used > 1 << limit {
                continue;
            }
            let l = limited_lengths(&freqs, limit);
            assert!(l.iter().all(|&x| x <= limit), "{freqs:?} {l:?}");
            assert!(freqs.iter().zip(&l).all(|(&f, &x)| (f == 0) == (x == 0)));
            assert_eq!(kraft(&l, limit), 1 << limit, "complete: {freqs:?} {l:?}");
            assert_eq!(
                cost(&freqs, &l),
                brute_force(&freqs, limit),
                "{freqs:?} {l:?}"
            );
        }
    }
}

/// Where the limit does not bind, the cost is the unlimited Huffman cost;
/// where it binds (Fibonacci weights over 20 symbols want depth 19), every
/// length is at most 15 and the code is complete.
#[test]
fn matches_huffman_when_unconstrained() {
    for freqs in freq_sets(286, 10) {
        let l = limited_lengths(&freqs, 15);
        assert_eq!(kraft(&l, 15), 1 << 15);
        assert_eq!(cost(&freqs, &l), huffman_cost(&freqs), "{freqs:?}");
    }
    let fib = fibonacci(20);
    let unlimited = limited_lengths(&fib, 19);
    assert_eq!(*unlimited.iter().max().unwrap(), 19);
    assert_eq!(cost(&fib, &unlimited), huffman_cost(&fib));
    let l = limited_lengths(&fib, 15);
    assert_eq!(*l.iter().max().unwrap(), 15);
    assert_eq!(kraft(&l, 15), 1 << 15);
    assert!(cost(&fib, &l) > huffman_cost(&fib));
    let l7 = limited_lengths(&fib[..19], 7);
    assert_eq!(*l7.iter().max().unwrap(), 7);
    assert_eq!(kraft(&l7, 7), 1 << 7);
}

/// The tie rule, worked by hand from the module docs: five equal weights
/// with limit 3. List 1 is a0..a4; list 2 adds the packages {a0 a1}, {a2 a3}
/// (weight 2; a4 is dropped); list 3 adds {a0 a1}, {a2 a3}, {a4 {a0 a1}}
/// (weights 2, 2, 3). The first 8 items are a0..a4 and those three
/// packages, so a0 and a1 get 3 bits and a2, a3, a4 get 2. The same holds
/// at limit 15.
#[test]
fn tie_rule_worked_example() {
    assert_eq!(limited_lengths(&[1; 5], 3), [3, 3, 2, 2, 2]);
    assert_eq!(limited_lengths(&[1; 5], 15), [3, 3, 2, 2, 2]);
    assert_eq!(limited_lengths(&[5, 1, 1, 0, 1, 1], 15), [1, 3, 3, 0, 3, 3]);
}

/// Fewer than two used symbols: the lowest-numbered unused symbols are added
/// until two are used, all with length 1.
#[test]
fn padding_rule() {
    assert_eq!(limited_lengths(&[0, 0, 0], 15), [1, 1, 0]);
    assert_eq!(limited_lengths(&[0, 0, 9, 0], 15), [1, 0, 1, 0]);
    assert_eq!(limited_lengths(&[4, 0, 0], 7), [1, 1, 0]);
    assert_eq!(limited_lengths(&[0, 3, 0, 7], 7), [0, 1, 0, 1]);
}
