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
//! spacing model of [`shapes`]; a placed cell's nets, split by rails no M1
//! crosses, by a [`negotiate`]d routing), [`draw`] the cell and write it as GDS
//! ([`gds`]). [`klayout`] runs the checks on the real tools; [`extract`]
//! gives each net's capacitance and [`resist`] its resistance and Elmore
//! delay, both checked against the official cells' PEX.
//!
//! Dependency direction: `recant-layout` reads `recant-spice` (the cell
//! netlists, flavors, benches); `recant-spice` knows nothing of layout.

pub mod calibrate;
pub mod clock_tree;
pub mod columns;
pub mod connect;
pub mod dag_lanes;
mod dag_rows;
pub mod draw;
pub mod drc_budget;
mod drc_checks;
mod drc_enclosure;
pub mod extract;
pub mod filler;
pub mod fit;
pub mod full_die;
pub use full_die::{FullDie, FullDieError, FullDieSpec, Schedule, assemble_full_die, check_co_drc};
pub mod full_die_3d;
pub mod gds;
pub mod geometry;
pub mod grid;
pub mod grid_route;
mod history_board;
pub mod island_floorplan;
pub mod island_floorplan_report;
pub mod island_floorplan_svg;
pub mod klayout;
pub mod ladder;
pub mod lane_plan;
pub mod m5_channel;
pub mod macro_svg;
pub mod macro_tile;
pub mod negotiate;
pub mod negotiate_net;
mod negotiate_types;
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
pub mod slice;
pub mod slice_deck;
pub mod slice_report;
pub mod slice_stage;
mod spatial_board;
pub mod spatial_links;
pub mod stage_cell;
pub mod tapcell;
pub mod template;
pub mod wdm_drc;
pub mod wdm_router;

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
            template::Stack::Placed => Template::placed(r, self.rows),
            template::Stack::Dual => Template::dual(r),
        }
    }

    /// The rails LVS must accept on more than one net, each with its
    /// count: its template's ([`Template::must_connect`]), not its labels.
    pub fn must_connect(&self, r: &Rules) -> Vec<(String, usize)> {
        self.template(r).must_connect()
    }

    /// Whether each net has one access per schematic site, is one piece,
    /// and shares no piece with another net ([`connect::check`]).
    pub fn connected(&self, r: &Rules) -> Result<(), String> {
        let want = route::sites(&self.schematic, &self.plan);
        connect::check(&self.template(r), &self.routing, self.layout.width, &want)
    }

    /// The pairs of its LIG, V0, M1, V1, M2, V2 and M3 shapes too close for
    /// the router's spacing model ([`shapes::Layout::clashes`]).
    pub fn clashes(&self, r: &Rules) -> Vec<(shapes::Rect, shapes::Rect)> {
        let l = &r.layers;
        [
            (l.lig, shapes::Spacing::lig(r)),
            (l.v0, shapes::Spacing::via(r.v0_space, r.v0_corner)),
            (l.m1, shapes::Spacing::m1(r)),
            (l.v1, shapes::Spacing::via(r.v1_space, r.v1_corner)),
            (l.m2, shapes::Spacing::m2(r)),
            (l.v2, shapes::Spacing::via(r.v2_space, r.v2_corner)),
            (l.m3, shapes::Spacing::m3(r)),
        ]
        .iter()
        .flat_map(|(layer, sp)| self.layout.clashes(*layer, sp))
        .collect()
    }

    /// Its M2 shapes on or too close to the M2 followpins the ASAP7 power
    /// grid draws over the rails ([`Template::followpin`]), which no DRC
    /// deck sees.
    pub fn near_followpins(&self, r: &Rules) -> Vec<shapes::Rect> {
        let (t, m2) = (self.template(r), shapes::Spacing::m2(r));
        let pins: Vec<shapes::Rect> = t
            .rails()
            .iter()
            .map(|(y, _)| t.followpin(*y, self.layout.width))
            .collect();
        self.layout
            .on(r.layers.m2)
            .filter(|s| pins.iter().any(|p| s.touches(p) || m2.clash(s, p)))
            .copied()
            .collect()
    }

    /// The schematic's devices where the layout puts them (gate x and
    /// channel y, µm), for naming the extracted nets.
    pub fn sites(&self, r: &Rules) -> Vec<geometry::Site> {
        let t = self.template(r);
        let um = |v: i64| r.dbu.nm(v) * 1e-3;
        let mut out = Vec::new();
        for band in self.plan.bands() {
            for (row, nmos) in [(place::Row::N, true), (place::Row::P, false)] {
                let y = um(t.band_centre(row) + t.lift(band));
                for (c, d) in self.plan.row(band, row).iter().enumerate() {
                    if let Some(d) = d {
                        out.push(geometry::Site {
                            nmos,
                            x: um(t.x_gate(c)),
                            y,
                            g: d.gate.clone(),
                            sd: [d.left.clone(), d.right.clone()],
                        });
                    }
                }
            }
        }
        out
    }

    /// How near an extracted device must be to a site to pair with it
    /// ([`geometry::map_nets`]), µm: in x, the gate column; in y, within a
    /// row (a dual-band cell has an NMOS and a PMOS at each x in each
    /// band).
    pub fn site_tol(r: &Rules) -> (f64, f64) {
        (0.002, r.dbu.nm(r.row_height) * 1e-3 / 2.0)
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
        let tol = Generated::site_tol(r);
        let map = geometry::map_nets(&self.sites(r), &calibrate::sites(g), &seed, tol)?;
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
    let s = Schematic::lal2(r, cell, flavor);
    generate_on(Template::new(r, rows), s, &route::SEARCHES)
}

/// The heights a placed cell tries, in rows (even: VSS at both edges).
pub const PLACED_ROWS: [i64; 2] = [2, 4];

