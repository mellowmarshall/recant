//! The 2LAL slices of issues #1003, #1009, #1013, #1055 and #1083 (#39
//! slices 1–4 and 7, Gate G1): a [`recant_spice::lal2_chain::Chain`] of
//! latch-pair stages ([`crate::slice_stage`]), one cell per stage, abutted
//! left to right by level in columns as wide as each level's cell
//! ([`Columns`]; the even levels' upside down, [`grid::flipped`]) and the
//! bit rows stacked bottom to top, on the power-clock grid of
//! [`crate::grid`], with a tap column ([`crate::tapcell`]) left of each
//! row.
//!
//! - [`Op::Buf`]: the latch stage of [`crate::stage_cell`] in two bands
//!   (12 CPP × 4 rows, 24 FETs; #320's one-band latch was 20 CPP, #1079),
//!   on the lane plan of [`grid::PLAN`]: the 8-level buffer chains of
//!   [`chain`] (192 FETs a row: 768 for 4 bits).
//! - [`Op::And`], [`Op::Xor`], [`Op::Mux`]: the placed stage of
//!   [`crate::stage_cell`] (46, 96 and 96 FETs, 4 rows tall as the latch;
//!   the AND's in two bands, 24 CPP, #1072). One level, a stage a row (the
//!   AND, XOR and mux kernels of `recant-netlist`, #1013, #1055), on a lane
//!   per port matched to the tracks its drops reach
//!   ([`lane_plan::port_lanes`]); several levels of mixed functions (the
//!   Toffoli kernel `c ^= a & b`: an AND, 24 CPP, then an XOR, 48 CPP
//!   flipped, a row, #1083) on a lane per net, nets of disjoint levels
//!   sharing one ([`lane_plan::level_lanes`]).
//! - A net in several bit rows (#1086: the broadcast select of a mux a
//!   row, the rotated Toffoli's AND outputs into the next row's XOR): one
//!   M5 channel ([`m5_channel`]), its trunk placed from a first routing and
//!   the drops routed again around the M4 that runs on to it.
//! - An irregular chain (#1089: the ripple-carry adder's buffers, ANDs,
//!   XORs and muxes mixed in its levels, its levels of different sizes,
//!   its stages read by several): each level's column as wide as its
//!   widest cell, [`SPACER`] gate pitches apart, the gaps filled
//!   ([`crate::filler`]), on the lanes,
//!   trunks and drop windows of [`dag_lanes`], routed once.
use recant_spice::asap7::Flavor;
use recant_spice::lal2_chain::{Chain, Kind, Op, Signal};

use crate::columns::Columns;
use crate::geometry::Site;
use crate::grid::{self, Grid};
use crate::rules::Rules;
use crate::schematic::{Fet, Schematic, VDD, VSS};
use crate::shapes::{Layout, Rect};
use crate::slice_stage::regular;
use crate::slice_stage::{Stage, stages};
use crate::{dag_lanes, dag_rows, filler, grid_route, lane_plan, m5_channel, stage_cell, tapcell};

/// The levels of the slice.
pub const LEVELS: usize = 8;

/// The gate pitches between an irregular slice's columns (#1089): two,
/// so every column's M3 columns stay on the 36 nm M3 grid.
pub const SPACER: i64 = 2;

/// The signal of level `k` of bit row `bit` of [`chain`] (bit 0: `s<k>_`,
/// slice 1's names).
pub fn signal(bit: usize, k: usize) -> String {
    match bit {
        0 => format!("s{k}_"),
        b => format!("b{b}s{k}_"),
    }
}

