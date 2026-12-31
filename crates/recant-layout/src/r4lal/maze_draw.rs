#![doc = "Maximal straight-segment geometry drawing for routed R4LAL-2W maze wiring."]

use std::collections::{BTreeMap, BTreeSet};

use crate::r4lal::maze::{Node, Wiring};
use crate::r4lal::tech::Tech;
use crate::rules::Layer;
use crate::shapes::Rect;

fn strips(points: &BTreeSet<(i32, i32)>) -> Vec<(i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32)> = Vec::new();
    for &(row, k) in points {
        match out.last_mut() {
            Some(s) if s.0 == row && s.2 == k => s.2 = k + 1,
            _ => out.push((row, k, k + 1)),
        }
    }
    out
}

#[doc = "Draw wires and vias for one routed net as maximal straight segments."]
pub(crate) fn draw(
    t: &Tech,
    w: &Wiring,
    pads: &[Node],
    dx: i64,
    dy: i64,
    out: &mut Vec<(Layer, Rect)>,
) {
    let mut across: BTreeMap<u8, BTreeSet<(i32, i32)>> = BTreeMap::new();
    let mut up: BTreeMap<u8, BTreeSet<(i32, i32)>> = BTreeMap::new();
    let mut cuts: BTreeSet<Node> = BTreeSet::new();
    let mut nodes: BTreeSet<Node> = pads.iter().copied().collect();
    for &(a, b) in &w.edges {
        nodes.extend([a, b]);
        let low = a.min(b);
        if a.l != b.l {
            cuts.insert(low);
        } else if a.y == b.y {
            across.entry(a.l).or_default().insert((a.y, low.x));
        } else {
            up.entry(a.l).or_default().insert((a.x, low.y));
        }
    }
    let at = |x: i32, y: i32| (i64::from(x) + dx, i64::from(y) + dy);
    let mut wired: BTreeSet<Node> = BTreeSet::new();
    for (&l, pts) in &across {
        for (y, x0, x1) in strips(pts) {
            out.push((t.metal(l.into()), t.wire(at(x0, y), at(x1, y))));
            wired.extend((x0..=x1).map(|x| Node { l, x, y }));
        }
    }
    for (&l, pts) in &up {
        for (x, y0, y1) in strips(pts) {
            out.push((t.metal(l.into()), t.wire(at(x, y0), at(x, y1))));
            wired.extend((y0..=y1).map(|y| Node { l, x, y }));
        }
    }
    for n in nodes.difference(&wired) {
        out.push((t.metal(n.l.into()), t.wire(at(n.x, n.y), at(n.x, n.y))));
    }
    for n in cuts {
        let (x, y) = at(n.x, n.y);
        out.push((t.via(n.l.into()), t.via_rect(x, y)));
    }
}
