//! The helper-clamp generator and data-driver bound of issue #274 at the
//! #16 picks ([`crate::lal2_clampgen`]), and their report section.

use std::fmt::Write;
use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_clampgen::{self as clampgen, Generator, SHARE, STAGES};
use crate::lal2_report::{aj, header};
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{self as vf, Cond, LATCH_RAMP};
use crate::vdd_flavor_pick::{self as pick, DATAPATH_CELLS, PICK_RAMPS, Pick};
use crate::vdd_flavor_report::mhz;
use crate::vdd_flavor_results::Results;
use crate::vdd_flavor_runs::{Log, numbers};

/// One pick's generator figures.
#[derive(Debug, Clone)]
pub struct Row {
    /// The clock's ramp, seconds.
    pub ramp: f64,
    /// The point.
    pub pick: Pick,
    /// The generator run at TT 25 °C (`None`: it could not finish).
    pub generator: Option<Generator>,
}

/// The picks: each datapath clock's and the retention pick, once each.
pub fn points(r: &Results) -> Vec<(f64, Pick)> {
    let mut v: Vec<(f64, Pick)> = PICK_RAMPS
        .iter()
        .filter_map(|&x| Some((x, pick::datapath(r, x)?)))
        .collect();
    if let Some(p) = pick::latch_pair(r)
        && !v
            .iter()
            .any(|(x, q)| (*x, q.flavor, q.vdd) == (LATCH_RAMP, p.flavor, p.vdd))
    {
        v.push((LATCH_RAMP, p));
    }
    v
}

fn key(f: Flavor, vdd: f64, ramp: f64) -> String {
    format!("gen {} TT 25 {vdd} {ramp:e} {SHARE}", f.lib())
}

/// Run the generator at every point of [`points`] through `cache`.
pub fn run_all(tools: &Path, r: &Results, cache: &mut Cache, log: Log) -> Result<Vec<Row>, String> {
    let mut out = Vec::new();
    for (ramp, p) in points(r) {
        let b = vf::bench(tools, cache, p.flavor, Cond::TYPICAL)?;
        let t = Timing::new(p.vdd, ramp);
        let k = key(p.flavor, p.vdd, ramp);
        let v = numbers(cache, &k, log, || {
            let g = clampgen::run(b.tools(), &b.setup.pair, 25.0, b.setup.gate_cap, &t)?;
            log(&format!(
                "{k}: {:.3} aJ/cycle, track {:.4}",
                g.per_cycle() * 1e18,
                g.track
            ));
            Ok(g.to_numbers())
        })?;
        out.push(Row {
            ramp,
            pick: p,
            generator: v.as_deref().and_then(Generator::from_numbers),
        });
    }
    Ok(out)
}

fn cell_energy(r: &Results, cell: Cell, row: &Row) -> Option<f64> {
    pick::typical_energy(
        r,
        &Shape::Trapezoid,
        cell,
        row.pick.flavor,
        row.pick.vdd,
        row.ramp,
    )
}

/// The ideal helpers' net energy per operation in the cell bench of `cell`.
fn ideal_clamps(r: &Results, cell: Cell, row: &Row) -> Option<f64> {
    let run = r.run(cell, row.pick.flavor, Cond::TYPICAL, row.pick.vdd, row.ramp)?;
    let o = run.outcome.as_ref()?;
    Some(o.clamps.net() / o.ops as f64)
}

/// The report section.
pub fn render(r: &Results, rows: &[Row]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "## Helper-clamp generators and data drivers (#274)\n\n**Helpers `č`:** an S2LAL constant-one ring of {STAGES} latch pairs (one per phase) whose active-low rails are the 8 helpers, each loaded by the helper clamp gates of {SHARE} 2LAL buffers, at TT 25 °C. Per gate: the generator's energy per cycle over the {} gates it serves. The ideal helper sources of the cell bench move the clamp gate charge back and forth at no loss of their own (their net per operation is shown). **Data drivers:** bounded by the measured latch pair of #16 at the pick (TT 25 °C), the stage that drives a cell input in a pipeline, per input. Added per operation of a cell: one gate's helper plus one latch pair per driven input (the latch pair has two: its forward and reverse inputs). Energies in aJ.\n",
        STAGES * SHARE
    );
    let mut cols: Vec<String> = [
        "clock",
        "pick",
        "generator / cycle",
        "helper / gate",
        "track",
        "ideal helpers (buffer)",
        "latch pair / input",
    ]
    .map(String::from)
    .to_vec();
    cols.extend(DATAPATH_CELLS.map(|c| format!("{}: cell + added", c.name())));
    header(&mut out, &cols);
    for row in rows {
        let latch = cell_energy(r, Cell::Latch, row);
        let helper = row.generator.map(|g| g.per_gate());
        let cells: Vec<String> = DATAPATH_CELLS
            .iter()
            .map(|&c| match (cell_energy(r, c, row), helper, latch) {
                (Some(e), Some(h), Some(l)) => {
                    format!("{} + {}", aj(e), aj(h + c.inputs().len() as f64 * l))
                }
                _ => "—".into(),
            })
            .collect();
        let _ = writeln!(
            out,
            "| {} | {} {:.2} V | {} | {} | {} | {} | {} | {} |",
            mhz(row.ramp),
            row.pick.flavor.lib(),
            row.pick.vdd,
            row.generator.map_or("err".into(), |g| aj(g.per_cycle())),
            helper.map_or("—".into(), aj),
            row.generator
                .map_or("—".into(), |g| format!("{:.1}%", g.track * 100.0)),
            ideal_clamps(r, Cell::Buffer, row).map_or("—".into(), aj),
            latch.map_or("—".into(), aj),
            cells.join(" | ")
        );
    }
    out.push('\n');
    out
}
