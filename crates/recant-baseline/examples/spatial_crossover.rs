#![doc = "Write the Edition 2028 spatial crossover scorecard to one output directory."]

use recant_baseline::spatial_crossover::scorecard;
use std::fs;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [directory] = args.as_slice() else {
        return Err("usage: spatial_crossover <out_dir>".into());
    };
    let out = Path::new(directory);
    let report = scorecard()?;
    fs::create_dir_all(out)?;
    fs::write(out.join("spatial_crossover.json"), report.to_json())?;
    fs::write(out.join("spatial_crossover.md"), report.to_markdown())?;
    Ok(())
}