/// The 8-level buffer chain of `bits` rows over the data `data` (wave −1
/// first; bit `b` carries it rotated by `b` waves): per row, level 0
/// driven, the stages of levels 1..=8 (each reading the stage before, its
/// reverse gate the stage after), and level 9 driven (the last stage's
/// Bennett copy).
pub fn chain(bits: usize, data: &[bool]) -> Chain {
    let mut signals = Vec::new();
    for b in 0..bits {
        let values: Vec<Option<bool>> = (0..data.len())
            .map(|i| Some(data[(i + b) % data.len()]))
            .collect();
        for k in 0..=LEVELS + 1 {
            let kind = if k == 0 || k == LEVELS + 1 {
                Kind::Driven
            } else {
                Kind::Stage {
                    op: Op::Buf,
                    fwd: vec![signal(b, k - 1)],
                    rev: vec![signal(b, k + 1)],
                    gated: None,
                }
            };
            signals.push(Signal {
                name: signal(b, k),
                level: k as isize,
                kind,
                values: values.clone(),
            });
        }
    }
    Chain {
        signals,
        cycles: data.len().saturating_sub(1),
        ..Chain::default()
    }
}

/// The placed slice.
#[derive(Debug, Clone)]
pub struct Slice {
    /// The columns: each level's placed stage cell, which its stages copy.
    pub cols: Columns,
    /// The stages, row by row.
    pub stages: Vec<Stage>,
    /// The flat reference schematic (LVS).
    pub schematic: Schematic,
    /// The grid: pin drops, M4 tracks, M5 spines, straps.
    pub grid: Grid,
    /// The bit rows.
    pub bits: usize,
}

fn route_dag(r: &Rules, cols: &mut Columns, stages: &mut [Stage]) -> Result<Grid, String> {
    let route = |cols: &Columns, stages: &[Stage], shared: bool| {
        let p = if shared {
            dag_lanes::plan_shared(r, cols, stages)?
        } else {
            dag_lanes::plan(r, cols, stages)?
        };
        grid_route::route(r, cols, stages, (p.lanes, p.trunks), p.windows)
    };
    if let Ok(grid) = route(cols, stages, false) {
        return Ok(grid);
    }
    let shared = dag_rows::cluster(stages);
    let mut result = route(cols, stages, shared);
    for _ in 0..2 {
        if result.is_ok() {
            break;
        }
        cols.widen(3 * SPACER * r.cpp);
        result = route(cols, stages, shared);
    }
    result
}

impl Slice {
    /// Place `chain` in `flavor` under `r`.
    pub fn new(r: &Rules, chain: &Chain, flavor: Flavor) -> Result<Slice, String> {
        let mut stages = stages(chain)?;
        let bits = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
        let is_regular = regular(&stages);
        let space = if is_regular { 0 } else { SPACER * r.cpp };
        let mut cols = Columns::new(&stages, space, &|op| stage_cell::generate(r, op, flavor))?;
        let grid = if is_regular {
            let lanes = match cols.levels() {
                _ if stages.iter().all(|s| s.op == Op::Buf) => grid::lanes(bits),
                1 => lane_plan::port_lanes(r, &cols, &stages)?,
                _ => lane_plan::level_lanes(r, &cols, &stages)?,
            };
            let none = Default::default;
            let grid = grid_route::route(r, &cols, &stages, (lanes.clone(), Vec::new()), none())?;
            let trunks = m5_channel::plan(r, &grid)?;
            if trunks.is_empty() {
                grid
            } else {
                grid_route::route(r, &cols, &stages, (lanes, trunks), none())?
            }
        } else {
            route_dag(r, &mut cols, &mut stages)?
        };
        let cells: Vec<(Op, &Schematic)> = (cols.cells.iter())
            .map(|(op, c)| (*op, &c.schematic))
            .collect();
        let schematic = flat(&cells, &stages, flavor);
        Ok(Slice {
            cols,
            stages,
            schematic,
            grid,
            bits,
        })
    }

    /// The index of the stage whose cell holds `(x, y)` (µm, as the LVS
    /// geometry gives device positions; none in a gap).
    pub fn stage_at(&self, r: &Rules, x: f64, y: f64) -> Option<usize> {
        let um = |v: i64| r.dbu.nm(v) * 1e-3;
        let level = self.cols.level_at(x, &um)?;
        let row = (y / um(self.cols.height())).floor();
        (self.stages.iter()).position(|s| {
            let end = self.cols.x[level - 1] + self.cols.cell(s.op).layout.width;
            s.level == level && s.bit as f64 == row && x < um(end)
        })
    }

