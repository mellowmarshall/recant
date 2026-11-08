//! The sustainer's controller in the ngspice loop (issue #295, the closed
//! loop): a sampled controller that measures the rail every cycle and sets
//! each harmonic's drive for the next cycle, run by ngspice's own `.control`
//! script while the transient is paused at each cycle's end.
//!
//! **The estimator.** Per banked phase `p`, an integrator per quadrature
//! (`Bq…` into `Cq… = T`): `q_c,k(t) = (1/T) ∫ v cos kωt`, `q_s,k(t) =
//! (1/T) ∫ v sin kωt`, and `q_0 = (1/T) ∫ v`. Their change over one cycle
//! is the exact Fourier coefficient of that cycle's wave (the node's mean,
//! and per harmonic `v = c cos kωt + s sin kωt`, `c = 2Δq_c`, `s = 2Δq_s`):
//! every cycle is measured from all of its own wave, so a load that changes
//! every cycle (alternating data) does not alias. (#18's estimator takes
//! one sample per cycle at a moving phase over 20 cycles: equivalent-time
//! sampling, which aliases a period-2 load.) The script reads the
//! integrators when ngspice stops at the cycle's end (`stop when time =`,
//! a breakpoint), and prints its estimates (`est …` lines, six digits).
//! ngspice does not meet the last scheduled stop: the update after the
//! last cycle, which acts on no measured cycle, is not made.
//!
//! **The update** (every cycle, applied from the next cycle's start): #18's
//! integral update with a proportional term, per harmonic and for the
//! rail's mean, `I ← I + g_i K e`, `J = I + g_p e / H`, `e` the target
//! minus the estimate (the mean's target is `Vdd/2`), `I` from the start
//! drive. `K` is the bank's envelope admittance: for times well inside the
//! envelope time a drive step `ΔJ` moves the harmonic by `ΔJ/K` per
//! cycle (`K_k = 4 W_k/(|V_k|² T)`, `W_k` the harmonic's stored energy at
//! the steady state, Foster's `dB/dω`; for the mean `K_0 = (C₀ +
//! C_REF)/T`). `H` is the one-cycle response, `1/K − j/(kω C_node)`:
//! the node's capacitance answers a step at once, 90° behind, and at the
//! 9th harmonic that part is several times the envelope's (a first run with
//! `H = 1/K` alone diverged on the 9th harmonic from cycle 1). `1/K` is
//! the envelope's growth per cycle; the next measured cycle sees the
//! first-cycle average, which is 0.69-1.05 of `H` with up to 15° of
//! rotation (RK4 of the bank's circuit, k = 1-9), so at `g_p` = 0.25 the
//! next cycle corrects 0.17-0.26 of the error, not exactly `g_p`. The proportional term
//! damps the bank's envelope, and the integral term removes the steady
//! error. The gains are [`GAINS`]. The drive is a behavioral source
//! `Bdrv<p>` reading knob sources (`Vk…`, in µA) that the script sets with
//! `alter` (six digits: a 20-bit DAC).
//!
//! **Its energy.** The sustainer's energy is its metered current
//! ([`crate::bank_cosim_deck`]). The controller's own energy is #18's
//! model per update ([`crate::bank_lock::Controller::per_update`], 20
//! conversions and their multiply-accumulates, about 302 pJ), and this
//! loop updates every cycle: [`crate::bank_loop_run::eta`] counts one
//! update per cycle, far above one phase's `C_T V²` (about 20 pJ). A
//! per-cycle controller cheap enough for η is open (#295).

use crate::bank::{C_REF, Cx, Design};
use crate::bank_cosim::Drive;
use crate::clocks::Timing;
use crate::energy::Table;
use std::fmt::Write as _;

/// The controller's gains per update: the proportional and the integral
/// share of the envelope admittance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gains {
    /// Proportional.
    pub p: f64,
    /// Integral.
    pub i: f64,
}

/// The gains of the measurements: the next cycle corrects a quarter of
/// the error, the integral a twentieth. (A one-pole model of the delayed
/// loop would halve the error each cycle; the run shows a slow ring of the
/// integral term instead, with a period longer than its 20 cycles.)
pub const GAINS: Gains = Gains { p: 0.25, i: 0.05 };

/// The knob sources' unit, A.
const UNIT: f64 = 1e-6;

