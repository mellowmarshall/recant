//! The #18 reference bank behind a package (issue #1094, #295 Phase 1
//! Gate G5): a series rail resistance `R_pkg` and inductance `L_pkg`
//! between the bank node and the on-die rail, in steady-state phasors and
//! in ngspice decks.
//!
//! **The circuit.** The bank node `n` holds the static capacitance, the
//! BVD branches and the sustainer's feed-forward currents (as in
//! [`crate::bank_burst`]); the package `R_pkg`–`L_pkg` runs from `n` to
//! the rail node `r`, which drives the data load `R_L`–`C_L`. The package
//! and the load are one series branch, of impedance
//! `Z_br(k) = (R_pkg + R_L) + j(ω_k L_pkg − 1/(ω_k C_L))` at harmonic `k`.
//!
//! **Two drives.** [`Drive::Trimmed`]: the bank is trimmed for the package
//! (each `L_m` set so the node's susceptance at its harmonic is zero with
//! the branch `1/Z_br`, the split kept) and the sustainer's currents set so
//! the rail carries exactly the target wave: `V_rail = T_k`,
//! `I_L = T_k / Z_L`, `V_bank = I_L Z_br`, `J = V_bank Y_bank`.
//! [`Drive::Fixed`]: the #18 bank and its sustainer unchanged (trimmed for
//! no package), the package put in: `V_bank = J / Y_bank`, the rail what
//! the divider leaves.
//!
//! **Q.** A scale `q` on every resonator's unloaded Q (`R_m = √(L_m/C_m) /
//! (q Q_k)`), the trim redone for it.
//!
//! **η** is #142's basis (as [`crate::bank_lock_account::Account::eta`]):
//! one minus the clock's loss per cycle over `C_T V²`, `C_T = C₀ + C_L`.
//! The clock's loss is the motional loss (`η_bank`) and the package's
//! (`η_total`); `R_L`'s loss is the logic's own.

use crate::bank::{Cx, Design, Load};
use crate::bank_burst::{Bench, Run};
use std::fmt::Write as _;

/// The series package from the bank node to the rail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Package {
    /// `R_pkg`, Ω.
    pub r: f64,
    /// `L_pkg`, H.
    pub l: f64,
}

impl Package {
    /// No package: the rail is the bank node.
    pub const NONE: Package = Package { r: 0.0, l: 0.0 };

    /// The package's impedance at `w`.
    pub fn z(self, w: f64) -> Cx {
        Cx::new(self.r, w * self.l)
    }
}

/// How the bank meets its package (module notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drive {
    /// Trimmed for the package, the rail at the target.
    Trimmed,
    /// The #18 bank and sustainer, the package put in.
    Fixed,
}

/// One harmonic's steady state behind the package.
#[derive(Debug, Clone, PartialEq)]
pub struct PkgHarmonic {
    /// The harmonic.
    pub k: usize,
    /// The bank node's voltage phasor.
    pub bank: Cx,
    /// The rail's voltage phasor.
    pub rail: Cx,
    /// The package's (and the load's) current phasor.
    pub il: Cx,
    /// The data load capacitor's voltage phasor.
    pub vl: Cx,
    /// Each motional current phasor.
    pub im: Vec<Cx>,
    /// The sustainer's current phasor.
    pub j: Cx,
}

/// A bank behind a package, its drive set.
#[derive(Debug, Clone, PartialEq)]
pub struct PkgBench {
    /// The bank.
    pub d: Design,
    /// The data load.
    pub load: Load,
    /// The package.
    pub pkg: Package,
    /// The drive.
    pub drive: Drive,
    /// The sustainer's current phasor per harmonic.
    pub j: Vec<Cx>,
}

/// Steady-state energies per cycle, J.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Energies {
    /// The sustainer's energy into the bank node.
    pub delivered: f64,
    /// Motional loss (`E_bank`).
    pub bank: f64,
    /// Package loss (`E_pkg`).
    pub pkg: f64,
    /// Data load loss (`E_load`).
    pub load: f64,
    /// Stored energy above the DC (time average).
    pub stored: f64,
}

impl PkgBench {
    /// Base bench `b` trimmed for `pkg` at Q scale `q`, the rail at the
    /// target.
    pub fn trimmed(b: &Bench, pkg: Package, q: f64) -> PkgBench {
        let mut p = PkgBench {
            d: b.d.clone(),
            load: b.load,
            pkg,
            drive: Drive::Trimmed,
            j: Vec::new(),
        };
        p.retrim(q);
        p.j =
            p.d.bank
                .harmonics()
                .map(|k| {
                    let w = p.d.w(k);
                    p.d.target(k) / p.z_load(w) / p.y_branch(w) * p.y_bank(w)
                })
                .collect();
        p
    }

