//! The grid's RC (issues #1003, #1009): each grid net of [`crate::grid`]
//! as a distributed π-ladder tree from its spine port (where the ideal
//! φ/č source sits) to its taps in every bit row, from the drawn lengths
//! and the rule file's M4/M5 and V3/V4 values (ORFS `setRC.tcl`,
//! `rules/asap7.rules`).
//!
//! **Tree.** The port ([`port`]) is the M5 spine's top end, behind the
//! net's one meter from its ideal source. The spine runs down past the V4
//! on the net's track in each bit row, top row first, one π section
//! (`R_m5·Δy`, its C half at each end) per gap; the spine below the
//! lowest track hangs on that row's V4 node. At each V4 node a branch:
//! the V4 joins the row's track, and the track runs from the spine past
//! every tap in order of distance, one π section (`R_m4·Δx`, `C_m4·Δx`
//! halved at its ends) per gap; the track beyond the last tap hangs on
//! it. Each tap is a V3 to the cell's drop (the drop's M3 is part of the
//! cell net the LVS geometry extracts). One row is slice 1's ladder.
//!
//! **Elmore.** `τ` at a tap is `Σ R_e·C_e` over the resistors `e` from the
//! port, `C_e` the capacitance beyond `e`. [`Ladder::check`] reads the
//! ladder back from its netlist and must find the same `τ` at every tap:
//! a netlist that lost the grid's resistance fails it.

use crate::grid::{Grid, PLAN, Spine};
use crate::rules::Rules;

/// A grid net's RC tree (node 0: the port).
#[derive(Debug, Clone, PartialEq)]
pub struct Ladder {
    /// The net.
    pub net: String,
    /// Node names.
    pub nodes: Vec<String>,
    /// Each node's parent and the resistance to it, ohms (node 0: none).
    pub parent: Vec<Option<(usize, f64)>>,
    /// Each node's capacitance to ground, farads.
    pub cap: Vec<f64>,
    /// The taps: (cell, node).
    pub taps: Vec<(usize, usize)>,
}

/// The spine port of `net`: the ladder's root, behind its meter.
pub fn port(net: &str) -> String {
    format!("{net}_p")
}

/// The node of `net`'s tap in cell `cell`.
pub fn tap_node(net: &str, cell: usize) -> String {
    format!("{net}_t{cell}")
}

impl Ladder {
    fn root(net: &str, c: f64) -> Ladder {
        Ladder {
            net: net.to_string(),
            nodes: vec![port(net)],
            parent: vec![None],
            cap: vec![c],
            taps: Vec::new(),
        }
    }

    fn add(&mut self, name: String, parent: usize, r: f64, c: f64) -> usize {
        self.nodes.push(name);
        self.parent.push(Some((parent, r)));
        self.cap.push(c);
        self.nodes.len() - 1
    }

    /// The total capacitance, farads.
    pub fn c_total(&self) -> f64 {
        self.cap.iter().sum()
    }

    /// The capacitance at and beyond each node.
    fn beyond(&self) -> Vec<f64> {
        let mut c = self.cap.clone();
        for k in (1..c.len()).rev() {
            if let Some((p, _)) = self.parent[k] {
                c[p] += c[k];
            }
        }
        c
    }

    /// The resistance from the port to each node, and its Elmore delay.
    fn paths(&self) -> Vec<(f64, f64)> {
        let c = self.beyond();
        let mut out = vec![(0.0, 0.0); self.nodes.len()];
        for k in 1..out.len() {
            if let Some((p, r)) = self.parent[k] {
                out[k] = (out[p].0 + r, out[p].1 + r * c[k]);
            }
        }
        out
    }

    /// The Elmore delay at each tap, seconds.
    pub fn elmore(&self) -> Vec<f64> {
        let p = self.paths();
        self.taps.iter().map(|(_, n)| p[*n].1).collect()
    }

    /// The largest Elmore delay of a tap, seconds.
    pub fn tau(&self) -> f64 {
        self.elmore().into_iter().fold(0.0, f64::max)
    }

    /// The resistance from the port to the farthest tap, ohms.
    pub fn r_far(&self) -> f64 {
        let p = self.paths();
        self.taps.iter().map(|(_, n)| p[*n].0).fold(0.0, f64::max)
    }

    /// The same ladder with `c` more at each tap (its cells' load).
    pub fn loaded(&self, c: f64) -> Ladder {
        let mut l = self.clone();
        for (_, n) in &self.taps {
            l.cap[*n] += c;
        }
        l
    }

    /// The `I²R` loss of one linear ramp of `v` volts over `ramp` seconds,
    /// joules: each resistor carries the charge beyond it at a constant
    /// current (the ladder's τ far below the ramp).
    pub fn ramp_loss(&self, v: f64, ramp: f64) -> f64 {
        let c = self.beyond();
        (1..self.nodes.len())
            .filter_map(|k| self.parent[k].map(|(_, r)| r * (c[k] * v).powi(2) / ramp))
            .sum()
    }

