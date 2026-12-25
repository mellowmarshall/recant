//! Time-domain run of one phase's bank ([`crate::bank`]) over a per-cycle
//! load plan, with its sustainer (issue #18, slice 3).
//!
//! **Method.** The circuit is linear between load changes, and the
//! sustainer's currents are sinusoids at the harmonics, so each time step
//! is exact: `x(t + h) = Φ x(t) + Σ_k G_k z_k(t)` with `Φ = e^{A h}` and
//! `G_k` the response to harmonic `k`'s unit cosine, both from the matrix
//! exponential of the augmented system (state plus a rotating pair per
//! harmonic). The stiff `R`–`C` loads (`τ_s` of picoseconds against
//! nanosecond steps) are then no problem. The run starts in the bank's
//! steady state with the trim loads ([`Design::steady`]), so no Q-long
//! settling is simulated. Energies are trapezoid sums over the steps
//! (exact for trigonometric polynomials up to half the steps per cycle).
//!
//! **State.** The node voltage, each resonator's motional current and
//! motional-capacitor voltage, and the data load's and the ballast's
//! capacitor voltages.
//!
//! **Load changes** happen at the low plateau's centre (`θ = π`), where a
//! 2LAL stage's inputs move and its output wires rest at 0: stages that
//! join come in at 0 V and share charge with the load's capacitor, stages
//! that leave take their charge with them and are discharged by their
//! helper clamps; both losses are counted ([`Cycle::shared`]).

use crate::bank::{Cx, Design, Load};
use crate::bank_lock::Sustainer;
use std::collections::HashMap;
use std::f64::consts::PI;

/// The loads of one cycle: data load and ballast capacitance, F.
pub type Loads = (f64, f64);

/// What one cycle of a run did.
#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    /// Data load and ballast, F.
    pub loads: Loads,
    /// The node's harmonic phasors over the cycle, harmonic order.
    pub v: Vec<Cx>,
    /// The node's mean voltage over the cycle.
    pub mean: f64,
    /// The largest distance of the node from the bank's target wave, V.
    pub wave_err: f64,
    /// Loss in the motional resistances, J.
    pub res: f64,
    /// Loss in the data load's resistance (the logic's own), J.
    pub cell: f64,
    /// Loss in the ballast's resistance, J.
    pub ballast_rc: f64,
    /// Energy into the data load while it took energy, J.
    pub delivered: f64,
    /// Energy out of the data load while it gave energy back, J.
    pub recovered: f64,
    /// Net energy the sustainer put into the node, J.
    pub sustained: f64,
    /// Charge-sharing loss at the load change, J.
    pub shared: f64,
    /// Energy stored in the circuit at the cycle's end, J.
    pub stored: f64,
    /// Whether the controller updated at this cycle's end.
    pub updated: bool,
}

/// A run: the bank, its trim, the per-cycle loads, the sustainer and the
/// steps per cycle.
pub struct Plan<'a> {
    /// The bank (its trim loads set the start).
    pub design: &'a Design,
    /// The stage time constant `R_on c_s` of data load and ballast, s.
    pub tau: f64,
    /// The loads of each cycle.
    pub cycles: &'a [Loads],
    /// The sustainer.
    pub sustainer: &'a Sustainer,
    /// Time steps per cycle (a multiple of the controller's samples).
    pub steps: usize,
    /// A drift of every resonator's series resonance from the trim, ppm
    /// (a temperature change: LiNbO₃'s TCF is about −70 to −90 ppm/K [I]);
    /// the controller keeps the trim's model.
    pub drift_ppm: f64,
}

/// One exact step for one pair of loads.
struct Stepper {
    phi: Vec<f64>,
    /// Per harmonic: the responses to a unit cosine and to a unit sine
    /// starting at phase 0 of the step, as columns `[cos | sin]`.
    g: Vec<[Vec<f64>; 2]>,
}

/// The state's size for `r` resonators.
fn size(r: usize) -> usize {
    3 + 2 * r
}

