//! Transmission-gate on-resistance from ngspice DC sweeps (issue #86).
//!
//! A transmission gate (TG) is one NMOS and one PMOS in parallel, fully on:
//! NMOS gate at Vdd, PMOS gate at 0, bodies at the rails as in the ASAP7
//! cells. The deck holds several independent copies, each between a node
//! `a` (the swept signal voltage `V_in`) and a source a small `±dv` away:
//!
//! Each TG is a [`Tg`]: the cell's devices with their source/drain contact
//! resistance, one series resistor per device terminal, so the NMOS and the
//! PMOS stay two parallel branches between the TG's nodes (issue #94).
//!
//! - `t1`..`tk`: chains of 1..k TGs in series.
//! - `n` and `p`: the NMOS alone and the PMOS alone (the per-device split).
//! - `h`: one TG at `dv / 2` (the linearity check).
//!
//! **Method.** Each copy is driven at `V_in + dv` and, in a second copy, at
//! `V_in − dv`; the on-conductance is the symmetric difference
//! `G = (I(−dv) − I(+dv)) / (2 dv)` (with source-current signs), which
//! cancels the even-order terms of I(V) and any current that does not depend
//! on the drain-source voltage (gate tunnelling into the channel), so it is
//! `dI/dV` at `Vds = 0` to second order in `dv`. One `.dc` sweep of `V_in`
//! gives the whole curve; the `h` copy measures the halved-`dv` value at
//! every point and the tests compare with ngspice's own small-signal (`.ac`)
//! conductance, an independent linearization.
//!
//! **Checks.** ngspice can return a failed operating point without an error,
//! so [`curve`] rejects a result unless every copy conducts (`G > 0`, finite),
//! the current balances between its two terminals (no significant current
//! leaves through the gates or bodies; [`BALANCE_TOL`]), the TG equals NMOS
//! plus PMOS (a check of the solver and the netlist: each copy's terminals
//! are held by sources), the sweep has every point, and each internal chain node
//! lies strictly between its neighbours.

use std::collections::BTreeMap;

use crate::deck::Tools;
use crate::devices::{self, Tg};
use crate::ngspice;

/// Largest mismatch allowed between the two terminal conductances of a copy,
/// and between the TG and its NMOS plus PMOS, as a fraction of the
/// conductance of the copy's chain of TGs (for the NMOS-only and PMOS-only
/// copies, of one TG: an off device's own conductance can be comparable to
/// the change of its gate leakage). Over the issue's whole sweep (2026-11-02)
/// the largest mismatches were 2.0e-6 (TG copies), 8.8e-7 (single devices)
/// and 9.7e-7 (TG vs NMOS + PMOS), at the 7 digits ngspice prints.
pub const BALANCE_TOL: f64 = 1e-5;

/// Newton iterations allowed per point of the `.dc` sweep (ngspice's
/// `itl2`, default 50). With the contact resistors, the 3-fin TG at SLVT
/// TT 25 °C, 0.70 V did not converge at one point within the default under
/// the tight tolerances of [`devices::header`] (2026-11-06); every result
/// still passes the same checks.
pub const ITL2: u32 = 500;

/// One sweep of the signal voltage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sweep {
    /// Supply (the NMOS gate and the PMOS body), volts.
    pub vdd: f64,
    /// Temperature, °C.
    pub temp: f64,
    /// `V_in` step from 0 to `vdd`, volts.
    pub step: f64,
    /// Half the drain-source difference, volts.
    pub dv: f64,
    /// Longest chain (1..=3 for the issue).
    pub depth: usize,
    /// Swap every device's drain and source.
    pub swap: bool,
}

impl Sweep {
    /// The issue's sweep: 10 mV steps, `dv` 5 mV, chains up to 3.
    pub fn new(vdd: f64, temp: f64) -> Sweep {
        Sweep {
            vdd,
            temp,
            step: 0.01,
            dv: 0.005,
            depth: 3,
            swap: false,
        }
    }

    /// Number of sweep points.
    pub fn points(&self) -> usize {
        (self.vdd / self.step).round() as usize + 1
    }
}

