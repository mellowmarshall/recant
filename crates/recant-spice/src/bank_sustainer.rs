//! A real transistor-level sustainer for the #18 reference bank (issue
//! #1097, #295 Phase 1 Gate G5): ASAP7 BSIM-CMG devices in place of the
//! ideal feed-forward currents of [`crate::bank_burst`], in ngspice decks.
//!
//! **The bank** is [`crate::bank_pkg`]'s with no package: the bank node `n`
//! holds the static capacitance, the BVD branches and the `R_L`–`C_L` data
//! load. Under drift every `L_m` is `L_m / (1 + Δf/f)²`
//! ([`crate::bank::Design::shifted`], #18's definition) and the state the
//! deck starts from is the detuned bank's steady state at the target wave
//! ([`SusBench::held`]).
//!
//! **The drivers** reach the node through one 0 V meter (`VSUS`, its
//! current into `n`):
//! - [`Topology::Ideal`]: #18's sine currents (#1068's sustainer), the
//!   behavioral baseline.
//! - [`Topology::Zvs`]: a PMOS from `VDD` and an NMOS to `VSS = 0 V`, each
//!   switched on by an ideal gate pulse only on its flat of the trapezoid
//!   ([`Pulses`]), where the rail sits at the device's own rail (`V_DS ≈
//!   0`): a flat-top clamp, class-D in form.
//! - [`Topology::Linear`]: the same devices as a class-AB push-pull whose
//!   gates follow an error amplifier ([`Servo`]) on the rail against the
//!   target wave: the devices carry the sustainer's current across the whole
//!   cycle at their dropout `V_DS`.
//!
//! **Gate drive** is an ideal source behind a 0 V meter on each gate. An
//! ideal source takes back the gate's charge, so its net `∫ v_g i_g` is
//! near zero; a CMOS pre-driver from `VDD` does not, and draws `VDD` times
//! every charge it puts on the gate. `E_gate` is that: `VDD ∫ max(i_g, 0)`
//! over both gates (the net is kept beside it).
//!
//! **Energies** are integrated in the deck at ngspice's own steps (a
//! B-source current into 1 pF per quantity, gated on from the start of the
//! written span), since a switch's current has edges far faster than any
//! sample grid: the supply's `VDD · i`, the gate drive, the energy into the
//! node `v(n) i_s`, the motional loss `Σ R_m i_m²` (as `(v(n) − v(a_m))² /
//! R_m`), the data load's and `∫ i_s²`.

use crate::bank::{Cx, Design, ramp_fraction};
use crate::bank_burst::Bench;
use crate::bank_drift_trace::Circuit;
use crate::bank_load_trace::VECTORS;
use crate::bank_pkg::{Package, PkgBench};
use crate::deck::{GMIN, Tools};
use crate::devices::Pair;
use std::f64::consts::PI;
use std::fmt::Write as _;

/// The gate pulses' rise and fall time, s.
pub const EDGE: f64 = 100e-12;

/// Samples written per cycle.
pub const SAMPLES: usize = 64;

/// When the switches conduct, per flat (the PMOS on the high flat, the NMOS
/// on the low one, half a cycle later).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pulses {
    /// One window centred on the flat, this fraction of the flat wide (1:
    /// the whole flat; above 1 it reaches into the ramps).
    Flat(f64),
    /// Two windows at the flat's ends, each this fraction of the flat wide.
    Edges(f64),
}

/// The linear stage's error amplifier: each gate is
/// `bias ∓ gain (target − v(n))` clamped to the rails, through one pole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Servo {
    /// Gain, V/V.
    pub gain: f64,
    /// Each device's gate drive at zero error (class AB), V.
    pub bias: f64,
    /// The amplifier's output time constant, s.
    pub pole: f64,
}

/// The servo of the measurements.
pub const SERVO: Servo = Servo {
    gain: 1000.0,
    bias: 0.15,
    pole: 100e-12,
};

/// The sustainer's circuit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Topology {
    /// #18's ideal sine currents.
    Ideal,
    /// The switched flat-top clamp.
    Zvs(Pulses),
    /// The class-AB push-pull.
    Linear(Servo),
}

impl Topology {
    /// A short name for tables.
    pub fn name(self) -> String {
        match self {
            Topology::Ideal => "ideal".into(),
            Topology::Zvs(Pulses::Flat(w)) => format!("ZVS flat {w:.2}"),
            Topology::Zvs(Pulses::Edges(w)) => format!("ZVS edges 2×{w:.2}"),
            Topology::Linear(s) => format!("linear A={:.0}", s.gain),
        }
    }
}