    /// Base bench `b` and its sustainer unchanged, `pkg` put in.
    pub fn fixed(b: &Bench, pkg: Package) -> PkgBench {
        let d = &b.d;
        let j = d
            .bank
            .harmonics()
            .map(|k| d.target(k) * d.node_y(d.w(k), d.trim))
            .collect();
        PkgBench {
            d: b.d.clone(),
            load: b.load,
            pkg,
            drive: Drive::Fixed,
            j,
        }
    }

    /// The data load's impedance at `w`.
    pub fn z_load(&self, w: f64) -> Cx {
        Cx::new(self.load.r(), -1.0 / (w * self.load.c))
    }

    /// The package-and-load branch's admittance at `w`.
    pub fn y_branch(&self, w: f64) -> Cx {
        Cx::new(1.0, 0.0) / (self.pkg.z(w) + self.z_load(w))
    }

    /// The bank node's admittance at `w`: static capacitance, motional
    /// branches and the package-and-load branch.
    pub fn y_bank(&self, w: f64) -> Cx {
        let one = Cx::new(1.0, 0.0);
        self.d
            .res
            .iter()
            .fold(Cx::new(0.0, w * self.d.c0()) + self.y_branch(w), |y, r| {
                y + one / r.z(w)
            })
    }

    /// Set every `R_m` for Q scale `q` and every `L_m` so the bank node's
    /// susceptance at its harmonic is zero with the package-and-load
    /// branch ([`Design::trim`]'s fixed point).
    fn retrim(&mut self, q: f64) {
        let qk = |p: &PkgBench, k: usize| q * p.d.qm.q(k, p.d.pick.f);
        for n in 0..self.d.res.len() {
            let r = self.d.res[n];
            self.d.res[n].rm = (r.lm / r.cm).sqrt() / qk(self, r.k);
        }
        for _ in 0..50 {
            let mut change = 0.0f64;
            for n in 0..self.d.res.len() {
                let r = self.d.res[n];
                let w = self.d.w(r.k);
                let s = (self.y_bank(w) - Cx::new(1.0, 0.0) / r.z(w)).im;
                let x = (1.0 + (1.0 - 4.0 * s * s * r.rm * r.rm).max(0.0).sqrt()) / (2.0 * s);
                let lm = (x + 1.0 / (w * r.cm)) / w;
                change = change.max((lm / r.lm - 1.0).abs());
                self.d.res[n].lm = lm;
                self.d.res[n].rm = (lm / r.cm).sqrt() / qk(self, r.k);
            }
            if change < 1e-13 {
                break;
            }
        }
    }

    /// The steady state of every harmonic.
    pub fn steady(&self) -> Vec<PkgHarmonic> {
        let one = Cx::new(1.0, 0.0);
        self.d
            .bank
            .harmonics()
            .zip(&self.j)
            .map(|(k, &j)| {
                let w = self.d.w(k);
                let bank = j / self.y_bank(w);
                let il = bank * self.y_branch(w);
                PkgHarmonic {
                    k,
                    bank,
                    rail: il * self.z_load(w),
                    il,
                    vl: il / Cx::new(0.0, w * self.load.c),
                    im: self.d.res.iter().map(|r| bank * (one / r.z(w))).collect(),
                    j,
                }
            })
            .collect()
    }

    /// The steady state's energies per cycle.
    pub fn energies(&self) -> Energies {
        let f = self.d.pick.f;
        let mut e = Energies {
            delivered: 0.0,
            bank: 0.0,
            pkg: 0.0,
            load: 0.0,
            stored: 0.0,
        };
        for h in self.steady() {
            let w = self.d.w(h.k);
            let i2 = h.il.abs().powi(2);
            e.delivered += 0.5 * (h.bank.re * h.j.re + h.bank.im * h.j.im) / f;
            e.pkg += 0.5 * self.pkg.r * i2 / f;
            e.load += 0.5 * self.load.r() * i2 / f;
            e.stored += 0.25
                * (self.d.c0() * h.bank.abs().powi(2)
                    + self.load.c * h.vl.abs().powi(2)
                    + self.pkg.l * i2);
            for (r, i) in self.d.res.iter().zip(&h.im) {
                let vc = *i / Cx::new(0.0, w * r.cm);
                e.bank += 0.5 * r.rm * i.abs().powi(2) / f;
                e.stored += 0.25 * (r.lm * i.abs().powi(2) + r.cm * vc.abs().powi(2));
            }
        }
        e
    }

