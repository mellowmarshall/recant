//! The FinFET-switched ballast in the 8-phase deck (issue #724; the plan:
//! [`crate::bank_ballast`]): its branches, gate drives, start, restart
//! states and meters, added to the deck of
//! [`crate::bank_cosim_coupled::coupled_deck`] (whose rails carry the reduced
//! rests, [`crate::bank_ballast::FinBallast::rails`]).
//!
//! **Per phase `p`** the 0 V meter `Vbal<p>` joins the rail `bk<p>` to the
//! switched node `bs<p>`, so its current is every group's
//! ([`crate::bank_cosim::cosim_cycles`] adds it to the rail's load). Each
//! group (bit `b`, kind `k` = `d` data or `q` ballast) is
//! `bs<p> → Rbl → blm → Cbl → bls → Nbl → 0`. The NMOS's gate `blg` has
//! a driver of output resistance `R_g` ([`crate::bank_ballast::Group::r_gate`])
//! from the PWL `Vblw` on the unloaded node `blw`, in Norton form (`Gblg`
//! injects `v(blw)/R_g`, `Rblg` to ground): ngspice converges node
//! voltages, while an ideal source on each gate leaves it a branch current
//! of µA Miller swings to meet at `reltol 1e-6` (the first pilots stalled
//! there, `Timestep too small` on `vblg…#branch`).
//!
//! **The gates** ([`gate_points`]) change only at the centre of phase
//! `p`'s low plateau (bank phase π: the rail and every `bls` near 0 V, so a
//! swap moves little charge and an on switch has its full `V_gs`), over
//! [`EDGE`] of the ramp. Cycle `c`'s code holds from the low plateau before
//! phase `p`'s pulse of cycle `c` to the one after it, in global time: a
//! segment from cycle `first` reads cycles `first − 1 …` (as
//! [`crate::bank_slow_block_seg::chain`]'s waves), so a restart's gates go
//! on where the last segment's stopped.
//!
//! **The start** (`.ic`, a run's first segment): an off group holds no
//! charge (`blm = bls =` the rail's start); an on group is at its steady
//! state through `R + R_on` (the estimate [`crate::bank_ballast::R_ON_FIN`])
//! on the rail's start wave (target, and its even start if any). A restart
//! sets every `blm`, `bls` and `blg` ([`ballast_states`]; a gate starts at
//! its drive); the drives `blw` are sources.
//!
//! **The meters** ([`cycles`]): per cycle the energy into the groups
//! (`∫ v(bk) i(Vbal)`, delivered and recovered) and the gate drivers'
//! energy `x = v(blw) (v(blw) − v(blg)) / R_g`, integrated in ngspice by a
//! behavioural current into a capacitor of [`EG_C`] (`egp<p>`: each
//! driver's `max(x, 0)`, what it draws to charge its gate; `egn<p>`: the
//! net). A smooth positive part needs a tiny constant, which this ngspice's
//! B-source misreads (`sqrt(1e-16)` integrates ~100× high on a bare deck);
//! the kink at an off driver's `x = 0` does not stall the run.

use crate::bank::{Cx, Design};
use crate::bank_ballast::{FinBallast, Group, Kind};
use crate::bank_cosim::{span, theta};
use crate::bank_cosim_coupled::Banked;
use crate::bank_even::EVENS;
use crate::clocks::Timing;
use crate::energy::Table;
use crate::s2lal_tran::col;
use std::fmt::Write as _;

/// The gates' edge, fraction of the clocks' ramp.
pub const EDGE: f64 = 0.5;

/// The gate-energy integrators' capacitance, F (`1 fJ` reads `1 mV`).
pub const EG_C: f64 = 1e-12;

/// Their leak to ground, Ω (`τ = 1 ms`, far past a segment).
pub const EG_R: f64 = 1e9;

/// The store format's tag of the deck's ballast lines (in every key).
pub const TAG: &str = "* ballast v3";

/// Node `pre` of `p`'s group of `bit` and `kind`.
pub fn node(pre: &str, p: usize, bit: u32, kind: Kind) -> String {
    format!("{pre}{p}_{bit}{}", kind.tag())
}

/// The times in `[0, (len + 1) T]` of phase `ph`'s low-plateau centres
/// (where its gates may change), ascending.
pub fn toggle_times(t: &Timing, ph: usize, len: usize) -> Vec<f64> {
    let tc = t.cycle();
    let b0 = (t.peak(ph) - tc / 2.0).rem_euclid(tc);
    (0..=len + 1)
        .map(|n| b0 + n as f64 * tc)
        .filter(|b| *b <= (len + 1) as f64 * tc)
        .collect()
}

/// The global cycle whose code holds on phase `ph` at time `x` of the
/// segment from cycle `first`.
pub fn cycle_at(t: &Timing, ph: usize, first: usize, x: f64) -> i64 {
    let tc = t.cycle();
    first as i64 + ((x - t.peak(ph) + tc / 2.0) / tc).floor() as i64
}