/// The system matrix (row-major) for the loads `l` and the input column.
fn system(d: &Design, l: (Load, Load)) -> (Vec<f64>, Vec<f64>) {
    let r = d.res.len();
    let n = size(r);
    let mut a = vec![0.0; n * n];
    let c0 = d.c0();
    let (il, ib) = (n - 2, n - 1);
    for (m, res) in d.res.iter().enumerate() {
        let (i, vc) = (1 + 2 * m, 2 + 2 * m);
        a[i] = -1.0 / c0; // node: −i_m / C₀
        a[i * n] = 1.0 / res.lm;
        a[i * n + i] = -res.rm / res.lm;
        a[i * n + vc] = -1.0 / res.lm;
        a[vc * n + i] = 1.0 / res.cm;
    }
    for (idx, load) in [(il, l.0), (ib, l.1)] {
        if load.c == 0.0 {
            continue;
        }
        let g = 1.0 / load.r();
        a[0] -= g / c0;
        a[idx] += g / c0;
        a[idx * n] = g / load.c;
        a[idx * n + idx] = -g / load.c;
    }
    let mut b = vec![0.0; n];
    b[0] = 1.0 / c0;
    (a, b)
}

/// `e^{M}` of an `n × n` matrix into `buf[1]` (scaling and squaring, Taylor terms).
fn expm_into(m: &[f64], n: usize, buf: &mut [Vec<f64>; 4]) {
    let [a, out, term, tmp] = buf;
    let norm = (0..n)
        .map(|j| (0..n).map(|i| m[i * n + j].abs()).sum::<f64>())
        .fold(0.0, f64::max);
    let s = if norm > 0.5 {
        (norm / 0.5).log2().ceil() as i32
    } else {
        0
    };
    let scale = 0.5f64.powi(s);
    for (dst, &src) in a.iter_mut().zip(m) {
        *dst = src * scale;
    }
    set_identity(out, n);
    set_identity(term, n);
    for t in 1..=20 {
        matmul_into(term, a, tmp, n);
        let td = t as f64;
        let (mut max_t, mut max_o, mut changed) = (0.0f64, 0.0f64, false);
        for (o, x) in out.iter_mut().zip(tmp.iter_mut()) {
            *x /= td;
            max_t = max_t.max(x.abs());
            let next = *o + *x;
            changed |= next != *o;
            *o = next;
            max_o = max_o.max(next.abs());
        }
        std::mem::swap(term, tmp);
        if !changed && max_t <= 1e-16 * max_o {
            break;
        }
    }
    for _ in 0..s {
        matmul_into(out, out, tmp, n);
        std::mem::swap(out, tmp);
    }
}

/// `e^{M}` of an `n × n` matrix (scaling and squaring, Taylor terms).
fn expm(m: &[f64], n: usize) -> Vec<f64> {
    let mut buf = std::array::from_fn(|_| vec![0.0; n * n]);
    expm_into(m, n, &mut buf);
    let [_, out, _, _] = buf;
    out
}

fn set_identity(m: &mut [f64], n: usize) {
    m.fill(0.0);
    (0..n).for_each(|i| m[i * n + i] = 1.0);
}

fn matmul_into(a: &[f64], b: &[f64], c: &mut [f64], n: usize) {
    c.fill(0.0);
    for (a_row, c_row) in a.chunks_exact(n).zip(c.chunks_exact_mut(n)) {
        for (b_row, &x) in b.chunks_exact(n).zip(a_row) {
            if x != 0.0 {
                for (cj, &bj) in c_row.iter_mut().zip(b_row) {
                    *cj += x * bj;
                }
            }
        }
    }
}

