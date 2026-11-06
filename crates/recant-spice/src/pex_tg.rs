//! The transmission gates of the ASAP7 cells, from the PEX netlists
//! (issue #94): their size and their source/drain contact resistance.
//!
//! A TG is an NMOS and a PMOS whose drain and source are on the same two
//! nets, neither a rail. A net is found from the cell's `PM_<cell>%<net>`
//! subcircuit instances (see [`crate::pex`]): every device node on the net
//! is a port of its instance. In the 7.5-track library (`asap7sc7p5t_28`)
//! the only TGs are in the flip-flops: 1 fin in `DFFHQN`/`DFFLQN` x1–x4 and
//! `SDFH`/`SDFL` x1–x3, 3 fins in `SDFHx4`/`SDFLx4`; there is no 2-fin TG,
//! and the latches and clock gates use clocked inverters instead.
//!
//! **Contacts.** Each terminal's extracted wiring (the `N_src_drn` or
//! `P_src_drn` segments, the `V0LISD` via, the `LISD` and `M1` segments) is
//! the net's resistor network. The NMOS and the PMOS contacts of a net are
//! at the two device rows, joined through that network; the resistance
//! between them, `R_np`, is the effective two-point resistance of the
//! network (capacitors open), and each device is given `R_np / 2` on that
//! net: the TG terminal is taken at the electrical middle of the strap
//! (where the net's other connections attach is cell-specific; the pair of
//! paths always sums to `R_np`, so each device's resistance on a net is
//! within `±R_np / 2` of the value used).
//!
//! **Net capacitance.** The extracted capacitance of each net: its
//! capacitors to ground (`vss`) inside its `PM_` subcircuit plus every
//! coupling capacitor of the cell between one of its nodes and another
//! net or a rail (the other side taken as AC ground). A value without a
//! unit suffix is in farads, with `f` in femtofarads.
//!
//! **Coupling at 1× is a choice, not a bound.** A coupling capacitor's
//! effective value is its value times a Miller factor between 0 (the far
//! net moves with this node) and 2 (it moves opposite: the clock and the
//! T-gate's own gate nets can). Here it counts once. For DFFHQNx1's net 10
//! the coupling is 0.245 of its 0.441 fF, so the LVT TT 1-fin C_load is
//! 0.56–1.05 fF over factors 0–2 and the device stage time 2.97–9.99 ps,
//! around the 4.27–7.67 ps at 1× (#94 review).

use std::collections::BTreeMap;
use std::path::Path;

use crate::asap7::Flavor;
use crate::devices::{Device, Tg};
use crate::pex;

/// The cell whose TG gives each swept size: `(cell base name, fins)`.
pub const REFERENCE_CELLS: [(&str, u32); 2] = [("DFFHQNx1", 1), ("SDFHx4", 3)];

/// One TG of a cell.
#[derive(Debug, Clone, PartialEq)]
pub struct CellTg {
    /// The NMOS and its instance name.
    pub nmos: (String, Device),
    /// The PMOS and its instance name.
    pub pmos: (String, Device),
    /// The two nets.
    pub nets: [String; 2],
    /// The resistance between the NMOS and the PMOS contact on each net,
    /// ohms.
    pub r_np: [f64; 2],
    /// The extracted capacitance of each net, farads.
    pub c_net: [f64; 2],
}

impl CellTg {
    /// The TG for a deck: the cell's devices, each with half of `R_np` on
    /// each net (see the module notes).
    pub fn tg(&self) -> Tg {
        Tg {
            nmos: self.nmos.1.clone(),
            pmos: self.pmos.1.clone(),
            contact: (self.r_np[0] / 2.0, self.r_np[1] / 2.0),
        }
    }
}

/// One subcircuit of a converted extract: its ports, resistors and
/// capacitors.
struct Sub {
    ports: Vec<String>,
    resistors: Vec<(String, String, f64)>,
    caps: Vec<(String, String, f64)>,
}

/// A PEX capacitance value: farads, or femtofarads with an `f` suffix.
fn farads(v: &str) -> Option<f64> {
    match v.strip_suffix(['f', 'F']) {
        Some(x) => x.parse::<f64>().ok().map(|x| x * 1e-15),
        None => v.parse().ok(),
    }
}