    /// The flat layout: the cells (with their rail labels only), a tap
    /// column left of each bit row, and the grid's shapes and labels.
    pub fn layout(&self, r: &Rules) -> Layout {
        let mut out = Layout {
            name: self.schematic.name.clone(),
            width: self.grid.width,
            height: self.grid.height,
            ..Layout::default()
        };
        for st in &self.stages {
            let c = &self.cols.cell(st.op).layout;
            let ((dx, dy), flip) = (self.cols.origin(st), grid::flipped(st.level));
            let put = |x: &Rect| grid::place(x, (dx, dy), flip, c.height);
            out.rects.extend(c.rects.iter().map(|(l, x)| (*l, put(x))));
            out.labels.extend(
                (c.labels.iter())
                    .filter(|l| l.layer == r.layers.m1_pin)
                    .map(|l| crate::shapes::Label {
                        x: l.x + dx,
                        y: dy + if flip { c.height - l.y } else { l.y },
                        ..l.clone()
                    }),
            );
        }
        for g in self.cols.gaps(&self.stages, self.bits) {
            let (t, h) = (g.cell.template(r), self.cols.height());
            let at = (g.x, g.bit as i64 * h);
            let shapes = filler::shapes(r, &t, self.schematic.flavor, g.w);
            let put = |x: &Rect| grid::place(x, at, grid::flipped(g.level), h);
            out.rects.extend(shapes.iter().map(|(l, x)| (*l, put(x))));
        }
        let t = self.cols.cells[0].1.template(r);
        for b in 0..self.bits as i64 {
            let x0 = -tapcell::width(r);
            let col = tapcell::column(r, &t, self.schematic.flavor, x0, b * self.cols.height());
            out.rects.extend(col);
        }
        let (rects, labels) = self.grid.shapes(r);
        out.rects.extend(rects);
        out.labels.extend(labels);
        out
    }

    /// The schematic's devices of bit row `bit` where the layout puts
    /// them (each cell's sites moved and flipped as its cell), for naming
    /// the extracted nets ([`crate::geometry::map_nets`]: one row at a
    /// time).
    pub fn sites(&self, r: &Rules, bit: usize) -> Vec<Site> {
        let um = |v: i64| r.dbu.nm(v) * 1e-3;
        let h = um(self.cols.height());
        let mut out = Vec::new();
        for st in self.stages.iter().filter(|s| s.bit == bit) {
            let ((dx, dy), flip) = (self.cols.origin(st), grid::flipped(st.level));
            out.extend(self.cols.cell(st.op).sites(r).into_iter().map(|s| Site {
                x: s.x + um(dx),
                y: um(dy) + if flip { h - s.y } else { s.y },
                g: st.net(&s.g),
                sd: [st.net(&s.sd[0]), st.net(&s.sd[1])],
                ..s
            }));
        }
        out
    }
}

