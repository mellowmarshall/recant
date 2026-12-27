#![doc = "Emit the spatial suite or audit all DAG topologies through eight stages."]

#[path = "spatial_opt/audit.rs"]
mod audit;

fn main() -> Result<(), &'static str> {
    let report = recant_opt::spatial_opt::suite::run_suite()?;
    match std::env::args().nth(1).as_deref() {
        None | Some("--json") => println!("{}", report.to_json()),
        Some("--markdown") => print!("{}", report.to_markdown()),
        Some("--audit") => println!("Verified both objectives on {} DAGs.", audit::check(8)),
        Some(_) => return Err("expected --json, --markdown or --audit"),
    }
    Ok(())
}
