#![doc = "Stage-per-row placement: spectral lane seeding, driver-weighted minimax ordering, and legalization."]

use std::collections::BTreeMap;

use recant_netlist::r4lal::R4lalNetlist;
use recant_netlist::r4lal_spice::wire_port_bases;

use crate::r4lal::cellgen::{CORE_NAME, STUB_NAME};
use crate::r4lal::lane_order::lane_ranks;
use crate::r4lal::library::{CellLibrary, LibCell};

const LINEAR_SWEEPS: usize = 12;
const MINIMAX_SWEEPS: usize = 40;
const RELAX_SWEEPS: usize = 6;
const MINIMAX_DAMP: f64 = 0.35;
const MIN_SCALE: f64 = 12.0;

#[doc = "One end of a single-rail signal connection: an instance port on the cell's bottom or top row."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PinRef {
    pub(crate) inst: usize,
    pub(crate) port: String,
    pub(crate) top: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub(crate) wire: usize,
    pub(crate) high: bool,
    pub(crate) from: PinRef,
    pub(crate) to: PinRef,
}

#[derive(Clone, Debug)]
pub(crate) struct Inst {
    pub(crate) name: String,
    pub(crate) role: String,
    pub(crate) row: usize,
    pub(crate) phase: Option<usize>,
    pub(crate) col: i64,
    pub(crate) port_base: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Rows {
    pub(crate) insts: Vec<Inst>,
    pub(crate) pieces: Vec<Piece>,
    pub(crate) rows: Vec<Vec<usize>>,
    pub(crate) cols: i64,
}

fn rail_ports(role: &str, output: bool, k: usize, order: &[String]) -> [String; 2] {
    if role == STUB_NAME {
        return ["d_h".into(), "d_l".into()];
    }
    if role == CORE_NAME {
        return ["q1".into(), "q0".into()];
    }
    let arity = order.iter().filter(|p| !is_supply(p)).count() / 4;
    let base = 2 * (k + if output { arity } else { 0 });
    [order[base].clone(), order[base + 1].clone()]
}

pub(crate) fn is_supply(port: &str) -> bool {
    port.starts_with("phi") || port == "vdd" || port == "vss"
}

fn build(net: &R4lalNetlist, lib: &CellLibrary) -> Rows {
    let depth = net.terminal_stage();
    let bases = wire_port_bases(net);
    let ranks = lane_ranks(net);
    let mut insts = Vec::new();
    let mut keys = Vec::new();
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); depth + 3];
    let mut add = |name: String, role: &str, row: usize, phase, port_base, key: f64| {
        insts.push(Inst {
            name,
            role: role.to_string(),
            row,
            phase,
            col: 0,
            port_base,
        });
        keys.push(key);
        rows[row].push(insts.len() - 1);
        insts.len() - 1
    };
    let mut source: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut sink: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut heads = Vec::new();
    for (i, &w) in net.inputs.iter().chain(&net.scratch_inputs).enumerate() {
        let key = ranks[net.wires[w].bit_lane] as f64;
        let stub = add(
            format!("x_stub_in_{i}"),
            STUB_NAME,
            0,
            None,
            Some(bases[w].clone()),
            key,
        );
        let core = add(format!("x_s0_core_{i}"), CORE_NAME, 1, Some(0), None, key);
        source.insert(w, (core, 0));
        heads.push((w, stub, core));
    }
    for c in &net.cells {
        let name = format!("x_s{}_l{}_c{}", c.stage, c.bit_lane, c.id);
        let phase = Some(c.phase.index());
        let key =
            c.lanes.iter().map(|&l| ranks[l] as f64).sum::<f64>() / c.lanes.len().max(1) as f64;
        let at = add(name, c.kind.cell_name(), c.stage + 1, phase, None, key);
        for (k, &w) in c.inputs.iter().enumerate() {
            sink.insert(w, (at, k));
        }
        for (k, &w) in c.outputs.iter().enumerate() {
            source.insert(w, (at, k));
        }
    }
    for (j, &w) in net.outputs.iter().chain(&net.scratch_outputs).enumerate() {
        let base = Some(bases[w].clone());
        let key = ranks[net.wires[w].bit_lane] as f64;
        let stub = add(
            format!("x_stub_out_{j}"),
            STUB_NAME,
            depth + 2,
            None,
            base,
            key,
        );
        sink.insert(w, (stub, 0));
    }
    for row in &mut rows {
        row.sort_by(|&a, &b| keys[a].total_cmp(&keys[b]).then_with(|| a.cmp(&b)));
    }
    let order: BTreeMap<&str, &[String]> = lib
        .cells
        .iter()
        .map(|(r, c)| (r.as_str(), c.canonical_ports.as_slice()))
        .collect();
    let mut pieces = Vec::new();
    let mut connect = |wire: usize, a: (usize, usize), b: (usize, usize)| {
        let pa = rail_ports(&insts[a.0].role, true, a.1, order[insts[a.0].role.as_str()]);
        let pb = rail_ports(
            &insts[b.0].role,
            false,
            b.1,
            order[insts[b.0].role.as_str()],
        );
        for (high, (p, q)) in [true, false].into_iter().zip(pa.into_iter().zip(pb)) {
            pieces.push(Piece {
                wire,
                high,
                from: PinRef {
                    inst: a.0,
                    port: p,
                    top: true,
                },
                to: PinRef {
                    inst: b.0,
                    port: q,
                    top: false,
                },
            });
        }
    };
    for (w, stub, core) in heads {
        connect(w, (stub, 0), (core, 0));
    }
    for (&w, &from) in &source {
        connect(w, from, sink[&w]);
    }
    Rows {
        insts,
        pieces,
        rows,
        cols: 0,
    }
}

