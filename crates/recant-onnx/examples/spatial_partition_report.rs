//! Write each checked program, its little-endian initial memory and the parity reports.

#[path = "../fixtures/partitions.rs"]
mod partitions;
use recant_onnx::spatial_partition::{
    Policy,
    report::{self, Case},
};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("expected an output directory")?,
    );
    fs::create_dir_all(&dir)?;
    let mut cases = vec![];
    partitions::each(|name, net, x| {
        let low = vec![-128; x.len()];
        let high = vec![127; x.len()];
        for k in 1..=net.graph().stages.len() {
            let program = net.emit(k, Policy::default())?;
            cases.push(Case::run(name, &program, &[x, &low, &high])?);
            let base = dir.join(format!("{name}_k{k}"));
            fs::write(base.with_extension("rc"), program.source()).map_err(|e| e.to_string())?;
            let image: Vec<_> = program
                .memory()
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            fs::write(base.with_extension("bin"), image).map_err(|e| e.to_string())?;
        }
        Ok(())
    })?;
    fs::write(dir.join("spatial_partition.json"), report::json(&cases))?;
    fs::write(dir.join("spatial_partition.md"), report::markdown(&cases))?;
    Ok(())
}