/// The bank's envelope admittance per harmonic (bank order), then the
/// rail mean's, S (module notes).
pub fn envelope(d: &Design) -> (Vec<f64>, f64) {
    let t = 1.0 / d.pick.f;
    let k = d
        .steady()
        .iter()
        .map(|h| 4.0 * h.stored / (h.v.abs().powi(2) * t))
        .collect();
    (k, (d.c0() + C_REF) / t)
}

/// The one-cycle response of harmonic `k` (envelope admittance `kh`, S) to
/// a drive step, V per A: the node's capacitance answers at once, 90°
/// behind (`−j/(kω (C₀ + C_REF))`, it decays on the envelope time), and the
/// bank's envelope moves by `1/K` per cycle. (Checked against the bank's
/// circuit integrated independently. Until #321's re-review the envelope
/// term was `T/K`, a unit slip that made it 1.5e-8 to 5e-8 of the
/// capacitive term. Both this and the RK4 check take `C_node = C₀ + C_REF`;
/// a ballast trim would need its capacitance here too.)
fn response(d: &Design, kh: f64, k: usize) -> Cx {
    Cx::new(1.0 / kh, -1.0 / (d.w(k) * (d.c0() + C_REF)))
}

/// The absolute-time coordinates `(c, s)` of phase `ph`'s phasor `x` of
/// harmonic `k`: `Re{x e^{jkθ}} = c cos kωt + s sin kωt`.
fn coords(d: &Design, t: &Timing, ph: usize, k: usize, x: Cx) -> (f64, f64) {
    let a = x * Cx::polar(1.0, -d.w(k) * t.peak(ph));
    (a.re, -a.im)
}

/// The phasor of phase `ph` from absolute-time coordinates (the inverse of
/// [`coords`]).
fn phasor(d: &Design, t: &Timing, ph: usize, k: usize, (c, s): (f64, f64)) -> Cx {
    Cx::new(c, -s) * Cx::polar(1.0, d.w(k) * t.peak(ph))
}

/// The deck lines of phase `ph`'s controlled sustainer: the integrators,
/// the knobs at the start drive `start`, the drive into `dr<ph>`.
pub fn lines(d: &Design, t: &Timing, ph: usize, start: &Drive) -> String {
    let mut out = String::new();
    let period = 1.0 / d.pick.f;
    let mut ic = vec![format!("v(q{ph}d)=0")];
    let _ = writeln!(
        out,
        "Bq{ph}d 0 q{ph}d I = v(bk{ph})\nCq{ph}d q{ph}d 0 {period:e}\nRq{ph}d q{ph}d 0 1e15"
    );
    let _ = writeln!(out, "Vk{ph}d k{ph}d 0 DC {:e}", start.dc / UNIT);
    let mut terms = vec![format!("v(k{ph}d)")];
    for (k, j) in d.bank.harmonics().zip(&start.j) {
        let w = d.w(k);
        for (q, f) in [("c", "cos"), ("s", "sin")] {
            let n = format!("{ph}{q}{k}");
            let _ = writeln!(
                out,
                "Bq{n} 0 q{n} I = v(bk{ph})*{f}({w:e}*time)\nCq{n} q{n} 0 {period:e}\nRq{n} q{n} 0 1e15"
            );
            ic.push(format!("v(q{n})=0"));
            terms.push(format!("v(k{n})*{f}({w:e}*time)"));
        }
        let (c, s) = coords(d, t, ph, k, *j);
        let _ = writeln!(
            out,
            "Vk{ph}c{k} k{ph}c{k} 0 DC {:e}\nVk{ph}s{k} k{ph}s{k} 0 DC {:e}",
            c / UNIT,
            s / UNIT
        );
    }
    let _ = writeln!(
        out,
        "Bdrv{ph} 0 dr{ph} I = {UNIT:e}*({})",
        terms.join(" + ")
    );
    for c in ic.chunks(8) {
        let _ = writeln!(out, ".ic {}", c.join(" "));
    }
    out
}