pub(crate) fn driver_weight(role: &str, lib: &CellLibrary) -> f64 {
    if role == STUB_NAME || role == CORE_NAME {
        return 1.0;
    }
    let fets = lib.cells[role].graph.fets.len();
    if fets == 0 {
        1.0
    } else {
        (100.0 / fets as f64).sqrt().max(1.0)
    }
}

struct Pull {
    links: Vec<Vec<(usize, i64, i64, f64)>>,
    edges: Vec<(usize, i64, usize, i64, f64)>,
}

impl Pull {
    fn new(r: &Rows, lib: &CellLibrary) -> Result<Self, String> {
        let mut links = vec![Vec::new(); r.insts.len()];
        let mut edges = Vec::with_capacity(r.pieces.len());
        for p in &r.pieces {
            let x = |e: &PinRef| pin_col(&lib.cells[&r.insts[e.inst].role], e);
            let (a, b) = (x(&p.from)?, x(&p.to)?);
            let w = driver_weight(&r.insts[p.from.inst].role, lib);
            links[p.from.inst].push((p.to.inst, a, b, w));
            links[p.to.inst].push((p.from.inst, b, a, w));
            edges.push((p.from.inst, a, p.to.inst, b, w));
        }
        Ok(Self { links, edges })
    }

    fn target(&self, r: &Rows, i: usize, minimax_scale: Option<f64>) -> Option<f64> {
        let (mut num, mut den) = (0.0, 0.0);
        for &(j, own, other, base_w) in &self.links[i] {
            let want = (r.insts[j].col + other - own) as f64;
            let w = match minimax_scale {
                Some(scale) => {
                    let dx = ((r.insts[i].col + own) - (r.insts[j].col + other)).abs() as f64;
                    let s = base_w * dx / scale;
                    let s2 = s * s;
                    base_w * (1.0 + s2 * s2)
                }
                None => base_w,
            };
            num += w * want;
            den += w;
        }
        (den > 0.0).then_some(num / den)
    }

    fn score(&self, r: &Rows) -> (f64, f64) {
        let (mut peak, mut total) = (0.0_f64, 0.0_f64);
        for &(u, a, v, b, w) in &self.edges {
            let s = w * ((r.insts[u].col + a) - (r.insts[v].col + b)).abs() as f64;
            peak = peak.max(s);
            total += s;
        }
        (peak, total)
    }
}

pub(crate) fn pin_col(cell: &LibCell, p: &PinRef) -> Result<i64, String> {
    let row = if p.top { cell.rows - 1 } else { 0 };
    Ok(i64::from(cell.pin(&p.port, Some(row))?.node.x))
}

fn legalize(want: &[f64], widths: &[i64], cols: i64) -> Vec<i64> {
    let mut start = 0;
    let offsets: Vec<i64> = widths
        .iter()
        .map(|w| {
            start += w;
            start - w
        })
        .collect();
    let mut blocks: Vec<(f64, usize)> = Vec::new();
    for (x, o) in want.iter().zip(&offsets) {
        blocks.push((x - *o as f64, 1));
        while blocks.len() > 1 && blocks[blocks.len() - 2].0 > blocks[blocks.len() - 1].0 {
            let (b, n) = blocks.pop().unwrap_or((0.0, 0));
            if let Some(a) = blocks.last_mut() {
                let sum = a.0 * a.1 as f64 + b * n as f64;
                *a = (sum / (a.1 + n) as f64, a.1 + n);
            }
        }
    }
    let slack = (cols - start).max(0) as f64;
    let flat = blocks
        .iter()
        .flat_map(|&(x, n)| std::iter::repeat_n(x.clamp(0.0, slack).round() as i64, n));
    flat.zip(&offsets).map(|(x, o)| x + o).collect()
}