    /// `C_T V²`, `C_T = C₀ + C_L` (#142's basis), J.
    pub fn ct_v2(&self) -> f64 {
        (self.d.c0() + self.load.c) * self.d.pick.vdd.powi(2)
    }

    /// The initial state: the node, each `(i_m, v_bm)`, the load
    /// capacitor's voltage, the package's current.
    pub fn x0(&self) -> Vec<f64> {
        let dc = self.d.pick.vdd / 2.0;
        let r = self.d.res.len();
        let mut x = vec![dc; 3 + 2 * r];
        x[2 + 2 * r] = 0.0;
        (0..r).for_each(|m| x[1 + 2 * m] = 0.0);
        for h in self.steady() {
            let w = self.d.w(h.k);
            x[0] += h.bank.re;
            for (m, (res, i)) in self.d.res.iter().zip(&h.im).enumerate() {
                x[1 + 2 * m] += i.re;
                x[2 + 2 * m] += (*i / Cx::new(0.0, w * res.cm)).re;
            }
            x[1 + 2 * r] += h.vl.re;
            x[2 + 2 * r] += h.il.re;
        }
        x
    }

    /// The sustainer's `SIN` per harmonic: `(k, amplitude, phase in
    /// degrees)` (`Re(J e^{jkωt}) = |J| sin(kωt + φ)`).
    pub fn sources(&self) -> Vec<(usize, f64, f64)> {
        self.d
            .bank
            .harmonics()
            .zip(&self.j)
            .map(|(k, j)| (k, j.abs(), j.re.atan2(-j.im).to_degrees()))
            .collect()
    }

    /// The vectors the deck writes, in order.
    pub fn vectors(&self) -> Vec<String> {
        let r = self.d.res.len();
        let mut v: Vec<String> = ["v(n)", "v(r)", "v(l)", "@cl[i]"].map(String::from).into();
        v.extend((0..r).map(|m| format!("v(b{m})")));
        v.extend((0..r).map(|m| format!("@l{m}[i]")));
        v.push("i(vsus)".into());
        v
    }

    /// The package's elements from `n` to `r`.
    fn package_lines(&self, il0: f64) -> String {
        let p = self.pkg;
        match (p.r > 0.0, p.l > 0.0) {
            (false, false) => "VP n r 0\n".into(),
            (true, false) => format!("RP n r {:e}\n", p.r),
            (false, true) => format!("LP n r {:e} IC={il0:e}\n", p.l),
            (true, true) => format!("RP n p {:e}\nLP p r {:e} IC={il0:e}\n", p.r, p.l),
        }
    }

    /// The steady window's deck over `run`, from [`PkgBench::x0`].
    pub fn deck(&self, run: Run) -> String {
        let d = &self.d;
        let x = self.x0();
        let n = x.len();
        let mut s = String::from(
            "* recant bank package (#1094)\n.option reltol=1e-7 abstol=1e-16 vntol=1e-10 interp\n",
        );
        let _ = writeln!(s, "CS n 0 {:e} IC={:e}", d.c0(), x[0]);
        for (m, r) in d.res.iter().enumerate() {
            let _ = writeln!(s, "R{m} n a{m} {:e}", r.rm);
            let _ = writeln!(s, "L{m} a{m} b{m} {:e} IC={:e}", r.lm, x[1 + 2 * m]);
            let _ = writeln!(s, "CM{m} b{m} 0 {:e} IC={:e}", r.cm, x[2 + 2 * m]);
        }
        s.push_str(&self.package_lines(x[n - 1]));
        let _ = writeln!(s, "RL r l {:e}", self.load.r());
        let _ = writeln!(s, "CL l 0 {:e} IC={:e}", self.load.c, x[n - 2]);
        for (k, amp, ph) in self.sources() {
            let f = d.pick.f * k as f64;
            let _ = writeln!(s, "I{k} 0 sus SIN(0 {amp:e} {f:e} 0 0 {ph:e})");
        }
        s.push_str("VSUS sus n 0\n");
        let list = self.vectors().join(" ");
        let _ = writeln!(s, ".save {list}");
        let t = 1.0 / d.pick.f;
        let (h, out) = (t / run.steps as f64, t / run.samples as f64);
        let _ = writeln!(s, ".tran {out:e} {:e} 0 {h:e} uic", run.cycles as f64 * t);
        let _ = writeln!(
            s,
            ".control\nset num_threads=1\nset numdgt=12\nset width=4096\nrun\nprint {list}\n.endc\n.end"
        );
        s
    }
}