/// The `.control` lines of the controlled phases `phs` (start drives
/// `starts`) over `cycles` cycles with gains `g`: before `tran` and after
/// it (module notes).
pub fn script(
    d: &Design,
    t: &Timing,
    rails: &[(usize, &Drive)],
    cycles: usize,
    g: Gains,
) -> (String, String) {
    let period = 1.0 / d.pick.f;
    let (kh, k0) = envelope(d);
    let mut pre = String::new();
    for (ph, start) in rails {
        let _ = writeln!(pre, "let zp{ph}d = 0\nlet zi{ph}d = {:e}", start.dc / UNIT);
        for (k, j) in d.bank.harmonics().zip(&start.j) {
            let (c, s) = coords(d, t, *ph, k, *j);
            let _ = writeln!(
                pre,
                "let zp{ph}c{k} = 0\nlet zp{ph}s{k} = 0\nlet zi{ph}c{k} = {:e}\nlet zi{ph}s{k} = {:e}",
                c / UNIT,
                s / UNIT
            );
        }
    }
    let _ = writeln!(pre, "stop when time = {period:e}");
    let mut post = String::new();
    for n in 1..cycles {
        let _ = writeln!(post, "let zm = length(time) - 1");
        for (ph, _) in rails {
            let mut est = format!("echo est {ph} {n} $&zd{ph}d");
            // the mean
            let _ = writeln!(
                post,
                "let zx = v(q{ph}d)[zm]\nlet zd{ph}d = zx - zp{ph}d\nlet zp{ph}d = zx\n\
let ze = {:e} - zd{ph}d\nlet zi{ph}d = zi{ph}d + {:e}*ze\nlet zk = zi{ph}d + {:e}*ze\nalter vk{ph}d dc = $&zk",
                d.pick.vdd / 2.0,
                g.i * k0 / UNIT,
                g.p * k0 / UNIT
            );
            for (hk, k) in d.bank.harmonics().enumerate() {
                let (tc, ts) = coords(d, t, *ph, k, d.target(k));
                // the error of both coordinates, then the update: the
                // integral real, the proportional through the inverse of
                // the one-cycle response (module notes)
                let x = |q: &str| format!("{ph}{q}{k}");
                let (xc, xs) = (x("c"), x("s"));
                let gp = (Cx::new(1.0, 0.0) / response(d, kh[hk], k)).scale(g.p / UNIT);
                let gi = g.i * kh[hk] / UNIT;
                let _ = writeln!(
                    post,
                    "let zx = v(q{xc})[zm]\nlet zd{xc} = 2*(zx - zp{xc})\nlet zp{xc} = zx\n\
let zx = v(q{xs})[zm]\nlet zd{xs} = 2*(zx - zp{xs})\nlet zp{xs} = zx\n\
let zec = {tc:e} - zd{xc}\nlet zes = {ts:e} - zd{xs}\n\
let zi{xc} = zi{xc} + {gi:e}*zec\nlet zi{xs} = zi{xs} + {gi:e}*zes\n\
let zk = zi{xc} + {:e}*zec + {:e}*zes\nalter vk{xc} dc = $&zk\n\
let zk = zi{xs} + {:e}*zes - {:e}*zec\nalter vk{xs} dc = $&zk",
                    gp.re, gp.im, gp.re, gp.im
                );
                est.push_str(&format!(" $&zd{xc} $&zd{xs}"));
            }
            let _ = writeln!(post, "{est}");
        }
        if n + 1 < cycles {
            let _ = writeln!(post, "stop when time = {:e}", (n + 1) as f64 * period);
        }
        let _ = writeln!(post, "resume");
    }
    (pre, post)
}

/// The vectors the script of the controlled phases `phs` reads: each
/// phase's integrators (the mean's, then per harmonic both quadratures).
/// A run that keeps only some vectors must keep these
/// ([`crate::s2lal_tran::Run::saved`]).
pub fn reads(d: &Design, phs: &[usize]) -> Vec<String> {
    let mut v = Vec::new();
    for ph in phs {
        v.push(format!("v(q{ph}d)"));
        for k in d.bank.harmonics() {
            v.extend([format!("v(q{ph}c{k})"), format!("v(q{ph}s{k})")]);
        }
    }
    v
}

/// The estimate columns of phase `ph` in a run's table: the update number,
/// the mean, then per harmonic the two coordinates.
pub fn columns(d: &Design, ph: usize) -> Vec<String> {
    let mut v = vec![format!("est{ph}:n"), format!("est{ph}:0")];
    for k in d.bank.harmonics() {
        v.extend([format!("est{ph}:c{k}"), format!("est{ph}:s{k}")]);
    }
    v
}

