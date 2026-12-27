#![doc = "Write deterministic Edition 2028 C11, C++20 and Python spatial bundles."]

#[path = "spatial/fixtures.rs"]
mod fixtures;

use recant_cgen::spatial_abi::{emit_spatial_abi, spec::ABI_VERSION};
use recant_mir::spatial::cost;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected output directory")?,
    );
    fs::create_dir_all(&dir)?;
    let mut entries = Vec::new();
    for (name, program) in fixtures::suite() {
        let prefix = match name {
            "linear" => "multi_rate_burst",
            "pipeline" => "linear_pipeline",
            "diamond" => "heterogeneous_links",
            "horizon" => "commit_horizon",
            _ => return Err("unknown spatial example".into()),
        };
        let abi = emit_spatial_abi(&program, prefix)?;
        for (ext, text) in [
            ("h", abi.header),
            ("c", abi.source),
            ("hpp", abi.cpp),
            ("py", abi.python),
        ] {
            fs::write(dir.join(format!("{prefix}.{ext}")), text)?;
        }
        let initial = fixtures::initial(&program);
        let registers: Vec<_> = program
            .regions
            .iter()
            .flat_map(|r| &initial.registers[&r.region])
            .collect();
        let m = abi.layout;
        entries.push(format!(
            concat!(
                r#"{{"prefix":"{}","region_ids":{:?},"register_counts":{:?},"register_count":{},"#,
                r#""channel_ids":{:?},"channel_capacities":{:?},"queue_capacity":{},"word_bits":{:?},"#,
                r#""has_commit":{},"receipt_count":{},"initial_registers":{:?},"cost":{}}}"#
            ),
            prefix, m.region_ids, m.register_counts, m.register_count,
            m.channel_ids, m.channel_capacities, m.queue_capacity, m.word_bits,
            m.receipt_count != 0, m.receipt_count, registers, cost::report(&program)?.to_json()
        ));
    }
    let manifest = format!(
        "{{\"edition\":\"2028\",\"abi_version\":{ABI_VERSION},\"programs\":[\n{}\n]}}\n",
        entries.join(",\n")
    );
    fs::write(dir.join("manifest.json"), manifest)?;
    Ok(())
}
