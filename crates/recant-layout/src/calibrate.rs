//! Calibration of the extraction coefficients ([`crate::extract`]) to the
//! Calibre xACT PEX of official ASAP7 cells (`asap7sc7p5t_28`, the
//! `pex_<flavor>.sp` files `scripts/spice/setup.sh` fetches; the same
//! files [`recant_spice::pex`] reads).
//!
//! **PEX side.** A cell's devices carry `$X $Y` (the gate's left edge and
//! the active's bottom); each net is a `PM_<cell>%<net>` instance whose
//! nodes are the net's; its capacitors to `vss` are the net's ground
//! capacitance, and the cell's `cc_` capacitors couple two nets.
//! **Layout side.** The KLayout geometry of the same cell, from the ORFS
//! GDS. Nets are matched through devices at the same gate centre
//! ([`crate::geometry::map_nets`]), seeded by the pin names.
//!
//! The SRAM and LVT fits are the same: the official cells of the two
//! flavors differ only by the VT implant, which is no conductor, and their
//! PEX capacitors are identical (checked on DFFHQNx1: every `cc_` and
//! every net-10 capacitor).
//!
//! The fit is one non-negative least-squares problem over every matched
//! net's total capacitance and every matched pair's coupling, each row
//! divided by its target so that small nets weigh as much as large ones.

use std::collections::BTreeMap;

use crate::extract::{self, Model, Parasitics};
use crate::fit;
use crate::geometry::{Geometry, Site, map_nets};

/// The cells of the fit: the two whose PEX the repo already reads
/// (INVx1 in [`recant_spice::asap7`], DFFHQNx1 in [`recant_spice::pex_tg`]).
pub const FIT_CELLS: [&str; 2] = ["INVx1", "DFFHQNx1"];

/// Held-out cells, to measure the fitted model on cells it has not seen
/// (a buffer, a NAND, a latch and a scan flip-flop with T-gates).
pub const CHECK_CELLS: [&str; 4] = ["BUFx2", "NAND2xp5", "DHLx1", "SDFHx1"];

/// One cell's PEX: its devices for net matching, and its capacitances.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pex {
    /// Devices (gate centre x in µm).
    pub sites: Vec<Site>,
    /// Ground capacitance per net, farads.
    pub caps: Parasitics,
}

/// A SPICE value (`f` suffix: femto): farads, or ohms without a suffix.
pub(crate) fn farads(v: &str) -> Option<f64> {
    match v.strip_suffix('f') {
        Some(x) => x.parse::<f64>().ok().map(|x| x * 1e-15),
        None => v.parse().ok(),
    }
}

/// The text of `.subckt NAME ...` through `.ends`, continuation lines
/// joined.
pub(crate) fn subckt(text: &str, name: &str) -> Option<String> {
    let start = text.find(&format!(".subckt {name} "))?;
    let end = start + text[start..].find(".ends")?;
    Some(text[start..end].replace("\n+", " "))
}

/// The net of every node of a cell body (`PM_` instance nodes), and the
/// `(PM subcircuit, net)` pairs.
pub(crate) fn owners(body: &str) -> (BTreeMap<String, String>, Vec<(String, String)>) {
    let mut owner = BTreeMap::new();
    let mut nets = Vec::new();
    for line in body.lines().filter(|l| l.starts_with("x_PM_")) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let sub = w.last().copied().unwrap_or_default();
        let net = sub.rsplit('%').next().unwrap_or_default().to_string();
        for node in &w[2..w.len() - 1] {
            owner.insert(node.to_string(), net.clone());
        }
        nets.push((sub.to_string(), net));
    }
    (owner, nets)
}

/// The ports of the official `cell` in the PEX `text`, in order.
pub fn ports(text: &str, cell: &str) -> Result<Vec<String>, String> {
    let body = subckt(text, cell).ok_or(format!("no {cell} in the PEX netlist"))?;
    let head = body.lines().next().unwrap_or_default();
    Ok(head.split_whitespace().skip(2).map(String::from).collect())
}