/// The controller's printed estimates of phase `ph` in ngspice's output
/// `out`, as the columns of [`columns`] in `tab`.
pub fn record(out: &str, d: &Design, ph: usize, tab: &mut Table) -> Result<(), String> {
    let names = columns(d, ph);
    let mut cols = vec![Vec::new(); names.len()];
    let head = format!("est {ph} ");
    // ngspice's progress lines end in carriage returns
    for line in out
        .split(['\n', '\r'])
        .filter_map(|l| l.strip_prefix(&head))
    {
        let v: Vec<f64> = line
            .split_whitespace()
            .map(|w| w.parse::<f64>().map_err(|e| format!("{line}: {e}")))
            .collect::<Result<_, _>>()?;
        if v.len() != names.len() {
            return Err(format!("estimate line `{line}`: {} values", v.len()));
        }
        cols.iter_mut().zip(v).for_each(|(c, x)| c.push(x));
    }
    if cols[0].is_empty() {
        return Err(format!("no estimates of phase {ph}:\n{out}"));
    }
    for (n, c) in names.into_iter().zip(cols) {
        tab.insert(n, c);
    }
    Ok(())
}

/// One update's estimate: the cycle it measured (from 0), the mean, and
/// per harmonic (bank order) the phasor in phase `ph`'s reference.
#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    /// The cycle measured.
    pub cycle: usize,
    /// The rail's mean, V.
    pub mean: f64,
    /// Per harmonic.
    pub v: Vec<Cx>,
}

