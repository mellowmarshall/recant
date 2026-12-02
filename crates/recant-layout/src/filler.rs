//! The rail and well filler of an irregular slice (issue #1089): the gap
//! right of a stage cell narrower than its column (a 12-CPP buffer or a
//! 24-CPP AND beside a 74-CPP XOR), and a row's empty place in a column.
//!
//! A filler is the cell drawing of [`crate::draw`] with no device: the
//! template's boundary, selects, well and VT layer, fins, gate stripes
//! cut where the template cuts them, and the M1 rails, so each row's
//! rails and wells run on unbroken from its tap column to its straps. It
//! continues the template of the cell beside it (a gap's own stage cell,
//! an empty place the column's widest) and is flipped with its column. It
//! holds no active, so it adds nothing to LVS or to the latch-up taps'
//! reach.

use std::collections::BTreeMap;

use recant_spice::asap7::Flavor;

use crate::draw;
use crate::place::Plan;
use crate::route::Routing;
use crate::rules::{Layer, Rules};
use crate::schematic::Schematic;
use crate::shapes::Rect;
use crate::template::Template;

/// The filler's shapes, `w` wide (whole gate pitches) at the origin, on
/// template `t` in `flavor` (module notes).
pub fn shapes(r: &Rules, t: &Template, flavor: Flavor, w: i64) -> Vec<(Layer, Rect)> {
    let cols = (w / r.cpp) as usize;
    let s = Schematic {
        name: "filler".into(),
        fets: Vec::new(),
        ports: Vec::new(),
        flavor,
    };
    let plan = Plan {
        n: vec![None; cols],
        p: vec![None; cols],
        upper: None,
    };
    let routing = Routing {
        accesses: Vec::new(),
        segments: BTreeMap::new(),
        bridges: BTreeMap::new(),
        rail_ties: Vec::new(),
        work: 0,
    };
    draw::draw(t, &s, &plan, &routing).rects
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 62-CPP filler on the placed 4-row template: its rails and well
    /// the template's, a gate stripe on every column, and no active,
    /// LISD, contact or metal above M1.
    #[test]
    fn a_filler_is_rails_and_wells_only() {
        let r = Rules::asap7();
        let t = Template::placed(&r, 4);
        let w = 62 * r.cpp;
        let f = shapes(&r, &t, Flavor::Sram, w);
        let l = &r.layers;
        let on = |x: Layer| f.iter().filter(|(y, _)| *y == x).count();
        assert_eq!(on(l.gate), 62);
        assert_eq!(on(l.m1), t.rails().len());
        assert_eq!(on(l.nwell), t.p_spans().len());
        for x in [l.active, l.lisd, l.v0, l.v1, l.m2, l.lig] {
            assert_eq!(on(x), 0);
        }
        assert!(f.iter().all(|(_, x)| x.x0 >= 0 && x.x1 <= w));
    }
}
