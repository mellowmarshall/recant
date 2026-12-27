use super::stream::{BoundedStream, run_kahn};
use super::{Error, Run, Schedule, Stats};
use alloc::{vec, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Forward,
    Backward,
}

impl Direction {
    fn index(self, i: usize, count: usize) -> usize {
        match self {
            Self::Forward => i,
            Self::Backward => count - 1 - i,
        }
    }
}

/// The layout gives the external frame width, each FIFO frame width and the
/// final external width. A local program reads one frame word by word, runs
/// its kernel once, then sends one word per step. Ingress and egress move
/// whole frames to and from the caller's buffer at their local operation.
/// A new pass starts only after all islands complete the preceding pass.
pub(super) fn execute<T: Copy + Default + Eq>(
    mut data: Vec<T>,
    layout: &[usize],
    passes: usize,
    direction: Direction,
    schedule: Schedule,
    mut kernel: impl FnMut(usize, usize, &mut Vec<T>),
) -> Result<Run<Vec<T>>, Error> {
    let width = layout[0];
    let frames = data.len() / width;
    let islands = layout.len() - 1;
    let backward = direction == Direction::Backward;
    let mut widths = layout.to_vec();
    if backward {
        widths.reverse();
    }
    let mut links = Vec::new();
    for &words in &widths[1..islands] {
        let mut link = BoundedStream::new(schedule.capacity)?;
        if backward {
            let traffic = frames
                .checked_mul(words)
                .and_then(|n| n.checked_mul(passes))
                .ok_or(Error::Size)?;
            link.resume_inverse(traffic);
        }
        links.push(link);
    }
    let mut local: Vec<_> = widths[..islands]
        .iter()
        .map(|&n| vec![T::default(); n])
        .collect();
    let mut programs = Vec::new();
    let mut lengths = Vec::new();
    let mut steps = 0usize;
    for i in 0..islands {
        let reads = if i == 0 { 0 } else { widths[i] };
        let writes = if i + 1 == islands { 0 } else { widths[i + 1] };
        let stride = reads + 1 + writes;
        programs.push((reads, stride));
        lengths.push(stride.checked_mul(frames).ok_or(Error::Size)?);
    }
    for pass in 0..passes {
        let count = run_kahn(schedule.policy, &lengths, |i, pc| {
            let buf = &mut local[i];
            let (reads, stride) = programs[i];
            let op = pc % stride;
            if op < reads {
                let dst = &mut buf[direction.index(op, reads)];
                return if backward {
                    links[i - 1].unsend(dst)
                } else {
                    links[i - 1].recv(dst)
                };
            }
            if op == reads {
                let start = direction.index(pc / stride, frames) * width;
                if i == 0 {
                    buf.swap_with_slice(&mut data[start..start + width]);
                }
                kernel(
                    direction.index(pass, passes),
                    direction.index(i, islands),
                    buf,
                );
                if i + 1 == islands {
                    buf.swap_with_slice(&mut data[start..start + width]);
                }
            } else {
                let src = &mut buf[direction.index(op - reads - 1, widths[i + 1])];
                if backward {
                    links[i].unrecv(src)?;
                } else {
                    links[i].send(src)?;
                }
            }
            if op + 1 == stride {
                buf.resize(widths[i], T::default());
            }
            Ok(())
        })?;
        steps = steps.checked_add(count).ok_or(Error::Size)?;
    }
    for link in &links {
        link.verify_zero()?;
        if backward && !link.at_origin() {
            return Err(Error::Residual);
        }
    }
    if local.iter().flatten().any(|v| *v != T::default()) {
        return Err(Error::Residual);
    }
    if backward {
        links.reverse();
    }
    Ok(Run {
        output: data,
        stats: Stats {
            island_steps: steps,
            channels: links.iter().map(BoundedStream::stats).collect(),
        },
    })
}
