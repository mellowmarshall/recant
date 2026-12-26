//! Executable pipeline laws. Pairing cases and idle workers are PISA-T
//! programs with emulator expectations. The parked and symmetry kernels
//! take Recant source and flat stores as in [`super::kernels`].

use super::kernels::{Case, Kernel};

/// The reason the first two words can or cannot share a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pair {
    /// Disjoint writes and at most one memory port.
    Independent,
    /// The second reads the first result.
    Raw,
    /// The first reads the second destination.
    War,
    /// Both write one register.
    Waw,
    /// Two accesses to different addresses still require two slots.
    Memory,
    /// Even a non-taken branch must issue alone.
    Branch,
}

/// Each program retires exactly the two candidate words in both directions.
pub fn bundles() -> Vec<(Pair, String)> {
    let setup = ".mem 2\n.data 0, 7, 9\n.reg r1, 3\n.reg r2, 5\n.reg r3, 1\n";
    let cases = [
        (Pair::Independent, "ADDI r1, 2", "ADDI r2, 4", 5, 9),
        (Pair::Independent, "ADDI r1, 2", "EXCH r2, [r4]", 5, 7),
        (Pair::Raw, "ADDI r1, 2", "ADD r2, r1", 5, 10),
        (Pair::War, "ADD r2, r1", "ADDI r1, 2", 5, 8),
        (Pair::Waw, "ADDI r1, 2", "ADDI r1, 4", 9, 5),
        (Pair::Memory, "EXCH r1, [r4]", "MXOR r2, [r3]", 7, 12),
        (Pair::Branch, "BNZ r4, 2", "ADDI r2, 4", 3, 9),
    ];
    cases
        .into_iter()
        .map(|(kind, a, b, x, y)| {
            let source = format!(
                "{setup}.expect run THalt 2\n.expect back TPc 2\n\
                 .expect reg r1 {x}\n.expect reg r2 {y}\n{a}\n{b}\nHALT\n"
            );
            (kind, source)
        })
        .collect()
}

/// A parked result, its independent source of idle time, and whether the
/// result is taken before that interval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restart {
    /// Recant main with initial store `[value, 0]`, leaving x at peak and z at NullZero.
    pub parked: &'static str,
    /// A second thread runs past the domain stop break-even.
    pub worker: String,
    /// Value that must survive the interval and the inverse wake.
    pub value: u32,
    /// If false, the parked result remains needed and may not stop.
    pub release: bool,
}

/// Distinguish a peak-held zero from NullZero, and exercise both retained
/// and released contexts with a nonzero payload.
pub fn restarts() -> Vec<Restart> {
    let mut cases = Vec::new();
    for value in [0, 0x8000_0001, u32::MAX] {
        for release in [false, true] {
            cases.push(Restart {
                parked: "x z\nprocedure main\n  park x; parkz z\n",
                worker: format!(
                    ".expect run THalt 32\n.expect back TPc 32\n.expect reg r1 32\n{}HALT\n",
                    "ADDI r1, 1\n".repeat(32)
                ),
                value,
                release,
            });
        }
    }
    cases
}

/// Independent updates followed by a data-bank access. Both forms have
/// nontrivial inverse stores, including carry and the last legal address.
pub fn symmetry() -> Vec<Kernel> {
    let mut suite = Vec::new();
    for exchange in [false, true] {
        let op = if exchange { "<=>" } else { "^=" };
        let mut cases = Vec::new();
        for (x, y, index) in [
            (0u32, 1u32, 0usize),
            (u32::MAX, 3, 1),
            (1 << 31, 1 << 31, 0),
        ] {
            let start = vec![x, y, 7, 11, index as u32, 13, 17];
            let mut end = start.clone();
            end[0] = x.wrapping_add(y);
            end[2] ^= start[3];
            if exchange {
                end.swap(0, 5 + index);
            } else {
                end[0] ^= start[5 + index];
            }
            cases.push(Case {
                start,
                expected: Ok(end),
            });
        }
        suite.push(Kernel {
            source: format!(
                "a b c d idx\nprocedure main\n  a += b; c ^= d; park b; a {op} m[idx]; wake b\n"
            ),
            memory_words: 2,
            cases,
        });
    }
    suite
}
