use super::{Optimization, Timing, optimize};
use crate::opt_bench_report::cell;
use crate::pebble::compare::push_json_str;
use crate::spatial_mir_opt::{Objective, SpatialOptConfig, suite};
use crate::spatial_rewrite::{benchmarks, rewrite_spatial_program};
use recant_backend::spatial_opt;
use recant_energy::spatial_yield::{Point, fabric::ComputeCost};
use recant_mir::spatial::{ChannelId, SchedulePolicy, SpatialProgram, SpatialState, cost};
use std::collections::BTreeMap;
use std::fmt::Write;

const MODEL: &str = "[I] UNCALIBRATED. Before uses the MinEDP rewrite and minimum live buffers. After allows four extra FIFO words. Stalls count missed local clock edges. Delay follows MIR ClockDriven with no additional flight time. Energy uses fixed placement and MIR links, excluding idle power and storage. PISA-T steps use the optimized backend.";

#[doc = "Measurements after the spatial rewrite, with unchanged placement and links."]
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    #[doc = "Network label."]
    pub workload: String,
    #[doc = "FIFO depths entering the optimizer."]
    pub before: BTreeMap<ChannelId, usize>,
    #[doc = "Maximum allowed total FIFO words."]
    pub budget: usize,
    #[doc = "Result and execution witnesses."]
    pub result: Optimization,
    #[doc = "Forward emulator steps before and after retiming."]
    pub steps: [usize; 2],
    #[doc = "Active batch energy in pJ, identical for both instruction permutations."]
    pub energy_pj: f64,
    #[doc = "Energy-delay product in J·s before and after optimization."]
    pub edp_js: [f64; 2],
}

#[doc = "Canonical networks in stable input order."]
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    #[doc = "Verified optimization results."]
    pub rows: Vec<Row>,
}

type Failure = Box<dyn std::error::Error>;

fn compare(name: &str, program: &SpatialProgram, initial: SpatialState) -> Result<Row, Failure> {
    let rewrite = rewrite_spatial_program(
        program,
        SpatialOptConfig {
            objective: Objective::MinEdp,
            initial: Some(initial),
            ..Default::default()
        },
    )?;
    let p = &rewrite.placement.optimized;
    let before: BTreeMap<_, _> = p
        .topology
        .channels
        .iter()
        .map(|c| (c.id, c.capacity))
        .collect();
    let budget = before.values().sum::<usize>() + 4;
    let result = optimize(p, &rewrite.initial, budget)?;
    let steps = |program| {
        spatial_opt::verify(name, program, &rewrite.initial, SchedulePolicy::ClockDriven)
            .map(|verified| verified.after.fstep)
    };
    let steps = [steps(p)?, steps(&result.optimized)?];
    let energy_pj = (rewrite.placement.placement.energy_pj * 1000.0).round() / 1000.0;
    let link_pj = cost::report(p)?.total_pj;
    let edp_js = [result.before, result.after].map(|timing| {
        Point {
            compute: ComputeCost {
                dynamic_pj: energy_pj - link_pj,
                delay_ps: timing.makespan_ps as f64,
                ..Default::default()
            },
            link_pj,
            link_ps: 0.0,
        }
        .edp_js()
    });
    Ok(Row {
        workload: name.into(),
        before,
        budget,
        result,
        steps,
        energy_pj,
        edp_js,
    })
}

#[doc = "Run placement, coalescing, retiming and both PISA-T lowerings."]
pub fn run_suite() -> Result<Report, Failure> {
    let mut rows = Vec::new();
    for case in suite::cases()? {
        rows.push(compare(case.name, &case.program, case.initial)?);
    }
    let [_, _, sensors, _, _] = benchmarks::cases()?;
    rows.push(compare(sensors.name, &sensors.program, sensors.initial)?);
    Ok(Report { rows })
}

fn number(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".into()
    }
}

fn markdown_edp(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.4e}")
    } else {
        "null".into()
    }
}

fn metrics(t: Timing, words: usize, steps: usize, edp: f64) -> String {
    format!(
        "{{\"fifo_words\":{words},\"makespan_ps\":{},\"send_stalls\":{},\"stalls\":{},\"pisa_steps\":{steps},\"edp_js\":{}}}",
        t.makespan_ps,
        t.send_stalls,
        t.stalls,
        number(edp)
    )
}

impl Row {
    fn after(&self) -> BTreeMap<ChannelId, usize> {
        self.result
            .optimized
            .topology
            .channels
            .iter()
            .map(|c| (c.id, c.capacity))
            .collect()
    }

    fn json(&self, out: &mut String) {
        let after = self.after();
        let proof = &self.result.proof;
        out.push_str("{\"workload\":");
        push_json_str(out, &self.workload);
        write!(out,
            ",\"budget\":{},\"energy_pj\":{},\"before\":{},\"after\":{},\"forward_policies\":{},\"backward_pairs\":{},\"refused_pairs\":{},\"committed_words\":{},\"channels\":[",
            self.budget, number(self.energy_pj),
            metrics(self.result.before, self.before.values().sum(), self.steps[0], self.edp_js[0]),
            metrics(self.result.after, after.values().sum(), self.steps[1], self.edp_js[1]),
            proof.forward_policies, proof.backward_pairs, proof.refused_pairs, proof.committed_words
        ).unwrap();
        for (i, (id, depth)) in after.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(
                out,
                "{{\"id\":{},\"before\":{},\"minimum\":{},\"after\":{depth}}}",
                id.0, self.before[id], self.result.minimum[id]
            )
            .unwrap();
        }
        out.push_str("]}");
    }
}

impl Report {
    #[doc = "Render RFC 8259 JSON with FIFO rows in ascending channel ID order."]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema\":\"recant.opt.spatial_retime.v1\",\"provenance\":");
        push_json_str(&mut out, MODEL);
        out.push_str(",\"rows\":[");
        for (index, row) in self.rows.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            row.json(&mut out);
        }
        out.push_str("]}\n");
        out
    }

    #[doc = "Render GitHub Markdown with paired measurements and proof counts."]
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# Edition 2028 spatial retiming\n\n{MODEL}\n\n");
        out.push_str("| Network | FIFO words | Budget | Stalls | Send stalls | Makespan (ps) | PISA-T steps | Energy (pJ) | EDP (J·s) | Restored / refused |\n");
        out.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.rows {
            let a = row.result.before;
            let b = row.result.after;
            let proof = &row.result.proof;
            writeln!(out,
                "| {} | {} → {} | {} | {} → {} | {} → {} | {} → {} | {} → {} | {} | {} → {} | {} / {} |",
                cell(&row.workload), row.before.values().sum::<usize>(), row.after().values().sum::<usize>(),
                row.budget, a.stalls, b.stalls, a.send_stalls, b.send_stalls, a.makespan_ps, b.makespan_ps,
                row.steps[0], row.steps[1], number(row.energy_pj), markdown_edp(row.edp_js[0]), markdown_edp(row.edp_js[1]),
                proof.backward_pairs, proof.refused_pairs
            ).unwrap();
        }
        out
    }
}
