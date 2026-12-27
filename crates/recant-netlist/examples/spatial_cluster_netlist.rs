//! Emit Edition 2028 structural circuits, testbenches and resource reports.

#[path = "spatial_cluster/networks.rs"]
mod networks;

use recant_mir::spatial::verify_schedule_invariance;
use recant_netlist::spatial_cluster::{ClusterSim, SpatialClusterError, compile};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env::args_os().nth(1).unwrap_or_else(|| ".".into()));
    fs::create_dir_all(&dir)?;
    let mut reports = Vec::new();
    let mut markdown = String::from("# Edition 2028 spatial clusters\n\n");
    for n in [1, 2, 4] {
        for (name, p, initial) in networks::cases(n) {
            let key = format!("{name}_n{n}");
            let cluster = compile(&key, &p)?;
            let mut sim = ClusterSim::new(&cluster, &initial)?;
            let run = sim.run(false)?;
            assert_eq!(run, verify_schedule_invariance(&p, &initial)?);
            let outcome = if let Some(id) = sim.locked() {
                assert_eq!(sim.run(true), Err(SpatialClusterError::Locked(id)));
                "locked"
            } else {
                sim.run(true)?;
                assert!(sim.restored(&initial)?);
                "restored"
            };
            let v = cluster.verilog()?;
            let spice = cluster.spice()?;
            cluster.lint_verilog(&v)?;
            cluster.lint_spice(&spice)?;
            fs::write(dir.join(format!("{key}.v")), v)?;
            fs::write(dir.join(format!("{key}.sp")), spice)?;
            fs::write(
                dir.join(format!("{key}_tb.v")),
                cluster.testbench(&initial)?,
            )?;
            let report = cluster.report()?;
            reports.push(format!(
                r#"{{"capacity":{n},"mir_parity":true,"reverse":"{outcome}","report":{}}}"#,
                report.json().trim_end()
            ));
            markdown.push_str(&report.markdown());
            markdown.push_str(&format!(
                "\nCapacity {n}. MIR parity passed. Reverse traversal {outcome}.\n\n"
            ));
        }
    }
    fs::write(dir.join("spatial_cluster.md"), markdown)?;
    fs::write(
        dir.join("spatial_cluster.json"),
        format!("[{}]\n", reports.join(",\n")),
    )?;
    Ok(())
}
