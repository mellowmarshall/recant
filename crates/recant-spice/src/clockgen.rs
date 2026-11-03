//! Power-clock generators for one complementary S2LAL clock pair (issue
//! #105): netlists of the flying-inductor resonant-transition cell and of the
//! stepwise (switched-capacitor) driver, and their gate schedules (the
//! chain that drives a gate is [`crate::clockgen_drive`]).
//!
//! **The pair.** `φ̂_p` (rail `a`) and `φ̌_p = φ̂_{p+4}` (rail `b`) move
//! oppositely in the same ticks: `a` rises at the start of tick `p` and falls
//! at the start of tick `p + 4` (mod 8); `b` does the reverse
//! ([`crate::clocks`]). Every switch is an ASAP7 device of the bench's
//! flavor with many fins ([`crate::devices::Device::with_nfin`]); bodies go
//! to the rails (NMOS to ground, PMOS to the generator supply `cgdd`, which
//! has its own source `Vgdd` so that its energy is metered apart from the
//! cells' supply). Gate voltages come from PWL sources (one per gate,
//! [`Gate`]), with linear edges of `edge` seconds.
//!
//! **Flying inductor ([`Inductor`]).** `a — L — R_L — x — T — b`, with `T` a
//! transmission gate (NMOS and PMOS of `fins_t` fins) and one clamp per rail
//! and level (NMOS to ground, PMOS to `cgdd`, `fins_c` fins). During the
//! flats the clamps hold the rails and `T` is off. At a swap the clamps turn
//! off, `T` turns on for `t_on`, and the differential mode `L`–`C/2` rings a
//! half period: the charge of the high rail moves to the low one, each rail
//! follows a half-cosine; then `T` turns off and the clamps on, restoring the
//! residual. `L = 2 T_r² / (π² C)` makes the half period of the nominal load
//! `C` equal to the ramp `T_r`; `R_L = ω₀ L / Q` with `ω₀ = π / T_r`.
//!
//! **Stepwise ([`Stepwise`]).** `n − 1` tank capacitors at `k V / n`
//! (shared by both rails; their initial voltages are set with `.ic`) and,
//! per rail, `n + 1` switches: level 0 (NMOS to ground), levels `1 … n − 1`
//! (transmission gates to the tanks) and level `n` (PMOS to `cgdd`). A ramp
//! is `n` steps of `T_r / n`, each connecting the rail to the next level; the
//! end levels are the clamps that hold the flats.

use std::f64::consts::PI;

use crate::clocks::{TICKS, Timing};
use crate::devices::Pair;

/// The generator supply node.
pub const GDD: &str = "cgdd";

/// One gate source of a generator.
#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    /// The source name (`V…`).
    pub source: String,
    /// The gate node.
    pub node: String,
    /// Fins of the device it drives.
    pub fins: u32,
    /// Whether the device is a PMOS (on at 0 V).
    pub pmos: bool,
    /// The on intervals `(start, end)`: the turn-on edge starts at `start`,
    /// the turn-off edge at `end`.
    pub on: Vec<(f64, f64)>,
}

/// A generator netlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    /// The elements (and `.ic` lines).
    pub text: String,
    /// Its gate sources.
    pub gates: Vec<Gate>,
    /// The tank capacitors `(node, C)` (stepwise).
    pub tanks: Vec<(String, f64)>,
    /// The phase `p` of the pair.
    pub phase: usize,
    /// Whether it is the flying inductor (with the sense source `Vil` and
    /// the node `cgx` between the inductor and the transfer gate).
    pub inductor: bool,
}

impl Net {
    /// Replace the tanks' initial voltages with `v` (one per tank, e.g. a
    /// previous run's periodic state).
    pub fn set_tank_ic(&mut self, v: &[f64]) -> Result<(), String> {
        if v.is_empty() && self.tanks.is_empty() {
            return Ok(());
        }
        if v.len() != self.tanks.len() {
            return Err(format!(
                "{} tank voltages for {} tanks",
                v.len(),
                self.tanks.len()
            ));
        }
        let ic: Vec<String> = self
            .tanks
            .iter()
            .zip(v)
            .map(|((n, _), x)| format!("v({n})={x:.6}"))
            .collect();
        let k = self.text.find("\n.ic ").ok_or("no .ic line")? + 1;
        let e = k + self.text[k..].find('\n').ok_or("unterminated .ic")?;
        self.text
            .replace_range(k..e, &format!(".ic {}", ic.join(" ")));
        Ok(())
    }
}

