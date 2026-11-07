//! An ngspice cross-check of the bank's exact time steps
//! ([`crate::bank_sim`], issue #18 slice 3): the same circuit (static
//! capacitance, BVD branches, the `R`–`C` data load, the sustainer's
//! feed-forward currents as sine sources) from the same steady-state start
//! (`uic` with each element's initial condition), a constant load. The
//! deck measures the motional loss over a window of cycles and the node
//! voltage at [`POINTS`] phases of the window's last cycle.

use crate::bank::{Design, Load};
use crate::bank_lock::SUSTAINER;
use crate::bank_sim::start;
use std::fmt::Write as _;

/// Phases sampled per cycle.
pub const POINTS: usize = 8;

/// The deck for `d` (trimmed for `load`, no ballast) over `cycles`
/// cycles, the loss measured over the last `window` of them, step
/// `cycle / steps`.
pub fn deck(d: &Design, load: Load, cycles: usize, window: usize, steps: usize) -> String {
    let t = 1.0 / d.pick.f;
    let x = start(d);
    let n = x.len();
    let mut s = String::from(
        "* recant bank cross-check (#18)\n.option reltol=1e-7 abstol=1e-16 vntol=1e-10\n",
    );
    let _ = writeln!(s, "CS n 0 {:e} IC={:e}", d.c0(), x[0]);
    for (m, r) in d.res.iter().enumerate() {
        let _ = writeln!(s, "R{m} n a{m} {:e}", r.rm);
        let _ = writeln!(s, "L{m} a{m} b{m} {:e} IC={:e}", r.lm, x[1 + 2 * m]);
        let _ = writeln!(s, "CM{m} b{m} 0 {:e} IC={:e}", r.cm, x[2 + 2 * m]);
    }
    let _ = writeln!(s, "RL n l {:e}", load.r());
    let _ = writeln!(s, "CL l 0 {:e} IC={:e}", load.c, x[n - 2]);
    let ctl = SUSTAINER.start(d);
    for (hk, k) in d.bank.harmonics().enumerate() {
        // a cos(kωt) + b sin(kωt) = |J| sin(kωt + φ), φ = atan2(a, b)
        let (a, b) = ctl.coefficients(hk);
        let amp = a.hypot(b);
        let ph = a.atan2(b).to_degrees();
        let _ = writeln!(
            s,
            "I{k} 0 n SIN(0 {amp:e} {:e} 0 0 {ph:e})",
            d.pick.f * k as f64
        );
    }
    let h = t / steps as f64;
    let (t1, t2) = ((cycles - window) as f64 * t, cycles as f64 * t);
    let _ = writeln!(s, ".tran {h:e} {t2:e} 0 {h:e} uic");
    for (m, r) in d.res.iter().enumerate() {
        let _ = writeln!(
            s,
            ".meas tran eres{m} integ par('(v(n)-v(a{m}))*(v(n)-v(a{m}))/{:e}') from={t1:e} to={t2:e}",
            r.rm
        );
    }
    for j in 0..POINTS {
        let at = (cycles - 1) as f64 * t + t * j as f64 / POINTS as f64;
        let _ = writeln!(s, ".meas tran v{j} find v(n) at={at:e}");
    }
    s.push_str(".end\n");
    s
}

/// From ngspice's `values`: the motional loss over the window (J) and the
/// node voltage at each phase.
pub fn read(
    v: &std::collections::BTreeMap<String, f64>,
    d: &Design,
) -> Result<(f64, Vec<f64>), String> {
    let get = |k: String| {
        v.get(&k)
            .copied()
            .ok_or(format!("no {k} in the ngspice output"))
    };
    let res = (0..d.res.len())
        .map(|m| get(format!("eres{m}")))
        .sum::<Result<f64, _>>()?;
    let pts = (0..POINTS)
        .map(|j| get(format!("v{j}")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((res, pts))
}
