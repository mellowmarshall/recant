//! Completeness and connectivity of a routing. Each net the schematic
//! gives sites ([`crate::route::sites`]) has exactly one access per site,
//! and no other net is routed. Its shapes join where they touch on one
//! layer, or where a via overlaps a layer it joins (LIG–V0–M1–V1–M2–V2–M3,
//! with the rails and their tie V0s): each routed net must be one piece,
//! and no piece may hold two nets (a union-find over the shapes).

use std::collections::{BTreeMap, BTreeSet};

use crate::place::Row;
use crate::route::{Routing, Sites};
use crate::schematic::{VDD, VSS};
use crate::shapes::Rect;
use crate::template::{Site, Template};

/// The routed layers, bottom up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Lig,
    V0,
    M1,
    V1,
    M2,
    V2,
    M3,
}

/// Whether shapes on `a` and `b` join: one layer touching, or a via
/// overlapping a layer next to it. Shapes on one layer that meet only at
/// a corner count as joined (a CHOICE): it reports a corner touch between
/// two nets as a short, and could hide an open joined only at a corner,
/// which the router never draws (an access's shapes overlap each other).
fn joined(a: (Layer, Rect), b: (Layer, Rect)) -> bool {
    use Layer::*;
    let ((la, ra), (lb, rb)) = (a, b);
    if la == lb {
        return ra.touches(&rb);
    }
    let next = matches!(
        (la.min(lb), la.max(lb)),
        (Lig, V0) | (V0, M1) | (M1, V1) | (V1, M2) | (M2, V2) | (V2, M3)
    );
    next && ra.x0 < rb.x1 && rb.x0 < ra.x1 && ra.y0 < rb.y1 && rb.y0 < ra.y1
}