/// A transient's length and resolution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Cycles in all.
    pub cycles: usize,
    /// ngspice's steps per cycle.
    pub steps: usize,
    /// The last cycles integrated and written.
    pub span: usize,
}

impl Run {
    /// The switched driver's run: it settles over hundreds of cycles.
    pub const ZVS: Run = Run {
        cycles: 800,
        steps: 4096,
        span: 55,
    };
    /// The linear driver's run: its loop holds the target from the start,
    /// the bank's envelope settling to the loop's own error over about 300
    /// cycles; the loop needs the finer step.
    pub const LINEAR: Run = Run {
        cycles: 400,
        steps: 8192,
        span: 55,
    };
    /// The ideal sustainer's run (#1068's steady window).
    pub const IDEAL: Run = Run {
        cycles: 20,
        steps: 8192,
        span: 15,
    };

    /// The first written cycle.
    pub fn start(self) -> usize {
        self.cycles - self.span
    }
}

/// One quantity the deck integrates: its node, its integrand and the scale
/// of the node's voltage per unit of the integral.
#[derive(Debug, Clone, PartialEq)]
pub struct Integral {
    /// The node (`e<name>`).
    pub name: &'static str,
    /// The integrand.
    pub expr: String,
    /// Volts per unit of `∫ expr dt`.
    pub scale: f64,
}

/// The integrals' order in [`SusBench::integrals`].
pub const QUANTITIES: [&str; 7] = ["sup", "gate", "gnet", "del", "bank", "load", "isq"];

/// fJ per J.
pub(crate) const FJ: f64 = 1e15;
/// `(µA)² ns` per `A² s`.
const ISQ: f64 = 1e21;

/// A bank and its sustainer.
#[derive(Debug, Clone, PartialEq)]
pub struct SusBench {
    /// The bank, its sustainer's ideal currents set for the target.
    pub bank: PkgBench,
    /// The drift, ppm.
    pub ppm: f64,
    /// The driver.
    pub topology: Topology,
    /// The driver's devices (their fin count the driver's size).
    pub pair: Pair,
    /// The temperature, °C.
    pub temp: f64,
}

impl SusBench {
    /// The reference bank detuned by `ppm`, its ideal sustainer's currents
    /// (`J_k = T_k Y_node(kω)`) holding the target wave.
    pub fn held(b: &Bench, ppm: f64) -> PkgBench {
        Self::held_design(b, b.d.shifted(ppm))
    }

    pub(crate) fn held_design(b: &Bench, design: Design) -> PkgBench {
        let mut p = PkgBench::fixed(b, Package::NONE);
        p.d = design;
        p.j =
            p.d.bank
                .harmonics()
                .map(|k| p.d.target(k) * p.y_bank(p.d.w(k)))
                .collect();
        p
    }

    /// The bench of `b` at `ppm` with `topology` on `pair` at `nfin` fins.
    pub fn new(
        b: &Bench,
        ppm: f64,
        topology: Topology,
        pair: &Pair,
        nfin: u32,
        temp: f64,
    ) -> SusBench {
        SusBench {
            bank: SusBench::held(b, ppm),
            ppm,
            topology,
            pair: pair.with_nfin(nfin),
            temp,
        }
    }

    /// The driver's fins per device.
    pub fn nfin(&self) -> u32 {
        self.pair.nmos.nfin
    }

    /// The supply, V.
    pub fn vdd(&self) -> f64 {
        self.bank.d.pick.vdd
    }

    /// The cycle, s.
    pub fn period(&self) -> f64 {
        1.0 / self.bank.d.pick.f
    }

    /// The flat's half-width in cycle phase (`π/2 − π r_c`).
    pub fn flat(&self) -> f64 {
        PI / 2.0 - PI * ramp_fraction()
    }

    /// The PMOS's on-windows in cycle phase from the high flat's centre
    /// (the NMOS's are half a cycle later).
    pub fn windows(&self) -> Vec<(f64, f64)> {
        let f = self.flat();
        match self.topology {
            Topology::Zvs(Pulses::Flat(w)) => vec![(-w * f, w * f)],
            Topology::Zvs(Pulses::Edges(w)) => {
                vec![(-f, -f + 2.0 * w * f), (f - 2.0 * w * f, f)]
            }
            Topology::Ideal | Topology::Linear(_) => Vec::new(),
        }
    }