    /// The ladder as SPICE resistors and capacitors.
    pub fn netlist(&self) -> String {
        let mut s = String::new();
        for (k, n) in self.nodes.iter().enumerate() {
            if let Some((p, r)) = self.parent[k] {
                s += &format!("Rgrid_{}_{k} {} {n} {r:e}\n", self.net, self.nodes[p]);
            }
            if self.cap[k] > 0.0 {
                s += &format!("Cgrid_{}_{k} {n} 0 {:e}\n", self.net, self.cap[k]);
            }
        }
        s
    }

    /// Read this net's ladder back from the netlist `text` and check its
    /// Elmore delay at every tap against the model's: `Ok` with the
    /// largest, or the first tap that differs (or a delay that is not
    /// positive).
    pub fn check(&self, text: &str) -> Result<f64, String> {
        let back = read(text, &self.net);
        let want = self.elmore();
        for ((cell, n), tau) in self.taps.iter().zip(&want) {
            let got = back.tau_at(&self.nodes[*n]);
            if *tau <= 0.0 || got.is_none_or(|g| (g / tau - 1.0).abs() > 1e-9) {
                return Err(format!(
                    "{} tap of cell {cell}: netlist Elmore {got:?} s, model {tau:e} s",
                    self.net
                ));
            }
        }
        Ok(self.tau())
    }
}

/// The ladder of `net` read from the netlist `text`: its tree from the
/// port by the `Rgrid_<net>_*` and `Cgrid_<net>_*` elements.
pub fn read(text: &str, net: &str) -> Ladder {
    let (rp, cp) = (format!("Rgrid_{net}_"), format!("Cgrid_{net}_"));
    let mut edges = Vec::new();
    let mut caps: Vec<(String, f64)> = Vec::new();
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        let Some(v) = w.get(3).and_then(|v| v.parse::<f64>().ok()) else {
            continue;
        };
        if l.starts_with(&rp) {
            edges.push((w[1].to_string(), w[2].to_string(), v));
        } else if l.starts_with(&cp) {
            caps.push((w[1].to_string(), v));
        }
    }
    let mut lad = Ladder::root(net, 0.0);
    let mut k = 0;
    while k < lad.nodes.len() {
        let here = lad.nodes[k].clone();
        for (a, b, r) in &edges {
            let other = if *a == here {
                b
            } else if *b == here {
                a
            } else {
                continue;
            };
            if !lad.nodes.contains(other) {
                lad.add(other.clone(), k, *r, 0.0);
            }
        }
        k += 1;
    }
    for (n, c) in caps {
        if let Some(i) = lad.nodes.iter().position(|x| *x == n) {
            lad.cap[i] += c;
        }
    }
    lad
}

impl Ladder {
    /// The Elmore delay at the node named `n`, if it is on the tree.
    pub fn tau_at(&self, n: &str) -> Option<f64> {
        let i = self.nodes.iter().position(|x| x == n)?;
        Some(self.paths()[i].1)
    }
}

/// The ladder tree of the grid net `net` of `g` (module notes).
pub fn ladder(r: &Rules, g: &Grid, net: &str) -> Result<Ladder, String> {
    let mut lanes = g.lanes_of(net);
    let j0 = *lanes.first().ok_or(format!("{net}: on no M4 lane"))?;
    let (Some(side), Some(s)) = (g.lanes[j0].spine, g.spine_x(r, j0)) else {
        return Err(format!("{net}: not a grid net"));
    };
    let um = |v: i64| r.dbu.nm(v) * 1e-3;
    let c5 = r.m5_c_per_um_af * 1e-18;
    lanes.sort_by_key(|j| std::cmp::Reverse(g.track(r, *j)));
    let mut lad = Ladder::root(net, 0.0);
    let (mut at, mut y) = (0, g.height);
    for j in &lanes {
        let yt = g.track(r, *j);
        let dy = um(y - yt);
        lad.cap[at] += c5 * dy / 2.0;
        let name = format!("{net}_v4_{}", j / PLAN.len());
        at = lad.add(name, at, r.r_m5_per_um * dy, c5 * dy / 2.0);
        branch(r, g, &mut lad, (*j, at), (side, s))?;
        y = yt;
    }
    lad.cap[at] += c5 * um(y);
    Ok(lad)
}

/// The branch of `lad` at its V4 node `v4` onto lane `j`'s track, from
/// the spine at `s` on `side` (module notes).
fn branch(
    r: &Rules,
    g: &Grid,
    lad: &mut Ladder,
    (j, v4): (usize, usize),
    (side, s): (Spine, i64),
) -> Result<(), String> {
    let net = lad.net.clone();
    let (x0, x1) = g.extent(r, j, &net).ok_or(format!("{net}: no track"))?;
    let um = |v: i64| r.dbu.nm(v) * 1e-3;
    let c4 = r.m4_c_per_um_af * 1e-18;
    let outer = if side == Spine::Left { s - x0 } else { x1 - s };
    let mut at = lad.add(format!("{net}_s{j}"), v4, r.r_v4, c4 * um(outer));
    let mut drops: Vec<_> = (g.drops.iter())
        .filter(|d| d.lane == j && d.net == net)
        .collect();
    drops.sort_by_key(|d| (d.x - s).abs());
    let mut x = s;
    for d in &drops {
        let dl = um((d.x - x).abs());
        lad.cap[at] += c4 * dl / 2.0;
        at = lad.add(
            format!("{net}_x{}", d.cell),
            at,
            r.r_m4_per_um * dl,
            c4 * dl / 2.0,
        );
        let t = lad.add(tap_node(&net, d.cell), at, r.r_v3, 0.0);
        lad.taps.push((d.cell, t));
        x = d.x;
    }
    let far = if side == Spine::Left { x1 - x } else { x - x0 };
    lad.cap[at] += c4 * um(far);
    Ok(())
}