/// The gate's PWL points `(time, V)` of `ph`'s `kind` group of `bit` over
/// a segment of `len` cycles from cycle `first` (module notes).
pub fn gate_points(
    fb: &FinBallast,
    t: &Timing,
    ph: usize,
    (first, len): (usize, usize),
    (bit, kind): (u32, Kind),
) -> Vec<(f64, f64)> {
    let e = EDGE * t.ramp / 2.0;
    let v = |c: i64| if fb.on(c, bit, kind) { fb.vdd } else { 0.0 };
    let mut c = cycle_at(t, ph, first, 0.0);
    let mut pts = vec![(0.0, v(c))];
    for b in toggle_times(t, ph, len) {
        c += 1;
        if v(c) != v(c - 1) {
            pts.extend([(b - e, v(c - 1)), (b + e, v(c))]);
        }
    }
    pts
}

/// The rail's start wave at `th0`: the DC, and per harmonic its phasor
/// (the target's, the even start's).
fn start_wave(d: &Design, r: &Banked) -> Vec<(usize, Cx)> {
    let mut v: Vec<(usize, Cx)> = d.bank.harmonics().map(|k| (k, d.target(k))).collect();
    if let Some(e) = r.even {
        v.extend(EVENS.iter().copied().zip(e));
    }
    v
}

/// `Σ Re{x_k h(k) e^{jkθ}}` over `wv`.
fn at(wv: &[(usize, Cx)], h: &dyn Fn(usize) -> Cx, th: f64) -> f64 {
    wv.iter()
        .map(|&(k, x)| (x * h(k) * Cx::polar(1.0, k as f64 * th)).re)
        .sum()
}

/// A group's start `(blm, bls)`: on, its steady state through `R + R_on`;
/// off, both at the rail's start.
pub fn start(d: &Design, wv: &[(usize, Cx)], th0: f64, g: &Group, on: bool) -> (f64, f64) {
    let dc = d.pick.vdd / 2.0;
    if !on {
        let v = dc + at(wv, &|_| Cx::new(1.0, 0.0), th0);
        return (v, v);
    }
    let rt = g.r + g.r_on();
    let hc = |k: usize| Cx::new(1.0, 0.0) / Cx::new(1.0, d.w(k) * rt * g.c);
    let hs = |k: usize| hc(k) * Cx::new(0.0, d.w(k) * g.c * g.r_on());
    let s = at(wv, &hs, th0);
    (dc + at(wv, &hc, th0) + s, s)
}

/// The deck `deck` (its rails `rails`, rests reduced) with `fb`'s ballast
/// for the segment of `len` cycles from cycle `first` (module notes).
pub fn patch(
    deck: &str,
    (d, t): (&Design, &Timing),
    rails: &[Banked],
    fb: &FinBallast,
    (first, len): (usize, usize),
) -> String {
    let mut out = deck.to_string();
    let _ = writeln!(out, "{TAG} step {} bits {} first {first}", fb.step, fb.bits);
    let mut ic: Vec<(String, f64)> = Vec::new();
    for r in rails {
        let p = r.ph;
        let (wv, th0) = (start_wave(d, r), theta(t, p, 0.0));
        let _ = writeln!(out, "Vbal{p} bk{p} bs{p} 0");
        let (mut pos, mut net) = (Vec::new(), Vec::new());
        for g in &fb.groups {
            for k in Kind::BOTH {
                let (m, s, gt, w) = (
                    node("blm", p, g.bit, k),
                    node("bls", p, g.bit, k),
                    node("blg", p, g.bit, k),
                    node("blw", p, g.bit, k),
                );
                let name = &node("bl", p, g.bit, k);
                let _ = writeln!(
                    out,
                    "R{name} bs{p} {m} {:e}\nC{name} {m} {s} {:e}",
                    g.r, g.c
                );
                out.push_str(&fb.nmos.with_nfin(g.nfin).instance(name, &s, &gt, "0", "0"));
                let pts: Vec<String> = gate_points(fb, t, p, (first, len), (g.bit, k))
                    .iter()
                    .map(|(x, v)| format!("{x:e} {v:e}"))
                    .collect();
                let gm = 1.0 / g.r_gate;
                let _ = writeln!(
                    out,
                    "V{w} {w} 0 PWL({})
G{gt} 0 {gt} {w} 0 {gm:e}
R{gt} {gt} 0 {:e}",
                    pts.join(" "),
                    g.r_gate
                );
                let pw = format!("(v({w})*(v({w})-v({gt}))*{gm:e})");
                pos.push(format!("max({pw},0)"));
                net.push(pw);
                let on = fb.on(cycle_at(t, p, first, 0.0), g.bit, k);
                let (vm, vs) = start(d, &wv, th0, g, on);
                let vg = if on { fb.vdd } else { 0.0 };
                ic.extend([(m, vm), (s, vs), (gt, vg)]);
            }
        }
        for (e, terms) in [("egp", pos), ("egn", net)] {
            let _ = writeln!(
                out,
                "B{e}{p} 0 {e}{p} I={}\nC{e}{p} {e}{p} 0 {EG_C:e}\nR{e}{p} {e}{p} 0 {EG_R:e}",
                terms.join("\n+ +")
            );
            ic.push((format!("{e}{p}"), 0.0));
        }
    }
    for ch in ic.chunks(8) {
        let v: Vec<String> = ch.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
        let _ = writeln!(out, ".ic {}", v.join(" "));
    }
    out
}