/// The flying-inductor cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inductor {
    /// The nominal rail load the inductor is sized for, farads.
    pub c_nom: f64,
    /// The inductor's quality factor at `ω₀`.
    pub q: f64,
    /// Fins of each device of the transfer gate.
    pub fins_t: u32,
    /// Fins of each clamp.
    pub fins_c: u32,
    /// How long the transfer gate is on per swap, seconds.
    pub t_on: f64,
}

impl Inductor {
    /// The inductance for a half period of `ramp` with the nominal load, H.
    pub fn l(&self, ramp: f64) -> f64 {
        2.0 * ramp * ramp / (PI * PI * self.c_nom)
    }

    /// The inductor's series resistance, Ω.
    pub fn r(&self, ramp: f64) -> f64 {
        PI / ramp * self.l(ramp) / self.q
    }
}

/// The stepwise driver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stepwise {
    /// Steps per ramp.
    pub steps: usize,
    /// Fins of each switch device.
    pub fins: u32,
    /// Capacitance of each tank, farads.
    pub tank: f64,
}

/// A generator of one pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Generator {
    /// The flying-inductor cell.
    Inductor(Inductor),
    /// The stepwise driver.
    Stepwise(Stepwise),
}

/// The swap times of the pair on phase `p` over `cycles` periods: `a`'s
/// rises (tick `p`) and falls (tick `p + 4`).
pub fn swaps(t: &Timing, p: usize, cycles: usize) -> (Vec<f64>, Vec<f64>) {
    let at = |k: usize| k as f64 * t.tick();
    let rise = (0..cycles).map(|c| at(c * TICKS + p % TICKS)).collect();
    let fall = (0..cycles)
        .map(|c| at(c * TICKS + (p + TICKS / 2) % TICKS))
        .collect();
    (rise, fall)
}

/// The moves of a rail: `(time, rising)`, sorted.
fn moves(up: &[f64], down: &[f64]) -> Vec<(f64, bool)> {
    let mut ev: Vec<(f64, bool)> = up.iter().map(|&x| (x, true)).collect();
    ev.extend(down.iter().map(|&x| (x, false)));
    ev.sort_by(|x, y| x.0.total_cmp(&y.0));
    ev
}

/// The hold intervals of a rail that starts high (`start_high`) or low and
/// moves at `up` (rises) and `down` (falls), each move taking `d`: `[low,
/// high]` intervals in the convention of [`Gate::on`] (a hold ends `edge`
/// before the next move, so that its switch is off when the move starts),
/// up to `end`.
pub fn holds(
    up: &[f64],
    down: &[f64],
    start_high: bool,
    d: f64,
    edge: f64,
    end: f64,
) -> [Vec<(f64, f64)>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let (mut from, mut high) = (0.0, start_high);
    for (x, rising) in moves(up, down) {
        out[high as usize].push((from, x - edge));
        from = x + d;
        high = rising;
    }
    out[high as usize].push((from, end));
    out
}

/// The on intervals of the `n + 1` level switches of a stepwise rail that
/// starts high (`start_high`) or low and moves at `up` and `down`, each move
/// `n` steps of `h` (as [`holds`]).
pub fn step_levels(
    n: usize,
    up: &[f64],
    down: &[f64],
    start_high: bool,
    h: f64,
    edge: f64,
    end: f64,
) -> Vec<Vec<(f64, f64)>> {
    let mut out = vec![Vec::new(); n + 1];
    let (mut from, mut level) = (0.0, if start_high { n } else { 0 });
    for (x, rising) in moves(up, down) {
        out[level].push((from, x - edge));
        for k in 1..n {
            let l = if rising { k } else { n - k };
            let s = x + (k - 1) as f64 * h;
            out[l].push((s, s + h - edge));
        }
        from = x + (n - 1) as f64 * h;
        level = if rising { n } else { 0 };
    }
    out[level].push((from, end));
    out
}

