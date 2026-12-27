use super::{
    DagLiftError as Error, DagWitness, canonical_cases, kernel_ir, lift_dag_pipeline,
    verify_dag_pipeline,
};
use recant_mir::spatial::{ChannelSpec, SchedulePolicy};
use std::fmt::Write;

struct Link {
    channel: ChannelSpec,
    produce: usize,
    consume: usize,
}

struct Row {
    name: &'static str,
    nodes: Vec<(String, usize)>,
    links: Vec<Link>,
    source: String,
    witness: DagWitness,
}

#[doc = "Verified canonical graphs in fixed report order."]
pub struct DagReport(Vec<Row>);

#[doc = "Compile the RV32IM kernels once, then lift and verify all five graphs."]
pub fn run_suite() -> Result<DagReport, Error> {
    let ir = kernel_ir()?;
    let mut rows = Vec::new();
    for case in canonical_cases(&ir) {
        let dag = lift_dag_pipeline(&case.spec)?;
        let witness = verify_dag_pipeline(&dag, &case.args)?;
        let links = dag
            .program()
            .topology
            .channels
            .iter()
            .zip(&case.spec.edges)
            .map(|(ch, e)| Link {
                channel: ch.clone(),
                produce: e.produce_rate,
                consume: e.consume_rate,
            })
            .collect();
        rows.push(Row {
            name: case.name,
            nodes: case
                .spec
                .nodes
                .iter()
                .map(|n| (n.name.to_owned(), n.firings))
                .collect(),
            links,
            source: dag.source(),
            witness,
        });
    }
    Ok(DagReport(rows))
}

impl DagReport {
    #[doc = "Canonical source files keyed by report stem."]
    pub fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|row| (row.name, row.source.as_str()))
    }

    #[doc = "Stable JSON, including all transferred and committed words per FIFO."]
    pub fn json(&self) -> String {
        let mut out =
            String::from(r#"{"schema":"recant.lift.spatial_dag.v1","edition":"2028","policies":["#);
        for (i, policy) in SchedulePolicy::ALL.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, r#""{policy:?}""#);
        }
        out.push_str(r#"],"pipelines":["#);
        for (i, row) in self.0.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let w = &row.witness;
            let _ = write!(out, r#"{{"name":"{}","nodes":["#, row.name);
            for (j, (name, firings)) in row.nodes.iter().enumerate() {
                if j != 0 {
                    out.push(',');
                }
                let _ = write!(out, r#"{{"name":"{name}","firings":{firings}}}"#);
            }
            out.push_str(r#"],"edges":["#);
            for (j, link) in row.links.iter().enumerate() {
                if j != 0 {
                    out.push(',');
                }
                let ch = &link.channel;
                let committed = w
                    .forward
                    .committed
                    .get(&ch.id)
                    .map_or(&[][..], Vec::as_slice);
                let _ = write!(
                    out,
                    concat!(
                        r#"{{"id":"{}","from":"{}","to":"{}","link":"{}","capacity":{},"#,
                        r#""produce_rate":{},"consume_rate":{},"transfers":{:?},"commits":{:?}}}"#
                    ),
                    ch.name,
                    row.nodes[ch.src.0 as usize].0,
                    row.nodes[ch.dst.0 as usize].0,
                    ch.link.name(),
                    ch.capacity,
                    link.produce,
                    link.consume,
                    w.forward.transfers[&ch.id],
                    committed
                );
            }
            let _ = write!(
                out,
                concat!(
                    r#"],"steps":{},"forwards":{},"restored":{},"refused":{},"#,
                    r#""prefix_restored":{},"outputs":{:?}}}"#
                ),
                w.forward.schedule.len(),
                w.forwards,
                w.restored,
                w.refused,
                w.prefix_restored,
                w.outputs
            );
        }
        out.push_str("]}\n");
        out
    }

    #[doc = "Markdown with policy counts, external results and per-channel rates."]
    pub fn markdown(&self) -> String {
        let mut out = String::from("# Edition 2028 spatial DAGs\n\n");
        let _ = writeln!(
            out,
            "Each forward run matches scalar LLVM lift replay. The policy order is {:?}.\n",
            SchedulePolicy::ALL
        );
        out.push_str("The prefix check captures each horizon word in a fresh sink register.\n\n");
        out.push_str("| DAG | Firings by region | Steps | Forward | Restored | Refused | Prefix restored | Outputs |\n|---|---|---:|---:|---:|---:|---:|---|\n");
        for row in &self.0 {
            let w = &row.witness;
            let nodes = row
                .nodes
                .iter()
                .map(|(name, f)| format!("{name} × {f}"))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {:?} |",
                row.name,
                nodes,
                w.forward.schedule.len(),
                w.forwards,
                w.restored,
                w.refused,
                w.prefix_restored,
                w.outputs
            );
        }
        out.push_str("\n| DAG | Channel | Route | Link | Depth | Produce | Consume | Transfers | Committed words |\n|---|---|---|---|---:|---:|---:|---:|---|\n");
        for row in &self.0 {
            for link in &row.links {
                let ch = &link.channel;
                let run = &row.witness.forward;
                let _ = writeln!(
                    out,
                    "| {} | {} | {} → {} | {} | {} | {} | {} | {} | {:?} |",
                    row.name,
                    ch.name,
                    row.nodes[ch.src.0 as usize].0,
                    row.nodes[ch.dst.0 as usize].0,
                    ch.link.name(),
                    ch.capacity,
                    link.produce,
                    link.consume,
                    run.transfers[&ch.id].len(),
                    run.committed.get(&ch.id).map_or(&[][..], Vec::as_slice)
                );
            }
        }
        out
    }
}
