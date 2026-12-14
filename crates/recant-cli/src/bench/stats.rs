use super::run::{Bench, Counts};
use std::hint::black_box;
use std::time::Instant;

#[doc = "Statistics over the timed samples (wall or CPU time), in nanoseconds."]
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub min_ns: u64,
    pub median_ns: u64,
    pub mean_ns: u64,
    pub p95_ns: u64,
    pub max_ns: u64,
    #[doc = "Iterations per second at the mean; `None` when the mean is 0 ns."]
    pub iters_per_sec: Option<f64>,
    #[doc = "Engine steps (or cycles) per second at the mean; `None` when the mean is 0 ns."]
    pub steps_per_sec: Option<f64>,
}

#[doc = "Run `warmup` untimed and `iterations` timed executions of `b`."]
pub fn time(b: &Bench<'_, '_>, warmup: u32, iterations: u32) -> Vec<u64> {
    for _ in 0..warmup {
        black_box(b.exec().is_ok());
    }
    (0..iterations)
        .map(|_| {
            let t = Instant::now();
            black_box(b.exec().is_ok());
            u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
        })
        .collect()
}

#[doc = "Statistics of `samples` (not empty) for a run of `steps` engine steps."]
pub fn stats(mut samples: Vec<u64>, steps: u64) -> Stats {
    samples.sort_unstable();
    let n = samples.len().max(1);
    let at = |q: usize| {
        samples
            .get((q * n).div_ceil(100).saturating_sub(1))
            .copied()
    };
    let sum: u128 = samples.iter().map(|&s| u128::from(s)).sum();
    let mean_ns = u64::try_from(sum / n as u128).unwrap_or(u64::MAX);
    let mid = samples.len() / 2;
    let median_ns = match samples.len() {
        0 => 0,
        l if l % 2 == 1 => samples[mid],
        _ => ((u128::from(samples[mid - 1]) + u128::from(samples[mid])) / 2) as u64,
    };
    let rate = |per: f64| per_sec(per, mean_ns);
    Stats {
        min_ns: samples.first().copied().unwrap_or(0),
        median_ns,
        mean_ns,
        p95_ns: at(95).unwrap_or(0),
        max_ns: samples.last().copied().unwrap_or(0),
        iters_per_sec: rate(1.0),
        steps_per_sec: rate(steps as f64),
    }
}

fn per_sec(per: f64, ns: u64) -> Option<f64> {
    let r = per * 1e9 / ns as f64;
    (ns > 0 && r.is_finite()).then_some(r)
}

#[doc = "The optimized variant against the baseline on one engine."]
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    pub steps_baseline: u64,
    pub steps_opt: u64,
    pub steps_delta: i64,
    #[doc = "`None` when the baseline ran 0 steps."]
    pub steps_delta_pct: Option<f64>,
    #[doc = "PISA-T only: optimized minus baseline program words, and its percentage."]
    pub code_words: Option<(u64, u64, i64, Option<f64>)>,
    #[doc = "Baseline median over optimized median; `None` when the optimized median is 0 ns."]
    pub speedup: Option<f64>,
}

#[doc = "Compare `opt` with `base`; `emu` adds the program size."]
pub fn delta(base: (&Counts, &Stats), opt: (&Counts, &Stats), emu: bool) -> Delta {
    let diff = |a: u64, b: u64| {
        (i128::from(b) - i128::from(a)).clamp(i64::MIN.into(), i64::MAX.into()) as i64
    };
    let pct = |a: u64, d: i64| (a > 0).then(|| d as f64 * 100.0 / a as f64);
    let (b, o) = (base.0.total(), opt.0.total());
    let steps_delta = diff(b, o);
    let (cb, co) = (base.0.code_words, opt.0.code_words);
    Delta {
        steps_baseline: b,
        steps_opt: o,
        steps_delta,
        steps_delta_pct: pct(b, steps_delta),
        code_words: emu.then(|| (cb, co, diff(cb, co), pct(cb, diff(cb, co)))),
        speedup: (opt.1.median_ns > 0)
            .then(|| base.1.median_ns as f64 / opt.1.median_ns as f64)
            .filter(|s| s.is_finite()),
    }
}
