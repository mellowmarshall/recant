use super::pipeline::{Direction, execute};
use super::{Error, Run, Schedule};
use crate::chacha20::{State, quarter_round};

const PAIRS: [[[usize; 4]; 2]; 4] = [
    [[0, 4, 8, 12], [1, 5, 9, 13]],
    [[2, 6, 10, 14], [3, 7, 11, 15]],
    [[0, 5, 10, 15], [1, 6, 11, 12]],
    [[2, 7, 8, 13], [3, 4, 9, 14]],
];

fn inverse_quarter(a: u32, b: u32, c: u32, d: u32) -> (u32, u32, u32, u32) {
    let b = b.rotate_right(7) ^ c;
    let c = c.wrapping_sub(d);
    let d = d.rotate_right(8) ^ a;
    let a = a.wrapping_sub(b);
    let b = b.rotate_right(12) ^ c;
    let c = c.wrapping_sub(d);
    let d = d.rotate_right(16) ^ a;
    let a = a.wrapping_sub(b);
    (a, b, c, d)
}

#[inline]
fn rounds(state: State, direction: Direction, schedule: Schedule) -> Result<Run<State>, Error> {
    let run = execute(
        state.to_vec(),
        &[16; 5],
        10,
        direction,
        schedule,
        |_, island, s| {
            let mut pair = PAIRS[island];
            let qr = match direction {
                Direction::Forward => quarter_round,
                Direction::Backward => {
                    pair.reverse();
                    inverse_quarter
                }
            };
            for [a, b, c, d] in pair {
                (s[a], s[b], s[c], s[d]) = qr(s[a], s[b], s[c], s[d]);
            }
        },
    )?;
    Ok(Run {
        output: run.output.try_into().expect("16-word frame"),
        stats: run.stats,
    })
}

/// Ten double rounds over two column and two diagonal islands. Each island
/// sends 16 u32 words to its successor per pass. This is the reversible
/// boundary before RFC 8439 adds the initial state to produce a block.
#[inline]
pub fn chacha20_arx(state: State, schedule: Schedule) -> Result<Run<State>, Error> {
    rounds(state, Direction::Forward, schedule)
}

/// Recover the initial state from the permutation output alone.
#[inline]
pub fn chacha20_arx_inverse(state: State, schedule: Schedule) -> Result<Run<State>, Error> {
    rounds(state, Direction::Backward, schedule)
}