/// The PWL of a gate that is `on` volts in the intervals `on` (linear edges
/// of `edge`) and `off` volts otherwise; an interval starting at or before
/// 0 starts on.
pub fn gate_pwl(on: &[(f64, f64)], edge: f64, v_on: f64, v_off: f64) -> String {
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for &(s, e) in on {
        if s <= 0.0 {
            pts.push((0.0, v_on));
        } else {
            pts.extend([(s, v_off), (s + edge, v_on)]);
        }
        pts.extend([(e, v_on), (e + edge, v_off)]);
    }
    if pts.first().is_none_or(|p| p.0 > 0.0) {
        pts.insert(0, (0.0, v_off));
    }
    let text: Vec<String> = pts.iter().map(|(t, v)| format!("{t:.6e} {v}")).collect();
    format!("PWL({})", text.join(" "))
}

fn gate(text: &mut String, gates: &mut Vec<Gate>, g: Gate, vdd: f64, edge: f64) {
    let (on, off) = if g.pmos { (0.0, vdd) } else { (vdd, 0.0) };
    *text += &format!(
        "{} {} 0 {}\n",
        g.source,
        g.node,
        gate_pwl(&g.on, edge, on, off)
    );
    gates.push(g);
}

/// Add the device `name` (`pmos`, `fins`) with drain, gate and source `dgs`.
fn device(text: &mut String, pair: &Pair, name: &str, pmos: bool, fins: u32, dgs: [&str; 3]) {
    let [d, g, s] = dgs;
    let (dev, body) = if pmos {
        (&pair.pmos, GDD)
    } else {
        (&pair.nmos, "0")
    };
    *text += &dev.with_nfin(fins).instance(name, d, g, s, body);
}