/// The LVS reference of the official `cell`: its devices from the PEX
/// device lines (model, `L`, `W`), each terminal on its net, internal nets
/// named `n<net>`.
pub fn reference(text: &str, cell: &str) -> Result<String, String> {
    let body = subckt(text, cell).ok_or(format!("no {cell} in the PEX netlist"))?;
    let (owner, _) = owners(&body);
    let ports = ports(text, cell)?;
    let net = |n: &str| match owner.get(n) {
        Some(x) if ports.contains(x) => x.clone(),
        Some(x) => format!("n{x}"),
        None => n.to_string(),
    };
    let mut out = format!(".subckt {cell} {}\n", ports.join(" "));
    for line in body.lines().filter(|l| l.starts_with('M')) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let keep: Vec<&str> = w[6..]
            .iter()
            .copied()
            .filter(|x| x.starts_with("L=") || x.starts_with("W="))
            .collect();
        out += &format!(
            "{} {} {} {} {} {} {}\n",
            w[0],
            net(w[1]),
            net(w[2]),
            net(w[3]),
            net(w[4]),
            w[5],
            keep.join(" ")
        );
    }
    Ok(out + ".ends\n")
}

/// Parse the PEX of `cell` (full name, e.g. `INVx1_ASAP7_75t_SRAM`).
pub fn pex(text: &str, cell: &str) -> Result<Pex, String> {
    let body = subckt(text, cell).ok_or(format!("no {cell} in the PEX netlist"))?;
    let (owner, nets) = owners(&body);
    let net_of = |n: &str| owner.get(n).cloned().unwrap_or_else(|| n.to_string());
    let mut p = Pex::default();
    for line in body.lines().filter(|l| l.starts_with('M')) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let kv = |k: &str| {
            w.iter()
                .find_map(|x| x.strip_prefix(k))
                .and_then(|v| v.parse::<f64>().ok())
        };
        let (x, l) = (kv("$X=").ok_or("no $X")?, kv("L=").ok_or("no L")?);
        p.sites.push(Site {
            nmos: w[5].starts_with("nmos"),
            x: x + l * 1e6 / 2.0,
            y: 0.0,
            g: net_of(w[2]),
            sd: [net_of(w[1]), net_of(w[3])],
        });
    }
    for (sub, net) in &nets {
        let text = subckt(text, sub).ok_or(format!("no {sub}"))?;
        let c: f64 = text
            .lines()
            .filter(|l| l.starts_with('c'))
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                (w.len() >= 4 && (w[1] == "vss" || w[2] == "vss"))
                    .then(|| farads(w[3]))
                    .flatten()
            })
            .sum();
        p.caps.ground.insert(net.clone(), c);
    }
    for line in body.lines().filter(|l| l.starts_with("cc_")) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let (a, b) = (net_of(w[1]), net_of(w[2]));
        let c = farads(w[3]).ok_or(format!("bad value in {line}"))?;
        if extract::is_rail(&a) || extract::is_rail(&b) {
            let s = if extract::is_rail(&a) { b } else { a };
            *p.caps.ground.entry(s).or_insert(0.0) += c;
        } else if a != b {
            let key = if a < b { (a, b) } else { (b, a) };
            *p.caps.coupling.entry(key).or_insert(0.0) += c;
        }
    }
    Ok(p)
}

/// The layout devices of `g` as mapping sites.
pub fn sites(g: &Geometry) -> Vec<Site> {
    g.devices
        .iter()
        .map(|d| Site {
            nmos: d.nmos(),
            x: d.x,
            y: d.y,
            g: d.g.clone(),
            sd: [d.s.clone(), d.d.clone()],
        })
        .collect()
}

/// A calibration cell: its geometry with nets renamed to the PEX's, and
/// its PEX.
#[derive(Debug, Clone)]
pub struct Case {
    /// Cell name.
    pub name: String,
    /// The geometry, nets named as in the PEX.
    pub geometry: Geometry,
    /// The PEX.
    pub pex: Pex,
}

/// Match the nets of the layout `g` to `pex` and rename them.
pub fn case(name: &str, g: &Geometry, pex: Pex) -> Result<Case, String> {
    let seed: BTreeMap<String, String> = g
        .nets()
        .into_iter()
        .filter(|n| !n.starts_with('$'))
        .map(|n| (n.clone(), n))
        .collect();
    // PEX -> layout, then invert to rename the layout's nets
    // the PEX gives no device y: one row of each type, paired by x
    let map = map_nets(&sites(g), &pex.sites, &seed, (0.002, f64::INFINITY))?;
    let inv: BTreeMap<String, String> = map.into_iter().map(|(p, l)| (l, p)).collect();
    Ok(Case {
        name: name.to_string(),
        geometry: g.renamed(&inv),
        pex,
    })
}