/// Each net of `want` has one access per site, no other net has one, and
/// the rail ties are the schematic's.
fn complete(routing: &Routing, want: &(Sites, Vec<(Row, usize)>)) -> Result<(), String> {
    let mut got: BTreeMap<&str, Vec<Site>> = BTreeMap::new();
    for a in &routing.accesses {
        got.entry(a.net.as_str()).or_default().push(a.site);
    }
    for (net, sites) in &want.0 {
        let mut have = got.remove(net.as_str()).unwrap_or_default();
        let mut need = sites.clone();
        have.sort();
        need.sort();
        if have.is_empty() {
            return Err(format!("{net}: not routed"));
        }
        if have != need {
            return Err(format!("{net}: accesses at {have:?}, sites {need:?}"));
        }
    }
    if let Some(net) = got.keys().next() {
        return Err(format!("{net}: routed with no site"));
    }
    let (mut have, mut need) = (routing.rail_ties.clone(), want.1.clone());
    have.sort();
    need.sort();
    if have != need {
        return Err(format!("rail ties {have:?}, the schematic's {need:?}"));
    }
    Ok(())
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Check `routing` on template `t`, cell width `w`, against the
/// schematic's sites and rail ties (`want`): every net is complete and
/// one piece, and no piece holds two nets.
pub fn check(
    t: &Template,
    routing: &Routing,
    w: i64,
    want: &(Sites, Vec<(Row, usize)>),
) -> Result<(), String> {
    complete(routing, want)?;
    let mut shapes: Vec<(&str, Layer, Rect)> = Vec::new();
    for a in &routing.accesses {
        let s = &a.shapes;
        shapes.extend(
            [(Layer::M1, s.m1), (Layer::V0, s.v0), (Layer::V1, s.v1)]
                .map(|(l, r)| (a.net.as_str(), l, r)),
        );
        shapes.extend(s.lig.map(|g| (a.net.as_str(), Layer::Lig, g)));
    }
    for (net, segs) in &routing.segments {
        shapes.extend(segs.iter().map(|s| (net.as_str(), Layer::M2, *s)));
    }
    for (net, bridges) in &routing.bridges {
        for b in bridges {
            shapes.push((net.as_str(), Layer::M3, b.m3));
            shapes.extend(b.v2.iter().map(|v| (net.as_str(), Layer::V2, *v)));
        }
    }
    for (y, net) in t.rails() {
        shapes.push((net, Layer::M1, t.rail(y, w)));
    }
    for &(row, k) in &routing.rail_ties {
        let net = if row == Row::N { VSS } else { VDD };
        shapes.push((
            net,
            Layer::V0,
            Rect::square(t.x_sd(k), t.tie_y(row), t.r.v0_w),
        ));
    }
    let mut parent: Vec<usize> = (0..shapes.len()).collect();
    for i in 0..shapes.len() {
        for j in i + 1..shapes.len() {
            if joined((shapes[i].1, shapes[i].2), (shapes[j].1, shapes[j].2)) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut pieces: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); shapes.len()];
    for (i, (net, _, _)) in shapes.iter().enumerate() {
        let p = root(&mut parent, i);
        pieces[p].insert(net);
    }
    if let Some(nets) = pieces.iter().find(|n| n.len() > 1) {
        return Err(format!("one piece holds the nets {nets:?}"));
    }
    // the rails of a placed cell's VSS are joined by the power grid
    let routed: BTreeSet<&str> = shapes
        .iter()
        .map(|s| s.0)
        .filter(|n| *n != VSS && *n != VDD)
        .collect();
    for net in routed {
        let n = pieces.iter().filter(|p| p.contains(net)).count();
        if n != 1 {
            return Err(format!("{net} is in {n} pieces"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;
    use recant_spice::asap7::Flavor;
    use recant_spice::s2lal::Cell;

    /// The tall and placed cells the depth-first search routes are
    /// complete and one piece per net. It fails on an access whose V1 is
    /// gone (a split net), an M2 segment on another net's (a short), a net
    /// or one access left out, and an access's M1 on the VSS rail.
    #[test]
    fn routings_are_connected() {
        let r = Rules::asap7();
        let cells = [
            crate::generate_in(&r, Cell::Buffer, Flavor::Sram, 2),
            crate::generate_in(&r, Cell::And, Flavor::Sram, 2),
            crate::generate_placed(&r, Cell::Buffer, Flavor::Sram),
            crate::generate_placed(&r, Cell::Inverter, Flavor::Sram),
        ];
        for g in cells {
            let g = g.expect("cell");
            assert_eq!(g.connected(&r), Ok(()), "{}", g.schematic.name);
        }
        let g = crate::generate_in(&r, Cell::And, Flavor::Sram, 2).expect("and");
        let mut open = g.clone();
        let a = open
            .routing
            .accesses
            .iter_mut()
            .find(|a| a.net == "cl1")
            .expect("cl1");
        a.shapes.v1 = Rect::new(-9, -9, -8, -8);
        // the rest of cl1, the access's strip, and the stray V1
        assert_eq!(open.connected(&r), Err("cl1 is in 3 pieces".into()));
        let mut short = g.clone();
        let theirs = g.routing.segments["b0h"][0];
        short
            .routing
            .segments
            .get_mut("a0h")
            .expect("a0h")
            .push(theirs);
        assert!(
            short
                .connected(&r)
                .is_err_and(|e| e.contains("holds the nets"))
        );
        // a net left out, and one access of a net left out
        let mut gone = g.clone();
        gone.routing.accesses.retain(|a| a.net != "q0h");
        gone.routing.segments.remove("q0h");
        gone.routing.bridges.remove("q0h");
        assert_eq!(gone.connected(&r), Err("q0h: not routed".into()));
        let mut short_of = g.clone();
        let k = short_of
            .routing
            .accesses
            .iter()
            .position(|a| a.net == "cl1")
            .expect("cl1");
        short_of.routing.accesses.remove(k);
        assert!(
            short_of
                .connected(&r)
                .is_err_and(|e| e.starts_with("cl1: accesses at"))
        );
        // an NMOS source/drain access's M1 reaching down onto the VSS rail
        let mut to_rail = g.clone();
        let a = to_rail
            .routing
            .accesses
            .iter_mut()
            .find(|a| matches!(a.site, Site::Sd(Row::N, _)))
            .expect("an NMOS access");
        a.shapes.m1.y0 = 0;
        let e = to_rail.connected(&r).expect_err("shorted to VSS");
        assert!(e.contains("holds the nets") && e.contains(VSS), "{e}");
    }
}
