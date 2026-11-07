//! Rule-parameterized layout generator for the 2LAL cells (issue #38).
//!
//! The working logic family is 2LAL in its 2-wire Q2LAL form (#15's family
//! decision, [`recant_spice::lal2`]), so the cells generated here are the
//! 2LAL cells of that module: the same transistors the SPICE benches
//! simulate ([`schematic`]). Every dimension and layer number comes from
//! one rule file ([`rules`]; ASAP7 in `rules/asap7.rules`), so a new PDK is
//! a new rule file.
//!
//! The flow: [`place`] the devices in diffusion runs on gate columns,
//! [`route`] every net on an M2 track with M1 strips down to its source/
//! drain and gate contacts (the [`template`]'s geometry, kept apart by the
//! spacing model of [`shapes`]), [`draw`] the cell and write it as GDS
//! ([`gds`]). [`klayout`] runs the checks on the real tools.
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
pub mod place;
pub mod postlayout;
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

    /// The rails labelled more than once (a placed cell's two VSS rails):
    /// one pin, joined where the cell is placed, as LVS must be told.
    pub fn must_connect(&self) -> Vec<String> {
        let mut seen: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for l in &self.layout.labels {
            if seen.contains(&l.text.as_str()) {
                out.push(l.text.clone());
            }
            seen.push(&l.text);
        }
        out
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
