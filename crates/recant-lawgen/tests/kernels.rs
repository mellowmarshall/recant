#![doc = "Coverage of the public kernel generator, independent of the compiler harness."]

use recant_lawgen::kernels::{Case, Stop, generate};
use std::collections::BTreeSet;

#[test]
fn deterministic_corpus_keeps_success_and_each_failure_boundary() {
    let suite = generate();
    assert_eq!(suite, generate());
    let mut builds = BTreeSet::new();
    let mut counts = [0usize; 5];
    for kernel in suite {
        assert!(builds.insert((kernel.source, kernel.memory_words)));
        let mut inputs = BTreeSet::new();
        for Case { start, expected } in kernel.cases {
            assert!(inputs.insert(start.clone()));
            let index = match expected {
                Ok(end) => {
                    assert_eq!(start.len(), end.len());
                    0
                }
                Err(Stop::Memory) => 1,
                Err(Stop::Array) => 2,
                Err(Stop::Frame) => 3,
                Err(Stop::Ancilla) => 4,
            };
            counts[index] += 1;
        }
    }
    assert_eq!(builds.len(), 13);
    assert_eq!(counts, [121, 12, 12, 1, 5]);
}

#[test]
fn wide_updates_include_cross_word_carry_borrow_and_full_wraparound() {
    let suite = generate();
    let check = |op: &str, x: [u32; 2], result: [u32; 2]| {
        let kernel = suite.iter().find(|k| k.source.contains(op)).unwrap();
        let with_one = |[lo, hi]: [u32; 2]| vec![lo, hi, 1, 0];
        assert!(kernel.cases.contains(&Case {
            start: with_one(x),
            expected: Ok(with_one(result)),
        }));
    };
    check("x += y", [u32::MAX, 0], [0, 1]);
    check("x -= y", [0, 1], [u32::MAX, 0]);
    check("x += y", [u32::MAX; 2], [0; 2]);
    check("x -= y", [0; 2], [u32::MAX; 2]);
}