impl Stepper {
    fn new(d: &Design, l: (Load, Load), h: f64) -> Stepper {
        let (a, b) = system(d, l);
        let n = b.len();
        let m = n + 2;
        let mut aug = vec![0.0; m * m];
        for i in 0..n {
            for j in 0..n {
                aug[i * m + j] = a[i * n + j] * h;
            }
            aug[i * m + n] = b[i] * h;
        }
        let mut buf = std::array::from_fn(|_| vec![0.0; m * m]);
        let mut phi = None;
        let g = d
            .bank
            .harmonics()
            .map(|k| {
                let nu = d.w(k);
                aug[n * m + n + 1] = -nu * h;
                aug[(n + 1) * m + n] = nu * h;
                expm_into(&aug, m, &mut buf);
                let e = &buf[1];
                if phi.is_none() {
                    let mut p = Vec::with_capacity(n * n);
                    for i in 0..n {
                        p.extend_from_slice(&e[i * m..i * m + n]);
                    }
                    phi = Some(p);
                }
                let cos = (0..n).map(|i| e[i * m + n]).collect();
                let sin = (0..n).map(|i| -e[i * m + n + 1]).collect();
                [cos, sin]
            })
            .collect();
        let phi = phi.unwrap_or_else(|| expm(&a.iter().map(|x| x * h).collect::<Vec<_>>(), n));
        Stepper { phi, g }
    }
}

/// The circuit's stored energy in state `x` with loads `l`, J.
fn stored(d: &Design, x: &[f64], l: Loads) -> f64 {
    let n = x.len();
    let mut w = 0.5 * d.c0() * x[0] * x[0];
    for (m, r) in d.res.iter().enumerate() {
        w += 0.5 * r.lm * x[1 + 2 * m].powi(2) + 0.5 * r.cm * x[2 + 2 * m].powi(2);
    }
    w + 0.5 * l.0 * x[n - 2].powi(2) + 0.5 * l.1 * x[n - 1].powi(2)
}

/// The start: the steady state with the trim loads, at `θ = 0` (node,
/// then each resonator's motional current and capacitor voltage, then the
/// data load's and the ballast's capacitor voltages).
pub fn start(d: &Design) -> Vec<f64> {
    let r = d.res.len();
    let n = size(r);
    let dc = d.pick.vdd / 2.0;
    let mut x = vec![0.0; n];
    x[0] = dc;
    for m in 0..r {
        x[2 + 2 * m] = dc;
    }
    x[n - 2] = dc;
    x[n - 1] = dc;
    for h in d.steady() {
        let w = d.w(h.k);
        x[0] += h.v.re;
        for (m, (res, i)) in d.res.iter().zip(&h.i).enumerate() {
            x[1 + 2 * m] += i.re;
            x[2 + 2 * m] += (*i / Cx::new(0.0, w * res.cm)).re;
        }
        for (idx, load) in [(n - 2, d.trim.0), (n - 1, d.trim.1)] {
            x[idx] += (h.v / Cx::new(1.0, w * load.tau)).re;
        }
    }
    x
}

/// Run the plan from the steady state ([`start`]); one record per cycle.
pub fn run(p: &Plan) -> Vec<Cycle> {
    run_from(p, start(p.design), true)
}

