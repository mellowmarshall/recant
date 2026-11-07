//! Resistance: each net's wire resistance from its KLayout geometry
//! ([`crate::geometry`]) and the rule file's per-layer values (fitted to
//! the official cells' PEX, `rules/asap7.rules`), the Elmore delay it gives
//! with the extracted capacitance, the Elmore delay of the PEX's own RC
//! networks to check it against, and the R+C netlist for the benches.
//!
//! **Model.** A net's resistance `R` is, over its wire layers (gate, LIG,
//! M1–M3), R/l × length (length = area / the layer's minimum width), plus,
//! over its vias, R × count (count = area / via area). LISD adds none, a
//! CHOICE: a generated cell's LISD is a contact on its active, and the PEX
//! gives such a contact no wire resistor (INVx1 has none; its R is in the
//! V0LISD via). The PEX does give LISD used as a wire one (DFFHQNx1 has 21,
//! median 506.5 Ω/µm; `rules/asap7_r.rules` records them). The net is
//! taken as a star of `m` equal branches, one per terminal (device
//! terminals, and its pin): the Elmore delay from one terminal to another
//! is then `τ = R·C/m` (`R·C/2` for a line), with `C` the net's extracted
//! total. The star was chosen after comparing `R·C/2` (2–4× too high) and
//! `R·C/m` with the PEX on all six calibration cells, the held-out ones
//! included.
//!
//! **PEX.** A net's network is its `PM_<cell>%<net>` subcircuit (its `r`
//! and `c` elements) with the cell's coupling capacitors to ground at
//! their nodes. Its Elmore delay is the largest first moment from its
//! first node (the pin, or a device terminal) to any other terminal:
//! `τ_i = Σ_k R_ik C_k`, `R = G⁻¹` with the first node grounded.
//!
//! **Netlist.** Each device terminal on a signal net joins the net's node
//! through `R/m` (so a terminal's delay is the model's `R·C/m`); the
//! capacitors and the pin stay on the net's node. Reading the delay back
//! from the netlist ([`netlist_elmore`]) checks the writer, not R.

use std::collections::BTreeMap;

use crate::calibrate::{farads, owners, subckt};
use crate::extract::{self, Parasitics};
use crate::geometry::Geometry;
use crate::rules::Rules;

/// The resistance of each conducting layer of the geometry dump: wires as
/// (layer, ohm per nm, minimum width nm), vias as (layer, ohm, via area
/// nm²).
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// Wire layers.
    pub wires: Vec<(&'static str, f64, f64)>,
    /// Via layers.
    pub vias: Vec<(&'static str, f64, f64)>,
}

impl Sheet {
    /// The rule file's values.
    pub fn new(r: &Rules) -> Sheet {
        let nm = |v: i64| r.dbu.nm(v);
        let w = |name, per_um: f64, width: i64| (name, per_um / 1000.0, nm(width));
        let v = |name, ohm: f64, width: i64| (name, ohm, nm(width) * nm(width));
        Sheet {
            wires: vec![
                w("poly", r.r_gate_per_um, r.gate_w),
                w("lig", r.r_lig_per_um, r.lig_w),
                w("m1", r.r_m1_per_um, r.m1_w),
                w("m2", r.r_m2_per_um, r.m2_w),
                w("m3", r.r_m3_per_um, r.m3_w),
            ],
            vias: vec![
                v("v0", r.r_v0, r.v0_w),
                v("v1", r.r_v1, r.v1_w),
                v("v2", r.r_v2, r.v2_w),
            ],
        }
    }

    /// The wire resistance of `net` in `g`, ohms.
    pub fn net_r(&self, g: &Geometry, net: &str) -> f64 {
        let area = |l: &str| {
            g.shapes
                .get(&(l.to_string(), net.to_string()))
                .map_or(0.0, |(a, _)| *a)
        };
        let wires: f64 = self.wires.iter().map(|(l, r, w)| r * area(l) / w).sum();
        let vias: f64 = self.vias.iter().map(|(l, r, a)| r * area(l) / a).sum();
        wires + vias
    }

    /// The terminals of `net` in `g`: its device terminals, and its pin
    /// when `is_port` (at least 2).
    pub fn terminals(g: &Geometry, net: &str, is_port: bool) -> usize {
        let devs: usize = g
            .devices
            .iter()
            .map(|d| [&d.d, &d.g, &d.s].iter().filter(|n| **n == net).count())
            .sum();
        (devs + usize::from(is_port)).max(2)
    }

    /// Each signal net's branch resistance `R/m` and Elmore delay `R·C/m`
    /// (ohms, seconds), with `p`'s totals; `is_port` names the pins.
    pub fn elmore(
        &self,
        g: &Geometry,
        p: &Parasitics,
        is_port: &dyn Fn(&str) -> bool,
    ) -> BTreeMap<String, (f64, f64)> {
        p.total()
            .into_iter()
            .map(|(n, c)| {
                let r = self.net_r(g, &n);
                let m = Sheet::terminals(g, &n, is_port(&n)) as f64;
                (n, (r / m, r * c / m))
            })
            .collect()
    }
}

/// The Elmore delay of each net of the official `cell` in the PEX `text`,
/// seconds (module notes).
pub fn pex_elmore(text: &str, cell: &str) -> Result<BTreeMap<String, f64>, String> {
    let body = subckt(text, cell).ok_or(format!("no {cell} in the PEX netlist"))?;
    let (_, nets) = owners(&body);
    // each top-level node: (net subcircuit, its port index there)
    let mut port: BTreeMap<String, (String, usize)> = BTreeMap::new();
    for line in body.lines().filter(|l| l.starts_with("x_PM_")) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let sub = w[w.len() - 1].to_string();
        for (k, node) in w[2..w.len() - 1].iter().enumerate() {
            port.insert(node.to_string(), (sub.clone(), k));
        }
    }
    let mut extra: BTreeMap<(String, usize), f64> = BTreeMap::new();
    for line in body.lines().filter(|l| l.starts_with("cc_")) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let c = farads(w[3]).ok_or(format!("bad value in {line}"))?;
        for n in &w[1..3] {
            if let Some(p) = port.get(*n) {
                *extra.entry(p.clone()).or_insert(0.0) += c;
            }
        }
    }
    let mut out = BTreeMap::new();
    for (sub, net) in &nets {
        if extract::is_rail(net) {
            continue;
        }
        let text = subckt(text, sub).ok_or(format!("no {sub}"))?;
        let mut lines = text.lines();
        let ports: Vec<String> = lines
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .skip(3)
            .map(String::from)
            .collect();
        let mut rs = Vec::new();
        let mut cs: BTreeMap<String, f64> = BTreeMap::new();
        for l in lines {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.len() < 4 {
                continue;
            }
            let v = farads(w[3]).ok_or(format!("bad value in {l}"))?;
            if l.starts_with('r') {
                rs.push((w[1].to_string(), w[2].to_string(), v));
            } else if l.starts_with('c') {
                let n = if w[1] == "vss" { w[2] } else { w[1] };
                *cs.entry(n.to_string()).or_insert(0.0) += v;
            }
        }
        for ((s, k), c) in &extra {
            if s == sub {
                *cs.entry(ports[*k].clone()).or_insert(0.0) += c;
            }
        }
        out.insert(net.clone(), first_moment(&ports, &rs, &cs)?);
    }
    Ok(out)
}

