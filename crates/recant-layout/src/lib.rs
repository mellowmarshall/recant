//! Rule-parameterized layout generator for the 2LAL cells (issue #38).
//!
//! The working logic family is 2LAL in its 2-wire Q2LAL form (#15's family
//! decision, [`recant_spice::lal2`]), so the cells generated here are the
//! 2LAL cells of that module: the same transistors the SPICE benches
//! simulate ([`schematic`]). Every dimension and layer number comes from
//! one rule file ([`rules`]; ASAP7 in `rules/asap7.rules`), so a new PDK is
//! a new rule file.
//!
//! The flow: order the devices so each local net stays together
//! ([`partition`]), [`place`] them in diffusion runs on gate columns,
//! [`route`] every net on an M2 track with M1 strips down to its source/
//! drain and gate contacts (the [`template`]'s geometry, kept apart by the
//! spacing model of [`shapes`]), [`draw`] the cell and write it as GDS
//! ([`gds`]). [`klayout`] runs the checks on the real tools; [`extract`]
//! gives each net's capacitance and [`resist`] its resistance and Elmore
//! delay, both checked against the official cells' PEX.
//!
//! Dependency direction: `recant-layout` reads `recant-spice` (the cell
//! netlists, flavors, benches); `recant-spice` knows nothing of layout.

pub mod calibrate;
pub mod draw;
pub mod extract;
pub mod fit;
pub mod gds;
pub mod geometry;
pub mod klayout;
pub mod partition;
pub mod place;
pub mod postlayout;
pub mod resist;
pub mod rfit;
pub mod route;
pub mod rules;
pub mod schematic;
pub mod search;
pub mod shapes;
pub mod template;

use recant_spice::asap7::Flavor;
use recant_spice::s2lal::Cell;

use crate::rules::Rules;
use crate::schematic::Schematic;
use crate::shapes::Layout;
use crate::template::Template;

/// A generated cell: its schematic, its layout, and the GDS bytes.
#[derive(Debug, Clone)]
pub struct Generated {
    /// The schematic it implements.
    pub schematic: Schematic,
    /// The layout.
    pub layout: Layout,
    /// The routing (tracks and accesses).
    pub routing: route::Routing,
    /// Its height in rows.
    pub rows: i64,
    /// Its stack (tall or placed).
    pub stack: template::Stack,
    /// The placement.
    pub plan: place::Plan,
}

impl Generated {
    /// The GDS stream.
    pub fn gds(&self, r: &Rules) -> Vec<u8> {
        gds::write(&self.layout, r.dbu)
    }

    /// Its template.
    pub fn template(&self, r: &Rules) -> Template {
        match self.stack {
            template::Stack::Tall => Template::new(r, self.rows),
            template::Stack::Placed => Template::placed(r),
        }
    }

    /// The rails LVS must accept on more than one net, each with its
    /// count: its template's ([`Template::must_connect`]), not its labels.
    pub fn must_connect(&self, r: &Rules) -> Vec<(String, usize)> {
        self.template(r).must_connect()
    }

    /// The schematic's devices where the layout puts them, for naming the
    /// extracted nets.
    pub fn sites(&self, r: &Rules) -> Vec<geometry::Site> {
        let t = self.template(r);
        let mut out = Vec::new();
        for (row, nmos) in [(place::Row::N, true), (place::Row::P, false)] {
            for (c, d) in self.plan.row(row).iter().enumerate() {
                if let Some(d) = d {
                    out.push(geometry::Site {
                        nmos,
                        x: r.dbu.nm(t.x_gate(c)) * 1e-3,
                        g: d.gate.clone(),
                        sd: [d.left.clone(), d.right.clone()],
                    });
                }
            }
        }
        out
    }

    /// The extracted geometry `g` with its nets named as the schematic's
    /// (ports by their labels, the rest through the devices).
    pub fn named(&self, r: &Rules, g: &geometry::Geometry) -> Result<geometry::Geometry, String> {
        let seed = g
            .nets()
            .into_iter()
            .filter(|n| self.schematic.is_port(n))
            .map(|n| (n.clone(), n))
            .collect();
        let map = geometry::map_nets(&self.sites(r), &calibrate::sites(g), &seed, 0.002)?;
        Ok(g.renamed(&map))
    }
}

/// The tallest template tried, in rows.
pub const MAX_ROWS: i64 = 3;

/// Generate the 2LAL `cell` in `flavor` under the rules `r`, in the
/// fewest rows (up to [`MAX_ROWS`]) that route.
pub fn generate(r: &Rules, cell: Cell, flavor: Flavor) -> Result<Generated, String> {
    let mut errors = Vec::new();
    for rows in 1..=MAX_ROWS {
        match generate_in(r, cell, flavor, rows) {
            Ok(g) => return Ok(g),
            Err(e) => errors.push(format!("{rows} row(s): {e}")),
        }
    }
    Err(errors.join("; "))
}