/// Run the plan from the state `x0` (the order of [`start`]), the
/// sustainer's currents on (`drive`) or off: a cold ring-up from zeros, or
/// a coast-down from the steady state (issue #1068); one record per cycle.
pub fn run_from(p: &Plan, x0: Vec<f64>, drive: bool) -> Vec<Cycle> {
    let d = p.design;
    assert_eq!(
        p.steps % p.sustainer.controller.samples,
        0,
        "samples on steps"
    );
    let plant = d.shifted(p.drift_ppm);
    let n = size(d.res.len());
    let h = 1.0 / d.pick.f / p.steps as f64;
    let steps_f = p.steps as f64;
    let harmonics: Vec<usize> = d.bank.harmonics().collect();
    let nh = harmonics.len();
    let res_rm: Vec<f64> = plant.res.iter().map(|rr| rr.rm).collect();
    let load = |c: f64| Load { c, tau: p.tau };

    let n_pts = p.steps + 1;
    let mut cs_tab = vec![0.0; n_pts * nh];
    let mut sn_tab = vec![0.0; n_pts * nh];
    let target_tab: Vec<f64> = (0..p.steps)
        .map(|s| d.target_at(2.0 * PI * s as f64 / steps_f))
        .collect();
    for s in 0..n_pts {
        let theta = 2.0 * PI * s as f64 / steps_f;
        let base = s * nh;
        for (hk, &k) in harmonics.iter().enumerate() {
            let kt = k as f64 * theta;
            cs_tab[base + hk] = kt.cos();
            sn_tab[base + hk] = kt.sin();
        }
    }

    let mut cache: HashMap<(u64, u64), Stepper> = HashMap::new();
    assert_eq!(x0.len(), n, "one value per state");
    let mut x = x0;
    let mut y = vec![0.0; n];
    let mut ctl = p.sustainer.start(d);
    let mut ctl_coeffs = vec![(0.0, 0.0); nh];
    let mut i_s_tab = vec![0.0; n_pts];
    let fill_ctl = |ctl: &crate::bank_lock::Ctl, coeffs: &mut [(f64, f64)], i_s: &mut [f64]| {
        for (hk, slot) in coeffs.iter_mut().enumerate() {
            *slot = if drive {
                ctl.coefficients(hk)
            } else {
                (0.0, 0.0)
            };
        }
        for (s, slot) in i_s.iter_mut().enumerate() {
            let base = s * nh;
            let mut sum = 0.0;
            for hk in 0..nh {
                let (a, b) = coeffs[hk];
                sum += a * cs_tab[base + hk] + b * sn_tab[base + hk];
            }
            *slot = sum;
        }
    };
    fill_ctl(&ctl, &mut ctl_coeffs, &mut i_s_tab);

    let mut loads = (d.trim.0.c, d.trim.1.c);
    let mut gl = conductance(load(loads.0));
    let mut gb = conductance(load(loads.1));
    let mut out = Vec::with_capacity(p.cycles.len());
    let mut steps = 0u64;
    let powers = |x: &[f64], gl: f64, gb: f64, i_s: f64| -> [f64; 5] {
        let (il, ib) = ((x[0] - x[n - 2]) * gl, (x[0] - x[n - 1]) * gb);
        let mut res = 0.0;
        for (m, &rm) in res_rm.iter().enumerate() {
            let im = x[1 + 2 * m];
            res += rm * im * im;
        }
        [res, joule(il, gl), joule(ib, gb), x[0] * il, x[0] * i_s]
    };
    let half_steps = p.steps / 2;
    let half_h = 0.5 * h;
    let stepper = |l: Loads| Stepper::new(&plant, (load(l.0), load(l.1)), h);
    for (ci, &next) in p.cycles.iter().enumerate() {
        let mut c = Cycle {
            loads: next,
            v: vec![Cx::default(); nh],
            mean: 0.0,
            wave_err: 0.0,
            res: 0.0,
            cell: 0.0,
            ballast_rc: 0.0,
            delivered: 0.0,
            recovered: 0.0,
            sustained: 0.0,
            shared: 0.0,
            stored: 0.0,
            updated: false,
        };
        let mut prev: Option<[f64; 5]> = None;
        let key0 = (loads.0.to_bits(), loads.1.to_bits());
        let (mut st, st_next) = if next != loads {
            let key1 = (next.0.to_bits(), next.1.to_bits());
            cache.entry(key0).or_insert_with(|| stepper(loads));
            cache.entry(key1).or_insert_with(|| stepper(next));
            (&cache[&key0], &cache[&key1])
        } else {
            let s: &Stepper = cache.entry(key0).or_insert_with(|| stepper(loads));
            (s, s)
        };
        for s in 0..=p.steps {
            let i_s = i_s_tab[s];
            let mut now = powers(&x, gl, gb, i_s);
            if let Some(pv) = prev {
                c.res += half_h * (pv[0] + now[0]);
                c.cell += half_h * (pv[1] + now[1]);
                c.ballast_rc += half_h * (pv[2] + now[2]);
                let pl = half_h * (pv[3] + now[3]);
                if pl > 0.0 {
                    c.delivered += pl;
                } else {
                    c.recovered -= pl;
                }
                c.sustained += half_h * (pv[4] + now[4]);
            }
            if s == half_steps && next != loads {
                c.shared = switch(&mut x, d.c0(), loads, next);
                loads = next;
                gl = conductance(load(loads.0));
                gb = conductance(load(loads.1));
                st = st_next;
                now = powers(&x, gl, gb, i_s);
            }
            prev = Some(now);
            if s == p.steps {
                break;
            }
            steps += 1;
            if let Some(j) = ctl.sample_at(ci, s, p.steps) {
                ctl.record(j, x[0]);
            }
            let x0 = x[0];
            c.mean += x0 / steps_f;
            let err = (x0 - target_tab[s]).abs();
            if err > c.wave_err {
                c.wave_err = err;
            }
            let base = s * nh;
            let mag = 2.0 * x0 / steps_f;
            for (hk, hv) in c.v.iter_mut().enumerate() {
                hv.re += mag * cs_tab[base + hk];
                hv.im -= mag * sn_tab[base + hk];
            }
            for (row, yi) in st.phi.chunks_exact(n).zip(&mut y) {
                *yi = row.iter().zip(&x).map(|(a, b)| a * b).sum();
            }
            for (hk, &(a, b)) in ctl_coeffs.iter().enumerate() {
                let (cs, sn) = (cs_tab[base + hk], sn_tab[base + hk]);
                let [gc, gs] = &st.g[hk];
                let (u, w) = (a * cs + b * sn, b * cs - a * sn);
                for ((yi, c), s) in y.iter_mut().zip(gc).zip(gs) {
                    *yi += u * c + w * s;
                }
            }
            std::mem::swap(&mut x, &mut y);
        }
        if (ci + 1) % p.sustainer.update_cycles == 0 {
            ctl.update(d);
            fill_ctl(&ctl, &mut ctl_coeffs, &mut i_s_tab);
            c.updated = true;
        }
        c.stored = stored(&plant, &x, loads);
        out.push(c);
    }
    recant_meter::charge(recant_meter::Unit::Bank, steps);
    out
}