/// One copy (part) of the deck: name, number of TGs in series, which devices,
/// and its `dv`.
struct Part {
    name: String,
    k: usize,
    nmos: bool,
    pmos: bool,
    dv: f64,
}

fn parts(s: &Sweep) -> Vec<Part> {
    let copy = |name: String, k, nmos, pmos, dv| Part {
        name,
        k,
        nmos,
        pmos,
        dv,
    };
    let mut out: Vec<Part> = (1..=s.depth)
        .map(|k| copy(format!("t{k}"), k, true, true, s.dv))
        .collect();
    out.push(copy("n".into(), 1, true, false, s.dv));
    out.push(copy("p".into(), 1, false, true, s.dv));
    out.push(copy("h".into(), 1, true, true, s.dv / 2.0));
    out
}

/// The TG devices of `p` between nodes `x` and `y` (drain toward `x` unless
/// `swap`), named after `name`, each device behind its own contact
/// resistors (none where the contact is 0).
pub(crate) fn tg(
    p: &Tg,
    name: &str,
    x: &str,
    y: &str,
    swap: bool,
    nmos: bool,
    pmos: bool,
) -> String {
    let mut out = String::new();
    let devs = [
        (nmos, &p.nmos, "n", "vdd", "0"),
        (pmos, &p.pmos, "p", "0", "vdd"),
    ];
    for (on, dev, k, g, b) in devs {
        if !on {
            continue;
        }
        let mut side = |node: &str, r: f64, tag: &str| {
            if r > 0.0 {
                let inner = format!("{name}{k}{tag}");
                out += &format!("R{inner} {node} {inner} {r}\n");
                inner
            } else {
                node.to_string()
            }
        };
        let (dx, dy) = (side(x, p.contact.0, "x"), side(y, p.contact.1, "y"));
        let (d, s) = if swap { (dy, dx) } else { (dx, dy) };
        out += &dev.instance(&format!("{name}{k}"), &d, g, &s, b);
    }
    out
}

/// The sweep deck for the devices `p` (see the module notes). It prints
/// `g_<copy>` (from the driven terminal) and `gb_<copy>` (from the `a`
/// terminal), siemens, and for chains `f_<copy><side><j>`, the position of
/// internal node `j` between `a` (0) and the driven node (1).
pub fn deck(tools: &Tools, p: &Tg, s: &Sweep) -> String {
    let (mut net, mut nodesets, mut lets, mut names) =
        (String::new(), Vec::new(), String::new(), Vec::new());
    for c in parts(s) {
        for (side, sign) in [("p", 1.0), ("m", -1.0)] {
            let hi = format!("{}{side}", c.name);
            let lo = format!("{hi}a");
            net += &format!("V{hi} {hi} a {}\nV{lo} a {lo} 0\n", sign * c.dv);
            let node = |j: usize| match j {
                0 => hi.clone(),
                j if j == c.k => lo.clone(),
                j => format!("{hi}_{j}"),
            };
            for j in 0..c.k {
                let name = format!("{hi}{j}");
                net += &tg(p, &name, &node(j), &node(j + 1), s.swap, c.nmos, c.pmos);
            }
            for j in 1..c.k {
                let first = sign * c.dv * (1.0 - j as f64 / c.k as f64);
                nodesets.push(format!("v({})={first}", node(j)));
                let f = format!("f_{}{side}{j}", c.name);
                lets += &format!("let {f} = ({sign}*(v({}) - v(a)))/{}\n", node(j), c.dv);
                names.push(f);
            }
        }
        let n = &c.name;
        let two = 2.0 * c.dv;
        lets += &format!("let g_{n} = (i(v{n}m) - i(v{n}p))/{two}\n");
        lets += &format!("let gb_{n} = (i(v{n}ma) - i(v{n}pa))/{two}\n");
        names.extend([format!("g_{n}"), format!("gb_{n}")]);
    }
    let nodeset = if nodesets.is_empty() {
        String::new()
    } else {
        format!(".nodeset {}\n", nodesets.join(" "))
    };
    format!(
        "{}.options itl2={ITL2}\nVin a 0 0\n{net}{nodeset}{}",
        devices::header(
            tools,
            &format!("transmission gate R_on sweep, Vdd {} V", s.vdd),
            s.temp,
            s.vdd
        ),
        devices::control(
            tools,
            &format!(
                "dc vin 0 {} {}\n{lets}print {}\n",
                s.vdd,
                s.step,
                names.join(" ")
            )
        )
    )
}