/// The largest first moment from `ports[0]` to the other ports of the RC
/// network `rs` (resistors), `cs` (node capacitances to ground).
pub fn first_moment(
    ports: &[String],
    rs: &[(String, String, f64)],
    cs: &BTreeMap<String, f64>,
) -> Result<f64, String> {
    let root = ports.first().ok_or("a network without ports")?;
    let mut idx: BTreeMap<&str, usize> = BTreeMap::new();
    for n in rs.iter().flat_map(|(a, b, _)| [a, b]).chain(cs.keys()) {
        if n != root {
            let k = idx.len();
            idx.entry(n.as_str()).or_insert(k);
        }
    }
    let n = idx.len();
    let mut g = vec![vec![0.0; n + 1]; n];
    for (a, b, r) in rs {
        let y = 1.0 / r.max(1e-6);
        let (ia, ib) = (idx.get(a.as_str()), idx.get(b.as_str()));
        if let Some(&i) = ia {
            g[i][i] += y;
        }
        if let Some(&j) = ib {
            g[j][j] += y;
        }
        if let (Some(&i), Some(&j)) = (ia, ib) {
            g[i][j] -= y;
            g[j][i] -= y;
        }
    }
    for (node, c) in cs {
        if let Some(&i) = idx.get(node.as_str()) {
            g[i][n] += c;
        }
    }
    // Gaussian elimination with partial pivoting on [G | c]
    for col in 0..n {
        let piv = (col..n)
            .max_by(|&a, &b| g[a][col].abs().total_cmp(&g[b][col].abs()))
            .unwrap_or(col);
        if g[piv][col].abs() < 1e-12 {
            return Err(format!("node not joined to {root} by resistors"));
        }
        g.swap(col, piv);
        let (top, rest) = g.split_at_mut(col + 1);
        let pivot = &top[col];
        for r in rest {
            let f = r[col] / pivot[col];
            if f != 0.0 {
                for (x, p) in r[col..].iter_mut().zip(&pivot[col..]) {
                    *x -= f * p;
                }
            }
        }
    }
    let mut v = vec![0.0; n];
    for row in (0..n).rev() {
        let s: f64 = (row + 1..n).map(|k| g[row][k] * v[k]).sum();
        v[row] = (g[row][n] - s) / g[row][row];
    }
    Ok(ports[1..]
        .iter()
        .filter_map(|p| idx.get(p.as_str()).map(|&i| v[i]))
        .fold(0.0, f64::max))
}