/// The conductance of load `l` (0 for none).
fn conductance(l: Load) -> f64 {
    if l.c == 0.0 { 0.0 } else { 1.0 / l.r() }
}

/// Change the loads in state `x` (node first, the loads' capacitors
/// last) from `from` to `to` at a node capacitance `c0`: leaving stages take
/// their charge (their clamps discharge it), joining ones come in at 0 V,
/// and the node and both loads, joined by picosecond paths, reach one
/// voltage at once. The energy lost, J.
fn switch(x: &mut [f64], c0: f64, from: Loads, to: Loads) -> f64 {
    let n = x.len();
    let (il, ib) = (n - 2, n - 1);
    let mut lost = 0.0;
    let mut q = c0 * x[0];
    let mut before = 0.5 * c0 * x[0] * x[0];
    for (i, f, t) in [(il, from.0, to.0), (ib, from.1, to.1)] {
        let kept = f.min(t);
        lost += 0.5 * (f - kept) * x[i] * x[i];
        q += kept * x[i];
        before += 0.5 * kept * x[i] * x[i];
    }
    let ct = c0 + to.0 + to.1;
    let v = q / ct;
    for i in [0, il, ib] {
        x[i] = v;
    }
    lost + before - 0.5 * ct * v * v
}

/// The power `i²/g` in a conductance `g` carrying `i` (0 for none).
fn joule(i: f64, g: f64) -> f64 {
    if g == 0.0 { 0.0 } else { i * i / g }
}

/// The stored energy at a run's start (the steady state with the trim
/// loads) in the plant drifted by `drift_ppm`, J.
pub fn stored_at_start(d: &Design, drift_ppm: f64) -> f64 {
    stored(&d.shifted(drift_ppm), &start(d), (d.trim.0.c, d.trim.1.c))
}

#[cfg(test)]
#[path = "bank_sim_tests.rs"]
mod tests;
