//! The probes at a pick of the wired rule (issue #20,
//! [`crate::vdd_flavor_wire`]): the binding runs (per cell, the worst
//! condition at the point and at its droop step) run again with a longer
//! output wire ([`max_length`]: the maximum stage wire a placer must keep)
//! and with the coupling factor on its C ([`coupling`]). Where a binding
//! run was chosen from a p90-bound value (a median pick whose own run at
//! that condition was skipped), the whole rule runs again with the probe's
//! wire on the pick's own runs ([`full_rule`], [`chosen_from_bounds`]).

use crate::s2lal_cache::Cache;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_pick::{self as pick, Pick};
use crate::vdd_flavor_runs::Log;
use crate::vdd_flavor_wire::{Bound, Ctx, Sets, Want, WireOpt, coupling_factor, fill, steps};

/// The length factors the maximum-wire search tries first (then it halves
/// the bracket [`BISECTIONS`] times).
pub const LENGTHS: [f64; 4] = [2.0, 4.0, 8.0, 16.0];

/// Bisections of the maximum-wire bracket (geometric).
pub const BISECTIONS: usize = 2;

/// The binding runs of a pick: per cell, the condition with the largest
/// margin used at the point (limit [`pick::MARGIN`]) and at its droop step (limit
/// 1), with wire `o`.
pub fn binding(sets: &Sets, o: WireOpt, p: Pick, ramp: f64) -> Vec<(Want, f64)> {
    let b = Bound(sets, o);
    let mut out = Vec::new();
    for (v, limit) in steps(p.vdd).into_iter().flatten() {
        for cell in pick::DATAPATH_CELLS {
            let worst = Cond::all()
                .into_iter()
                .map(|c| (cell, p.flavor, c, v, ramp))
                .max_by(|&x, &y| b.used(x).total_cmp(&b.used(y)));
            out.extend(worst.map(|w| (w, limit)));
        }
    }
    out
}

/// Whether a binding run of `p` with wire `o` was chosen from a bound (no
/// own run of `o` there).
pub fn chosen_from_bounds(sets: &Sets, o: WireOpt, p: Pick, ramp: f64) -> bool {
    binding(sets, o, p, ramp)
        .iter()
        .any(|&(w, _)| sets.run(o, w).is_none())
}

/// The whole rule at the pick `p` (every cell of [`pick::DATAPATH_CELLS`],
/// every condition, the point and the droop step) with wire `probe`, on
/// own runs only.
#[derive(Debug, Clone, PartialEq)]
pub struct FullRule {
    /// The wire.
    pub probe: WireOpt,
    /// Runs judged (own, finished).
    pub runs: usize,
    /// The worst fraction of its limit (infinite if a run is missing or
    /// could not finish).
    pub worst: f64,
    /// Where (cell, condition, supply).
    pub at: String,
}

impl FullRule {
    /// Whether the pick passes with this wire.
    pub fn passes(&self) -> bool {
        self.worst <= 1.0
    }
}

/// Run [`FullRule`] at `p` (ramp `ramp`) with wire `probe`.
pub fn full_rule(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (p, ramp): (Pick, f64),
    probe: WireOpt,
    log: Log,
) -> Result<FullRule, String> {
    let steps = steps(p.vdd).ok_or("a pick at the lowest supply")?;
    let mut out = FullRule {
        probe,
        runs: 0,
        worst: 0.0,
        at: String::new(),
    };
    for (v, limit) in steps {
        let want: Vec<Want> = pick::DATAPATH_CELLS
            .iter()
            .flat_map(|&cell| {
                Cond::all()
                    .into_iter()
                    .map(move |c| (cell, p.flavor, c, v, ramp))
            })
            .collect();
        fill(ctx, cache, sets, probe, &want, f64::NEG_INFINITY, log)?;
        for w in want {
            let run = sets.run(probe, w);
            let f = pick::used(run) / limit;
            if run.is_some_and(|r| r.outcome.is_some()) {
                out.runs += 1;
            }
            if f > out.worst || !f.is_finite() {
                out.worst = f;
                out.at = format!("{}, {}, {v:.2} V", w.0.name(), w.2.label());
            }
        }
    }
    Ok(out)
}

/// The binding runs of `p` with wire `o`, run again with `probe`: whether
/// all stay within their limits, and the worst fraction of its limit used.
pub fn probe(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (o, p, ramp): (WireOpt, Pick, f64),
    probe: WireOpt,
    log: Log,
) -> Result<(bool, f64), String> {
    let bind = binding(sets, o, p, ramp);
    let want: Vec<Want> = bind.iter().map(|b| b.0).collect();
    fill(ctx, cache, sets, probe, &want, f64::NEG_INFINITY, log)?;
    let b = Bound(sets, probe);
    let worst = bind
        .iter()
        .map(|&(w, limit)| b.used(w) / limit)
        .fold(0.0, f64::max);
    Ok((worst <= 1.0, worst))
}

/// The maximum-wire search at a pick: each length factor tried and its
/// worst fraction of the limit; the longest that passed.
#[derive(Debug, Clone, PartialEq)]
pub struct Longest {
    /// `(length factor, worst fraction of its limit)`, in the order run.
    pub tried: Vec<(f64, f64)>,
    /// The longest factor that passed (1: the pick's own wire).
    pub pass: f64,
    /// The shortest that failed, if any.
    pub fail: Option<f64>,
}

/// The longest output wire (a factor on `o`'s) at which the binding runs
/// of the pick `p` stay within their limits: [`LENGTHS`] until one fails,
/// then [`BISECTIONS`] geometric bisections.
pub fn max_length(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (o, p, ramp): (WireOpt, Pick, f64),
    log: Log,
) -> Result<Longest, String> {
    let mut out = Longest {
        tried: Vec::new(),
        pass: 1.0,
        fail: None,
    };
    let mut at = |k: f64, out: &mut Longest| -> Result<bool, String> {
        let (ok, worst) = probe(
            ctx,
            cache,
            sets,
            (o, p, ramp),
            WireOpt { length: k, ..o },
            log,
        )?;
        out.tried.push((k, worst));
        if ok {
            out.pass = out.pass.max(k);
        } else {
            out.fail = Some(out.fail.map_or(k, |f| f.min(k)));
        }
        Ok(ok)
    };
    for k in LENGTHS {
        if !at(k, &mut out)? {
            break;
        }
    }
    for _ in 0..BISECTIONS {
        let Some(f) = out.fail else { break };
        let mid = ((out.pass * f).sqrt() * 100.0).round() / 100.0;
        if mid <= out.pass || mid >= f {
            break;
        }
        at(mid, &mut out)?;
    }
    Ok(out)
}

/// The binding runs of `p` with the coupling factor on `o`'s wire C:
/// `(factor, within limits, worst fraction of the limit)`.
pub fn coupling(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (o, p, ramp): (WireOpt, Pick, f64),
    log: Log,
) -> Result<(f64, bool, f64), String> {
    let k = coupling_factor(&ctx.rows)?;
    let (ok, worst) = probe(
        ctx,
        cache,
        sets,
        (o, p, ramp),
        WireOpt { coupling: k, ..o },
        log,
    )?;
    Ok((k, ok, worst))
}