/// The resistance and capacitance of the stage wire `net`: its M4 in each
/// bit row it is in (its span and its V3s) and its M5 channel's trunk and
/// V4s ([`crate::m5_channel`]), ohms and farads.
pub fn wire_rc(r: &Rules, g: &Grid, net: &str) -> Result<(f64, f64), String> {
    let um = |x: i64| r.dbu.nm(x) * 1e-3;
    let lanes = g.lanes_of(net);
    if lanes.is_empty() {
        return Err(format!("{net}: on no M4 lane"));
    }
    let mut m4 = 0.0;
    for j in &lanes {
        let (x0, x1) = g.extent(r, *j, net).ok_or(format!("{net}: no M4"))?;
        m4 += um(x1 - x0);
    }
    let vias = g.drops.iter().filter(|d| d.net == net).count() as f64;
    let (m5, v4) =
        (g.trunk_y(r, net)).map_or((0.0, 0.0), |(y0, y1)| (um(y1 - y0), lanes.len() as f64));
    Ok((
        r.r_m4_per_um * m4 + r.r_v3 * vias + r.r_m5_per_um * m5 + r.r_v4 * v4,
        r.m4_c_per_um_af * 1e-18 * m4 + r.m5_c_per_um_af * 1e-18 * m5,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A uniform line of 3 π sections, 10 Ω and 1 fF each, tapped at each
    /// joint: the Elmore delays by hand, the netlist reads back the same
    /// delays, and the ramp loss is `Σ R·C_e²·V²/T`.
    #[test]
    fn pi_ladder_elmore_and_read_back() {
        let mut l = Ladder::root("ph1", 0.5e-15);
        let mut at = 0;
        for k in 0..3 {
            let c = if k == 2 { 0.5e-15 } else { 1e-15 };
            at = l.add(format!("n{k}"), at, 10.0, c);
            l.taps.push((k, at));
        }
        // caps: root 0.5, n0 1, n1 1, n2 0.5 (fF); beyond n0: 2.5, n1: 1.5
        let tau = l.elmore();
        let f = 1e-15 * 10.0;
        assert!((tau[0] - 2.5 * f).abs() < 1e-24);
        assert!((tau[1] - 4.0 * f).abs() < 1e-24);
        assert!((tau[2] - 4.5 * f).abs() < 1e-24);
        assert_eq!(l.r_far(), 30.0);
        assert!((l.c_total() - 3.0e-15).abs() < 1e-27);
        let text = l.netlist();
        assert!(text.contains("Rgrid_ph1_1 ph1_p n0 1e1\n"), "{text}");
        assert_eq!(l.check(&text), Ok(4.5 * f));
        let loss = l.ramp_loss(1.0, 1e-9);
        assert!(
            (loss - 10.0 * (2.5f64.powi(2) + 1.5f64.powi(2) + 0.5f64.powi(2)) * 1e-30 / 1e-9).abs()
                < 1e-30
        );
        // a load at each tap lengthens every delay
        assert!(l.loaded(1e-15).tau() > l.tau());
    }

    /// The mutant: the same netlist with the grid's resistance dropped
    /// (every `Rgrid` 0 Ω) reads back no delay and fails the check, as
    /// does one resistor halved.
    #[test]
    fn dropping_grid_r_fails_the_elmore_check() {
        let mut l = Ladder::root("cl2", 0.0);
        let a = l.add("a".into(), 0, 25.0, 2e-15);
        l.taps.push((0, a));
        let b = l.add("b".into(), a, 25.0, 2e-15);
        l.taps.push((1, b));
        let text = l.netlist();
        assert!(l.check(&text).is_ok());
        let zero: String = text
            .lines()
            .map(|x| match x.strip_prefix("Rgrid_") {
                Some(_) => {
                    let w: Vec<&str> = x.split(' ').collect();
                    format!("{} {} {} 0\n", w[0], w[1], w[2])
                }
                None => format!("{x}\n"),
            })
            .collect();
        let e = l.check(&zero).unwrap_err();
        assert!(e.contains("cl2 tap of cell 0"), "{e}");
        let half = text.replace("Rgrid_cl2_2 a b 2.5e1", "Rgrid_cl2_2 a b 1.25e1");
        assert!(l.check(&half).is_err());
    }
}
