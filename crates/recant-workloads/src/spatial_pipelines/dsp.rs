use super::pipeline::{Direction, execute};
use super::{Error, Run, Schedule};
use crate::fft::{Cq15, bit_reverse, butterfly_q15, q15_twiddle};
use crate::{fir, wavelet};
use alloc::{vec, vec::Vec};

/// Bit-reversing ingress and three radix-2 stages. A word holds one complex Q15 pair.
#[inline]
pub fn fft8_q15(input: &[Cq15; 8], schedule: Schedule) -> Result<Run<Vec<Cq15>>, Error> {
    execute(
        input.to_vec(),
        &[8; 5],
        1,
        Direction::Forward,
        schedule,
        |_, island, frame| {
            if island == 0 {
                bit_reverse(frame);
                return;
            }
            let len = 1 << island;
            for block in frame.chunks_exact_mut(len) {
                let (top, bottom) = block.split_at_mut(len / 2);
                for (j, (a, b)) in top.iter_mut().zip(bottom).enumerate() {
                    (*a, *b) = butterfly_q15(*a, *b, q15_twiddle(j, len, false));
                }
            }
        },
    )
}

/// Input delay line, two tap banks on one island, and a single rounding egress.
/// The first link sends one sign-extended sample per tap. The second sends two
/// exact partial sums. Both links use i64 words.
#[inline]
pub fn fir_q15(taps: &[i16], input: &[i16], schedule: Schedule) -> Result<Run<Vec<i16>>, Error> {
    if taps.is_empty() || taps.len() as u64 >= fir::MAX_TAPS {
        return Err(Error::InvalidInput);
    }
    let mut history = vec![0i64; taps.len()];
    let split = taps.len().div_ceil(2);
    let run = execute(
        input.iter().copied().map(i64::from).collect(),
        &[1, taps.len(), 2, 1],
        1,
        Direction::Forward,
        schedule,
        |_, island, frame| {
            if island >= 2 {
                let [a, b]: &[i64; 2] = frame.as_slice().try_into().expect("two tap banks");
                frame[0] = i64::from(fir::round_sat_q15(a + b));
                frame.truncate(1);
            } else if island == 0 {
                history.rotate_right(1);
                history[0] = frame[0];
                frame.clone_from(&history);
            } else {
                let bank = |range: core::ops::Range<usize>| -> i64 {
                    range.map(|k| i64::from(taps[k]) * frame[k]).sum()
                };
                let sums = [bank(0..split), bank(split..taps.len())];
                frame.clear();
                frame.extend(sums);
            }
        },
    )?;
    Ok(Run {
        output: run.output.into_iter().map(|x| x as i16).collect(),
        stats: run.stats,
    })
}

#[inline]
fn lift(data: Vec<i32>, direction: Direction, schedule: Schedule) -> Result<Run<Vec<i32>>, Error> {
    execute(data, &[2; 4], 1, direction, schedule, |_, island, pair| {
        let pair: &mut [i32; 2] = pair.as_mut_slice().try_into().expect("Haar pair");
        if island >= 2 {
            pair[0] = match direction {
                Direction::Forward => pair[0].wrapping_add(pair[1] >> 1),
                Direction::Backward => pair[0].wrapping_sub(pair[1] >> 1),
            };
        } else if island == 0 {
            pair.swap(0, 1);
        } else {
            pair[1] = match direction {
                Direction::Forward => pair[1].wrapping_sub(pair[0]),
                Direction::Backward => pair[1].wrapping_add(pair[0]),
            };
        }
    })
}

/// Approximation and detail coefficients of the integer Haar transform.
pub type HaarBands = (Vec<i32>, Vec<i32>);

/// Split into (odd, even), predict the detail and update the approximation.
/// Each link streams two i32 words per pair.
#[inline]
pub fn haar_lift(input: &[i32], schedule: Schedule) -> Result<Run<HaarBands>, Error> {
    if input.is_empty()
        || !input.len().is_multiple_of(2)
        || input
            .iter()
            .any(|v| v.unsigned_abs() > wavelet::MAX_INT_INPUT as u32)
    {
        return Err(Error::InvalidInput);
    }
    let run = lift(input.to_vec(), Direction::Forward, schedule)?;
    Ok(Run {
        output: run
            .output
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (pair[0], pair[1]))
            .unzip(),
        stats: run.stats,
    })
}

/// Undo update, prediction and split in reverse pair order.
#[inline]
pub fn haar_lift_inverse(
    low: &[i32],
    detail: &[i32],
    schedule: Schedule,
) -> Result<Run<Vec<i32>>, Error> {
    if low.is_empty() || low.len() != detail.len() {
        return Err(Error::InvalidInput);
    }
    let data = low.iter().zip(detail).flat_map(|(&s, &d)| [s, d]).collect();
    lift(data, Direction::Backward, schedule)
}