    /// The deck's integrals ([`QUANTITIES`] order).
    pub fn integrals(&self) -> Vec<Integral> {
        let vdd = self.vdd();
        let ideal = self.topology == Topology::Ideal;
        let del = "v(n)*i(vsus)".to_string();
        let (sup, gate, gnet) = if ideal {
            (del.clone(), "0".into(), "0".into())
        } else {
            (
                format!("{vdd:e}*(-i(vdd))"),
                format!("{vdd:e}*(max(i(vmgp),0)+max(i(vmgn),0))"),
                "v(gp)*i(vmgp)+v(gn)*i(vmgn)".into(),
            )
        };
        let bank = (self.bank.d.res.iter().enumerate())
            .map(|(m, r)| format!("(v(n)-v(a{m}))^2/{:e}", r.rm))
            .collect::<Vec<_>>()
            .join("+");
        let load = format!("(v(n)-v(l))^2/{:e}", self.bank.load.r());
        let isq = "i(vsus)^2".to_string();
        let exprs = [sup, gate, gnet, del, bank, load, isq];
        QUANTITIES
            .iter()
            .zip(exprs)
            .map(|(&name, expr)| Integral {
                name,
                expr,
                scale: if name == "isq" { ISQ } else { FJ },
            })
            .collect()
    }

    /// The vectors the deck writes, in order.
    pub fn vectors(&self) -> Vec<String> {
        let r = self.bank.d.res.len();
        let mut v: Vec<String> = ["v(n)", "v(l)", "i(vsus)"].map(String::from).into();
        v.extend((0..r).map(|m| format!("v(b{m})")));
        v.extend((0..r).map(|m| format!("@l{m}[i]")));
        v.extend(QUANTITIES.iter().map(|q| format!("v(e{q})")));
        v
    }

    /// The target wave as a B-source expression of `time`, V.
    pub fn target_expr(&self) -> String {
        let d = &self.bank.d;
        let mut s = format!("{:e}", d.pick.vdd / 2.0);
        for k in d.bank.harmonics() {
            let t: Cx = d.target(k);
            let _ = write!(s, "+({:e})*cos({:e}*time+({:e}))", t.abs(), d.w(k), t.arg());
        }
        s
    }

    /// The driver's lines, its output on node `d`.
    pub fn driver(&self) -> String {
        self.driver_with(None)
    }

    fn driver_with(&self, gates: Option<&[String; 2]>) -> String {
        let vdd = self.vdd();
        let mut s = String::new();
        let devices = |s: &mut String| {
            s.push_str(&self.pair.pmos.instance("P", "d", "gp", "vdd", "vdd"));
            s.push_str(&self.pair.nmos.instance("N", "d", "gn", "0", "0"));
            s.push_str("VMGP gpx gp 0\nVMGN gnx gn 0\n");
        };
        match self.topology {
            Topology::Ideal => {
                let f = self.bank.d.pick.f;
                for (k, amp, ph) in self.bank.sources() {
                    let fk = f * k as f64;
                    let _ = writeln!(s, "I{k} 0 d SIN(0 {amp:e} {fk:e} 0 0 {ph:e})");
                }
            }
            Topology::Zvs(_) => {
                let _ = writeln!(s, "VDD vdd 0 {vdd:e}");
                devices(&mut s);
                if let Some([p, n]) = gates {
                    s.push_str(&self.pulse_chain("gp", "gpbase", -vdd, 0.0));
                    s.push_str(&self.pulse_chain("gn", "gnbase", vdd, 0.5));
                    s.push_str(p);
                    s.push_str(n);
                } else {
                    s.push_str(&self.pulse_chain("gp", "gpx", -vdd, 0.0));
                    s.push_str(&self.pulse_chain("gn", "gnx", vdd, 0.5));
                }
            }
            Topology::Linear(v) => {
                let _ = writeln!(s, "VDD vdd 0 {vdd:e}");
                devices(&mut s);
                let _ = writeln!(s, "BT tg 0 V={}", self.target_expr());
                let c = v.pole / 1e3;
                let amp = |g: &str, at: f64, err: &str| {
                    format!(
                        "BC{g} c{g}0 0 V=min(max({at:e}{err},0),{vdd:e})\nRC{g} c{g}0 c{g} 1e3\n\
CC{g} c{g} 0 {c:e} IC={at:e}\nBG{g} {g}x 0 V=v(c{g})\n"
                    )
                };
                let gain = v.gain;
                s.push_str(&amp("gp", vdd - v.bias, &format!("-{gain:e}*(v(tg)-v(n))")));
                s.push_str(&amp("gn", v.bias, &format!("+{gain:e}*(v(n)-v(tg))")));
            }
        }
        s
    }