fn subckts(extract: &str) -> BTreeMap<String, Sub> {
    let mut out = BTreeMap::new();
    let mut cur: Option<(String, Sub)> = None;
    for line in extract.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.first() {
            Some(&".subckt") if w.len() > 1 => {
                let ports = w[2..].iter().map(|s| s.to_string()).collect();
                let sub = Sub {
                    ports,
                    resistors: Vec::new(),
                    caps: Vec::new(),
                };
                cur = Some((w[1].to_string(), sub));
            }
            Some(&".ends") => {
                if let Some((n, s)) = cur.take() {
                    out.insert(n, s);
                }
            }
            Some(r) if r.starts_with(['r', 'R']) && w.len() >= 4 => {
                if let (Some((_, s)), Ok(v)) = (cur.as_mut(), w[3].parse::<f64>()) {
                    s.resistors.push((w[1].to_string(), w[2].to_string(), v));
                }
            }
            Some(c) if c.starts_with(['c', 'C']) && w.len() >= 4 => {
                if let (Some((_, s)), Some(v)) = (cur.as_mut(), farads(w[3])) {
                    s.caps.push((w[1].to_string(), w[2].to_string(), v));
                }
            }
            _ => {}
        }
    }
    out
}

/// The effective resistance between nodes `a` and `b` of a resistor
/// network (Kirchhoff: ground `b`, inject 1 A at `a`, solve the nodal
/// equations); `None` if a node is missing or the two are not connected.
pub fn resistance(edges: &[(String, String, f64)], a: &str, b: &str) -> Option<f64> {
    let mut idx = BTreeMap::new();
    for (x, y, _) in edges {
        for n in [x, y] {
            let k = idx.len();
            idx.entry(n.as_str()).or_insert(k);
        }
    }
    let (&ia, &ib) = (idx.get(a)?, idx.get(b)?);
    if ia == ib {
        return Some(0.0);
    }
    // nodal matrix without the grounded node b
    let pos = |i: usize| if i > ib { i - 1 } else { i };
    let n = idx.len() - 1;
    let mut m = vec![vec![0.0; n + 1]; n];
    for (x, y, r) in edges {
        let (i, j, g) = (idx[x.as_str()], idx[y.as_str()], 1.0 / r);
        for (p, q) in [(i, j), (j, i)] {
            if p != ib {
                m[pos(p)][pos(p)] += g;
                if q != ib {
                    m[pos(p)][pos(q)] -= g;
                }
            }
        }
    }
    m[pos(ia)][n] = 1.0;
    for c in 0..n {
        let p = (c..n).max_by(|&x, &y| m[x][c].abs().total_cmp(&m[y][c].abs()))?;
        m.swap(c, p);
        if m[c][c].abs() < 1e-12 {
            return None;
        }
        let pivot = m[c].clone();
        for (r, row) in m.iter_mut().enumerate() {
            if r != c && row[c] != 0.0 {
                let f = row[c] / pivot[c];
                for (x, p) in row[c..].iter_mut().zip(&pivot[c..]) {
                    *x -= f * p;
                }
            }
        }
    }
    let v = m[pos(ia)][n] / m[pos(ia)][pos(ia)];
    v.is_finite().then_some(v)
}

/// A device line `N<name> d g s b model L=.. nfin=..` of the cell.
struct Inst {
    name: String,
    d: String,
    s: String,
    dev: Device,
}

fn inst(line: &str) -> Option<Inst> {
    let w: Vec<&str> = line.split_whitespace().collect();
    if !line.starts_with('N') || w.len() < 8 {
        return None;
    }
    let get = |key: &str| {
        w[6..].iter().find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            k.eq_ignore_ascii_case(key).then_some(v)
        })
    };
    Some(Inst {
        name: w[0].to_string(),
        d: w[1].to_string(),
        s: w[3].to_string(),
        dev: Device {
            model: w[5].to_string(),
            l: get("L")?.parse().ok()?,
            nfin: get("nfin")?.parse().ok()?,
        },
    })
}