/// Generate `cell` `rows` rows tall (a tall cell).
pub fn generate_in(r: &Rules, cell: Cell, flavor: Flavor, rows: i64) -> Result<Generated, String> {
    generate_on(Template::new(r, rows), cell, flavor)
}

/// Generate `cell` as a placed cell: VSS–VDD–VSS, two ASAP7 rows.
pub fn generate_placed(r: &Rules, cell: Cell, flavor: Flavor) -> Result<Generated, String> {
    generate_on(Template::placed(r), cell, flavor)
}

fn generate_on(t: Template, cell: Cell, flavor: Flavor) -> Result<Generated, String> {
    let r = &t.r;
    let schematic = Schematic::lal2(r, cell, flavor);
    let plan = place::place(&schematic, r.break_cols());
    let w = draw::width(&t, &plan);
    let routing = route::route(&t, &schematic, &plan, w)?;
    let layout = draw::draw(&t, &schematic, &plan, &routing);
    Ok(Generated {
        schematic,
        layout,
        routing,
        rows: t.rows,
        stack: t.stack,
        plan,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::{Rect, Spacing};

    /// The generated geometry follows the rule file: change the gate pitch
    /// and the fin pitch, and every gate stripe and fin moves with them.
    #[test]
    fn geometry_follows_the_rule_file() {
        let text = rules::ASAP7
            .replace("cpp = 54 ", "cpp = 58 ")
            .replace("fin_pitch = 27 ", "fin_pitch = 28 ");
        for r in [Rules::asap7(), rules::parse(&text).expect("rules")] {
            let g = generate_in(&r, Cell::Buffer, Flavor::Sram, 2).expect("buffer");
            let gates: Vec<_> = g.layout.on(r.layers.gate).collect();
            assert!(gates.len() >= 3);
            for (k, s) in gates.iter().enumerate() {
                assert_eq!(s.w(), r.gate_w);
                assert_eq!((s.x0 + s.x1) / 2, r.cpp / 2 + k as i64 * r.cpp);
            }
            assert_eq!(g.layout.width, gates.len() as i64 * r.cpp);
            let fins: Vec<_> = g.layout.on(r.layers.fin).collect();
            for w in fins.windows(2) {
                assert_eq!(w[1].y0 - w[0].y0, r.fin_pitch);
            }
            assert_eq!(g.layout.height, g.rows * r.row_height);
        }
    }

    /// The AND and the OR route in 2 rows, 16 CPP (the 5-track search
    /// finds them).
    #[test]
    fn and_and_or_route_in_two_rows() {
        let r = Rules::asap7();
        for cell in [Cell::And, Cell::Or] {
            let g = generate(&r, cell, Flavor::Sram).expect("cell");
            assert_eq!((g.rows, g.layout.width / r.cpp), (2, 16), "{}", cell.name());
        }
    }

    /// The drawn M1 of the generated cells keeps the router's spacing
    /// model (the check the ORFS deck cannot make), and the check fails on
    /// two access strips one database unit closer than the long-edge
    /// spacing.
    #[test]
    fn drawn_m1_keeps_its_spacing() {
        let r = Rules::asap7();
        let m1 = Spacing::m1(&r);
        let cells = [
            generate_in(&r, Cell::Buffer, Flavor::Sram, 2),
            generate_in(&r, Cell::And, Flavor::Sram, 2),
            generate_placed(&r, Cell::Buffer, Flavor::Sram),
            generate_placed(&r, Cell::Inverter, Flavor::Sram),
        ];
        for g in cells {
            let g = g.expect("cell");
            assert_eq!(
                g.layout.clashes(r.layers.m1, &m1),
                [],
                "{}",
                g.schematic.name
            );
        }
        let g = generate_in(&r, Cell::Buffer, Flavor::Sram, 2).expect("buffer");
        let a = g.routing.accesses[0].shapes.m1;
        assert!(a.h() > r.m1_long);
        let beside = |gap: i64| {
            let mut l = g.layout.clone();
            l.rects.retain(|(y, _)| *y != r.layers.m1);
            let b = Rect::new(a.x1 + gap, a.y0, a.x1 + gap + a.w(), a.y1);
            l.rects.extend([(r.layers.m1, a), (r.layers.m1, b)]);
            l.clashes(r.layers.m1, &m1).len()
        };
        assert_eq!((beside(r.m1_space), beside(r.m1_space - 1)), (0, 1));
    }

    #[test]
    fn buffer_shapes_on_their_layers() {
        let r = Rules::asap7();
        let g = generate_in(&r, Cell::Buffer, Flavor::Sram, 2).expect("buffer");
        // 8 devices on 6 device columns plus 2 dummies
        assert_eq!(g.layout.width, 8 * r.cpp);
        assert_eq!(g.layout.on(r.layers.active).count(), 2);
        assert_eq!(g.layout.on(r.layers.sram).count(), 1);
        let labels: Vec<&str> = g.layout.labels.iter().map(|l| l.text.as_str()).collect();
        for p in &g.schematic.ports {
            assert!(labels.contains(&p.as_str()), "pin {p}");
        }
        assert!(g.gds(&r).len() > 1000);
    }
}
