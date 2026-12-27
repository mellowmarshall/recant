#![doc = "Write the canonical Edition 2028 spatial roofline reports."]

use recant_baseline::spatial_roofline::{Config, FREQUENCIES_HZ, run_suite, workloads};
use std::fs;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [directory] = args.as_slice() else {
        return Err("usage: spatial_roofline_report <out_dir>".into());
    };
    let report = run_suite(&workloads()?, &FREQUENCIES_HZ, Config::default())?;
    let out = Path::new(directory);
    fs::create_dir_all(out)?;
    fs::write(out.join("spatial_roofline.json"), report.to_json())?;
    fs::write(out.join("spatial_roofline.md"), report.to_markdown())?;
    Ok(())
}