/// Every TG of the converted extract of `cell` (see [`pex::extract`]).
pub fn find(extract: &str, cell: &str) -> Result<Vec<CellTg>, String> {
    let subs = subckts(extract);
    if !subs.contains_key(cell) {
        return Err(format!("no {cell} in the extract"));
    }
    // device node -> (net, PM subcircuit, formal port)
    let mut nodes: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let prefix = format!("PM_{cell}_");
    let mut devs = Vec::new();
    let mut in_main = false;
    for line in extract.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.first() {
            Some(&".subckt") => in_main = w.get(1) == Some(&cell),
            Some(&".ends") => in_main = false,
            Some(x) if in_main && x.starts_with("x_PM_") => {
                let pm = w[w.len() - 1];
                let net = pm
                    .strip_prefix(&prefix)
                    .ok_or(format!("odd instance {pm}"))?;
                let formal = &subs.get(pm).ok_or(format!("no subcircuit {pm}"))?.ports;
                for (act, f) in w[1..w.len() - 1].iter().zip(formal) {
                    if *act != "vss" {
                        nodes.insert(act.to_string(), (net.into(), pm.into(), f.clone()));
                    }
                }
            }
            Some(_) if in_main => devs.extend(inst(line)),
            _ => {}
        }
    }
    let net = |n: &str| nodes.get(n).map(|x| x.0.clone());
    let c_net = |x: &str| -> f64 {
        let own = subs.get(&format!("{prefix}{x}")).map_or(0.0, |pm| {
            pm.caps
                .iter()
                .filter(|c| c.0 == "vss" || c.1 == "vss")
                .map(|c| c.2)
                .sum()
        });
        let coupling: f64 = subs[cell]
            .caps
            .iter()
            .filter(|c| {
                let (a, b) = (net(&c.0), net(&c.1));
                (a.as_deref() == Some(x)) != (b.as_deref() == Some(x))
            })
            .map(|c| c.2)
            .sum();
        own + coupling
    };
    let pair_nets = |i: &Inst| -> Option<[String; 2]> {
        let mut v = [net(&i.d)?, net(&i.s)?];
        v.sort();
        Some(v)
    };
    let mut out = Vec::new();
    let is = |i: &Inst, p: &str| i.dev.model.starts_with(p);
    for n in devs.iter().filter(|i| is(i, "nmos_")) {
        let Some(nn) = pair_nets(n) else { continue };
        for p in devs.iter().filter(|i| is(i, "pmos_")) {
            if pair_nets(p).as_ref() != Some(&nn) {
                continue;
            }
            let mut r_np = [0.0; 2];
            for (k, x) in nn.iter().enumerate() {
                let node = |i: &Inst| {
                    if net(&i.d).as_ref() == Some(x) {
                        i.d.clone()
                    } else {
                        i.s.clone()
                    }
                };
                let (a, b) = (&nodes[&node(n)], &nodes[&node(p)]);
                r_np[k] = resistance(&subs[&a.1].resistors, &a.2, &b.2)
                    .ok_or(format!("{cell} net {x}: no path between the TG contacts"))?;
            }
            out.push(CellTg {
                nmos: (n.name.clone(), n.dev.clone()),
                pmos: (p.name.clone(), p.dev.clone()),
                c_net: [c_net(&nn[0]), c_net(&nn[1])],
                nets: nn.clone(),
                r_np,
            });
        }
    }
    Ok(out)
}