/// `.ic` lines zeroing every gate-energy integrator (`egp<p>`, `egn<p>`)
/// after a `.ic` restart so ngspice's DC operating point does not seed an
/// offset on the restarted segment.
pub fn meter_ic(rails: &[Banked]) -> String {
    let nodes: Vec<String> = rails
        .iter()
        .flat_map(|r| [format!("v(egp{})=0e0", r.ph), format!("v(egn{})=0e0", r.ph)])
        .collect();
    let mut out = String::new();
    for ch in nodes.chunks(8) {
        let _ = writeln!(out, ".ic {}", ch.join(" "));
    }
    out
}

/// Every `blm`, `bls` and `blg` node of `rails`' ballast (the restart's
/// states; not the drives `blw`, which sources set).
pub fn ballast_states(rails: &[Banked], fb: &FinBallast) -> Vec<String> {
    let mut v = Vec::new();
    for r in rails {
        for g in &fb.groups {
            for k in Kind::BOTH {
                v.extend(["blm", "bls", "blg"].map(|pre| node(pre, r.ph, g.bit, k)));
            }
        }
    }
    v
}

/// The vectors of phase `ph`'s ballast [`cycles`] reads.
pub fn vectors(ph: usize) -> Vec<String> {
    vec![
        format!("i(vbal{ph})"),
        format!("v(egp{ph})"),
        format!("v(egn{ph})"),
    ]
}

/// One cycle of one phase's ballast, J.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BalCycle {
    /// Into the groups while they took energy.
    pub delivered: f64,
    /// Back from them.
    pub recovered: f64,
    /// The gate drives' charge energy (`max(−v i, 0)`).
    pub gate: f64,
    /// Their net energy.
    pub gate_net: f64,
}

/// Phase `ph`'s ballast cycles `1 … cycles − 1` from `tab` (the time
/// shifted as [`crate::bank_cosim::cosim_cycles`] reads it).
pub fn cycles(tab: &Table, t: &Timing, ph: usize, n: usize) -> Result<Vec<BalCycle>, String> {
    let time = col(tab, "time")?;
    let v = col(tab, &format!("v(bk{ph})"))?;
    let i = col(tab, &format!("i(vbal{ph})"))?;
    let ep = col(tab, &format!("v(egp{ph})"))?;
    let en = col(tab, &format!("v(egn{ph})"))?;
    let at = |c: &[f64], x: f64| crate::energy::interp(time, c, x);
    (1..n)
        .map(|c| {
            let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
            let pts = span(time, &[v, i], a, b);
            let (mut pos, mut neg) = (0.0, 0.0);
            for w in pts.windows(2) {
                let h = 0.5 * (w[1].0 - w[0].0);
                let (p0, p1) = (w[0].1[0] * w[0].1[1], w[1].1[0] * w[1].1[1]);
                pos += h * (p0.max(0.0) + p1.max(0.0));
                neg += h * ((-p0).max(0.0) + (-p1).max(0.0));
            }
            Ok(BalCycle {
                delivered: pos,
                recovered: neg,
                gate: (at(ep, b) - at(ep, a)) * EG_C,
                gate_net: (at(en, b) - at(en, a)) * EG_C,
            })
        })
        .collect()
}

/// The store lines of a segment's ballast cycles (per phase).
pub fn encode(c: &[Vec<BalCycle>]) -> String {
    let mut out = String::new();
    for (ph, cs) in c.iter().enumerate() {
        for y in cs {
            let _ = writeln!(
                out,
                "b {ph} {:e} {:e} {:e} {:e}",
                y.delivered, y.recovered, y.gate, y.gate_net
            );
        }
    }
    out
}

/// The ballast cycles of a stored segment of `phases` phases of `len`
/// cycles (none if any is missing).
pub fn parse(s: &str, (phases, len): (usize, usize)) -> Option<Vec<Vec<BalCycle>>> {
    let mut out = vec![Vec::new(); phases];
    for l in s.lines().filter(|l| l.starts_with("b ")) {
        let mut w = l.split(' ').skip(1);
        let ph: usize = w.next()?.parse().ok()?;
        let x: Vec<f64> = w.map(|v| v.parse().ok()).collect::<Option<_>>()?;
        (x.len() == 4).then_some(())?;
        out.get_mut(ph)?.push(BalCycle {
            delivered: x[0],
            recovered: x[1],
            gate: x[2],
            gate_net: x[3],
        });
    }
    out.iter().all(|c| c.len() == len).then_some(out)
}
