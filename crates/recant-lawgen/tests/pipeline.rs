//! Independent checks of the generated witnesses before assembly or lowering.

use recant_lawgen::pipeline::{Pair, bundles, restarts, symmetry};

#[test]
fn generated_pairs_have_the_claimed_dependencies() {
    let cases = bundles();
    assert_eq!(cases, bundles());
    assert_eq!(cases.len(), 7);
    let mut seen = Vec::new();
    for (kind, source) in cases {
        let words: Vec<_> = source.lines().filter(|s| !s.starts_with('.')).collect();
        let [a, b, "HALT"] = words[..] else {
            panic!("{source}")
        };
        let args = |s: &str| {
            s.split_once(' ')
                .unwrap()
                .1
                .split(", ")
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let (x, y) = (args(a), args(b));
        let expected = if a.starts_with("BNZ ") {
            Pair::Branch
        } else if x[1].starts_with('[') && y[1].starts_with('[') {
            assert_ne!(x[1], y[1]);
            Pair::Memory
        } else if x[0] == y[0] {
            Pair::Waw
        } else if x[0] == y[1] {
            Pair::Raw
        } else if x[1] == y[0] {
            Pair::War
        } else {
            Pair::Independent
        };
        assert_eq!(kind, expected, "{source}");
        seen.push(kind);
    }
    assert_eq!(
        seen,
        [
            Pair::Independent,
            Pair::Independent,
            Pair::Raw,
            Pair::War,
            Pair::Waw,
            Pair::Memory,
            Pair::Branch
        ]
    );
}

#[test]
fn restart_cases_cover_both_ownership_states_and_peak_zero() {
    let cases = restarts();
    assert_eq!(cases, restarts());
    assert_eq!(cases.len(), 6);
    for (pair, value) in cases
        .as_chunks::<2>()
        .0
        .iter()
        .zip([0, 0x8000_0001, u32::MAX])
    {
        assert!(!pair[0].release && pair[1].release);
        for case in pair {
            assert_eq!(case.value, value);
            assert_eq!(case.parked, "x z\nprocedure main\n  park x; parkz z\n");
            assert_eq!(case.worker.matches("ADDI r1, 1\n").count(), 32);
        }
    }
}

#[test]
fn inverse_bank_update_restores_every_generated_store() {
    let suite = symmetry();
    assert_eq!(suite, symmetry());
    assert_eq!(suite.len(), 2);
    for kernel in suite {
        assert_eq!(kernel.cases.len(), 3);
        for case in kernel.cases {
            let mut words = case.expected.unwrap();
            let at = 5 + words[4] as usize;
            if kernel.source.contains("a <=> m[idx]") {
                words.swap(0, at);
            } else {
                assert!(kernel.source.contains("a ^= m[idx]"));
                let old = words[at];
                words[0] ^= old;
            }
            let key = words[3];
            words[2] ^= key;
            words[0] = words[0].wrapping_sub(words[1]);
            assert_eq!(words, case.start);
        }
    }
}