/// Phase `ph`'s estimates from a run's table.
pub fn estimates(tab: &Table, d: &Design, t: &Timing, ph: usize) -> Result<Vec<Estimate>, String> {
    let names = columns(d, ph);
    let cols: Vec<&[f64]> = names
        .iter()
        .map(|n| crate::s2lal_tran::col(tab, n))
        .collect::<Result<_, _>>()?;
    Ok((0..cols[0].len())
        .map(|r| Estimate {
            cycle: cols[0][r] as usize - 1,
            mean: cols[1][r],
            v: d.bank
                .harmonics()
                .enumerate()
                .map(|(hk, k)| phasor(d, t, ph, k, (cols[2 + 2 * hk][r], cols[3 + 2 * hk][r])))
                .collect(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{Load, PICKS, QModel};
    use crate::bank_cosim::{theta, timing};
    use crate::lal2_prefix as px;

    /// How far H's capacitive term may be from the bank's own one-cycle
    /// response: the model has one fast capacitance, and the RK4 circuit
    /// differs by 3-14% at k = 3-9 and 27% at k = 1.
    const TOL_CAP: f64 = 0.3;
    /// How far H's envelope term (1/K, the growth per cycle) may be from the
    /// circuit's: they agree within about 0.5%, so a wrong K (a 1.3x
    /// scaling) fails.
    const TOL_ENV: f64 = 0.02;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn coordinates_are_the_phasor_in_absolute_time() {
        let (d, t) = (design(), timing(&px::PICKS[0]));
        let x = Cx::new(0.12, -0.05);
        for k in d.bank.harmonics() {
            let (c, s) = coords(&d, &t, 5, k, x);
            for at in [0.0, 0.3 * t.cycle(), 0.91 * t.cycle()] {
                let w = d.w(k) * at;
                let want = (x * Cx::polar(1.0, k as f64 * theta(&t, 5, at))).re;
                assert!((c * w.cos() + s * w.sin() - want).abs() < 1e-12);
            }
            assert!((phasor(&d, &t, 5, k, (c, s)) - x).abs() < 1e-12);
        }
    }

    /// The value of the linear nutmeg expression `expr` (`a + c*x - …`)
    /// with the variables `vars`.
    fn eval(expr: &str, vars: &[(&str, f64)]) -> f64 {
        let value = |t: &str| -> f64 {
            let (c, v) = t
                .split_once('*')
                .map_or((1.0, t), |(c, v)| (c.parse().unwrap(), v));
            let x = vars
                .iter()
                .find(|x| x.0 == v)
                .unwrap_or_else(|| panic!("{v}"))
                .1;
            c * x
        };
        let mut sum = 0.0;
        let mut sign = 1.0;
        for tok in expr.split_whitespace() {
            match tok {
                "+" => sign = 1.0,
                "-" => sign = -1.0,
                t => sum += sign * value(t),
            }
        }
        sum
    }

    #[test]
    fn the_scripts_update_is_the_integral_plus_the_error_through_the_response() {
        // evaluate the script's own update lines for a known error: the
        // drive must be I + g_i K e + g_p e / H, per harmonic
        let (d, t) = (design(), timing(&px::PICKS[0]));
        let start = Drive {
            j: d.bank.harmonics().map(|_| Cx::new(0.0, 0.0)).collect(),
            dc: 0.0,
        };
        let (_, post) = script(&d, &t, &[(3, &start)], 2, GAINS);
        let (kh, _) = envelope(&d);
        let (ec, es) = (1.3e-3, -0.7e-3);
        for (hk, k) in d.bank.harmonics().enumerate() {
            let line = |head: &str| {
                post.lines()
                    .find_map(|l| l.strip_prefix(&format!("let zk = zi3{head}{k} + ")))
                    .map(|r| format!("zi + {r}"))
                    .unwrap_or_else(|| panic!("{head}{k}"))
            };
            // the integral state before this update's own step
            let gi = GAINS.i * kh[hk];
            let vars = [("zi", 0.0), ("zec", ec), ("zes", es)];
            let (c, s) = (
                eval(&line("c"), &vars) * UNIT,
                eval(&line("s"), &vars) * UNIT,
            );
            // ΔJ = g_p E / H in phasor coordinates (J = c − j s)
            let want = (Cx::new(ec, -es) / response(&d, kh[hk], k)).scale(GAINS.p);
            assert!(
                (c - want.re).abs() < 1e-9 * want.abs(),
                "k={k} c {c} {want:?}"
            );
            assert!(
                (s + want.im).abs() < 1e-9 * want.abs(),
                "k={k} s {s} {want:?}"
            );
            // and the integral step is g_i K e on each coordinate
            for (q, e, var) in [("c", ec, "zec"), ("s", es, "zes")] {
                let head = format!("let zi3{q}{k} = ");
                let expr = post
                    .lines()
                    .find_map(|l| l.strip_prefix(&head))
                    .unwrap_or_else(|| panic!("{head}"));
                let name = format!("zi3{q}{k}");
                let vars = [(name.as_str(), 0.0), (var, e)];
                let got = eval(expr, &vars) * UNIT;
                assert!(
                    (got - gi * e).abs() < 1e-9 * (gi * e).abs(),
                    "k={k} {q}: {got}"
                );
            }
        }
        // the rail mean: I ← I + g_i K₀ e, J = I + g_p K₀ e
        let k0 = (d.c0() + C_REF) * d.pick.f;
        let e0 = 2.1e-3;
        let first = |head: &str| {
            post.lines()
                .find_map(|l| l.strip_prefix(head))
                .unwrap_or_else(|| panic!("{head}"))
        };
        let i0 = eval(first("let zi3d = "), &[("zi3d", 0.0), ("ze", e0)]) * UNIT;
        let j0 = eval(first("let zk = "), &[("zi3d", 0.0), ("ze", e0)]) * UNIT;
        assert!((i0 - GAINS.i * k0 * e0).abs() < 1e-9 * i0.abs(), "{i0}");
        assert!((j0 - GAINS.p * k0 * e0).abs() < 1e-9 * j0.abs(), "{j0}");
    }

    /// The node's harmonic `k` over the first two cycles after a unit drive
    /// step at harmonic `k` from rest (the response is linear, so it adds
    /// to any steady state): the bank's BVD branches, its static
    /// capacitance and #18's load as a capacitance, integrated by RK4.
    fn simulated(d: &Design, k: usize) -> (Cx, Cx) {
        let (w, t) = (d.w(k), 1.0 / d.pick.f);
        let c_node = d.c0() + C_REF;
        let steps = 40_000;
        let h = 2.0 * t / steps as f64;
        // state: v, then per resonator the motional current and its
        // capacitor's voltage
        let deriv = |time: f64, x: &[f64]| -> Vec<f64> {
            let mut dx = vec![0.0; x.len()];
            let mut i = (w * time).cos();
            for (m, r) in d.res.iter().enumerate() {
                let (im, vc) = (x[1 + 2 * m], x[2 + 2 * m]);
                i -= im;
                dx[1 + 2 * m] = (x[0] - r.rm * im - vc) / r.lm;
                dx[2 + 2 * m] = im / r.cm;
            }
            dx[0] = i / c_node;
            dx
        };
        let mut x = vec![0.0; 1 + 2 * d.res.len()];
        let mut v = [Cx::default(); 2];
        for n in 0..steps {
            let time = n as f64 * h;
            let k1 = deriv(time, &x);
            let step = |a: &[f64], b: &[f64], s: f64| -> Vec<f64> {
                a.iter().zip(b).map(|(p, q)| p + s * q).collect()
            };
            let k2 = deriv(time + 0.5 * h, &step(&x, &k1, 0.5 * h));
            let k3 = deriv(time + 0.5 * h, &step(&x, &k2, 0.5 * h));
            let k4 = deriv(time + h, &step(&x, &k3, h));
            let v0 = x[0];
            for j in 0..x.len() {
                x[j] += h / 6.0 * (k1[j] + 2.0 * k2[j] + 2.0 * k3[j] + k4[j]);
            }
            // (2/T) ∫ v e^{−jkωt} over each cycle, trapezoid
            let mid = |a: f64, ta: f64| Cx::polar(a, -w * ta);
            let c = (mid(v0, time) + mid(x[0], time + h)).scale(h / t);
            v[(time / t) as usize % 2] = v[(time / t) as usize % 2] + c;
        }
        (v[0], v[1])
    }

    #[test]
    fn the_one_cycle_response_matches_the_banks_own_response() {
        // the controller's H against the bank's circuit integrated
        // independently: its capacitive part is the first cycle's
        // immediate answer, its envelope part the next cycle's growth
        let d = design();
        let (kh, _) = envelope(&d);
        for (hk, k) in d.bank.harmonics().enumerate() {
            let h = response(&d, kh[hk], k);
            let (first, second) = simulated(&d, k);
            let (cap, grow) = (first.im, (second - first).re);
            eprintln!(
                "k={k}: H {h:?}; first cycle {first:?}, growth {:?}",
                second - first
            );
            assert!(
                (cap / h.im - 1.0).abs() < TOL_CAP,
                "k={k}: capacitive {cap:e} vs {:e}",
                h.im
            );
            assert!(
                (grow / h.re - 1.0).abs() < TOL_ENV,
                "k={k}: envelope {grow:e} vs {:e}",
                h.re
            );
        }
    }

    #[test]
    fn the_script_updates_every_cycle_and_the_estimates_read_back() {
        let (d, t) = (design(), timing(&px::PICKS[0]));
        let start = Drive {
            j: d.bank.harmonics().map(|_| Cx::new(1e-6, 0.0)).collect(),
            dc: 0.0,
        };
        let (pre, post) = script(&d, &t, &[(3, &start)], 4, GAINS);
        assert!(pre.ends_with(&format!("stop when time = {:e}\n", t.cycle())));
        assert_eq!(post.matches("resume").count(), 3);
        assert_eq!(post.matches("stop when").count(), 2);
        assert_eq!(post.matches("alter vk3").count(), 3 * (1 + 2 * 5));
        assert_eq!(post.matches("echo est 3 ").count(), 3);
        let text = lines(&d, &t, 3, &start);
        assert!(text.contains("Bdrv3 0 dr3 I = 1e-6*(v(k3d) + v(k3c1)*cos("));
        assert_eq!(
            text.matches("\nCq3").count() + text.starts_with("Cq3") as usize,
            11
        );
        // an estimate line round-trips to the phasor it states
        let x = d.target(3);
        let (c, s) = coords(&d, &t, 3, 3, x);
        let mut line = format!("est 3 2 {:e}", 0.35);
        for k in d.bank.harmonics() {
            let (a, b) = if k == 3 { (c, s) } else { (0.0, 0.0) };
            line.push_str(&format!(" {a:e} {b:e}"));
        }
        let mut tab = Table::new();
        record(&format!("noise\rnoise\r{line}\n"), &d, 3, &mut tab).unwrap();
        let e = estimates(&tab, &d, &t, 3).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].cycle, 1);
        assert!((e[0].v[1] - x).abs() < 1e-12 && e[0].v[0].abs() == 0.0);
        assert!(record("nothing", &d, 3, &mut tab).is_err());
        // every vector the script reads is one [`reads`] names
        let two = script(&d, &t, &[(3, &start), (5, &start)], 4, GAINS);
        let want = reads(&d, &[3, 5]);
        let mut got: Vec<&str> = two
            .1
            .split(|c: char| c.is_whitespace() || c == '=')
            .filter(|w| w.starts_with("v("))
            .map(|w| w.split_once('[').map_or(w, |x| x.0))
            .collect();
        got.sort_unstable();
        got.dedup();
        let mut named: Vec<&str> = want.iter().map(String::as_str).collect();
        named.sort_unstable();
        assert_eq!(got, named);
    }
}