/// The fit's rows: per matched net its total, per matched pair its
/// coupling; features and targets in aF.
fn rows(c: &Case) -> Vec<(Vec<f64>, f64)> {
    let g = &c.geometry;
    let nets = g.nets();
    let mut out = Vec::new();
    for (n, total) in c.pex.caps.total() {
        if !nets.contains(&n) || total <= 0.0 {
            continue;
        }
        let mut f = extract::ground_features(g, &n).to_vec();
        for m in nets.iter().filter(|m| **m != n) {
            for (x, y) in f.iter_mut().zip(extract::pair_features(g, &n, m)) {
                *x += y;
            }
        }
        out.push((f, total * 1e18));
    }
    for ((a, b), c) in &c.pex.caps.coupling {
        if nets.contains(a) && nets.contains(b) && *c > 0.0 {
            out.push((extract::pair_features(g, a, b).to_vec(), c * 1e18));
        }
    }
    out
}

/// Fit the coefficients (aF units) to `cases`.
pub fn fit(cases: &[Case]) -> Vec<f64> {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for c in cases {
        for (f, t) in rows(c) {
            a.push(f.iter().map(|x| x / t).collect());
            b.push(1.0);
        }
    }
    fit::nnls(&a, &b)
}

/// Per matched net of `c`: (net, PEX total, model total), farads, the
/// model run as on a generated cell ([`Model::extract`]).
pub fn errors(c: &Case, model: &Model) -> Vec<(String, f64, f64)> {
    let ext = model.extract(&c.geometry).total();
    c.pex
        .caps
        .total()
        .into_iter()
        .filter(|(n, t)| *t > 0.0 && !extract::is_rail(n))
        .filter_map(|(n, t)| ext.get(&n).map(|m| (n, t, *m)))
        .collect()
}

/// The median and the largest relative error of [`errors`] over `cases`.
pub fn error_stats(cases: &[Case], model: &Model) -> (f64, f64) {
    let mut v: Vec<f64> = cases
        .iter()
        .flat_map(|c| errors(c, model))
        .map(|(_, pex, m)| (m / pex - 1.0).abs())
        .collect();
    v.sort_by(f64::total_cmp);
    (
        v.get(v.len() / 2).copied().unwrap_or(f64::INFINITY),
        v.last().copied().unwrap_or(f64::INFINITY),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEX: &str = ".subckt INVx1_ASAP7_75t_SRAM VSS VDD A Y\n\
M0 N_M0_d N_M0_g VSS VSS nmos_sram L=2e-08 W=8.1e-08 nfin=3 $X=0.071 $Y=0.027\n\
x_PM_INVx1_ASAP7_75t_SRAM%A vss A N_M0_g N_A_3 PM_INVx1_ASAP7_75t_SRAM%A\n\
x_PM_INVx1_ASAP7_75t_SRAM%Y vss Y N_M0_d N_Y_7\n\
+ PM_INVx1_ASAP7_75t_SRAM%Y\n\
cc_3 N_Y_7 N_A_3 0.0621639f $X=0.0935 $Y=0.0675\n\
.ends\n\
.subckt PM_INVx1_ASAP7_75t_SRAM%A vss 1 2 3\nc1 1 vss 0.01f\nr1 1 2 3.0\n.ends\n\
.subckt PM_INVx1_ASAP7_75t_SRAM%Y vss 1 2 3\nc1 1 vss 0.02f\nc2 vss 3 0.005f\n.ends\n";

    #[test]
    fn reference_netlist() {
        let r = reference(PEX, "INVx1_ASAP7_75t_SRAM").expect("reference");
        assert_eq!(
            r,
            ".subckt INVx1_ASAP7_75t_SRAM VSS VDD A Y\n\
             M0 Y A VSS VSS nmos_sram L=2e-08 W=8.1e-08\n.ends\n"
        );
    }

    #[test]
    fn parses_pex() {
        let p = pex(PEX, "INVx1_ASAP7_75t_SRAM").expect("pex");
        assert_eq!(p.sites.len(), 1);
        assert!((p.sites[0].x - 0.081).abs() < 1e-12);
        assert_eq!(
            (p.sites[0].g.as_str(), p.sites[0].sd[0].as_str()),
            ("A", "Y")
        );
        assert!((p.caps.ground["Y"] - 0.025e-15).abs() < 1e-24);
        let cc = p.caps.coupling[&("A".to_string(), "Y".to_string())];
        assert!((cc - 0.0621639e-15).abs() < 1e-24);
        assert!((p.caps.total()["A"] - 0.0721639e-15).abs() < 1e-24);
    }
}