/// The TG of `nfin` fins of the flavor's reference cell
/// ([`REFERENCE_CELLS`]) in the tools directory `t`: the full cell name
/// and the TG. Fails unless the cell has exactly one TG of that size.
pub fn reference(t: &Path, flavor: Flavor, nfin: u32) -> Result<(String, CellTg), String> {
    let base = REFERENCE_CELLS
        .iter()
        .find(|c| c.1 == nfin)
        .ok_or(format!("no reference cell for a {nfin}-fin TG"))?
        .0;
    let cell = format!("{base}_ASAP7_75t_{}", flavor.suffix());
    let path = t.join(format!("asap7-lib/pex_{}.sp", flavor.suffix()));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let extract = pex::extract(&text, &cell).ok_or(format!("no {cell} in the PEX netlist"))?;
    let mut tgs: Vec<CellTg> = find(&extract, &cell)?
        .into_iter()
        .filter(|g| g.nmos.1.nfin == nfin && g.pmos.1.nfin == nfin)
        .collect();
    match tgs.len() {
        1 => Ok((cell, tgs.remove(0))),
        k => Err(format!("{cell} has {k} TGs of {nfin} fins, expected 1")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(x: &str, y: &str, r: f64) -> (String, String, f64) {
        (x.into(), y.into(), r)
    }

    #[test]
    fn effective_resistance() {
        // series 1 + 2, then parallel with 3: 3 ∥ 3 = 1.5
        let net = [e("a", "m", 1.0), e("m", "b", 2.0), e("a", "b", 3.0)];
        assert!((resistance(&net, "a", "b").unwrap() - 1.5).abs() < 1e-12);
        assert!((resistance(&net, "m", "a").unwrap() - 1.0 * 5.0 / 6.0).abs() < 1e-12);
        // a Wheatstone bridge of equal resistors: 1 Ω between the corners
        let bridge = [
            e("a", "c", 1.0),
            e("a", "d", 1.0),
            e("c", "b", 1.0),
            e("d", "b", 1.0),
            e("c", "d", 7.0),
        ];
        assert!((resistance(&bridge, "a", "b").unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(resistance(&net, "a", "a"), Some(0.0));
        assert_eq!(resistance(&net, "a", "z"), None);
        let apart = [e("a", "b", 1.0), e("c", "d", 1.0)];
        assert_eq!(resistance(&apart, "a", "c"), None);
    }

    /// A converted cell with one TG (N1/N2 between nets x and y), a
    /// series pair that shares only one net (N3/N4), and a rail device.
    const CELL: &str = ".subckt PM_C_x vss 1 2 3\nr1 1 9 10\nr2 9 2 30\nr3 9 3 5\nc1 9 vss 1f\nc2 1 vss 2e-16\nc3 1 9 5f\n.ends\n\
.subckt PM_C_y vss 1 2\nr1 1 2 8\n.ends\n\
.subckt PM_C_z vss 1 2\nr1 1 2 4\n.ends\n\
.subckt C VSS VDD A\n\
N1 N_M1_d N_M1_g N_M1_s VSS nmos_lvt L=2e-08 nfin=1\n\
N2 N_M2_d N_M2_g N_M2_s VDD pmos_lvt L=2e-08 nfin=1\n\
N3 N_M3_d N_M3_g VSS VSS nmos_lvt L=2e-08 nfin=2\n\
N4 N_M4_d N_M4_g N_M4_s VDD pmos_lvt L=2e-08 nfin=2\n\
x_PM_C_x vss N_M1_d N_M2_s N_M3_d PM_C_x\n\
x_PM_C_y vss N_M1_s N_M2_d PM_C_y\n\
x_PM_C_z vss N_M4_d N_M4_s PM_C_z\n\
cc_1 N_M1_d N_M4_d 0.5f\ncc_2 N_M1_s VDD 0.25f\ncc_3 N_M1_d N_M3_d 9f\n.ends\n";

    #[test]
    fn finds_the_tg_and_its_contacts() {
        let tgs = find(CELL, "C").expect("find");
        assert_eq!(tgs.len(), 1, "{tgs:?}");
        let g = &tgs[0];
        assert_eq!((g.nmos.0.as_str(), g.pmos.0.as_str()), ("N1", "N2"));
        assert_eq!(g.nets, ["x".to_string(), "y".to_string()]);
        // net x: N1 at port 1, N2 at port 2: 10 + 30 Ω; net y: 8 Ω
        assert_eq!(g.r_np, [40.0, 8.0]);
        // net x: 1 fF + 0.2 fF to ground (not the 5 fF inside the net),
        // 0.5 fF coupling to net z (not the 9 fF between two x nodes);
        // net y: 0.25 fF to VDD
        let fx = |c: f64| (c * 1e15 * 1e9).round() / 1e9;
        assert_eq!(g.c_net.map(fx), [1.7, 0.25]);
        let tg = g.tg();
        assert_eq!(tg.contact, (20.0, 4.0));
        assert_eq!(tg.nmos.nfin, 1);
        assert!(find(CELL, "D").is_err());
    }
}
