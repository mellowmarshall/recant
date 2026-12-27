#![doc = "Write checked Edition 2028 island placement comparisons to one output directory."]

use recant_layout::spatial_floorplan::{render_report, run_suite};
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or("expected an output directory")?);
    if args.next().is_some() {
        return Err("expected one output directory".into());
    }
    let report = render_report(&run_suite()?)?;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_floorplan.json"), report.json)?;
    fs::write(dir.join("spatial_floorplan.md"), report.markdown)?;
    Ok(())
}
