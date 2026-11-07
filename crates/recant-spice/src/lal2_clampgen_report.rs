//! The helper-clamp generator and data-driver bound of issue #274 at the
//! #16 picks ([`crate::lal2_clampgen`]), and their report section.

use std::fmt::Write;
use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_clampgen::{self as clampgen, FINS, Generator, SHARE, STAGES};
use crate::lal2_report::{aj, header};
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{self as vf, Cond, LATCH_RAMP};
use crate::vdd_flavor_candidates::harmonic_banks;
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
    /// The clock the point was picked with (its cell energies are read with
    /// it).
    pub shape: Shape,
    /// Generator device fins.
    pub fins: u32,
    /// Helper clamp gates per buffer ([`clampgen::clamp_gates`]).
    pub clamp_gates: usize,
    /// The generator run at TT 25 °C (`None`: it could not finish).
    pub generator: Option<Generator>,
}

/// The picks, once each: each datapath clock's with the trapezoid and with
/// the plain harmonic bank, and the retention pick.
pub fn points(r: &Results) -> Vec<(f64, Pick, Shape)> {
    let plain = Shape::Harmonic(harmonic_banks()[0]);
    let mut v: Vec<(f64, Pick, Shape)> = Vec::new();
    let mut add = |x: f64, p: Option<Pick>, s: Shape| {
        if let Some(p) = p
            && !v
                .iter()
                .any(|(y, q, _)| (*y, q.flavor, q.vdd) == (x, p.flavor, p.vdd))
        {
            v.push((x, p, s));
        }
    };
    for &x in &PICK_RAMPS {
        add(x, pick::datapath(r, x), Shape::Trapezoid);
        add(
            x,
            crate::vdd_flavor_harmonic::pick_with(r, &plain, x),
            plain,
        );
    }
    add(LATCH_RAMP, pick::latch_pair(r), Shape::Trapezoid);
    v
}

fn key(f: Flavor, vdd: f64, ramp: f64, fins: u32) -> String {
    format!("gen {} TT 25 {vdd} {ramp:e} {SHARE} {fins}", f.lib())
}

/// Run the generator at every point of [`points`], with each of [`FINS`],
/// through `cache`.
pub fn run_all(tools: &Path, r: &Results, cache: &mut Cache, log: Log) -> Result<Vec<Row>, String> {
    let mut out = Vec::new();
    for (ramp, p, shape) in points(r) {
        let b = vf::bench(tools, cache, p.flavor, Cond::TYPICAL)?;
        let t = Timing::new(p.vdd, ramp);
        for fins in FINS {
            let k = key(p.flavor, p.vdd, ramp, fins);
            let v = numbers(cache, &k, log, || {
                let (pair, cap) = (&b.setup.pair, b.setup.gate_cap);
                let g = clampgen::run(b.tools(), pair, 25.0, cap, &t, fins, SHARE)?;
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
                shape,
                fins,
                clamp_gates: clampgen::clamp_gates(&b.setup.pair),
                generator: v.as_deref().and_then(Generator::from_numbers),
            });
        }
    }
    Ok(out)
}

/// The generator's energy per helper clamp gate per cycle at the retention
/// pick (1-fin devices), joules.
pub fn per_clamp_gate(r: &Results, rows: &[Row]) -> Option<f64> {
    let p = pick::latch_pair(r)?;
    let row = rows.iter().find(|x| {
        (x.ramp, x.pick.flavor, x.pick.vdd, x.fins) == (LATCH_RAMP, p.flavor, p.vdd, FINS[0])
    })?;
    Some(row.generator?.per_gate() / row.clamp_gates as f64)
}

fn cell_energy(r: &Results, cell: Cell, row: &Row) -> Option<f64> {
    pick::typical_energy(r, &row.shape, cell, row.pick.flavor, row.pick.vdd, row.ramp)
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
        "## Helper-clamp generators and data drivers (#274)\n\n**Helpers `č`:** an S2LAL constant-one ring of {STAGES} latch pairs (one per phase) whose active-low rails are the 8 helpers, each loaded by the helper clamp gates of {SHARE} 2LAL buffers, at TT 25 °C. The sharing factor {SHARE} is ZF009's (\"shared by up to about 10 gates\"), not a load analysis. Per gate: the generator's energy per cycle over the {} gates it serves. `track`: the worst deviation of a helper from `č` over the measured cycles (% of Vdd; the bench tolerance is {:.0}%); the generator is run with 1-fin devices and with {}-fin devices. The ideal helper sources of the cell bench move the clamp gate charge back and forth at no loss of their own (their net per operation is shown). **Data drivers:** estimated (not bounded: a ring stage with real neighbours costs more than the pair with ideal ones) by the measured latch pair at the pick (TT 25 °C), per driven input; it applies only where the driving latch is not already counted as a datapath stage, so no stage is counted twice. Added per operation of a cell: one gate's helper plus one latch pair per driven input (the latch pair has two). Cell energies with the clock the point was picked with. Energies in aJ.\n",
        STAGES * SHARE,
        crate::s2lal_bench::TRACK_TOL * 100.0,
        FINS[1]
    );
    let mut cols: Vec<String> = [
        "clock",
        "pick",
        "fins",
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
            "| {} | {} {:.2} V ({}) | {} | {} | {} | {} | {} | {} | {} |",
            mhz(row.ramp),
            row.pick.flavor.lib(),
            row.pick.vdd,
            row.shape.label(),
            row.fins,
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