    pub(crate) fn pulse_timing(&self, (a, b): (f64, f64), shift: f64) -> (f64, f64) {
        let t = self.period();
        let (a, b) = (a / (2.0 * PI) * t, b / (2.0 * PI) * t);
        let delay = ((a + shift * t).rem_euclid(t) - EDGE / 2.0).max(0.0);
        (delay, b - a - EDGE)
    }

    /// The series chain of `PULSE` sources from the gate's off level to
    /// node `<gate>x`, one per window, each stepping by `step`, shifted by
    /// `shift` cycles.
    fn pulse_chain(&self, gate: &str, output: &str, step: f64, shift: f64) -> String {
        let t = self.period();
        let off = if step < 0.0 { -step } else { 0.0 };
        let mut s = format!("V{gate}0 {gate}0 0 {off:e}\n");
        let w = self.windows();
        for (i, &window) in w.iter().enumerate() {
            let (td, width) = self.pulse_timing(window, shift);
            let next = if i + 1 == w.len() {
                output.to_string()
            } else {
                format!("{gate}{}", i + 1)
            };
            let _ = writeln!(
                s,
                "V{gate}{} {next} {gate}{i} PULSE(0 {step:e} {td:e} {EDGE:e} {EDGE:e} {:e} {t:e})",
                i + 1,
                width
            );
        }
        s
    }

    /// The deck over `run` with `tools`' cards and model.
    pub fn deck(&self, tools: &Tools, run: Run) -> String {
        self.deck_with(tools, run, &Circuit::default())
    }

    pub(crate) fn deck_with(&self, tools: &Tools, run: Run, circuit: &Circuit) -> String {
        let d = &self.bank.d;
        let x = self.bank.x0();
        let r = d.res.len();
        let t = self.period();
        let mut s = format!(
            "* recant bank sustainer (#1097)\n.include {}\n.temp {}\n\
.option reltol=1e-6 abstol=1e-15 vntol=1e-9 gmin={GMIN:e} interp\n",
            tools.models.display(),
            self.temp
        );
        let _ = writeln!(s, "CS n 0 {:e} IC={:e}", d.c0(), x[0]);
        for (m, res) in d.res.iter().enumerate() {
            let _ = writeln!(s, "R{m} n a{m} {:e}", res.rm);
            let _ = writeln!(s, "L{m} a{m} b{m} {:e} IC={:e}", res.lm, x[1 + 2 * m]);
            let _ = writeln!(s, "CM{m} b{m} 0 {:e} IC={:e}", res.cm, x[2 + 2 * m]);
        }
        let _ = writeln!(s, "RL n l {:e}", self.bank.load.r());
        let load_ic = x[1 + 2 * r];
        if let Some(load) = &circuit.load {
            s.push_str(&load.elements(self.bank.load.c, load_ic));
        } else {
            let _ = writeln!(s, "CL l 0 {:e} IC={:e}", self.bank.load.c, load_ic);
        }
        s.push_str(&self.driver_with(circuit.gates.as_ref()));
        s.push_str("VSUS d n 0\n");
        let t0 = run.start() as f64 * t;
        let mut integrals = self.integrals();
        let mut integration_gate = format!("u(time-{t0:e})");
        if let Some(load) = &circuit.load {
            integrals.push(load.integral());
            let start = t0 - 0.75 * t;
            let _ = writeln!(
                s,
                "Vmeasure measure 0 PWL(0 0 {start:e} 0 {:e} 1)",
                start + EDGE
            );
            integration_gate = "v(measure)".into();
        }
        for q in integrals {
            let _ = writeln!(
                s,
                "B{0} 0 e{0} I={1:e}*({2})*{integration_gate}\nC{0} e{0} 0 1e-12 IC=0",
                q.name,
                q.scale * 1e-12,
                q.expr
            );
        }
        let mut vectors = self.vectors();
        if circuit.load.is_some() {
            vectors.extend(VECTORS.map(String::from));
        }
        let list = vectors.join(" ");
        let _ = writeln!(s, ".save {list}");
        let (h, out) = (t / run.steps as f64, t / SAMPLES as f64);
        let end = run.cycles as f64 * t;
        let _ = writeln!(s, ".tran {out:e} {end:e} {:e} {h:e} uic", t0 - out);
        let _ = writeln!(
            s,
            ".control\npre_osdi {}\nset num_threads=1\nset numdgt=12\nset width=4096\nrun\nprint {list}\n.endc\n.end",
            tools.osdi.display()
        );
        s
    }
}