fn sweep_rows(
    r: &mut Rows,
    lib: &CellLibrary,
    pull: &Pull,
    down: bool,
    ordered: bool,
    damp: f64,
    minimax_scale: Option<f64>,
) {
    let width = |r: &Rows, i: usize| lib.cells[&r.insts[i].role].cols;
    let last = r.rows.len() - 1;
    for step in 0..=last {
        let k = if down { last - step } else { step };
        let mut row: Vec<(f64, usize)> = r.rows[k]
            .iter()
            .map(|&i| {
                let cur = r.insts[i].col as f64;
                let x = pull
                    .target(r, i, minimax_scale)
                    .map_or(cur, |t| cur + damp * (t - cur));
                (x, i)
            })
            .collect();
        if ordered {
            let mid = |e: &(f64, usize)| e.0 + width(r, e.1) as f64 / 2.0;
            row.sort_by(|a, b| mid(a).total_cmp(&mid(b)));
        }
        let widths: Vec<i64> = row.iter().map(|e| width(r, e.1)).collect();
        let want: Vec<f64> = row.iter().map(|e| e.0).collect();
        let xs = legalize(&want, &widths, r.cols);
        for (e, x) in row.iter().zip(xs) {
            r.insts[e.1].col = x;
        }
        r.rows[k] = row.into_iter().map(|e| e.1).collect();
    }
}

fn better(a: (f64, f64), b: (f64, f64)) -> bool {
    a.0 < b.0 - 1e-6 || ((a.0 - b.0).abs() <= 1e-6 && a.1 < b.1 - 1e-6)
}

#[doc = "Place every instance; row `0` and the last row hold the island boundary stubs."]
pub(crate) fn place_rows(
    net: &R4lalNetlist,
    lib: &CellLibrary,
    min_cols: i64,
) -> Result<Rows, String> {
    let mut r = build(net, lib);
    let width = |r: &Rows, i: usize| lib.cells[&r.insts[i].role].cols;
    let widest = r
        .rows
        .iter()
        .map(|row| row.iter().map(|&i| width(&r, i)).sum::<i64>())
        .max()
        .unwrap_or(0);
    r.cols = (widest + 2).max(min_cols);
    for k in 0..r.rows.len() {
        let mut x = 0;
        for i in r.rows[k].clone() {
            r.insts[i].col = x;
            x += width(&r, i);
        }
    }
    let pull = Pull::new(&r, lib)?;
    let mut best_cols: Vec<i64> = r.insts.iter().map(|i| i.col).collect();
    let mut best_rows = r.rows.clone();
    let mut best_score = pull.score(&r);
    for sweep in 0..LINEAR_SWEEPS + MINIMAX_SWEEPS {
        let down = sweep % 2 == 1;
        let minimax = sweep >= LINEAR_SWEEPS;
        let cur_peak = pull.score(&r).0;
        let scale = minimax.then_some((0.5 * cur_peak).max(MIN_SCALE));
        let damp = if minimax { MINIMAX_DAMP } else { 1.0 };
        sweep_rows(&mut r, lib, &pull, down, true, damp, scale);
        let score = pull.score(&r);
        if better(score, best_score) {
            best_score = score;
            best_cols = r.insts.iter().map(|i| i.col).collect();
            best_rows = r.rows.clone();
        }
    }
    for (inst, col) in r.insts.iter_mut().zip(&best_cols) {
        inst.col = *col;
    }
    r.rows = best_rows;
    for sweep in 0..RELAX_SWEEPS {
        let scale = Some((0.5 * pull.score(&r).0).max(MIN_SCALE));
        sweep_rows(
            &mut r,
            lib,
            &pull,
            sweep % 2 == 1,
            false,
            MINIMAX_DAMP,
            scale,
        );
        let score = pull.score(&r);
        if better(score, best_score) {
            best_score = score;
            best_cols = r.insts.iter().map(|i| i.col).collect();
        }
    }
    for (inst, col) in r.insts.iter_mut().zip(best_cols) {
        inst.col = col;
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legalization_keeps_order_without_overlap_inside_the_row() {
        let xs = legalize(&[5.0, 4.0, 4.0, 90.0], &[3, 4, 5, 6], 40);
        assert!(xs[0] >= 0 && xs[3] + 6 <= 40);
        for (k, w) in [3, 4, 5].iter().enumerate() {
            assert!(xs[k] + w <= xs[k + 1]);
        }
    }

    #[test]
    fn minimax_placement_keeps_all_rows_legal_and_bounds_wire_span() {
        let src =
            include_str!("../../../recant-netlist/kernels/transformer/branchless_relu_clamp4.rc");
        let (_, net) =
            recant_netlist::r4lal_lower::lower_rc_source_r4lal("clamp4", src, 4, &[]).unwrap();
        let lib = CellLibrary::builtin().unwrap();
        let placed = place_rows(&net, lib, 66).unwrap();
        for row in &placed.rows {
            let mut cursor = 0;
            for &i in row {
                assert!(placed.insts[i].col >= cursor);
                cursor = placed.insts[i].col + lib.cells[&placed.insts[i].role].cols;
            }
            assert!(cursor <= placed.cols);
        }
        let pull = Pull::new(&placed, lib).unwrap();
        let (peak, _) = pull.score(&placed);
        assert!(
            peak < placed.cols as f64,
            "peak stress {peak} >= width {}",
            placed.cols
        );
    }
}