/// Generate `cell` as a placed cell (VSS–VDD–VSS…, abutting ASAP7 rows)
/// in the fewest of [`PLACED_ROWS`] that route.
pub fn generate_placed(r: &Rules, cell: Cell, flavor: Flavor) -> Result<Generated, String> {
    let s = Schematic::lal2(r, cell, flavor);
    let mut errors = Vec::new();
    for rows in PLACED_ROWS {
        match place_schematic_in(r, &s, rows) {
            Ok(g) => return Ok(g),
            Err(e) => errors.push(format!("{rows} rows: {e}")),
        }
    }
    Err(errors.join("; "))
}

/// Generate the cell of schematic `s` as a placed cell `rows` rows tall.
pub fn place_schematic_in(r: &Rules, s: &Schematic, rows: i64) -> Result<Generated, String> {
    generate_on(Template::placed(r, rows), s.clone(), &route::SEARCHES)
}

/// Generate the cell of schematic `s` as a dual-band placed cell
/// ([`Template::dual`], [`place::place_dual`]).
pub fn place_dual(r: &Rules, s: &Schematic) -> Result<Generated, String> {
    generate_on(Template::dual(r), s.clone(), &route::SEARCHES)
}

/// Generate the cell of `schematic` on `t` (in two bands on a dual-band
/// template), routed with the depth-first `searches` first
/// ([`route::route_with`]).
fn generate_on(
    t: Template,
    schematic: Schematic,
    searches: &[search::Mode],
) -> Result<Generated, String> {
    let r = &t.r;
    let plan = match t.stack {
        template::Stack::Dual => place::place_dual(&schematic, r.break_cols()),
        _ => place::place(&schematic, r.break_cols()),
    };
    let w = draw::width(&t, &plan);
    let routing = route::route_with(&t, &schematic, &plan, w, searches)?;
    Ok(draw_placed(&t, schematic, plan, routing))
}

fn draw_placed(
    t: &Template,
    schematic: Schematic,
    plan: place::Plan,
    routing: route::Routing,
) -> Generated {
    let layout = draw::draw(t, &schematic, &plan, &routing);
    Generated {
        schematic,
        layout,
        routing,
        rows: t.rows,
        stack: t.stack,
        plan,
    }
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

    /// The placed `cell` (#320) routes at `size` (rows, CPP) on the
    /// negotiated routing, bridged across the VDD rail; it keeps the
    /// spacing model on every routed layer, keeps clear of the power
    /// grid's M2 followpins, and each net is one piece.
    fn placed_holds(cell: Cell, size: (i64, i64)) {
        let r = Rules::asap7();
        let g = generate_placed(&r, cell, Flavor::Sram).expect("placed cell");
        assert_eq!((g.rows, g.layout.width / r.cpp), size, "{}", cell.name());
        assert!(!g.routing.bridges.is_empty(), "{}", cell.name());
        assert_eq!(g.clashes(&r), [], "{}", cell.name());
        assert_eq!(g.near_followpins(&r), [], "{}", cell.name());
        assert_eq!(g.connected(&r), Ok(()), "{}", cell.name());
    }

    /// The placed AND fits 2 rows.
    #[test]
    #[ignore = "tier2"]
    fn tier2_placed_and_routes_in_two_rows() {
        let _budget = recant_meter_budgets::budget!();
        placed_holds(Cell::And, (2, 16));
    }

    /// The placed OR fits 2 rows.
    #[test]
    #[ignore = "tier2"]
    fn tier2_placed_or_routes_in_two_rows() {
        let _budget = recant_meter_budgets::budget!();
        placed_holds(Cell::Or, (2, 16));
    }

    /// The placed latch needs 4 rows: its nets need more M2 tracks than 2
    /// rows leave.
    #[test]
    #[ignore = "tier2"]
    fn tier2_placed_latch_routes_in_four_rows() {
        let _budget = recant_meter_budgets::budget!();
        placed_holds(Cell::Latch, (4, 20));
    }

    /// The negotiation alone, with no depth-first search first, routes the
    /// placed buffer and inverter: the cheap check of the negotiated
    /// routing the Tier 2 tests make on the AND, OR and latch.
    #[test]
    fn negotiation_routes_the_placed_buffer_and_inverter() {
        let r = Rules::asap7();
        for cell in [Cell::Buffer, Cell::Inverter] {
            let t = Template::placed(&r, 2);
            let s = Schematic::lal2(&r, cell, Flavor::Sram);
            let g = generate_on(t, s, &[]).expect("negotiated");
            assert_eq!((g.rows, g.layout.width / r.cpp), (2, 8), "{}", cell.name());
            assert!(!g.routing.bridges.is_empty(), "{}", cell.name());
            assert_eq!(g.clashes(&r), [], "{}", cell.name());
            assert_eq!(g.near_followpins(&r), [], "{}", cell.name());
            assert_eq!(g.connected(&r), Ok(()), "{}", cell.name());
        }
    }

    /// The router charges its work: the Route a routing spends is its
    /// work, and the search that routes the tall buffer spends some.
    #[test]
    fn the_router_charges_its_work() {
        let r = Rules::asap7();
        let (g, spent) = recant_meter::measure(|| generate_in(&r, Cell::Buffer, Flavor::Sram, 2));
        let g = g.expect("buffer");
        assert!(g.routing.work > 0);
        assert_eq!(spent.get(recant_meter::Unit::Route), g.routing.work);
    }

    /// Eight devices on six device columns plus two dummies.
    #[test]
    fn buffer_shapes_on_their_layers() {
        let r = Rules::asap7();
        let g = generate_in(&r, Cell::Buffer, Flavor::Sram, 2).expect("buffer");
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
