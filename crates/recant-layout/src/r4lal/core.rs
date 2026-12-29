#![doc = "Core assembly: placed rows, clock trunks, supply rails, and routed signal nets."]

use recant_netlist::r4lal::R4lalNetlist;

use crate::r4lal::htree::TreePlan;
use crate::r4lal::library::CellLibrary;
use crate::r4lal::maze::{Maze, NetReq, Node, STEP, Wiring};
use crate::r4lal::place::{PinRef, Rows, driver_weight, place_rows};

const CHANNEL_START: i64 = 5;
const CHANNEL_STEP: i64 = 3;
const CHANNEL_TRIES: i64 = 8;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Trunk {
    pub(crate) row: i64,
    pub(crate) phase: usize,
}

pub(crate) struct Core {
    pub(crate) placed: Rows,
    pub(crate) row_base: Vec<i64>,
    pub(crate) rows: i64,
    pub(crate) trunks: Vec<Trunk>,
    pub(crate) vss_rows: Vec<i64>,
    pub(crate) vdd_rows: Vec<i64>,
    pub(crate) tree: TreePlan,
    pub(crate) wiring: Vec<Wiring>,
}

impl Core {
    pub(crate) fn pin_node(&self, lib: &CellLibrary, p: &PinRef) -> Result<Node, String> {
        let inst = &self.placed.insts[p.inst];
        let cell = &lib.cells[&inst.role];
        let row = if p.top { cell.rows - 1 } else { 0 };
        let pin = cell.pin(&p.port, Some(row))?;
        let (x, y) = (i64::from(pin.node.x), i64::from(pin.node.y));
        Ok(Node::new(pin.l, inst.col + x, self.row_base[inst.row] + y))
    }
}

fn frame(placed: Rows, lib: &CellLibrary, channel: i64) -> Result<Core, String> {
    let mut y = 0;
    let mut row_base = Vec::new();
    let (mut trunks, mut vss_rows, mut vdd_rows) = (Vec::new(), Vec::new(), Vec::new());
    let last = placed.rows.len() - 1;
    for (k, row) in placed.rows.iter().enumerate() {
        let first = placed.insts.get(row[0]).ok_or("empty placement row")?;
        let cell = &lib.cells[&first.role];
        let at = |p: &str| cell.pin(p, None).map(|s| y + i64::from(s.node.y));
        row_base.push(y);
        vss_rows.push(at("vss")?);
        if let Some(phase) = first.phase {
            vdd_rows.push(at("vdd")?);
            let cur = if k == 1 { "phi" } else { "phi_cur" };
            trunks.push(Trunk {
                row: at(cur)?,
                phase,
            });
            if k > 1 {
                let phase = (phase + 3) % 4;
                trunks.push(Trunk {
                    row: at("phi_prev")?,
                    phase,
                });
            }
        }
        y += cell.rows + if k == last { 0 } else { channel };
    }
    let tree = TreePlan::new(placed.cols, &trunks);
    Ok(Core {
        placed,
        row_base,
        rows: y,
        trunks,
        vss_rows,
        vdd_rows,
        tree,
        wiring: Vec::new(),
    })
}

fn route(core: &mut Core, lib: &CellLibrary) -> Result<(), String> {
    let cols = core.placed.cols;
    let mut maze = Maze::new(cols, core.rows, 4);
    let caps: [f64; 4] = std::array::from_fn(|l| lib.tech.cap_f_per_um(l));
    let min_cap = caps.iter().copied().fold(f64::INFINITY, f64::min);
    maze.set_layer_steps(caps.map(|c| (STEP as f64 * (c / min_cap)).round() as u64));
    let mut jobs: Vec<(f64, usize, NetReq)> = Vec::with_capacity(core.placed.pieces.len());
    for (k, p) in core.placed.pieces.iter().enumerate() {
        let id = k as u32 + 1;
        let ends = [core.pin_node(lib, &p.from)?, core.pin_node(lib, &p.to)?];
        for n in ends {
            maze.claim(n, id)?;
        }
        let span = f64::from((ends[0].x - ends[1].x).abs() + (ends[0].y - ends[1].y).abs());
        let prio = driver_weight(&core.placed.insts[p.from.inst].role, lib) * span;
        let req = NetReq {
            name: format!("wire {} rail {}", p.wire, if p.high { "h" } else { "l" }),
            id,
            terms: ends.iter().map(|n| vec![*n]).collect(),
            margin: 8,
        };
        jobs.push((prio, k, req));
    }
    jobs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for inst in &core.placed.insts {
        let base = core.row_base[inst.row];
        for n in &lib.cells[&inst.role].occupied {
            let (x, y) = (i64::from(n.x) + inst.col, i64::from(n.y) + base);
            maze.block(Node::new(n.l.into(), x, y));
        }
    }
    for x in 0..cols {
        for &y in core.vss_rows.iter().chain(&core.vdd_rows) {
            maze.block(Node::new(0, x, y));
        }
        for t in &core.trunks {
            maze.block(Node::new(2, x, t.row));
        }
    }
    for (x, y) in core.tree.m4_nodes(&core.trunks) {
        maze.block(Node::new(3, x, y));
    }
    let (order, reqs): (Vec<usize>, Vec<NetReq>) = jobs.into_iter().map(|(_, k, r)| (k, r)).unzip();
    let routed = maze.route_all(&reqs)?;
    let mut wiring = vec![Wiring::default(); core.placed.pieces.len()];
    for (k, w) in order.into_iter().zip(routed) {
        wiring[k] = w;
    }
    core.wiring = wiring;
    Ok(())
}

#[doc = "Place and route the core, growing the routing channels until every net completes."]
pub(crate) fn build_core(net: &R4lalNetlist, lib: &CellLibrary) -> Result<Core, String> {
    let mut last = String::new();
    for k in 0..CHANNEL_TRIES {
        let placed = place_rows(net, lib, TreePlan::MIN_COLS)?;
        let mut core = frame(placed, lib, CHANNEL_START + k * CHANNEL_STEP)?;
        match route(&mut core, lib) {
            Ok(()) => return Ok(core),
            Err(e) => last = e,
        }
    }
    Err(last)
}
