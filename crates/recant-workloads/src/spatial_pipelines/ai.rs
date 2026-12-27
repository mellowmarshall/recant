use super::pipeline::{Direction, execute};
use super::{Error, Run, Schedule};
use crate::rev_transformer::RevTransformer;
use alloc::vec::Vec;

/// Convert between per-token (x1, x2) pairs and two contiguous streams.
fn transpose(state: &mut [i8], d: usize, split: bool) {
    let source = state.to_vec();
    let half = state.len() / 2;
    for token in 0..half / d {
        for stream in 0..2 {
            let interleaved = (2 * token + stream) * d;
            let contiguous = stream * half + token * d;
            let (src, dst) = if split {
                (interleaved, contiguous)
            } else {
                (contiguous, interleaved)
            };
            state[dst..dst + d].copy_from_slice(&source[src..src + d]);
        }
    }
}

#[inline]
fn transform(
    model: &RevTransformer,
    input: &[i8],
    direction: Direction,
    schedule: Schedule,
) -> Result<Run<Vec<i8>>, Error> {
    model.check_state(input).map_err(|_| Error::InvalidInput)?;
    let config = model.config();
    let inverse = direction == Direction::Backward;
    execute(
        input.to_vec(),
        &[input.len(); 5],
        config.num_layers,
        direction,
        schedule,
        |layer, island, state| {
            let d = config.d_model;
            if !(1..=2).contains(&island) {
                transpose(state, d, (island == 0) != inverse);
                return;
            }
            let ffn = island == 2;
            let first_coupling = ffn == inverse;
            if first_coupling {
                transpose(state, d, false);
            }
            model.coupling(layer, state, ffn, inverse);
            if !first_coupling {
                transpose(state, d, true);
            }
        },
    )
}

/// Stream one i8 per slot. Each layer splits embedded tokens, applies attention
/// and FFN couplings on separate islands, then emits joined token pairs.
#[inline]
pub fn rev_transformer(
    model: &RevTransformer,
    input: &[i8],
    schedule: Schedule,
) -> Result<Run<Vec<i8>>, Error> {
    transform(model, input, Direction::Forward, schedule)
}

/// Reverse the layers and undo FFN before attention without a saved activation tape.
#[inline]
pub fn rev_transformer_inverse(
    model: &RevTransformer,
    output: &[i8],
    schedule: Schedule,
) -> Result<Run<Vec<i8>>, Error> {
    transform(model, output, Direction::Backward, schedule)
}