/// The conductances of one sweep, siemens, at each `v_in`.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// The swept signal voltage, volts.
    pub v_in: Vec<f64>,
    /// `chain[k - 1]`: `k` TGs in series.
    pub chain: Vec<Vec<f64>>,
    /// The NMOS alone.
    pub nmos: Vec<f64>,
    /// The PMOS alone.
    pub pmos: Vec<f64>,
    /// One TG at half the drain-source difference.
    pub half: Vec<f64>,
}

/// Read and check a sweep's printed table (see the module notes).
pub fn curve(t: &BTreeMap<String, Vec<f64>>, s: &Sweep) -> Result<Curve, String> {
    let n = s.points();
    let col = |name: &str| -> Result<&Vec<f64>, String> {
        let v = t.get(name).ok_or(format!("no {name} in the output"))?;
        if v.len() != n {
            return Err(format!("{name} has {} points, expected {n}", v.len()));
        }
        Ok(v)
    };
    let v_in = col("v-sweep")?.clone();
    if let Some(i) = (0..n).find(|&i| (v_in[i] - i as f64 * s.step).abs() > 1e-6 * s.step) {
        return Err(format!("sweep point {i} is {} V", v_in[i]));
    }
    let at = |i: usize| format!("V_in = {:.3} V", v_in[i]);
    let mut g = BTreeMap::new();
    let tg1 = col("g_t1")?;
    for c in parts(s) {
        let (front, back) = (
            col(&format!("g_{}", c.name))?,
            col(&format!("gb_{}", c.name))?,
        );
        for i in 0..n {
            if !(front[i].is_finite() && front[i] > 0.0) {
                return Err(format!("{}: G = {} S at {}", c.name, front[i], at(i)));
            }
            if (back[i] - front[i]).abs() > BALANCE_TOL * tg1[i] / c.k as f64 {
                return Err(format!(
                    "{}: terminal currents differ ({} S vs {} S) at {}",
                    c.name,
                    front[i],
                    back[i],
                    at(i)
                ));
            }
        }
        for side in ["p", "m"] {
            let f: Vec<&Vec<f64>> = (1..c.k)
                .map(|j| col(&format!("f_{}{side}{j}", c.name)))
                .collect::<Result<_, _>>()?;
            for i in 0..n {
                let mut prev = 1.0;
                for (j, fj) in f.iter().enumerate() {
                    if !(fj[i] > 0.0 && fj[i] < prev) {
                        return Err(format!(
                            "{}{side}: internal node {} at {} of the drop at {}",
                            c.name,
                            j + 1,
                            fj[i],
                            at(i)
                        ));
                    }
                    prev = fj[i];
                }
            }
        }
        g.insert(c.name, front.clone());
    }
    let mut take = |name: &str| g.remove(name).unwrap_or_default();
    let out = Curve {
        v_in: v_in.clone(),
        chain: (1..=s.depth).map(|k| take(&format!("t{k}"))).collect(),
        nmos: take("n"),
        pmos: take("p"),
        half: take("h"),
    };
    for i in 0..n {
        let sum = out.nmos[i] + out.pmos[i];
        if (sum / out.chain[0][i] - 1.0).abs() > BALANCE_TOL {
            return Err(format!(
                "TG {} S is not NMOS + PMOS {sum} S at {}",
                out.chain[0][i],
                at(i)
            ));
        }
    }
    Ok(out)
}

/// Run [`deck`] and read it with [`curve`].
pub fn run(tools: &Tools, p: &Tg, s: &Sweep) -> Result<Curve, String> {
    run_deck(tools, s, &deck(tools, p, s))
}

/// Run a sweep deck text (normally from [`deck`]) and read it with [`curve`].
pub fn run_deck(tools: &Tools, s: &Sweep, deck: &str) -> Result<Curve, String> {
    let out = ngspice::run(&tools.ngspice, &tools.lib_dir, deck).map_err(|e| e.to_string())?;
    curve(&ngspice::table(&out)?, s).map_err(|e| format!("{e}\n(Vdd {} V)", s.vdd))
}