/// The flat schematic of `stages`, each a copy of its function's cell of
/// `cells` with its ports on the slice nets; the ports are the labelled
/// nets: every chain wire, the grid nets and the rails.
pub fn flat(cells: &[(Op, &Schematic)], stages: &[Stage], flavor: Flavor) -> Schematic {
    let mut fets = Vec::new();
    let mut ports: Vec<String> = Vec::new();
    for st in stages {
        let (_, cell) = cells
            .iter()
            .find(|c| c.0 == st.op)
            .unwrap_or_else(|| panic!("no cell for {:?}", st.op));
        fets.extend(cell.fets.iter().map(|f| Fet {
            nmos: f.nmos,
            d: st.net(&f.d),
            g: st.net(&f.g),
            s: st.net(&f.s),
        }));
        for p in &cell.ports {
            let n = st.net(p);
            if n != VSS && n != VDD && !ports.contains(&n) {
                ports.push(n);
            }
        }
    }
    ports.sort();
    ports.extend([VSS.to_string(), VDD.to_string()]);
    Schematic {
        name: format!("lal2_slice{}_{}", stages.len(), flavor.suffix()).to_ascii_lowercase(),
        fets,
        ports,
        flavor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::clocks::{self, TICKS};
    use recant_spice::devices::{Device, Pair};
    use recant_spice::lal2;

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    /// The chain is valid; a stage of another function on the stage
    /// below is a row of mixed functions (#1083), one that also reads a
    /// stage two levels down a stage read by two (#1089: irregular), and a
    /// row missing a stage keeps the others in place; a gated stage or a
    /// stage with two reverse inputs is refused by name.
    #[test]
    fn refuses_what_is_not_a_chain_of_rows() {
        let c = chain(1, &[true, false, true, true]);
        assert_eq!(c.check(), Ok(()));
        assert_eq!(stages(&c).expect("stages").len(), LEVELS);
        let mut mixed = c.clone();
        if let Kind::Stage { op, fwd, rev, .. } = &mut mixed.signals[3].kind {
            *op = Op::And;
            fwd.push(format!("~{}", signal(0, 2)));
            rev.push(format!("~{}", signal(0, 4)));
        }
        let ops: Vec<Op> = (stages(&mixed).expect("mixed").iter())
            .map(|s| s.op)
            .collect();
        assert_eq!(ops[1..4], [Op::Buf, Op::And, Op::Buf]);
        let mut and = c.clone();
        if let Kind::Stage { op, fwd, rev, .. } = &mut and.signals[3].kind {
            *op = Op::And;
            fwd.push(signal(0, 1));
            rev.push(signal(0, 3));
        }
        let st = stages(&and).expect("fanout");
        assert_eq!((st.len(), regular(&st)), (LEVELS, false));
        let mut gated = c.clone();
        if let Kind::Stage { gated: g, .. } = &mut gated.signals[2].kind {
            *g = Some(["x".into(), "y".into()]);
        }
        assert!(stages(&gated).unwrap_err().contains("gated"));
        let mut two = c.clone();
        if let Kind::Stage { rev, .. } = &mut two.signals[5].kind {
            rev.push(signal(0, 7));
        }
        let e = stages(&two).unwrap_err();
        assert!(e.contains("s5_: 1 forward and 2 reverse"), "{e}");
        let mut short = c;
        short.signals.remove(4);
        let st = stages(&short).expect("short");
        assert_eq!((st.len(), regular(&st)), (LEVELS - 1, false));
    }

    /// Four bit rows: the chain is valid, each row's stages are its own
    /// (bit 0 keeps slice 1's names), each row carries its data a wave
    /// later than the row below, and the flat schematic is 768 FETs with
    /// the 16 grid nets shared by every row and 20 wires a row; a stage
    /// that reads another row's signal too makes it irregular (#1089).
    #[test]
    fn bit_rows_walk_from_their_drivers() {
        let data = [true, false, false, true, true];
        let c = chain(4, &data);
        assert_eq!(c.check(), Ok(()));
        let st = stages(&c).expect("stages");
        assert_eq!(st.len(), 4 * LEVELS);
        for (i, s) in st.iter().enumerate() {
            assert_eq!((s.bit, s.level), (i / LEVELS, i % LEVELS + 1));
            assert_eq!(s.name, signal(s.bit, s.level));
        }
        assert_eq!((st[0].name.as_str(), st[9].name.as_str()), ("s1_", "b1s2_"));
        let v = |b: usize| c.get(&signal(b, 3)).expect("signal").values.clone();
        assert_eq!(v(1)[..4], v(0)[1..]);
        let r = Rules::asap7();
        let cell = stage_cell::schematic(&r, Op::Buf, Flavor::Sram);
        let f = flat(&[(Op::Buf, &cell)], &st, Flavor::Sram);
        assert_eq!(f.fets.len(), 768);
        assert_eq!(f.ports.len(), 4 * 20 + 16 + 2);
        let mut crossed = c;
        if let Kind::Stage { fwd, .. } = &mut crossed.signals[13].kind {
            *fwd = vec![signal(0, 2)];
        }
        assert!(regular(&st) && !regular(&stages(&crossed).expect("crossed")));
    }

    /// Each level rotates the latch cell's phase ports, so the flat
    /// schematic is the chain's own netlist: every FET of `Chain::build`
    /// (its rail taps back on the rails), and every phase and clamp reached
    /// by 4 and 2 stages.
    #[test]
    fn rotation_gives_the_chains_netlist() {
        let st = stages(&chain(1, &[true, false])).expect("stages");
        let s8 = &st[7];
        assert_eq!(
            ["ph0", "ph1", "ph3", "ph4", "cl1", "cl3"].map(|p| s8.net(p)),
            ["ph7", "ph0", "ph2", "ph3", "cl0", "cl2"]
        );
        assert_eq!(
            ["a0h", "r1h", "q0h", "rv1h"].map(|p| st[2].net(p)),
            ["s2_0h", "s4_1h", "s3_0h", "s3_v1h"]
        );
        let r = Rules::asap7();
        let cell = stage_cell::schematic(&r, Op::Buf, Flavor::Sram);
        let flat = flat(&[(Op::Buf, &cell)], &st, Flavor::Sram);
        assert_eq!(flat.fets.len(), 192);
        let c = chain(1, &[true, false]);
        let b = c.build(&pair(), None);
        let untap = |x: &str| {
            let x = st.iter().fold(x.to_string(), |x, s| {
                x.strip_suffix(&format!("_{}", s.name))
                    .map_or(x.clone(), String::from)
            });
            if x == "0" { VSS.to_string() } else { x }
        };
        let mut want: Vec<(bool, String, String, String)> = b
            .netlist
            .devices()
            .iter()
            .map(|[d, g, s, bd]| (bd == "0", untap(d), untap(g), untap(s)))
            .collect();
        let mut got: Vec<_> = flat
            .fets
            .iter()
            .map(|f| (f.nmos, f.d.clone(), f.g.clone(), f.s.clone()))
            .collect();
        want.sort();
        got.sort();
        assert_eq!(got, want);
        for i in 0..TICKS {
            let users = |n: String| {
                st.iter()
                    .filter(|s| cell.ports.iter().any(|p| s.net(p) == n))
                    .count()
            };
            assert_eq!(
                (users(clocks::hat(i)), users(lal2::clamp(i))),
                (4, 2),
                "{i}"
            );
        }
        assert_eq!(flat.ports.len(), 20 + 16 + 2);
    }

    /// The Toffoli kernel (#1083): its flat schematic of an AND and an XOR
    /// cell a row is the chain's own netlist, 568 FETs, its ports every
    /// chain wire of the 4 rows (none shared by two rows) and the 10 grid
    /// nets of two levels.
    #[test]
    fn the_toffoli_flat_schematic_is_the_chains_netlist() {
        let text = include_str!("../../recant-netlist/kernels/toffoli4.chain");
        let c = recant_spice::lal2_chain_text::parse(text).expect("chain");
        let st = stages(&c).expect("stages");
        let r = Rules::asap7();
        let (and, xor) = (
            stage_cell::schematic(&r, Op::And, Flavor::Sram),
            stage_cell::schematic(&r, Op::Xor, Flavor::Sram),
        );
        let f = flat(&[(Op::And, &and), (Op::Xor, &xor)], &st, Flavor::Sram);
        assert_eq!(f.fets.len(), 4 * (46 + 96));
        let b = c.build(&pair(), None);
        let untap = |x: &str| {
            let x = st.iter().fold(x.to_string(), |x, s| {
                x.strip_suffix(&format!("_{}", s.name))
                    .map_or(x.clone(), String::from)
            });
            if x == "0" { VSS.to_string() } else { x }
        };
        let mut want: Vec<(bool, String, String, String)> = (b.netlist.devices().iter())
            .map(|[d, g, s, bd]| (bd == "0", untap(d), untap(g), untap(s)))
            .collect();
        let mut got: Vec<_> = (f.fets.iter())
            .map(|f| (f.nmos, f.d.clone(), f.g.clone(), f.s.clone()))
            .collect();
        want.sort();
        got.sort();
        assert_eq!(got, want);
        let grid = |p: &&String| p.starts_with("ph") || p.starts_with("cl");
        assert_eq!(f.ports.iter().filter(grid).count(), 10);
        // per row: a, b, their copies, c, its copy, the AND and its copy,
        // the XOR: 9 signals of 2 wires
        assert_eq!(f.ports.len(), 4 * 9 * 2 + 10 + 2);
    }

    #[test]
    fn butterfly4_j_flat_schematic_and_component_rows() {
        let text = include_str!("../../recant-netlist/kernels/butterfly4_j.chain");
        let c = recant_spice::lal2_chain_text::parse(text).expect("chain");
        assert_eq!(c.check(), Ok(()));
        let mut st = stages(&c).expect("stages");
        assert_eq!(st.len(), 180);
        assert!(!regular(&st));
        assert!(dag_rows::cluster(&mut st));
        assert_eq!(st.iter().map(|s| s.bit + 1).max(), Some(36));
        let r = Rules::asap7();
        let cells: Vec<(Op, Schematic)> = [Op::Buf, Op::And, Op::Xor, Op::Mux]
            .into_iter()
            .map(|op| (op, stage_cell::schematic(&r, op, Flavor::Sram)))
            .collect();
        let refs: Vec<(Op, &Schematic)> = cells.iter().map(|(op, s)| (*op, s)).collect();
        let f = flat(&refs, &st, Flavor::Sram);
        assert_eq!(f.fets.len(), 10_300);
        let grid = |p: &&String| p.starts_with("ph") || p.starts_with("cl");
        assert_eq!(f.ports.iter().filter(grid).count(), 16);
    }

    /// A two-level row (#1083): an `Op::And` column, 24 CPP upright,
    /// feeding a second `Op::And` column, 24 CPP flipped, 48 CPP in all;
    /// 92 FETs; its 10 grid nets on lanes of their own, its level-1
    /// output on one lane both cells reach, 20 of 22 tracks in use, and
    /// every port dropped.
    #[test]
    #[ignore = "tier2"]
    fn tier2_two_level_and_places_two_columns() {
        let _budget = recant_meter_budgets::budget!();
        let text = "\
cycles 2
driven a_ 0 101
driven b_ 0 110
driven c_ 1 111
stage t_ 1 and a_,b_ a_l2_,b_l2_ 100
stage q_ 2 and c_,t_ c_l3_,t_l3_ 100
driven a_l2_ 2 101
driven b_l2_ 2 110
driven c_l3_ 3 111
driven t_l3_ 3 100
";
        let c = recant_spice::lal2_chain_text::parse(text).expect("chain");
        assert_eq!(c.check(), Ok(()));
        let r = Rules::asap7();
        let s = Slice::new(&r, &c, Flavor::Sram).expect("slice");
        let w: Vec<i64> = s.cols.x.windows(2).map(|x| (x[1] - x[0]) / r.cpp).collect();
        assert_eq!(w, [24, 24]);
        assert_eq!(s.schematic.fets.len(), 46 + 46);
        let lanes = &s.grid.lanes;
        assert_eq!(lanes.len(), grid::PLAN.len());
        assert_eq!(lanes.iter().filter(|l| l.spine.is_some()).count(), 10);
        assert_eq!(lanes.iter().filter(|l| !l.nets.is_empty()).count(), 20);
        for l in 0..2 {
            let j = s.grid.lanes_of(&recant_spice::lal2_chain::wire("t_", l));
            assert_eq!(j.len(), 1);
            assert_eq!(lanes[j[0]].nets.len(), 1, "{:?}", lanes[j[0]]);
            let cells = (s.grid.drops.iter())
                .filter(|d| d.lane == j[0])
                .map(|d| d.cell);
            assert_eq!(cells.collect::<Vec<_>>(), [0, 1]);
        }
        let ports: usize = (s.stages.iter())
            .map(|st| s.cols.cell(st.op).schematic.ports.len() - 2)
            .sum();
        assert_eq!(s.grid.drops.len(), ports);
        assert_eq!(s.stage_at(&r, 0.01, 0.01), Some(0));
        let x = r.dbu.nm(s.cols.x[1]) * 1e-3;
        assert_eq!(s.stage_at(&r, x + 0.01, 0.01), Some(1));
    }
}