/// The R+C netlist for the benches (module notes): the devices as
/// [`extract::netlist`] writes them, each terminal on a signal net through
/// its net's branch resistance `branch` (ohms: `R/m`), then the
/// capacitors.
pub fn netlist(
    g: &Geometry,
    p: &Parasitics,
    branch: &BTreeMap<String, f64>,
    fin_w_um: f64,
) -> String {
    let mut s = String::new();
    let mut res = String::new();
    for (k, d) in g.devices.iter().enumerate() {
        let nfin = (d.w / fin_w_um).round() as u32;
        let mut pin = |t: &str, net: &str| -> String {
            match branch
                .get(net)
                .filter(|x| **x > 0.0 && !extract::is_rail(net))
            {
                Some(x) => {
                    let inner = format!("{}_n{k}{t}", extract::node(net));
                    res += &format!("R{k}{t} {inner} {} {x:e}\n", extract::node(net));
                    inner
                }
                None => extract::node(net),
            }
        };
        let (dn, gn, sn) = (pin("d", &d.d), pin("g", &d.g), pin("s", &d.s));
        s += &format!(
            "N{k} {dn} {gn} {sn} {} {} L={:e} nfin={nfin}\n",
            extract::node(&d.b),
            d.class.to_ascii_lowercase(),
            d.l * 1e-6
        );
    }
    s + &res + &extract::capacitors(p)
}

/// Each net's Elmore delay read back from an R+C netlist `text` (the
/// largest terminal resistor on the net's node times the node's
/// capacitance, ground and coupling): what the benches simulate.
pub fn netlist_elmore(text: &str) -> BTreeMap<String, f64> {
    let (mut r, mut c): (BTreeMap<String, f64>, BTreeMap<String, f64>) = Default::default();
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        let Some(v) = w.get(3).and_then(|v| v.parse::<f64>().ok()) else {
            continue;
        };
        if l.starts_with('R') {
            let e = r.entry(w[2].to_string()).or_insert(0.0);
            *e = e.max(v);
        } else if l.starts_with('C') {
            for n in &w[1..3] {
                *c.entry(n.to_string()).or_insert(0.0) += v;
            }
        }
    }
    r.into_iter()
        .map(|(n, x)| (n.clone(), x * c.get(&n).copied().unwrap_or(0.0)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::parse;

    /// A chain root–a–b, 10 Ω each, 1 fF at a and 2 fF at b: the delay
    /// to b is 10 Ω·3 fF + 10 Ω·2 fF = 50 fs, to a 30 fs.
    #[test]
    fn first_moment_of_a_chain() {
        let s = |x: &str| x.to_string();
        let rs = [(s("r"), s("a"), 10.0), (s("a"), s("b"), 10.0)];
        let cs = [(s("a"), 1e-15), (s("b"), 2e-15)].into();
        let t = first_moment(&[s("r"), s("b")], &rs, &cs).expect("moment");
        assert!((t - 5e-14).abs() < 1e-20, "{t}");
        let t = first_moment(&[s("r"), s("a")], &rs, &cs).expect("moment");
        assert!((t - 3e-14).abs() < 1e-20, "{t}");
        assert!(first_moment(&[s("r"), s("z")], &[], &[(s("z"), 1e-15)].into()).is_err());
    }

    /// The model's R from areas: 360 nm of M1 (18 nm wide) and one V1; an
    /// LISD adds none. One device gate on the net and its pin: 2 terminals.
    #[test]
    fn net_r_and_netlist() {
        let r = Rules::asap7();
        let g = parse(
            "SHAPE\tm1\ta\t6480\t756\nSHAPE\tv1\ta\t324\t72\nSHAPE\tlisd\ta\t900\t100\n\
             DEV\tNMOS_SRAM\t0.081\t0.0675\tvss\ta\tq\tvss\t0.027\t0.02\n",
        )
        .expect("geometry");
        let sheet = Sheet::new(&r);
        let want = 0.36 * r.r_m1_per_um + r.r_v1;
        assert!((sheet.net_r(&g, "a") - want).abs() < 1e-9);
        assert_eq!(Sheet::terminals(&g, "a", true), 2);
        let p = Parasitics {
            ground: [("a".to_string(), 1e-15)].into(),
            coupling: BTreeMap::new(),
        };
        let tau = sheet.elmore(&g, &p, &|n| n == "a");
        assert!((tau["a"].1 - want * 1e-15 / 2.0).abs() < 1e-24, "{tau:?}");
        let branch: BTreeMap<String, f64> = [("a".to_string(), tau["a"].0)].into();
        assert!((tau["a"].0 - want / 2.0).abs() < 1e-9);
        let text = netlist(&g, &p, &branch, 0.027);
        assert!(text.contains("N0 q a_n0g 0 0 nmos_sram"), "{text}");
        let back = netlist_elmore(&text);
        assert!((back["a"] - tau["a"].1).abs() < 1e-24, "{back:?}");
        // R dropped: nothing to read back
        let bare = extract::netlist(&g, &p, 0.027);
        assert!(netlist_elmore(&bare).is_empty());
    }
}