impl Generator {
    /// The netlist driving the rails `[a, b]` (`φ̂_p`, `φ̌_p`) over `cycles`
    /// periods of `t` with the devices of `pair` (1 fin) and gate edges of
    /// `edge` seconds.
    pub fn net(
        &self,
        pair: &Pair,
        t: &Timing,
        p: usize,
        [a, b]: [&str; 2],
        cycles: usize,
        edge: f64,
    ) -> Net {
        let (rise, fall) = swaps(t, p, cycles);
        let end = cycles as f64 * t.cycle() + t.tick();
        let mut text = format!("Vgdd {GDD} 0 {}\n", t.vdd);
        let mut gates = Vec::new();
        let mut tanks = Vec::new();
        match *self {
            Generator::Inductor(g) => {
                text += &format!(
                    "Lcg {a} cgl {:e}\nRcgl cgl cgr {:e}\nVil cgr cgx 0\n",
                    g.l(t.ramp),
                    g.r(t.ramp)
                );
                device(
                    &mut text,
                    pair,
                    "cgtn",
                    false,
                    g.fins_t,
                    ["cgx", "cggtn", b],
                );
                device(&mut text, pair, "cgtp", true, g.fins_t, ["cgx", "cggtp", b]);
                let on: Vec<(f64, f64)> = {
                    let mut v: Vec<(f64, f64)> =
                        rise.iter().chain(&fall).map(|&s| (s, s + g.t_on)).collect();
                    v.sort_by(|x, y| x.0.total_cmp(&y.0));
                    v
                };
                for (src, node, pmos) in [("Vgtn", "cggtn", false), ("Vgtp", "cggtp", true)] {
                    let g = Gate {
                        source: src.into(),
                        node: node.into(),
                        fins: g.fins_t,
                        pmos,
                        on: on.clone(),
                    };
                    gate(&mut text, &mut gates, g, t.vdd, edge);
                }
                for (rail, up, down, hi) in [(a, &rise, &fall, false), (b, &fall, &rise, true)] {
                    let [low, high] = holds(up, down, hi, g.t_on, edge, end);
                    for (lvl, on, pmos) in [(0, low, false), (1, high, true)] {
                        let node = format!("cgg{rail}{lvl}");
                        let s = if pmos { GDD } else { "0" };
                        device(
                            &mut text,
                            pair,
                            &format!("cgc{rail}{lvl}"),
                            pmos,
                            g.fins_c,
                            [rail, &node, s],
                        );
                        let g = Gate {
                            source: format!("V{node}"),
                            node,
                            fins: g.fins_c,
                            pmos,
                            on,
                        };
                        gate(&mut text, &mut gates, g, t.vdd, edge);
                    }
                }
            }
            Generator::Stepwise(g) => {
                let n = g.steps;
                let mut ic = Vec::new();
                for k in 1..n {
                    let node = format!("cgt{k}");
                    text += &format!("C{node} {node} 0 {:e}\n", g.tank);
                    ic.push(format!("v({node})={:.6}", k as f64 * t.vdd / n as f64));
                    tanks.push((node, g.tank));
                }
                if !ic.is_empty() {
                    text += &format!(".ic {}\n", ic.join(" "));
                }
                let h = t.ramp / n as f64;
                for (rail, up, down, start_high) in
                    [(a, &rise, &fall, false), (b, &fall, &rise, true)]
                {
                    let levels = step_levels(n, up, down, start_high, h, edge, end);
                    for (lvl, on) in levels.into_iter().enumerate() {
                        let s_node = if lvl == 0 {
                            "0".to_string()
                        } else if lvl == n {
                            GDD.to_string()
                        } else {
                            format!("cgt{lvl}")
                        };
                        let kinds: &[bool] = if lvl == 0 {
                            &[false]
                        } else if lvl == n {
                            &[true]
                        } else {
                            &[false, true]
                        };
                        for &pmos in kinds {
                            let node = format!("cgg{rail}{lvl}{}", if pmos { "p" } else { "n" });
                            device(
                                &mut text,
                                pair,
                                &format!("cgs{rail}{lvl}{}", if pmos { "p" } else { "n" }),
                                pmos,
                                g.fins,
                                [rail, &node, &s_node],
                            );
                            let gt = Gate {
                                source: format!("V{node}"),
                                node,
                                fins: g.fins,
                                pmos,
                                on: on.clone(),
                            };
                            gate(&mut text, &mut gates, gt, t.vdd, edge);
                        }
                    }
                }
            }
        }
        let inductor = matches!(self, Generator::Inductor(_));
        Net {
            text,
            gates,
            tanks,
            phase: p,
            inductor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-15
    }

    #[test]
    fn swap_times_and_holds() {
        let t = Timing::new(0.7, 1e-9);
        let (r, f) = swaps(&t, 1, 2);
        assert!(close(r[0], 1.25e-9) && close(r[1], 11.25e-9));
        assert!(close(f[0], 6.25e-9) && close(f[1], 16.25e-9));
        let [low, high] = holds(&r, &f, false, 1e-9, 1e-11, 30e-9);
        assert_eq!(low.len(), 3);
        assert!(close(low[0].0, 0.0) && close(low[0].1, 1.24e-9));
        assert!(close(low[1].0, 7.25e-9) && close(low[1].1, 11.24e-9));
        assert!(close(high[0].0, 2.25e-9) && close(high[0].1, 6.24e-9));
        // the complementary rail starts high and moves the other way
        let [lb, hb] = holds(&f, &r, true, 1e-9, 1e-11, 30e-9);
        assert_eq!(hb.len(), 3);
        assert!(close(hb[0].1, 1.24e-9) && close(lb[0].0, 2.25e-9));
    }

    #[test]
    fn stepwise_levels() {
        let (h, e) = (2.5e-10, 1e-11);
        let l = step_levels(4, &[1e-9], &[5e-9], false, h, e, 9e-9);
        assert_eq!(l.len(), 5);
        // rise: level 0 until the move, then 1, 2, 3 for one step each, 4 holds
        assert!(close(l[0][0].1, 0.99e-9) && close(l[1][0].0, 1e-9) && close(l[1][0].1, 1.24e-9));
        assert!(close(l[3][0].0, 1.5e-9) && close(l[4][0].0, 1.75e-9) && close(l[4][0].1, 4.99e-9));
        // fall: 3, 2, 1, then 0 holds to the end
        assert!(close(l[3][1].0, 5e-9) && close(l[1][1].0, 5.5e-9));
        assert!(close(l[0][1].0, 5.75e-9) && close(l[0][1].1, 9e-9));
        let b = step_levels(4, &[5e-9], &[1e-9], true, h, e, 9e-9);
        assert!(close(b[4][0].0, 0.0) && close(b[3][0].0, 1e-9) && close(b[0][0].0, 1.75e-9));
    }

    #[test]
    fn gate_text() {
        assert_eq!(
            gate_pwl(&[(0.0, 1e-9), (2e-9, 3e-9)], 1e-11, 0.7, 0.0),
            "PWL(0.000000e0 0.7 1.000000e-9 0.7 1.010000e-9 0 2.000000e-9 0 2.010000e-9 0.7 3.000000e-9 0.7 3.010000e-9 0)"
        );
        assert!(
            gate_pwl(&[(1e-9, 2e-9)], 1e-11, 0.0, 0.7)
                .starts_with("PWL(0.000000e0 0.7 1.000000e-9 0.7 ")
        );
    }

    #[test]
    fn inductor_values_and_net() {
        let g = Inductor {
            c_nom: 20e-12,
            q: 20.0,
            fins_t: 1000,
            fins_c: 300,
            t_on: 1e-9,
        };
        // half period π √(L C / 2) = ramp
        let l = g.l(1e-9);
        assert!((PI * (l * 10e-12).sqrt() - 1e-9).abs() < 1e-21);
        assert!((g.r(1e-9) - PI * 1e9 * l / 20.0).abs() < 1e-12);
        let t = Timing::new(0.7, 1e-9);
        let n = Generator::Inductor(g).net(&pair(), &t, 1, ["ph1", "ph5"], 2, 2e-11);
        assert_eq!(n.gates.len(), 6);
        assert!(n.text.starts_with("Vgdd cgdd 0 0.7\nLcg ph1 cgl 1.0132"));
        assert!(
            n.text
                .contains("Ncgtn cgx cggtn ph5 0 nmos_lvt L=2e-8 nfin=1000\n")
        );
        assert!(
            n.text
                .contains("Ncgtp cgx cggtp ph5 cgdd pmos_lvt L=2e-8 nfin=1000\n")
        );
        assert!(
            n.text
                .contains("Ncgcph11 ph1 cggph11 cgdd cgdd pmos_lvt L=2e-8 nfin=300\n")
        );
        // the transfer gate is on for every swap; ph5's PMOS clamp holds it high first
        assert_eq!(n.gates[0].on.len(), 4);
        let up5 = n
            .gates
            .iter()
            .find(|g| g.node == "cggph51")
            .expect("ph5 high clamp");
        assert!(close(up5.on[0].0, 0.0) && up5.pmos);
        assert!(n.tanks.is_empty() && n.inductor);
    }

    #[test]
    fn stepwise_net() {
        let g = Stepwise {
            steps: 4,
            fins: 500,
            tank: 2e-10,
        };
        let t = Timing::new(0.7, 1e-9);
        let n = Generator::Stepwise(g).net(&pair(), &t, 1, ["ph1", "ph5"], 2, 2e-11);
        // per rail: level 0, 4 one device, levels 1–3 two
        assert_eq!(n.gates.len(), 2 * 8);
        assert_eq!(n.tanks.len(), 3);
        assert!(
            n.text
                .contains(".ic v(cgt1)=0.175000 v(cgt2)=0.350000 v(cgt3)=0.525000\n")
        );
        assert!(n.text.contains("Ncgsph12p ph1 cggph12p cgt2 cgdd pmos_lvt"));
        assert!(n.text.contains("Ncgsph54p ph5 cggph54p cgdd cgdd pmos_lvt"));
        assert!(n.phase == 1 && !n.inductor);
        let mut m = n.clone();
        m.set_tank_ic(&[0.17, 0.36, 0.5]).expect("ic");
        assert!(
            m.text
                .contains("\n.ic v(cgt1)=0.170000 v(cgt2)=0.360000 v(cgt3)=0.500000\n")
        );
        assert_eq!(m.text.len(), n.text.len());
        assert!(m.set_tank_ic(&[0.1]).is_err());
        let mut i = Generator::Inductor(Inductor {
            c_nom: 2e-11,
            q: 20.0,
            fins_t: 10,
            fins_c: 10,
            t_on: 1e-9,
        })
        .net(&pair(), &t, 1, ["ph1", "ph5"], 2, 2e-11);
        assert!(i.set_tank_ic(&[]).is_ok());
    }
}
