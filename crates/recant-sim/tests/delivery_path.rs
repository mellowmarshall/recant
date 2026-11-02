//! Checks the delivery path's inductance model (series combination, the
//! tank-to-die voltage division, the resonance shift and the loaded Q)
//! against a phasor solution of the whole network and an RK4 integration of
//! its circuit equations, neither of which shares code with the model.

use recant_sim::delivery::{
    DeliveredTank, Mode, Segment, die_voltage_ratio, loaded_q, path_reactance_ohm,
    series_inductance_h, series_resistance_ohm,
};
use std::f64::consts::PI;

fn assert_close(actual: f64, expected: f64, rel: f64) {
    let err = ((actual - expected) / expected).abs();
    assert!(
        err <= rel,
        "actual {actual} expected {expected} (relative error {err} > {rel})"
    );
}

/// A complex number, written out here so the test shares no arithmetic with
/// the model.
#[derive(Debug, Clone, Copy)]
struct Cx(f64, f64);

impl Cx {
    fn add(self, o: Cx) -> Cx {
        Cx(self.0 + o.0, self.1 + o.1)
    }
    fn mul(self, o: Cx) -> Cx {
        Cx(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn inv(self) -> Cx {
        let d = self.0 * self.0 + self.1 * self.1;
        Cx(self.0 / d, -self.1 / d)
    }
    fn div(self, o: Cx) -> Cx {
        self.mul(o.inv())
    }
    fn abs(self) -> f64 {
        (self.0 * self.0 + self.1 * self.1).sqrt()
    }
}

/// The network of `DeliveredTank`, with the tank inductor's loss as an
/// explicit series resistance `r_t`.
#[derive(Debug, Clone, Copy)]
struct Net {
    lt: f64,
    rt: f64,
    ct: f64,
    r: f64,
    lp: f64,
    cl: f64,
}

impl Net {
    fn path_branch(&self, w: f64) -> Cx {
        Cx(self.r, w * self.lp).add(Cx(0.0, w * self.cl).inv())
    }
    /// Admittance seen from the tank node: `L_t + r_t`, `C_t` and the path
    /// branch in parallel.
    fn y_in(&self, w: f64) -> Cx {
        Cx(self.rt, w * self.lt)
            .inv()
            .add(Cx(0.0, w * self.ct))
            .add(self.path_branch(w).inv())
    }
    /// Input admittance at a complex frequency `s`.
    fn y_s(&self, s: Cx) -> Cx {
        let branch = Cx(self.r, 0.0)
            .add(s.mul(Cx(self.lp, 0.0)))
            .add(s.mul(Cx(self.cl, 0.0)).inv());
        Cx(self.rt, 0.0)
            .add(s.mul(Cx(self.lt, 0.0)))
            .inv()
            .add(s.mul(Cx(self.ct, 0.0)))
            .add(branch.inv())
    }
    /// Phasors `(V_t, I_L, I_b, V_d)` for a 1 A drive into the tank node.
    fn solve(&self, w: f64) -> (Cx, Cx, Cx, Cx) {
        let vt = self.y_in(w).inv();
        let il = vt.div(Cx(self.rt, w * self.lt));
        let ib = vt.div(self.path_branch(w));
        let vd = ib.div(Cx(0.0, w * self.cl));
        (vt, il, ib, vd)
    }
    /// Every frequency (rad/s) from 1 MHz to 1 THz where the input
    /// admittance turns real with `Im Y` going from − to +: a log scan, then
    /// bisection. (The + to − passes are the poles at the path resonance.)
    fn resonances_w(&self) -> Vec<f64> {
        let im = |w: f64| self.y_in(w).1;
        let step = 1.0005;
        let mut out = Vec::new();
        let mut w = 2.0 * PI * 1e6;
        while w < 2.0 * PI * 1e12 {
            if im(w) < 0.0 && im(w * step) >= 0.0 {
                let (mut lo, mut hi) = (w, w * step);
                for _ in 0..200 {
                    let mid = 0.5 * (lo + hi);
                    if im(mid) < 0.0 { lo = mid } else { hi = mid }
                }
                out.push(0.5 * (lo + hi));
            }
            w *= step;
        }
        out
    }
    /// The frequency (rad/s) of the peak of `|Z_in|` near `w`, by golden
    /// section.
    fn impedance_peak_w(&self, w: f64) -> f64 {
        let z = |w: f64| self.y_in(w).inv().abs();
        let (mut a, mut b) = (w * 0.99, w * 1.01);
        let g = (5.0_f64.sqrt() - 1.0) / 2.0;
        for _ in 0..200 {
            let c = b - g * (b - a);
            let d = a + g * (b - a);
            if z(c) > z(d) { b = d } else { a = c }
        }
        0.5 * (a + b)
    }
    /// `Q = ω·W/P` from the phasors: time-averaged stored energy over
    /// dissipated power.
    fn q_at(&self, w: f64) -> f64 {
        let (vt, il, ib, vd) = self.solve(w);
        let sq = |x: Cx| x.abs() * x.abs();
        let stored =
            0.25 * (self.ct * sq(vt) + self.lt * sq(il) + self.lp * sq(ib) + self.cl * sq(vd));
        let lost = 0.5 * (self.rt * sq(il) + self.r * sq(ib));
        w * stored / lost
    }
}

/// The tank inductance that resonates `C_t + C_L` at `f` with no path.
fn design_lt(f: f64, ct: f64, cl: f64) -> f64 {
    let w = 2.0 * PI * f;
    1.0 / (w * w * (ct + cl))
}

/// Realistic grid (#2 §4.6, #90 finding 4): 250 MHz – 1 GHz designs, C_L
/// 50–100 pF, L_path 0.5–2 nH, tank-side capacitance 0, ½ and 2 × C_L.
fn grid() -> Vec<DeliveredTank> {
    let mut out = Vec::new();
    for f in [250e6, 500e6, 1e9] {
        for cl in [50e-12, 100e-12] {
            for lp in [0.5e-9, 1e-9, 2e-9] {
                for ct in [0.0, 0.5 * cl, 2.0 * cl] {
                    out.push(DeliveredTank {
                        tank_h: design_lt(f, ct, cl),
                        tank_f: ct,
                        path_ohm: 0.05,
                        path_h: lp,
                        load_f: cl,
                    });
                }
            }
        }
    }
    out
}

fn net(t: &DeliveredTank, rt: f64, r: f64) -> Net {
    Net {
        lt: t.tank_h,
        rt,
        ct: t.tank_f,
        r,
        lp: t.path_h,
        cl: t.load_f,
    }
}

/// Parallel elements combine as parallel inductors (`1/L = Σ 1/L_k`) and
/// segments add in series; the reactance is `ωL`, not `f·L`.
#[test]
fn path_inductance_combines_and_reacts() {
    let path = [
        Segment {
            ohm: 0.1,
            henry: 0.3e-9,
            parallel: 1,
        },
        Segment {
            ohm: 0.02,
            henry: 0.05e-9,
            parallel: 40,
        },
        Segment {
            ohm: 0.05,
            henry: 0.02e-9,
            parallel: 400,
        },
    ];
    let parallel = |l: f64, n: u32| 1.0 / (0..n).map(|_| 1.0 / l).sum::<f64>();
    let expected = parallel(0.3e-9, 1) + parallel(0.05e-9, 40) + parallel(0.02e-9, 400);
    assert_close(
        series_inductance_h(&path).expect("segments"),
        expected,
        1e-12,
    );
    assert_close(expected, 0.30130e-9, 1e-12);
    assert_close(
        series_resistance_ohm(&path).expect("segments"),
        0.100625,
        1e-12,
    );
    assert!(
        series_inductance_h(&[Segment {
            ohm: 1.0,
            henry: 1e-9,
            parallel: 0
        }])
        .is_none()
    );
    // 1 nH at 159.155 MHz: 1 Ω
    assert_close(path_reactance_ohm(159.154_943e6, 1e-9), 1.0, 1e-8);
    let z = Cx(0.1, 0.0).add(Cx(0.0, 2.0 * PI * 250e6 * expected));
    assert_close(path_reactance_ohm(250e6, expected), z.1, 1e-12);
}

/// Both modes of a tank, in-phase first (both underdamped).
fn modes(t: &DeliveredTank, q_tank: f64) -> Vec<Mode> {
    let m = t.modes(q_tank).expect("converges");
    std::iter::once(m.in_phase.expect("underdamped"))
        .chain(m.antiphase)
        .collect()
}

fn in_phase(t: &DeliveredTank, q_tank: f64) -> Mode {
    modes(t, q_tank)[0]
}

fn antiphase(t: &DeliveredTank, q_tank: f64) -> Mode {
    modes(t, q_tank)[1]
}

/// The lossy network: the tank loss a fixed `r_t = ω₀·L_t/Q_tank`, with
/// `ω₀` the no-path resonance.
fn lossy_net(t: &DeliveredTank, q_tank: f64) -> Net {
    let w0 = 1.0 / (t.tank_h * (t.tank_f + t.load_f)).sqrt();
    net(t, w0 * t.tank_h / q_tank, t.path_ohm)
}

/// The lossless die-to-tank ratio of the phasor network,
/// `1/((R + jωL_p + 1/(jωC_L))·jωC_L)` with `R = 0`.
fn phasor_gain(n: &Net, w: f64) -> f64 {
    let ratio = n.path_branch(w).mul(Cx(0.0, w * n.cl)).inv();
    assert!(ratio.1.abs() <= 1e-9 * ratio.0.abs());
    ratio.0
}

/// The die-to-tank voltage ratio equals the phasor solution of the whole
/// network driven at the tank node, at and between the modes, lossy, over the
/// realistic grid; its magnitude exceeds 1 exactly when
/// `y·(2 − y) > z²`, and never with no path inductance.
#[test]
fn voltage_division_matches_phasor_network() {
    for t in grid() {
        for lp in [t.path_h, 0.0] {
            let t = DeliveredTank { path_h: lp, ..t };
            let n = net(&t, 0.02, t.path_ohm);
            let roots = net(&t, 0.0, 0.0).resonances_w();
            let w1 = roots[0];
            for w in [0.3 * w1, w1, 1.7 * w1, 3.1 * w1, 9.0 * w1]
                .into_iter()
                .chain(roots.iter().copied())
            {
                let (vt, _, _, vd) = n.solve(w);
                let ratio = vd.div(vt);
                let (mag, phase) = die_voltage_ratio(w / (2.0 * PI), t.path_ohm, lp, t.load_f);
                assert_close(mag, ratio.abs(), 1e-12);
                let model = Cx(mag * phase.cos(), mag * phase.sin());
                assert!(ratio.add(Cx(-model.0, -model.1)).abs() <= 1e-9 * mag);
                assert!(phase < 0.0 && phase > -PI);
                let (y, z) = (w * w * lp * t.load_f, w * t.path_ohm * t.load_f);
                assert_eq!(ratio.abs() > 1.0, y * (2.0 - y) > z * z);
                if lp == 0.0 {
                    assert!(ratio.abs() < 1.0);
                }
            }
        }
    }
}

/// Each mode equals a frequency where the lossless phasor network's input
/// admittance turns real: one mode with `C_t = 0`, two otherwise. The
/// in-phase mode has `g > 0` and a negative shift, the antiphase mode `g < 0`
/// and a positive shift. With losses, the phasor network's admittance has a
/// zero at the reported pole (so its damped frequency and Q are exact), the
/// damped frequency stays within order `1/Q²` of the lossless one, and the
/// tank-node impedance equals the phasor network's.
#[test]
fn modes_match_phasor_network() {
    for t in grid() {
        let lossless = net(&t, 0.0, 0.0);
        let roots = lossless.resonances_w();
        let f_bare = net(&DeliveredTank { path_h: 0.0, ..t }, 0.0, 0.0).resonances_w()[0];
        assert_close(t.unshifted_hz(), f_bare / (2.0 * PI), 1e-9);
        for q_tank in [50.0, 200.0] {
            let ms = modes(&t, q_tank);
            assert_eq!(ms.len(), roots.len());
            assert_eq!(ms.len(), if t.tank_f == 0.0 { 1 } else { 2 });
            for (k, (m, &w)) in ms.iter().zip(&roots).enumerate() {
                assert_close(m.frequency_hz, w / (2.0 * PI), 1e-9);
                assert_close(m.shift, w / f_bare - 1.0, 1e-7);
                assert_close(m.die_gain, phasor_gain(&lossless, w), 1e-9);
                assert!((k == 0) == (m.shift < 0.0 && m.die_gain > 0.0));
                assert!((k == 1) == (m.shift > 0.0 && m.die_gain < 0.0));

                let lossy = lossy_net(&t, q_tank);
                let w_real = lossy.resonances_w()[k];
                let q = m.loaded_q;
                // the real-admittance point and the |Z| peak move off the
                // lossless frequency; near a crossing by up to about 1%
                let w_peak = lossy.impedance_peak_w(w_real);
                assert_close(w_real, w, 2e-2);
                assert_close(w_peak, w, 2e-2);
                // ω·W/P at the real-admittance point is a different definition
                // of Q from the pole's |s|/(2σ) (the decay rate); they agree to
                // about 1% near a crossing. The pole is checked exactly below
                // and against the time-domain decay.
                assert_close(m.loaded_q, lossy.q_at(w_real), 2e-2);
                // the pole: Y_in(s) = 0 at s = −σ + jω_d, |s|/(2σ) = Q
                let wd = 2.0 * PI * m.damped_hz;
                let sigma = wd / (4.0 * q * q - 1.0).sqrt();
                let y = lossy.y_s(Cx(-sigma, wd)).abs();
                assert!(
                    y * wd * t.tank_h <= 1e-9,
                    "|Y(s)|·ωL_t = {}",
                    y * wd * t.tank_h
                );
                assert_close(m.tank_impedance_ohm, lossy.y_in(wd).inv().abs(), 1e-9);
                assert_close(wd, w, 5.0 / (q * q));
                // the |Z| peak sits off ω_d, a few percent higher near a
                // crossing
                let peak = lossy.y_in(w_peak).inv().abs();
                assert!(peak >= m.tank_impedance_ohm && peak < 1.05 * m.tank_impedance_ohm);
            }
        }
        let bare = DeliveredTank {
            path_h: 0.0,
            tank_f: 0.0,
            ..t
        };
        let m = in_phase(&bare, 100.0);
        assert!(bare.modes(100.0).expect("converges").antiphase.is_none());
        assert_close(
            m.loaded_q,
            loaded_q(100.0, m.frequency_hz, t.path_ohm, t.load_f),
            1e-12,
        );
    }
}

/// The small-ratio form is the first-order limit of the in-phase mode's
/// phasor shift: its relative error falls in proportion to `L_p/L_t`, with
/// the same (negative) sign. On the realistic grid `L_p/L_t` is 0.06–24, so
/// only the exact form applies there.
#[test]
fn small_ratio_shift_is_the_first_order_limit() {
    for t in grid() {
        for eps in [1e-2, 1e-3, 1e-4] {
            let small = DeliveredTank {
                path_h: eps * t.tank_h,
                ..t
            };
            let w = net(&small, 0.0, 0.0).resonances_w()[0];
            let w_bare = net(&DeliveredTank { path_h: 0.0, ..t }, 0.0, 0.0).resonances_w()[0];
            let shift = w / w_bare - 1.0;
            assert!(shift < 0.0 && small.in_phase_shift_small_ratio() < 0.0);
            assert_close(small.in_phase_shift_small_ratio(), shift, 2.0 * eps);
        }
    }
    let ratios: Vec<f64> = grid().iter().map(|t| t.path_h / t.tank_h).collect();
    let (lo, hi) = ratios
        .iter()
        .fold((f64::MAX, 0.0_f64), |(lo, hi), &r| (lo.min(r), hi.max(r)));
    assert!(lo > 0.05 && hi > 20.0, "ratio range {lo}..{hi}");
}

/// Crossed modes: with `L_p·C_L > L_t·C_t` (a 1 GHz design with 2 nF on the
/// tank node, 100 pF behind 0.5 nH) the in-phase mode sits just under the
/// path resonance with a large die gain and a low tank-node impedance, and
/// the antiphase mode is the tank-like one, shifted up. Uncrossed, the
/// antiphase mode can still have the higher impedance (250 MHz, 100 pF,
/// 1 nH, `C_t = C_L/2`: about 342 Ω against 225 Ω at `Q_tank = 100`). Checked against the phasor network.
#[test]
fn crossed_and_competing_modes() {
    let (cl, lp, ct) = (100e-12, 0.5e-9, 2e-9);
    let t = DeliveredTank {
        tank_h: design_lt(1e9, ct, cl),
        tank_f: ct,
        path_ohm: 0.05,
        path_h: lp,
        load_f: cl,
    };
    assert!(lp * cl > t.tank_h * ct);
    let f_path = 1.0 / (2.0 * PI * (lp * cl).sqrt());
    let [w1, w2] = net(&t, 0.0, 0.0).resonances_w()[..] else {
        panic!("two modes")
    };
    let (m1, m2) = (in_phase(&t, 100.0), antiphase(&t, 100.0));
    assert!(m1.frequency_hz / f_path > 0.95 && m1.frequency_hz < f_path);
    assert_close(m1.frequency_hz, w1 / (2.0 * PI), 1e-9);
    assert_close(m2.frequency_hz, w2 / (2.0 * PI), 1e-9);
    assert!(m1.die_gain > 20.0 && m2.die_gain < 0.0 && m2.die_gain > -1.0);
    assert!(m2.shift > 0.04 && m2.shift < 0.05, "shift {}", m2.shift);
    assert!(m2.tank_impedance_ohm > 10.0 * m1.tank_impedance_ohm);
    let z = |_w: f64, m: &Mode| {
        lossy_net(&t, 100.0)
            .y_in(2.0 * PI * m.damped_hz)
            .inv()
            .abs()
    };
    assert_close(m1.tank_impedance_ohm, z(w1, &m1), 1e-9);
    assert_close(m2.tank_impedance_ohm, z(w2, &m2), 1e-9);
    // the |Z| peak of the crossed in-phase mode sits a few percent higher
    let lossy = lossy_net(&t, 100.0);
    let peak = lossy.y_in(lossy.impedance_peak_w(w1)).inv().abs();
    assert!(peak > m1.tank_impedance_ohm && peak < 1.1 * m1.tank_impedance_ohm);
    // the small-ratio form is far off here
    assert!((t.in_phase_shift_small_ratio() / m1.shift - 1.0).abs() > 0.5);

    let cl = 100e-12;
    let t = DeliveredTank {
        tank_h: design_lt(250e6, 0.5 * cl, cl),
        tank_f: 0.5 * cl,
        path_ohm: 0.05,
        path_h: 1e-9,
        load_f: cl,
    };
    assert!(t.path_h * cl < t.tank_h * t.tank_f);
    let [w1, w2] = net(&t, 0.0, 0.0).resonances_w()[..] else {
        panic!("two modes")
    };
    let (m1, m2) = (in_phase(&t, 100.0), antiphase(&t, 100.0));
    let z = |w: f64| {
        let n = lossy_net(&t, 100.0);
        n.y_in(n.impedance_peak_w(w)).inv().abs()
    };
    assert!(z(w2) > z(w1) && m2.tank_impedance_ohm > m1.tank_impedance_ohm);
    assert_close(m1.tank_impedance_ohm, z(w1), 2e-3);
    assert_close(m2.tank_impedance_ohm, z(w2), 2e-3);
}

/// The antiphase mode tuned to 1 GHz (tank inductance chosen for it, 200 pF
/// on the tank node): the phasor network resonates there and the die gain is
/// the hand value of `1/(1 − ω²·L_p·C_L)` at 1 GHz. 0.5 nH with 50 pF cannot
/// be tuned so: its path resonance (1.007 GHz) is above 1 GHz, and the mode
/// at 1 GHz is the in-phase one, with gain +76.69.
#[test]
fn antiphase_mode_tuned_to_one_gigahertz() {
    let w = 2.0 * PI * 1e9;
    let ct = 200e-12;
    for (lp, cl, gain) in [
        (1e-9, 50e-12, -1.02678),
        (0.5e-9, 100e-12, -1.02678),
        (2e-9, 50e-12, -0.33923),
        (2e-9, 100e-12, -0.14502),
        (0.5e-9, 50e-12, 76.690),
    ] {
        let c_eff = cl / (1.0 - w * w * lp * cl);
        let t = DeliveredTank {
            tank_h: 1.0 / (w * w * (ct + c_eff)),
            tank_f: ct,
            path_ohm: 0.05,
            path_h: lp,
            load_f: cl,
        };
        let roots = net(&t, 0.0, 0.0).resonances_w();
        let m = if gain < 0.0 {
            antiphase(&t, 100.0)
        } else {
            in_phase(&t, 100.0)
        };
        let k = usize::from(gain < 0.0);
        assert_close(roots[k], w, 1e-9);
        assert_close(m.frequency_hz, 1e9, 1e-9);
        assert_close(m.die_gain, gain, 1e-4);
        assert_close(m.die_gain, phasor_gain(&net(&t, 0.0, 0.0), w), 1e-9);
    }
}

type State = [f64; 4];

/// RK4 on `C_t·V̇_t = I_s − I_L − I_b`, `L_t·İ_L = V_t − r_t·I_L`,
/// `L_p·İ_b = V_t − R·I_b − V_d`, `C_L·V̇_d = I_b`.
fn rk4(n: &Net, s: State, t: f64, h: f64, drive: &impl Fn(f64) -> f64) -> State {
    let d = |t: f64, s: State| -> State {
        let [vt, il, ib, vd] = s;
        [
            (drive(t) - il - ib) / n.ct,
            (vt - n.rt * il) / n.lt,
            (vt - n.r * ib - vd) / n.lp,
            ib / n.cl,
        ]
    };
    let axpy = |a: State, k: f64, b: State| -> State {
        [
            a[0] + k * b[0],
            a[1] + k * b[1],
            a[2] + k * b[2],
            a[3] + k * b[3],
        ]
    };
    let k1 = d(t, s);
    let k2 = d(t + h / 2.0, axpy(s, h / 2.0, k1));
    let k3 = d(t + h / 2.0, axpy(s, h / 2.0, k2));
    let k4 = d(t + h, axpy(s, h, k3));
    let mut out = s;
    for i in 0..4 {
        out[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
    }
    out
}

/// Driven from rest at a computed mode, the integrated circuit settles to
/// the closed-form die-to-tank ratio (magnitude and phase); with the drive
/// removed, its stored energy decays at the mode's loaded Q. Cases: three
/// grid points, a large die gain (the crossed case), a small non-zero `C_t`,
/// and the antiphase mode of an uncrossed and of the crossed tank.
#[test]
fn time_domain_matches_ratio_and_q() {
    let cases = [
        (250e6, 50e-12, 0.5, 1e-9, false),
        (500e6, 100e-12, 2.0, 0.5e-9, false),
        (1e9, 50e-12, 0.5, 0.5e-9, false),
        (1e9, 100e-12, 20.0, 0.5e-9, false),
        (250e6, 50e-12, 0.05, 1e-9, false),
        (250e6, 50e-12, 0.5, 1e-9, true),
        (1e9, 100e-12, 20.0, 0.5e-9, true),
    ];
    for (f_design, cl, ct_ratio, lp, upper) in cases {
        let ct = ct_ratio * cl;
        let q_tank = 50.0;
        let t = DeliveredTank {
            tank_h: design_lt(f_design, ct, cl),
            tank_f: ct,
            path_ohm: 0.05,
            path_h: lp,
            load_f: cl,
        };
        let m = if upper {
            antiphase(&t, q_tank)
        } else {
            in_phase(&t, q_tank)
        };
        let f0 = m.frequency_hz;
        let w = 2.0 * PI * f0;
        let n = lossy_net(&t, q_tank);
        let steps = 1000;
        let h = 1.0 / f0 / steps as f64;
        let drive = |time: f64| (w * time).cos();
        let (mut s, mut time) = ([0.0; 4], 0.0_f64);
        for _ in 0..400 * steps {
            s = rk4(&n, s, time, h, &drive);
            time += h;
        }
        // Fourier projection onto e^{jωt} over 10 whole cycles
        let (mut pt, mut pd) = (Cx(0.0, 0.0), Cx(0.0, 0.0));
        for _ in 0..10 * steps {
            let e = Cx((w * time).cos(), -(w * time).sin());
            pt = pt.add(e.mul(Cx(s[0], 0.0)));
            pd = pd.add(e.mul(Cx(s[3], 0.0)));
            s = rk4(&n, s, time, h, &drive);
            time += h;
        }
        let ratio = pd.div(pt);
        let (mag, phase) = die_voltage_ratio(f0, t.path_ohm, lp, cl);
        let model = Cx(mag * phase.cos(), mag * phase.sin());
        let err = ratio.add(Cx(-model.0, -model.1)).abs() / mag;
        assert!(err <= 1e-5, "ratio error {err}");
        assert_eq!(ratio.0 > 0.0, m.die_gain > 0.0);

        // free decay: the amplitude at ω over 10-cycle windows 40 cycles
        // apart falls as e^{−σ·Δt}, and Q = ω/(2σ). The projection rejects
        // the other mode; it is taken on the node that swings most in this
        // mode (the die when |g| > 1), where the other mode is smallest.
        let node = if m.die_gain.abs() > 1.0 { 3 } else { 0 };
        let window = |s: &mut State, time: &mut f64| {
            let mut p = Cx(0.0, 0.0);
            for _ in 0..10 * steps {
                p = p.add(Cx((w * *time).cos(), -(w * *time).sin()).mul(Cx(s[node], 0.0)));
                *s = rk4(&n, *s, *time, h, &|_| 0.0);
                *time += h;
            }
            p.abs()
        };
        let a0 = window(&mut s, &mut time);
        for _ in 0..3 {
            window(&mut s, &mut time);
        }
        let a1 = window(&mut s, &mut time);
        let q_decay = PI * 40.0 / (a0 / a1).ln();
        assert_close(m.loaded_q, q_decay, 1e-3);
    }
}

/// Follows a lossless root `jω` of the phasor network's admittance as its
/// losses grow from zero, by Newton steps on `Y_in(s)` (numerical
/// derivative): the pole that continues that mode.
fn track_pole(n: &Net, w: f64) -> Option<Cx> {
    let mut s = Cx(0.0, w);
    for step in 1..=400 {
        let k = f64::from(step) / 400.0;
        let at = Net {
            rt: k * n.rt,
            r: k * n.r,
            ..*n
        };
        for _ in 0..30 {
            let h = Cx(1e-7 * s.abs(), 0.0);
            let y = at.y_s(s);
            let dy = at.y_s(s.add(h)).add(Cx(-y.0, -y.1)).div(h);
            s = s.add(Cx(-y.div(dy).0, -y.div(dy).1));
        }
        if s.1 <= 1e-6 * s.abs() {
            return None;
        }
    }
    Some(s)
}

/// Heavily damped antiphase modes (path resistance 1.2–3 Ω, `C_t = 100·C_L`)
/// get their own pole, not the in-phase one: each reported pole is a zero
/// of the phasor network's admittance, the two are distinct and are the
/// whole set of roots (the sum of the decay rates is half the trace of the
/// circuit matrix, `(R/L_p + r_t/L_t)/2`, and the product of the pole
/// magnitudes squared is `1/(L_t·C_t·L_p·C_L)`), and each is the pole that a
/// continuation from the lossless root reaches.
#[test]
fn heavily_damped_modes_keep_their_own_poles() {
    let mut checked = 0;
    for f in [250e6, 500e6] {
        for cl in [50e-12, 75e-12, 100e-12] {
            for lp in [0.5e-9, 1e-9, 2e-9] {
                for r in [1.2, 2.0, 3.0] {
                    for q_tank in [100.0, 200.0] {
                        let ct = 100.0 * cl;
                        let t = DeliveredTank {
                            tank_h: design_lt(f, ct, cl),
                            tank_f: ct,
                            path_ohm: r,
                            path_h: lp,
                            load_f: cl,
                        };
                        let n = lossy_net(&t, q_tank);
                        let ms = t.modes(q_tank).expect("converges");
                        let pole = |m: &Mode| {
                            let wd = 2.0 * PI * m.damped_hz;
                            Cx(-wd / (4.0 * m.loaded_q * m.loaded_q - 1.0).sqrt(), wd)
                        };
                        let lossless = net(&t, 0.0, 0.0).resonances_w();
                        for (m, &w) in [ms.in_phase, ms.antiphase].iter().zip(&lossless) {
                            let tracked = track_pole(&n, w);
                            assert_eq!(m.is_some(), tracked.is_some());
                            if let (Some(m), Some(tr)) = (m, tracked) {
                                let p = pole(m);
                                assert!(n.y_s(p).abs() * p.abs() * t.tank_h <= 1e-8);
                                assert!(tr.add(Cx(-p.0, -p.1)).abs() <= 1e-6 * p.abs());
                            }
                        }
                        if let (Some(a), Some(b)) = (ms.in_phase, ms.antiphase) {
                            let (pa, pb) = (pole(&a), pole(&b));
                            assert!(pa.add(Cx(-pb.0, -pb.1)).abs() > 1e-3 * pa.abs());
                            assert_close(-(pa.0 + pb.0), 0.5 * (r / lp + n.rt / t.tank_h), 1e-9);
                            let product = (pa.abs() * pb.abs()).powi(2);
                            assert_close(product, 1.0 / (t.tank_h * ct * lp * cl), 1e-9);
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 50, "{checked} cases with both modes");

    // the first case of the review: the antiphase mode at 579.65 MHz, Q 3.229,
    // 0.1454 Ω (the review's independent figures)
    let cl = 75e-12;
    let t = DeliveredTank {
        tank_h: design_lt(500e6, 100.0 * cl, cl),
        tank_f: 100.0 * cl,
        path_ohm: 1.2,
        path_h: 1e-9,
        load_f: cl,
    };
    let m = t.modes(100.0).expect("converges");
    let (a, b) = (
        m.in_phase.expect("in-phase"),
        m.antiphase.expect("antiphase"),
    );
    assert!(
        (b.damped_hz / 579.6526e6 - 1.0).abs() < 1e-5,
        "{}",
        b.damped_hz
    );
    assert!((b.loaded_q / 3.22917 - 1.0).abs() < 1e-4, "{}", b.loaded_q);
    assert!(
        (b.tank_impedance_ohm / 0.145407 - 1.0).abs() < 1e-4,
        "{}",
        b.tank_impedance_ohm
    );
    assert!(a.loaded_q > 20.0);
}

/// A lossless tank (infinite Q, no path resistance) has an infinite, not a
/// negative, loaded Q.
#[test]
fn lossless_q_is_positive_infinity() {
    let t = DeliveredTank {
        tank_h: design_lt(500e6, 50e-12, 50e-12),
        tank_f: 50e-12,
        path_ohm: 0.0,
        path_h: 1e-9,
        load_f: 50e-12,
    };
    let m = t.modes(f64::INFINITY).expect("converges");
    for mode in [m.in_phase, m.antiphase].into_iter().flatten() {
        assert_eq!(mode.loaded_q, f64::INFINITY);
    }
}

/// A mode whose pole pair has turned real (overdamped: 1 GHz design, 100 pF
/// behind 2 nH, 0.1 pF on the tank node, `Q_tank = 0.1`) is `None`, the
/// mode reported has a positive damped frequency and a finite impedance,
/// and the phasor continuation agrees on which mode is lost.
#[test]
fn overdamped_mode_is_none() {
    let t = DeliveredTank {
        tank_h: design_lt(1e9, 0.1e-12, 100e-12),
        tank_f: 0.1e-12,
        path_ohm: 0.05,
        path_h: 2e-9,
        load_f: 100e-12,
    };
    let m = t.modes(0.1).expect("converges");
    assert!(m.in_phase.is_none() && m.antiphase.is_some());
    for mode in [m.in_phase, m.antiphase].into_iter().flatten() {
        assert!(mode.damped_hz > 0.0 && mode.tank_impedance_ohm.is_finite());
        assert!(mode.loaded_q > 0.5);
    }
    let n = lossy_net(&t, 0.1);
    let lossless = net(&t, 0.0, 0.0).resonances_w();
    let tracked: Vec<bool> = lossless
        .iter()
        .map(|&w| track_pole(&n, w).is_some())
        .collect();
    assert_eq!(tracked, [m.in_phase.is_some(), m.antiphase.is_some()]);
}