/// A small-signal deck for one TG with both terminals at `v_in` (an
/// operating point with `Vds = 0`): ngspice's linearized conductance from a
/// 1 Hz `.ac` analysis, as seen at the far terminal (`g_ac`) and at the
/// driven one (`g_in`), siemens.
pub fn ac_deck(tools: &Tools, p: &Tg, s: &Sweep, v_in: f64) -> String {
    format!(
        "{}Vin a 0 dc {v_in} ac 1\nVs b 0 dc {v_in}\nVsb b s 0\n{}{}",
        devices::header(tools, "transmission gate small-signal R_on", s.temp, s.vdd),
        tg(p, "1", "a", "s", s.swap, true, true),
        devices::control(
            tools,
            "ac lin 1 1 1\nlet g_ac = -real(i(vsb))\nlet g_in = -real(i(vin))\nprint g_ac\nprint g_in\n"
        )
    )
}

/// Run [`ac_deck`]: the conductance in siemens. Fails unless it is positive
/// and the two terminals agree within [`BALANCE_TOL`].
pub fn run_ac(tools: &Tools, p: &Tg, s: &Sweep, v_in: f64) -> Result<f64, String> {
    let out = ngspice::run(&tools.ngspice, &tools.lib_dir, &ac_deck(tools, p, s, v_in))
        .map_err(|e| e.to_string())?;
    let v = ngspice::values(&out);
    match (v.get("g_ac"), v.get("g_in")) {
        (Some(&g), Some(&gi)) if g > 0.0 && (gi / g - 1.0).abs() <= BALANCE_TOL => Ok(g),
        _ => Err(format!("small-signal run failed at {v_in} V:\n{out}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    fn pair() -> Tg {
        let d = |model: &str| Device {
            model: model.into(),
            l: 2e-8,
            nfin: 1,
        };
        Tg {
            nmos: d("nmos_rvt"),
            pmos: d("pmos_rvt"),
            contact: (0.0, 0.0),
        }
    }

    fn tools() -> Tools {
        Tools {
            ngspice: "ngspice".into(),
            lib_dir: "lib".into(),
            osdi: "b.osdi".into(),
            models: "m.lib".into(),
        }
    }

    #[test]
    fn deck_text() {
        let s = Sweep::new(0.4, 100.0);
        assert_eq!(s.points(), 41);
        let d = deck(&tools(), &pair(), &s);
        for line in [
            ".temp 100\n",
            "Vdd vdd 0 0.4\n.options itl2=500\nVin a 0 0\n",
            "Vt1p t1p a 0.005\nVt1pa a t1pa 0\nNt1p0n t1p vdd t1pa 0 nmos_rvt L=2e-8 nfin=1\n\
Nt1p0p t1p 0 t1pa vdd pmos_rvt L=2e-8 nfin=1\n",
            "Vt3m t3m a -0.005\n",
            "Nt3m1n t3m_1 vdd t3m_2 0 nmos_rvt",
            "Nt3m2p t3m_2 0 t3ma vdd pmos_rvt",
            "Vnp np a 0.005\nVnpa a npa 0\nNnp0n np vdd npa 0 nmos_rvt L=2e-8 nfin=1\nVnm ",
            "Vhp hp a 0.0025\n",
            ".nodeset v(t2p_1)=0.0025 v(t2m_1)=-0.0025 v(t3p_1)=0.003333333333333334",
            "dc vin 0 0.4 0.01\n",
            "let f_t3p2 = (1*(v(t3p_2) - v(a)))/0.005\n",
            "let f_t3m1 = (-1*(v(t3m_1) - v(a)))/0.005\n",
            "let g_t1 = (i(vt1m) - i(vt1p))/0.01\n",
            "let gb_h = (i(vhma) - i(vhpa))/0.005\n",
            "print g_t1 gb_t1 f_t2p1 f_t2m1 g_t2 gb_t2 f_t3p1",
        ] {
            assert!(d.contains(line), "missing {line:?} in\n{d}");
        }
        assert!(!d.contains("Nnp0p") && !d.contains("Npp0n"));
        let swapped = deck(&tools(), &pair(), &Sweep { swap: true, ..s });
        assert!(swapped.contains("Nt1p0n t1pa vdd t1p 0 nmos_rvt"));
        // contacts: one resistor per device terminal, the devices between
        let c = Tg {
            contact: (50.0, 25.5),
            ..pair()
        };
        let d = deck(&tools(), &c, &s);
        assert!(d.contains(
            "Rt1p0nx t1p t1p0nx 50\nRt1p0ny t1pa t1p0ny 25.5\n\
Nt1p0n t1p0nx vdd t1p0ny 0 nmos_rvt L=2e-8 nfin=1\n\
Rt1p0px t1p t1p0px 50\nRt1p0py t1pa t1p0py 25.5\n\
Nt1p0p t1p0px 0 t1p0py vdd pmos_rvt"
        ));
        let sw = deck(&tools(), &c, &Sweep { swap: true, ..s });
        assert!(sw.contains("Nt1p0n t1p0ny vdd t1p0nx 0 nmos_rvt"));
        let half = Tg {
            contact: (0.0, 25.5),
            ..pair()
        };
        assert!(deck(&tools(), &half, &s).contains("Nt1p0n t1p vdd t1p0ny 0 nmos_rvt"));
    }

    #[test]
    fn ac_deck_text() {
        let d = ac_deck(&tools(), &pair(), &Sweep::new(0.7, 25.0), 0.35);
        assert!(d.contains("Vin a 0 dc 0.35 ac 1\nVs b 0 dc 0.35\nVsb b s 0\n"));
        assert!(d.contains("N1n a vdd s 0 nmos_rvt L=2e-8 nfin=1\nN1p a 0 s vdd pmos_rvt"));
        assert!(d.contains("ac lin 1 1 1\nlet g_ac = -real(i(vsb))\nlet g_in = -real(i(vin))\n"));
    }

    /// A real ngspice 45.2 output of [`deck`] (RVT SS cards with the #14
    /// shifts, 100 °C, Vdd 0.4 V, `step` 0.05 V; see the file's head).
    const RECORDED: &str = include_str!("../tests/data/tgate_rvt_ss_0v40.txt");

    fn recorded_sweep() -> Sweep {
        Sweep {
            step: 0.05,
            ..Sweep::new(0.4, 100.0)
        }
    }

    #[test]
    fn recorded_output() {
        let t = ngspice::table(RECORDED).expect("table");
        let c = curve(&t, &recorded_sweep()).expect("curve");
        assert_eq!(c.v_in.len(), 9);
        assert_eq!(c.chain.len(), 3);
        // mid-swing is the worst point and each device carries the edge it
        // passes well
        let r: Vec<f64> = c.chain[0].iter().map(|g| 1.0 / g).collect();
        let worst = (0..9).max_by(|&i, &j| r[i].total_cmp(&r[j])).unwrap();
        assert_eq!(c.v_in[worst], 0.2);
        assert!(c.nmos[0] > 0.9 * c.chain[0][0]);
        assert!(c.pmos[8] > 0.9 * c.chain[0][8]);
    }

    #[test]
    fn checks_reject_broken_results() {
        let s = recorded_sweep();
        let good = ngspice::table(RECORDED).expect("table");
        let broken = |col: &str, i: usize, v: f64| {
            let mut t = good.clone();
            t.get_mut(col).expect(col)[i] = v;
            curve(&t, &s).expect_err(col)
        };
        assert!(broken("g_t2", 3, -1e-6).contains("t2: G = -0.000001 S"));
        assert!(broken("gb_n", 0, 1.0).contains("n: terminal currents differ"));
        assert!(broken("f_t3p2", 4, 0.9).contains("t3p: internal node 2"));
        let mut short = good.clone();
        short.get_mut("g_p").unwrap().pop();
        assert!(curve(&short, &s).unwrap_err().contains("g_p has 8 points"));
        let mut t = good.clone();
        for col in ["g_n", "gb_n"] {
            t.get_mut(col).unwrap()[5] *= 1.01;
        }
        assert!(curve(&t, &s).unwrap_err().contains("is not NMOS + PMOS"));
    }
}
