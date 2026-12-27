use super::fabric::Domain;
use crate::pvt_yield;

/// One active stage. Other stages are gated while it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    /// Stage in the batch schedule.
    pub stage: String,
    /// Physical execution domain.
    pub domain: Domain,
    /// Adder-equivalent work, including cleanup.
    pub steps: f64,
    /// Active clock periods.
    pub cycles: u64,
}

/// A directed FIFO. Unsigned counts exclude negative inputs by construction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// Producer index in the island list.
    pub src: usize,
    /// Consumer index in the island list.
    pub dst: usize,
    /// Routed distance in millimetres.
    pub length_mm: f64,
    /// Transferred words in one batch.
    pub words: u32,
    /// Physical bits per word, from 1 through 64.
    pub word_bits: u16,
    /// Maximum words in flight per burst.
    pub capacity: u32,
}

/// One complete, serially accounted traversal.
#[derive(Clone, Debug, PartialEq)]
pub struct Workload {
    /// Workload identifier.
    pub name: String,
    /// Ordered compute stages.
    pub islands: Vec<Island>,
    /// Point-to-point transfers, including any reverse traffic.
    pub channels: Vec<Channel>,
}

impl Workload {
    /// Reject empty schedules, invalid work and malformed or unpriceable routes.
    pub fn validate(&self) -> Result<(), String> {
        if self.islands.len() < 2 || self.channels.is_empty() {
            return Err("need multiple islands and at least one route".into());
        }
        for i in &self.islands {
            if !i.steps.is_finite() || i.steps <= 0.0 || i.cycles == 0 {
                return Err("steps and cycles must be finite and positive".into());
            }
        }
        for c in &self.channels {
            if c.src == c.dst || c.src >= self.islands.len() || c.dst >= self.islands.len() {
                return Err("unknown or identical channel endpoints".into());
            }
            if c.words == 0
                || c.capacity == 0
                || !(1..=64).contains(&c.word_bits)
                || !c.length_mm.is_finite()
                || c.length_mm < 0.0
            {
                return Err("invalid traffic, capacity, width or distance".into());
            }
        }
        Ok(())
    }
}

fn route(
    src: usize,
    dst: usize,
    length_mm: f64,
    words: u32,
    word_bits: u16,
    capacity: u32,
) -> Channel {
    Channel {
        src,
        dst,
        length_mm,
        words,
        word_bits,
        capacity,
    }
}

/// Use the original locked batch totals. Allocate whole cycles by cumulative
/// stage weight so that rounding cannot drop a cycle.
fn split(
    w: pvt_yield::Workload,
    stages: &[(&str, Domain, u64)],
    channels: Vec<Channel>,
) -> Workload {
    let total = stages.iter().map(|s| s.2).sum::<u64>();
    let mut done = 0;
    let mut previous = 0;
    let islands = stages
        .iter()
        .map(|&(stage, domain, weight)| {
            done += weight;
            let end = w.system.batch_cycles * done / total;
            let cycles = end - previous;
            previous = end;
            Island {
                stage: stage.into(),
                domain,
                cycles,
                steps: w.system.batch_steps * weight as f64 / total as f64,
            }
        })
        .collect();
    Workload {
        name: w.name,
        islands,
        channels,
    }
}

/// [I] UNCALIBRATED stage placement, routing and FIFO depths. Preserve the
/// five PVT batch schedules. The FFT moves eight packed complex samples at
/// each radix-2 cut. FIR borrows and returns four taps. Feistel hands two
/// state words from one round to the next.
///
/// The eight-frame TCN has 168, 224 and 192 causal MACs plus a 20-MAC head.
/// Forward and inverse passes move four bytes per frame across both internal
/// cuts and four pooled values at the head. The transformer has two tokens
/// of width four. Q/K/V, attention, output and two FFN projections account
/// for 96, 32, 32 and 48 MACs. Each tensor element travels as one byte.
pub fn canonical_workloads() -> Result<Vec<Workload>, String> {
    use Domain::*;
    let [fft, fir, arx, tcn, transformer]: [_; 5] = pvt_yield::canonical_workloads()?
        .try_into()
        .map_err(|_| "expected five batch schedules")?;
    Ok(vec![
        split(
            fft,
            &[
                ("radix2_p", Lal2, 4),
                ("radix2_q", S2Lal, 4),
                ("radix2_y", Rtwo, 4),
            ],
            vec![route(0, 1, 0.40, 8, 32, 4), route(1, 2, 1.25, 8, 32, 4)],
        ),
        split(
            fir,
            &[("tap_bank", Lal2, 8), ("accumulate", S2Lal, 46)],
            vec![route(0, 1, 0.32, 4, 32, 1), route(1, 0, 0.32, 4, 32, 1)],
        ),
        split(
            arx,
            &[
                ("round_1", Rtwo, 1),
                ("round_2", Lal2, 1),
                ("round_3", S2Lal, 1),
                ("round_4", Rtwo, 1),
            ],
            vec![
                route(0, 1, 1.6, 2, 32, 2),
                route(1, 2, 2.8, 2, 32, 2),
                route(2, 3, 1.9, 2, 32, 2),
            ],
        ),
        split(
            tcn,
            &[
                ("dilation_1", S2Lal, 168),
                ("dilation_2", Optical, 224),
                ("dilation_4", Optical, 192),
                ("head", Rtwo, 20),
            ],
            vec![
                route(0, 1, 2.5, 32, 8, 4),
                route(1, 2, 4.0, 32, 8, 8),
                route(2, 3, 0.75, 4, 8, 4),
                route(3, 2, 0.75, 4, 8, 4),
                route(2, 1, 4.0, 32, 8, 8),
                route(1, 0, 2.5, 32, 8, 4),
            ],
        ),
        split(
            transformer,
            &[
                ("qkv", Optical, 96),
                ("attention", Optical, 32),
                ("output", Optical, 32),
                ("ffn", Lal2, 48),
            ],
            vec![
                route(0, 1, 6.0, 24, 8, 8),
                route(1, 2, 3.0, 8, 8, 4),
                route(2, 3, 7.5, 8, 8, 2),
            ],
        ),
    ])
}
