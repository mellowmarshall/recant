//! Stream input stores in declaration order without allocating a truth table.

use crate::optical::RevCircuit;

/// Inputs used to check each enabled target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Every assignment of the free input bits.
    Exhaustive,
    /// Deterministic SplitMix64 sequence with this initial state.
    Seeded(u64),
}

pub(super) struct Vectors {
    pub coverage: Coverage,
    pub count: usize,
}

impl Vectors {
    pub fn automatic(circuit: &RevCircuit) -> Self {
        if circuit.data_bits <= 8 {
            Self {
                coverage: Coverage::Exhaustive,
                count: 1 << circuit.data_bits,
            }
        } else {
            Self {
                coverage: Coverage::Seeded(0x2464),
                count: 64,
            }
        }
    }

    pub fn stores(&self, circuit: &RevCircuit) -> impl Iterator<Item = Vec<u32>> {
        let mask = u32::MAX >> (32 - circuit.width);
        let free: Vec<_> = (0..circuit.vars.len())
            .filter(|i| !circuit.zero_vars.contains(i))
            .collect();
        let mut coverage = self.coverage;
        (0..self.count).map(move |index| {
            let mut store = vec![0; circuit.vars.len()];
            for (slot, &var) in free.iter().enumerate() {
                store[var] = match &mut coverage {
                    Coverage::Exhaustive => (index >> (slot * circuit.width)) as u32,
                    Coverage::Seeded(state) => next_word(state),
                } & mask;
            }
            store
        })
    }
}

fn next_word(state: &mut u64) -> u32 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as u32
}
